use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::session::{Freshness, Summary};

/// The saved index's format. A file in any other format is ignored, and the
/// index is built again from the session files.
const FORMAT: u32 = 6;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Index {
    sessions: BTreeMap<PathBuf, Summary>,
    /// Match the last activity: pi records the same abort for Stop and engine shutdown.
    #[serde(default)]
    interrupted: BTreeMap<String, DateTime<Utc>>,
    /// A session may have several files; the most recently written copy wins.
    #[serde(skip)]
    ids: FxHashMap<String, PathBuf>,
    /// All known file paths per session ID for O(1) re-election.
    #[serde(skip)]
    by_id: FxHashMap<String, SmallVec<[PathBuf; 1]>>,
}

impl PartialEq for Index {
    fn eq(&self, other: &Self) -> bool {
        self.sessions == other.sessions
            && self.ids == other.ids
            && self.interrupted == other.interrupted
    }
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
            ids: FxHashMap::default(),
            by_id: FxHashMap::default(),
        };
        index.ids.reserve(index.sessions.len());
        index.by_id.reserve(index.sessions.len());
        for (path, summary) in &index.sessions {
            index
                .by_id
                .entry(summary.id.clone())
                .or_default()
                .push(path.clone());
            let best = index.ids.get(&summary.id);
            if best.is_none_or(|best| {
                rank(path.as_path(), summary) > rank(best.as_path(), &index.sessions[best])
            }) {
                index.ids.insert(summary.id.clone(), path.clone());
            }
        }
        Ok(index)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        // Borrowed for the write, so saving doesn't copy every row.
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
        for path in &changed {
            self.remove(path);
        }
        let mut to_read = Vec::new();
        for path in files {
            if let Some(summary) = self.sessions.get_mut(&path) {
                let prev_modified = summary.modified();
                match summary.update(&path) {
                    Ok(Freshness::Unchanged) => {}
                    Ok(Freshness::Updated) => {
                        let id = summary.id.clone();
                        self.elect_updated(&path, &id, Some(prev_modified));
                        changed.push(path);
                    }
                    Ok(Freshness::Rewritten) => to_read.push(path),
                    Err(e) if is_not_found(&e) => {
                        if self.remove(&path) {
                            changed.push(path);
                        }
                    }
                    Err(e) => return Err(e),
                }
            } else {
                to_read.push(path);
            }
        }
        if to_read.len() <= 1 {
            for path in to_read {
                let summary = match Summary::read(&path) {
                    Ok(summary) => summary,
                    Err(e) if is_not_found(&e) => None,
                    Err(e) => return Err(e),
                };
                if self.apply_read(&path, summary) {
                    changed.push(path);
                }
            }
        } else {
            let results = read_summaries_parallel(&to_read);
            for (path, result) in to_read.into_iter().zip(results) {
                let summary = match result {
                    Ok(summary) => summary,
                    Err(e) if is_not_found(&e) => None,
                    Err(e) => return Err(e),
                };
                if self.apply_read(&path, summary) {
                    changed.push(path);
                }
            }
        }
        Ok(changed)
    }

    pub fn refresh_file(&mut self, path: &Path) -> Result<bool> {
        let prev_modified = self.sessions.get(path).map(Summary::modified);
        let freshness = match self.sessions.get_mut(path) {
            Some(summary) => summary.update(path),
            None => Ok(Freshness::Rewritten),
        };
        let summary = match freshness {
            Ok(Freshness::Unchanged) => return Ok(false),
            Ok(Freshness::Updated) => {
                let id = self.sessions[path].id.clone();
                self.elect_updated(path, &id, prev_modified);
                return Ok(true);
            }
            Ok(Freshness::Rewritten) => Summary::read(path),
            Err(e) => Err(e),
        };
        let summary = match summary {
            Ok(summary) => summary,
            Err(e) if is_not_found(&e) => None,
            Err(e) => return Err(e),
        };
        Ok(self.apply_read(path, summary))
    }

    fn apply_read(&mut self, path: &Path, summary: Option<Summary>) -> bool {
        match summary {
            Some(summary) => {
                let id = summary.id.clone();
                let same_id_prev = match self.sessions.insert(path.to_owned(), summary) {
                    Some(old) if old.id != id => {
                        self.detach_by_id(&old.id, path);
                        self.elect(&old.id);
                        self.attach_by_id(&id, path);
                        None
                    }
                    Some(old) => Some(old.modified()),
                    None => {
                        self.attach_by_id(&id, path);
                        None
                    }
                };
                self.elect_updated(path, &id, same_id_prev);
                true
            }
            None => self.remove(path),
        }
    }

    fn attach_by_id(&mut self, id: &str, path: &Path) {
        let paths = self.by_id.entry(id.to_owned()).or_default();
        if !paths.iter().any(|existing| existing == path) {
            paths.push(path.to_owned());
        }
    }

    fn detach_by_id(&mut self, id: &str, path: &Path) {
        if let Some(paths) = self.by_id.get_mut(id) {
            paths.retain(|existing| existing != path);
            if paths.is_empty() {
                self.by_id.remove(id);
            }
        }
    }

    fn remove(&mut self, path: &Path) -> bool {
        let Some(old) = self.sessions.remove(path) else {
            return false;
        };
        self.detach_by_id(&old.id, path);
        if self.ids.get(&old.id).is_some_and(|best| best == path) {
            self.elect(&old.id);
        }
        true
    }

    fn elect_updated(&mut self, path: &Path, id: &str, prev_modified: Option<SystemTime>) {
        let summary = &self.sessions[path];
        match self.ids.get(id) {
            Some(best) if best == path => {
                if prev_modified.is_some_and(|prev| summary.modified() < prev) {
                    self.elect(id);
                    return;
                }
                let activity = summary.activity();
                self.clear_interrupted(id, activity);
            }
            Some(best) => {
                if rank(path, summary) > rank(best.as_path(), &self.sessions[best]) {
                    let activity = summary.activity();
                    self.clear_interrupted(id, activity);
                    self.ids.insert(id.to_owned(), path.to_owned());
                }
            }
            None => {
                let activity = summary.activity();
                self.clear_interrupted(id, activity);
                self.ids.insert(id.to_owned(), path.to_owned());
            }
        }
    }

    fn elect(&mut self, id: &str) {
        let best = self.by_id.get(id).and_then(|paths| {
            paths
                .iter()
                .filter_map(|path| self.sessions.get(path).map(|summary| (path, summary)))
                .max_by_key(|(path, summary)| rank(path.as_path(), summary))
        });
        let Some((path, summary)) = best else {
            self.ids.remove(id);
            self.interrupted.remove(id);
            return;
        };
        let activity = summary.activity();
        let path = path.clone();
        self.clear_interrupted(id, activity);
        self.ids.insert(id.to_owned(), path);
    }

    fn clear_interrupted(&mut self, id: &str, activity: DateTime<Utc>) {
        if self.interrupted.get(id).is_some_and(|at| activity > *at) {
            self.interrupted.remove(id);
        }
    }

    pub fn find(&self, id: &str) -> Option<(&Path, &Summary)> {
        let path = self.ids.get(id)?;
        Some((path.as_path(), &self.sessions[path]))
    }

    pub fn chats(&self) -> impl Iterator<Item = (&Path, &Summary)> {
        self.ids
            .values()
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

/// Break modification-time ties by path for deterministic copy selection.
fn rank<'a>(path: &'a Path, summary: &Summary) -> (SystemTime, &'a Path) {
    (summary.modified(), path)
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

fn read_summaries_parallel(paths: &[PathBuf]) -> Vec<Result<Option<Summary>>> {
    let workers = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .min(paths.len())
        .min(4);
    let next = AtomicUsize::new(0);
    let mut slots: Vec<Option<Result<Option<Summary>>>> = (0..paths.len()).map(|_| None).collect();
    std::thread::scope(|scope| {
        let next = &next;
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(move || {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= paths.len() {
                            break;
                        }
                        out.push((i, Summary::read(&paths[i])));
                    }
                    out
                })
            })
            .collect();
        for handle in handles {
            for (i, res) in handle.join().expect("index worker panicked") {
                slots[i] = Some(res);
            }
        }
    });
    slots.into_iter().map(|slot| slot.unwrap()).collect()
}

fn is_not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == ErrorKind::NotFound)
}
