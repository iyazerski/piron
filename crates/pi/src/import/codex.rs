use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::{DateTime, Utc};
use rustc_hash::FxHashMap;
use serde_json::{Map, Value, json};
use walkdir::WalkDir;

use super::{
    Block, Item, ItemKind, Reply, Session, SourceSession, Usage, file_modified, records, text_at,
    timestamp_of,
};
use crate::Image;

/// Read chat titles from `<codex_dir>/session_index.jsonl`. It's append-only, so the last one wins.
pub(super) fn load_titles(codex_dir: &Path) -> FxHashMap<String, String> {
    let Ok(records) = records(&codex_dir.join("session_index.jsonl")) else {
        return FxHashMap::default();
    };
    records
        .map_while(Result::ok)
        .filter_map(|record| {
            let id = text_at(&record, "id")?;
            let name = text_at(&record, "thread_name")?;
            Some((id.to_owned(), name.to_owned()))
        })
        .collect()
}

/// Find main sessions in the dated folders under `<codex_dir>/sessions`.
pub(super) fn discover(codex_dir: &Path) -> Vec<SourceSession> {
    WalkDir::new(codex_dir.join("sessions"))
        .sort_by_file_name()
        .into_iter()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "jsonl"))
        .filter_map(|entry| {
            let path = entry.into_path();
            let first = records(&path).ok()?.next()?.ok()?;
            let meta = &first["payload"];
            // Subagents name their parent in a `source` object. Main sessions have a string.
            if first["type"] != "session_meta" || meta["source"].is_object() {
                return None;
            }
            let source_id = text_at(meta, "id")?.to_owned();
            Some(SourceSession { source_id, path })
        })
        .collect()
}

/// Whether a record is a visible user prompt, reply or compaction summary.
pub(super) fn is_message(record: &Value) -> bool {
    let payload = &record["payload"];
    match record["type"].as_str() {
        Some("compacted") => text_at(payload, "message").is_some(),
        Some("response_item") if payload["type"] == "message" => match payload["role"].as_str() {
            Some("user") => !user_blocks(&payload["content"]).is_empty(),
            Some("assistant") => reply_texts(&payload["content"]).next().is_some(),
            _ => false,
        },
        _ => false,
    }
}

/// Builds the chat, joining the response items of one model reply.
#[derive(Default)]
struct Chat {
    items: Vec<Item>,
    /// Whether the last item is a reply that can still grow.
    open: bool,
    model: Option<String>,
}

impl Chat {
    fn push(&mut self, timestamp: DateTime<Utc>, kind: ItemKind) {
        self.open = false;
        self.items.push(Item { timestamp, kind });
    }

    fn open_reply(&mut self) -> Option<&mut Reply> {
        if self.open { self.last_reply() } else { None }
    }

    fn last_reply(&mut self) -> Option<&mut Reply> {
        match &mut self.items.last_mut()?.kind {
            ItemKind::Assistant(reply) => Some(reply),
            _ => None,
        }
    }

    fn add_to_reply(&mut self, timestamp: DateTime<Utc>, block: Block) {
        let is_call = matches!(block, Block::ToolCall { .. });
        if let Some(reply) = self.open_reply() {
            reply.content.push(block);
            if is_call {
                reply.stop_reason = "toolUse";
            }
            return;
        }
        let reply = Reply {
            model: self.model.clone().unwrap_or_else(|| "codex".to_owned()),
            stop_reason: if is_call { "toolUse" } else { "stop" },
            usage: Usage::default(),
            content: vec![block],
        };
        self.push(timestamp, ItemKind::Assistant(reply));
        self.open = true;
    }
}

pub(super) fn parse(path: &Path) -> Result<Session> {
    let mut chat = Chat::default();
    let mut cwd = None;
    let mut created = None;
    let mut title = None;
    let mut effort = None;
    let mut context_tokens = 0;
    let mut timestamp = file_modified(path);

    for record in records(path)? {
        let record = record?;
        timestamp = timestamp_of(&record).unwrap_or(timestamp);
        let created = created.get_or_insert(timestamp);
        let payload = &record["payload"];

        match record["type"].as_str() {
            // A fork repeats its parent's metadata after its own, so only the first counts.
            Some("session_meta") if cwd.is_none() => {
                cwd = text_at(payload, "cwd").map(PathBuf::from);
                *created = timestamp_of(payload).unwrap_or(*created);
            }
            Some("turn_context") => {
                let model = text_at(payload, "model");
                if let Some(name) = model
                    && model != chat.model.as_deref()
                {
                    chat.model = Some(name.to_owned());
                    chat.push(timestamp, ItemKind::Model(name.to_owned()));
                }
                let level = payload["effort"].as_str().and_then(thinking_level);
                if let Some(level) = level
                    && effort.replace(level) != Some(level)
                {
                    chat.push(timestamp, ItemKind::Thinking(level));
                }
            }
            Some("response_item") => add_response_item(&mut chat, timestamp, payload),
            Some("compacted") => {
                if let Some(message) = text_at(payload, "message") {
                    let message = message.trim();
                    drop_handoff(&mut chat, message);
                    chat.push(
                        timestamp,
                        ItemKind::Compaction {
                            summary: strip_handoff_prefix(message).to_owned(),
                            tokens_before: context_tokens,
                        },
                    );
                }
            }
            Some("event_msg") => match payload["type"].as_str() {
                Some("task_started" | "task_complete") => chat.open = false,
                Some("token_count") => {
                    if let Some(usage) = parse_usage(&payload["info"]["last_token_usage"]) {
                        context_tokens = usage.total;
                        let open = chat.open;
                        if let Some(reply) = chat.last_reply()
                            && (open || reply.usage.total == 0)
                        {
                            reply.usage = usage;
                        }
                    }
                }
                Some("turn_aborted") => {
                    if let Some(reply) = chat.open_reply() {
                        reply.stop_reason = "aborted";
                    }
                }
                Some("thread_name_updated") => {
                    title = text_at(payload, "thread_name").map(str::to_owned).or(title);
                }
                _ => {}
            },
            _ => {}
        }
    }

    Ok(Session {
        cwd,
        created: created.unwrap_or(timestamp),
        title,
        items: chat.items,
    })
}

fn add_response_item(chat: &mut Chat, timestamp: DateTime<Utc>, payload: &Value) {
    match payload["type"].as_str() {
        Some("message") => match payload["role"].as_str() {
            Some("user") => {
                let blocks = user_blocks(&payload["content"]);
                if !blocks.is_empty() {
                    chat.push(timestamp, ItemKind::User(blocks));
                }
            }
            Some("assistant") => {
                for text in reply_texts(&payload["content"]) {
                    chat.add_to_reply(timestamp, Block::text(text));
                }
            }
            _ => {}
        },
        Some("reasoning") => {
            let summary: Vec<&str> = payload["summary"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|part| text_at(part, "text").map(str::trim))
                .collect();
            if !summary.is_empty() {
                let thinking = summary.join("\n\n");
                chat.add_to_reply(timestamp, Block::Thinking { thinking });
            }
        }
        Some(kind @ ("function_call" | "custom_tool_call")) => {
            let input = if kind == "function_call" {
                "arguments"
            } else {
                "input"
            };
            if let Some(id) = text_at(payload, "call_id")
                && let Some(name) = text_at(payload, "name")
            {
                let call = Block::ToolCall {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    arguments: tool_arguments(name, payload[input].as_str().unwrap_or_default()),
                };
                chat.add_to_reply(timestamp, call);
            }
        }
        Some("function_call_output" | "custom_tool_call_output") => {
            if let Some(call_id) = text_at(payload, "call_id") {
                chat.push(
                    timestamp,
                    ItemKind::ToolResult {
                        call_id: call_id.to_owned(),
                        content: tool_output(&payload["output"]),
                        is_error: false,
                    },
                );
            }
        }
        _ => {}
    }
}

fn user_blocks(content: &Value) -> Vec<Block> {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| match block["type"].as_str()? {
            "input_text" => text_at(block, "text")
                .filter(|text| !is_injected(text.trim()))
                .map(Block::text),
            "input_image" => image(block),
            _ => None,
        })
        .collect()
}

/// Whether Codex added this text to a user message on its own.
fn is_injected(text: &str) -> bool {
    [
        "<environment_context>",
        "# AGENTS.md instructions for ",
        "<permissions instructions>",
        "<collaboration_mode>",
        "<turn_aborted>",
        "<user_instructions>",
        "<INSTRUCTIONS>",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
        || (text.starts_with("<skill>") && text.ends_with("</skill>"))
        || (text.starts_with("<image ") && text.ends_with('>'))
        || text == "</image>"
}

fn reply_texts(content: &Value) -> impl Iterator<Item = &str> {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "output_text")
        .filter_map(|block| text_at(block, "text"))
}

fn image(block: &Value) -> Option<Block> {
    let (mime_type, data) = block["image_url"]
        .as_str()?
        .strip_prefix("data:")?
        .split_once(";base64,")?;
    Some(Block::Image(Image {
        mime_type: mime_type.to_owned(),
        data: data.to_owned(),
    }))
}

/// Function calls hold a JSON object. Custom tools take free text, which pi needs under a name.
fn tool_arguments(name: &str, input: &str) -> Value {
    if let Ok(arguments) = serde_json::from_str::<Map<String, Value>>(input) {
        return Value::Object(arguments);
    }
    let key = match name {
        "exec" => "code",
        "apply_patch" => "patch",
        _ => "input",
    };
    json!({ key: input })
}

fn tool_output(output: &Value) -> Vec<Block> {
    match output {
        Value::String(text) => vec![Block::text(text)],
        Value::Array(parts) => {
            // Codex splits one output into several texts, so join the neighbors.
            let mut blocks = Vec::new();
            for part in parts {
                match part["type"].as_str() {
                    Some("input_text") => {
                        let part = part["text"].as_str().unwrap_or_default();
                        if let Some(Block::Text { text }) = blocks.last_mut() {
                            text.push_str(part);
                        } else {
                            blocks.push(Block::text(part));
                        }
                    }
                    Some("input_image") => blocks.extend(image(part)),
                    _ => {}
                }
            }
            blocks
        }
        _ => Vec::new(),
    }
}

/// Codex saves the summary as a normal reply right before the compaction. Drop that copy.
fn drop_handoff(chat: &mut Chat, message: &str) {
    let Some(reply) = chat.last_reply() else {
        return;
    };
    if let Some(Block::Text { text }) = reply.content.last()
        && message.ends_with(text.trim())
    {
        reply.content.pop();
    }
    if reply.content.is_empty() {
        chat.items.pop();
    }
}

fn strip_handoff_prefix(message: &str) -> &str {
    const MARKER: &str = "use the information in this summary to assist with your own analysis:\n";
    message
        .split_once(MARKER)
        .map_or(message, |(_, summary)| summary.trim())
}

fn thinking_level(effort: &str) -> Option<&'static str> {
    Some(match effort {
        "none" => "off",
        "minimal" => "minimal",
        "low" => "low",
        "medium" => "medium",
        "high" => "high",
        "xhigh" => "xhigh",
        "max" => "max",
        _ => return None,
    })
}

fn parse_usage(usage: &Value) -> Option<Usage> {
    let count = |key: &str| usage[key].as_u64().unwrap_or(0);
    let total = count("total_tokens");
    let cache_read = count("cached_input_tokens");
    (total > 0).then(|| Usage {
        // Codex counts cached tokens as input. pi keeps them apart.
        input: count("input_tokens").saturating_sub(cache_read),
        output: count("output_tokens"),
        cache_read,
        cache_write: count("cache_write_input_tokens"),
        total,
    })
}
