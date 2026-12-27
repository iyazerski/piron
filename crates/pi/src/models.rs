use std::io::ErrorKind;
use std::num::NonZeroU32;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use anyhow::Result;
use tokio::sync::{Mutex, watch};
use tokio::time::Instant;

use crate::{Options, Pi};

const FRESH: Duration = Duration::from_mins(10);

/// Chats and sidecars pass the same initial value to the context-window extension.
/// An empty value clears any override inherited from the parent process.
pub fn context_window_env(limit: Option<NonZeroU32>) -> (String, String) {
    (
        "PIRON_CONTEXT_WINDOW_LIMIT".to_owned(),
        limit.map(|value| value.to_string()).unwrap_or_default(),
    )
}

/// pi's thinking levels, in order (`getSupportedThinkingLevels` in pi-ai).
pub(crate) const THINKING_LEVELS: [&str; 7] =
    ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub context_window: Option<u64>,
    pub levels: Vec<String>,
}

#[derive(Debug)]
pub struct Catalog {
    program: PathBuf,
    /// Use a folder without project settings when discovering global models.
    cwd: PathBuf,
    grace: Duration,
    /// Concurrent catalog requests share one pi process.
    cached: Mutex<Option<Cached>>,
    files: [PathBuf; 3],
    observed: StdMutex<Sources>,
    changes: watch::Sender<u64>,
}

#[derive(Debug)]
struct Cached {
    at: Instant,
    sources: Sources,
    native: Available,
    override_models: Option<(u64, Available)>,
}

impl Cached {
    fn available(&mut self, limit: Option<u64>) -> Available {
        let Some(limit) = limit else {
            return self.native.clone();
        };
        if let Some((size, models)) = &self.override_models
            && *size == limit
        {
            return models.clone();
        }
        // Keep pi's windows intact so clearing the setting doesn't need another pi process.
        let mut available = self.native.clone();
        for model in Arc::make_mut(&mut available.models) {
            model.context_window = Some(limit);
        }
        self.override_models = Some((limit, available.clone()));
        available
    }
}

impl Catalog {
    pub fn new(program: PathBuf, cwd: PathBuf, agent: &Path, grace: Duration) -> Result<Self> {
        let files = ["auth.json", "models.json", "settings.json"].map(|name| agent.join(name));
        let observed = Sources::read(&files)?;
        Ok(Self {
            program,
            cwd,
            grace,
            cached: Mutex::new(None),
            files,
            observed: StdMutex::new(observed),
            changes: watch::channel(0).0,
        })
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Tells subscribers to list the models again, as when the picked chat models change.
    pub fn changed(&self) {
        self.changes.send_modify(|revision| *revision += 1);
    }

    pub fn sources(&self) -> Result<Sources> {
        let sources = Sources::read(&self.files)?;
        let mut observed = self.observed.lock().expect("lock poisoned");
        if *observed != sources {
            *observed = sources.clone();
            self.changed();
        }
        Ok(sources)
    }

    pub fn watches(&self, path: &Path) -> bool {
        self.files.iter().any(|file| file == path)
    }

    pub async fn available(&self, limit: Option<u64>) -> Result<Available> {
        let mut cached = self.cached.lock().await;
        let sources = self.sources()?;
        if let Some(saved) = &mut *cached
            && saved.sources == sources
            && saved.at.elapsed() < FRESH
        {
            return Ok(saved.available(limit));
        }
        let options = Options::probe(&self.program, &self.cwd);
        let native = Pi::models(&options, self.grace).await?;
        let saved = cached.insert(Cached {
            at: Instant::now(),
            sources,
            native,
            override_models: None,
        });
        Ok(saved.available(limit))
    }
}

#[derive(Debug, Clone)]
pub struct Available {
    pub reasoning: String,
    pub models: Arc<Vec<Model>>,
    pub default: Option<String>,
}

impl Available {
    pub fn find(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|model| model.id == id)
    }
}

/// File identities and write times, without keeping credentials in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sources([Option<(u64, u64, std::time::SystemTime)>; 3]);

impl Sources {
    fn read(files: &[PathBuf; 3]) -> Result<Self> {
        let mut revisions = [None; 3];
        for (slot, path) in revisions.iter_mut().zip(files) {
            match std::fs::metadata(path) {
                Ok(meta) => {
                    #[cfg(windows)]
                    let identity = meta.creation_time();
                    #[cfg(unix)]
                    let identity = meta.ino();
                    *slot = Some((identity, meta.len(), meta.modified()?));
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(Self(revisions))
    }
}
