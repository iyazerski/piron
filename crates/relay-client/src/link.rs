use std::path::PathBuf;

use anyhow::{Context, Result};
#[cfg(target_os = "macos")]
use anyhow::{anyhow, bail};
#[cfg(target_os = "macos")]
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use serde::{Deserialize, Serialize};

#[cfg(windows)]
mod dpapi;

pub const DEFAULT_RELAY: &str = "https://piron.iyazerski.dev";

/// Namespace Keychain accounts by engine folder to isolate development engines.
#[cfg(target_os = "macos")]
const KEYCHAIN_SERVICE: &str = "dev.iyazerski.piron.relay";
#[cfg(target_os = "macos")]
const NOT_FOUND: i32 = -25300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretStore {
    #[cfg(target_os = "macos")]
    Keychain,
    /// The private state file, protected with user-scoped DPAPI on Windows.
    File,
}

pub struct Link {
    pub relay: String,
    pub token: String,
    pub phones: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Phone {
    pub relay: String,
    pub status: LinkStatus,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Pairing {
    Starting,
    #[serde(rename_all = "camelCase")]
    Waiting {
        url: String,
        expires_at: u64,
    },
    Linked,
    Failed {
        error: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkStatus {
    Connecting,
    Connected,
    Rejected,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    relay: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secrets: Option<Secrets>,
}

#[derive(Serialize, Deserialize)]
struct Secrets {
    token: String,
    phones: Vec<String>,
}

#[derive(Debug)]
pub struct Store {
    pub dir: PathBuf,
    pub secrets: SecretStore,
}

impl Store {
    fn path(&self) -> PathBuf {
        self.dir.join("relay.json")
    }

    pub fn load(&self) -> Result<Option<Link>> {
        #[cfg(windows)]
        let saved = dpapi::load(&self.path())?;
        #[cfg(not(windows))]
        let saved = piron_json_file::load::<Saved>(&self.path())?;
        let Some(saved) = saved else {
            return Ok(None);
        };
        let secrets = match self.secrets {
            SecretStore::File => saved.secrets,
            #[cfg(target_os = "macos")]
            SecretStore::Keychain => {
                match get_generic_password(KEYCHAIN_SERVICE, &self.dir.display().to_string()) {
                    Ok(bytes) => Some(
                        serde_json::from_slice(&bytes)
                            .context("the keychain's relay item isn't Piron's")?,
                    ),
                    Err(e) if e.code() == NOT_FOUND => None,
                    Err(e) => bail!("reading the relay secrets from the keychain: {e}"),
                }
            }
        };
        Ok(secrets.map(|secrets| Link {
            relay: saved.relay,
            token: secrets.token,
            phones: secrets.phones,
        }))
    }

    pub fn save(&self, link: &Link) -> Result<()> {
        let secrets = Secrets {
            token: link.token.clone(),
            phones: link.phones.clone(),
        };
        let secrets = match self.secrets {
            SecretStore::File => Some(secrets),
            #[cfg(target_os = "macos")]
            SecretStore::Keychain => {
                let account = self.dir.display().to_string();
                set_generic_password(KEYCHAIN_SERVICE, &account, &serde_json::to_vec(&secrets)?)
                    .map_err(|e| anyhow!("saving the relay secrets in the keychain: {e}"))?;
                None
            }
        };
        let saved = Saved {
            relay: link.relay.clone(),
            secrets,
        };
        #[cfg(windows)]
        return dpapi::save(&self.path(), &saved);
        #[cfg(not(windows))]
        piron_json_file::save_compact(&self.path(), &saved)
    }

    pub fn remove(&self) -> Result<()> {
        let path = self.path();
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("removing {}", path.display()));
            }
            _ => {}
        }
        match self.secrets {
            SecretStore::File => {}
            #[cfg(target_os = "macos")]
            SecretStore::Keychain => {
                match delete_generic_password(KEYCHAIN_SERVICE, &self.dir.display().to_string()) {
                    Err(e) if e.code() != NOT_FOUND => {
                        bail!("removing the relay secrets from the keychain: {e}")
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}
