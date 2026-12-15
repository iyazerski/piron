use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::Pi;
use crate::models::{Available, Model};
use crate::session::Spent;
use crate::skills::Skill;
use crate::transcript::Image;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Composer {
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub context_tokens: Option<u64>,
    pub context_window: Option<u64>,
    pub spent: Spent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Started,
    Queued,
    /// An extension consumed the input without starting a run.
    Handled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Value(String),
    Confirmed(bool),
}

impl Pi {
    pub(crate) async fn session_file(&self) -> Result<PathBuf> {
        self.call(json!({"type": "get_state"})).await?["sessionFile"]
            .as_str()
            .map(PathBuf::from)
            .context("pi didn't name the new chat's session file")
    }

    pub(crate) async fn has_name(&self) -> Result<bool> {
        Ok(
            self.call(json!({"type": "get_state"})).await?["sessionName"]
                .as_str()
                .is_some_and(|name| !name.is_empty()),
        )
    }

    pub(crate) async fn rename(&self, title: &str) -> Result<()> {
        self.call(json!({"type": "set_session_name", "name": title}))
            .await?;
        Ok(())
    }

    pub(crate) async fn set_model(&self, model: &str) -> Result<()> {
        let (provider, model) = model
            .split_once('/')
            .with_context(|| format!("model {model} isn't provider/model"))?;
        self.call(json!({"type": "set_model", "provider": provider, "modelId": model}))
            .await?;
        Ok(())
    }

    pub(crate) async fn set_thinking(&self, level: &str) -> Result<()> {
        self.call(json!({"type": "set_thinking_level", "level": level}))
            .await?;
        Ok(())
    }

    pub(crate) async fn composer(&self) -> Result<Composer> {
        let (state, stats) = tokio::try_join!(
            self.call(json!({"type": "get_state"})),
            self.call(json!({"type": "get_session_stats"})),
        )?;
        let model = &state["model"];
        let usage = &stats["contextUsage"];
        Ok(Composer {
            thinking: state["thinkingLevel"].as_str().map(str::to_owned),
            context_tokens: usage["tokens"].as_u64(),
            context_window: usage["contextWindow"]
                .as_u64()
                .or_else(|| context_window(model)),
            model: model_id(model),
            spent: Spent {
                tokens: stats["tokens"]["total"].as_u64().unwrap_or_default(),
                cost: stats["cost"].as_f64().unwrap_or_default(),
            },
        })
    }

    pub(crate) async fn models(program: &Path, cwd: &Path, grace: Duration) -> Result<Available> {
        let commands = vec![
            json!({"type": "get_available_models"}),
            json!({"type": "get_state"}),
        ];
        let answers = Pi::ask_all(program, cwd, grace, commands)
            .await
            .context("listing pi's models")?;
        let models = answers[0]["models"]
            .as_array()
            .context("pi listed no models")?;
        let model = &answers[1]["model"];
        let default = model_id(model);
        let reasoning = answers[1]["thinkingLevel"]
            .as_str()
            .unwrap_or("medium")
            .to_owned();
        Ok(Available {
            reasoning,
            models: Arc::new(models.iter().filter_map(Model::from_pi).collect()),
            default,
        })
    }

    pub(crate) async fn skills(&self) -> Result<Vec<Skill>> {
        Ok(from_commands(
            &self.call(json!({"type": "get_commands"})).await?,
        ))
    }

    pub(crate) async fn skills_in(
        program: &Path,
        cwd: &Path,
        grace: Duration,
    ) -> Result<Vec<Skill>> {
        let answer = Self::ask(program, cwd, grace, json!({"type": "get_commands"})).await?;
        Ok(from_commands(&answer))
    }

    pub(crate) async fn prompt(
        &self,
        text: &str,
        images: Vec<Image>,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<Delivery> {
        // Pi ignores steer when idle. Trust its disposition, not the state before the write.
        let mut command = json!({"type": "prompt", "message": text, "streamingBehavior": "steer"});
        if !images.is_empty() {
            let images = images.into_iter().map(
                |image| json!({"type": "image", "mimeType": image.mime_type, "data": image.data}),
            );
            command["images"] = Value::Array(images.collect());
        }

        let answer = self.call_checked(command, check).await?;
        match answer["disposition"].as_str() {
            Some("started") => Ok(Delivery::Started),
            Some("queued") => Ok(Delivery::Queued),
            Some("handled") => Ok(Delivery::Handled),
            other => bail!("pi answered the prompt with {other:?}"),
        }
    }

    pub(crate) async fn extension(
        &self,
        name: &str,
        argument: impl serde::Serialize,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let argument = serde_json::to_string(&argument)?;
        let command = json!({"type": "prompt", "message": format!("/{name} {argument}")});
        let answer = self.call_checked(command, check).await?;
        if answer["disposition"] != "handled" {
            bail!("pi did not handle /{name}");
        }
        Ok(())
    }

    pub(crate) async fn respond(&self, question: &str, reply: Option<Reply>) -> Result<()> {
        let mut answer = json!({"type": "extension_ui_response", "id": question});
        match reply {
            Some(Reply::Value(value)) => answer["value"] = value.into(),
            Some(Reply::Confirmed(confirmed)) => answer["confirmed"] = confirmed.into(),
            None => answer["cancelled"] = true.into(),
        }
        self.send(&answer).await
    }

    pub(crate) async fn interrupt(&self) -> Result<()> {
        self.call(json!({"type": "clear_queue"})).await?;
        self.call(json!({"type": "abort"})).await?;
        Ok(())
    }
}

fn model_id(model: &Value) -> Option<String> {
    Some(format!(
        "{}/{}",
        model["provider"].as_str()?,
        model["id"].as_str()?
    ))
}

fn context_window(model: &Value) -> Option<u64> {
    model["contextWindow"].as_u64().filter(|&size| size > 0)
}

/// pi's thinking levels, in order (`getSupportedThinkingLevels` in pi-ai).
const LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

impl Model {
    fn from_pi(model: &Value) -> Option<Self> {
        let id = model["id"].as_str()?;
        Some(Self {
            id: model_id(model)?,
            name: model["name"].as_str().unwrap_or(id).to_owned(),
            context_window: context_window(model),
            levels: levels(model),
        })
    }
}

/// Match pi's level map: reasoning alone does not imply `xhigh` or `max` support.
fn levels(model: &Value) -> Vec<String> {
    if model["reasoning"].as_bool() != Some(true) {
        return vec!["off".to_owned()];
    }
    let map = &model["thinkingLevelMap"];
    LEVELS
        .into_iter()
        .filter(|&level| match map.get(level) {
            Some(Value::Null) => false,
            Some(_) => true,
            None => !matches!(level, "xhigh" | "max"),
        })
        .map(str::to_owned)
        .collect()
}

fn from_commands(answer: &Value) -> Vec<Skill> {
    let commands = answer["commands"].as_array().map_or(&[][..], Vec::as_slice);
    commands
        .iter()
        .filter(|command| command["source"] == "skill")
        .filter_map(|command| {
            let name = command["name"].as_str()?.strip_prefix("skill:")?;
            Some(Skill {
                name: name.to_owned(),
                description: command["description"].as_str().map(str::to_owned),
                path: command["sourceInfo"]["path"].as_str()?.into(),
            })
        })
        .collect()
}
