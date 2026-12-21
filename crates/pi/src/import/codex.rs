use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rustc_hash::FxHashMap;
use serde_json::{Map, Value};

use super::{
    AssistantBlock, Harness, ImportedSession, Item, SourceSession, Usage, UserBlock, file_modified,
    parse_data_url, parse_timestamp,
};

const PROVIDER: &str = "openai-codex";
const API: &str = "openai-responses";

/// Read thread titles from `<codex_dir>/session_index.jsonl` (append-only; last non-empty name wins).
pub(super) fn load_titles(codex_dir: &Path) -> FxHashMap<String, String> {
    let mut titles = FxHashMap::default();
    let Ok(file) = File::open(codex_dir.join("session_index.jsonl")) else {
        return titles;
    };
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if let Some(id) = obj
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            && let Some(name) = obj
                .get("thread_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            titles.insert(id.to_owned(), name.to_owned());
        }
    }
    titles
}

/// Discover Codex CLI rollout files recursively under `<codex_dir>/sessions/`.
pub(super) fn discover(codex_dir: &Path) -> Vec<SourceSession> {
    let sessions_root = codex_dir.join("sessions");
    if !sessions_root.is_dir() {
        return Vec::new();
    }
    let mut paths = Vec::new();
    collect_jsonl(&sessions_root, &mut paths);
    paths.sort();

    let mut out = Vec::new();
    for path in paths {
        let Some(meta) = read_meta(&path) else {
            continue;
        };
        if meta.is_subagent {
            continue;
        }
        let source_id = meta.id.or_else(|| uuid_from_filename(&path));
        if let Some(source_id) = source_id {
            out.push(SourceSession { source_id, path });
        }
    }
    out
}

fn collect_jsonl(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            collect_jsonl(&path, out);
        } else if ft.is_file() && path.extension().is_some_and(|ext| ext == "jsonl") {
            out.push(path);
        }
    }
}

struct MetaProbe {
    id: Option<String>,
    is_subagent: bool,
}

fn read_meta(path: &Path) -> Option<MetaProbe> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    // session_meta is normally line 1; check up to 5 lines just in case.
    for _ in 0..5 {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if obj.get("type").and_then(Value::as_str) == Some("session_meta") {
            let payload = obj.get("payload");
            let id = payload
                .and_then(|p| p.get("id"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            // Subagent rollouts set source to an object like {"subagent": ...}.
            let is_subagent = payload
                .and_then(|p| p.get("source"))
                .is_some_and(Value::is_object);
            return Some(MetaProbe { id, is_subagent });
        }
    }
    Some(MetaProbe {
        id: None,
        is_subagent: false,
    })
}

fn uuid_from_filename(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    // Codex filenames end with a 36-char UUID: rollout-2026-...-<uuid>
    if stem.len() >= 36 {
        let tail = &stem[stem.len() - 36..];
        if uuid::Uuid::parse_str(tail).is_ok() {
            return Some(tail.to_owned());
        }
    }
    (!stem.is_empty()).then(|| stem.to_owned())
}

/// Fast streaming probe to check whether a Codex rollout has real user or assistant turns.
pub(super) fn has_messages(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return false,
            Ok(_) => {}
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.contains("\"response_item\"") && !trimmed.contains("\"compacted\"") {
            continue;
        }
        let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        match obj.get("type").and_then(Value::as_str) {
            Some("compacted") => {
                if obj
                    .pointer("/payload/message")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
                {
                    return true;
                }
            }
            Some("response_item") => {
                let Some(payload) = obj.get("payload") else {
                    continue;
                };
                if payload.get("type").and_then(Value::as_str) != Some("message") {
                    continue;
                }
                match payload.get("role").and_then(Value::as_str) {
                    Some("user") => {
                        if let Some(content) = payload.get("content")
                            && !parse_user_blocks(content).is_empty()
                        {
                            return true;
                        }
                    }
                    Some("assistant") => {
                        if let Some(content) = payload.get("content")
                            && !parse_assistant_texts(content).is_empty()
                        {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

struct PendingAssistant {
    timestamp: DateTime<Utc>,
    model: String,
    stop_reason: &'static str,
    usage: Usage,
    blocks: Vec<AssistantBlock>,
}

pub(super) fn parse(
    path: &Path,
    home_dir: Option<&Path>,
    titles: &FxHashMap<String, String>,
) -> Result<Option<ImportedSession>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("opening {}", path.display())),
    };
    let mut reader = BufReader::new(file);
    let mut line = String::new();

    let mut session_id: Option<String> = None;
    let mut cwd: Option<PathBuf> = None;
    let mut created: Option<DateTime<Utc>> = None;
    let mut event_title: Option<String> = None;
    let mut current_model: Option<String> = None;
    let mut emitted_model: Option<String> = None;
    let mut emitted_effort: Option<String> = None;

    let mut items: Vec<Item> = Vec::new();
    let mut tool_names: FxHashMap<String, String> = FxHashMap::default();
    let mut pending: Option<PendingAssistant> = None;
    let mut last_turn_tokens: u64 = 0;
    let mut last_time = file_modified(path);

    let flush_pending = |pending: &mut Option<PendingAssistant>, items: &mut Vec<Item>| {
        if let Some(pa) = pending.take()
            && !pa.blocks.is_empty()
        {
            items.push(Item::Assistant {
                timestamp: pa.timestamp,
                provider: PROVIDER.to_owned(),
                api: API.to_owned(),
                model: pa.model,
                stop_reason: pa.stop_reason,
                usage: pa.usage,
                content: pa.blocks,
                source_message_id: None,
            });
        }
    };

    loop {
        line.clear();
        if reader
            .read_line(&mut line)
            .with_context(|| format!("reading {}", path.display()))?
            == 0
        {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };

        let ts = parse_timestamp(obj.get("timestamp")).unwrap_or(last_time);
        last_time = ts;
        if created.is_none() {
            created = Some(ts);
        }

        let Some(payload) = obj.get("payload") else {
            continue;
        };

        match obj.get("type").and_then(Value::as_str) {
            Some("session_meta") => {
                if payload.get("source").is_some_and(Value::is_object) {
                    return Ok(None);
                }
                if let Some(id) = payload
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    session_id = Some(id.to_owned());
                }
                if let Some(dir) = payload
                    .get("cwd")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    cwd = Some(PathBuf::from(dir));
                }
                if let Some(meta_ts) = parse_timestamp(payload.get("timestamp")) {
                    created = Some(meta_ts);
                }
            }
            Some("turn_context") => {
                if cwd.is_none()
                    && let Some(dir) = payload
                        .get("cwd")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                {
                    cwd = Some(PathBuf::from(dir));
                }
                if let Some(model) = payload
                    .get("model")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    current_model = Some(model.to_owned());
                    if emitted_model.as_deref() != Some(model) {
                        flush_pending(&mut pending, &mut items);
                        items.push(Item::ModelChange {
                            timestamp: ts,
                            provider: PROVIDER.to_owned(),
                            model_id: model.to_owned(),
                        });
                        emitted_model = Some(model.to_owned());
                    }
                }
                if let Some(effort) = payload
                    .get("effort")
                    .and_then(Value::as_str)
                    .and_then(map_effort)
                    && emitted_effort.as_deref() != Some(effort)
                {
                    flush_pending(&mut pending, &mut items);
                    items.push(Item::ThinkingLevelChange {
                        timestamp: ts,
                        level: effort.to_owned(),
                    });
                    emitted_effort = Some(effort.to_owned());
                }
            }
            Some("response_item") => match payload.get("type").and_then(Value::as_str) {
                Some("message") => match payload.get("role").and_then(Value::as_str) {
                    Some("user") => {
                        if let Some(content) = payload.get("content") {
                            let blocks = parse_user_blocks(content);
                            if !blocks.is_empty() {
                                flush_pending(&mut pending, &mut items);
                                items.push(Item::User {
                                    timestamp: ts,
                                    content: blocks,
                                });
                            }
                        }
                    }
                    Some("assistant") => {
                        if let Some(content) = payload.get("content") {
                            let texts = parse_assistant_texts(content);
                            if !texts.is_empty() {
                                let pa = pending.get_or_insert_with(|| PendingAssistant {
                                    timestamp: ts,
                                    model: current_model
                                        .clone()
                                        .unwrap_or_else(|| "codex".to_owned()),
                                    stop_reason: "stop",
                                    usage: Usage::default(),
                                    blocks: Vec::new(),
                                });
                                pa.timestamp = ts;
                                for text in texts {
                                    pa.blocks.push(AssistantBlock::Text(text));
                                }
                            }
                        }
                    }
                    _ => {}
                },
                Some("reasoning") => {
                    let summary = parse_reasoning_summary(payload.get("summary"));
                    if !summary.is_empty() {
                        let pa = pending.get_or_insert_with(|| PendingAssistant {
                            timestamp: ts,
                            model: current_model.clone().unwrap_or_else(|| "codex".to_owned()),
                            stop_reason: "stop",
                            usage: Usage::default(),
                            blocks: Vec::new(),
                        });
                        pa.timestamp = ts;
                        pa.blocks.push(AssistantBlock::Thinking(summary));
                    }
                }
                Some("function_call") => {
                    let call_id = payload
                        .get("call_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let name = payload
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("tool")
                        .to_owned();
                    let arguments = parse_tool_arguments(&name, payload.get("arguments"));
                    if !call_id.is_empty() {
                        tool_names.insert(call_id.clone(), name.clone());
                    }
                    let pa = pending.get_or_insert_with(|| PendingAssistant {
                        timestamp: ts,
                        model: current_model.clone().unwrap_or_else(|| "codex".to_owned()),
                        stop_reason: "toolUse",
                        usage: Usage::default(),
                        blocks: Vec::new(),
                    });
                    pa.timestamp = ts;
                    pa.stop_reason = "toolUse";
                    pa.blocks.push(AssistantBlock::ToolCall {
                        id: call_id,
                        name,
                        arguments,
                    });
                }
                Some("custom_tool_call") => {
                    let call_id = payload
                        .get("call_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let name = payload
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("tool")
                        .to_owned();
                    let arguments = parse_tool_arguments(&name, payload.get("input"));
                    if !call_id.is_empty() {
                        tool_names.insert(call_id.clone(), name.clone());
                    }
                    let pa = pending.get_or_insert_with(|| PendingAssistant {
                        timestamp: ts,
                        model: current_model.clone().unwrap_or_else(|| "codex".to_owned()),
                        stop_reason: "toolUse",
                        usage: Usage::default(),
                        blocks: Vec::new(),
                    });
                    pa.timestamp = ts;
                    pa.stop_reason = "toolUse";
                    pa.blocks.push(AssistantBlock::ToolCall {
                        id: call_id,
                        name,
                        arguments,
                    });
                }
                Some("function_call_output" | "custom_tool_call_output") => {
                    flush_pending(&mut pending, &mut items);
                    let call_id = payload
                        .get("call_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let tool_name = tool_names
                        .get(&call_id)
                        .cloned()
                        .unwrap_or_else(|| "tool".to_owned());
                    let mut blocks = parse_tool_output(payload.get("output"));
                    if blocks.is_empty() {
                        blocks.push(UserBlock::Text(String::new()));
                    }
                    items.push(Item::ToolResult {
                        timestamp: ts,
                        tool_call_id: call_id,
                        tool_name,
                        content: blocks,
                        is_error: false,
                    });
                }
                _ => {}
            },
            Some("compacted") => {
                flush_pending(&mut pending, &mut items);
                if let Some(raw_msg) = payload
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    // Codex records its internal handoff-summary generation as an assistant
                    // response_item right before the compacted entry; drop that duplicate turn.
                    strip_duplicate_handoff(&mut items, raw_msg);
                    let summary = strip_codex_compaction_prefix(raw_msg);
                    items.push(Item::Compaction {
                        timestamp: ts,
                        summary,
                        tokens_before: last_turn_tokens,
                    });
                }
            }
            Some("event_msg") => match payload.get("type").and_then(Value::as_str) {
                Some("task_started" | "task_complete") => {
                    flush_pending(&mut pending, &mut items);
                }
                Some("token_count") => {
                    if let Some(usage) = parse_token_count(payload) {
                        if usage.total_tokens > 0 {
                            last_turn_tokens = usage.total_tokens;
                        }
                        if let Some(pa) = pending.as_mut() {
                            pa.usage = usage;
                        } else if let Some(Item::Assistant {
                            usage: prev_usage, ..
                        }) = items.last_mut()
                            && prev_usage.total_tokens == 0
                        {
                            *prev_usage = usage;
                        }
                    }
                }
                Some("turn_aborted") => {
                    if let Some(pa) = pending.as_mut() {
                        pa.stop_reason = "aborted";
                    }
                }
                Some("thread_name_updated") => {
                    if let Some(name) = payload
                        .get("thread_name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        event_title = Some(name.to_owned());
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    flush_pending(&mut pending, &mut items);

    let has_chat = items.iter().any(|item| {
        matches!(
            item,
            Item::User { .. } | Item::Assistant { .. } | Item::Compaction { .. }
        )
    });
    if !has_chat {
        return Ok(None);
    }

    let source_id = session_id
        .or_else(|| uuid_from_filename(path))
        .unwrap_or_else(|| "codex-session".to_owned());
    let cwd = cwd
        .or_else(|| home_dir.map(Path::to_owned))
        .unwrap_or_else(|| PathBuf::from("/"));

    let title = titles.get(&source_id).cloned().or(event_title);

    Ok(Some(ImportedSession {
        harness: Harness::Codex,
        source_id,
        cwd,
        created: created.unwrap_or(last_time),
        title,
        items,
    }))
}

fn parse_user_blocks(content: &Value) -> Vec<UserBlock> {
    let Some(arr) = content.as_array() else {
        if let Some(text) = content.as_str()
            && !is_codex_boilerplate(text)
        {
            return vec![UserBlock::Text(text.to_owned())];
        }
        return Vec::new();
    };
    let mut blocks = Vec::new();
    for block in arr {
        match block.get("type").and_then(Value::as_str) {
            Some("input_text" | "text") => {
                let Some(text) = block.get("text").and_then(Value::as_str) else {
                    continue;
                };
                if is_codex_boilerplate(text) || is_image_wrapper(text) {
                    continue;
                }
                blocks.push(UserBlock::Text(text.to_owned()));
            }
            Some("input_image") => {
                if let Some(url) = block.get("image_url").and_then(Value::as_str)
                    && let Some(img) = parse_data_url(url)
                {
                    blocks.push(UserBlock::Image(img));
                }
            }
            _ => {}
        }
    }
    blocks
}

fn is_codex_boilerplate(text: &str) -> bool {
    let t = text.trim();
    t.is_empty()
        || t.starts_with("<environment_context>")
        || t.starts_with("# AGENTS.md instructions for ")
        || t.starts_with("<permissions instructions>")
        || t.starts_with("<collaboration_mode>")
        || t.starts_with("<turn_aborted>")
        || t.starts_with("<user_instructions>")
        || t.starts_with("<INSTRUCTIONS>")
        || (t.starts_with("<skill>") && t.ends_with("</skill>"))
}

fn is_image_wrapper(text: &str) -> bool {
    let t = text.trim();
    t == "</image>" || (t.starts_with("<image ") && t.ends_with('>'))
}

fn parse_assistant_texts(content: &Value) -> Vec<String> {
    let Some(arr) = content.as_array() else {
        if let Some(text) = content.as_str().filter(|s| !s.is_empty()) {
            return vec![text.to_owned()];
        }
        return Vec::new();
    };
    arr.iter()
        .filter_map(|block| match block.get("type").and_then(Value::as_str) {
            Some("output_text" | "text") => block
                .get("text")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            _ => None,
        })
        .collect()
}

fn parse_reasoning_summary(summary: Option<&Value>) -> String {
    let Some(arr) = summary.and_then(Value::as_array) else {
        return String::new();
    };
    let parts: Vec<&str> = arr
        .iter()
        .filter_map(|item| item.get("text").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    parts.join("\n\n")
}

fn parse_tool_arguments(name: &str, raw: Option<&Value>) -> Value {
    match raw {
        Some(Value::Object(map)) => Value::Object(map.clone()),
        Some(Value::String(s)) => {
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(s) {
                return Value::Object(map);
            }
            let key = match name {
                "exec" => "code",
                "apply_patch" => "patch",
                _ => "input",
            };
            let mut map = Map::new();
            map.insert(key.to_owned(), Value::String(s.clone()));
            Value::Object(map)
        }
        Some(other) if !other.is_null() => {
            let mut map = Map::new();
            map.insert("input".to_owned(), other.clone());
            Value::Object(map)
        }
        _ => Value::Object(Map::new()),
    }
}

fn parse_tool_output(output: Option<&Value>) -> Vec<UserBlock> {
    match output {
        Some(Value::String(text)) => vec![UserBlock::Text(text.clone())],
        Some(Value::Array(arr)) => {
            let mut blocks = Vec::new();
            let mut text_buf = String::new();
            for item in arr {
                match item.get("type").and_then(Value::as_str) {
                    Some("input_text" | "output_text" | "text") => {
                        if let Some(t) = item.get("text").and_then(Value::as_str) {
                            text_buf.push_str(t);
                        }
                    }
                    Some("input_image") => {
                        if !text_buf.is_empty() {
                            blocks.push(UserBlock::Text(std::mem::take(&mut text_buf)));
                        }
                        if let Some(url) = item.get("image_url").and_then(Value::as_str)
                            && let Some(img) = parse_data_url(url)
                        {
                            blocks.push(UserBlock::Image(img));
                        }
                    }
                    _ => {}
                }
            }
            if !text_buf.is_empty() {
                blocks.push(UserBlock::Text(text_buf));
            }
            blocks
        }
        Some(other) if !other.is_null() => vec![UserBlock::Text(other.to_string())],
        _ => Vec::new(),
    }
}

fn strip_duplicate_handoff(items: &mut Vec<Item>, compacted_message: &str) {
    let Some(Item::Assistant { content, .. }) = items.last_mut() else {
        return;
    };
    if let Some(AssistantBlock::Text(last_text)) = content.last() {
        let trimmed = last_text.trim();
        if !trimmed.is_empty() && compacted_message.contains(trimmed) {
            content.pop();
        }
    }
    if content.is_empty() {
        items.pop();
    }
}

fn strip_codex_compaction_prefix(message: &str) -> String {
    const MARKER: &str = "use the information in this summary to assist with your own analysis:\n";
    if let Some(idx) = message.find(MARKER) {
        let rest = message[idx + MARKER.len()..].trim();
        if !rest.is_empty() {
            return rest.to_owned();
        }
    }
    message.trim().to_owned()
}

fn map_effort(effort: &str) -> Option<&'static str> {
    match effort {
        "none" | "minimal" => Some("minimal"),
        "low" => Some("low"),
        "medium" => Some("medium"),
        "high" => Some("high"),
        "xhigh" => Some("xhigh"),
        _ => None,
    }
}

fn parse_token_count(payload: &Value) -> Option<Usage> {
    let last = payload.pointer("/info/last_token_usage")?;
    let input = last
        .get("input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output = last
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_read = last
        .get("cached_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_write = last
        .get("cache_write_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total_tokens = last
        .get("total_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(input + output);
    if total_tokens == 0 && input == 0 && output == 0 {
        return None;
    }
    Some(Usage {
        input: input.saturating_sub(cache_read),
        output,
        cache_read,
        cache_write,
        total_tokens,
    })
}
