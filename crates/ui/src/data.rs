use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    pub id: String,
    pub title: Option<String>,
    pub status: Status,
    pub model: Option<String>,
    pub reasoning: Option<String>,
    pub project: Option<Project>,
    pub cwd: String,
    #[serde(default)]
    pub open_elsewhere: bool,
    pub last_message_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub last_message_preview: Option<String>,
    pub first_prompt: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Idle,
    Working,
    AwaitingInput,
    Errored,
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Hash, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
}

impl Chat {
    pub fn is_working(&self) -> bool {
        matches!(self.status, Status::Working | Status::AwaitingInput)
    }

    pub fn title(&self) -> &str {
        [&self.title, &self.first_prompt]
            .into_iter()
            .flatten()
            .map(|t| t.trim())
            .find(|t| !t.is_empty())
            .unwrap_or("New chat")
    }

    pub fn active_at(&self) -> DateTime<Utc> {
        self.last_message_at.unwrap_or(self.created_at)
    }
}

#[derive(Debug, Deserialize)]
pub struct Chats {
    #[serde(default)]
    pub total: usize,
    pub chats: Vec<Chat>,
}

#[derive(Debug, Deserialize)]
pub struct ChatView {
    pub read: Option<Read>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Read {
    pub messages: Vec<Message>,
    pub older_remaining: usize,
    pub turn_changes: Vec<TurnChanges>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    #[serde(default)]
    pub reset: bool,
    pub chat: Chat,
    pub run: Option<Run>,
    pub failure: Option<String>,
    pub queued: Vec<Queued>,
    pub pending_input: Option<Dialog>,
    pub turn_changes: Vec<TurnChanges>,
    #[serde(default)]
    pub quota_revision: u64,
    #[serde(default)]
    pub context_window_changed: bool,
    pub older_remaining: usize,
    pub ids: Vec<String>,
    pub messages: Vec<Message>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    pub label: String,
    pub used: f64,
    pub resets_at: Option<i64>,
    pub spent: Option<f64>,
    pub limit: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Queued {
    pub id: String,
    pub text: String,
    pub images: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub steering: Vec<String>,
    pub follow_up: Vec<String>,
    pub retry: Option<Retry>,
    pub compacting: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Retry {
    pub attempt: u32,
    pub max_attempts: u32,
    pub error: Option<String>,
    pub at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct TurnChanges {
    pub turn: String,
    pub after: String,
    pub files: usize,
    pub additions: u32,
    pub deletions: u32,
}

#[derive(Debug, Clone, PartialEq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub role: Role,
    pub created_at: i64,
    pub ended_at: i64,
    pub status: MessageStatus,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageStatus {
    Complete,
    Streaming,
    Aborted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    System,
}

#[derive(Debug, Clone, PartialEq, Hash, Deserialize)]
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
        subject: Option<String>,
        error: Option<String>,
        state: ToolState,
        calls: Vec<NestedCall>,
    },
    Image {
        index: usize,
    },
    Error {
        error: String,
        attempts: u32,
    },
    Note {
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolState {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NestedCall {
    pub id: String,
    pub name: String,
    pub subject: Option<String>,
    pub state: ToolState,
    pub error: Option<String>,
}

#[derive(Deserialize)]
pub struct ToolOutput {
    pub args: serde_json::Value,
    pub text: String,
    pub truncated: bool,
    /// Taken while the tool ran, so it's partial.
    pub running: bool,
}

impl Message {
    pub fn written(&self) -> bool {
        !self.id.starts_with("live-")
    }

    pub fn text(&self) -> String {
        joined_text(&self.parts).unwrap_or_default()
    }

    pub fn images(&self) -> impl Iterator<Item = usize> {
        self.parts.iter().filter_map(|p| match p {
            Part::Image { index } => Some(*index),
            _ => None,
        })
    }

    pub fn has_answer(&self) -> bool {
        matches!(self.parts.last(), Some(Part::Text { .. }))
    }

    /// Thinking does not split the final answer.
    pub fn answer(&self) -> Option<String> {
        let tail = self
            .parts
            .iter()
            .rposition(|p| {
                matches!(
                    p,
                    Part::Tool { .. } | Part::Error { .. } | Part::Note { .. }
                )
            })
            .map_or(0, |i| i + 1);
        joined_text(&self.parts[tail..])
    }
}

fn joined_text(parts: &[Part]) -> Option<String> {
    if let [Part::Text { text }] = parts {
        return Some(text.clone());
    }
    let texts: Vec<_> = parts
        .iter()
        .filter_map(|p| match p {
            Part::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    (!texts.is_empty()).then(|| texts.join("\n\n"))
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Dialog {
    pub id: String,
    pub dialog: DialogKind,
    pub title: String,
    pub message: Option<String>,
    #[serde(default)]
    pub options: Vec<String>,
    pub prefill: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DialogKind {
    Select,
    Confirm,
    Input,
    Editor,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatImage {
    pub mime_type: String,
    pub data: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DictationStatus {
    Disabled,
    Downloading(u8),
    Ready,
    Failed(String),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposerInfo {
    pub branch: Option<String>,
    pub checkout: Option<Checkout>,
    pub context_usage: Option<ContextUsage>,
    pub model: Option<String>,
    pub reasoning: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Checkout {
    Local,
    Worktree,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Spent {
    pub cost: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatDetails {
    pub compactions: usize,
    pub spent: Spent,
    pub pull_requests: Vec<PullRequest>,
    pub context_usage: ContextUsage,
    pub quota: Vec<QuotaWindow>,
    pub changes: Option<ChangeCounts>,
    pub changes_error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PullRequest {
    pub url: String,
    pub label: String,
    pub state: Option<PrState>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrState {
    Open,
    Draft,
    Merged,
    Closed,
}

#[derive(Debug, Deserialize)]
pub struct ChangeCounts {
    pub files: usize,
    pub additions: u64,
    pub deletions: u64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct ContextUsage {
    pub tokens: Option<u64>,
    pub window: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub label: Option<String>,
    #[serde(default)]
    pub reasoning_levels: Vec<String>,
    /// Left out of the chat model picker in Settings.
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Models {
    pub models: Vec<Model>,
    pub default: Option<String>,
    pub default_reasoning: String,
}

impl Models {
    pub fn fitted(
        &self,
        model: Option<&str>,
        reasoning: Option<&str>,
    ) -> (Option<String>, Option<String>) {
        let previous = model.and_then(|id| self.models.iter().find(|model| model.id == id));
        let chosen = previous.or_else(|| {
            self.models
                .iter()
                .find(|model| Some(&model.id) == self.default.as_ref())
        });
        let Some(chosen) = chosen else {
            return (None, None);
        };
        let supported = |level: &str| chosen.reasoning_levels.iter().any(|l| l == level);
        let level = previous
            .and(reasoning)
            .filter(|level| supported(level))
            .or_else(|| {
                (Some(&chosen.id) == self.default.as_ref())
                    .then_some(self.default_reasoning.as_str())
                    .filter(|level| supported(level))
            })
            .or_else(|| supported("medium").then_some("medium"))
            .or_else(|| chosen.reasoning_levels.first().map(String::as_str));
        (Some(chosen.id.clone()), level.map(str::to_owned))
    }
}

#[derive(Debug, Deserialize)]
pub struct Projects {
    pub projects: Vec<Project>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Skill {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub path: String,
}

#[derive(Debug, Deserialize)]
pub struct Skills {
    pub skills: Vec<Skill>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Created {
    pub chat_id: String,
    pub send_error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Diff {
    pub patch: String,
    pub truncated: bool,
}

pub fn levels_of<'a>(models: &'a [Model], model: &str) -> &'a [String] {
    models
        .iter()
        .find(|m| m.id == model)
        .map_or(&[], |m| m.reasoning_levels.as_slice())
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub provider: String,
    pub name: String,
    pub oauth: bool,
    pub api_key: bool,
    /// Where pi finds its credentials; only `stored` ones can be signed out of.
    pub source: Option<String>,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomProvider {
    pub id: String,
    pub name: Option<String>,
    #[serde(default)]
    pub auth_header: bool,
    pub api_key: Option<String>,
    pub endpoints: Vec<ProviderEndpoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderEndpoint {
    pub api: String,
    pub base_url: String,
    pub models: Vec<ProviderModelSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModelSpec {
    pub id: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignIn {
    pub attempt: u64,
    #[serde(default)]
    pub revision: u64,
    pub provider: Option<String>,
    pub browser: Option<String>,
    pub device_code: Option<DeviceCode>,
    pub prompt: Option<SignInPrompt>,
    pub note: Option<String>,
    #[serde(default)]
    pub note_links: Vec<SignInLink>,
    pub result: Option<SignInResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SignInLink {
    pub url: String,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceCode {
    pub code: String,
    pub url: String,
    /// pi asks to open `url` in the browser.
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SignInPrompt {
    pub id: String,
    pub kind: PromptKind,
    pub message: String,
    pub placeholder: Option<String>,
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptKind {
    Text,
    Secret,
    Select,
    ManualCode,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInResult {
    pub signed_in: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Resource {
    pub kind: ResourceKind,
    pub name: String,
    pub path: String,
    pub group: String,
    /// Installed with `pi install`, so `group` is the source that removes it.
    pub package: bool,
    pub enabled: bool,
}

/// pi's global instructions. Paths start with `~`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Instructions {
    pub path: String,
    pub target: Option<String>,
    /// None until the file exists.
    pub content: Option<String>,
    /// Other agents' instructions pi can use while it has none.
    pub others: Vec<OtherInstructions>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OtherInstructions {
    pub agent: String,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResourceKind {
    Extensions,
    Skills,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpList {
    pub servers: Vec<McpServer>,
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    pub name: String,
    pub enabled: bool,
    pub state: McpState,
    pub transport: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub oauth: bool,
    #[serde(default)]
    pub has_stored_auth: bool,
    pub auth_provider: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpState {
    Disabled,
    Connecting,
    Connected,
    Disconnected,
    NeedsAuth,
    Failed,
    Closed,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub context_window_limit: Option<u32>,
    pub sidecar_model: Option<String>,
    pub notify: Notify,
    #[serde(default)]
    pub dictation: bool,
    pub open_at_login: bool,
    pub expand_tools: bool,
    pub send_behavior: SendBehavior,
    pub codemode_only: bool,
    pub background_jobs: bool,
    pub second_opinion: bool,
    pub browser_use: bool,
    pub computer_use: bool,
    pub gui_mode: GuiMode,
    pub gui_model: Option<String>,
    pub gui_thinking: Option<String>,
    pub chat_models: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentTool {
    Web,
    Browser,
    Computer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolStatus {
    Missing,
    Disabled,
    NeedsPermissions,
    Unpaired,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Setup {
    Done(ToolStatus),
    Pair { code: String, url: String },
    Failed { error: String, log: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolUpdateCheck {
    pub installed: Option<String>,
    pub available: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ToolUpdateOutcome {
    Done {
        version: Option<String>,
        status: ToolStatus,
    },
    Failed {
        error: String,
        log: Option<String>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ToolErrors {
    pub web: Option<String>,
    pub browser: Option<String>,
    pub computer: Option<String>,
}

/// Linux and WSL omit computer use. A tool's status is `None` when checking it failed,
/// with the reason in `errors`, so one failing probe doesn't hide the other tools.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ToolStatuses {
    #[serde(rename = "browserPairingCode", default)]
    pub browser_pairing_code: bool,
    pub web: Option<ToolStatus>,
    pub browser: Option<ToolStatus>,
    pub computer: Option<ToolStatus>,
    #[serde(default)]
    pub errors: ToolErrors,
}

impl ToolStatuses {
    pub fn get(&self, tool: AgentTool) -> Option<ToolStatus> {
        match tool {
            AgentTool::Web => self.web,
            AgentTool::Browser => self.browser,
            AgentTool::Computer => self.computer,
        }
    }

    pub fn set(&mut self, tool: AgentTool, status: ToolStatus) {
        let (current, error) = match tool {
            AgentTool::Web => (&mut self.web, &mut self.errors.web),
            AgentTool::Browser => (&mut self.browser, &mut self.errors.browser),
            AgentTool::Computer => (&mut self.computer, &mut self.errors.computer),
        };
        *current = Some(status);
        *error = None;
    }

    pub fn error(&self, tool: AgentTool) -> Option<&str> {
        match tool {
            AgentTool::Web => self.errors.web.as_deref(),
            AgentTool::Browser => self.errors.browser.as_deref(),
            AgentTool::Computer => self.errors.computer.as_deref(),
        }
    }
}

impl Settings {
    pub fn gui_tool(&self, tool: AgentTool) -> bool {
        match tool {
            AgentTool::Web => false,
            AgentTool::Browser => self.browser_use,
            AgentTool::Computer => self.computer_use,
        }
    }

    pub fn set_gui_tool(&mut self, tool: AgentTool, on: bool) {
        match tool {
            AgentTool::Web => {}
            AgentTool::Browser => self.browser_use = on,
            AgentTool::Computer => self.computer_use = on,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GuiMode {
    Direct,
    Subagent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SendBehavior {
    Queue,
    Steer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Notify {
    Away,
    Always,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PhoneLink {
    pub link: Option<RelayLink>,
    pub phones: Vec<String>,
    pub pairing: Option<Pairing>,
    pub relay: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayLink {
    pub relay: String,
    pub status: LinkStatus,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Pairing {
    Starting,
    Waiting { url: String },
    Linked,
    Failed { error: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkStatus {
    Connecting,
    Connected,
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Harness {
    Claude,
    Codex,
}

impl Harness {
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessImport {
    pub harness: Harness,
    pub detected: bool,
    #[serde(default)]
    pub other: bool,
    #[serde(default)]
    pub history_dir: String,
    pub history_error: Option<String>,
    pub total: usize,
    pub imported: usize,
    pub unsynced: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportStatus {
    pub harnesses: Vec<HarnessImport>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub harness: Harness,
    pub imported: usize,
    pub skipped: usize,
    pub failed: usize,
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportResponse {
    pub report: ImportReport,
    pub harnesses: Vec<HarnessImport>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_chat_picks_use_available_history_or_pis_defaults() {
        let mut models: Models = serde_json::from_value(serde_json::json!({
            "models": [
                {"id":"openai/gpt","reasoningLevels":["off","medium","high"]},
                {"id":"fake/quick","reasoningLevels":["off"]}
            ],
            "default":"openai/gpt","defaultReasoning":"medium"
        }))
        .unwrap();
        for (model, level, expected) in [
            (Some("openai/gpt"), Some("high"), ("openai/gpt", "high")),
            (None, None, ("openai/gpt", "medium")),
            (
                Some("anthropic/opus"),
                Some("high"),
                ("openai/gpt", "medium"),
            ),
            (Some("fake/quick"), Some("high"), ("fake/quick", "off")),
            (Some("openai/gpt"), None, ("openai/gpt", "medium")),
        ] {
            let got = models.fitted(model, level);
            assert_eq!(
                (got.0.as_deref(), got.1.as_deref()),
                (Some(expected.0), Some(expected.1))
            );
        }
        models.default_reasoning = "high".to_owned();
        let got = models.fitted(None, None);
        assert_eq!(got.1.as_deref(), Some("high"));
    }
}
