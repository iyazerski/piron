use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::{mpsc, oneshot, watch};

use crate::setup;
use crate::{Event, Pi, Reply, UiMethod};

const TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    #[default]
    Accounts,
    Mcp,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    /// Cancels name the attempt they're for, so a late one can't stop the next.
    pub attempt: u64,
    /// Strictly increases on every state update so clients ignore older snapshots.
    pub revision: u64,
    pub provider: Option<String>,
    pub browser: Option<String>,
    pub device_code: Option<DeviceCode>,
    pub prompt: Option<Prompt>,
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub note_links: Vec<InfoLink>,
    pub result: Option<Outcome>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InfoLink {
    pub url: String,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCode {
    pub code: String,
    pub url: String,
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    pub id: String,
    pub kind: PromptKind,
    pub message: String,
    pub placeholder: Option<String>,
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptKind {
    Text,
    Secret,
    Select,
    /// A code pasted from the browser, which pi's own callback usually makes unneeded.
    ManualCode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub signed_in: bool,
    pub error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    piron_sign_in: StepBody,
}

#[derive(Deserialize)]
struct StepBody {
    event: Option<AuthEvent>,
    prompt: Option<AskedPrompt>,
    /// pi dropped its question, as when the browser callback beats a pasted code.
    #[serde(default)]
    ended: bool,
}

#[derive(Deserialize)]
struct AskedPrompt {
    #[serde(rename = "type")]
    kind: PromptKind,
    message: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AuthEvent {
    AuthUrl {
        url: String,
    },
    DeviceCode {
        #[serde(rename = "userCode")]
        user_code: String,
        #[serde(rename = "verificationUri")]
        verification_uri: String,
        #[serde(rename = "openBrowserOnConfirm")]
        open_browser: Option<bool>,
    },
    Info {
        message: String,
        #[serde(default)]
        links: Vec<InfoLink>,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Default)]
pub struct SignIn {
    inner: Arc<Mutex<Inner>>,
    revision: watch::Sender<u64>,
}

#[derive(Debug, Default)]
struct Inner {
    revision: u64,
    state: State,
    running: Option<Running>,
}

impl Inner {
    fn advance(&mut self) -> u64 {
        self.revision += 1;
        self.state.revision = self.revision;
        self.revision
    }
}

#[derive(Debug)]
struct Running {
    pi: Arc<Pi>,
    _stop: oneshot::Sender<()>,
}

impl Drop for SignIn {
    fn drop(&mut self) {
        self.lock().running.take();
    }
}

impl SignIn {
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.revision.subscribe()
    }

    pub fn state(&self) -> State {
        self.lock().state.clone()
    }

    pub fn start(
        &self,
        program: &Path,
        extensions: &Path,
        provider: &str,
        api_key: bool,
    ) -> Result<State> {
        self.start_request(
            program,
            extensions,
            provider,
            json!({"topic": "signIn", "provider": provider, "apiKey": api_key}),
        )
    }

    pub fn start_mcp(
        &self,
        program: &Path,
        extensions: &Path,
        server: &str,
        reauth: bool,
    ) -> Result<State> {
        self.start_request(
            program,
            extensions,
            server,
            json!({"topic": "mcpSignIn", "server": server, "reauth": reauth}),
        )
    }

    fn start_request(
        &self,
        program: &Path,
        extensions: &Path,
        target: &str,
        request: serde_json::Value,
    ) -> Result<State> {
        let (pi, events) = setup::start(program, extensions)?;
        let pi = Arc::new(pi);
        let (state, stopped) = {
            let mut inner = self.lock();
            let attempt = inner.state.attempt + 1;
            let (stop, stopped) = oneshot::channel();
            inner.state = State {
                attempt,
                provider: Some(target.to_owned()),
                ..State::default()
            };
            inner.running = Some(Running {
                pi: Arc::clone(&pi),
                _stop: stop,
            });
            inner.advance();
            (inner.state.clone(), stopped)
        };
        publish(&self.revision, state.revision);
        let relay = Relay {
            inner: Arc::clone(&self.inner),
            revision: self.revision.clone(),
            attempt: state.attempt,
        };
        tokio::spawn(relay.run(pi, events, request, stopped));
        Ok(state)
    }

    pub async fn answer(&self, prompt: &str, value: &str) -> Result<State> {
        let (pi, answer, rev) = {
            let mut inner = self.lock();
            let (Some(running), Some(asked)) =
                (inner.running.as_ref(), inner.state.prompt.as_ref())
            else {
                bail!("pi isn't asking anything");
            };
            if asked.id != prompt {
                bail!("pi isn't asking that anymore");
            }
            let answer = match asked.kind {
                PromptKind::Select if !asked.options.iter().any(|o| o == value) => {
                    bail!("{value} isn't one of pi's choices")
                }
                PromptKind::Select => value,
                _ => value.trim(),
            };
            let pi = Arc::clone(&running.pi);
            inner.state.prompt = None;
            let rev = inner.advance();
            (pi, answer, rev)
        };
        publish(&self.revision, rev);
        pi.respond(prompt, Some(Reply::Value(answer.to_owned())))
            .await?;
        Ok(self.state())
    }

    pub fn cancel(&self, attempt: u64) {
        let mut inner = self.lock();
        if inner.state.attempt != attempt {
            return;
        }
        inner.running.take();
        inner.state = State {
            attempt,
            ..State::default()
        };
        let rev = inner.advance();
        drop(inner);
        publish(&self.revision, rev);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        lock(&self.inner)
    }
}

fn lock(inner: &Mutex<Inner>) -> std::sync::MutexGuard<'_, Inner> {
    inner.lock().expect("lock poisoned")
}

// Updates can reach the watch channel out of order after releasing the state lock.
fn publish(revision: &watch::Sender<u64>, rev: u64) {
    revision.send_if_modified(|latest| {
        if rev <= *latest {
            return false;
        }
        *latest = rev;
        true
    });
}

struct Relay {
    inner: Arc<Mutex<Inner>>,
    revision: watch::Sender<u64>,
    attempt: u64,
}

impl Relay {
    async fn run(
        self,
        pi: Arc<Pi>,
        mut events: mpsc::Receiver<Event>,
        request: serde_json::Value,
        stopped: oneshot::Receiver<()>,
    ) {
        let work = async {
            // The command's reply comes only once the sign-in ends, and pi-setup.js says how first.
            let call = setup::command(&pi, &request);
            tokio::pin!(call);
            let mut called = false;
            loop {
                tokio::select! {
                    event = events.recv() => match event {
                        None => bail!("pi exited before it signed in"),
                        Some(event) => if let Some(answer) = setup::answer(&event) {
                            return answer.map(drop);
                        } else {
                            self.step(event);
                        },
                    },
                    called_back = &mut call, if !called => {
                        called = true;
                        called_back?;
                    }
                }
            }
        };
        let outcome = tokio::select! {
            // The sender is dropped when the attempt is replaced, cancelled or shut down.
            _ = stopped => None,
            outcome = tokio::time::timeout(TIMEOUT, work) => Some(match outcome {
                Ok(Ok(())) => Outcome { signed_in: true, error: None },
                Ok(Err(e)) => Outcome { signed_in: false, error: Some(format!("{e:#}")) },
                Err(_) => Outcome { signed_in: false, error: Some("It took too long.".to_owned()) },
            }),
        };
        if let Some(outcome) = outcome {
            self.update(|s| {
                s.prompt = None;
                s.result = Some(outcome);
            });
        }
        if let Err(e) = pi.stop(Duration::ZERO).await {
            eprintln!("stopping the pi that signed in: {e:#}");
        }
    }

    fn step(&self, event: Event) {
        let Event::ExtensionUiRequest {
            id,
            method,
            title,
            message,
            options,
            placeholder,
            ..
        } = event
        else {
            return;
        };
        let text = if method == UiMethod::Notify {
            message
        } else {
            title
        };
        let Some(body) = text
            .and_then(|t| serde_json::from_str::<Step>(&t).ok())
            .map(|s| s.piron_sign_in)
        else {
            return;
        };
        if let Some(asked) = body.prompt {
            let prompt = Prompt {
                id,
                kind: asked.kind,
                message: asked.message,
                placeholder,
                options: options.unwrap_or_default(),
            };
            self.update(|s| s.prompt = Some(prompt));
            return;
        }
        if body.ended {
            self.update(|s| s.prompt = None);
            return;
        }
        match body.event {
            Some(AuthEvent::AuthUrl { url }) => {
                self.update(|s| s.browser = Some(url));
            }
            Some(AuthEvent::DeviceCode {
                user_code,
                verification_uri,
                open_browser,
            }) => {
                let code = DeviceCode {
                    code: user_code,
                    url: verification_uri,
                    open: open_browser != Some(false),
                };
                self.update(|s| s.device_code = Some(code));
            }
            Some(AuthEvent::Info { message, links }) => {
                self.update(|s| {
                    s.note = Some(message);
                    s.note_links = links;
                });
            }
            Some(AuthEvent::Other) | None => {}
        }
    }

    fn update(&self, change: impl FnOnce(&mut State)) {
        let mut inner = lock(&self.inner);
        if inner.state.attempt != self.attempt || inner.running.is_none() {
            return;
        }
        change(&mut inner.state);
        if inner.state.result.is_some() {
            inner.running.take();
        }
        let rev = inner.advance();
        drop(inner);
        publish(&self.revision, rev);
    }
}
