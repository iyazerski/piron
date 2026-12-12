use anyhow::{Context, Result, bail};

use super::Engine;
use crate::relay::{self, DEFAULT_RELAY, Link, LinkStatus, Pairing, Phone};
use crate::seal;

impl Engine {
    pub fn phone(&self) -> Option<Phone> {
        self.0.phone.borrow().clone()
    }

    pub fn linked_phones(&self) -> Vec<String> {
        self.0.phones.ids()
    }

    pub fn pairing(&self) -> Option<Pairing> {
        self.0.pairing.borrow().clone()
    }

    pub fn relay(&self) -> String {
        self.phone()
            .map_or_else(|| DEFAULT_RELAY.to_owned(), |phone| phone.relay)
    }

    pub fn link_phone(&self, relay: Option<&str>) -> Result<()> {
        let saved = Link::load(&self.0.config.state_dir, self.0.config.secrets)?;
        let relay = match (&saved, relay.map(|r| r.trim().trim_end_matches('/'))) {
            (Some(link), Some(other)) if other != link.relay => {
                bail!("this Mac is linked to {}; unlink it first", link.relay)
            }
            (Some(link), _) => link.relay.clone(),
            (None, relay) => relay.unwrap_or(DEFAULT_RELAY).to_owned(),
        };
        relay::socket_url(&relay, "")?;
        let mut pairing = self
            .0
            .pairing_task
            .lock()
            .expect("the pairing lock isn't poisoned");
        if let Some(task) = pairing.take() {
            task.abort();
        }
        self.0.pairing.send_replace(Some(Pairing::Starting));
        let engine = self.clone();
        let task = tokio::spawn(async move {
            let token = saved.map(|link| link.token);
            let state = match engine.pair(&relay, token).await {
                Ok(()) => Pairing::Linked,
                Err(e) => {
                    eprintln!("relay: linking a phone: {e:#}");
                    Pairing::Failed {
                        error: e.root_cause().to_string(),
                    }
                }
            };
            engine.0.pairing.send_replace(Some(state));
        });
        *pairing = Some(task.abort_handle());
        Ok(())
    }

    async fn pair(&self, relay: &str, token: Option<String>) -> Result<()> {
        let secret = seal::new_secret()?;
        let shown = |url, expires_in: u64| {
            let expires_in = i64::try_from(expires_in).unwrap_or(i64::MAX / 2_000);
            let expires_at = chrono::Utc::now().timestamp_millis() + expires_in * 1000;
            self.0
                .pairing
                .send_replace(Some(Pairing::Waiting { url, expires_at }));
        };
        let token = match relay::pair(relay, token.as_deref(), &secret, shown).await {
            Err(e) if token.is_some() && relay::is_rejected(&e) => {
                relay::pair(relay, None, &secret, shown).await?
            }
            other => other?,
        };
        let config = &self.0.config;
        // Pair completion and per-phone unlink both rewrite the same Keychain item.
        let _links = self
            .0
            .phone_links
            .lock()
            .expect("the phone links lock isn't poisoned");
        match token {
            Some(token) => {
                let link = Link {
                    relay: relay.to_owned(),
                    token,
                    phones: vec![secret],
                };
                link.save(&config.state_dir, config.secrets)?;
                self.connect(link)?;
            }
            None => {
                let mut link = Link::load(&config.state_dir, config.secrets)?
                    .context("this Mac was unlinked while a phone linked")?;
                link.phones.push(secret.clone());
                link.save(&config.state_dir, config.secrets)?;
                self.0.phones.add(&secret)?;
            }
        }
        Ok(())
    }

    pub fn stop_pairing(&self) {
        let task = self
            .0
            .pairing_task
            .lock()
            .expect("the pairing lock isn't poisoned")
            .take();
        if let Some(task) = task {
            task.abort();
        }
        self.0.pairing.send_replace(None);
    }

    pub fn unlink_phone(&self, phone: &str) -> Result<()> {
        let _links = self
            .0
            .phone_links
            .lock()
            .expect("the phone links lock isn't poisoned");
        let config = &self.0.config;
        let mut link = Link::load(&config.state_dir, config.secrets)?
            .context("this Mac has no linked phones")?;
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
            link.save(&config.state_dir, config.secrets)?;
            self.0.phones.remove(phone);
            return Ok(());
        }
        Link::remove(&config.state_dir, config.secrets)?;
        self.0.phones.remove(phone);
        self.stop_pairing();
        self.disconnect();
        // The phone shows a Mac the relay keeps as offline until it's removed there.
        tokio::spawn(async move {
            if let Err(e) = relay::forget(&link).await {
                eprintln!("relay: the relay may still list this Mac: {e:#}");
            }
        });
        Ok(())
    }

    /// Keychain access may prompt or fail, so it must not delay serving the app.
    pub(super) async fn reconnect(self) {
        let (dir, store) = (self.0.config.state_dir.clone(), self.0.config.secrets);
        let loaded = tokio::task::spawn_blocking(move || Link::load(&dir, store)).await;
        let connected = match loaded {
            Ok(Ok(Some(link))) => {
                let _links = self
                    .0
                    .phone_links
                    .lock()
                    .expect("the phone links lock isn't poisoned");
                self.connect(link)
            }
            Ok(Ok(None)) => Ok(()),
            Ok(Err(e)) => Err(e),
            Err(e) => Err(e.into()),
        };
        if let Err(e) = connected {
            eprintln!("relay: not connecting the saved link: {e:#}");
        }
    }

    fn connect(&self, link: Link) -> Result<()> {
        let mut relay = self.0.relay.lock().expect("the relay lock isn't poisoned");
        if let Some(task) = relay.take() {
            task.abort();
        }
        self.0.phone.send_replace(None);
        if self.state().stopping {
            return Ok(());
        }
        self.0.phones.set(&link.phones)?;
        self.0.phone.send_replace(Some(Phone {
            relay: link.relay.clone(),
            status: LinkStatus::Connecting,
            error: None,
        }));
        let run = relay::run(
            self.clone(),
            link,
            self.0.phones.clone(),
            self.0.phone.clone(),
        );
        let task = tokio::spawn(run);
        *relay = Some(task.abort_handle());
        Ok(())
    }

    pub(super) fn disconnect(&self) {
        let task = self
            .0
            .relay
            .lock()
            .expect("the relay lock isn't poisoned")
            .take();
        if let Some(task) = task {
            task.abort();
        }
        self.0.phone.send_replace(None);
    }
}
