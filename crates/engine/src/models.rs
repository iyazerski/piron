use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use anyhow::Result;
use tokio::sync::{Mutex, watch};
use tokio::time::Instant;

use crate::pi::Pi;

const FRESH: Duration = Duration::from_mins(10);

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
    cached: Mutex<Option<(Instant, Sources, Available)>>,
    files: [PathBuf; 3],
    observed: StdMutex<Sources>,
    changes: watch::Sender<u64>,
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

    pub(crate) fn sources(&self) -> Result<Sources> {
        let sources = Sources::read(&self.files)?;
        let mut observed = self.observed.lock().expect("lock poisoned");
        if *observed != sources {
            *observed = sources.clone();
            self.changed();
        }
        Ok(sources)
    }

    pub(crate) fn watches(&self, path: &Path) -> bool {
        self.files.iter().any(|file| file == path)
    }

    pub async fn available(&self) -> Result<Available> {
        let mut cached = self.cached.lock().await;
        let sources = self.sources()?;
        if let Some((at, saved, fetched)) = &*cached
            && *saved == sources
            && at.elapsed() < FRESH
        {
            return Ok(fetched.clone());
        }
        let fetched = Pi::models(&self.program, &self.cwd, self.grace).await?;
        *cached = Some((Instant::now(), sources, fetched.clone()));
        Ok(fetched)
    }

    pub async fn find(&self, id: &str) -> Result<Option<Model>> {
        let available = self.available().await?;
        Ok(available
            .models
            .iter()
            .find(|model| model.id == id)
            .cloned())
    }
}

#[derive(Debug, Clone)]
pub struct Available {
    pub reasoning: String,
    pub models: Arc<Vec<Model>>,
    pub default: Option<String>,
}

/// File identities and write times, without keeping credentials in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sources([Option<(u64, u64, i64, i64)>; 3]);

impl Sources {
    fn read(files: &[PathBuf; 3]) -> Result<Self> {
        let mut revisions = [None; 3];
        for (slot, path) in revisions.iter_mut().zip(files) {
            match std::fs::metadata(path) {
                Ok(meta) => *slot = Some((meta.ino(), meta.len(), meta.mtime(), meta.mtime_nsec())),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(Self(revisions))
    }
}
