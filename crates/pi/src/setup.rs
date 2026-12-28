use std::path::Path;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use tokio::sync::mpsc;

use crate::{Event, Options, Pi, Session, UiMethod};

const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    pub kind: Kind,
    pub path: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Extensions,
    Skills,
}

#[derive(Serialize)]
#[serde(tag = "topic", rename_all = "camelCase")]
pub enum Request<'a> {
    Accounts,
    Quota,
    Resources {
        #[serde(skip_serializing_if = "Option::is_none")]
        change: Option<&'a Change>,
    },
    SetWebAccess {
        enabled: bool,
    },
    SetMcpEnabled {
        server: &'a str,
        enabled: bool,
    },
    SignOut {
        provider: &'a str,
    },
    SetProviderKey {
        provider: &'a str,
        key: Option<&'a str>,
    },
    FetchProviderModels {
        api: &'a str,
        #[serde(rename = "baseUrl")]
        base_url: &'a str,
        #[serde(rename = "apiKey", skip_serializing_if = "Option::is_none")]
        api_key: Option<&'a str>,
        #[serde(rename = "authHeader")]
        auth_header: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        provider: Option<&'a str>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    piron_setup: Reply,
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    ok: Value,
    error: Option<String>,
}

/// Run `pi-setup.js` from `/` so project-local resources don't affect global Settings.
pub(crate) fn start(program: &Path, extensions: &Path) -> Result<(Pi, mpsc::Receiver<Event>)> {
    Pi::start(&Options {
        program: program.to_owned(),
        cwd: "/".into(),
        session: Session::None,
        extensions: vec![extensions.join("pi-setup.js")],
        extension_config: Default::default(),
        no_mcp: true,
    })
}

pub(crate) async fn command(pi: &Pi, request: &impl Serialize) -> Result<()> {
    pi.extension("piron-setup", request, || Ok(())).await
}

/// pi-setup.js's answer, if `event` is it. Other extensions may notify too.
pub(crate) fn answer(event: &Event) -> Option<Result<Value>> {
    let Event::ExtensionUiRequest {
        method: UiMethod::Notify,
        message: Some(message),
        ..
    } = event
    else {
        return None;
    };
    let answer = serde_json::from_str::<Answer>(message).ok()?;
    let reply = answer.piron_setup;
    Some(match reply.error {
        Some(error) => Err(anyhow!("{error}")),
        None => Ok(reply.ok),
    })
}

pub async fn ask(
    program: &Path,
    extensions: &Path,
    grace: Duration,
    request: Request<'_>,
) -> Result<Value> {
    let (pi, mut events) = start(program, extensions)?;
    // Notifications precede the RPC reply. Drain them while the call is pending.
    let notification = async move {
        while let Some(event) = events.recv().await {
            if let Some(answer) = answer(&event) {
                return Ok(answer);
            }
        }
        bail!("pi exited before answering about its setup")
    };
    let answer = async {
        let (_, reply) = tokio::try_join!(command(&pi, &request), notification)?;
        reply
    };
    let answer = tokio::time::timeout(TIMEOUT, answer).await;
    if let Err(e) = pi.stop(grace).await {
        eprintln!("stopping the pi that answered about its setup: {e:#}");
    }
    answer.map_err(|_| anyhow!("pi didn't answer about its setup in {TIMEOUT:?}"))?
}
