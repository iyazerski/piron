use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::session::{Freshness, Summary};

/// The saved index's format. A file in any other format is ignored, and the
/// index is built again from the session files.
const FORMAT: u32 = 6;

#[derive(Debug, Default, Clone)]
pub struct Index {
    sessions: BTreeMap<PathBuf, Summary>,
    /// Match the last activity: pi records the same abort for Stop and engine shutdown.
    interrupted: BTreeMap<String, DateTime<Utc>>,
    /// The newest copy is first, with path as a deterministic tie-breaker.
    by_id: FxHashMap<String, SmallVec<[PathBuf; 1]>>,
}

impl Index {
    pub fn load(path: &Path) -> Result<Self> {
        #[derive(Deserialize)]
        struct Saved {
            format: u32,
            #[serde(default)]
            sessions: BTreeMap<PathBuf, Summary>,
            #[serde(default)]
            interrupted: BTreeMap<String, DateTime<Utc>>,
        }
        #[derive(Deserialize)]
        struct Probe {
            format: Option<u32>,
        }
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let saved = match serde_json::from_slice::<Saved>(&bytes) {
            Ok(saved) if saved.format == FORMAT => saved,
            Ok(_) => return Ok(Self::default()),
            Err(err) => {
                if serde_json::from_slice::<Probe>(&bytes)
                    .is_ok_and(|probe| probe.format != Some(FORMAT))
                {
                    return Ok(Self::default());
                }
                return Err(err).with_context(|| format!("parsing {}", path.display()));
            }
        };
        let mut index = Self {
            sessions: saved.sessions,
            interrupted: saved.interrupted,
            by_id: FxHashMap::default(),
        };
        index.by_id.reserve(index.sessions.len());
        for (path, summary) in &index.sessions {
            index
                .by_id
                .entry(summary.id.clone())
                .or_default()
                .push(path.clone());
        }
        for paths in index.by_id.values_mut() {
            select_newest(&index.sessions, paths, &mut index.interrupted);
        }
        Ok(index)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        #[derive(Serialize)]
        struct SavedRef<'a> {
            format: u32,
            sessions: &'a BTreeMap<PathBuf, Summary>,
            interrupted: &'a BTreeMap<String, DateTime<Utc>>,
        }
        piron_json_file::save_compact(
            path,
            &SavedRef {
                format: FORMAT,
                sessions: &self.sessions,
                interrupted: &self.interrupted,
            },
        )
    }

    pub fn refresh(&mut self, sessions_dir: &Path) -> Result<Vec<PathBuf>> {
        let files = session_files(sessions_dir)?;
        let mut changed: Vec<PathBuf> = self
            .sessions
            .keys()
            .filter(|path| files.binary_search(path).is_err())
            .cloned()
            .collect();
        // Index moved files before removing their old paths so interruption marks survive.
        let missing = changed.len();
        let mut to_read = Vec::new();
        for path in files {
            match self.update(&path)? {
                Freshness::Unchanged => {}
                Freshness::Updated => changed.push(path),
                Freshness::Rewritten => to_read.push(path),
            }
        }
        let results = read_summaries(&to_read);
        for (path, result) in to_read.into_iter().zip(results) {
            if self.apply_read(&path, result)? {
                changed.push(path);
            }
        }
        for path in &changed[..missing] {
            self.remove(path);
        }
        Ok(changed)
    }

    pub fn refresh_file(&mut self, path: &Path) -> Result<bool> {
        match self.update(path)? {
            Freshness::Unchanged => Ok(false),
            Freshness::Updated => Ok(true),
            Freshness::Rewritten => self.apply_read(path, Summary::read(path)),
        }
    }

    fn update(&mut self, path: &Path) -> Result<Freshness> {
        let Some(summary) = self.sessions.get_mut(path) else {
            return Ok(Freshness::Rewritten);
        };
        match summary.update(path) {
            Ok(Freshness::Updated) => {
                let paths = self.by_id.get_mut(&summary.id).expect("indexed session");
                select_newest(&self.sessions, paths, &mut self.interrupted);
                Ok(Freshness::Updated)
            }
            Err(e) if is_not_found(&e) => {
                self.remove(path);
                Ok(Freshness::Updated)
            }
            other => other,
        }
    }

    fn apply_read(&mut self, path: &Path, result: Result<Option<Summary>>) -> Result<bool> {
        let summary = match result {
            Ok(Some(summary)) => summary,
            Ok(None) => return Ok(self.remove(path)),
            Err(e) if is_not_found(&e) => return Ok(self.remove(path)),
            Err(e) => return Err(e),
        };
        if self
            .sessions
            .get(path)
            .is_some_and(|old| old.id != summary.id)
        {
            self.remove(path);
        }
        let paths = self.by_id.entry(summary.id.clone()).or_default();
        if self.sessions.insert(path.to_owned(), summary).is_none() {
            paths.push(path.to_owned());
        }
        select_newest(&self.sessions, paths, &mut self.interrupted);
        Ok(true)
    }

    fn remove(&mut self, path: &Path) -> bool {
        let Some(old) = self.sessions.remove(path) else {
            return false;
        };
        let id = &old.id;
        let paths = self.by_id.get_mut(id).expect("indexed session");
        paths.retain(|existing| existing != path);
        if paths.is_empty() {
            self.by_id.remove(id);
            self.interrupted.remove(id);
        } else {
            select_newest(&self.sessions, paths, &mut self.interrupted);
        }
        true
    }

    pub fn find(&self, id: &str) -> Option<(&Path, &Summary)> {
        let path = &self.by_id.get(id)?[0];
        Some((path.as_path(), &self.sessions[path]))
    }

    pub fn chats(&self) -> impl Iterator<Item = (&Path, &Summary)> {
        self.by_id
            .values()
            .map(|paths| &paths[0])
            .map(|path| (path.as_path(), &self.sessions[path]))
    }

    pub fn get(&self, path: &Path) -> Option<&Summary> {
        self.sessions.get(path)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Path, &Summary)> {
        self.sessions
            .iter()
            .map(|(path, summary)| (path.as_path(), summary))
    }

    pub fn is_interrupted(&self, id: &str) -> bool {
        self.interrupted.contains_key(id)
    }

    pub fn set_interrupted(&mut self, id: &str) {
        if let Some((_, summary)) = self.find(id) {
            let at = summary.activity();
            self.interrupted.insert(id.to_owned(), at);
        }
    }

    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }
}

fn select_newest(
    sessions: &BTreeMap<PathBuf, Summary>,
    paths: &mut [PathBuf],
    interrupted: &mut BTreeMap<String, DateTime<Utc>>,
) {
    if paths.len() > 1 {
        let (best, _) = paths
            .iter()
            .enumerate()
            .max_by_key(|(_, path)| (sessions[*path].modified(), *path))
            .unwrap();
        paths.swap(0, best);
    }
    if !interrupted.is_empty() {
        let winner = &sessions[&paths[0]];
        if interrupted
            .get(&winner.id)
            .is_some_and(|at| winner.activity() > *at)
        {
            interrupted.remove(&winner.id);
        }
    }
}

pub fn is_session_file(sessions_dir: &Path, path: &Path) -> bool {
    let folder = path.parent();
    folder.and_then(Path::parent) == Some(sessions_dir)
        && path.extension().is_some_and(|ext| ext == "jsonl")
}

pub(crate) fn session_files(sessions_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let reading = || format!("reading {}", sessions_dir.display());
    let dirs = match std::fs::read_dir(sessions_dir) {
        Ok(dirs) => dirs,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(files),
        Err(e) => return Err(e).with_context(reading),
    };
    for dir in dirs {
        let dir = dir.with_context(reading)?;
        if !dir.file_type().with_context(reading)?.is_dir() {
            continue;
        }
        let entries = match std::fs::read_dir(dir.path()) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(reading),
        };
        for entry in entries {
            let path = entry.with_context(reading)?.path();
            if path.extension().is_some_and(|ext| ext == "jsonl") {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn read_summaries(paths: &[PathBuf]) -> Vec<Result<Option<Summary>>> {
    if paths.len() <= 1 {
        return paths.iter().map(|path| Summary::read(path)).collect();
    }
    let workers = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .min(paths.len())
        .min(4);
    let mut slots: Vec<_> = (0..paths.len()).map(|_| None).collect();
    let pending = Mutex::new(paths.iter().zip(&mut slots));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let job = pending.lock().expect("index queue poisoned").next();
                    let Some((path, slot)) = job else { break };
                    *slot = Some(Summary::read(path));
                }
            });
        }
    });
    slots.into_iter().map(Option::unwrap).collect()
}

fn is_not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == ErrorKind::NotFound)
}
