mod details;
mod nested;

pub use details::{Details, PrState, PullRequest};

pub use nested::NestedCall;
pub(crate) use nested::{merge as merge_calls, progress as call_progress};

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use anyhow::{Context, Result};
use chrono::DateTime;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::jsonl::{self, Mark, Reopen, read_header, read_line};
use crate::text::clipped;
use crate::{Image, skills};
use piron_json_file::fix_surrogates;

const MAX_FILES: usize = 8;
/// Covers about 99% of real bash commands; longer ones are mostly heredocs writing files.
const TOOL_CHARS: usize = 4000;

const COMPACTED: &str = "Compacted the conversation.";

const LIVE_ID: &str = "live-";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    /// The id of the message's first entry, or `live-<n>` for a message
    /// pi hasn't written yet.
    pub id: String,
    pub role: Role,
    pub created_at: i64,
    pub ended_at: i64,
    pub status: MessageStatus,
    pub parts: Vec<Part>,
}

impl Message {
    /// Whether pi has written the message, so its id stays.
    pub fn written(&self) -> bool {
        !self.id.starts_with(LIVE_ID)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageStatus {
    Complete,
    Streaming,
    Aborted,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptHelper {
    Define(String),
    Use(String),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Part {
    Text {
        text: String,
    },
    Thinking {
        text: String,
    },
    Tool {
        id: String,
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        helper: Option<ScriptHelper>,
        subject: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        state: ToolState,
        calls: Vec<NestedCall>,
    },
    Image {
        index: usize,
    },
    Error {
        error: String,
        /// Failed replies in a row, as pi's auto-retry leaves them; `error` is the last one's.
        attempts: u32,
    },
    Note {
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolState {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutput {
    pub name: String,
    pub args: Value,
    pub text: String,
    pub images: Vec<Image>,
    pub details: Value,
    pub failed: bool,
    pub running: bool,
    pub truncated: bool,
}

pub const MAX_OUTPUT: usize = 1 << 20;

/// A snapshot of the events that can still be ahead of the session file.
#[derive(Debug, Clone, Default)]
pub struct Tail {
    pub(crate) messages: Vec<Arc<Value>>,
    pub(crate) streaming: Option<Arc<Value>>,
    pub(crate) calls: HashMap<String, Vec<NestedCall>>,
}

pub const LATEST: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Window {
    Latest(usize),
    /// Anchor paging to a message; fall back to the latest page if its branch disappeared.
    From {
        id: String,
        earlier: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub total: usize,
    pub messages: Vec<Arc<Message>>,
    pub leaf: Option<String>,
}

impl Page {
    pub fn older(&self) -> usize {
        self.total - self.messages.len()
    }
}

#[derive(Debug, Default)]
pub struct Transcripts {
    files: Vec<(PathBuf, Scan)>,
}

impl Transcripts {
    /// Deduplicate file and live messages by role, timestamp and tool-call id.
    pub fn page(&mut self, path: Option<&Path>, tail: &Tail, window: &Window) -> Result<Page> {
        match path {
            Some(path) => self.scan(path)?.page(path, tail, window),
            None => Scan::default().page(Path::new(""), tail, window),
        }
    }

    pub fn details(&mut self, path: &Path) -> Result<Details> {
        let scan = self.scan(path)?;
        let mut seen = FxHashSet::default();
        let pull_requests = scan
            .branch
            .chain
            .iter()
            .flat_map(|&i| &scan.entries[i].pull_requests)
            .filter(|pr| seen.insert(pr.url.as_str()))
            .cloned()
            .collect();
        Ok(Details {
            compactions: scan
                .entries
                .iter()
                .filter(|entry| entry.kind == Kind::Compaction)
                .count(),
            pull_requests,
        })
    }

    pub fn tool(&mut self, path: &Path, call: &str) -> Result<Option<ToolOutput>> {
        let scan = self.scan(path)?;
        if let Some(&i) = scan.by_id.get(call) {
            let entry: FullEntry = scan.parse(path, i)?;
            return Ok(entry
                .message
                .filter(|m| m.role == "bashExecution")
                .map(|m| {
                    let (text, truncated) = capped(m.output.unwrap_or_default());
                    ToolOutput {
                        name: "bash".to_owned(),
                        args: serde_json::json!({"command": m.command}),
                        text,
                        images: Vec::new(),
                        details: Value::Null,
                        failed: m.cancelled || m.exit_code.is_some_and(|code| code != 0),
                        running: false,
                        truncated,
                    }
                }));
        }
        let is_result = |meta: &Meta| {
            meta.stamp
                .as_ref()
                .is_some_and(|s| s.role() == "toolResult" && s.call() == Some(call))
        };
        let Some(result) = scan.entries.iter().rposition(is_result) else {
            return Ok(None);
        };
        let message = scan
            .parse::<FullEntry>(path, result)?
            .message
            .unwrap_or_default();
        let mut args = Value::Null;
        let mut at = scan.entries[result].parent;
        while let Some(i) = at {
            if scan.entries[i]
                .stamp
                .as_ref()
                .is_some_and(|s| s.role() == "assistant")
            {
                let reply = scan
                    .parse::<FullEntry>(path, i)?
                    .message
                    .unwrap_or_default();
                if let Value::Array(mut blocks) = reply.content
                    && let Some(block) = blocks.iter_mut().find(|b| b["id"] == call)
                    && let Some(arguments) = block.get_mut("arguments")
                {
                    args = arguments.take();
                }
                break;
            }
            at = scan.entries[i].parent;
        }
        let (text, images) = output(&message.content);
        let (text, truncated) = capped(text);
        Ok(Some(ToolOutput {
            name: message.tool_name.unwrap_or_default(),
            args,
            text,
            images,
            details: message.details,
            failed: message.is_error,
            running: false,
            truncated,
        }))
    }

    pub fn image(&mut self, path: &Path, entry: &str, index: usize) -> Result<Option<Image>> {
        let scan = self.scan(path)?;
        let Some(&i) = scan.by_id.get(entry) else {
            return Ok(None);
        };
        let entry: FullEntry = scan.parse(path, i)?;
        let content = entry.message.map_or(entry.content, |m| m.content);
        let Value::Array(blocks) = content else {
            return Ok(None);
        };
        Ok(blocks
            .into_iter()
            .filter(|b| b["type"] == "image")
            .filter_map(|block| Image::deserialize(block).ok())
            .nth(index))
    }

    fn scan(&mut self, path: &Path) -> Result<&mut Scan> {
        if let Some(at) = self.files.iter().position(|(p, _)| p == path) {
            let last = self.files.len() - 1;
            if at != last {
                self.files[at..].rotate_left(1);
            }
            let result = match self.files[last].1.update(path) {
                Ok(true) => Ok(()),
                Ok(false) => Scan::read(path).map(|scan| self.files[last].1 = scan),
                Err(e) => Err(e),
            };
            if let Err(e) = result {
                self.files.pop();
                return Err(e);
            }
            return Ok(&mut self.files[last].1);
        }
        if self.files.len() == MAX_FILES {
            self.files.remove(0);
        }
        let scan = Scan::read(path)?;
        self.files.push((path.to_owned(), scan));
        Ok(&mut self.files.last_mut().expect("just pushed").1)
    }
}

const RENDERED_MAX: usize = 128;
const RENDERED_PRUNE: usize = 160;

#[derive(Debug, Default)]
struct Scan {
    id: String,
    version: u32,
    offset: u64,
    len: u64,
    modified: Option<SystemTime>,
    entries: Vec<Meta>,
    by_id: FxHashMap<String, usize>,
    branch: Branch,
    rendered: FxHashMap<(usize, usize), (u64, Arc<Message>)>,
    clock: u64,
}

/// Cached active branch state so live streaming deltas don't walk the whole session history.
#[derive(Debug, Default)]
struct Branch {
    chain: Vec<usize>,
    written: FxHashSet<Stamp>,
    groups: Vec<Vec<usize>>,
    /// Maps a group's first file-entry index to its position in `groups` for O(1) `Window::From`.
    group_starts: FxHashMap<usize, usize>,
    in_turn: bool,
    /// True when the last non-hidden file entry is a Compaction preceded by an open turn:
    /// it starts a standalone group in the file alone, but joins that turn if followed by Turn.
    tail_compaction: bool,
}

impl Branch {
    fn push(&mut self, index: usize, meta: &Meta) {
        self.chain.push(index);
        if let Some(stamp) = &meta.stamp {
            self.written.insert(stamp.clone());
        }
        match meta.kind {
            Kind::Hidden => {}
            Kind::Starts => {
                self.group_starts.insert(index, self.groups.len());
                self.groups.push(vec![index]);
                self.in_turn = false;
                self.tail_compaction = false;
            }
            Kind::Compaction => {
                self.group_starts.insert(index, self.groups.len());
                self.groups.push(vec![index]);
                self.tail_compaction = self.in_turn;
                self.in_turn = false;
            }
            Kind::Turn => {
                if self.tail_compaction {
                    let compaction = self
                        .groups
                        .pop()
                        .expect("tail_compaction implies a trailing compaction group");
                    if let Some(&first) = compaction.first() {
                        self.group_starts.remove(&first);
                    }
                    let turn = self
                        .groups
                        .last_mut()
                        .expect("tail_compaction implies a preceding turn group");
                    turn.extend(compaction);
                    turn.push(index);
                } else if self.in_turn {
                    self.groups
                        .last_mut()
                        .expect("in_turn implies an open turn group")
                        .push(index);
                } else {
                    self.group_starts.insert(index, self.groups.len());
                    self.groups.push(vec![index]);
                }
                self.in_turn = true;
                self.tail_compaction = false;
            }
        }
    }

    fn rebuild(&mut self, entries: &[Meta]) {
        self.chain.clear();
        self.written.clear();
        self.groups.clear();
        self.group_starts.clear();
        self.in_turn = false;
        self.tail_compaction = false;
        let mut chain = Vec::new();
        let mut at = entries.len().checked_sub(1);
        while let Some(i) = at {
            chain.push(i);
            at = entries[i].parent;
        }
        for i in chain.into_iter().rev() {
            self.push(i, &entries[i]);
        }
    }
}

#[derive(Debug)]
struct Meta {
    id: String,
    parent: Option<usize>,
    start: u64,
    len: u64,
    kind: Kind,
    stamp: Option<Stamp>,
    /// Tool results render from metadata; avoid rereading their potentially large output.
    failed: bool,
    script_error: Option<Box<str>>,
    calls: Vec<NestedCall>,
    pull_requests: Vec<PullRequest>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Starts,
    Turn,
    /// A compaction belongs to the current turn only if the agent continues working after it.
    Compaction,
    Hidden,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Stamp {
    Message {
        role: Box<str>,
        time: i64,
        call: Option<Box<str>>,
    },
    Custom {
        kind: Box<str>,
        content: u64,
    },
}

impl Stamp {
    fn of(message: &Value) -> Option<Self> {
        let role = message["role"].as_str()?;
        if role == "custom" {
            return Some(Self::custom(
                message["customType"].as_str()?,
                &message["content"],
            ));
        }
        Some(Self::Message {
            role: role.into(),
            time: message["timestamp"].as_i64()?,
            call: message["toolCallId"].as_str().map(Into::into),
        })
    }

    fn custom(kind: &str, content: &Value) -> Self {
        // Pi gives the saved custom entry a new timestamp. Keep a fingerprint,
        // not a second copy of its content, to match it against the live event.
        let mut hash = DefaultHasher::new();
        content.hash(&mut hash);
        Self::Custom {
            kind: kind.into(),
            content: hash.finish(),
        }
    }

    fn role(&self) -> &str {
        match self {
            Self::Message { role, .. } => role,
            Self::Custom { .. } => "custom",
        }
    }

    fn call(&self) -> Option<&str> {
        match self {
            Self::Message { call, .. } => call.as_deref(),
            Self::Custom { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    File(usize),
    Live(usize),
}

impl Scan {
    fn parse<T: serde::de::DeserializeOwned>(&self, path: &Path, i: usize) -> Result<T> {
        let meta = &self.entries[i];
        let mut file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut buf = Vec::new();
        read_entry_bytes(&mut file, path, meta, &mut buf)?;
        serde_json::from_slice(&buf)
            .with_context(|| format!("{}: parsing entry {}", path.display(), meta.id))
    }

    fn read(path: &Path) -> Result<Self> {
        let (mut reader, len, modified) = jsonl::open(path)?;
        let mut buf = Vec::new();
        let Some(header) = read_header(&mut reader, &mut buf, path)? else {
            return Ok(Self::default());
        };
        let mut scan = Self {
            id: header.id,
            version: header.version,
            offset: header.len,
            len,
            modified: Some(modified),
            ..Self::default()
        };
        scan.read_entries(&mut reader, &mut buf, path)?;
        Ok(scan)
    }

    /// Scan what was appended since the last read; `false` if pi rewrote the
    /// file, so it needs a new scan.
    fn update(&mut self, path: &Path) -> Result<bool> {
        let Some(modified) = self.modified else {
            return Ok(false);
        };
        let mark = Mark {
            id: &self.id,
            version: self.version,
            offset: self.offset,
            len: self.len,
            modified,
        };
        match jsonl::reopen(path, &mark)? {
            Reopen::Unchanged => Ok(true),
            Reopen::Rewritten => Ok(false),
            Reopen::Appended {
                mut reader,
                len,
                modified,
            } => {
                self.len = len;
                self.modified = Some(modified);
                self.read_entries(&mut reader, &mut Vec::new(), path)?;
                Ok(true)
            }
        }
    }

    fn read_entries(
        &mut self,
        reader: &mut BufReader<File>,
        buf: &mut Vec<u8>,
        path: &Path,
    ) -> Result<()> {
        let mut diverged = false;
        while let Some(len) = read_line(reader, buf, path)? {
            let start = self.offset;
            self.offset += len;
            let Ok(line) = serde_json::from_slice::<Line>(buf) else {
                continue;
            };
            let kind = line.kind();
            let stamp = line.stamp();
            let failed = line.message.as_ref().is_some_and(|m| m.is_error);
            let calls = line.message.as_ref().map_or_else(Vec::new, |m| {
                let details = m
                    .details
                    .filter(|_| m.tool_name.as_deref() == Some("codemode"))
                    .and_then(|raw| serde_json::from_str(raw.get()).ok());
                nested::recorded(m.nested_calls.as_ref(), details.as_ref())
            });
            let script_error = line
                .message
                .as_ref()
                .filter(|m| {
                    failed && calls.is_empty() && m.tool_name.as_deref() == Some("codemode")
                })
                .and_then(|m| m.content)
                .and_then(|raw| serde_json::from_str(raw.get()).ok())
                .and_then(|content| script_error(&content))
                .map(String::into_boxed_str);
            let pull_requests = line
                .message
                .as_ref()
                .filter(|m| m.role == "assistant" && m.stop_reason.as_deref() == Some("stop"))
                .and_then(|m| m.content)
                .map_or_else(Vec::new, details::pull_requests);
            let Some(id) = line.id.map(Cow::into_owned) else {
                continue;
            };
            let parent = line
                .parent_id
                .and_then(|p| self.by_id.get(p.as_ref()).copied());
            let index = self.entries.len();
            self.by_id.insert(id.clone(), index);
            self.entries.push(Meta {
                id,
                parent,
                start,
                len,
                kind,
                stamp,
                failed,
                script_error,
                calls,
                pull_requests,
            });
            if !diverged {
                if self.branch.chain.last().copied() == parent {
                    self.branch.push(index, &self.entries[index]);
                } else {
                    diverged = true;
                }
            }
        }
        if diverged {
            self.branch.rebuild(&self.entries);
        }
        Ok(())
    }

    fn page(&mut self, path: &Path, tail: &Tail, window: &Window) -> Result<Page> {
        // The file can be any number of entries ahead of the events.
        let is_unwritten =
            |m: &Value| Stamp::of(m).is_none_or(|stamp| !self.branch.written.contains(&stamp));
        let streaming = tail.streaming.as_deref().filter(|m| is_unwritten(m));
        let live: Vec<&Value> = tail
            .messages
            .iter()
            .map(Arc::as_ref)
            .filter(|m| is_unwritten(m))
            .chain(streaming)
            .collect();
        let streaming = streaming.map(|_| live.len() - 1);

        let has_visible_live = live.iter().any(|m| message_kind(m) != Kind::Hidden);
        let (prefix_len, tail_groups) = if !has_visible_live {
            (self.branch.groups.len(), Vec::new())
        } else {
            let regroup = if self.branch.tail_compaction {
                2
            } else if self.branch.in_turn {
                1
            } else {
                0
            };
            let prefix_len = self.branch.groups.len().saturating_sub(regroup);
            let file_tail = self.branch.groups[prefix_len..]
                .iter()
                .flatten()
                .map(|&i| (Item::File(i), self.entries[i].kind));
            let live_items = live
                .iter()
                .enumerate()
                .map(|(i, m)| (Item::Live(i), message_kind(m)));
            (prefix_len, group(file_tail.chain(live_items)))
        };

        let total = prefix_len + tail_groups.len();
        let latest = |n: usize| total.saturating_sub(n);
        let skip = match window {
            Window::Latest(n) => latest(*n),
            Window::From { id, earlier } => {
                let in_prefix = self
                    .by_id
                    .get(id)
                    .and_then(|entry| self.branch.group_starts.get(entry).copied())
                    .filter(|&at| at < prefix_len);
                let found = in_prefix.or_else(|| {
                    tail_groups
                        .iter()
                        .position(|span| {
                            matches!(span.first(), Some(Item::File(i)) if self.entries[*i].id == *id)
                        })
                        .map(|at| prefix_len + at)
                });
                found.map_or_else(|| latest(LATEST), |at| at.saturating_sub(*earlier))
            }
        };

        let mut reader = None;
        let mut buf = Vec::new();
        let mut messages = Vec::with_capacity(total - skip);
        for span in &self.branch.groups[skip.min(prefix_len)..prefix_len] {
            let whole = span.first().copied().zip(span.last().copied());
            if let Some(message) =
                render_cached(&mut self.rendered, &mut self.clock, whole, || {
                    let mut pieces = Vec::with_capacity(span.len());
                    for &i in span {
                        pieces.extend(read_piece(&self.entries, &mut reader, &mut buf, path, i)?);
                    }
                    Ok(pieces)
                })?
            {
                messages.push(message);
            }
        }
        for span in &tail_groups[skip.saturating_sub(prefix_len)..] {
            let whole = match (span.first(), span.last()) {
                (Some(Item::File(first)), Some(Item::File(last))) => Some((*first, *last)),
                _ => None,
            };
            if let Some(message) =
                render_cached(&mut self.rendered, &mut self.clock, whole, || {
                    let mut pieces = Vec::with_capacity(span.len());
                    for item in span {
                        let piece = match *item {
                            Item::File(i) => {
                                read_piece(&self.entries, &mut reader, &mut buf, path, i)?
                            }
                            Item::Live(i) => Piece::live(i, live[i], streaming == Some(i)),
                        };
                        pieces.extend(piece);
                    }
                    Ok(pieces)
                })?
            {
                messages.push(message);
            }
        }
        if self.rendered.len() > RENDERED_PRUNE {
            let mut ticks: Vec<u64> = self.rendered.values().map(|(tick, _)| *tick).collect();
            let evict = ticks.len() - RENDERED_MAX;
            let (_, &mut cutoff, _) = ticks.select_nth_unstable(evict);
            self.rendered.retain(|_, (tick, _)| *tick >= cutoff);
        }
        let live = &tail.calls;
        if !live.is_empty() {
            for message in &mut messages {
                let has_live = message
                    .parts
                    .iter()
                    .any(|part| matches!(part, Part::Tool { id, .. } if live.contains_key(id)));
                if !has_live {
                    continue;
                }
                for part in &mut Arc::make_mut(message).parts {
                    if let Part::Tool {
                        id,
                        name,
                        subject,
                        state,
                        calls,
                        ..
                    } = part
                        && let Some(updates) = live.get(id)
                    {
                        *state = ToolState::Running;
                        nested::merge(calls, updates.clone());
                        if name == "codemode" && !calls.is_empty() {
                            *subject = None;
                        }
                    }
                }
            }
        }
        Ok(Page {
            total,
            messages,
            leaf: self.entries.last().map(|e| e.id.clone()),
        })
    }
}

fn render_cached(
    rendered: &mut FxHashMap<(usize, usize), (u64, Arc<Message>)>,
    clock: &mut u64,
    whole: Option<(usize, usize)>,
    build: impl FnOnce() -> Result<Vec<Piece>>,
) -> Result<Option<Arc<Message>>> {
    if let Some(key) = whole
        && let Some(entry) = rendered.get_mut(&key)
    {
        *clock += 1;
        entry.0 = *clock;
        return Ok(Some(Arc::clone(&entry.1)));
    }
    let Some(message) = render(build()?) else {
        return Ok(None);
    };
    let message = Arc::new(message);
    if let Some(key) = whole {
        *clock += 1;
        rendered.insert(key, (*clock, Arc::clone(&message)));
    }
    Ok(Some(message))
}

fn read_piece(
    entries: &[Meta],
    reader: &mut Option<BufReader<File>>,
    buf: &mut Vec<u8>,
    path: &Path,
    i: usize,
) -> Result<Option<Piece>> {
    let meta = &entries[i];
    if let Some(Stamp::Message { role, time, call }) = &meta.stamp
        && role.as_ref() == "toolResult"
    {
        let message = MessageView {
            role: role.to_string(),
            timestamp: Some(*time),
            tool_call_id: call.as_deref().map(Into::into),
            is_error: meta.failed,
            error_message: meta.script_error.as_deref().map(str::to_owned),
            calls: meta.calls.clone(),
            ..MessageView::default()
        };
        return Ok(Some(Piece::file(&meta.id, EntryView::message(message))));
    }
    let reader = match reader {
        Some(reader) => reader,
        None => reader.insert(BufReader::with_capacity(
            64 << 10,
            File::open(path).with_context(|| format!("opening {}", path.display()))?,
        )),
    };
    read_entry_bytes(reader, path, meta, buf)?;
    let parsed = match serde_json::from_slice::<EntryView>(buf) {
        Ok(entry) => Ok(Some(Piece::file(&meta.id, entry))),
        Err(e) => {
            eprintln!("{}: skipping entry {}: {e}", path.display(), meta.id);
            Ok(None)
        }
    };
    if buf.capacity() > 64 << 10 {
        *buf = Vec::new();
    }
    parsed
}

fn read_entry_bytes(
    reader: &mut (impl Read + Seek),
    path: &Path,
    meta: &Meta,
    buf: &mut Vec<u8>,
) -> Result<()> {
    reader.seek(SeekFrom::Start(meta.start))?;
    let len = usize::try_from(meta.len).context("a line longer than memory")?;
    buf.resize(len, 0);
    reader
        .read_exact(buf)
        .with_context(|| format!("reading {}", path.display()))?;
    fix_surrogates(buf);
    Ok(())
}

/// Group assistant work through the next prompt; keep a continued compaction inside its turn.
fn group(items: impl Iterator<Item = (Item, Kind)>) -> Vec<Vec<Item>> {
    let mut groups: Vec<Vec<Item>> = Vec::new();
    let mut in_turn = false;
    let mut items = items.filter(|(_, kind)| *kind != Kind::Hidden).peekable();
    while let Some((item, kind)) = items.next() {
        let joins = match kind {
            Kind::Turn => in_turn,
            Kind::Compaction => in_turn && matches!(items.peek(), Some((_, Kind::Turn))),
            Kind::Starts | Kind::Hidden => false,
        };
        if !joins {
            groups.push(Vec::new());
        }
        in_turn = kind == Kind::Turn || joins;
        groups
            .last_mut()
            .expect("a group was just pushed")
            .push(item);
    }
    groups
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
    #[serde(borrow)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    parent_id: Option<Cow<'a, str>>,
    display: Option<bool>,
    #[serde(borrow)]
    custom_type: Option<Cow<'a, str>>,
    #[serde(borrow)]
    content: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow)]
    message: Option<Head<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Head<'a> {
    #[serde(borrow)]
    role: Cow<'a, str>,
    display: Option<bool>,
    timestamp: Option<i64>,
    #[serde(borrow)]
    tool_call_id: Option<Cow<'a, str>>,
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    nested_calls: Option<nested::Calls>,
    #[serde(default)]
    #[serde(borrow)]
    details: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow)]
    tool_name: Option<Cow<'a, str>>,
    #[serde(borrow)]
    stop_reason: Option<Cow<'a, str>>,
    #[serde(borrow)]
    content: Option<&'a serde_json::value::RawValue>,
}

impl Line<'_> {
    fn stamp(&self) -> Option<Stamp> {
        if self.kind == "custom_message" {
            let content = serde_json::from_str(self.content?.get()).ok()?;
            return Some(Stamp::custom(self.custom_type.as_deref()?, &content));
        }
        let message = self.message.as_ref()?;
        Some(Stamp::Message {
            role: message.role.as_ref().into(),
            time: message.timestamp?,
            call: message.tool_call_id.as_deref().map(Into::into),
        })
    }

    fn kind(&self) -> Kind {
        match (&*self.kind, &self.message) {
            ("message", Some(message)) => role_kind(&message.role, message.display),
            ("compaction", _) => Kind::Compaction,
            ("branch_summary", _) => Kind::Starts,
            ("custom_message", _) if self.display == Some(true) => Kind::Starts,
            _ => Kind::Hidden,
        }
    }
}

fn role_kind(role: &str, display: Option<bool>) -> Kind {
    match role {
        "user" | "bashExecution" => Kind::Starts,
        "custom" if display == Some(true) => Kind::Starts,
        "assistant" | "toolResult" => Kind::Turn,
        _ => Kind::Hidden,
    }
}

fn message_kind(message: &Value) -> Kind {
    let role = message["role"].as_str().unwrap_or_default();
    role_kind(role, message["display"].as_bool())
}

/// Skip fields such as images and tool output during parsing, not after copying them.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EntryView {
    #[serde(rename = "type", default)]
    kind: String,
    timestamp: Option<String>,
    message: Option<MessageView>,
    summary: Option<String>,
    #[serde(default)]
    content: Content,
}

impl EntryView {
    fn message(message: MessageView) -> Self {
        Self {
            kind: "message".to_owned(),
            message: Some(message),
            ..Self::default()
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MessageView {
    #[serde(default)]
    role: String,
    timestamp: Option<i64>,
    #[serde(default)]
    content: Content,
    stop_reason: Option<String>,
    error_message: Option<String>,
    command: Option<String>,
    exit_code: Option<i64>,
    tool_call_id: Option<String>,
    #[serde(default)]
    is_error: bool,
    #[serde(skip)]
    calls: Vec<NestedCall>,
    #[serde(default)]
    cancelled: bool,
}

#[derive(Debug, Default)]
struct Content(Vec<Block>);

#[derive(Debug, Deserialize)]
struct Block {
    #[serde(rename = "type", default)]
    kind: String,
    text: Option<String>,
    thinking: Option<String>,
    id: Option<String>,
    name: Option<String>,
    arguments: Option<Arguments>,
}

#[derive(Debug, Default, Deserialize)]
struct Arguments {
    #[serde(default, deserialize_with = "string_argument")]
    action: Option<String>,
    #[serde(default, deserialize_with = "string_argument")]
    id: Option<String>,
    #[serde(default, deserialize_with = "string_argument")]
    path: Option<String>,
    #[serde(default, deserialize_with = "string_argument")]
    command: Option<String>,
    #[serde(default, deserialize_with = "string_argument")]
    code: Option<String>,
    #[serde(default, deserialize_with = "string_argument")]
    pattern: Option<String>,
}

// Extension tools can use the same keys as built-ins with unrelated JSON types.
fn string_argument<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => Some(s),
        _ => None,
    })
}

impl<'de> Deserialize<'de> for Content {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // By hand, since an untagged enum would copy all of it, images too.
        struct ContentVisitor;
        impl<'de> Visitor<'de> for ContentVisitor {
            type Value = Content;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a string or content blocks")
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<Content, E> {
                Ok(Content(vec![Block {
                    kind: "text".to_owned(),
                    text: Some(text.to_owned()),
                    thinking: None,
                    id: None,
                    name: None,
                    arguments: None,
                }]))
            }

            fn visit_unit<E: de::Error>(self) -> Result<Content, E> {
                Ok(Content::default())
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Content, A::Error> {
                let mut blocks = Vec::new();
                while let Some(block) = seq.next_element()? {
                    blocks.push(block);
                }
                Ok(Content(blocks))
            }
        }
        deserializer.deserialize_any(ContentVisitor)
    }
}

#[derive(Debug, Default, Deserialize)]
struct FullEntry {
    message: Option<FullMessage>,
    #[serde(default)]
    content: Value,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FullMessage {
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: Value,
    tool_name: Option<String>,
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    details: Value,
    command: Option<String>,
    output: Option<String>,
    exit_code: Option<i64>,
    #[serde(default)]
    cancelled: bool,
}

pub(crate) fn running_tool(tool: &Value) -> ToolOutput {
    let partial = &tool["partialResult"];
    let (text, images) = output(&partial["content"]);
    let (text, truncated) = capped(text);
    ToolOutput {
        name: tool["toolName"].as_str().unwrap_or_default().to_owned(),
        args: tool["args"].clone(),
        text,
        images,
        details: partial["details"].clone(),
        failed: false,
        running: true,
        truncated,
    }
}

fn output(content: &Value) -> (String, Vec<Image>) {
    if let Some(text) = content.as_str() {
        return (text.to_owned(), Vec::new());
    }
    let Some(blocks) = content.as_array() else {
        return (String::new(), Vec::new());
    };
    let texts: Vec<&str> = blocks
        .iter()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect();
    let images = blocks
        .iter()
        .filter(|b| b["type"] == "image")
        .filter_map(|b| Image::deserialize(b).ok())
        .collect();
    (texts.join("\n"), images)
}

fn capped(mut text: String) -> (String, bool) {
    if text.len() <= MAX_OUTPUT {
        return (text, false);
    }
    text.truncate(text.floor_char_boundary(MAX_OUTPUT));
    (text, true)
}

struct Piece {
    id: String,
    entry: EntryView,
    live: bool,
    streaming: bool,
}

impl Piece {
    fn file(id: &str, entry: EntryView) -> Self {
        Self {
            id: id.to_owned(),
            entry,
            live: false,
            streaming: false,
        }
    }

    fn live(i: usize, message: &Value, streaming: bool) -> Option<Self> {
        let record = nested::Calls::deserialize(&message["nestedCalls"]).ok();
        let details = (message["toolName"] == "codemode")
            .then(|| nested::Calls::deserialize(&message["details"]).ok())
            .flatten();
        let calls = nested::recorded(record.as_ref(), details.as_ref());
        let mut message = MessageView::deserialize(message).ok()?;
        message.calls = calls;
        Some(Self {
            id: format!("{LIVE_ID}{i}"),
            entry: EntryView::message(message),
            live: true,
            streaming,
        })
    }

    fn time(&self) -> i64 {
        let message_time = self.entry.message.as_ref().and_then(|m| m.timestamp);
        message_time
            .or_else(|| {
                let time = self.entry.timestamp.as_deref()?;
                Some(DateTime::parse_from_rfc3339(time).ok()?.timestamp_millis())
            })
            .unwrap_or_default()
    }
}

fn render(mut pieces: Vec<Piece>) -> Option<Message> {
    let first = pieces.first()?;
    let mut message = Message {
        id: first.id.clone(),
        role: Role::System,
        created_at: first.time(),
        ended_at: pieces.last().map_or(0, Piece::time),
        status: MessageStatus::Complete,
        parts: Vec::new(),
    };
    match (
        first.entry.kind.as_str(),
        first.entry.message.as_ref().map(|m| m.role.as_str()),
    ) {
        ("message", Some("user")) => {
            let m = pieces.swap_remove(0).entry.message.expect("matched above");
            message.role = Role::User;
            message.parts = content_parts(m.content);
            for part in &mut message.parts {
                if let Part::Text { text } = part
                    && let Cow::Owned(typed) = skills::as_typed(text)
                {
                    *text = typed;
                }
            }
        }
        ("message", Some("bashExecution")) => {
            let first = pieces.swap_remove(0);
            let m = first.entry.message.expect("matched above");
            message.role = Role::User;
            let failed = m.cancelled || m.exit_code.is_some_and(|code| code != 0);
            message.parts = vec![Part::Tool {
                id: first.id,
                name: "bash".to_owned(),
                helper: None,
                subject: clipped(m.command.as_deref().unwrap_or_default(), TOOL_CHARS),
                error: None,
                state: if failed {
                    ToolState::Failed
                } else {
                    ToolState::Done
                },
                calls: Vec::new(),
            }];
        }
        ("message", Some("custom")) => {
            let m = pieces.swap_remove(0).entry.message.expect("matched above");
            message.parts = content_parts(m.content);
        }
        ("custom_message", _) => {
            message.parts = content_parts(pieces.swap_remove(0).entry.content);
        }
        ("compaction", _) => {
            message.parts = vec![Part::Text {
                text: COMPACTED.to_owned(),
            }];
        }
        ("branch_summary", _) => {
            let summary = first.entry.summary.as_deref().unwrap_or_default();
            message.parts = vec![Part::Text {
                text: format!("Came back from another branch: {summary}"),
            }];
        }
        _ => {
            message.role = Role::Assistant;
            render_turn(pieces, &mut message);
        }
    }
    Some(message)
}

fn render_turn(pieces: Vec<Piece>, message: &mut Message) {
    // Tool results come after their calls, so states are settled at the end.
    let mut results = FxHashMap::default();
    let mut calls: Vec<(usize, bool)> = Vec::new();
    let mut parts = Vec::new();
    for piece in pieces {
        if piece.entry.kind == "compaction" {
            parts.push(Part::Note {
                text: COMPACTED.to_owned(),
            });
            continue;
        }
        let Some(m) = piece.entry.message else {
            continue;
        };
        match m.role.as_str() {
            "toolResult" => {
                if let Some(id) = m.tool_call_id {
                    results.insert(id, (m.is_error, m.calls, m.error_message));
                }
            }
            "assistant" => {
                for block in m.content.0 {
                    let shown = |text: Option<String>| text.filter(|t| !t.trim().is_empty());
                    match block.kind.as_str() {
                        "text" => parts.extend(shown(block.text).map(|text| Part::Text { text })),
                        "thinking" => {
                            parts.extend(shown(block.thinking).map(|text| Part::Thinking { text }));
                        }
                        "toolCall" => {
                            calls.push((parts.len(), piece.live));
                            parts.push(tool_part(block));
                        }
                        _ => {}
                    }
                }
                message.status = MessageStatus::Complete;
                match m.stop_reason.as_deref() {
                    Some("error") => {
                        let error = m
                            .error_message
                            .unwrap_or_else(|| "The model failed.".to_owned());
                        match parts.last_mut() {
                            Some(Part::Error {
                                error: last,
                                attempts,
                            }) => {
                                *last = error;
                                *attempts += 1;
                            }
                            _ => parts.push(Part::Error { error, attempts: 1 }),
                        }
                    }
                    Some("length") => parts.push(Part::Error {
                        error: "The reply hit the model's length limit.".to_owned(),
                        attempts: 1,
                    }),
                    Some("aborted") => message.status = MessageStatus::Aborted,
                    _ => {}
                }
                if piece.streaming {
                    message.status = MessageStatus::Streaming;
                }
            }
            _ => {}
        }
    }
    for (at, live) in calls {
        if let Part::Tool {
            id,
            name,
            subject,
            error,
            state,
            calls,
            ..
        } = &mut parts[at]
        {
            match results.remove(id.as_str()) {
                Some((is_error, nested, detail)) => {
                    *state = if is_error {
                        ToolState::Failed
                    } else {
                        ToolState::Done
                    };
                    if name == "codemode" {
                        if !nested.is_empty() {
                            *subject = None;
                        } else if is_error {
                            *error = detail;
                        }
                    }
                    *calls = nested;
                }
                None => {
                    *state = if live {
                        ToolState::Running
                    } else {
                        ToolState::Done
                    };
                }
            }
        }
    }
    message.parts = parts;
}

fn content_parts(content: Content) -> Vec<Part> {
    let mut images = 0..;
    content
        .0
        .into_iter()
        .filter_map(|block| match block.kind.as_str() {
            "text" => Some(Part::Text {
                text: block.text.filter(|text| !text.is_empty())?,
            }),
            "image" => Some(Part::Image {
                index: images.next()?,
            }),
            _ => None,
        })
        .collect()
}

// pi appends the error after any text the script printed.
pub(crate) fn script_error(content: &Value) -> Option<String> {
    let mut texts = content
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["text"].as_str())
        .chain(content.as_str());
    let first = texts.next()?;
    // A truncated result can lose the error. Don't show ordinary output instead.
    if first.starts_with("Script failed\n") {
        return texts.rev().find_map(|text| {
            let (_, error) = text.rsplit_once("Script error:\n")?;
            clipped(error, TOOL_CHARS)
        });
    }
    clipped(first, TOOL_CHARS)
}

/// Label a leading, literal helper call, not a mention inside arbitrary JavaScript.
fn script_helper(code: &str) -> Option<ScriptHelper> {
    let mut expr = code.trim_start();
    while expr.starts_with("//") {
        expr = expr.split_once('\n')?.1.trim_start();
    }
    for prefix in ["return ", "text(", "await "] {
        if let Some(rest) = expr.strip_prefix(prefix) {
            expr = rest.trim_start();
        }
    }
    let (function, args) = expr.split_once('(')?;
    let args = args.trim_start();
    let quote = args
        .chars()
        .next()
        .filter(|c| matches!(c, '\'' | '"' | '`'))?;
    let (name, rest) = args[1..].split_once(quote)?;
    if name.is_empty()
        || name.len() > 80
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '$' | ':'))
    {
        return None;
    }
    let rest = rest.trim_start();
    match function.trim_end() {
        "define" => {
            rest.strip_prefix(',')?;
            Some(ScriptHelper::Define(name.into()))
        }
        "use" => {
            rest.strip_prefix(')')?.trim_start().strip_prefix('(')?;
            Some(ScriptHelper::Use(name.into()))
        }
        _ => None,
    }
}

fn tool_part(call: Block) -> Part {
    let name = call.name.unwrap_or_else(|| "tool".to_owned());
    let (subject, helper) = if name == "codemode" {
        let code = call.arguments.and_then(|args| args.code);
        let helper = code.as_deref().and_then(script_helper);
        (code, helper)
    } else {
        (tool_subject(&name, call.arguments.as_ref()), None)
    };
    Part::Tool {
        id: call.id.unwrap_or_default(),
        name,
        helper,
        subject,
        error: None,
        state: ToolState::Done,
        calls: Vec::new(),
    }
}

fn tool_subject(name: &str, args: Option<&Arguments>) -> Option<String> {
    let args = args?;
    let path = args.path.as_deref();
    let subject = match name {
        // File subjects are also open targets; only presentation may shorten them.
        "read" | "write" | "edit" => return path.filter(|p| !p.is_empty()).map(str::to_owned),
        "bash" => args.command.as_deref()?,
        "background_job" => match args.action.as_deref() {
            Some(action @ ("status" | "cancel")) => &format!("{action} {}", args.id.as_deref()?),
            Some("list") => "list",
            _ => args.command.as_deref()?,
        },
        "ls" => path?,
        "grep" if let Some(path) = path => &format!("{} in {path}", args.pattern.as_deref()?),
        "grep" | "find" => args.pattern.as_deref()?,
        _ => return None,
    };
    clipped(subject, TOOL_CHARS)
}
