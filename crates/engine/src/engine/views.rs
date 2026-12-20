use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};

use super::{Chat, Engine, Question, Queued, State, cwd_of, file_of, known};
use crate::quota;
use piron_git::turns::{self, Counts, Diff};
use piron_pi::live::{self, Live};
use piron_pi::session::{Outcome, Summary};
use piron_pi::transcript::{self, Page, ToolOutput, Window};
use piron_pi::{Image, Spent};

#[derive(Debug, Clone, PartialEq)]
pub struct ChatInfo {
    pub id: String,
    pub cwd: PathBuf,
    pub created: DateTime<Utc>,
    pub summary: Option<Summary>,
    pub title: Option<String>,
    pub status: Status,
    pub elsewhere: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub chat: ChatInfo,
    pub page: Page,
    pub revision: u64,
    pub latest_turn: Option<i64>,
    /// Changes on run boundaries and saved diffs, not streamed text.
    pub turns_revision: u64,
    pub question: Option<Question>,
    pub run: Option<live::Run>,
    pub failure: Option<String>,
    pub queued: Vec<Queued>,
    pub quota_revision: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Idle,
    Working,
    AwaitingInput,
    Failed,
    Interrupted,
}

impl Engine {
    pub fn chat(&self, id: &str) -> Option<ChatInfo> {
        let state = self.state();
        if let Some((_, summary)) = state.index.find(id) {
            return Some(info(&state, summary));
        }
        state
            .chats
            .get(id)
            .and_then(|chat| draft_info(&state, id, chat))
    }

    pub fn chats(&self) -> Vec<ChatInfo> {
        self.chats_top(usize::MAX).1
    }

    pub fn chats_top(&self, limit: usize) -> (usize, Vec<ChatInfo>) {
        enum Entry<'a> {
            Indexed(&'a Summary),
            Draft(&'a str, &'a Chat),
        }
        let state = self.state();
        let mut entries: Vec<_> = state
            .index
            .chats()
            .map(|(_, summary)| {
                let at = state
                    .chats
                    .get(&summary.id)
                    .and_then(|chat| chat.process.as_ref()?.pinned_recency)
                    .unwrap_or_else(|| summary.turn_recency());
                ((at, summary.id.as_str()), Entry::Indexed(summary))
            })
            .collect();
        entries.extend(state.chats.iter().filter_map(|(id, chat)| {
            let draft = chat.draft.as_ref()?;
            let written = draft.path.as_deref().and_then(|path| state.index.get(path));
            written
                .is_none()
                .then_some(((draft.created, id.as_str()), Entry::Draft(id, chat)))
        }));
        let total = entries.len();
        if limit == 0 || total == 0 {
            return (total, Vec::new());
        }
        if limit < total {
            entries.select_nth_unstable_by(limit, |a, b| b.0.cmp(&a.0));
            entries.truncate(limit);
        }
        entries.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        let chats = entries
            .into_iter()
            .filter_map(|(_, entry)| match entry {
                Entry::Indexed(summary) => Some(info(&state, summary)),
                Entry::Draft(id, chat) => draft_info(&state, id, chat),
            })
            .collect();
        (total, chats)
    }

    pub fn projects(&self) -> Vec<PathBuf> {
        let state = self.state();
        let mut seen: rustc_hash::FxHashSet<&Path> = rustc_hash::FxHashSet::default();
        for (_, summary) in state.index.chats() {
            if self.0.config.is_project(&summary.cwd) {
                seen.insert(&summary.cwd);
            }
        }
        for chat in state.chats.values() {
            if let Some(draft) = &chat.draft
                && draft
                    .path
                    .as_deref()
                    .and_then(|path| state.index.get(path))
                    .is_none()
                && self.0.config.is_project(&draft.cwd)
            {
                seen.insert(&draft.cwd);
            }
        }
        let mut folders: Vec<PathBuf> = seen.into_iter().map(Path::to_path_buf).collect();
        folders.sort();
        folders
    }

    pub async fn tool_output(&self, id: &str, call: &str) -> Result<ToolOutput> {
        let path = {
            let state = self.state();
            let chat = state.chats.get(id);
            let running = chat.and_then(|chat| chat.process.as_ref());
            if let Some(tool) = running.and_then(|r| r.live.tool_output(call)) {
                return Ok(tool);
            }
            file_of(&state.index, id, chat.and_then(|chat| chat.draft.as_ref()))
        };
        let path = path.with_context(|| format!("no chat {id}"))?;
        let transcripts = self.0.transcripts.clone();
        let call_id = call.to_owned();
        let found = tokio::task::spawn_blocking(move || {
            transcripts
                .lock()
                .expect("lock poisoned")
                .tool(&path, &call_id)
        })
        .await??;
        found.with_context(|| format!("no tool call {call} in chat {id}"))
    }

    pub async fn image(&self, id: &str, message: &str, index: usize) -> Result<Image> {
        let path = {
            let state = self.state();
            let draft = state.chats.get(id).and_then(|chat| chat.draft.as_ref());
            file_of(&state.index, id, draft)
        };
        let path = path.with_context(|| format!("no chat {id}"))?;
        let transcripts = self.0.transcripts.clone();
        let entry = message.to_owned();
        let found = tokio::task::spawn_blocking(move || {
            transcripts
                .lock()
                .expect("lock poisoned")
                .image(&path, &entry, index)
        })
        .await??;
        found.with_context(|| format!("no image {index} in message {message}"))
    }

    pub async fn view(&self, id: &str, window: Window) -> Result<View> {
        let (
            chat,
            path,
            tail,
            revision,
            question,
            run,
            failure,
            queued,
            latest_turn,
            turns_revision,
            quota_revision,
        ) = {
            let state = self.state();
            let chat = state.chats.get(id);
            let info = match state.index.find(id) {
                Some((_, summary)) => info(&state, summary),
                None => chat
                    .and_then(|chat| draft_info(&state, id, chat))
                    .with_context(|| format!("no chat {id}"))?,
            };
            let path = chat.map_or_else(
                || file_of(&state.index, id, None),
                |chat| file_of(&state.index, id, chat.draft.as_ref()),
            );
            let running = chat.and_then(|chat| chat.process.as_ref());
            let question = running.and_then(|r| r.questions.first().cloned());
            let live = running.map(|r| &r.live);
            // Let the transcript reader work without holding the engine lock.
            let tail = live.map(Live::tail).cloned().unwrap_or_default();
            let run = live.and_then(Live::run);
            let failure = live.and_then(Live::failure).map(str::to_owned);
            let revision = chat.map_or(0, |chat| *chat.changes.borrow());
            let queued = Self::queued(chat);
            (
                info,
                path,
                tail,
                revision,
                question,
                run,
                failure,
                queued,
                chat.and_then(|c| c.latest_turn),
                chat.map_or(0, |c| c.turns_revision),
                state.quota_revision,
            )
        };
        let transcripts = self.0.transcripts.clone();
        let page = tokio::task::spawn_blocking(move || {
            let mut transcripts = transcripts.lock().expect("lock poisoned");
            transcripts.page(path.as_deref().filter(|p| p.exists()), &tail, &window)
        })
        .await??;
        Ok(View {
            chat,
            page,
            revision,
            latest_turn,
            turns_revision,
            question,
            run,
            failure,
            queued,
            quota_revision,
        })
    }

    pub async fn details(
        &self,
        id: &str,
    ) -> Result<(transcript::Details, Spent, Vec<quota::Window>)> {
        let (path, spent, quota) = {
            let state = self.state();
            known(&state, id)?;
            let summary = state.index.find(id).map(|(_, summary)| summary);
            (
                file_of(
                    &state.index,
                    id,
                    state.chats.get(id).and_then(|chat| chat.draft.as_ref()),
                ),
                summary.map_or_else(Spent::default, |summary| summary.spent),
                quota_of(&state, summary),
            )
        };
        let transcripts = self.0.transcripts.clone();
        let mut details =
            tokio::task::spawn_blocking(move || match path.filter(|path| path.exists()) {
                Some(path) => transcripts.lock().expect("lock poisoned").details(&path),
                None => Ok(transcript::Details::default()),
            })
            .await??;
        self.0.pull_requests.fill(&mut details.pull_requests).await;
        Ok((details, spent, quota))
    }

    fn live_run(&self, id: &str) -> Result<Option<turns::Live>> {
        let state = self.state();
        known(&state, id)?;
        Ok(state
            .chats
            .get(id)
            .and_then(|chat| chat.run.as_ref())
            .map(|run| turns::Live {
                before: run.before.clone(),
                key: run.key,
            }))
    }

    pub async fn chat_changes(&self, id: &str) -> Result<Diff> {
        let live = self.live_run(id)?;
        self.0.turns.chat(id, live.as_ref()).await
    }

    pub async fn chat_counts(&self, id: &str) -> Result<Counts> {
        let live = self.live_run(id)?;
        self.0.turns.chat_counts(id, live.as_ref()).await
    }

    pub async fn run_counts(&self, id: &str) -> Result<BTreeMap<i64, Counts>> {
        let (turns, id) = (self.0.turns.clone(), id.to_owned());
        tokio::task::spawn_blocking(move || turns.counts(&id)).await?
    }

    pub async fn run_changes(&self, id: &str, key: i64) -> Result<Option<Diff>> {
        self.0.turns.load(id, key).await
    }

    pub async fn undo_changes(&self, id: &str, key: Option<i64>) -> Result<usize> {
        let ops = self.ops(id)?;
        let _ops = ops.lock().await;
        let cwd = {
            let state = self.state();
            let chat = state.chats.get(id);
            if chat
                .and_then(|chat| chat.process.as_ref())
                .is_some_and(|r| r.live.working())
            {
                bail!("stop the chat before undoing its changes");
            }
            known(&state, id)?;
            cwd_of(&state, id).context("this chat has no project folder")?
        };
        self.finish_run(id).await;
        let files = self.0.turns.undo(id, &cwd, key).await?;
        if let Some(chat) = self.state().chats.get_mut(id) {
            chat.changed();
        }
        self.changed();
        Ok(files)
    }
}

fn quota_of(state: &State, summary: Option<&Summary>) -> Vec<quota::Window> {
    let provider = summary
        .and_then(|summary| summary.model.as_deref())
        .and_then(|model| model.split_once('/'))
        .map(|(provider, _)| provider);
    provider
        .and_then(|provider| state.quotas.get(provider))
        .map_or_else(Vec::new, |windows| {
            quota::current(windows, Utc::now().timestamp_millis())
        })
}

fn info(state: &State, summary: &Summary) -> ChatInfo {
    let chat = state.chats.get(&summary.id);
    ChatInfo {
        id: summary.id.clone(),
        cwd: summary.cwd.clone(),
        created: summary.created,
        status: status(chat, Some(summary), state.index.is_interrupted(&summary.id)),
        title: chat
            .and_then(|chat| chat.named.clone())
            .or_else(|| summary.title.clone()),
        summary: Some(summary.clone()),
        elsewhere: chat.is_some_and(|chat| chat.elsewhere),
    }
}

fn draft_info(state: &State, id: &str, chat: &Chat) -> Option<ChatInfo> {
    let draft = chat.draft.as_ref()?;
    let written = draft.path.as_deref().and_then(|path| state.index.get(path));
    written.is_none().then(|| ChatInfo {
        id: id.to_owned(),
        cwd: draft.cwd.clone(),
        created: draft.created,
        summary: None,
        title: chat.named.clone(),
        status: status(Some(chat), None, false),
        elsewhere: chat.elsewhere,
    })
}

fn status(chat: Option<&Chat>, summary: Option<&Summary>, interrupted: bool) -> Status {
    if let Some(running) = chat.and_then(|chat| chat.process.as_ref()) {
        let live = &running.live;
        if !running.questions.is_empty() {
            return Status::AwaitingInput;
        }
        if live.working() {
            return Status::Working;
        }
        if live.failure().is_some() {
            return Status::Failed;
        }
    }
    if interrupted {
        return Status::Interrupted;
    }
    match summary.and_then(|summary| summary.outcome) {
        Some(Outcome::Failed) => Status::Failed,
        _ => Status::Idle,
    }
}
