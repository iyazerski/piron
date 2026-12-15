use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Weak;
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;

use super::{Chat, Engine, Inner, State};
use crate::watch::{Changes, Watcher};
use piron_pi::session;

/// Allow file writes and pi's prompt events to arrive in either order.
const REPORT_WAIT: Duration = Duration::from_secs(1);

const SENT_KEPT: usize = 64;

impl Chat {
    pub(super) fn sent(&mut self, message: &Value) {
        let Some(at) = message["timestamp"]
            .as_i64()
            .filter(|_| message["role"] == "user")
        else {
            return;
        };
        if !self.sent.contains(&at) {
            if self.sent.len() == SENT_KEPT {
                self.sent.pop_front();
            }
            self.sent.push_back(at);
        }
    }
}

pub(super) async fn follow(engine: Weak<Inner>, watcher: Watcher) {
    loop {
        let changes = watcher.changes().await;
        let Some(inner) = engine.upgrade() else {
            return;
        };
        let engine = Engine(inner);
        if (changes.rescan
            || changes
                .paths
                .iter()
                .any(|path| engine.0.catalog.watches(path)))
            && let Err(error) = engine.0.catalog.sources()
        {
            eprintln!("following pi's model settings: {error:#}");
        }
        if let Err(e) = tokio::task::spawn_blocking(move || engine.sync(changes)).await {
            eprintln!("following the sessions folder: {e:#}");
        }
    }
}

impl Engine {
    fn sync(&self, changes: Changes) {
        let sessions_dir = &self.0.config.sessions_dir;
        let mut state = self.state();
        let previous: HashMap<PathBuf, (String, Option<i64>)> = if changes.rescan {
            state
                .index
                .iter()
                .map(|(path, summary)| {
                    (path.to_owned(), (summary.id.clone(), summary.last_user_at))
                })
                .collect()
        } else {
            changes
                .paths
                .iter()
                .filter_map(|path| {
                    let summary = state.index.get(path)?;
                    Some((path.clone(), (summary.id.clone(), summary.last_user_at)))
                })
                .collect()
        };
        let changed = if changes.rescan {
            state.index.refresh(sessions_dir).unwrap_or_else(|e| {
                eprintln!("rescanning {}: {e:#}", sessions_dir.display());
                Vec::new()
            })
        } else {
            let paths = changes.paths.into_iter();
            let sessions = paths.filter(|path| session::is_session_file(sessions_dir, path));
            let refreshed = sessions.filter(|path| {
                state.index.refresh_file(path).unwrap_or_else(|e| {
                    eprintln!("reading {}: {e:#}", path.display());
                    false
                })
            });
            refreshed.collect()
        };
        if changed.is_empty() {
            return;
        }
        let mut unreported = Vec::new();
        let State { index, chats, .. } = &mut *state;
        for path in &changed {
            let summary = index.get(path);
            if let Some((id, _)) = previous.get(path)
                && summary.is_none_or(|summary| &summary.id != id)
                && let Some(chat) = chats.get(id)
            {
                chat.changed();
            }
            let Some(summary) = summary else {
                continue;
            };
            let prompt = summary.last_user_at;
            let new_prompt = prompt
                .filter(|at| previous.get(path).and_then(|(_, previous)| *previous) != Some(*at));
            if let Some(chat) = chats.get_mut(&summary.id) {
                if chat.named.is_some()
                    && summary.title.is_some()
                    && index
                        .find(&summary.id)
                        .is_some_and(|(winner, _)| winner == path)
                {
                    chat.named = None;
                }
                if let Some(at) = new_prompt.filter(|at| !chat.sent.contains(at)) {
                    if chat.process.is_some() {
                        unreported.push((summary.id.clone(), at));
                    } else {
                        chat.elsewhere = true;
                    }
                }
                chat.changed();
            } else if new_prompt.is_some() {
                let chat = Chat {
                    elsewhere: true,
                    ..Chat::default()
                };
                chats.insert(summary.id.clone(), chat);
            }
        }
        drop(state);
        self.changed();
        for (id, at) in unreported {
            tokio::spawn(self.clone().unless_reported(id, at));
        }
    }

    /// Stop a stale session writer if pi never acknowledges the prompt found in its file.
    async fn unless_reported(self, id: String, at: i64) {
        tokio::time::sleep(REPORT_WAIT).await;
        let pi = {
            let mut state = self.state();
            let Some(chat) = state
                .chats
                .get_mut(&id)
                .filter(|chat| !chat.sent.contains(&at))
            else {
                return;
            };
            chat.elsewhere = true;
            chat.changed();
            chat.process.as_ref().map(|running| running.pi.clone())
        };
        self.changed();
        let Some(pi) = pi else { return };
        let Ok(ops) = self.ops(&id) else { return };
        let _ops = ops.lock().await;
        if let Err(e) = pi.stop(self.0.config.grace).await {
            eprintln!("chat {id}: stopping pi: {e:#}");
        }
        if let Err(e) = self.detach(&id, &pi) {
            eprintln!("chat {id}: {e:#}");
        }
    }

    pub(super) async fn save_index(&self) -> Result<()> {
        let _saving = self.0.index_save.lock().await;
        let index = self.state().index.clone();
        let path = self.0.config.state_dir.join("index.json");
        tokio::task::spawn_blocking(move || index.save(&path)).await?
    }
}
