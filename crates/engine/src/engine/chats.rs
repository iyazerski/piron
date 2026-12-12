use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use chrono::Utc;
use serde_json::json;

use super::{Draft, Engine, State};
use crate::attachments;
use crate::pi::Pi;

impl Engine {
    /// Keep a new chat as a draft until pi writes its first message.
    pub async fn create(&self, cwd: &Path) -> Result<String> {
        if !cwd.is_dir() {
            bail!("{} isn't a folder", cwd.display());
        }
        let id = uuid::Uuid::new_v4().to_string();
        let draft = Draft {
            cwd: cwd.to_owned(),
            path: None,
            created: Utc::now(),
        };
        let ops = {
            let mut state = self.state();
            let chat = state.chats.entry(id.clone()).or_default();
            chat.draft = Some(draft);
            chat.ops.clone()
        };
        let _ops = ops.lock().await;
        let pi = match self.process(&id) {
            Ok(pi) => pi,
            Err(e) => {
                self.state().chats.remove(&id);
                return Err(e);
            }
        };
        let path = async {
            let session = pi.call(json!({"type": "get_state"})).await?;
            session["sessionFile"]
                .as_str()
                .map(PathBuf::from)
                .context("pi didn't name the new chat's session file")
        }
        .await;
        let path = match path {
            Ok(path) => path,
            Err(e) => {
                drop(pi.stop(self.0.config.grace).await);
                drop(self.detach(&id, &pi));
                self.state().chats.remove(&id);
                return Err(e);
            }
        };
        let mut state = self.state();
        if let Some(draft) = state
            .chats
            .get_mut(&id)
            .and_then(|chat| chat.draft.as_mut())
        {
            draft.path = Some(path);
        }
        drop(state);
        self.changed();
        Ok(id)
    }

    pub(super) fn title_soon(&self, id: &str, text: &str) {
        let prompt = {
            let mut state = self.state();
            let summary = state.index.find(id).map(|(_, s)| s);
            if summary.is_some_and(|s| s.title.is_some()) {
                return;
            }
            let prompt = summary.and_then(|s| s.first_prompt.clone());
            let prompt = prompt.unwrap_or_else(|| text.to_owned());
            // An image alone gives a title nothing to go on; the next text will.
            if prompt.trim().is_empty() {
                return;
            }
            let Some(chat) = state.chats.get_mut(id) else {
                return;
            };
            if chat.named.is_some() || chat.titling {
                return;
            }
            chat.titling = true;
            prompt
        };
        let engine = Arc::downgrade(&self.0);
        let titler = self.0.titler.clone();
        let model = self.settings().sidecar_model;
        let id = id.to_owned();
        tokio::spawn(async move {
            let title = titler.title(&prompt, model.as_deref()).await;
            let Some(engine) = engine.upgrade().map(Engine) else {
                return;
            };
            let named = match title {
                Ok(title) => engine.name(&id, &title).await,
                Err(e) => Err(e),
            };
            if let Some(chat) = engine.state().chats.get_mut(&id) {
                chat.titling = false;
            }
            if let Err(e) = named {
                eprintln!("titling chat {id}: {e:#}");
            }
        });
    }

    async fn name(&self, id: &str, title: &str) -> Result<()> {
        let ops = self.ops(id)?;
        let _ops = ops.lock().await;
        let pi = {
            let state = self.state();
            let running = state.chats.get(id).and_then(|chat| chat.process.as_ref());
            running.map(|running| running.pi.clone())
        };
        let Some(pi) = pi else {
            return Ok(());
        };
        let session = pi.call(json!({"type": "get_state"})).await?;
        if session["sessionName"]
            .as_str()
            .is_some_and(|name| !name.is_empty())
        {
            return Ok(());
        }
        self.set_title(id, &pi, title).await
    }

    pub async fn rename(&self, id: &str, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() {
            bail!("the title is empty");
        }
        let ops = self.ops(id)?;
        let _ops = ops.lock().await;
        self.refuse_elsewhere(id)?;
        let pi = self.process(id)?;
        self.set_title(id, &pi, title).await
    }

    async fn set_title(&self, id: &str, pi: &Pi, title: &str) -> Result<()> {
        pi.call(json!({"type": "set_session_name", "name": title}))
            .await?;
        let mut state = self.state();
        let State { index, chats, .. } = &mut *state;
        if let Some(chat) = chats.get_mut(id) {
            let saved = index.find(id).and_then(|(_, s)| s.title.as_deref());
            chat.named = (saved != Some(title)).then(|| title.to_owned());
            chat.changed();
        }
        drop(state);
        self.changed();
        Ok(())
    }

    pub async fn move_chat(&self, id: &str, cwd: &Path) -> Result<()> {
        if !cwd.is_absolute() {
            bail!("the project path must be absolute");
        }
        if !cwd.is_dir() {
            bail!("{} isn't a folder", cwd.display());
        }
        let ops = self.ops(id)?;
        let _ops = ops
            .try_lock()
            .context("this chat is busy; try again once it is idle")?;
        self.refuse_elsewhere(id)?;
        let pi = {
            let state = self.state();
            let chat = state.chats.get(id).context("no such chat")?;
            if !chat.waiting.is_empty()
                || chat.run.is_some()
                || chat
                    .process
                    .as_ref()
                    .is_some_and(|r| r.live.working() || !r.questions.is_empty())
            {
                bail!("stop the agent and clear queued messages before moving this chat");
            }
            let (_, summary) = state
                .index
                .find(id)
                .context("send a message before moving this chat")?;
            if summary.cwd == cwd {
                return Ok(());
            }
            chat.process.as_ref().map(|r| r.pi.clone())
        };
        if let Some(pi) = pi {
            pi.stop(self.0.config.grace).await?;
            self.detach(id, &pi)?;
        }
        let (source, copies) = {
            let state = self.state();
            let (source, _) = state.index.find(id).context("the session is gone")?;
            let copies: Vec<_> = state
                .index
                .iter()
                .filter(|(_, summary)| summary.id == id)
                .map(|(path, _)| path.to_owned())
                .collect();
            (source.to_owned(), copies)
        };
        // Copying a large session takes a while; other chats keep the state lock meanwhile.
        let (sessions, dest) = (self.0.config.sessions_dir.clone(), cwd.to_owned());
        let (copy, target) = tokio::task::spawn_blocking(move || {
            crate::session::relocate(&source, &sessions, &dest)
        })
        .await??;
        {
            let mut state = self.state();
            // Published under the lock, so the watcher can't take the moved prompt for another pi's.
            copy.persist_noclobber(&target)
                .with_context(|| format!("moving the session to {}", target.display()))?;
            state.index.refresh_file(&target)?;
            for path in copies {
                std::fs::remove_file(&path)
                    .with_context(|| format!("removing {}", path.display()))?;
                state.index.refresh_file(&path)?;
            }
            if let Some(chat) = state.chats.get_mut(id) {
                chat.draft = None;
                chat.changed();
            }
        }
        self.save_index().await?;
        self.changed();
        Ok(())
    }

    pub async fn delete(&self, id: &str) -> Result<()> {
        let ops = self.ops(id)?;
        let _ops = ops.lock().await;
        self.refuse_elsewhere(id)?;
        // Taken first, so the stop doesn't count as an interrupted run.
        let running = self
            .state()
            .chats
            .get_mut(id)
            .and_then(|chat| chat.process.take());
        if let Some(running) = running {
            running.pi.stop(self.0.config.grace).await?;
        }
        let files: Vec<PathBuf> = {
            let state = self.state();
            let draft = state.chats.get(id).and_then(|chat| chat.draft.as_ref());
            let copies = state.index.iter().filter(|(_, summary)| summary.id == id);
            copies
                .map(|(path, _)| path.to_owned())
                .chain(draft.and_then(|draft| draft.path.clone()))
                .collect()
        };
        for file in &files {
            match std::fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(e).with_context(|| format!("removing {}", file.display()));
                }
                _ => {}
            }
        }
        {
            let mut state = self.state();
            for file in &files {
                state.index.refresh_file(file)?;
            }
            state.chats.remove(id);
        }
        self.0.jobs.cancel_chat(id);
        self.0.turns.forget(id)?;
        self.save_index().await?;
        self.changed();
        // Folders of live sessions and drafts are referenced or about to be; only orphans need a scan.
        let engine = self.clone();
        let protected = move || {
            let state = engine.state();
            let sessions = state.index.chats().map(|(_, summary)| summary.id.clone());
            sessions.chain(state.chats.keys().cloned()).collect()
        };
        let (root, sessions, id) = (
            self.0.config.attachments_dir(),
            self.0.config.sessions_dir.clone(),
            id.to_owned(),
        );
        // Scanning every session file can take seconds, so the delete doesn't wait for it.
        let mut cleanup = self
            .0
            .cleanup
            .lock()
            .expect("the cleanup lock isn't poisoned");
        let previous = cleanup.take();
        *cleanup = Some(tokio::spawn(async move {
            if let Some(previous) = previous {
                _ = previous.await;
            }
            let removed = tokio::task::spawn_blocking(move || {
                attachments::cleanup(&root, &sessions, protected)
            });
            match removed.await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => eprintln!("chat {id}: attachment cleanup: {error:#}"),
                Err(error) => eprintln!("chat {id}: attachment cleanup: {error}"),
            }
        }));
        Ok(())
    }

    pub async fn take_over(&self, id: &str) -> Result<()> {
        let ops = self.ops(id)?;
        let _ops = ops.lock().await;
        if let Some(chat) = self.state().chats.get_mut(id) {
            chat.elsewhere = false;
            chat.changed();
        }
        self.changed();
        Ok(())
    }
}
