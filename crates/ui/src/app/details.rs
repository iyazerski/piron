use std::time::{Duration, Instant};

use serde_json::json;

use super::{ChatPage, State, Window};
use crate::data::ChatDetails;

const DETAILS_EVERY: Duration = Duration::from_secs(15);

impl State {
    pub fn toggle_details(&mut self) {
        if self.window == Window::Quick {
            if let Some(chat) = self.chat_mut().and_then(ChatPage::existing_mut) {
                chat.details_open = true;
                chat.invalidate_details();
            }
        } else {
            let shown = self.prefs.borrow().show_details;
            self.prefs.borrow_mut().show_details = !shown;
            if !shown && let Some(chat) = self.chat_mut().and_then(ChatPage::existing_mut) {
                chat.invalidate_details();
            }
            self.save_prefs();
            self.api.peer().update(|s, _| {
                s.load_details();
                s.sync_tick();
            });
        }
        self.load_details();
        self.sync_tick();
    }

    pub(super) fn details_visible(&self) -> bool {
        self.chat()
            .and_then(ChatPage::existing)
            .is_some_and(|chat| {
                chat.changes.is_none()
                    && match self.window {
                        Window::Main => self.prefs.borrow().show_details,
                        Window::Quick => chat.details_open,
                    }
            })
    }

    /// Live turn edits need periodic polling; idle chat details refresh from feed events.
    pub(super) fn details_polling(&self) -> bool {
        self.details_visible()
            && self
                .chat()
                .and_then(ChatPage::existing)
                .is_some_and(|chat| chat.chat.as_ref().is_some_and(|c| c.is_working()))
    }

    pub(super) fn load_details(&mut self) {
        if !self.shown || !self.engine_up || !self.details_visible() {
            return;
        }
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let Some(chat) = page.existing_mut() else {
            return;
        };
        let working = chat.chat.as_ref().is_some_and(|c| c.is_working());
        let due = chat.details_dirty
            || chat.details.is_none()
            || (working
                && chat
                    .details_at
                    .is_none_or(|at| at.elapsed() >= DETAILS_EVERY));
        if chat.changes.is_some() || chat.details_loading || !due {
            return;
        }
        chat.details_loading = true;
        chat.details_dirty = false;
        chat.details_req += 1;
        let req = chat.details_req;
        let id = chat.id.clone();
        self.api.call(
            "chat_details",
            json!({"chat": id}),
            move |s, result: Result<ChatDetails, String>, _| {
                if s.existing_at(nav)
                    .is_none_or(|chat| chat.details_req != req)
                {
                    return;
                }
                let next_reset = result.as_ref().ok().and_then(|details| {
                    let now = chrono::Utc::now().timestamp_millis();
                    details
                        .quota
                        .iter()
                        .filter_map(|w| w.resets_at)
                        .filter(|&at| at > now)
                        .min()
                        .map(|at| Duration::from_millis((at - now) as u64 + 1000))
                });
                let timer = next_reset.map(|delay| {
                    s.api.after(delay, move |s| {
                        if let Some(chat) = s.existing_at(nav) {
                            chat.invalidate_details();
                        }
                        s.load_details();
                    })
                });
                let reload = if let Some(chat) = s.existing_at(nav) {
                    chat.details_loading = false;
                    chat.details = Some(result);
                    chat.details_reset = timer;
                    if chat.details_dirty {
                        true
                    } else {
                        chat.details_at = Some(Instant::now());
                        false
                    }
                } else {
                    false
                };
                if reload {
                    s.load_details();
                }
            },
        );
    }
}
