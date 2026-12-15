use anyhow::{Context, Result, bail};

use super::{Delivery, Engine, Run, cwd_of, jobs};
use crate::attachments::{self, Attachment};
use crate::settings::SendBehavior;
use piron_pi::Pi;
use piron_pi::skills;

#[derive(Debug)]
pub(super) enum Prompt<'a> {
    User(&'a str, Vec<Attachment>),
    Job(&'a str),
}

impl Engine {
    pub async fn send(
        &self,
        id: &str,
        text: &str,
        images: Vec<Attachment>,
    ) -> Result<(Delivery, String)> {
        let ops = self.ops(id)?;
        let stops = self.stops(id);
        let _ops = ops.lock().await;
        self.refuse_elsewhere(id)?;
        let text = attachments::resolve(&self.0.config.attachments_dir(), id, text, &images)?;
        let hold = self.settings().send_behavior == SendBehavior::Queue && {
            let state = self.state();
            state.chats.get(id).is_some_and(|chat| {
                !chat.waiting.is_empty() || chat.process.as_ref().is_some_and(|r| r.live.working())
            })
        };
        if hold {
            self.enqueue(id, &text, images, stops)?;
            return Ok((Delivery::Queued, text));
        }
        let delivery = self
            .send_locked(id, Prompt::User(&text, images), stops)
            .await?;
        Ok((delivery, text))
    }

    /// Send while holding the chat's command lock, bypassing the waiting queue.
    pub(super) async fn send_locked(
        &self,
        id: &str,
        input: Prompt<'_>,
        stops: u64,
    ) -> Result<Delivery> {
        let pi = self.current_process(id).await?;
        self.finish_run(id).await;
        let (working, cwd) = {
            let state = self.state();
            let chat = state
                .chats
                .get(id)
                .with_context(|| format!("no chat {id}"))?;
            let working = chat.process.as_ref().is_some_and(|r| r.live.working());
            (working, cwd_of(&state, id))
        };
        let before = match cwd.filter(|_| !working) {
            Some(cwd) => self.0.turns.before(&cwd).await.unwrap_or_else(|e| {
                eprintln!("chat {id}: skipping this run's changes: {e:#}");
                None
            }),
            None => None,
        };
        let snapshotted = before.is_some();
        {
            let mut state = self.state();
            let chat = state
                .chats
                .get_mut(id)
                .with_context(|| format!("no chat {id}"))?;
            if let Some(before) = before {
                chat.run = Some(Run {
                    before,
                    key: None,
                    settled: false,
                });
            }
        }
        let settled = self.live_of(id, &pi, |live| live.settled());
        let title_from = match &input {
            Prompt::User(text, _) => Some(*text),
            Prompt::Job(_) => None,
        };
        let delivery = self.prompt(id, &pi, input, stops).await;
        if let (Ok(Delivery::Started), Some(settled)) = (&delivery, settled)
            && self.live_of(id, &pi, |live| live.started(settled)) == Some(true)
        {
            if let Some(chat) = self.state().chats.get(id) {
                chat.changed();
            }
            self.changed();
        }
        if snapshotted
            && !matches!(delivery, Ok(Delivery::Started))
            && let Some(chat) = self.state().chats.get_mut(id)
        {
            chat.run = None;
        }
        let delivery = delivery?;
        if delivery != Delivery::Handled
            && let Some(text) = title_from
        {
            self.title_soon(id, text);
        }
        Ok(delivery)
    }

    async fn prompt(&self, id: &str, pi: &Pi, input: Prompt<'_>, stops: u64) -> Result<Delivery> {
        let (text, images) = match input {
            Prompt::User(text, images) => (text, images),
            Prompt::Job(message) => {
                pi.extension(jobs::CUSTOM_TYPE, message, || self.check_stops(id, stops))
                    .await?;
                return Ok(Delivery::Started);
            }
        };
        let expanded =
            if piron_prompt::has_skill_word(text) || piron_prompt::slash_command(text).is_some() {
                let skills = pi.skills().await?;
                let text = text.to_owned();
                Some(tokio::task::spawn_blocking(move || skills::expand(&text, &skills)).await??)
            } else {
                None
            };
        let text = expanded.as_deref().unwrap_or(text);
        let images = if images.is_empty() {
            Vec::new()
        } else {
            let root = self.0.config.attachments_dir();
            let session = id.to_owned();
            tokio::task::spawn_blocking(move || attachments::save(&root, &session, images))
                .await??
        };
        pi.prompt(text, images, || self.check_stops(id, stops))
            .await
    }

    fn check_stops(&self, id: &str, stops: u64) -> Result<()> {
        if self.stops(id) != stops {
            bail!("stopped before it was sent");
        }
        Ok(())
    }

    /// Callers hold `ops` so the next run cannot start before this snapshot.
    pub(super) async fn finish_run(&self, id: &str) {
        let target = {
            let mut state = self.state();
            if let Some(chat) = state.chats.get_mut(id)
                && let Some(run) = &chat.run
                && run.settled
            {
                match run.key {
                    Some(key) => Some((run.before.clone(), key)),
                    None => {
                        chat.run = None;
                        None
                    }
                }
            } else {
                None
            }
        };
        let Some((before, key)) = target else {
            return;
        };
        let saved = async {
            let changes = self.0.turns.after(id, &before).await?;
            let (turns, session) = (self.0.turns.clone(), id.to_owned());
            tokio::task::spawn_blocking(move || turns.save(&session, key, &changes)).await?
        }
        .await;
        let mut state = self.state();
        if let Some(chat) = state.chats.get_mut(id) {
            chat.run.take_if(|run| run.before.ptr_eq(&before));
            if saved.is_ok() {
                chat.turns_revision += 1;
                chat.changed();
            }
        }
        drop(state);
        if let Err(e) = saved {
            eprintln!("chat {id}: saving this run's changes: {e:#}");
        }
    }
}
