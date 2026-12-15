use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use tokio::sync::watch;
use tokio::task::AbortHandle;

use crate::link::{DEFAULT_RELAY, Link, LinkStatus, Pairing, Phone, SecretStore, Store};
use crate::phones::Phones;
use crate::{Handler, seal, transport};

#[derive(Debug)]
pub struct Client {
    // Serialize startup restore with link edits without blocking status during Keychain prompts.
    store: Mutex<Store>,
    version: &'static str,
    phones: Arc<Phones>,
    tasks: Mutex<Tasks>,
}

#[derive(Debug, Default)]
struct Tasks {
    connection: Option<Task<Phone>>,
    pairing: Option<Task<Pairing>>,
    stopped: bool,
}

// Each task publishes to its own channel so a cancelled task can't overwrite its successor.
#[derive(Debug)]
struct Task<T> {
    handle: AbortHandle,
    status: watch::Receiver<T>,
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

#[derive(Serialize)]
pub struct Status {
    link: Option<Phone>,
    phones: Vec<String>,
    pairing: Option<Pairing>,
    relay: String,
}

impl Client {
    pub fn new(dir: PathBuf, store: SecretStore, version: &'static str) -> Result<Self> {
        Ok(Self {
            phones: Arc::new(Phones::new(dir.join("relay-replays"))?),
            store: Mutex::new(Store {
                dir,
                secrets: store,
            }),
            version,
            tasks: Mutex::default(),
        })
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().expect("the link store isn't poisoned")
    }

    fn tasks(&self) -> MutexGuard<'_, Tasks> {
        self.tasks.lock().expect("the relay lock isn't poisoned")
    }

    pub fn status(&self) -> Status {
        let tasks = self.tasks();
        let link = tasks
            .connection
            .as_ref()
            .map(|task| task.status.borrow().clone());
        let relay = link
            .as_ref()
            .map_or(DEFAULT_RELAY, |phone| &phone.relay)
            .to_owned();
        Status {
            link,
            phones: self.phones.ids(),
            pairing: tasks
                .pairing
                .as_ref()
                .map(|task| task.status.borrow().clone()),
            relay,
        }
    }

    /// Keychain access may prompt or fail, so it must not delay serving the app.
    pub fn restore(self: &Arc<Self>, handler: impl Handler) {
        let client = self.clone();
        tokio::task::spawn_blocking(move || {
            if let Err(e) = client.restore_saved(handler) {
                eprintln!("relay: not connecting the saved link: {e:#}");
            }
        });
    }

    fn restore_saved(&self, handler: impl Handler) -> Result<()> {
        let store = self.store();
        if let Some(link) = store.load()? {
            let mut tasks = self.tasks();
            if !tasks.stopped && tasks.connection.is_none() {
                self.connect(&mut tasks, handler, link)?;
            }
        }
        Ok(())
    }

    pub fn link(self: &Arc<Self>, handler: impl Handler, relay: Option<&str>) -> Result<()> {
        let store = self.store();
        let saved = store.load()?;
        let relay = match (&saved, relay.map(|r| r.trim().trim_end_matches('/'))) {
            (Some(link), Some(other)) if other != link.relay => {
                bail!("this Mac is linked to {}; unlink it first", link.relay)
            }
            (Some(link), _) => link.relay.clone(),
            (None, relay) => relay.unwrap_or(DEFAULT_RELAY).to_owned(),
        };
        transport::socket_url(&relay, "")?;

        let mut tasks = self.tasks();
        ensure!(!tasks.stopped, "the relay client has stopped");
        let (tx, status) = watch::channel(Pairing::Starting);
        let client = self.clone();
        let task = tokio::spawn(async move {
            let token = saved.map(|link| link.token);
            let state = match client.pair(handler, &relay, token, &tx).await {
                Ok(()) => Pairing::Linked,
                Err(e) => {
                    eprintln!("relay: linking a phone: {e:#}");
                    Pairing::Failed {
                        error: e.root_cause().to_string(),
                    }
                }
            };
            tx.send_replace(state);
        });
        tasks.pairing = Some(Task {
            handle: task.abort_handle(),
            status,
        });
        Ok(())
    }

    async fn pair(
        &self,
        handler: impl Handler,
        relay: &str,
        token: Option<String>,
        status: &watch::Sender<Pairing>,
    ) -> Result<()> {
        let secret = seal::new_secret()?;
        let shown = |url, expires_in: u64| {
            let expires_at = seal::now_ms().saturating_add(expires_in.saturating_mul(1000));
            status.send_replace(Pairing::Waiting { url, expires_at });
        };
        let token = match transport::pair(relay, token.as_deref(), &secret, shown).await {
            Err(e) if token.is_some() && transport::is_rejected(&e) => {
                transport::pair(relay, None, &secret, shown).await?
            }
            other => other?,
        };

        let store = self.store();
        let mut tasks = self.tasks();
        // Cancellation can race with receiving the final pairing message.
        if status.is_closed() {
            return Ok(());
        }
        match token {
            Some(token) => {
                let link = Link {
                    relay: relay.to_owned(),
                    token,
                    phones: vec![secret],
                };
                store.save(&link)?;
                self.connect(&mut tasks, handler, link)?;
            }
            None => {
                let mut link = store
                    .load()?
                    .context("this Mac was unlinked while a phone linked")?;
                link.phones.push(secret.clone());
                store.save(&link)?;
                self.phones.add(&secret)?;
            }
        }
        Ok(())
    }

    pub fn stop_pairing(&self) {
        self.tasks().pairing = None;
    }

    pub fn unlink(&self, phone: &str) -> Result<()> {
        let store = self.store();
        let mut tasks = self.tasks();
        let mut link = store.load()?.context("this Mac has no linked phones")?;
        let mut found = None;
        for (i, secret) in link.phones.iter().enumerate() {
            if seal::Keys::derive(secret)?.phone == phone {
                found = Some(i);
                break;
            }
        }
        let at = found.context("this phone isn't linked to this Mac")?;
        link.phones.remove(at);
        if !link.phones.is_empty() {
            store.save(&link)?;
            self.phones.remove(phone);
            return Ok(());
        }
        store.remove()?;
        self.phones.remove(phone);

        tasks.pairing = None;
        tasks.connection = None;
        let version = self.version;
        // The phone shows a Mac the relay keeps as offline until it's removed there.
        tokio::spawn(async move {
            if let Err(e) = transport::forget(&link, version).await {
                eprintln!("relay: the relay may still list this Mac: {e:#}");
            }
        });
        Ok(())
    }

    fn connect(&self, tasks: &mut Tasks, handler: impl Handler, link: Link) -> Result<()> {
        tasks.connection = None;
        self.phones.set(&link.phones)?;
        let (tx, status) = watch::channel(Phone {
            relay: link.relay.clone(),
            status: LinkStatus::Connecting,
            error: None,
        });
        let task = tokio::spawn(transport::run(
            handler,
            self.version,
            link,
            self.phones.clone(),
            tx,
        ));
        tasks.connection = Some(Task {
            handle: task.abort_handle(),
            status,
        });
        Ok(())
    }

    pub fn shutdown(&self) {
        let mut tasks = self.tasks();
        tasks.stopped = true;
        tasks.pairing = None;
        tasks.connection = None;
    }
}
