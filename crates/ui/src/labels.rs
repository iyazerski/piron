use chrono::{DateTime, Utc};

use crate::data::{NestedCall, QuotaWindow, ToolState};

pub fn ago(when: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let s = (now - when).num_seconds().max(0);
    if s < 60 {
        "now".to_owned()
    } else if s < 3600 {
        format!("{}m", s / 60)
    } else if s < 86_400 {
        format!("{}h", s / 3600)
    } else if s < 604_800 {
        format!("{}d", s / 86_400)
    } else {
        format!("{}w", s / 604_800)
    }
}

pub fn worked(secs: i64) -> String {
    let s = secs.max(0);
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m {}s", s / 60, s % 60)
    } else {
        format!("{}h {}m", s / 3600, s % 3600 / 60)
    }
}

/// Like "331.8k/272k".
pub fn context_readout(tokens: Option<u64>, window: u64) -> String {
    let used = tokens.map_or_else(|| "—".to_owned(), thousands);
    format!("{used}/{}", thousands(window))
}

/// What's used, like "$8.43 of $200.00" or "12% used".
pub fn quota_used(window: &QuotaWindow) -> String {
    match (window.spent, window.limit) {
        (Some(spent), Some(limit)) => format!("{} of {}", dollars(spent), dollars(limit)),
        _ => format!("{}% used", (window.used * 100.0).round()),
    }
}

/// Like "Resets in 3h" within a day, else "Resets Nov 30".
pub fn quota_reset(window: &QuotaWindow, now: DateTime<Utc>) -> Option<String> {
    let at = DateTime::from_timestamp_millis(window.resets_at?)?;
    Some(if at - now < chrono::TimeDelta::days(1) {
        format!("Resets in {}", ago(now, at))
    } else {
        format!(
            "Resets {}",
            at.with_timezone(&chrono::Local).format("%b %-d")
        )
    })
}

pub fn dollars(cost: f64) -> String {
    if cost > 0.0 && cost < 0.01 {
        "<$0.01".to_owned()
    } else {
        let rounded = (cost * 100.0).round() / 100.0;
        format!("${rounded:.2}")
    }
}

fn thousands(tokens: u64) -> String {
    format!("{}k", (tokens as f64 / 100.0).round() / 10.0)
}

pub fn short_model(model: &str) -> &str {
    model.rsplit('/').next().unwrap_or(model)
}

pub fn reasoning_name(level: &str) -> String {
    if level == "xhigh" {
        return "X-High".to_owned();
    }
    let mut chars = level.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

pub fn tone_index(path: &str) -> usize {
    let hash = path.bytes().fold(2_166_136_261u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16_777_619)
    });
    (hash % 8) as usize
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolCall<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub subject: &'a str,
    pub state: ToolState,
    pub calls: &'a [NestedCall],
}

impl<'a> From<&'a NestedCall> for ToolCall<'a> {
    fn from(call: &'a NestedCall) -> Self {
        Self {
            id: &call.id,
            name: &call.name,
            subject: call.subject.as_deref().unwrap_or_default(),
            state: call.state,
            calls: &[],
        }
    }
}

impl ToolCall<'_> {
    fn known(&self) -> bool {
        matches!(
            self.name,
            "bash" | "read" | "write" | "edit" | "grep" | "find" | "ls"
        )
    }

    pub fn verb(&self) -> &'static str {
        match self.name {
            "bash" => "Run",
            "read" => "Read",
            "write" => "Write",
            "edit" => "Edit",
            "grep" => "Search",
            "find" => "Glob",
            "ls" => "List",
            _ => "Tool",
        }
    }

    pub fn arg(&self) -> String {
        if self.known() {
            self.subject.to_owned()
        } else if self.subject.is_empty() {
            self.name.to_owned()
        } else {
            format!("{} · {}", self.name, self.subject)
        }
    }

    pub fn on_file(&self) -> bool {
        matches!(self.name, "read" | "write" | "edit") && !self.subject.is_empty()
    }
}

/// Providers often end an error with the response body as JSON; its message is the readable part.
pub fn error_summary(raw: &str) -> String {
    let line = raw.find('{').and_then(|at| {
        let body = serde_json::Deserializer::from_str(&raw[at..])
            .into_iter::<serde_json::Value>()
            .next()?
            .ok()?;
        let message = body["error"]["message"]
            .as_str()
            .or_else(|| body["message"].as_str())
            .or_else(|| body["error"].as_str())?;
        Some(match raw[..at].trim_end().trim_end_matches(':') {
            "" => message.to_owned(),
            status => format!("{status}: {message}"),
        })
    });
    line.as_deref()
        .unwrap_or(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A missing, wrong, or expired credential, as pi and the provider SDKs word it. Sending again
/// can't fix these, but a new key or sign-in in Model providers can.
pub fn is_auth_error(raw: &str) -> bool {
    let raw = raw.to_lowercase();
    raw.starts_with("401 ")
        || raw.starts_with("401:")
        || raw.contains("(401)")
        || [
            "no api key",
            "incorrect api key",
            "invalid api key",
            "invalid x-api-key",
            "invalid_api_key",
            "api key not valid",
            "api key expired",
            "authentication_error",
            "oauth token",
            "sign in again",
        ]
        .iter()
        .any(|phrase| raw.contains(phrase))
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub fn tool_summary(tools: &[ToolCall]) -> String {
    let scripts = tools.iter().filter(|tool| tool.name == "codemode").count();
    let tools: Vec<_> = tools
        .iter()
        .flat_map(|tool| {
            std::iter::once(*tool)
                .filter(|tool| tool.calls.is_empty() && tool.name != "codemode")
                .chain(tool.calls.iter().map(ToolCall::from))
        })
        .collect();
    if tools.is_empty() && scripts > 0 {
        return format!("Ran {}", plural(scripts, "script", "scripts"));
    }
    let mut edited: Vec<&str> = Vec::new();
    let (
        mut commands,
        mut reads,
        mut searches,
        mut fetches,
        mut todos,
        mut other,
        mut failed,
        mut cancelled,
    ) = (0, 0, 0, 0, 0, 0, 0, 0);
    for t in &tools {
        if t.state == ToolState::Cancelled {
            cancelled += 1;
            continue;
        }
        if t.state == ToolState::Failed {
            failed += 1;
        }
        match t.name {
            "bash" => commands += 1,
            "write" | "edit" => {
                let file = if t.subject.is_empty() {
                    t.id
                } else {
                    t.subject
                };
                if !edited.contains(&file) {
                    edited.push(file);
                }
            }
            "read" => reads += 1,
            "grep" | "find" | "ls" => searches += 1,
            name if name.contains("fetch") => fetches += 1,
            name if name.contains("todo") => todos += 1,
            _ => other += 1,
        }
    }
    let mut parts = Vec::new();
    let mut add = |n: usize, word: &str, one: &str, many: &str| {
        if n > 0 {
            parts.push(format!("{word} {}", plural(n, one, many)));
        }
    };
    add(commands, "ran", "command", "commands");
    add(edited.len(), "edited", "file", "files");
    add(reads, "read", "file", "files");
    add(searches, "searched", "time", "times");
    add(fetches, "fetched", "page", "pages");
    if todos > 0 {
        parts.push("updated todos".to_owned());
    }
    if other > 0 {
        parts.push(format!("called {}", plural(other, "tool", "tools")));
    }
    if failed > 0 {
        parts.push(format!("{failed} failed"));
    }
    if cancelled > 0 {
        parts.push(format!("{cancelled} cancelled"));
    }
    let s = parts.join(" · ");
    let mut chars = s.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_summaries_keep_the_status_and_drop_the_json() {
        for (raw, expected) in [
            (
                r#"503: {"message":"llmgate agent is not connected","type":"service_unavailable"}"#,
                "503: llmgate agent is not connected",
            ),
            (
                r#"429 {"type":"error","error":{"type":"rate_limit_error","message":"Monthly spend limit."},"request_id":"req_1"}"#,
                "429: Monthly spend limit.",
            ),
            (
                r#"bifrost API error (402): {"message":"Budget exceeded"}"#,
                "bifrost API error (402): Budget exceeded",
            ),
            ("503 no available server\n", "503 no available server"),
        ] {
            assert_eq!(error_summary(raw), expected);
        }
    }

    #[test]
    fn auth_errors_cover_bad_keys_and_expired_sign_ins_only() {
        for raw in [
            "OpenAI API error (401): Incorrect API key provided: sk-proj-****-123.",
            r#"401 {"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
            "API key not valid. Please pass a valid API key.",
            "No API key found for \"anthropic\"",
            "OpenAI OAuth token request failed (400): invalid_grant",
            "Your Google AI Ultra plan sign-in is no longer valid. Run /login to sign in again.",
            "Meta session expired (status 401). Run `/login meta` to sign in again.",
        ] {
            assert!(is_auth_error(raw), "{raw}");
        }
        for raw in [
            r#"429 {"type":"error","error":{"type":"rate_limit_error","message":"Slow down."}}"#,
            "503 no available server",
            "bifrost API error (402): Budget exceeded",
        ] {
            assert!(!is_auth_error(raw), "{raw}");
        }
    }
}
