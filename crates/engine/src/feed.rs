use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use rustc_hash::FxHashMap;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;

use crate::engine::{Engine, Queued, Status};
use crate::tools::{pending_input, strip_thinking, summary, turn_changes_of};
use piron_pi::live::Run;
use piron_pi::transcript::{LATEST, Message, Window};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subscription: Option<Value>,
    pub reset: bool,
    pub chat: Value,
    pub run: Option<Run>,
    pub failure: Option<String>,
    pub queued: Vec<Queued>,
    pub pending_input: Option<Value>,
    pub turn_changes: Vec<Value>,
    pub quota_revision: u64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub context_window_changed: bool,
    pub total: usize,
    pub older_remaining: usize,
    pub ids: Vec<String>,
    pub messages: Vec<Arc<Message>>,
}

pub(crate) struct Subscription {
    changes: watch::Receiver<u64>,
    feed: Feed,
}

impl Subscription {
    pub fn new(engine: Engine, chat: String, thinking: bool) -> Result<Self> {
        let changes = engine.subscribe_chat(&chat)?;
        Ok(Self {
            changes,
            feed: Feed::new(engine, chat, thinking),
        })
    }

    pub async fn follow(
        self,
        every: Duration,
        mut send: impl AsyncFnMut(Result<Frame, String>) -> bool,
    ) {
        let Self {
            mut changes,
            mut feed,
        } = self;
        loop {
            changes.mark_unchanged();
            let frame = match feed.next_frame().await {
                Ok(frame) => frame,
                Err(e) => {
                    send(Err(format!("{e:#}"))).await;
                    return;
                }
            };
            if !send(Ok(frame)).await {
                return;
            }
            tokio::time::sleep(every).await;
            if changes.changed().await.is_err() {
                return;
            }
        }
    }
}

pub struct Feed {
    engine: Engine,
    chat: String,
    thinking: bool,
    first: bool,
    context_window_limit: Option<u64>,
    /// Anchor on a persisted message so new messages do not evict the visible page.
    anchor: Option<String>,
    sent: FxHashMap<String, Arc<Message>>,
    changes: Option<(Vec<String>, Status, u64, Vec<Value>)>,
}

impl Feed {
    pub fn new(engine: Engine, chat: String, thinking: bool) -> Self {
        Self {
            context_window_limit: engine.context_window_limit(),
            engine,
            chat,
            thinking,
            first: true,
            anchor: None,
            sent: FxHashMap::default(),
            changes: None,
        }
    }

    /// Send ordered `ids` with changed messages only; `reset` discards the client's old page.
    pub async fn next_frame(&mut self) -> Result<Frame> {
        let window = self
            .anchor
            .clone()
            .map_or(Window::Latest(LATEST), |id| Window::From { id, earlier: 0 });
        let mut view = self.engine.view(&self.chat, window).await?;
        let mut reset = std::mem::take(&mut self.first);
        if let Some(anchor) = &self.anchor
            && view.page.messages.first().map(|m| &m.id) != Some(anchor)
        {
            view = self.engine.view(&self.chat, Window::Latest(LATEST)).await?;
            reset = true;
        }
        if reset {
            self.sent.clear();
        }
        let older = view.page.older();
        let total = view.page.total;
        let mut messages = std::mem::take(&mut view.page.messages);
        if !self.thinking {
            strip_thinking(&mut messages);
        }
        self.anchor = messages
            .first()
            .filter(|m| m.written())
            .map(|m| m.id.clone());
        let ids: Vec<String> = messages.iter().map(|m| m.id.clone()).collect();
        let changed: Vec<Arc<Message>> = messages
            .iter()
            .filter(|m| {
                self.sent
                    .get(&m.id)
                    .is_none_or(|prev| !Arc::ptr_eq(prev, m) && prev != *m)
            })
            .cloned()
            .collect();
        let turn_changes = self
            .turn_changes(
                &messages,
                &ids,
                view.chat.status,
                view.latest_turn,
                view.turns_revision,
            )
            .await;
        let limit = self.engine.context_window_limit();
        let frame = Frame {
            event: None,
            chat_id: None,
            subscription: None,
            reset,
            chat: summary(&view.chat, self.engine.config()),
            run: view.run,
            failure: view.failure,
            queued: view.queued,
            pending_input: view.question.as_ref().map(pending_input),
            turn_changes,
            quota_revision: view.quota_revision,
            context_window_changed: self.context_window_limit != limit,
            total,
            older_remaining: older,
            ids,
            messages: changed,
        };
        self.context_window_limit = limit;
        self.sent.clear();
        self.sent.reserve(messages.len());
        for m in messages {
            self.sent.insert(m.id.clone(), m);
        }
        Ok(frame)
    }

    pub async fn frame(&mut self) -> Result<Value> {
        Ok(serde_json::to_value(self.next_frame().await?)?)
    }

    async fn turn_changes(
        &mut self,
        messages: &[Arc<Message>],
        ids: &[String],
        status: Status,
        latest_turn: Option<i64>,
        revision: u64,
    ) -> Vec<Value> {
        if let Some((for_ids, for_status, for_revision, changes)) = &self.changes
            && for_ids == ids
            && *for_status == status
            && *for_revision == revision
        {
            return changes.clone();
        }
        let changes = match self.engine.run_counts(&self.chat).await {
            Ok(runs) => turn_changes_of(messages, &runs, latest_turn),
            Err(e) => {
                eprintln!("reading chat {}'s run changes: {e:#}", self.chat);
                Vec::new()
            }
        };
        self.changes = Some((ids.to_vec(), status, revision, changes.clone()));
        changes
    }
}
