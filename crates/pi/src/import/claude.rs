use std::path::{Path, PathBuf};

use anyhow::Result;
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{Value, json};

use super::{
    Block, Item, ItemKind, Reply, Session, SourceSession, Usage, file_modified, records, text_at,
    timestamp_of,
};
use crate::Image;

/// Find main sessions at `<claude_dir>/projects/<project>/<id>.jsonl`. Deeper files are subagents.
pub(super) fn discover(claude_dir: &Path) -> Vec<SourceSession> {
    let Ok(projects) = std::fs::read_dir(claude_dir.join("projects")) else {
        return Vec::new();
    };
    let mut sessions: Vec<_> = projects
        .flatten()
        .filter_map(|project| std::fs::read_dir(project.path()).ok())
        .flat_map(|entries| entries.flatten())
        .filter_map(|entry| {
            let path = entry.path();
            let source_id = path.file_stem()?.to_str()?.to_owned();
            (path.extension()? == "jsonl" && !source_id.starts_with("agent-"))
                .then_some(SourceSession { source_id, path })
        })
        .collect();
    sessions.sort_by(|a, b| a.path.cmp(&b.path));
    sessions
}

/// Whether a record is a visible user prompt or reply.
pub(super) fn is_message(record: &Value) -> bool {
    let hidden = ["isSidechain", "isMeta", "isCompactSummary"]
        .iter()
        .any(|flag| record[flag] == true);
    let content = &record["message"]["content"];
    !hidden
        && match record["type"].as_str() {
            Some("user") => !content_blocks(content, clean_user_text).is_empty(),
            Some("assistant") => !reply_blocks(content).is_empty(),
            _ => false,
        }
}

pub(super) fn parse(path: &Path) -> Result<Session> {
    let mut cwd = None;
    let mut created = None;
    // Custom, generated, summary and agent titles, best first.
    let mut titles = [const { None }; 4];
    let mut nodes: Vec<Value> = Vec::new();
    let mut by_uuid: FxHashMap<String, usize> = FxHashMap::default();
    let mut leaf = None;

    for record in records(path)? {
        let record = record?;
        if record["isSidechain"] == true {
            continue;
        }
        if cwd.is_none() {
            cwd = text_at(&record, "cwd").map(PathBuf::from);
        }
        if let Some(timestamp) = timestamp_of(&record) {
            created = Some(created.map_or(timestamp, |created| timestamp.min(created)));
        }

        let title = match record["type"].as_str() {
            Some("custom-title") => Some((0, "customTitle")),
            Some("ai-title") => Some((1, "aiTitle")),
            Some("summary") => Some((2, "summary")),
            Some("agent-name") => Some((3, "agentName")),
            _ => None,
        };
        if let Some((rank, key)) = title
            && let Some(title) = text_at(&record, key)
        {
            titles[rank] = Some(title.to_owned());
        }

        if let Some(uuid) = text_at(&record, "uuid") {
            let index = *by_uuid.entry(uuid.to_owned()).or_insert(nodes.len());
            if index == nodes.len() {
                nodes.push(record);
            }
            leaf = Some(index);
        }
    }

    let created = created.unwrap_or_else(|| file_modified(path));
    let on_branch = active_branch(&nodes, &by_uuid, leaf);
    let mut items: Vec<Item> = Vec::new();
    let mut model: Option<&str> = None;
    // The API message the last reply came from, and the reply's place in `items`.
    let mut last_reply: Option<(&str, usize)> = None;
    let mut tokens_before = 0;
    let mut timestamp = created;

    for (record, _) in nodes.iter().zip(on_branch).filter(|(_, active)| *active) {
        timestamp = timestamp_of(record).unwrap_or(timestamp);
        let message = &record["message"];
        let content = &message["content"];
        match record["type"].as_str() {
            Some("system") if record["subtype"] == "compact_boundary" => {
                tokens_before = record["compactMetadata"]["preTokens"].as_u64().unwrap_or(0);
            }
            Some("user") if record["isCompactSummary"] == true => {
                if let Some(summary) = compact_summary(content) {
                    items.push(Item {
                        timestamp,
                        kind: ItemKind::Compaction {
                            summary,
                            tokens_before: std::mem::take(&mut tokens_before),
                        },
                    });
                }
            }
            Some("user") if record["isMeta"] != true => {
                // Results must directly follow their calls, so they go before any text.
                items.extend(tool_results(content).map(|kind| Item { timestamp, kind }));
                let blocks = content_blocks(content, clean_user_text);
                if !blocks.is_empty() {
                    items.push(Item {
                        timestamp,
                        kind: ItemKind::User(blocks),
                    });
                }
            }
            Some("assistant") => {
                let blocks = reply_blocks(content);
                if blocks.is_empty() {
                    continue;
                }
                let has_calls = blocks.iter().any(|b| matches!(b, Block::ToolCall { .. }));
                let stop_reason = match message["stop_reason"].as_str() {
                    _ if has_calls => "toolUse",
                    Some("tool_use") => "toolUse",
                    Some("max_tokens") => "length",
                    _ => "stop",
                };
                let usage = parse_usage(&message["usage"]);

                // Claude Code writes a reply one block per line, with tool results in between.
                let id = text_at(message, "id");
                if let Some((last_id, index)) = last_reply
                    && id == Some(last_id)
                    && let ItemKind::Assistant(reply) = &mut items[index].kind
                {
                    reply.content.extend(blocks);
                    if stop_reason != "stop" {
                        reply.stop_reason = stop_reason;
                    }
                    if usage.output >= reply.usage.output {
                        reply.usage = usage;
                    }
                    continue;
                }

                // Claude Code's own notices, such as API errors, name no real model.
                let named = text_at(message, "model").filter(|name| *name != "<synthetic>");
                if let Some(name) = named
                    && model != named
                {
                    items.push(Item {
                        timestamp,
                        kind: ItemKind::Model(name.to_owned()),
                    });
                    model = named;
                }
                last_reply = id.map(|id| (id, items.len()));
                items.push(Item {
                    timestamp,
                    kind: ItemKind::Assistant(Reply {
                        model: model.unwrap_or("claude").to_owned(),
                        stop_reason,
                        usage,
                        content: blocks,
                    }),
                });
            }
            _ => {}
        }
    }

    Ok(Session {
        cwd,
        created,
        title: titles.into_iter().flatten().next(),
        items,
    })
}

/// Mark the records that lead to `leaf`, following logical parents across compactions.
fn active_branch(
    nodes: &[Value],
    by_uuid: &FxHashMap<String, usize>,
    leaf: Option<usize>,
) -> Vec<bool> {
    let parent = |node: &Value| {
        let uuid = text_at(node, "parentUuid").or_else(|| text_at(node, "logicalParentUuid"))?;
        by_uuid.get(uuid).copied()
    };
    let mut active = vec![false; nodes.len()];
    let mut replies = FxHashSet::default();
    let mut cursor = leaf;
    while let Some(index) = cursor
        && !active[index]
    {
        active[index] = true;
        let node = &nodes[index];
        if node["type"] == "assistant" {
            replies.extend(text_at(&node["message"], "id"));
        }
        cursor = parent(node);
    }

    // Each parallel tool result hangs off its own call's line, so the walk above reaches only
    // one of them. Add the other lines of those replies, then the results below them.
    for (index, node) in nodes.iter().enumerate() {
        active[index] |= match node["type"].as_str() {
            Some("assistant") => {
                text_at(&node["message"], "id").is_some_and(|id| replies.contains(id))
            }
            Some("user") => {
                parent(node)
                    .is_some_and(|parent| active[parent] && nodes[parent]["type"] == "assistant")
                    && tool_results(&node["message"]["content"]).next().is_some()
            }
            _ => false,
        };
    }
    active
}

fn tool_results(content: &Value) -> impl Iterator<Item = ItemKind> {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "tool_result")
        .map(|block| ItemKind::ToolResult {
            call_id: text_at(block, "tool_use_id").unwrap_or_default().to_owned(),
            content: content_blocks(&block["content"], |text| Some(text.to_owned())),
            is_error: block["is_error"] == true,
        })
}

/// Read text and images, passing each text through `clean`.
fn content_blocks(content: &Value, clean: impl Fn(&str) -> Option<String>) -> Vec<Block> {
    match content {
        Value::String(text) => clean(text).map(Block::text).into_iter().collect(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| match block["type"].as_str()? {
                "text" => clean(block["text"].as_str()?).map(Block::text),
                "image" => {
                    let source = &block["source"];
                    Some(Block::Image(Image {
                        mime_type: text_at(source, "media_type")?.to_owned(),
                        data: text_at(source, "data")?.to_owned(),
                    }))
                }
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn reply_blocks(content: &Value) -> Vec<Block> {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| match block["type"].as_str()? {
            "text" => text_at(block, "text").map(Block::text),
            // Signatures only work in the original session, so keep just the readable text.
            "thinking" => Some(Block::Thinking {
                thinking: text_at(block, "thinking")?.to_owned(),
            }),
            "tool_use" => Some(Block::ToolCall {
                id: text_at(block, "id")?.to_owned(),
                name: text_at(block, "name")?.to_owned(),
                arguments: block.get("input").cloned().unwrap_or_else(|| json!({})),
            }),
            _ => None,
        })
        .collect()
}

/// Turn slash commands back into what the user typed, and drop local command output.
fn clean_user_text(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.is_empty() || text.starts_with("<local-command-") {
        return None;
    }
    if text.starts_with("<command-")
        && let Some(command) = extract_tag(text, "command-name")
    {
        if matches!(command, "" | "/compact" | "/clear") {
            return None;
        }
        let args = extract_tag(text, "command-args").unwrap_or_default();
        return Some(format!("{command} {args}").trim_end().to_owned());
    }
    Some(raw.to_owned())
}

fn extract_tag<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{tag}>"))?;
    let (value, _) = rest.split_once(&format!("</{tag}>"))?;
    Some(value.trim())
}

fn compact_summary(content: &Value) -> Option<String> {
    let mut summary = String::new();
    for block in content_blocks(content, |text| Some(text.to_owned())) {
        if let Block::Text { text } = block {
            summary.push_str(&text);
            summary.push('\n');
        }
    }

    // Reminders were meant for the model at that moment, not for the summary.
    while let Some(start) = summary.find("<system-reminder>") {
        let end = summary[start..]
            .find("</system-reminder>")
            .map_or(summary.len(), |end| {
                start + end + "</system-reminder>".len()
            });
        summary.replace_range(start..end, "");
    }
    let summary = summary.trim();
    (!summary.is_empty()).then(|| summary.to_owned())
}

fn parse_usage(usage: &Value) -> Usage {
    let count = |key: &str| usage[key].as_u64().unwrap_or(0);
    let input = count("input_tokens");
    let output = count("output_tokens");
    let cache_read = count("cache_read_input_tokens");
    let cache_write = count("cache_creation_input_tokens");
    Usage {
        input,
        output,
        cache_read,
        cache_write,
        total: input + output + cache_read + cache_write,
    }
}
