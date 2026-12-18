use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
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
    /// `provider/model` for browser and computer use; None uses pi's default.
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
            gui_model: None,
            gui_thinking: None,
            chat_models: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SendBehavior {
    /// Keep the message editable until its own turn starts.
    #[default]
    Queue,
    /// Hand it to pi after the current tool step.
    Steer,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Notify {
    #[default]
    Away,
    Always,
}

impl Settings {
    pub fn path(state_dir: &Path) -> PathBuf {
        state_dir.join("settings.json")
    }

    pub fn load(state_dir: &Path) -> Result<Self> {
        let path = Self::path(state_dir);
        let Some(mut stored) = piron_json_file::load::<Map<String, Value>>(&path)? else {
            return Ok(Self::default());
        };
        // Piron 0.4.16 and earlier kept a reviewer list: the agent now picks the reviewer.
        stored.remove("secondOpinionReviewers");
        serde_json::from_value(stored.into()).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn save(&self, state_dir: &Path) -> Result<()> {
        piron_json_file::save(&Self::path(state_dir), self)
    }
}
