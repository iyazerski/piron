use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{Map, Value};

use super::{
    AssistantBlock, Harness, ImportedSession, Item, SourceSession, Usage, UserBlock, file_modified,
    parse_timestamp,
};
use crate::Image;

const PROVIDER: &str = "anthropic";
const API: &str = "anthropic-messages";

/// Discover top-level Claude Code session files under `<claude_dir>/projects/<project>/<id>.jsonl`.
/// Direct children of each project directory are main sessions; deeper files are subagents.
pub(super) fn discover(claude_dir: &Path) -> Vec<SourceSession> {
    let projects = claude_dir.join("projects");
    let Ok(dirs) = std::fs::read_dir(&projects) else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    for dir in dirs.flatten() {
        if !dir.file_type().is_ok_and(|ft| ft.is_dir()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(dir.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "jsonl")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                && !stem.is_empty()
                && !stem.starts_with("agent-")
            {
                sessions.push(SourceSession {
                    source_id: stem.to_owned(),
                    path,
                });
            }
        }
    }
    sessions.sort_by(|a, b| a.path.cmp(&b.path));
    sessions
}

/// Fast streaming probe to check whether a Claude Code JSONL file contains real conversation turns.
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
        // Quick byte filter before JSON parsing.
        if !trimmed.contains("\"type\":\"user\"")
            && !trimmed.contains("\"type\": \"user\"")
            && !trimmed.contains("\"type\":\"assistant\"")
            && !trimmed.contains("\"type\": \"assistant\"")
        {
            continue;
        }
        let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if obj.get("isSidechain").and_then(Value::as_bool) == Some(true)
            || obj.get("isMeta").and_then(Value::as_bool) == Some(true)
            || obj.get("isCompactSummary").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        match obj.get("type").and_then(Value::as_str) {
            Some("user") => {
                if let Some(content) = obj.pointer("/message/content")
                    && !parse_user_content(content).is_empty()
                {
                    return true;
                }
            }
            Some("assistant") => {
                if let Some(content) = obj.pointer("/message/content")
                    && !parse_assistant_blocks(content, &mut FxHashMap::default()).is_empty()
                {
                    return true;
                }
            }
            _ => {}
        }
    }
}

struct Node {
    parent: Option<String>,
    logical_parent: Option<String>,
    value: Value,
}

pub(super) fn parse(path: &Path, home_dir: Option<&Path>) -> Result<Option<ImportedSession>> {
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
    let mut custom_title: Option<String> = None;
    let mut ai_title: Option<String> = None;
    let mut summary_title: Option<String> = None;
    let mut agent_name: Option<String> = None;

    let mut nodes: Vec<Node> = Vec::new();
    let mut by_uuid: FxHashMap<String, usize> = FxHashMap::default();
    let mut last_leaf: Option<String> = None;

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

        if obj.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }

        if session_id.is_none()
            && let Some(id) = obj
                .get("sessionId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        {
            session_id = Some(id.to_owned());
        }
        if cwd.is_none()
            && let Some(dir) = obj
                .get("cwd")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        {
            cwd = Some(PathBuf::from(dir));
        }
        if let Some(ts) = parse_timestamp(obj.get("timestamp")) {
            created = Some(created.map_or(ts, |prev| prev.min(ts)));
        }

        match obj.get("type").and_then(Value::as_str) {
            Some("custom-title") => {
                if let Some(t) = obj
                    .get("customTitle")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    custom_title = Some(t.to_owned());
                }
                continue;
            }
            Some("ai-title") => {
                if let Some(t) = obj
                    .get("aiTitle")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    ai_title = Some(t.to_owned());
                }
                continue;
            }
            Some("summary") => {
                if let Some(t) = obj
                    .get("summary")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    summary_title = Some(t.to_owned());
                }
                continue;
            }
            Some("agent-name") => {
                if let Some(t) = obj
                    .get("agentName")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    agent_name = Some(t.to_owned());
                }
                continue;
            }
            _ => {}
        }

        if let Some(uuid) = obj
            .get("uuid")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let parent = obj
                .get("parentUuid")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let logical_parent = obj
                .get("logicalParentUuid")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let uuid = uuid.to_owned();
            last_leaf = Some(uuid.clone());
            let idx = nodes.len();
            by_uuid.insert(uuid, idx);
            nodes.push(Node {
                parent,
                logical_parent,
                value: obj,
            });
        }
    }

    let Some(leaf) = last_leaf else {
        return Ok(None);
    };

    // Walk active branch backwards via parentUuid (falling back to logicalParentUuid across
    // compact boundaries), then reverse to restore chronological order.
    let mut branch_indices = Vec::new();
    let mut visited = FxHashSet::default();
    let mut cursor = Some(leaf);
    while let Some(id) = cursor {
        if !visited.insert(id.clone()) {
            break;
        }
        let Some(&idx) = by_uuid.get(&id) else {
            break;
        };
        branch_indices.push(idx);
        let node = &nodes[idx];
        cursor = node.parent.clone().or_else(|| node.logical_parent.clone());
    }
    branch_indices.reverse();

    let fallback_time = created.unwrap_or_else(|| file_modified(path));
    let mut items: Vec<Item> = Vec::new();
    let mut tool_names: FxHashMap<String, String> = FxHashMap::default();
    let mut current_model: Option<String> = None;
    let mut pending_compact: Option<(DateTime<Utc>, u64)> = None;
    let mut last_time = fallback_time;

    for idx in branch_indices {
        let obj = &nodes[idx].value;
        let ts = parse_timestamp(obj.get("timestamp")).unwrap_or(last_time);
        last_time = ts;

        match obj.get("type").and_then(Value::as_str) {
            Some("system")
                if obj.get("subtype").and_then(Value::as_str) == Some("compact_boundary") =>
            {
                let pre_tokens = obj
                    .pointer("/compactMetadata/preTokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                pending_compact = Some((ts, pre_tokens));
            }
            Some("user") => {
                if obj.get("isCompactSummary").and_then(Value::as_bool) == Some(true) {
                    if let Some(content) = obj.pointer("/message/content")
                        && let Some(summary) = extract_compact_summary(content)
                    {
                        let (cts, tokens_before) = pending_compact.take().unwrap_or((ts, 0));
                        items.push(Item::Compaction {
                            timestamp: cts,
                            summary,
                            tokens_before,
                        });
                    }
                    continue;
                }
                if obj.get("isMeta").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                let Some(content) = obj.pointer("/message/content") else {
                    continue;
                };
                emit_user_entry(content, ts, &tool_names, &mut items);
            }
            Some("assistant") => {
                let Some(message) = obj.get("message") else {
                    continue;
                };
                let Some(content) = message.get("content") else {
                    continue;
                };
                let blocks = parse_assistant_blocks(content, &mut tool_names);
                if blocks.is_empty() {
                    continue;
                }
                let model = message
                    .get("model")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty() && *s != "<synthetic>")
                    .unwrap_or("claude")
                    .to_owned();
                let stop_reason =
                    map_stop_reason(message.get("stop_reason").and_then(Value::as_str), &blocks);
                let usage = parse_usage(message.get("usage"));
                let msg_id = message
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);

                // Merge consecutive chunks from the same Claude API message into one pi entry.
                if let Some(id) = msg_id.as_deref()
                    && let Some(Item::Assistant {
                        timestamp: prev_ts,
                        stop_reason: prev_stop,
                        usage: prev_usage,
                        content: prev_blocks,
                        source_message_id: Some(prev_id),
                        ..
                    }) = items.last_mut()
                    && prev_id == id
                {
                    *prev_ts = ts;
                    *prev_stop = stop_reason;
                    if usage.output > prev_usage.output || usage.input > prev_usage.input {
                        *prev_usage = usage;
                    }
                    prev_blocks.extend(blocks);
                    continue;
                }

                if current_model.as_deref() != Some(model.as_str()) {
                    items.push(Item::ModelChange {
                        timestamp: ts,
                        provider: PROVIDER.to_owned(),
                        model_id: model.clone(),
                    });
                    current_model = Some(model.clone());
                }

                items.push(Item::Assistant {
                    timestamp: ts,
                    provider: PROVIDER.to_owned(),
                    api: API.to_owned(),
                    model,
                    stop_reason,
                    usage,
                    content: blocks,
                    source_message_id: msg_id,
                });
            }
            _ => {}
        }
    }

    let has_chat = items.iter().any(|item| {
        matches!(
            item,
            Item::User { .. } | Item::Assistant { .. } | Item::Compaction { .. }
        )
    });
    if !has_chat {
        return Ok(None);
    }

    let source_id = session_id.unwrap_or_else(|| {
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("claude-session")
            .to_owned()
    });
    let cwd = cwd
        .or_else(|| home_dir.map(Path::to_owned))
        .unwrap_or_else(|| PathBuf::from("/"));

    Ok(Some(ImportedSession {
        harness: Harness::Claude,
        source_id,
        cwd,
        created: created.unwrap_or(fallback_time),
        title: custom_title.or(ai_title).or(summary_title).or(agent_name),
        items,
    }))
}

fn emit_user_entry(
    content: &Value,
    timestamp: DateTime<Utc>,
    tool_names: &FxHashMap<String, String>,
    items: &mut Vec<Item>,
) {
    if let Some(arr) = content.as_array() {
        let mut user_blocks = Vec::new();
        for block in arr {
            match block.get("type").and_then(Value::as_str) {
                Some("tool_result") => {
                    if !user_blocks.is_empty() {
                        items.push(Item::User {
                            timestamp,
                            content: std::mem::take(&mut user_blocks),
                        });
                    }
                    let tool_call_id = block
                        .get("tool_use_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let tool_name = tool_names
                        .get(&tool_call_id)
                        .cloned()
                        .unwrap_or_else(|| "tool".to_owned());
                    let is_error = block
                        .get("is_error")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let mut result_blocks = parse_tool_result_content(block.get("content"));
                    if result_blocks.is_empty() {
                        result_blocks.push(UserBlock::Text(String::new()));
                    }
                    items.push(Item::ToolResult {
                        timestamp,
                        tool_call_id,
                        tool_name,
                        content: result_blocks,
                        is_error,
                    });
                }
                Some("text") => {
                    if let Some(raw) = block.get("text").and_then(Value::as_str)
                        && let Some(cleaned) = clean_user_text(raw)
                    {
                        user_blocks.push(UserBlock::Text(cleaned));
                    }
                }
                Some("image") => {
                    if let Some(img) = parse_claude_image(block) {
                        user_blocks.push(UserBlock::Image(img));
                    }
                }
                _ => {}
            }
        }
        if !user_blocks.is_empty() {
            items.push(Item::User {
                timestamp,
                content: user_blocks,
            });
        }
    } else {
        let blocks = parse_user_content(content);
        if !blocks.is_empty() {
            items.push(Item::User {
                timestamp,
                content: blocks,
            });
        }
    }
}

fn parse_user_content(content: &Value) -> Vec<UserBlock> {
    match content {
        Value::String(raw) => clean_user_text(raw)
            .map(UserBlock::Text)
            .into_iter()
            .collect(),
        Value::Array(arr) => {
            let mut blocks = Vec::new();
            for block in arr {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(raw) = block.get("text").and_then(Value::as_str)
                            && let Some(cleaned) = clean_user_text(raw)
                        {
                            blocks.push(UserBlock::Text(cleaned));
                        }
                    }
                    Some("image") => {
                        if let Some(img) = parse_claude_image(block) {
                            blocks.push(UserBlock::Image(img));
                        }
                    }
                    _ => {}
                }
            }
            blocks
        }
        _ => Vec::new(),
    }
}

fn parse_tool_result_content(content: Option<&Value>) -> Vec<UserBlock> {
    match content {
        Some(Value::String(text)) => vec![UserBlock::Text(text.clone())],
        Some(Value::Array(arr)) => {
            let mut blocks = Vec::new();
            for block in arr {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(text) = block.get("text").and_then(Value::as_str) {
                            blocks.push(UserBlock::Text(text.to_owned()));
                        }
                    }
                    Some("image") => {
                        if let Some(img) = parse_claude_image(block) {
                            blocks.push(UserBlock::Image(img));
                        }
                    }
                    _ => {}
                }
            }
            blocks
        }
        Some(other) if !other.is_null() => vec![UserBlock::Text(other.to_string())],
        _ => Vec::new(),
    }
}

fn parse_claude_image(block: &Value) -> Option<Image> {
    let source = block.get("source")?;
    if source.get("type").and_then(Value::as_str) != Some("base64") {
        return None;
    }
    let mime_type = source
        .get("media_type")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?;
    let data = source
        .get("data")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?;
    Some(Image {
        mime_type: mime_type.to_owned(),
        data: data.to_owned(),
    })
}

fn parse_assistant_blocks(
    content: &Value,
    tool_names: &mut FxHashMap<String, String>,
) -> Vec<AssistantBlock> {
    let Some(arr) = content.as_array() else {
        if let Some(text) = content.as_str().filter(|s| !s.trim().is_empty()) {
            return vec![AssistantBlock::Text(text.to_owned())];
        }
        return Vec::new();
    };
    let mut blocks = Vec::new();
    for block in arr {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(text) = block.get("text").and_then(Value::as_str)
                    && !text.is_empty()
                {
                    blocks.push(AssistantBlock::Text(text.to_owned()));
                }
            }
            Some("thinking") => {
                // Keep readable thinking text; drop omitted empty blocks and opaque signatures.
                if let Some(thinking) = block.get("thinking").and_then(Value::as_str)
                    && !thinking.trim().is_empty()
                {
                    blocks.push(AssistantBlock::Thinking(thinking.to_owned()));
                }
            }
            Some("tool_use") => {
                let id = block
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_owned();
                let arguments = match block.get("input") {
                    Some(Value::Object(map)) => Value::Object(map.clone()),
                    Some(other) if !other.is_null() => {
                        let mut map = Map::new();
                        map.insert("input".to_owned(), other.clone());
                        Value::Object(map)
                    }
                    _ => Value::Object(Map::new()),
                };
                if !id.is_empty() {
                    tool_names.insert(id.clone(), name.clone());
                }
                blocks.push(AssistantBlock::ToolCall {
                    id,
                    name,
                    arguments,
                });
            }
            _ => {}
        }
    }
    blocks
}

fn clean_user_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("<local-command-stdout>")
        || trimmed.starts_with("<local-command-stderr>")
        || trimmed.starts_with("<local-command-caveat>")
    {
        return None;
    }
    // Format Claude slash command / skill invocations cleanly as "/name args".
    if let Some(cmd) = extract_tag(trimmed, "command-name") {
        let cmd = cmd.trim();
        if cmd.is_empty() || matches!(cmd, "/compact" | "/clear") {
            return None;
        }
        let args = extract_tag(trimmed, "command-args")
            .map(str::trim)
            .filter(|s| !s.is_empty());
        return Some(match args {
            Some(args) => format!("{cmd} {args}"),
            None => cmd.to_owned(),
        });
    }
    Some(raw.to_owned())
}

fn extract_tag<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(&text[start..end])
}

fn extract_compact_summary(content: &Value) -> Option<String> {
    let raw = match content {
        Value::String(s) => s.clone(),
        Value::Array(arr) => arr
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    let cleaned = strip_system_reminders(&raw);
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn strip_system_reminders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<system-reminder>") {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        if let Some(end) = after.find("</system-reminder>") {
            rest = &after[end + "</system-reminder>".len()..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn map_stop_reason(reason: Option<&str>, blocks: &[AssistantBlock]) -> &'static str {
    if blocks
        .iter()
        .any(|b| matches!(b, AssistantBlock::ToolCall { .. }))
    {
        return "toolUse";
    }
    match reason {
        Some("tool_use") => "toolUse",
        Some("max_tokens") => "length",
        Some("end_turn" | "stop_sequence") | None => "stop",
        _ => "stop",
    }
}

fn parse_usage(usage: Option<&Value>) -> Usage {
    let Some(u) = usage else {
        return Usage::default();
    };
    let input = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let output = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cache_read = u
        .get("cache_read_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_write = u
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Usage {
        input,
        output,
        cache_read,
        cache_write,
        total_tokens: input + output + cache_read + cache_write,
    }
}
