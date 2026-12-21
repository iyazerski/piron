mod claude;
mod codex;

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tempfile::NamedTempFile;
use uuid::Uuid;

use crate::Image;
use crate::session::session_folder;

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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessStatus {
    pub harness: Harness,
    pub detected: bool,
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

/// Directories where external harnesses store their session files.
#[derive(Debug, Clone, Default)]
pub struct Roots {
    pub claude_dir: Option<PathBuf>,
    pub codex_dir: Option<PathBuf>,
    pub home_dir: Option<PathBuf>,
}

impl Roots {
    pub fn discover() -> Self {
        let home_dir = std::env::var_os("HOME").map(PathBuf::from);
        Self::resolve(home_dir)
    }

    pub fn from_home(home: &Path) -> Self {
        Self::resolve(Some(home.to_owned()))
    }

    fn resolve(home_dir: Option<PathBuf>) -> Self {
        let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home_dir.as_ref().map(|h| h.join(".claude")));
        let codex_dir = std::env::var_os("CODEX_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home_dir.as_ref().map(|h| h.join(".codex")));
        Self {
            claude_dir,
            codex_dir,
            home_dir,
        }
    }
}

/// Unpublished imported session file ready to be moved into place under the engine lock.
pub struct StagedSession {
    pub id: String,
    pub temp: NamedTempFile,
    pub target: PathBuf,
}

pub struct PreparedImport {
    pub harness: Harness,
    pub staged: Vec<StagedSession>,
    pub skipped: usize,
    pub failed: usize,
    pub errors: Vec<String>,
}

pub(crate) struct SourceSession {
    pub source_id: String,
    pub path: PathBuf,
}

pub(crate) struct ImportedSession {
    pub harness: Harness,
    pub source_id: String,
    pub cwd: PathBuf,
    pub created: DateTime<Utc>,
    pub title: Option<String>,
    pub items: Vec<Item>,
}

pub(crate) enum Item {
    ModelChange {
        timestamp: DateTime<Utc>,
        provider: String,
        model_id: String,
    },
    ThinkingLevelChange {
        timestamp: DateTime<Utc>,
        level: String,
    },
    User {
        timestamp: DateTime<Utc>,
        content: Vec<UserBlock>,
    },
    Assistant {
        timestamp: DateTime<Utc>,
        provider: String,
        api: String,
        model: String,
        stop_reason: &'static str,
        usage: Usage,
        content: Vec<AssistantBlock>,
        source_message_id: Option<String>,
    },
    ToolResult {
        timestamp: DateTime<Utc>,
        tool_call_id: String,
        tool_name: String,
        content: Vec<UserBlock>,
        is_error: bool,
    },
    Compaction {
        timestamp: DateTime<Utc>,
        summary: String,
        tokens_before: u64,
    },
}

pub(crate) enum UserBlock {
    Text(String),
    Image(Image),
}

pub(crate) enum AssistantBlock {
    Text(String),
    Thinking(String),
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
    },
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub total_tokens: u64,
}

impl Usage {
    pub(crate) fn into_json(self) -> Value {
        let total = if self.total_tokens > 0 {
            self.total_tokens
        } else {
            self.input + self.output + self.cache_read + self.cache_write
        };
        json!({
            "input": self.input,
            "output": self.output,
            "cacheRead": self.cache_read,
            "cacheWrite": self.cache_write,
            "totalTokens": total,
            "cost": {
                "input": 0.0,
                "output": 0.0,
                "cacheRead": 0.0,
                "cacheWrite": 0.0,
                "total": 0.0,
            }
        })
    }
}

/// Deterministic pi session ID for an imported external chat.
pub fn imported_session_id(harness: Harness, source_id: &str) -> String {
    let key = format!("{}:{source_id}", harness.as_str());
    Uuid::new_v5(&IMPORT_NAMESPACE, key.as_bytes()).to_string()
}

pub fn status(existing_ids: &FxHashSet<String>) -> Vec<HarnessStatus> {
    status_in(&Roots::discover(), existing_ids)
}

pub fn status_in(roots: &Roots, existing_ids: &FxHashSet<String>) -> Vec<HarnessStatus> {
    Harness::ALL
        .into_iter()
        .map(|harness| harness_status(roots, harness, existing_ids))
        .collect()
}

fn harness_status(
    roots: &Roots,
    harness: Harness,
    existing_ids: &FxHashSet<String>,
) -> HarnessStatus {
    let (detected, candidates) = discover_harness(roots, harness);
    let mut imported = 0;
    let mut unsynced = 0;
    for candidate in candidates {
        let target_id = imported_session_id(harness, &candidate.source_id);
        if existing_ids.contains(&target_id) {
            imported += 1;
        } else if is_importable(harness, &candidate.path) {
            unsynced += 1;
        }
    }
    HarnessStatus {
        harness,
        detected: detected || imported > 0 || unsynced > 0,
        total: imported + unsynced,
        imported,
        unsynced,
    }
}

pub fn prepare_import(
    harness: Harness,
    sessions_dir: &Path,
    existing_ids: &FxHashSet<String>,
    known_cwds: &[PathBuf],
) -> PreparedImport {
    prepare_import_in(
        &Roots::discover(),
        harness,
        sessions_dir,
        existing_ids,
        known_cwds,
    )
}

pub fn prepare_import_in(
    roots: &Roots,
    harness: Harness,
    sessions_dir: &Path,
    existing_ids: &FxHashSet<String>,
    known_cwds: &[PathBuf],
) -> PreparedImport {
    let (_, candidates) = discover_harness(roots, harness);
    let codex_titles = match (harness, &roots.codex_dir) {
        (Harness::Codex, Some(dir)) => codex::load_titles(dir),
        _ => FxHashMap::default(),
    };
    let canonical_known = build_known_cwds(known_cwds);
    let mut staged = Vec::new();
    let mut skipped = 0;
    let mut failed = 0;
    let mut errors = Vec::new();
    let mut seen_ids = existing_ids.clone();

    for candidate in candidates {
        let target_id = imported_session_id(harness, &candidate.source_id);
        if seen_ids.contains(&target_id) {
            skipped += 1;
            continue;
        }
        let parsed = match harness {
            Harness::Claude => claude::parse(&candidate.path, roots.home_dir.as_deref()),
            Harness::Codex => {
                codex::parse(&candidate.path, roots.home_dir.as_deref(), &codex_titles)
            }
        };
        match parsed {
            Ok(Some(mut session)) => {
                session.cwd =
                    normalize_cwd(&session.cwd, roots.codex_dir.as_deref(), &canonical_known);
                repair_dangling_tool_calls(&mut session.items);
                match stage_pi_session(sessions_dir, &target_id, &session) {
                    Ok(item) => {
                        seen_ids.insert(target_id);
                        staged.push(item);
                    }
                    Err(e) => {
                        failed += 1;
                        if errors.len() < 5 {
                            errors.push(format!("{}: {e:#}", candidate.path.display()));
                        }
                    }
                }
            }
            Ok(None) => {
                skipped += 1;
            }
            Err(e) => {
                failed += 1;
                if errors.len() < 5 {
                    errors.push(format!("{}: {e:#}", candidate.path.display()));
                }
            }
        }
    }

    PreparedImport {
        harness,
        staged,
        skipped,
        failed,
        errors,
    }
}

fn discover_harness(roots: &Roots, harness: Harness) -> (bool, Vec<SourceSession>) {
    match harness {
        Harness::Claude => match &roots.claude_dir {
            Some(dir) if dir.is_dir() => (true, claude::discover(dir)),
            _ => (false, Vec::new()),
        },
        Harness::Codex => match &roots.codex_dir {
            Some(dir) if dir.is_dir() => (true, codex::discover(dir)),
            _ => (false, Vec::new()),
        },
    }
}

fn is_importable(harness: Harness, path: &Path) -> bool {
    match harness {
        Harness::Claude => claude::has_messages(path),
        Harness::Codex => codex::has_messages(path),
    }
}

fn build_known_cwds(known_cwds: &[PathBuf]) -> FxHashMap<PathBuf, PathBuf> {
    let mut map = FxHashMap::default();
    for path in known_cwds {
        let cleaned = clean_path(path);
        map.entry(cleaned.clone()).or_insert_with(|| path.clone());
        if let Ok(canonical) = std::fs::canonicalize(path) {
            map.entry(canonical).or_insert_with(|| path.clone());
        }
    }
    map
}

/// Normalize an imported session's working directory so chats from Claude Code, Codex, and Piron
/// for the same folder land under one project in Piron.
fn normalize_cwd(
    raw: &Path,
    codex_dir: Option<&Path>,
    known: &FxHashMap<PathBuf, PathBuf>,
) -> PathBuf {
    let cleaned = clean_path(raw);
    let candidate = unwrap_harness_worktree(&cleaned, codex_dir).unwrap_or(cleaned);
    let canonical = std::fs::canonicalize(&candidate).ok();
    if let Some(canon) = &canonical
        && let Some(existing) = known.get(canon)
    {
        return existing.clone();
    }
    if let Some(existing) = known.get(&candidate) {
        return existing.clone();
    }
    canonical.unwrap_or(candidate)
}

/// Strip trailing separators and redundant `.` segments without touching symlinks.
fn clean_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir if !out.as_os_str().is_empty() => {}
            other => out.push(other),
        }
    }
    if out.as_os_str().is_empty() {
        path.to_path_buf()
    } else {
        out
    }
}

/// Map harness-managed ephemeral worktrees back to their main repository root:
/// - Claude Code: `<repo>/.claude/worktrees/<name>` -> `<repo>`
/// - Codex: `<codex_dir>/worktrees/<id>/<repo>` -> main repo from `.git` file's `gitdir:`
fn unwrap_harness_worktree(path: &Path, codex_dir: Option<&Path>) -> Option<PathBuf> {
    // Claude Code: <repo>/.claude/worktrees/<name>
    if let Some(worktrees_dir) = path.parent()
        && worktrees_dir.file_name().and_then(|n| n.to_str()) == Some("worktrees")
        && let Some(claude_meta) = worktrees_dir.parent()
        && claude_meta.file_name().and_then(|n| n.to_str()) == Some(".claude")
        && let Some(repo) = claude_meta.parent()
        && !repo.as_os_str().is_empty()
    {
        return Some(repo.to_path_buf());
    }

    // Codex: <codex_dir>/worktrees/<id>/<repo>
    let in_codex_worktrees = codex_dir.is_some_and(|dir| {
        let wt_root = dir.join("worktrees");
        path.starts_with(&wt_root)
            || std::fs::canonicalize(&wt_root)
                .ok()
                .is_some_and(|canon| path.starts_with(canon))
    });
    if in_codex_worktrees {
        return main_repo_from_git_file(path);
    }

    None
}

/// Read a git worktree's `.git` file (`gitdir: <repo>/.git/worktrees/<name>`) and return `<repo>`.
fn main_repo_from_git_file(worktree: &Path) -> Option<PathBuf> {
    let dot_git = worktree.join(".git");
    if !dot_git.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(dot_git).ok()?;
    let gitdir_raw = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    let gitdir = {
        let p = Path::new(gitdir_raw);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            worktree.join(p)
        }
    };
    let worktrees_dir = gitdir.parent()?;
    if worktrees_dir.file_name().and_then(|n| n.to_str()) != Some("worktrees") {
        return None;
    }
    let common_git = worktrees_dir.parent()?;
    if common_git.file_name().and_then(|n| n.to_str()) != Some(".git") {
        return None;
    }
    common_git.parent().map(Path::to_path_buf)
}

/// Ensure every assistant toolCall has a matching toolResult before the next turn or end of file.
pub(crate) fn repair_dangling_tool_calls(items: &mut Vec<Item>) {
    let mut out = Vec::with_capacity(items.len());
    let mut pending: Vec<(String, String, DateTime<Utc>)> = Vec::new();

    let flush_pending = |pending: &mut Vec<(String, String, DateTime<Utc>)>,
                         out: &mut Vec<Item>| {
        for (id, name, timestamp) in pending.drain(..) {
            out.push(Item::ToolResult {
                timestamp,
                tool_call_id: id,
                tool_name: name,
                content: vec![UserBlock::Text(
                    "Tool call did not complete before the session ended.".to_owned(),
                )],
                is_error: true,
            });
        }
    };

    for item in items.drain(..) {
        match item {
            Item::ToolResult {
                ref tool_call_id, ..
            } => {
                if let Some(pos) = pending.iter().position(|(id, _, _)| id == tool_call_id) {
                    pending.remove(pos);
                }
                out.push(item);
            }
            Item::Assistant {
                timestamp,
                ref content,
                ..
            } => {
                flush_pending(&mut pending, &mut out);
                for block in content {
                    if let AssistantBlock::ToolCall { id, name, .. } = block {
                        pending.push((id.clone(), name.clone(), timestamp));
                    }
                }
                out.push(item);
            }
            other => {
                flush_pending(&mut pending, &mut out);
                out.push(other);
            }
        }
    }
    flush_pending(&mut pending, &mut out);
    *items = out;
}

fn stage_pi_session(
    sessions_dir: &Path,
    session_id: &str,
    session: &ImportedSession,
) -> Result<StagedSession> {
    if session.items.is_empty() {
        bail!("session has no messages");
    }
    let folder = session_folder(sessions_dir, &session.cwd)?;
    std::fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;

    let stamp = session.created.format("%Y-%m-%dT%H-%M-%S-%3fZ");
    let target = folder.join(format!("{stamp}_{session_id}.jsonl"));
    let temp = NamedTempFile::new_in(&folder)
        .with_context(|| format!("creating temporary file in {}", folder.display()))?;

    {
        let mut writer = BufWriter::new(temp.as_file());
        write_pi_jsonl(&mut writer, session_id, session)?;
        writer.flush()?;
    }
    temp.as_file().sync_all()?;

    Ok(StagedSession {
        id: session_id.to_owned(),
        temp,
        target,
    })
}

fn write_pi_jsonl(
    writer: &mut impl Write,
    session_id: &str,
    session: &ImportedSession,
) -> Result<()> {
    let created_iso = iso(session.created);
    write_line(
        writer,
        &json!({
            "type": "session",
            "version": 3,
            "id": session_id,
            "timestamp": created_iso,
            "cwd": session.cwd,
        }),
    )?;

    let mut next_id: u32 = 1;
    let mut parent: Option<String> = None;

    let alloc = |next_id: &mut u32| -> String {
        let id = format!("{:08x}", *next_id);
        *next_id += 1;
        id
    };

    // Record import provenance as a plain custom entry (ignored by pi LLM context).
    let meta_id = alloc(&mut next_id);
    write_line(
        writer,
        &json!({
            "type": "custom",
            "id": meta_id,
            "parentId": parent,
            "timestamp": created_iso,
            "customType": "piron.import",
            "data": {
                "harness": session.harness.as_str(),
                "sourceId": session.source_id,
            },
        }),
    )?;
    parent = Some(meta_id);

    if let Some(title) = session
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        let id = alloc(&mut next_id);
        write_line(
            writer,
            &json!({
                "type": "session_info",
                "id": id,
                "parentId": parent,
                "timestamp": created_iso,
                "name": title,
            }),
        )?;
        parent = Some(id);
    }

    for item in &session.items {
        let id = alloc(&mut next_id);
        let entry = match item {
            Item::ModelChange {
                timestamp,
                provider,
                model_id,
            } => json!({
                "type": "model_change",
                "id": id,
                "parentId": parent,
                "timestamp": iso(*timestamp),
                "provider": provider,
                "modelId": model_id,
            }),
            Item::ThinkingLevelChange { timestamp, level } => json!({
                "type": "thinking_level_change",
                "id": id,
                "parentId": parent,
                "timestamp": iso(*timestamp),
                "thinkingLevel": level,
            }),
            Item::User { timestamp, content } => json!({
                "type": "message",
                "id": id,
                "parentId": parent,
                "timestamp": iso(*timestamp),
                "message": {
                    "role": "user",
                    "content": user_blocks_json(content),
                    "timestamp": timestamp.timestamp_millis(),
                },
            }),
            Item::Assistant {
                timestamp,
                provider,
                api,
                model,
                stop_reason,
                usage,
                content,
                ..
            } => json!({
                "type": "message",
                "id": id,
                "parentId": parent,
                "timestamp": iso(*timestamp),
                "message": {
                    "role": "assistant",
                    "content": assistant_blocks_json(content),
                    "api": api,
                    "provider": provider,
                    "model": model,
                    "usage": usage.into_json(),
                    "stopReason": stop_reason,
                    "timestamp": timestamp.timestamp_millis(),
                },
            }),
            Item::ToolResult {
                timestamp,
                tool_call_id,
                tool_name,
                content,
                is_error,
            } => json!({
                "type": "message",
                "id": id,
                "parentId": parent,
                "timestamp": iso(*timestamp),
                "message": {
                    "role": "toolResult",
                    "toolCallId": tool_call_id,
                    "toolName": tool_name,
                    "content": tool_result_blocks_json(content),
                    "isError": is_error,
                    "timestamp": timestamp.timestamp_millis(),
                },
            }),
            Item::Compaction {
                timestamp,
                summary,
                tokens_before,
            } => json!({
                "type": "compaction",
                "id": id,
                "parentId": parent,
                "timestamp": iso(*timestamp),
                // Retain-none compaction points to its own ID so pi replaces earlier context
                // with the summary while keeping pre-compaction turns visible in history.
                "summary": summary,
                "firstKeptEntryId": id,
                "tokensBefore": tokens_before,
            }),
        };
        write_line(writer, &entry)?;
        parent = Some(id);
    }

    Ok(())
}

fn user_blocks_json(blocks: &[UserBlock]) -> Value {
    if let [UserBlock::Text(text)] = blocks {
        return Value::String(text.clone());
    }
    tool_result_blocks_json(blocks)
}

fn tool_result_blocks_json(blocks: &[UserBlock]) -> Value {
    Value::Array(
        blocks
            .iter()
            .map(|b| match b {
                UserBlock::Text(text) => json!({ "type": "text", "text": text }),
                UserBlock::Image(image) => json!({
                    "type": "image",
                    "data": image.data,
                    "mimeType": image.mime_type,
                }),
            })
            .collect(),
    )
}

fn assistant_blocks_json(blocks: &[AssistantBlock]) -> Value {
    Value::Array(
        blocks
            .iter()
            .map(|b| match b {
                AssistantBlock::Text(text) => json!({ "type": "text", "text": text }),
                AssistantBlock::Thinking(thinking) => json!({
                    "type": "thinking",
                    "thinking": thinking,
                }),
                AssistantBlock::ToolCall {
                    id,
                    name,
                    arguments,
                } => json!({
                    "type": "toolCall",
                    "id": id,
                    "name": name,
                    "arguments": arguments,
                }),
            })
            .collect(),
    )
}

fn write_line(writer: &mut impl Write, value: &Value) -> Result<()> {
    serde_json::to_writer(&mut *writer, value)?;
    writer.write_all(b"\n")?;
    Ok(())
}

fn iso(timestamp: DateTime<Utc>) -> String {
    timestamp.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub(crate) fn parse_timestamp(value: Option<&Value>) -> Option<DateTime<Utc>> {
    match value? {
        Value::String(s) => DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|dt| dt.with_timezone(&Utc)),
        Value::Number(n) => {
            let v = n.as_i64()?;
            // Heuristic: milliseconds are > 1e12, seconds are smaller.
            if v > 1_000_000_000_000 {
                DateTime::from_timestamp_millis(v)
            } else {
                DateTime::from_timestamp(v, 0)
            }
        }
        _ => None,
    }
}

pub(crate) fn parse_data_url(url: &str) -> Option<Image> {
    let rest = url.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    let mime = meta.strip_suffix(";base64")?;
    if mime.is_empty() || data.is_empty() {
        return None;
    }
    Some(Image {
        mime_type: mime.to_owned(),
        data: data.to_owned(),
    })
}

pub(crate) fn file_modified(path: &Path) -> DateTime<Utc> {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map(DateTime::<Utc>::from)
        .unwrap_or_else(|_| Utc::now())
}
