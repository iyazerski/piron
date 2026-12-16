use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::sync::{OwnedMutexGuard, mpsc};
use tokio::time::Instant;

use super::{AlertKind, Draft, Engine, Running, State, file_of, jobs};
use crate::agent_tools;
use crate::index::Index;
use crate::quota;
use piron_pi::live::Live;
use piron_pi::{Event, Input, Options, Pi, Reply, Session, UiMethod};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: String,
    pub dialog: Dialog,
    pub title: String,
    pub message: Option<String>,
    pub options: Vec<String>,
    pub prefill: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    Select,
    Confirm,
    Input,
    Editor,
}

impl Engine {
    pub fn question(&self, id: &str) -> Option<Question> {
        let state = self.state();
        let running = state.chats.get(id)?.process.as_ref()?;
        running.questions.first().cloned()
    }

    pub async fn respond(&self, id: &str, question: &str, reply: Reply) -> Result<()> {
        let pi = {
            let mut state = self.state();
            let running = state
                .chats
                .get_mut(id)
                .and_then(|chat| chat.process.as_mut());
            let Some(running) = running else {
                bail!("chat {id} has no open question {question}");
            };
            let Some(at) = running.questions.iter().position(|q| q.id == question) else {
                bail!("chat {id} has no open question {question}");
            };
            let dialog = running.questions[at].dialog;
            if matches!(reply, Reply::Confirmed(_)) != (dialog == Dialog::Confirm) {
                bail!("a {dialog:?} question can't take {reply:?}");
            }
            running.questions.remove(at);
            running.pi.clone()
        };
        self.asked(id);
        pi.respond(question, Some(reply)).await
    }

    pub async fn interrupt(&self, id: &str) -> Result<()> {
        let (pi, questions) = {
            let mut state = self.state();
            let chat = state.chats.get_mut(id);
            let running = chat.and_then(|chat| {
                chat.stops += 1;
                chat.waiting.clear();
                chat.job_results.clear();
                chat.changed();
                chat.process.as_mut()
            });
            match running {
                Some(running) => (running.pi.clone(), std::mem::take(&mut running.questions)),
                None => return Ok(()),
            }
        };
        if !questions.is_empty() {
            self.asked(id);
        }
        for question in questions {
            pi.respond(&question.id, None).await?;
        }
        pi.interrupt().await
    }

    /// Callers hold `ops`; never replace a process during a run or dialog.
    pub(super) async fn current_process(&self, id: &str) -> Result<Arc<Pi>> {
        let sources = self.0.catalog.sources()?;
        let stale = {
            let state = self.state();
            match state.chats.get(id).and_then(|chat| chat.process.as_ref()) {
                Some(running)
                    if running.sources != sources
                        // Pi can create auth.json at startup. A draft exists only in this process.
                        && state.index.find(id).is_some()
                        && !running.live.working()
                        && running.questions.is_empty() =>
                {
                    Some(running.pi.clone())
                }
                _ => None,
            }
        };
        if let Some(pi) = stale {
            pi.stop(self.0.config.grace).await?;
            self.detach(id, &pi)?;
        }
        self.process(id)
    }

    /// Callers hold the chat's `ops` lock.
    pub(super) fn process(&self, id: &str) -> Result<Arc<Pi>> {
        let mut state = self.state();
        let State {
            index,
            runtime,
            chats,
            stopping,
            ..
        } = &mut *state;
        let chat = chats.get_mut(id).with_context(|| format!("no chat {id}"))?;
        if let Some(running) = &chat.process {
            return Ok(running.pi.clone());
        }
        // Shutdown stops the processes it saw, so a later one would outlive it.
        if *stopping {
            bail!("the engine is shutting down");
        }
        let (cwd, session) = match (index.find(id), &chat.draft) {
            (Some((path, summary)), _) => (summary.cwd.clone(), Session::Resume(path.to_owned())),
            (None, Some(draft)) => match &draft.path {
                Some(path) if path.exists() => (draft.cwd.clone(), Session::Resume(path.clone())),
                _ => (draft.cwd.clone(), Session::New(id.to_owned())),
            },
            (None, None) => bail!("no chat {id}"),
        };
        if !cwd.is_dir() {
            bail!("this chat's folder, {}, no longer exists", cwd.display());
        }
        let (extensions, mut env) =
            agent_tools::pi_options(&self.0.config.extensions, &self.settings());
        env.push((
            "PIRON_ENGINE_SOCKET".to_owned(),
            self.0
                .config
                .state_dir
                .join("engine.sock")
                .to_string_lossy()
                .into_owned(),
        ));
        let options = Options {
            program: self.0.config.pi.clone(),
            cwd,
            session,
            extensions,
            env,
            no_mcp: false,
        };
        let sources = self.0.catalog.sources()?;
        let (pi, events) = Pi::start(&options)?;
        let pi = Arc::new(pi);
        runtime.add(id, pi.pid())?;
        chat.process = Some(Running {
            pi: pi.clone(),
            sources,
            live: Live::new(),
            pinned_recency: None,
            questions: Vec::new(),
        });
        tokio::spawn(self.clone().watch(id.to_owned(), pi.clone(), events));
        Ok(pi)
    }

    pub(super) fn live_of<T>(
        &self,
        id: &str,
        pi: &Arc<Pi>,
        f: impl FnOnce(&mut Live) -> T,
    ) -> Option<T> {
        let mut state = self.state();
        let running = state.chats.get_mut(id)?.process.as_mut()?;
        Arc::ptr_eq(&running.pi, pi).then(|| f(&mut running.live))
    }

    async fn watch(self, id: String, pi: Arc<Pi>, mut events: mpsc::Receiver<Event>) {
        let idle = self.0.config.idle;
        let mut deadline = Some(Instant::now() + idle);
        loop {
            tokio::select! {
                event = events.recv() => {
                    let Some(event) = event else { break };
                    let lifecycle = matches!(
                        event,
                        Event::AgentStart
                            | Event::AgentSettled { .. }
                            | Event::CompactionStart { .. }
                            | Event::CompactionEnd { .. }
                    );
                    if let Err(e) = self.apply(&id, &pi, event).await {
                        eprintln!("chat {id}: {e:#}");
                    }
                    if lifecycle {
                        deadline = (self.live_of(&id, &pi, |live| live.working()) != Some(true))
                            .then(|| Instant::now() + idle);
                    }
                }
                () = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                    deadline = match self.stop_idle(&id, &pi).await {
                        Ok(true) => None,
                        Ok(false) => Some(Instant::now() + idle),
                        Err(e) => {
                            eprintln!("chat {id}: stopping idle pi: {e:#}");
                            None
                        }
                    };
                }
            }
        }
        match self.detach(&id, &pi) {
            Ok(()) => self.changed(),
            Err(e) => eprintln!("chat {id}: {e:#}"),
        }
    }

    fn set_quota(&self, text: Option<&str>) {
        let Some(text) = text else { return };
        let report: quota::Report = match serde_json::from_str(text) {
            Ok(report) => report,
            Err(e) => {
                eprintln!("reading a quota report: {e:#}");
                return;
            }
        };
        let mut state = self.state();
        if state.quotas.get(&report.provider) == Some(&report.windows) {
            return;
        }
        let provider = report.provider;
        state.quotas.insert(provider.clone(), report.windows);
        state.quota_revision += 1;
        for (id, chat) in &state.chats {
            let matches = state
                .index
                .find(id)
                .and_then(|(_, summary)| summary.model.as_deref())
                .and_then(|model| model.split_once('/'))
                .is_some_and(|(p, _)| p == provider);
            if matches {
                chat.changed();
            }
        }
    }

    async fn apply(&self, id: &str, pi: &Arc<Pi>, event: Event) -> Result<()> {
        if let Event::ExtensionUiRequest {
            method: UiMethod::SetStatus,
            status_key,
            status_text,
            ..
        } = &event
        {
            if status_key.as_deref() == Some(quota::STATUS_KEY) {
                self.set_quota(status_text.as_deref());
            }
            return Ok(());
        }
        let (list_changed, alert, finish, settled) = {
            let mut state = self.state();
            let State {
                index,
                runtime,
                chats,
                ..
            } = &mut *state;
            let Some(chat) = chats.get_mut(id) else {
                return Ok(());
            };
            if !chat
                .process
                .as_ref()
                .is_some_and(|r| Arc::ptr_eq(&r.pi, pi))
            {
                return Ok(());
            }
            let start = match event.input() {
                Some(Input::User(at)) => {
                    chat.sent(at);
                    Some(at)
                }
                Some(Input::Custom {
                    kind: jobs::CUSTOM_TYPE,
                    timestamp,
                }) => Some(timestamp),
                _ => None,
            };
            if let Some(at) = start
                && let Some(run) = chat.run.as_mut().filter(|run| run.key.is_none())
            {
                run.key = Some(at);
                chat.latest_turn = run.key;
                chat.turns_revision += 1;
            }
            let mut finish = false;
            let mut alert = None;
            let mut settled = None;
            let running = chat.process.as_mut().expect("checked above");
            let (view_changed, list_changed) = match event {
                Event::ExtensionUiRequest {
                    id: question,
                    method,
                    title,
                    message,
                    options,
                    prefill,
                    timeout,
                    ..
                } => {
                    let dialog = match method {
                        UiMethod::Select => Dialog::Select,
                        UiMethod::Confirm => Dialog::Confirm,
                        UiMethod::Input => Dialog::Input,
                        UiMethod::Editor => Dialog::Editor,
                        _ => return Ok(()),
                    };
                    if running.questions.is_empty() {
                        alert = Some(AlertKind::Input);
                    }
                    if let Some(timeout) = timeout {
                        let wait = Duration::from_millis(timeout);
                        let expire =
                            self.clone()
                                .expire(id.to_owned(), pi.clone(), question.clone(), wait);
                        tokio::spawn(expire);
                    }
                    running.questions.push(Question {
                        id: question,
                        dialog,
                        title: title.unwrap_or_default(),
                        message,
                        options: options.unwrap_or_default(),
                        prefill,
                    });
                    (true, true)
                }
                Event::SessionInfoChanged { name } => {
                    refresh_session(index, id, chat.draft.as_ref(), &mut chat.named)?;
                    // Extensions can name a draft before pi creates its session file.
                    if index.find(id).is_none() {
                        chat.named = name;
                    }
                    (true, true)
                }
                event => {
                    enum Side {
                        Start,
                        Compaction,
                        Settled(bool),
                        None,
                    }
                    let side = match &event {
                        Event::AgentStart => Side::Start,
                        Event::CompactionStart { .. } | Event::CompactionEnd { .. } => {
                            Side::Compaction
                        }
                        Event::AgentSettled { aborted } => Side::Settled(*aborted),
                        _ => Side::None,
                    };
                    let working = running.live.working();
                    let mut view_changed = running.live.apply(event);
                    let mut list_changed = running.live.working() != working;
                    match side {
                        Side::Start => {
                            if running.pinned_recency.is_none() {
                                running.pinned_recency = index
                                    .find(id)
                                    .map(|(_, summary)| summary.turn_recency())
                                    .or_else(|| chat.draft.as_ref().map(|d| d.created));
                            }
                            runtime.set_running(id, true)?;
                        }
                        Side::Compaction => runtime.set_running(id, running.live.working())?,
                        Side::Settled(aborted) => {
                            running.pinned_recency = None;
                            settled = Some(aborted);
                            if !aborted {
                                let failed = running.live.failure().is_some();
                                if failed
                                    || (chat.waiting.is_empty() && chat.job_results.is_empty())
                                {
                                    alert = Some(if failed {
                                        AlertKind::Failed
                                    } else {
                                        AlertKind::Finished
                                    });
                                }
                            }
                            runtime.set_running(id, false)?;
                            if let Some(run) = chat.run.as_mut() {
                                run.settled = true;
                                finish = true;
                            }
                            refresh_session(index, id, chat.draft.as_ref(), &mut chat.named)?;
                            running.live.clear_messages();
                            list_changed = true;
                            view_changed = true;
                        }
                        Side::None => {}
                    }
                    (view_changed, list_changed)
                }
            };
            if view_changed {
                chat.changed();
            }
            (list_changed, alert, finish, settled)
        };
        if let Some(kind) = alert {
            self.alert(id, kind);
        }
        if finish {
            let (engine, id) = (self.clone(), id.to_owned());
            tokio::spawn(async move {
                let Ok(ops) = engine.ops(&id) else { return };
                let _ops = ops.lock().await;
                engine.finish_run(&id).await;
            });
        }
        if let Some(aborted) = settled {
            self.save_index().await?;
            if !aborted && self.live_of(id, pi, |live| live.failure().is_none()) == Some(true) {
                self.queue_soon(id);
            }
        }
        if list_changed {
            self.changed();
        }
        Ok(())
    }

    async fn stop_idle(&self, id: &str, pi: &Arc<Pi>) -> Result<bool> {
        let Some(ops): Option<OwnedMutexGuard<()>> = self.state().chats.get(id).and_then(|chat| {
            let ops = chat.ops.clone();
            ops.try_lock_owned().ok()
        }) else {
            return Ok(false);
        };
        let working = {
            let state = self.state();
            let running = state.chats.get(id).and_then(|chat| chat.process.as_ref());
            // An open dialog keeps pi too: an extension command waits on it.
            running.is_some_and(|r| r.live.working() || !r.questions.is_empty())
        };
        if working {
            return Ok(false);
        }
        pi.stop(self.0.config.grace).await?;
        // Detached while `ops` is held, so the next command starts a new pi.
        self.detach(id, pi)?;
        drop(ops);
        Ok(true)
    }

    pub(super) fn detach(&self, id: &str, pi: &Arc<Pi>) -> Result<()> {
        let mut state = self.state();
        let State {
            index,
            runtime,
            chats,
            stopping,
            ..
        } = &mut *state;
        runtime.remove(id, pi.pid())?;
        let Some(chat) = chats.get_mut(id) else {
            return Ok(());
        };
        let Some(running) = chat.process.take_if(|r| Arc::ptr_eq(&r.pi, pi)) else {
            return Ok(());
        };
        // A run that didn't settle has no end to diff against.
        chat.run.take_if(|run| !run.settled);
        refresh_session(index, id, chat.draft.as_ref(), &mut chat.named)?;
        if running.live.working() {
            index.set_interrupted(id);
        }
        // Keep interrupted drafts for retry; empty idle drafts have no history to resume.
        let unwritten = |draft: &Draft| draft.path.as_deref().and_then(|p| index.get(p)).is_none();
        let dropped = !running.live.working() && chat.draft.take_if(|d| unwritten(d)).is_some();
        if dropped || running.live.working() || !running.questions.is_empty() {
            chat.changed();
        }
        let interrupted = running.live.working() && !*stopping;
        drop(state);
        if interrupted {
            self.alert(id, AlertKind::Interrupted);
        }
        Ok(())
    }

    /// pi does not report when an extension dialog times out.
    async fn expire(self, id: String, pi: Arc<Pi>, question: String, wait: Duration) {
        tokio::time::sleep(wait).await;
        let removed = {
            let mut state = self.state();
            let running = state
                .chats
                .get_mut(&id)
                .and_then(|chat| chat.process.as_mut());
            let running = running.filter(|r| Arc::ptr_eq(&r.pi, &pi));
            running.is_some_and(|r| {
                let before = r.questions.len();
                r.questions.retain(|q| q.id != question);
                r.questions.len() != before
            })
        };
        if removed {
            self.asked(&id);
        }
    }

    fn asked(&self, id: &str) {
        if let Some(chat) = self.state().chats.get(id) {
            chat.changed();
        }
        self.changed();
    }
}

fn refresh_session(
    index: &mut Index,
    id: &str,
    draft: Option<&Draft>,
    named: &mut Option<String>,
) -> Result<()> {
    if let Some(path) = file_of(index, id, draft)
        && index.refresh_file(&path)?
        && named.is_some()
        && index.get(&path).is_some_and(|s| s.title.is_some())
    {
        *named = None;
    }
    Ok(())
}
