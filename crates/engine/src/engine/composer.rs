use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::json;
use tokio::sync::watch;

use super::{Engine, cwd_of, known};
use crate::models::{Available, Model};
use crate::pi::Pi;
use crate::session::Spent;
use crate::skills::{self, Skill};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Composer {
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub context_tokens: Option<u64>,
    pub context_window: Option<u64>,
    pub spent: Spent,
}

impl Engine {
    pub async fn models(&self) -> Result<Available> {
        self.0.catalog.available().await
    }

    pub fn subscribe_models(&self) -> watch::Receiver<u64> {
        self.0.catalog.subscribe()
    }

    pub async fn set_model(
        &self,
        id: &str,
        model: Option<&str>,
        thinking: Option<&str>,
    ) -> Result<Composer> {
        let ops = self.ops(id)?;
        self.refuse_elsewhere(id)?;
        let compacting = self.state().chats.get(id).and_then(|chat| {
            chat.process
                .as_ref()
                .filter(|running| running.live.compacting() && running.questions.is_empty())
                .map(|running| running.pi.clone())
        });
        if let Some(pi) = compacting {
            // Prompt preflight may hold ops until compaction finishes, so stop outside it.
            pi.stop(self.0.config.grace).await?;
            self.detach(id, &pi)?;
        }
        let _ops = ops.lock().await;
        self.refuse_elsewhere(id)?;
        let pi = self.current_process(id).await?;
        if let Some(model) = model {
            let (provider, model) = model
                .split_once('/')
                .with_context(|| format!("model {model} isn't provider/model"))?;
            let command = json!({"type": "set_model", "provider": provider, "modelId": model});
            pi.call(command).await?;
        }
        if let Some(level) = thinking {
            pi.call(json!({"type": "set_thinking_level", "level": level}))
                .await?;
        }
        live_composer(&pi).await
    }

    /// Read composer state without starting pi for an idle chat.
    pub async fn composer(&self, id: &str) -> Result<Composer> {
        let (pi, saved) = {
            let state = self.state();
            known(&state, id)?;
            let running = state.chats.get(id).and_then(|chat| chat.process.as_ref());
            let saved = state.index.find(id).map(|(_, summary)| Composer {
                model: summary.model.clone(),
                thinking: summary.thinking.clone(),
                context_tokens: summary.context_tokens,
                context_window: None,
                spent: summary.spent,
            });
            (running.map(|running| running.pi.clone()), saved)
        };
        if let Some(pi) = pi {
            match live_composer(&pi).await {
                Ok(composer) => return Ok(composer),
                Err(e) => eprintln!("chat {id}: asking pi for its model: {e:#}"),
            }
        }
        let mut composer = saved.unwrap_or_default();
        if let Some(model) = &composer.model {
            let found = self.0.catalog.find(model).await.unwrap_or_else(|e| {
                eprintln!("chat {id}: finding its context window: {e:#}");
                None
            });
            composer.context_window = found.and_then(|model| model.context_window);
        }
        Ok(composer)
    }

    pub async fn skills(&self, id: &str) -> Result<Vec<Skill>> {
        let (pi, cwd) = {
            let state = self.state();
            known(&state, id)?;
            let running = state.chats.get(id).and_then(|chat| chat.process.as_ref());
            (
                running.map(|running| running.pi.clone()),
                cwd_of(&state, id),
            )
        };
        if let Some(pi) = pi {
            match pi.call(json!({"type": "get_commands"})).await {
                Ok(answer) => return Ok(skills::from_commands(&answer)),
                Err(e) => eprintln!("chat {id}: asking pi for its skills: {e:#}"),
            }
        }
        let cwd = cwd.with_context(|| format!("no chat {id}"))?;
        self.skills_in(Some(&cwd)).await
    }

    pub async fn skills_in(&self, cwd: Option<&Path>) -> Result<Vec<Skill>> {
        // A scratch folder has no skills of its own, like the engine's.
        let cwd = cwd.unwrap_or(&self.0.config.state_dir);
        if !cwd.is_dir() {
            bail!("{} isn't a folder", cwd.display());
        }
        let command = json!({"type": "get_commands"});
        let config = &self.0.config;
        let answer = Pi::ask(&config.pi, cwd, config.grace, command).await?;
        Ok(skills::from_commands(&answer))
    }
}

async fn live_composer(pi: &Pi) -> Result<Composer> {
    let (state, stats) = tokio::try_join!(
        pi.call(json!({"type": "get_state"})),
        pi.call(json!({"type": "get_session_stats"})),
    )?;
    let model = Model::from_pi(&state["model"]);
    let usage = &stats["contextUsage"];
    Ok(Composer {
        thinking: state["thinkingLevel"].as_str().map(str::to_owned),
        context_tokens: usage["tokens"].as_u64(),
        context_window: usage["contextWindow"]
            .as_u64()
            .or(model.as_ref().and_then(|model| model.context_window)),
        model: model.map(|model| model.id),
        spent: Spent {
            tokens: stats["tokens"]["total"].as_u64().unwrap_or_default(),
            cost: stats["cost"].as_f64().unwrap_or_default(),
        },
    })
}
