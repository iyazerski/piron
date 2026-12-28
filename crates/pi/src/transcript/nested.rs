use jiter::{JsonValue, PartialMode};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Arguments, TOOL_CHARS, ToolState, tool_subject};
use crate::text::clipped;
use piron_prompt::one_line;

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
    // Details include model helpers in launch order. Append only unmatched records.
    let mut by_id = call_index(&calls, 0);
    for record in records {
        if let Some(i) = by_id.remove(&record.id) {
            let call = &mut calls[i];
            call.subject = record.subject.or_else(|| call.subject.take());
            call.duration_ms = call.duration_ms.or(record.duration_ms);
            call.error = call.error.take().or(record.error);
        } else {
            calls.push(record);
        }
    }
    calls
}

pub(crate) fn progress(details: &Value) -> Vec<NestedCall> {
    Calls::deserialize(details)
        .map(|calls| convert(&calls, true))
        .unwrap_or_default()
}

fn call_index(calls: &[NestedCall], additional: usize) -> FxHashMap<String, usize> {
    let mut by_id =
        FxHashMap::with_capacity_and_hasher(calls.len() + additional, Default::default());
    for (i, call) in calls.iter().enumerate() {
        by_id.entry(call.id.clone()).or_insert(i);
    }
    by_id
}

/// Update calls by id while preserving launch order and richer event subjects.
pub(crate) fn merge(calls: &mut Vec<NestedCall>, updates: Vec<NestedCall>) {
    if updates.is_empty() {
        return;
    }
    let mut by_id = call_index(calls, updates.len());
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

fn hide_raw_arguments(name: &str) -> bool {
    matches!(name, "read" | "write" | "edit" | "background_job")
}

fn subject(name: &str, args: &Value) -> Option<String> {
    if args.is_null() {
        return None;
    }
    let parsed = Arguments::deserialize(args).ok();
    tool_subject(name, parsed.as_ref()).or_else(|| {
        (!hide_raw_arguments(name))
            .then(|| clipped(&args.to_string(), TOOL_CHARS))
            .flatten()
    })
}

/// When pi omits large arguments, only codemode's truncated JSON preview remains.
/// Never show partial file paths or dump job hooks and continuation prompts.
fn preview_subject(name: &str, raw: &str) -> Option<String> {
    if let Ok(args) = serde_json::from_str::<Value>(raw) {
        return subject(name, &args);
    }
    if let Some(parsed) = partial_arguments(raw)
        && let Some(found) = tool_subject(name, Some(&parsed))
    {
        return Some(found);
    }
    if hide_raw_arguments(name) {
        return None;
    }
    clipped(raw, TOOL_CHARS)
}

fn partial_arguments(raw: &str) -> Option<Arguments> {
    // Only display commands and patterns mid-string. Paths and job IDs must be complete.
    let fields = |mode| match JsonValue::parse_with_config(raw.as_bytes(), false, mode).ok()? {
        JsonValue::Object(fields) => Some(fields),
        _ => None,
    };
    let complete = fields(PartialMode::On)?;
    let partial = fields(PartialMode::TrailingStrings);
    let text = |fields: &jiter::JsonObject<'_>, key: &str| {
        fields.iter().find_map(|(name, value)| match value {
            JsonValue::Str(value) if name == key => Some(value.to_string()),
            _ => None,
        })
    };
    let preview = partial.as_ref().unwrap_or(&complete);
    Some(Arguments {
        action: text(&complete, "action"),
        id: text(&complete, "id"),
        path: text(&complete, "path"),
        command: text(preview, "command"),
        pattern: text(preview, "pattern"),
        ..Default::default()
    })
}
