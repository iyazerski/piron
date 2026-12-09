use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

use super::{Arguments, TOOL_CHARS, ToolState, tool_subject};
use crate::text::{clipped, one_line};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NestedCall {
    pub id: String,
    pub name: String,
    pub subject: Option<String>,
    pub state: ToolState,
    pub duration_ms: Option<f64>,
    pub error: Option<String>,
}

impl NestedCall {
    pub(crate) fn running(id: &str, name: &str, args: &Value) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            subject: subject(name, args),
            state: ToolState::Running,
            duration_ms: None,
            error: None,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct Calls {
    #[serde(default)]
    calls: Vec<Call>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Call {
    id: String,
    name: String,
    status: String,
    #[serde(default)]
    arguments: Value,
    args: Option<String>,
    duration_ms: Option<f64>,
    error: Option<String>,
}

pub(super) fn recorded(record: Option<&Calls>, details: Option<&Calls>) -> Vec<NestedCall> {
    let records = record.map_or_else(Vec::new, |record| convert(record, false));
    let mut calls = details.map_or_else(Vec::new, |details| convert(details, false));
    if records.is_empty() {
        return calls;
    }
    if calls.is_empty() {
        return records;
    }
    let mut slots: Vec<Option<NestedCall>> = records.into_iter().map(Some).collect();
    let mut by_id: FxHashMap<String, usize> =
        FxHashMap::with_capacity_and_hasher(slots.len(), Default::default());
    for (i, slot) in slots.iter().enumerate() {
        if let Some(rec) = slot {
            by_id.entry(rec.id.clone()).or_insert(i);
        }
    }
    for call in &mut calls {
        if let Some(at) = by_id.remove(call.id.as_str())
            && let Some(record) = slots[at].take()
        {
            call.subject = record.subject.or_else(|| call.subject.take());
            call.duration_ms = call.duration_ms.or(record.duration_ms);
            call.error = call.error.take().or(record.error);
        }
    }
    calls.extend(slots.into_iter().flatten());
    calls
}

pub(crate) fn progress(details: &Value) -> Vec<NestedCall> {
    Calls::deserialize(details)
        .map(|calls| convert(&calls, true))
        .unwrap_or_default()
}

/// Update calls by id while preserving launch order and richer event subjects.
pub(crate) fn merge(calls: &mut Vec<NestedCall>, updates: Vec<NestedCall>) {
    if updates.is_empty() {
        return;
    }
    let mut by_id: FxHashMap<String, usize> =
        FxHashMap::with_capacity_and_hasher(calls.len() + updates.len(), Default::default());
    for (i, call) in calls.iter().enumerate() {
        by_id.entry(call.id.clone()).or_insert(i);
    }
    for update in updates {
        if let Some(&i) = by_id.get(update.id.as_str()) {
            let call = &mut calls[i];
            if update.subject.is_some() && call.subject.is_none() {
                call.subject = update.subject;
            }
            call.state = update.state;
            call.duration_ms = update.duration_ms.or(call.duration_ms);
            call.error = update.error.or_else(|| call.error.take());
        } else {
            let idx = calls.len();
            by_id.insert(update.id.clone(), idx);
            calls.push(update);
        }
    }
}

fn convert(calls: &Calls, live: bool) -> Vec<NestedCall> {
    calls
        .calls
        .iter()
        // Execution events cover provisional /? calls until pi assigns their real ids.
        .filter(|call| !call.id.ends_with("/?"))
        .map(|call| NestedCall {
            id: call.id.clone(),
            name: call.name.clone(),
            subject: subject(&call.name, &call.arguments).or_else(|| {
                call.args
                    .as_deref()
                    .and_then(|raw| preview_subject(&call.name, raw))
            }),
            state: match call.status.as_str() {
                "ok" => ToolState::Done,
                "error" => ToolState::Failed,
                "running" | "unfinished" if live => ToolState::Running,
                _ => ToolState::Cancelled,
            },
            duration_ms: call.duration_ms,
            error: call.error.as_deref().and_then(|error| one_line(error, 500)),
        })
        .collect()
}

fn is_file_tool(name: &str) -> bool {
    matches!(name, "read" | "write" | "edit")
}

fn subject(name: &str, args: &Value) -> Option<String> {
    if args.is_null() {
        return None;
    }
    let parsed = Arguments::deserialize(args).ok();
    tool_subject(name, parsed.as_ref()).or_else(|| {
        (!is_file_tool(name))
            .then(|| clipped(&args.to_string(), TOOL_CHARS))
            .flatten()
    })
}

/// Extract a subject from codemode's `details.calls[].args`, which is `JSON.stringify(args)`
/// truncated to a preview length. When pi omits `nestedCalls[].arguments` due to size limits,
/// this preview is the only source of arguments; parse complete fields from the truncated JSON
/// prefix and never dump raw JSON parameters as a file tool's subject.
fn preview_subject(name: &str, raw: &str) -> Option<String> {
    if let Ok(args) = serde_json::from_str::<Value>(raw) {
        return subject(name, &args);
    }
    if let Some(parsed) = partial_arguments(raw)
        && let Some(found) = tool_subject(name, Some(&parsed))
    {
        return Some(found);
    }
    if is_file_tool(name) {
        return None;
    }
    clipped(raw, TOOL_CHARS)
}

fn partial_arguments(raw: &str) -> Option<Arguments> {
    let mut rest = raw.trim_start().strip_prefix('{')?;
    let mut args = Arguments {
        path: None,
        command: None,
        pattern: None,
    };
    let mut found = false;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() || rest.starts_with('}') {
            break;
        }
        let Some((key, after_key)) = take_json_string(rest) else {
            break;
        };
        let Some(after_colon) = after_key.trim_start().strip_prefix(':') else {
            break;
        };
        rest = after_colon.trim_start();
        let field = match key.as_str() {
            "path" => Some((&mut args.path, false)),
            "command" => Some((&mut args.command, true)),
            "pattern" => Some((&mut args.pattern, true)),
            _ => None,
        };
        if let Some((slot, allow_truncated)) = field
            && rest.starts_with('"')
        {
            if let Some((value, after_val)) = take_json_string(rest) {
                *slot = Some(value);
                found = true;
                rest = after_val;
            } else {
                if allow_truncated && let Some(value) = take_truncated_json_string(rest) {
                    *slot = Some(value);
                    found = true;
                }
                break;
            }
        } else {
            let Some(after_val) = skip_json_value(rest) else {
                break;
            };
            rest = after_val;
        }
        rest = rest.trim_start();
        match rest.strip_prefix(',') {
            Some(next) => rest = next,
            None => break,
        }
    }
    found.then_some(args)
}

fn take_json_string(s: &str) -> Option<(String, &str)> {
    if !s.starts_with('"') {
        return None;
    }
    let mut escaped = false;
    for (i, byte) in s.bytes().enumerate().skip(1) {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' => escaped = true,
            b'"' => {
                let parsed: String = serde_json::from_str(&s[..=i]).ok()?;
                return Some((parsed, &s[i + 1..]));
            }
            _ => {}
        }
    }
    None
}

fn take_truncated_json_string(s: &str) -> Option<String> {
    let content = s.strip_prefix('"')?;
    let mut out = String::with_capacity(content.len());
    let mut chars = content.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(esc) = chars.next() else {
            break;
        };
        match esc {
            '"' | '\\' | '/' => out.push(esc),
            'n' | 'r' | 't' => out.push(' '),
            'b' => out.push('\u{0008}'),
            'f' => out.push('\u{000C}'),
            'u' => {
                let mut hex = String::with_capacity(4);
                for _ in 0..4 {
                    match chars.next() {
                        Some(h) if h.is_ascii_hexdigit() => hex.push(h),
                        _ => {
                            hex.clear();
                            break;
                        }
                    }
                }
                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            other => out.push(other),
        }
    }
    (!out.is_empty()).then_some(out)
}

fn skip_json_value(s: &str) -> Option<&str> {
    let first = s.as_bytes().first().copied()?;
    match first {
        b'"' => take_json_string(s).map(|(_, rest)| rest),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut in_string = false;
            let mut escaped = false;
            for (i, byte) in s.bytes().enumerate() {
                if in_string {
                    if escaped {
                        escaped = false;
                    } else if byte == b'\\' {
                        escaped = true;
                    } else if byte == b'"' {
                        in_string = false;
                    }
                    continue;
                }
                match byte {
                    b'"' => in_string = true,
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(&s[i + 1..]);
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        _ => {
            let end = s
                .bytes()
                .position(|b| matches!(b, b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n'))?;
            (end > 0).then(|| &s[end..])
        }
    }
}
