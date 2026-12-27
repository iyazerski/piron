mod claude;
mod codex;

use std::fmt::Display;
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tempfile::{NamedTempFile, TempPath};
use uuid::Uuid;

use crate::session::session_folder;
use crate::{Image, jsonl};

/// Fixed namespace UUID for deterministic imported session IDs.
const IMPORT_NAMESPACE: Uuid = Uuid::from_bytes([
    0x9d, 0x3b, 0x6f, 0x82, 0x4c, 0x1a, 0x4e, 0x7b, 0x8a, 0x52, 0x1d, 0x94, 0x3c, 0x6e, 0x2f, 0x01,
]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Harness {
    Claude,
    Codex,
}

impl Harness {
    pub const ALL: [Self; 2] = [Self::Claude, Self::Codex];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    fn provider(self) -> &'static str {
        match self {
            Self::Claude => "anthropic",
            Self::Codex => "openai-codex",
        }
    }

    fn api(self) -> &'static str {
        match self {
            Self::Claude => "anthropic-messages",
            Self::Codex => "openai-responses",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessStatus {
    pub harness: Harness,
    pub detected: bool,
    pub other: bool,
    pub history_dir: PathBuf,
    pub history_error: Option<String>,
    pub total: usize,
    pub imported: usize,
    pub unsynced: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub harness: Harness,
    pub imported: usize,
    pub skipped: usize,
    pub failed: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

impl ImportReport {
    fn new(harness: Harness) -> Self {
        Self {
            harness,
            imported: 0,
            skipped: 0,
            failed: 0,
            errors: Vec::new(),
        }
    }

    /// Count every failure, but describe only the first few.
    pub fn fail(&mut self, path: &Path, error: impl Display) {
        self.failed += 1;
        if self.errors.len() < 5 {
            self.errors.push(format!("{}: {error:#}", path.display()));
        }
    }
}

/// Directories where external harnesses store their session files.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Roots {
    pub mapping: Option<PathMapping>,
    pub claude_dir: PathBuf,
    pub codex_dir: PathBuf,
    pub home_dir: PathBuf,
}

/// Drive mounts are resolved by wslpath in the selected distribution, not assumed to be /mnt.
#[derive(Debug, Clone, Deserialize)]
pub struct PathMapping {
    pub distribution: String,
    pub drives: Vec<(char, String)>,
}

impl PathMapping {
    fn project(&self, raw: &Path) -> Result<PathBuf> {
        let path = raw.to_str().context("invalid project path")?;
        if cfg!(windows) {
            let relative = path
                .strip_prefix('/')
                .context("expected an absolute WSL path")?;
            anyhow::ensure!(
                !relative.contains(['\\', ':']),
                "invalid Windows project path"
            );
            for (drive, mount) in &self.drives {
                if let Some(rest) = path.strip_prefix(mount)
                    && (rest.is_empty() || rest.starts_with('/'))
                {
                    return Ok(format!(
                        r"{drive}:\{}",
                        rest.trim_start_matches('/').replace('/', "\\")
                    )
                    .into());
                }
            }
            return Ok(format!(
                r"\\wsl.localhost\{}\{}",
                self.distribution,
                relative.replace('/', "\\")
            )
            .into());
        }

        let path = path
            .strip_prefix(r"\\?\")
            .unwrap_or(path)
            .replace('\\', "/");
        for prefix in ["//wsl.localhost/", "//wsl$/"] {
            if let Some(rest) = path.get(prefix.len()..)
                && path[..prefix.len()].eq_ignore_ascii_case(prefix)
                && let Some((name, folder)) = rest.split_once('/')
                && name.eq_ignore_ascii_case(&self.distribution)
            {
                return Ok(format!("/{folder}").into());
            }
        }
        let (letter, rest) = path
            .split_once(":/")
            .context("expected a Windows drive path")?;
        let letter: char = letter.parse().context("invalid drive letter")?;
        let (_, mount) = self
            .drives
            .iter()
            .find(|(drive, _)| drive.eq_ignore_ascii_case(&letter))
            .with_context(|| format!("drive {letter}: isn't mounted in {}", self.distribution))?;
        Ok(Path::new(mount).join(rest.trim_start_matches('/')))
    }
}

impl Roots {
    pub fn into_mapped(mut self) -> Result<Self> {
        let mapping = self
            .mapping
            .as_ref()
            .context("missing import path mapping")?;
        self.home_dir = mapping.project(&self.home_dir)?;
        self.claude_dir = mapping.project(&self.claude_dir)?;
        self.codex_dir = mapping.project(&self.codex_dir)?;
        Ok(self)
    }

    pub fn from_home(home: &Path) -> Self {
        let dir = |variable: &str, default: &str| {
            std::env::var_os(variable)
                .filter(|value| !value.is_empty())
                .map_or_else(|| home.join(default), PathBuf::from)
        };
        Self {
            claude_dir: dir("CLAUDE_CONFIG_DIR", ".claude"),
            codex_dir: dir("CODEX_HOME", ".codex"),
            home_dir: home.to_owned(),
            mapping: None,
        }
    }

    fn harness_dir(&self, harness: Harness) -> &Path {
        match harness {
            Harness::Claude => &self.claude_dir,
            Harness::Codex => &self.codex_dir,
        }
    }

    fn history_dir(&self, harness: Harness) -> PathBuf {
        match harness {
            Harness::Claude => self.claude_dir.join("projects"),
            Harness::Codex => self.codex_dir.join("sessions"),
        }
    }

    fn discover(&self, harness: Harness) -> Vec<SourceSession> {
        let path = self.history_dir(harness);
        match harness {
            Harness::Claude => claude::discover(&path),
            Harness::Codex => codex::discover(&path),
        }
    }
}

/// Unpublished imported session file ready to be moved into place under the engine lock.
pub struct StagedSession {
    pub id: String,
    /// A path, not an open file: a large import would run out of file descriptors.
    pub temp: TempPath,
    pub target: PathBuf,
}

pub struct PreparedImport {
    pub staged: Vec<StagedSession>,
    /// Chats skipped or failed so far. The caller counts the ones it publishes.
    pub report: ImportReport,
}

struct SourceSession {
    source_id: String,
    path: PathBuf,
}

struct Session {
    cwd: Option<PathBuf>,
    created: DateTime<Utc>,
    title: Option<String>,
    items: Vec<Item>,
}

struct Item {
    timestamp: DateTime<Utc>,
    kind: ItemKind,
}

enum ItemKind {
    Model(String),
    Thinking(&'static str),
    User(Vec<Block>),
    Assistant(Reply),
    ToolResult {
        call_id: String,
        content: Vec<Block>,
        is_error: bool,
    },
    Compaction {
        summary: String,
        tokens_before: u64,
    },
}

struct Reply {
    model: String,
    stop_reason: &'static str,
    usage: Usage,
    content: Vec<Block>,
}

/// A content block as pi stores it.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Block {
    Text {
        text: String,
    },
    Image(Image),
    Thinking {
        thinking: String,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
    },
}

impl Block {
    fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }
}

#[derive(Clone, Copy, Default)]
struct Usage {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    total: u64,
}

/// Deterministic pi session ID for an imported external chat.
pub fn imported_session_id(harness: Harness, source_id: &str) -> String {
    let key = format!("{}:{source_id}", harness.as_str());
    Uuid::new_v5(&IMPORT_NAMESPACE, key.as_bytes()).to_string()
}

pub fn status(roots: &Roots, existing_ids: &FxHashSet<String>) -> Vec<HarnessStatus> {
    Harness::ALL
        .into_iter()
        .map(|harness| {
            let mut imported = 0;
            let mut unsynced = 0;
            for source in roots.discover(harness) {
                if existing_ids.contains(&imported_session_id(harness, &source.source_id)) {
                    imported += 1;
                } else if has_messages(harness, &source.path) {
                    unsynced += 1;
                }
            }
            let history_dir = roots.history_dir(harness);
            let history_error = if imported + unsynced == 0 {
                std::fs::read_dir(&history_dir)
                    .err()
                    .map(|e| match e.kind() {
                        std::io::ErrorKind::NotFound => "History folder not found.".to_owned(),
                        _ => format!("Can't read history: {e}"),
                    })
            } else {
                None
            };
            HarnessStatus {
                harness,
                history_dir,
                history_error,
                detected: roots.harness_dir(harness).is_dir(),
                other: roots.mapping.is_some(),
                total: imported + unsynced,
                imported,
                unsynced,
            }
        })
        .collect()
}

/// Whether a file has real conversation turns. Stops at the first one.
fn has_messages(harness: Harness, path: &Path) -> bool {
    let is_message = match harness {
        Harness::Claude => claude::is_message,
        Harness::Codex => codex::is_message,
    };
    records(path).is_ok_and(|records| records.map_while(Result::ok).any(|r| is_message(&r)))
}

pub fn prepare_import(
    roots: &Roots,
    harness: Harness,
    sessions_dir: &Path,
    mut existing_ids: FxHashSet<String>,
    known_cwds: &[PathBuf],
) -> PreparedImport {
    let codex_titles = match harness {
        Harness::Claude => FxHashMap::default(),
        Harness::Codex => codex::load_titles(&roots.codex_dir),
    };
    let known_cwds = index_known_cwds(known_cwds);
    let mut staged = Vec::new();
    let mut report = ImportReport::new(harness);

    for source in roots.discover(harness) {
        let id = imported_session_id(harness, &source.source_id);
        if existing_ids.contains(&id) {
            report.skipped += 1;
            continue;
        }

        let stage = || -> Result<Option<StagedSession>> {
            let mut session = match harness {
                Harness::Claude => claude::parse(&source.path)?,
                Harness::Codex => codex::parse(&source.path)?,
            };
            let has_chat = session.items.iter().any(|item| {
                matches!(
                    item.kind,
                    ItemKind::User(_) | ItemKind::Assistant(_) | ItemKind::Compaction { .. }
                )
            });
            if !has_chat {
                return Ok(None);
            }
            if let Some(title) = codex_titles.get(&source.source_id) {
                session.title = Some(title.clone());
            }
            session.items = close_tool_calls(session.items);
            if let Some(mapping) = &roots.mapping
                && let Some(path) = &mut session.cwd
            {
                *path = mapping.project(path)?;
            }
            let cwd = session.cwd.as_deref().unwrap_or(&roots.home_dir);
            let cwd = normalize_cwd(cwd, &roots.codex_dir, &known_cwds);
            stage_session(
                sessions_dir,
                harness,
                &source.source_id,
                &id,
                &cwd,
                &session,
            )
            .map(Some)
        };
        match stage() {
            Ok(Some(session)) => {
                staged.push(session);
                existing_ids.insert(id);
            }
            Ok(None) => report.skipped += 1,
            Err(e) => report.fail(&source.path, e),
        }
    }

    PreparedImport { staged, report }
}

/// Look up known folders by their own and their resolved paths.
fn index_known_cwds(known_cwds: &[PathBuf]) -> FxHashMap<PathBuf, &Path> {
    let mut known = FxHashMap::default();
    for path in known_cwds {
        known.entry(clean_path(path)).or_insert(path.as_path());
        if let Ok(canonical) = std::fs::canonicalize(path) {
            known.entry(canonical).or_insert(path);
        }
    }
    known
}

/// Normalize an imported session's working directory so chats from Claude Code, Codex, and Piron
/// for the same folder land under one project in Piron.
fn normalize_cwd(raw: &Path, codex_dir: &Path, known: &FxHashMap<PathBuf, &Path>) -> PathBuf {
    let cleaned = clean_path(raw);
    let path = main_repo(&cleaned, codex_dir).unwrap_or(cleaned);
    let canonical = std::fs::canonicalize(&path).ok();
    match canonical
        .as_ref()
        .and_then(|path| known.get(path))
        .or_else(|| known.get(&path))
    {
        Some(known) => known.to_path_buf(),
        None => canonical.unwrap_or(path),
    }
}

/// Drop trailing separators and `.` segments without following symlinks.
fn clean_path(path: &Path) -> PathBuf {
    path.components().collect()
}

/// Map a worktree that Claude Code or Codex manages back to its main repository.
fn main_repo(path: &Path, codex_dir: &Path) -> Option<PathBuf> {
    // Claude Code: <repo>/.claude/worktrees/<name>
    if let Some(worktrees) = path
        .ancestors()
        .find(|dir| dir.ends_with(".claude/worktrees"))
    {
        return worktrees.ancestors().nth(2).map(Path::to_owned);
    }

    // Codex: <codex_dir>/worktrees/<id>/<repo>, whose `.git` file names the main repository.
    let worktrees = codex_dir.join("worktrees");
    let managed = path.starts_with(&worktrees)
        || std::fs::canonicalize(&worktrees).is_ok_and(|dir| path.starts_with(dir));
    if !managed {
        return None;
    }
    let git_file = std::fs::read_to_string(path.join(".git")).ok()?;
    let git_dir = path.join(git_file.strip_prefix("gitdir:")?.trim());
    let worktrees = git_dir.parent()?;
    if !worktrees.ends_with(".git/worktrees") {
        return None;
    }
    worktrees.ancestors().nth(2).map(Path::to_owned)
}

/// Give every tool call a result before the next turn or the end of the chat, as model APIs require.
fn close_tool_calls(items: Vec<Item>) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::with_capacity(items.len());
    let mut open: Vec<String> = Vec::new();
    let unfinished = |call_id: String, timestamp| Item {
        timestamp,
        kind: ItemKind::ToolResult {
            call_id,
            content: vec![Block::text(
                "Tool call did not complete before the session ended.",
            )],
            is_error: true,
        },
    };

    for item in items {
        if let ItemKind::ToolResult { call_id, .. } = &item.kind {
            open.retain(|id| id != call_id);
        } else {
            out.extend(open.drain(..).map(|id| unfinished(id, item.timestamp)));
        }
        if let ItemKind::Assistant(reply) = &item.kind {
            open.extend(reply.content.iter().filter_map(|block| match block {
                Block::ToolCall { id, .. } => Some(id.clone()),
                _ => None,
            }));
        }
        out.push(item);
    }
    if let Some(timestamp) = out.last().map(|item| item.timestamp) {
        out.extend(open.into_iter().map(|id| unfinished(id, timestamp)));
    }
    out
}

fn stage_session(
    sessions_dir: &Path,
    harness: Harness,
    source_id: &str,
    id: &str,
    cwd: &Path,
    session: &Session,
) -> Result<StagedSession> {
    let folder = session_folder(sessions_dir, cwd)?;
    std::fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
    let temp = NamedTempFile::new_in(&folder)
        .with_context(|| format!("creating temporary file in {}", folder.display()))?;

    let mut writer = BufWriter::new(temp.as_file());
    write_line(
        &mut writer,
        &json!({
            "type": "session",
            "version": 3,
            "id": id,
            "timestamp": iso(session.created),
            "cwd": cwd,
        }),
    )?;
    write_entries(&mut writer, harness, source_id, session)?;
    writer.flush()?;
    drop(writer);
    temp.as_file().sync_all()?;

    let stamp = session.created.format("%Y-%m-%dT%H-%M-%S-%3fZ");
    Ok(StagedSession {
        id: id.to_owned(),
        temp: temp.into_temp_path(),
        target: folder.join(format!("{stamp}_{id}.jsonl")),
    })
}

fn write_entries(
    writer: &mut impl Write,
    harness: Harness,
    source_id: &str,
    session: &Session,
) -> Result<()> {
    let mut count = 0_u32;
    let mut parent = Value::Null;
    let mut append = |kind: &str, timestamp: DateTime<Utc>, mut entry: Value| {
        count += 1;
        let id = format!("{count:08x}");
        if kind == "compaction" {
            // Pointing at itself keeps no earlier entries in context, only the summary.
            entry["firstKeptEntryId"] = id.as_str().into();
        }
        entry["type"] = kind.into();
        entry["id"] = id.as_str().into();
        entry["parentId"] = std::mem::replace(&mut parent, id.into());
        entry["timestamp"] = iso(timestamp).into();
        write_line(writer, &entry)
    };

    // Record where the chat came from. pi leaves custom entries out of the model's context.
    append(
        "custom",
        session.created,
        json!({
            "customType": "piron.import",
            "data": { "harness": harness.as_str(), "sourceId": source_id },
        }),
    )?;
    if let Some(title) = &session.title {
        append(
            "session_info",
            session.created,
            json!({ "name": title.trim() }),
        )?;
    }

    let mut tool_names: FxHashMap<&str, &str> = FxHashMap::default();
    for Item { timestamp, kind } in &session.items {
        let millis = timestamp.timestamp_millis();
        let (kind, entry) = match kind {
            ItemKind::Model(model) => (
                "model_change",
                json!({ "provider": harness.provider(), "modelId": model }),
            ),
            ItemKind::Thinking(level) => {
                ("thinking_level_change", json!({ "thinkingLevel": level }))
            }
            ItemKind::User(content) => (
                "message",
                json!({ "message": { "role": "user", "content": content, "timestamp": millis } }),
            ),
            ItemKind::Assistant(reply) => {
                for block in &reply.content {
                    if let Block::ToolCall { id, name, .. } = block {
                        tool_names.insert(id, name);
                    }
                }
                let usage = reply.usage;
                (
                    "message",
                    json!({ "message": {
                        "role": "assistant",
                        "content": reply.content,
                        "api": harness.api(),
                        "provider": harness.provider(),
                        "model": reply.model,
                        "usage": {
                            "input": usage.input,
                            "output": usage.output,
                            "cacheRead": usage.cache_read,
                            "cacheWrite": usage.cache_write,
                            "totalTokens": usage.total,
                            "cost": {
                                "input": 0.0,
                                "output": 0.0,
                                "cacheRead": 0.0,
                                "cacheWrite": 0.0,
                                "total": 0.0,
                            },
                        },
                        "stopReason": reply.stop_reason,
                        "timestamp": millis,
                    } }),
                )
            }
            ItemKind::ToolResult {
                call_id,
                content,
                is_error,
            } => (
                "message",
                json!({ "message": {
                    "role": "toolResult",
                    "toolCallId": call_id,
                    "toolName": tool_names.get(call_id.as_str()).unwrap_or(&"tool"),
                    "content": content,
                    "isError": is_error,
                    "timestamp": millis,
                } }),
            ),
            ItemKind::Compaction {
                summary,
                tokens_before,
            } => (
                "compaction",
                json!({ "summary": summary, "tokensBefore": tokens_before }),
            ),
        };
        append(kind, *timestamp, entry)?;
    }
    Ok(())
}

fn write_line(writer: &mut impl Write, value: &Value) -> Result<()> {
    serde_json::to_writer(&mut *writer, value)?;
    writer.write_all(b"\n")?;
    Ok(())
}

fn iso(timestamp: DateTime<Utc>) -> String {
    timestamp.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Stream a file's JSON records. Skips broken lines, such as one the harness is still writing.
fn records(path: &Path) -> Result<impl Iterator<Item = Result<Value>> + use<>> {
    let (mut reader, ..) = jsonl::open(path)?;
    let mut line = Vec::new();
    Ok(std::iter::from_fn(move || {
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => return None,
                Ok(_) => {
                    if let Ok(record) = serde_json::from_slice(&line) {
                        return Some(Ok(record));
                    }
                }
                Err(e) => return Some(Err(e.into())),
            }
        }
    }))
}

/// A field's text, unless it's missing or blank.
fn text_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value[key].as_str().filter(|text| !text.trim().is_empty())
}

fn timestamp_of(record: &Value) -> Option<DateTime<Utc>> {
    record["timestamp"].as_str()?.parse().ok()
}

fn file_modified(path: &Path) -> DateTime<Utc> {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .map_or_else(|_| Utc::now(), DateTime::from)
}
