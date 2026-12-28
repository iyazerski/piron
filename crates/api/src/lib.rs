//! Shared wire types for engine requests and responses.

use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

pub const VERSION: &str = match option_env!("PIRON_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

#[cfg(unix)]
pub const ENGINE_SOCKET: &str = "engine.sock";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SendBehavior {
    /// Keep the message editable until its own turn starts.
    #[default]
    Queue,
    /// Hand it to pi after the current tool step.
    Steer,
}

/// Who drives the browser and computer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GuiMode {
    /// The chat's own model.
    #[default]
    Direct,
    /// A child pi with its own model, which reports back to the chat.
    Subagent,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Notify {
    #[default]
    Away,
    Always,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    pub label: String,
    pub used: f64,
    pub resets_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Queued {
    pub id: String,
    pub text: String,
    pub images: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolStatus {
    Missing,
    /// Installed in pi's packages, but its extension is disabled in pi's settings.
    Disabled,
    NeedsPermissions,
    /// browse is installed, but no browser has added its extension, so its tools can't run yet.
    Unpaired,
    Ready,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolErrors {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
}

impl ToolErrors {
    pub fn is_empty(&self) -> bool {
        self.web.is_none() && self.browser.is_none() && self.computer.is_none()
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolUpdateCheck {
    pub installed: Option<String>,
    pub available: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// How a setup ended. A failure keeps the command's output for the user to copy, not to read inline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Setup {
    Done(ToolStatus),
    /// The user adds browse's extension from `url` and enters `code` there, which stays good for
    /// 10 minutes.
    Pair {
        code: String,
        url: String,
    },
    Failed {
        error: String,
        log: Option<String>,
    },
}

/// Unknown fields are ignored, so settings another version saved don't stop the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// None leaves each model's configured context window unchanged.
    pub context_window_limit: Option<NonZeroU32>,
    /// `provider/model`; None uses pi's default for titles.
    pub sidecar_model: Option<String>,
    pub notify: Notify,
    pub dictation: bool,
    pub open_at_login: bool,
    pub expand_tools: bool,
    pub send_behavior: SendBehavior,
    #[serde(alias = "toolRouting")]
    pub codemode_only: bool,
    pub background_jobs: bool,
    pub second_opinion: bool,
    pub browser_use: bool,
    pub computer_use: bool,
    pub gui_mode: GuiMode,
    /// `provider/model` for the browser and computer subagent; None uses pi's default.
    pub gui_model: Option<String>,
    pub gui_thinking: Option<String>,
    /// `provider/model` ids the chat model picker offers; empty offers every model.
    pub chat_models: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            context_window_limit: NonZeroU32::new(300_000),
            sidecar_model: None,
            notify: Notify::default(),
            dictation: false,
            open_at_login: false,
            expand_tools: true,
            send_behavior: SendBehavior::default(),
            codemode_only: true,
            background_jobs: true,
            second_opinion: true,
            // They install tools and ask for macOS permissions, so only on request.
            browser_use: false,
            computer_use: false,
            gui_mode: GuiMode::default(),
            gui_model: None,
            gui_thinking: None,
            chat_models: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentTool {
    Web,
    Browser,
    Computer,
}

/// A failed probe leaves its status unset and records the reason in `errors`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatuses {
    #[serde(default)]
    pub browser_pairing_code: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web: Option<ToolStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<ToolStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer: Option<ToolStatus>,
    #[serde(default, skip_serializing_if = "ToolErrors::is_empty")]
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
