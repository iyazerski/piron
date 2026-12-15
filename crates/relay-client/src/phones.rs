use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use piron_relay_proto::{Sealed, Up};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::time::Instant;

use crate::Handler;
use crate::seal::{self, Keys, Opened, Purpose, Replays};

/// Shorter than the relay's 30 s deadline; a timed-out call may still have executed.
const CALL_TIMEOUT: Duration = Duration::from_secs(25);
const OP_KEPT: Duration = Duration::from_secs(10 * 60);
const MAX_OPS: usize = 256;

pub struct Phones {
    linked: Mutex<HashMap<String, Arc<LinkedPhone>>>,
    replays_dir: PathBuf,
}

// By hand, so logs never show a key.
impl fmt::Debug for Phones {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Phones")
            .field("count", &self.lock().len())
            .finish()
    }
}

pub(crate) struct LinkedPhone {
    keys: Keys,
    replays: Mutex<Replays>,
    replays_path: PathBuf,
    ops: Ops,
    revoked: watch::Sender<bool>,
}

impl LinkedPhone {
    fn new(keys: Keys, replays_dir: &Path) -> Result<Self> {
        let replays_path = replays_dir.join(format!("{}.json", keys.phone));
        let replays = piron_json_file::load(&replays_path)?.unwrap_or_default();
        Ok(Self {
            keys,
            replays: Mutex::new(replays),
            replays_path,
            ops: Ops::default(),
            revoked: watch::channel(false).0,
        })
    }
}

type Outcome = Result<Value, String>;

type Op = (Instant, watch::Receiver<Option<Outcome>>);

/// Keep operations alive across relay timeouts so retrying an id cannot repeat its mutation.
#[derive(Default)]
struct Ops(Mutex<HashMap<String, Op>>);

impl Ops {
    async fn run(
        &self,
        id: String,
        wait: Duration,
        run: impl Future<Output = Outcome> + Send + 'static,
    ) -> Option<Outcome> {
        let mut done = {
            let mut ops = self.0.lock().expect("the ops lock isn't poisoned");
            let now = Instant::now();
            ops.retain(|_, (at, _)| now.duration_since(*at) < OP_KEPT);
            if let Some((_, done)) = ops.get(&id) {
                done.clone()
            } else {
                if ops.len() >= MAX_OPS
                    && let Some(oldest) = ops
                        .iter()
                        .min_by_key(|(_, (at, _))| *at)
                        .map(|(k, _)| k.clone())
                {
                    ops.remove(&oldest);
                }
                let (tx, done) = watch::channel(None);
                tokio::spawn(async move { tx.send_replace(Some(run.await)) });
                ops.insert(id, (now, done.clone()));
                done
            }
        };
        let ended = tokio::time::timeout(wait, done.wait_for(Option::is_some)).await;
        match ended {
            Ok(Ok(outcome)) => outcome.clone(),
            Ok(Err(_)) => Some(Err("the Mac dropped this call".into())),
            Err(_) => None,
        }
    }
}

impl Phones {
    /// Persist accepted nonces before dispatch, including across engine restarts.
    pub fn new(replays_dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&replays_dir)
            .with_context(|| format!("creating {}", replays_dir.display()))?;
        Ok(Self {
            linked: Mutex::default(),
            replays_dir,
        })
    }

    pub fn set(&self, secrets: &[String]) -> Result<()> {
        let phones = secrets
            .iter()
            .map(|secret| {
                let phone = LinkedPhone::new(Keys::derive(secret)?, &self.replays_dir)?;
                Ok((phone.keys.phone.clone(), Arc::new(phone)))
            })
            .collect::<Result<_>>()?;
        let mut linked = self.lock();
        let old = std::mem::replace(&mut *linked, phones);
        for (id, phone) in old {
            if !linked.contains_key(&id) {
                phone.revoked.send_replace(true);
            }
        }
        Ok(())
    }

    pub fn add(&self, secret: &str) -> Result<()> {
        let phone = LinkedPhone::new(Keys::derive(secret)?, &self.replays_dir)?;
        self.lock()
            .insert(phone.keys.phone.clone(), Arc::new(phone));
        Ok(())
    }

    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<_> = self.lock().keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn remove(&self, id: &str) {
        if let Some(phone) = self.lock().remove(id) {
            phone.revoked.send_replace(true);
        }
    }

    pub(crate) async fn open(
        &self,
        sealed: Sealed,
        purpose: Purpose,
    ) -> Result<(Arc<LinkedPhone>, Opened)> {
        let phone = self.lock().get(&sealed.phone).cloned().context(
            "this phone isn't linked to this Mac: link it again from the Mac's Settings",
        )?;
        tokio::task::spawn_blocking(move || {
            let opened = phone.keys.open(purpose, &sealed.data)?;
            {
                let mut replays = phone
                    .replays
                    .lock()
                    .expect("the replays lock isn't poisoned");
                replays.check(&opened, seal::now_ms())?;
                piron_json_file::save_compact(&phone.replays_path, &*replays)?;
            }
            Ok((phone, opened))
        })
        .await?
    }

    fn all(&self) -> Vec<Arc<LinkedPhone>> {
        self.lock().values().cloned().collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<LinkedPhone>>> {
        self.linked.lock().expect("the phones lock isn't poisoned")
    }
}

#[derive(Deserialize)]
struct Call {
    tool: String,
    #[serde(default)]
    args: Value,
    op: Option<String>,
}

#[derive(Deserialize)]
struct WatchRequest {
    chat: String,
}

/// Include slot queueing in CALL_TIMEOUT so even a busy response reaches the relay in time.
pub(crate) async fn answer(
    handler: impl Handler,
    slots: Arc<Semaphore>,
    phone: Arc<LinkedPhone>,
    call: Opened,
) -> Result<String, String> {
    let reply = match serde_json::from_str::<Call>(&call.text) {
        Ok(Call { tool, args, op }) => {
            let run = async move {
                let _slot = slots.acquire_owned().await.map_err(|e| e.to_string())?;
                handler
                    .call(&tool, args)
                    .await
                    .map_err(|e| format!("{e:#}"))
            };
            let tagged = op.is_some();
            let outcome = match op {
                Some(op) => phone.ops.run(op, CALL_TIMEOUT, run).await,
                None => tokio::time::timeout(CALL_TIMEOUT, run).await.ok(),
            };
            match outcome {
                Some(Ok(value)) => json!({ "ok": value }),
                Some(Err(e)) => json!({ "error": e }),
                None if tagged => json!({ "pending": true }),
                None => json!({ "error": "the Mac didn't answer in time" }),
            }
        }
        Err(e) => json!({ "error": format!("a bad call: {e}") }),
    };
    let sealed = phone
        .keys
        .seal(Purpose::Reply(call.nonce), &reply.to_string());
    sealed.map(|(data, _)| data).map_err(|e| format!("{e:#}"))
}

/// One ordered stream bound to the nonce of an authenticated watch.
pub struct Frames {
    id: u64,
    phone: Arc<LinkedPhone>,
    nonce: [u8; 12],
    sent: u64,
    out: mpsc::Sender<Up>,
}

impl Frames {
    pub async fn send(&mut self, payload: Result<impl Serialize, String>) -> bool {
        let encoded = match payload {
            Ok(frame) => serde_json::to_string(&frame).expect("frame serializes"),
            Err(error) => json!({"error": error}).to_string(),
        };
        let frame = self
            .phone
            .keys
            .seal(Purpose::Frame(self.nonce, self.sent), &encoded)
            .map(|(data, _)| data)
            .map_err(|e| format!("{e:#}"));
        self.sent += 1;
        drop(encoded); // Don't retain the plaintext while the frame queue is full.
        self.out
            .send(Up::Frame { id: self.id, frame })
            .await
            .is_ok()
    }
}

pub(crate) async fn watch(
    handler: impl Handler,
    id: u64,
    phone: Arc<LinkedPhone>,
    request: Opened,
    out: mpsc::Sender<Up>,
) {
    let mut revoked = phone.revoked.subscribe();
    let mut frames = Frames {
        id,
        phone,
        nonce: request.nonce,
        sent: 0,
        out,
    };
    let request = match serde_json::from_str::<WatchRequest>(&request.text) {
        Ok(request) => request,
        Err(e) => {
            frames
                .send(Err::<(), _>(format!("a bad request: {e}")))
                .await;
            return;
        }
    };
    let ended = frames.out.clone();
    let unlinked = tokio::select! {
        biased;
        _ = revoked.wait_for(|revoked| *revoked) => true,
        _ = handler.watch(request.chat, frames) => false,
    };
    if unlinked {
        let frame = Err("this phone was unlinked from this Mac".to_owned());
        let _ = ended.send(Up::Frame { id, frame }).await;
    }
}

pub(crate) async fn tell<H: Handler>(
    handler: H,
    phones: Arc<Phones>,
    alert: H::Alert,
) -> Option<Up> {
    let notice = handler.notice(alert).await?;
    let text = serde_json::to_string(&notice).expect("notice serializes");
    let seal = |phone: Arc<LinkedPhone>| {
        let (data, _) = phone.keys.seal(Purpose::Notice, &text)?;
        Ok(Sealed {
            phone: phone.keys.phone.clone(),
            data,
        })
    };
    match phones.all().into_iter().map(seal).collect::<Result<_>>() {
        Ok(notices) => Some(Up::Notify { notices }),
        Err(e) => {
            eprintln!("relay: notification for {}: {e:#}", notice.chat);
            None
        }
    }
}
