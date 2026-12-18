use std::path::Path;

use anyhow::{Context, Result, bail};
use tokio::sync::watch;

use super::{Composer, Engine, cwd_of, known};
use piron_pi::Pi;
use piron_pi::models::Available;
use piron_pi::skills::Skill;

impl Engine {
    pub async fn models(&self) -> Result<Available> {
        self.0
            .catalog
            .available(self.settings().context_window_limit)
            .await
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
            pi.set_model(model).await?;
        }
        if let Some(level) = thinking {
            pi.set_thinking(level).await?;
        }
        let composer = pi.composer().await?;
        drop(_ops);
        Ok(self.with_context_window(composer).await)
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
        let mut composer = saved.unwrap_or_default();
        if let Some(pi) = pi {
            match pi.composer().await {
                Ok(live) => composer = live,
                Err(e) => eprintln!("chat {id}: asking pi for its model: {e:#}"),
            }
        }
        Ok(self.with_context_window(composer).await)
    }

    async fn with_context_window(&self, mut composer: Composer) -> Composer {
        // pi can still report the previous window until the next prompt. Saved chats
        // need only the configured limit, even if the model is no longer available.
        if let Some(limit) = self.settings().context_window_limit {
            composer.context_window = Some(u64::from(limit.get()));
        } else if let Some(model) = &composer.model {
            match self.0.catalog.available(None).await {
                Ok(models) => {
                    composer.context_window = models
                        .find(model)
                        .and_then(|m| m.context_window)
                        .or(composer.context_window);
                }
                Err(e) => eprintln!("finding the context window for {model}: {e:#}"),
            }
        }
        composer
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
            match pi.skills().await {
                Ok(skills) => return Ok(skills),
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
        let config = &self.0.config;
        Pi::skills_in(&config.pi, cwd, config.grace).await
    }
}
