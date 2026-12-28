//! What each run changed, kept per chat so its diffs outlive commits and later edits.
//!
//! Snapshots read the repository through a private index and object store, so they never change
//! its state. A run copies the blobs it changed into its chat's own object store.

use std::collections::{BTreeMap, BTreeSet, HashMap, btree_map};
#[cfg(unix)]
use std::ffi::OsStr;
use std::ffi::OsString;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::git_command;

const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(10);
/// Skip oversized files rather than hashing them on the send path.
const FILE_LIMIT: u64 = 10 * 1024 * 1024;
const PATCH_LIMIT: usize = 1024 * 1024;
/// The most the saved chats may take on disk; the least recently changed go first.
const BUDGET: u64 = 100 * 1024 * 1024;
/// `git diff-tree --raw`'s mode for a side where the path doesn't exist.
const ABSENT: &str = "000000";
/// A submodule's commit, which isn't in the store.
const GITLINK: &str = "160000";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diff {
    pub patch: String,
    pub files: Vec<File>,
    pub additions: u64,
    pub deletions: u64,
    /// The patch stops at its limit, so it leaves files or lines out.
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub path: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub files: usize,
    pub additions: u64,
    pub deletions: u64,
}

/// What one run changed, saved as `<session id>/<key>.json`, with its blobs in `<session id>/git`.
#[derive(Debug, Serialize, Deserialize)]
pub struct Run {
    changes: BTreeMap<String, Change>,
    additions: u64,
    deletions: u64,
}

impl From<&Run> for Counts {
    fn from(run: &Run) -> Self {
        Self {
            files: run.changes.len(),
            additions: run.additions,
            deletions: run.deletions,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Change {
    before: Option<Entry>,
    after: Option<Entry>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    mode: String,
    oid: String,
}

#[derive(Debug)]
struct Scratch(PathBuf);

impl Scratch {
    fn new(runs: &Path) -> Result<Self> {
        let dir = runs.join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(dir.join("objects"))
            .with_context(|| format!("creating {}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0)
            && e.kind() != ErrorKind::NotFound
        {
            eprintln!("removing {}: {e}", self.0.display());
        }
    }
}

/// Git commands that write to a scratch object store, never to the repository or a chat's store.
#[derive(Debug)]
struct Git {
    scratch: Scratch,
    dir: PathBuf,
    /// Whether `dir` is a chat's bare store, not a working tree.
    bare: bool,
    /// Where to read the objects that aren't in the scratch store.
    alternates: OsString,
}

impl Git {
    fn in_repo(repo: &Repo, scratch: Scratch, extra: &[&Path]) -> Self {
        Self {
            scratch,
            dir: repo.top.clone(),
            bare: false,
            alternates: alternate_dirs(&[&[repo.objects.as_path()], extra].concat()),
        }
    }

    fn in_store(store: PathBuf, scratch: Scratch) -> Self {
        Self {
            scratch,
            alternates: alternate_dirs(&[&store.join("objects")]),
            dir: store,
            bare: true,
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = git_command(&self.dir);
        // The user's fsmonitor hook would run, and quoting would mangle paths.
        command
            .args(["-c", "core.fsmonitor=false", "-c", "core.quotePath=false"])
            .args(args)
            .env("GIT_OBJECT_DIRECTORY", self.scratch.0.join("objects"))
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.alternates)
            .env("GIT_LITERAL_PATHSPECS", "1");
        if self.bare {
            command.env("GIT_DIR", &self.dir);
        }
        command
    }
}

/// Two trees to compare.
struct Trees {
    git: Git,
    before: String,
    after: String,
}

/// The working tree as a run starts, in a private object store that lasts until the run is saved.
#[derive(Debug, Clone)]
pub struct Snapshot(Arc<SnapshotInner>);

#[derive(Debug)]
struct SnapshotInner {
    repo: Repo,
    git: Git,
    tree: String,
}

impl Snapshot {
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// A run that hasn't settled yet, used to preview its changes alongside saved runs.
#[derive(Debug, Clone)]
pub struct Live {
    pub before: Snapshot,
    pub key: Option<i64>,
}

#[derive(Debug)]
struct Repo {
    top: PathBuf,
    index: PathBuf,
    objects: PathBuf,
}

#[derive(Debug, Default)]
struct Cache {
    /// By session id, so a chat view doesn't parse every run.
    runs: HashMap<String, BTreeMap<i64, Counts>>,
    chats: HashMap<String, Counts>,
    /// Don't cache counts if a run was saved or removed during the read.
    revision: u64,
}

#[derive(Debug)]
pub struct Turns {
    dir: PathBuf,
    cache: Mutex<Cache>,
}

impl Turns {
    pub fn new(dir: PathBuf) -> Result<Self> {
        let runs = dir.join("runs");
        match std::fs::remove_dir_all(&runs) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("removing {}", runs.display()));
            }
            _ => {}
        }
        Ok(Self {
            dir,
            cache: Mutex::default(),
        })
    }

    pub async fn before(&self, cwd: &Path) -> Result<Option<Snapshot>> {
        let Some(repo) = repo(cwd).await else {
            return Ok(None);
        };
        let git = Git::in_repo(&repo, self.scratch()?, &[]);
        let tree = tree(&repo, &git).await?;
        Ok(Some(Snapshot(Arc::new(SnapshotInner { repo, git, tree }))))
    }

    pub async fn after(&self, session: &str, before: &Snapshot) -> Result<Run> {
        let SnapshotInner { repo, git, tree } = &*before.0;
        let git = Git::in_repo(repo, self.scratch()?, &[&git.scratch.0.join("objects")]);
        let trees = Trees {
            before: tree.clone(),
            after: self::tree(repo, &git).await?,
            git,
        };
        let changes = changes(&trees).await?;
        let counts = numstat(&trees, None).await?;
        if !changes.is_empty() {
            let store = self.store(session)?;
            if !store.join("HEAD").exists() {
                let mut init = git_command(&self.dir);
                init.args(["init", "--bare", "--quiet", "--template="])
                    .arg(&store);
                run(init, &[], None).await?;
            }
            let blobs: BTreeSet<&str> = changes
                .values()
                .flat_map(|change| [&change.before, &change.after])
                .flatten()
                .filter(|entry| entry.mode != GITLINK)
                .map(|entry| entry.oid.as_str())
                .collect();
            if !blobs.is_empty() {
                let list: String = blobs.into_iter().flat_map(|oid| [oid, "\n"]).collect();
                let mut pack = trees.git.command(&["pack-objects", "--quiet"]);
                pack.arg(store.join("objects/pack/pack"));
                run(pack, &[], Some(list.into_bytes())).await?;
            }
        }
        Ok(Run {
            changes,
            additions: counts.additions,
            deletions: counts.deletions,
        })
    }

    pub fn save(&self, session: &str, key: i64, run: &Run) -> Result<()> {
        let path = self.path(session, key)?;
        let dir = path
            .parent()
            .expect("a run's file is in its session's folder");
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        piron_json_file::save_compact(&path, run)?;
        {
            let mut cache = self.lock();
            cache.revision += 1;
            cache.chats.remove(session);
            // Unloaded counts stay unloaded, so the next read finds every run.
            if let Some(runs) = cache.runs.get_mut(session) {
                runs.insert(key, Counts::from(run));
            }
        }
        if let Err(e) = self.prune(session) {
            eprintln!("pruning saved runs: {e:#}");
        }
        Ok(())
    }

    pub async fn load(&self, session: &str, key: i64) -> Result<Option<Diff>> {
        let Some(run) = piron_json_file::load::<Run>(&self.path(session, key)?)? else {
            return Ok(None);
        };
        let trees = self.trees(session, &run.changes).await?;
        compare(trees.as_ref()).await.map(Some)
    }

    /// Every run's changes in one diff: each path from before its first run to after its last.
    pub async fn chat(&self, session: &str, live: Option<&Live>) -> Result<Diff> {
        let trees = match live {
            Some(live) => self.preview(session, live).await?,
            None => None,
        };
        let trees = match trees {
            Some(trees) => Some(trees),
            None => {
                let changes = net(self.saved_runs(session)?);
                self.trees(session, &changes).await?
            }
        };
        compare(trees.as_ref()).await
    }

    pub async fn chat_counts(&self, session: &str, live: Option<&Live>) -> Result<Counts> {
        if let Some(live) = live
            && let Some(trees) = self.preview(session, live).await?
        {
            return numstat(&trees, None).await;
        }

        // Look in the cache only after the preview, since a run may be saved during it.
        let revision = {
            let cache = self.lock();
            if let Some(counts) = cache.chats.get(session) {
                return Ok(*counts);
            }
            cache.revision
        };
        let changes = net(self.saved_runs(session)?);
        let counts = match self.trees(session, &changes).await? {
            Some(trees) => numstat(&trees, None).await?,
            None => Counts::default(),
        };
        let mut cache = self.lock();
        if cache.revision == revision {
            cache.chats.insert(session.to_owned(), counts);
        }
        Ok(counts)
    }

    pub fn counts(&self, session: &str) -> Result<BTreeMap<i64, Counts>> {
        let revision = {
            let cache = self.lock();
            if let Some(counts) = cache.runs.get(session) {
                return Ok(counts.clone());
            }
            cache.revision
        };
        let mut counts = BTreeMap::new();
        for (key, path) in runs(&self.dir.join(checked(session)?))? {
            if let Some(run) = piron_json_file::load::<Run>(&path)? {
                counts.insert(key, Counts::from(&run));
            }
        }
        let mut cache = self.lock();
        if cache.revision == revision {
            cache.runs.insert(session.to_owned(), counts.clone());
        }
        Ok(counts)
    }

    /// Restore every file in a saved run (or the chat's net diff) to its pre-change state.
    pub async fn undo(&self, session: &str, cwd: &Path, key: Option<i64>) -> Result<usize> {
        let Some(repo) = repo(cwd).await else {
            bail!("this chat's folder isn't a git repository");
        };
        let changes = match key {
            Some(key) => {
                let Some(run) = piron_json_file::load::<Run>(&self.path(session, key)?)? else {
                    bail!("this run's changes weren't kept");
                };
                run.changes
            }
            None => net(self.saved_runs(session)?),
        };
        if changes.is_empty() {
            if key.is_none() {
                self.forget(session)?;
            }
            return Ok(0);
        }

        // Validate every path and read all blobs before touching the working tree.
        let store = self.store(session)?;
        let has_store = store.join("HEAD").exists();
        let git = Git::in_store(store, self.scratch()?);
        let mut to_remove = Vec::new();
        let mut to_restore = Vec::new();
        for (path, change) in changes {
            check_rel_path(&path)?;
            let is_submodule =
                |side: &Option<Entry>| side.as_ref().is_some_and(|e| e.mode == GITLINK);
            if is_submodule(&change.before) || is_submodule(&change.after) {
                bail!("can't undo submodule change at `{path}`");
            }
            match change.before {
                Some(entry) => {
                    if !has_store {
                        bail!("saved blobs for this chat are no longer available");
                    }
                    let bytes = run_bytes(git.command(&["cat-file", "blob"]), &[&entry.oid], None)
                        .await
                        .with_context(|| format!("reading saved contents of {path}"))?;
                    to_restore.push((path, entry.mode, bytes));
                }
                None => to_remove.push(path),
            }
        }
        let count = to_remove.len() + to_restore.len();
        let top = repo.top;
        tokio::task::spawn_blocking(move || apply_undo(&top, to_remove, to_restore)).await??;

        match key {
            Some(key) => {
                let path = self.path(session, key)?;
                match std::fs::remove_file(&path) {
                    Err(e) if e.kind() != ErrorKind::NotFound => {
                        return Err(e).with_context(|| format!("removing {}", path.display()));
                    }
                    _ => {}
                }
                if runs(&self.dir.join(checked(session)?))?.is_empty() {
                    self.forget(session)?;
                } else {
                    self.uncache(session);
                }
            }
            None => self.forget(session)?,
        }
        Ok(count)
    }

    pub fn forget(&self, session: &str) -> Result<()> {
        let dir = self.dir.join(checked(session)?);
        let removed = std::fs::remove_dir_all(&dir);
        self.uncache(session);
        match removed {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                Err(e).with_context(|| format!("removing {}", dir.display()))
            }
            _ => Ok(()),
        }
    }

    /// Drop whole chats, since their runs share one store, but never the one just saved.
    fn prune(&self, keep: &str) -> Result<()> {
        let mut saved: Vec<(SystemTime, u64, String, PathBuf)> = Vec::new();
        for session in read_dir(&self.dir)? {
            let Some(name) = session
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned)
            else {
                continue;
            };
            if name == "runs" || !session.is_dir() {
                continue;
            }
            let (len, modified) = usage(&session)?;
            saved.push((modified, len, name, session));
        }
        let mut total: u64 = saved.iter().map(|chat| chat.1).sum();
        saved.sort_by_key(|chat| chat.0);
        for (_, len, session, dir) in saved {
            if total <= BUDGET {
                break;
            }
            if session == keep {
                continue;
            }
            std::fs::remove_dir_all(&dir).with_context(|| format!("removing {}", dir.display()))?;
            self.uncache(&session);
            total -= len;
        }
        Ok(())
    }

    /// What each saved run changed, oldest first.
    fn saved_runs(&self, session: &str) -> Result<Vec<BTreeMap<String, Change>>> {
        let mut paths = runs(&self.dir.join(checked(session)?))?;
        paths.sort_by_key(|(key, _)| *key);
        let mut out = Vec::new();
        for (_, path) in paths {
            out.extend(piron_json_file::load::<Run>(&path)?.map(|run| run.changes));
        }
        Ok(out)
    }

    /// The saved runs plus the live one. `None` if the live run is saved or changed nothing yet.
    async fn preview(&self, session: &str, live: &Live) -> Result<Option<Trees>> {
        if let Some(key) = live.key
            && self.path(session, key)?.exists()
        {
            return Ok(None);
        }
        let SnapshotInner { repo, git, tree } = &*live.before.0;
        let live_objects = git.scratch.0.join("objects");
        let saved_objects = self.store(session)?.join("objects");
        let mut objects = vec![live_objects.as_path()];
        if saved_objects.exists() {
            objects.push(&saved_objects);
        }
        let git = Git::in_repo(repo, self.scratch()?, &objects);
        let current = live_tree(repo, &git).await?;
        if *tree == current {
            return Ok(None);
        }
        let trees = Trees {
            git,
            before: tree.clone(),
            after: current,
        };
        let mut runs = self.saved_runs(session)?;
        if runs.is_empty() {
            return Ok(Some(trees));
        }
        runs.push(changes(&trees).await?);
        write_pair(trees.git, &net(runs)).await.map(Some)
    }

    /// Trees of just the changed paths. `None` if there are none, as the chat may have no store.
    async fn trees(
        &self,
        session: &str,
        changes: &BTreeMap<String, Change>,
    ) -> Result<Option<Trees>> {
        if changes.is_empty() {
            return Ok(None);
        }
        let git = Git::in_store(self.store(session)?, self.scratch()?);
        write_pair(git, changes).await.map(Some)
    }

    fn scratch(&self) -> Result<Scratch> {
        Scratch::new(&self.dir.join("runs"))
    }

    fn store(&self, session: &str) -> Result<PathBuf> {
        Ok(self.dir.join(checked(session)?).join("git"))
    }

    fn path(&self, session: &str, key: i64) -> Result<PathBuf> {
        Ok(self.dir.join(checked(session)?).join(format!("{key}.json")))
    }

    fn uncache(&self, session: &str) {
        let mut cache = self.lock();
        cache.revision += 1;
        cache.runs.remove(session);
        cache.chats.remove(session);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Cache> {
        self.cache.lock().expect("lock poisoned")
    }
}

#[cfg(windows)]
fn alternate_dirs(dirs: &[&Path]) -> OsString {
    let mut list = OsString::new();
    for (i, dir) in dirs.iter().enumerate() {
        if i > 0 {
            list.push(";");
        }
        if dir.as_os_str().as_encoded_bytes().contains(&b';') {
            list.push(format!(r#""{}""#, dir.to_string_lossy().replace('\\', "/")));
        } else {
            list.push(dir);
        }
    }
    list
}

#[cfg(unix)]
fn alternate_dirs(dirs: &[&Path]) -> OsString {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let mut out = Vec::new();
    for (i, dir) in dirs.iter().enumerate() {
        if i > 0 {
            out.push(b':');
        }
        let bytes = dir.as_os_str().as_bytes();
        if bytes.contains(&b':') || bytes.starts_with(b"\"") {
            out.push(b'"');
            for &b in bytes {
                if b == b'"' || b == b'\\' {
                    out.push(b'\\');
                }
                out.push(b);
            }
            out.push(b'"');
        } else {
            out.extend_from_slice(bytes);
        }
    }
    OsString::from_vec(out)
}

async fn write_pair(git: Git, changes: &BTreeMap<String, Change>) -> Result<Trees> {
    let before = write_tree(&git, "before", changes, |c| c.before.as_ref()).await?;
    let after = write_tree(&git, "after", changes, |c| c.after.as_ref()).await?;
    Ok(Trees { git, before, after })
}

async fn write_tree(
    git: &Git,
    index: &str,
    changes: &BTreeMap<String, Change>,
    side: fn(&Change) -> Option<&Entry>,
) -> Result<String> {
    let mut info = Vec::new();
    for (path, change) in changes {
        let Some(entry) = side(change) else { continue };
        for (at, _) in path.match_indices('/') {
            let parent = &path[..at];
            if changes.get(parent).and_then(side).is_some() {
                bail!("can't combine changes across turns: `{parent}` is both a file and a folder");
            }
        }
        let _ = write!(info, "{} {}\t{path}\0", entry.mode, entry.oid);
    }
    let index = git.scratch.0.join(index);
    let mut update = git.command(&["update-index", "-z", "--index-info"]);
    update.env("GIT_INDEX_FILE", &index);
    run(update, &[], Some(info)).await?;
    let mut write = git.command(&["write-tree", "--missing-ok"]);
    write.env("GIT_INDEX_FILE", &index);
    Ok(run(write, &[], None).await?.trim().to_owned())
}

/// Fold runs in order, so a path goes from its first run's before to its last run's after.
fn net(runs: impl IntoIterator<Item = BTreeMap<String, Change>>) -> BTreeMap<String, Change> {
    let mut net: BTreeMap<String, Change> = BTreeMap::new();
    for run in runs {
        for (path, change) in run {
            match net.entry(path) {
                btree_map::Entry::Occupied(mut entry) => {
                    entry.get_mut().after = change.after;
                }
                btree_map::Entry::Vacant(entry) => {
                    entry.insert(change);
                }
            }
        }
    }
    net.retain(|_, change| change.before != change.after);
    net
}

/// `session`, if it's safe as a folder name. pi's ids are UUIDs.
fn checked(session: &str) -> Result<&str> {
    let safe = !session.is_empty()
        && session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !safe {
        bail!("{session:?} isn't a session id");
    }
    Ok(session)
}

fn runs(dir: &Path) -> Result<Vec<(i64, PathBuf)>> {
    let files = read_dir(dir)?.into_iter().filter_map(|path| {
        let key = path
            .file_name()?
            .to_str()?
            .strip_suffix(".json")?
            .parse()
            .ok()?;
        Some((key, path))
    });
    Ok(files.collect())
}

fn read_dir(dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", dir.display())),
    };
    entries
        .map(|entry| Ok(entry?.path()))
        .collect::<std::io::Result<_>>()
        .with_context(|| format!("reading {}", dir.display()))
}

fn usage(dir: &Path) -> Result<(u64, SystemTime)> {
    let (mut len, mut modified) = (0, SystemTime::UNIX_EPOCH);
    for entry in walkdir::WalkDir::new(dir)
        .follow_root_links(false)
        .min_depth(1)
    {
        let entry = entry?;
        if !entry.file_type().is_dir() {
            let meta = entry.metadata()?;
            len += meta.len();
            modified = modified.max(meta.modified()?);
        }
    }
    Ok((len, modified))
}

async fn changes(trees: &Trees) -> Result<BTreeMap<String, Change>> {
    let args = ["diff-tree", "-r", "-z", "--no-renames", "--raw"];
    let command = trees.git.command(&args);
    let raw = run(command, &[&trees.before, &trees.after], None).await?;
    let side = |mode: &str, oid: &str| {
        (mode != ABSENT).then(|| Entry {
            mode: mode.to_owned(),
            oid: oid.to_owned(),
        })
    };
    let mut fields = raw.split('\0').filter(|f| !f.is_empty());
    let mut out = BTreeMap::new();
    while let Some(meta) = fields.next() {
        let parts: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
        let (Some(path), [before_mode, after_mode, before, after, _]) = (fields.next(), &parts[..])
        else {
            bail!("git diff-tree printed {meta:?}");
        };
        out.insert(
            path.to_owned(),
            Change {
                before: side(before_mode, before),
                after: side(after_mode, after),
            },
        );
    }
    Ok(out)
}

async fn compare(trees: Option<&Trees>) -> Result<Diff> {
    let Some(trees) = trees else {
        return Ok(Diff::default());
    };
    let mut files = Vec::new();
    let counts = numstat(trees, Some(&mut files)).await?;
    let patch_args = [
        "diff-tree",
        "-r",
        "-p",
        "--no-renames",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
    ];
    let command = trees.git.command(&patch_args);
    let mut patch = run(command, &[&trees.before, &trees.after], None).await?;
    let truncated = patch.len() > PATCH_LIMIT;
    if truncated {
        // Truncate at a line boundary so the partial patch still parses.
        let end = patch.floor_char_boundary(PATCH_LIMIT);
        let end = patch[..end].rfind('\n').map_or(0, |at| at + 1);
        patch.truncate(end);
    }
    Ok(Diff {
        patch,
        files,
        additions: counts.additions,
        deletions: counts.deletions,
        truncated,
    })
}

async fn numstat(trees: &Trees, mut files: Option<&mut Vec<File>>) -> Result<Counts> {
    let args = ["diff-tree", "-r", "--no-renames", "--numstat", "-z"];
    let command = trees.git.command(&args);
    let numstat = run(command, &[&trees.before, &trees.after], None).await?;
    let mut counts = Counts::default();
    // Numstat is NUL-separated; binary files report '-' instead of line counts.
    for record in numstat.split('\0').filter(|r| !r.is_empty()) {
        let mut fields = record.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            bail!("git diff-tree printed {record:?}");
        };
        counts.files += 1;
        counts.additions += added.parse::<u64>().unwrap_or(0);
        counts.deletions += deleted.parse::<u64>().unwrap_or(0);
        if let Some(files) = &mut files {
            files.push(File {
                path: path.to_owned(),
            });
        }
    }
    Ok(counts)
}

async fn repo(cwd: &Path) -> Option<Repo> {
    let args = [
        "rev-parse",
        "--show-toplevel",
        "--git-path",
        "index",
        "--git-path",
        "objects",
    ];
    let out = crate::git(cwd, &args).await?;
    let mut lines = out.lines();
    let top = PathBuf::from(lines.next()?);
    // `--git-path` answers relative to `cwd` unless it's absolute.
    let index = cwd.join(lines.next()?);
    let objects = cwd.join(lines.next()?);
    Some(Repo {
        top,
        index,
        objects,
    })
}

/// Paths to stage into a snapshot index, plus whether the repo's index matches `HEAD`.
struct Dirty {
    paths: Vec<String>,
    index_matches_head: bool,
}

const PATHSPEC_CHUNK: usize = 256;

/// The repo's index with every changed path added, as a tree.
///
/// Only the paths `git status` names are hashed, so a large repository costs about one status.
async fn tree(repo: &Repo, git: &Git) -> Result<String> {
    let write = async {
        let dirty = dirty(&repo.top).await?;
        if dirty.paths.is_empty()
            && dirty.index_matches_head
            && let Some(head) = crate::git(
                &repo.top,
                &["rev-parse", "--verify", "--quiet", "HEAD^{tree}"],
            )
            .await
        {
            return Ok(head.trim().to_owned());
        }
        // A fresh copy each time, so the after tree has what a run committed.
        let src = repo.index.clone();
        let index = git.scratch.0.join("index");
        let dst = index.clone();
        tokio::task::spawn_blocking(move || match std::fs::copy(&src, &dst) {
            Ok(_) => Ok(()),
            // A repo with no commits yet has no index.
            Err(e) if e.kind() == ErrorKind::NotFound => match std::fs::remove_file(&dst) {
                Err(e) if e.kind() != ErrorKind::NotFound => {
                    Err(e).context("removing the snapshot's index")
                }
                _ => Ok(()),
            },
            Err(e) => Err(e).context("copying the repo's index"),
        })
        .await??;
        if !dirty.paths.is_empty() {
            let list: Vec<u8> = dirty
                .paths
                .iter()
                .flat_map(|p| p.bytes().chain([0]))
                .collect();
            let mut add = git.command(&[
                "add",
                "--all",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ]);
            add.env("GIT_INDEX_FILE", &index);
            run(add, &[], Some(list)).await?;
        }
        let mut write_tree = git.command(&["write-tree"]);
        write_tree.env("GIT_INDEX_FILE", &index);
        Ok::<_, anyhow::Error>(run(write_tree, &[], None).await?.trim().to_owned())
    };
    tokio::time::timeout(SNAPSHOT_TIMEOUT, write)
        .await
        .with_context(|| format!("the snapshot took over {}s", SNAPSHOT_TIMEOUT.as_secs()))?
}

/// Retry once when an untracked temp file vanishes between `git status` and `git add`.
async fn live_tree(repo: &Repo, git: &Git) -> Result<String> {
    match tree(repo, git).await {
        Err(err) if err.to_string().contains("did not match any files") => tree(repo, git).await,
        other => other,
    }
}

/// Paths that differ from `HEAD` or the index, and untracked ones `.gitignore` allows.
async fn dirty(top: &Path) -> Result<Dirty> {
    // `--untracked-files=normal` lets fsmonitor/untracked-cache skip clean directories;
    // any untracked folders it reports are expanded below with `git ls-files`.
    let mut status = git_command(top);
    status
        .args([
            "--no-optional-locks",
            "-c",
            "core.quotePath=false",
            "status",
        ])
        .args([
            "--porcelain",
            "-z",
            "--no-renames",
            "--untracked-files=normal",
        ]);
    let out = run(status, &[], None).await?;
    let mut paths = Vec::new();
    let mut untracked_dirs = Vec::new();
    let mut index_matches_head = true;
    for record in out.split('\0').filter(|r| !r.is_empty()) {
        let (Some(code), Some(path)) = (record.get(..2), record.get(3..)) else {
            bail!("git status printed {record:?}");
        };
        if code != "??" {
            index_matches_head = false;
        }
        if path.ends_with('/') {
            // Skip nested git repositories; expand plain untracked directories below.
            if code == "??" && std::fs::symlink_metadata(top.join(path).join(".git")).is_err() {
                untracked_dirs.push(path.to_owned());
            }
            continue;
        }
        let meta = std::fs::symlink_metadata(top.join(path));
        if let Ok(meta) = &meta
            && meta.len() > FILE_LIMIT
        {
            bail!("{path} is over {} MB", FILE_LIMIT / 1024 / 1024);
        }
        // Gone from the index and the worktree, so the copied index has it right already.
        if meta.is_err() && !code.ends_with('D') {
            continue;
        }
        paths.push(path.to_owned());
    }
    for chunk in untracked_dirs.chunks(PATHSPEC_CHUNK) {
        let mut ls = git_command(top);
        ls.args([
            "--no-optional-locks",
            "-c",
            "core.quotePath=false",
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
        ])
        .args(chunk)
        .env("GIT_LITERAL_PATHSPECS", "1");
        let expanded = run(ls, &[], None).await?;
        for path in expanded.split('\0').filter(|p| !p.is_empty()) {
            // A nested repository inside an untracked directory still ends with `/`.
            if path.ends_with('/') {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(top.join(path)) else {
                continue;
            };
            if meta.len() > FILE_LIMIT {
                bail!("{path} is over {} MB", FILE_LIMIT / 1024 / 1024);
            }
            paths.push(path.to_owned());
        }
    }
    paths.sort_unstable();
    paths.dedup();
    Ok(Dirty {
        paths,
        index_matches_head,
    })
}

fn check_rel_path(path: &str) -> Result<()> {
    let rel = Path::new(path);
    if path.is_empty()
        || !rel
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        bail!("refusing to undo unsafe path {path:?}");
    }
    Ok(())
}

fn remove_leaf(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        if path.symlink_metadata()?.file_type().is_symlink_dir() {
            return std::fs::remove_dir(path);
        }
    }
    std::fs::remove_file(path)
}

// Stage the actual links on the worktree volume. A missing privilege, unsupported
// filesystem or invalid target must fail before undo removes any worktree files.
fn stage_links(
    top: &Path,
    restore: &[(String, String, Vec<u8>)],
) -> Result<Option<tempfile::TempDir>> {
    #[cfg(windows)]
    use std::os::windows::fs::{symlink_dir, symlink_file};

    let mut links = restore
        .iter()
        .filter(|(_, mode, _)| mode == "120000")
        .peekable();
    if links.peek().is_none() {
        return Ok(None);
    }
    let staged = tempfile::tempdir_in(top)?;
    #[cfg(windows)]
    let parents: BTreeSet<_> = restore
        .iter()
        .filter_map(|(path, _, _)| Path::new(path).parent().map(|p| top.join(p)))
        .collect();
    for (i, (path, _, bytes)) in links.enumerate() {
        let link = staged.path().join(i.to_string());
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            std::os::unix::fs::symlink(OsStr::from_bytes(bytes), link)
                .with_context(|| format!("staging symbolic link {path}"))?;
        }
        #[cfg(windows)]
        {
            let target =
                Path::new(std::str::from_utf8(bytes).context("invalid Windows symlink target")?);
            // Git stores only the target text. Resolve relative to the final link, not staging.
            let resolved = top.join(path).with_file_name(target);
            // Don't trigger network access by probing UNC targets from Git blobs.
            let local = match target.components().next() {
                Some(std::path::Component::Prefix(p)) => {
                    matches!(p.kind(), std::path::Prefix::Disk(_))
                }
                _ => true,
            };
            let is_dir = parents
                .range(resolved.clone()..)
                .next()
                .is_some_and(|p| p.starts_with(&resolved))
                || (local && resolved.is_dir());
            let result = if is_dir {
                symlink_dir(target, link)
            } else {
                symlink_file(target, link)
            };
            result.with_context(|| format!(
                "Can't restore symbolic link {path}. Check Developer Mode or symlink permissions. No files were changed."
            ))?;
        }
    }
    Ok(Some(staged))
}

fn apply_undo(
    top: &Path,
    to_remove: Vec<String>,
    to_restore: Vec<(String, String, Vec<u8>)>,
) -> Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    let staged = stage_links(top, &to_restore)?;
    let mut links = staged
        .iter()
        .flat_map(|dir| (0..).map(|i| dir.path().join(i.to_string())));

    // Delete created files before restoring so file/folder replacements don't collide.
    for path in to_remove {
        let full = top.join(&path);
        match remove_leaf(&full) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("removing {}", full.display()));
            }
            _ => {}
        }
        let mut parent = full.parent();
        while let Some(dir) = parent {
            if dir == top || std::fs::remove_dir(dir).is_err() {
                break;
            }
            parent = dir.parent();
        }
    }
    for (path, mode, bytes) in to_restore {
        let full = top.join(&path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        if let Ok(meta) = std::fs::symlink_metadata(&full)
            && (meta.file_type().is_symlink() || mode == "120000")
        {
            remove_leaf(&full).with_context(|| format!("removing {}", full.display()))?;
        }
        if mode == "120000" {
            let result = std::fs::rename(links.next().expect("staged link"), &full);
            result.with_context(|| format!("restoring symlink {}", full.display()))?;
            continue;
        }
        std::fs::write(&full, &bytes).with_context(|| format!("restoring {}", full.display()))?;
        #[cfg(unix)]
        let mode = if mode == "100755" { 0o755 } else { 0o644 };
        #[cfg(unix)]
        std::fs::set_permissions(&full, std::fs::Permissions::from_mode(mode))
            .with_context(|| format!("setting mode on {}", full.display()))?;
    }
    Ok(())
}

async fn run_bytes(mut command: Command, args: &[&str], input: Option<Vec<u8>>) -> Result<Vec<u8>> {
    command
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().context("running git")?;
    let stdin = child.stdin.take();
    let write = async {
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            stdin.write_all(&input).await?;
        }
        Ok::<_, std::io::Error>(())
    };
    let (written, out) = tokio::join!(write, child.wait_with_output());
    let out = out.context("running git")?;
    if !out.status.success() {
        let args: Vec<_> = command.as_std().get_args().collect();
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("git {args:?} failed: {}", stderr.trim());
    }
    written.context("writing to git")?;
    Ok(out.stdout)
}

async fn run(command: Command, args: &[&str], input: Option<Vec<u8>>) -> Result<String> {
    let stdout = run_bytes(command, args, input).await?;
    Ok(String::from_utf8(stdout)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git_cmd(repo: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(repo)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[tokio::test]
    async fn undo_restores_file_and_directory_links_without_touching_targets() {
        #[cfg(unix)]
        use std::os::unix::fs::{symlink as symlink_dir, symlink as symlink_file};
        #[cfg(windows)]
        use std::os::windows::fs::{symlink_dir, symlink_file};

        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join("folder")).unwrap();
        git_cmd(&repo, &["init", "-q"]);
        git_cmd(&repo, &["config", "core.symlinks", "true"]);
        std::fs::write(repo.join("folder/item"), "keep").unwrap();
        let file = repo.join("folder/link");
        let folder = repo.join("shortcut");
        let created = repo.join("new-link");
        symlink_file("item", &file).unwrap();
        symlink_dir("folder", &folder).unwrap();
        git_cmd(&repo, &["add", "-A"]);
        git_cmd(&repo, &["commit", "-qm", "init"]);

        let turns = Turns::new(dir.path().join("turns")).unwrap();
        let before = turns.before(&repo).await.unwrap().unwrap();
        std::fs::remove_file(&file).unwrap();
        std::fs::write(&file, "replacement").unwrap();
        #[cfg(windows)]
        std::fs::remove_dir(&folder).unwrap();
        #[cfg(unix)]
        std::fs::remove_file(&folder).unwrap();
        symlink_dir("folder", &created).unwrap();
        let run = turns.after("links", &before).await.unwrap();
        turns.save("links", 1, &run).unwrap();

        assert_eq!(turns.undo("links", &repo, Some(1)).await.unwrap(), 3);
        assert_eq!(std::fs::read_link(file).unwrap(), Path::new("item"));
        assert_eq!(std::fs::read_link(&folder).unwrap(), Path::new("folder"));
        assert_eq!(
            std::fs::read_to_string(folder.join("link")).unwrap(),
            "keep"
        );
        assert!(!created.is_symlink());
    }

    #[tokio::test]
    async fn chat_diff_rejects_file_folder_collision_across_turns() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git_cmd(&repo, &["init", "-q"]);
        std::fs::create_dir(repo.join("config")).unwrap();
        std::fs::write(repo.join("config/default"), "v1\n").unwrap();
        git_cmd(&repo, &["add", "-A"]);
        git_cmd(&repo, &["commit", "-qm", "init"]);

        let turns = Turns::new(dir.path().join(if cfg!(windows) {
            "turns;archive"
        } else {
            "turns:archive"
        }))
        .unwrap();
        let before1 = turns.before(&repo).await.unwrap().unwrap();
        std::fs::write(repo.join("config/default"), "v2\n").unwrap();
        let run1 = turns.after("s1", &before1).await.unwrap();
        turns.save("s1", 1, &run1).unwrap();

        std::fs::remove_dir_all(repo.join("config")).unwrap();
        std::fs::write(repo.join("config"), "file1\n").unwrap();

        let before2 = turns.before(&repo).await.unwrap().unwrap();
        std::fs::write(repo.join("config"), "file2\n").unwrap();
        let run2 = turns.after("s1", &before2).await.unwrap();
        turns.save("s1", 2, &run2).unwrap();

        let err = turns.chat("s1", None).await.unwrap_err();
        assert!(err.to_string().contains("config"), "{err:#}");
        assert!(turns.chat_counts("s1", None).await.is_err());
        assert!(turns.load("s1", 1).await.unwrap().is_some());
        assert!(turns.load("s1", 2).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn snapshot_expands_untracked_dirs_while_respecting_ignores_and_nested_repos() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git_cmd(&repo, &["init", "-q"]);
        std::fs::write(repo.join(".gitignore"), "*.log\n").unwrap();
        std::fs::write(repo.join("tracked.txt"), "base\n").unwrap();
        git_cmd(&repo, &["add", "-A"]);
        git_cmd(&repo, &["commit", "-qm", "init"]);

        let turns = Turns::new(dir.path().join("turns")).unwrap();
        let before = turns.before(&repo).await.unwrap().unwrap();
        assert!(!before.0.git.scratch.0.join("index").exists());

        std::fs::create_dir_all(repo.join("newdir/sub")).unwrap();
        std::fs::write(repo.join("newdir/keep.txt"), "keep\n").unwrap();
        std::fs::write(repo.join("newdir/sub/deep.txt"), "deep\n").unwrap();
        std::fs::write(repo.join("newdir/skip.log"), "ignored\n").unwrap();
        std::fs::create_dir_all(repo.join("newdir/nested")).unwrap();
        git_cmd(&repo.join("newdir/nested"), &["init", "-q"]);
        std::fs::write(repo.join("newdir/nested/inner.txt"), "nested\n").unwrap();
        std::fs::create_dir_all(repo.join("weird[1]")).unwrap();
        std::fs::write(repo.join("weird[1]/glob.txt"), "glob\n").unwrap();
        std::fs::remove_file(repo.join("tracked.txt")).unwrap();
        std::fs::create_dir(repo.join("tracked.txt")).unwrap();
        std::fs::write(repo.join("tracked.txt/child.txt"), "child\n").unwrap();

        let run = turns.after("s1", &before).await.unwrap();
        assert_eq!(
            run.changes.keys().collect::<Vec<_>>(),
            vec![
                "newdir/keep.txt",
                "newdir/sub/deep.txt",
                "tracked.txt",
                "tracked.txt/child.txt",
                "weird[1]/glob.txt",
            ]
        );
    }

    #[tokio::test]
    async fn live_preview_cannot_cache_counts_from_before_a_save() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git_cmd(&repo, &["init", "-q"]);
        let turns = Turns::new(dir.path().join("turns")).unwrap();
        let before = turns.before(&repo).await.unwrap().unwrap();
        std::fs::write(repo.join("a.txt"), "new\n").unwrap();
        let run = turns.after("s1", &before).await.unwrap();
        std::fs::remove_file(repo.join("a.txt")).unwrap();

        // The preview sees a clean tree while the finished run is being saved.
        let live = Live {
            before,
            key: Some(1),
        };
        let (preview, saved) = tokio::join!(biased;
            turns.chat_counts("s1", Some(&live)),
            async { turns.save("s1", 1, &run) },
        );
        preview.unwrap();
        saved.unwrap();
        assert_eq!(
            turns.chat_counts("s1", None).await.unwrap(),
            Counts::from(&run)
        );
    }

    #[tokio::test]
    async fn snapshot_preserves_staged_deletion_and_unborn_repo() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git_cmd(&repo, &["init", "-q"]);

        let turns = Turns::new(dir.path().join("turns")).unwrap();
        let before_unborn = turns.before(&repo).await.unwrap().unwrap();
        std::fs::write(repo.join("a.txt"), "hello\n").unwrap();
        let run_unborn = turns.after("s1", &before_unborn).await.unwrap();
        assert_eq!(run_unborn.changes.keys().collect::<Vec<_>>(), vec!["a.txt"]);

        git_cmd(&repo, &["add", "-A"]);
        git_cmd(&repo, &["commit", "-qm", "init"]);

        // Staged-only deletion must not be mistaken for a clean HEAD^{tree}.
        git_cmd(&repo, &["rm", "-q", "a.txt"]);
        let before_staged = turns.before(&repo).await.unwrap().unwrap();
        std::fs::write(repo.join("b.txt"), "new\n").unwrap();
        let run_staged = turns.after("s1", &before_staged).await.unwrap();
        assert_eq!(run_staged.changes.keys().collect::<Vec<_>>(), vec!["b.txt"]);
    }

    #[tokio::test]
    async fn undo_restores_turn_and_chat_changes() {
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git_cmd(&repo, &["init", "-q"]);
        std::fs::write(repo.join("text.txt"), "v0\n").unwrap();
        std::fs::write(repo.join("bin.dat"), [0u8, 159, 146, 150, 255]).unwrap();
        std::fs::write(repo.join("delete.txt"), "keep me\n").unwrap();
        std::fs::write(repo.join("swap.txt"), "plain file\n").unwrap();
        git_cmd(&repo, &["add", "-A"]);
        git_cmd(&repo, &["commit", "-qm", "init"]);

        let turns = Turns::new(dir.path().join("turns")).unwrap();

        // Turn 1: modify text & binary, delete file, change mode, create file in nested dir.
        let before1 = turns.before(&repo).await.unwrap().unwrap();
        std::fs::write(repo.join("text.txt"), "v1\n").unwrap();
        std::fs::write(repo.join("bin.dat"), [1u8, 2, 3]).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(
            repo.join("text.txt"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        std::fs::remove_file(repo.join("delete.txt")).unwrap();
        std::fs::create_dir_all(repo.join("added/sub")).unwrap();
        std::fs::write(repo.join("added/sub/new.txt"), "created\n").unwrap();
        let run1 = turns.after("s1", &before1).await.unwrap();
        turns.save("s1", 1, &run1).unwrap();

        // Turn 2: modify text again and replace a file with a directory + child file.
        let before2 = turns.before(&repo).await.unwrap().unwrap();
        std::fs::write(repo.join("text.txt"), "v2\n").unwrap();
        std::fs::remove_file(repo.join("swap.txt")).unwrap();
        std::fs::create_dir(repo.join("swap.txt")).unwrap();
        std::fs::write(repo.join("swap.txt/child.txt"), "child\n").unwrap();
        let run2 = turns.after("s1", &before2).await.unwrap();
        turns.save("s1", 2, &run2).unwrap();

        // Undo only turn 2.
        let undone2 = turns.undo("s1", &repo, Some(2)).await.unwrap();
        assert_eq!(undone2, 3);
        assert_eq!(
            std::fs::read_to_string(repo.join("text.txt")).unwrap(),
            "v1\n"
        );
        assert_eq!(
            std::fs::read_to_string(repo.join("swap.txt")).unwrap(),
            "plain file\n"
        );
        assert!(turns.load("s1", 2).await.unwrap().is_none());
        assert!(turns.load("s1", 1).await.unwrap().is_some());

        // Undo remaining chat changes.
        let undone_chat = turns.undo("s1", &repo, None).await.unwrap();
        assert_eq!(undone_chat, 4);
        assert_eq!(
            std::fs::read_to_string(repo.join("text.txt")).unwrap(),
            "v0\n"
        );
        #[cfg(unix)]
        assert_eq!(
            std::fs::symlink_metadata(repo.join("text.txt"))
                .unwrap()
                .permissions()
                .mode()
                & 0o111,
            0
        );
        assert_eq!(
            std::fs::read(repo.join("bin.dat")).unwrap(),
            vec![0u8, 159, 146, 150, 255]
        );
        assert_eq!(
            std::fs::read_to_string(repo.join("delete.txt")).unwrap(),
            "keep me\n"
        );
        assert!(!repo.join("added").exists());
        assert!(turns.chat("s1", None).await.unwrap().files.is_empty());
    }
}
