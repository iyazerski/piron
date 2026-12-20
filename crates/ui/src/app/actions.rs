use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use piron_prompt::Completion;
use rune::{Spring, Tx};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;
use serde_json::{Value, json};

use super::attach::Attached;
use super::page::{
    ChangeTarget, Changes, Completions, Dictating, DiffPage, FileSearch, SkillList, Voice,
};
use super::review::{self, ReviewComment};
use super::{ChatPage, Page, Pending, QuestionForm, State, Target, Top, attach};
use crate::data::{
    ChatView, ComposerInfo, Diff, Frame, Message, MessageStatus, Part, Role, Skills, ToolOutput,
    ToolState,
};
use crate::dictation::{self, Listening};

const EARLIER: usize = 40;

impl ChatPage {
    pub fn completion(&self) -> Option<(usize, Completion<'_>)> {
        let edit = &self.composer;
        if !edit.focused || edit.anchor != edit.focus || edit.is_composing() {
            return None;
        }
        let (start, kind) = piron_prompt::completion(&edit.text, edit.focus)?;
        if self.completions.dismissed == Some((start, edit.text.as_bytes()[start]))
            || edit
                .pills()
                .any(|(range, _)| range.end > start && range.start < edit.focus)
        {
            return None;
        }
        Some((start, kind))
    }

    fn composer_target(&self) -> Value {
        match &self.target {
            Target::Existing(chat) => json!({ "chat": chat.id }),
            Target::New(d) => json!({ "project": d.project }),
        }
    }
}

pub enum Answer {
    Value(String),
    Confirmed(bool),
}

#[derive(Deserialize)]
struct Sent {
    delivery: String,
    text: String,
}

fn is_read_only_tool(name: &str) -> bool {
    matches!(
        name,
        "read"
            | "grep"
            | "find"
            | "ls"
            | "web_search"
            | "fetch_content"
            | "get_search_content"
            | "source_check"
    )
}

fn finished_mutating_tools(message: &Message) -> usize {
    message
        .parts
        .iter()
        .filter(|part| {
            matches!(
                part,
                Part::Tool { name, state, .. }
                    if *state != ToolState::Running && !is_read_only_tool(name)
            )
        })
        .count()
}

impl State {
    pub(super) fn frame(&mut self, nav: u64, record: Value, tx: &mut Tx) {
        let Some(chat) = self.existing_at(nav) else {
            return;
        };
        if let Some(why) = record.get("error") {
            chat.error = Some(why.as_str().unwrap_or("the chat can't be read").to_owned());
            chat.feed = None;
            return;
        }
        let frame: Frame = match serde_json::from_value(record) {
            Ok(frame) => frame,
            Err(e) => {
                chat.error = Some(format!("unexpected chat frame: {e}"));
                return;
            }
        };
        chat.error = frame.failure;
        let resubscribed = frame.reset && chat.page.is_some();
        let old_page = chat.page.take().unwrap_or_default();
        if !frame.reset
            && frame.messages.iter().any(|m| {
                m.role == Role::Assistant
                    && (m.status == MessageStatus::Streaming || frame.chat.is_working())
            })
        {
            // Don't replay the reply when pi replaces its temporary id on disk.
            if old_page.last().is_some_and(|m| {
                m.role == Role::Assistant && !m.written() && Some(&m.id) != frame.ids.last()
            }) {
                chat.reveal.reset(tx);
                tx.instant();
            } else {
                // Keep entrances and word fades, but don't spring layout on each chunk.
                tx.animated();
                tx.motion(Spring::NONE);
                if let Some(reply) = frame
                    .messages
                    .iter()
                    .find(|m| Some(&m.id) == frame.ids.last())
                {
                    chat.reveal.update(tx, old_page.last(), reply);
                }
            }
        }

        let has_message_updates = !frame.messages.is_empty();
        let old_mutating: FxHashMap<&str, usize> = if frame.messages.is_empty() {
            FxHashMap::default()
        } else {
            old_page
                .iter()
                .map(|old| (old.id.as_str(), finished_mutating_tools(old)))
                .collect()
        };
        let tool_finished = frame.messages.iter().any(|message| {
            let new_done = finished_mutating_tools(message);
            let old_done = old_mutating.get(message.id.as_str()).copied().unwrap_or(0);
            new_done > old_done
        });
        let mut kept: FxHashMap<String, Message> = if frame.reset {
            // Re-subscribing after a window hide/uncover sends `reset: true`; keep earlier loaded
            // pages when the new page still connects to the old one.
            if !chat.before.is_empty() {
                if let Some(split) = frame
                    .ids
                    .first()
                    .and_then(|first| old_page.iter().position(|m| m.id == *first))
                {
                    if split > 0 {
                        let shifted = &old_page[..split];
                        chat.before_changes.extend(
                            chat.turn_changes
                                .iter()
                                .filter(|tc| shifted.iter().any(|m| m.id == tc.after))
                                .cloned(),
                        );
                        chat.before.extend(old_page.into_iter().take(split));
                    }
                } else {
                    chat.before.clear();
                    chat.before_changes.clear();
                }
            }
            FxHashMap::default()
        } else {
            old_page.into_iter().map(|m| (m.id.clone(), m)).collect()
        };
        let mut fresh: FxHashMap<String, Message> = frame
            .messages
            .into_iter()
            .map(|m| (m.id.clone(), m))
            .collect();
        let page: Vec<Message> = frame
            .ids
            .iter()
            .filter_map(|id| fresh.remove(id).or_else(|| kept.remove(id)))
            .collect();
        // A snapshot taken while its tool ran misses the end, often the error or summary.
        let has_running_partials = chat
            .tool_outputs
            .values()
            .any(|output| matches!(output, Some(Ok(output)) if output.running));
        let partials: Vec<_> = if has_running_partials {
            let done_calls: FxHashSet<&str> = page
                .iter()
                .flat_map(|m| &m.parts)
                .filter_map(|part| match part {
                    Part::Tool { id, state, .. } if *state != ToolState::Running => {
                        Some(id.as_str())
                    }
                    _ => None,
                })
                .collect();
            chat.tool_outputs
                .iter_mut()
                .filter(|(call, output)| {
                    matches!(output, Some(Ok(output)) if output.running)
                        && done_calls.contains(call.as_str())
                })
                .filter_map(|(call, output)| match output.take() {
                    Some(Ok(partial)) => Some((call.clone(), partial)),
                    _ => None,
                })
                .collect()
        } else {
            Vec::new()
        };
        chat.page = Some(page);
        if frame.reset
            || !chat.page.as_ref().and_then(|p| p.last()).is_some_and(|m| {
                m.role == Role::Assistant
                    && (m.status == MessageStatus::Streaming || frame.chat.is_working())
            })
        {
            chat.reveal.reset(tx);
        }
        if chat.thumbs.len() > 64 {
            let visible: FxHashSet<&str> = chat
                .before
                .iter()
                .chain(chat.page.iter().flatten())
                .map(|m| m.id.as_str())
                .collect();
            chat.thumbs
                .retain(|(id, _), _| visible.contains(id.as_str()));
        }
        if chat.tool_outputs.len() > 64 {
            let visible: FxHashSet<&str> = chat
                .before
                .iter()
                .chain(chat.page.iter().flatten())
                .flat_map(|m| &m.parts)
                .filter_map(|p| match p {
                    Part::Tool { id, .. } => Some(id.as_str()),
                    _ => None,
                })
                .collect();
            chat.tool_outputs
                .retain(|id, _| visible.contains(id.as_str()));
        }
        chat.confirm_pending(frame.run.as_ref());
        if chat.question.as_ref().map(|q| &q.dialog.id)
            != frame.pending_input.as_ref().map(|d| &d.id)
        {
            chat.question = frame.pending_input.map(QuestionForm::new);
            if chat.question.is_some() {
                tx.scroll_to_bottom("transcript");
            }
        }
        if chat.before.is_empty() {
            chat.older_remaining = frame.older_remaining;
        }
        let turns_changed = chat.turn_changes != frame.turn_changes;
        chat.turn_changes = frame.turn_changes;
        chat.run = frame.run;
        chat.queued = frame.queued;
        for (call, partial) in partials {
            self.fetch_tool_output(nav, call, Some(partial));
        }
        let Some(chat) = self.existing_at(nav) else {
            return;
        };
        let moved = chat
            .chat
            .as_ref()
            .is_some_and(|before| before.cwd != frame.chat.cwd);
        let configured = moved
            || frame.context_window_changed
            || chat.chat.as_ref().is_some_and(|before| {
                before.model != frame.chat.model || before.reasoning != frame.chat.reasoning
            });
        let working = frame.chat.is_working();
        let settled = chat.chat.as_ref().is_some_and(|c| c.is_working()) && !working;
        let quota_changed = chat.quota_revision != frame.quota_revision;
        chat.quota_revision = frame.quota_revision;
        // An idle chat receiving changed messages was updated externally (e.g. terminal pi).
        let external_update = !working && has_message_updates;
        if moved || frame.reset || settled || turns_changed || external_update {
            chat.file_links.borrow_mut().clear();
            chat.file_links_gen = chat.file_links_gen.wrapping_add(1);
        } else if tool_finished {
            let mut links = chat.file_links.borrow_mut();
            let before = links.len();
            links.retain(|_, found| found.is_some());
            if links.len() != before {
                chat.file_links_gen = chat.file_links_gen.wrapping_add(1);
            }
        }
        let seen = self.prefs.borrow_mut().mark_seen(&frame.chat);
        if seen {
            self.save_prefs();
        }
        if let Some(chat) = self.existing_at(nav) {
            let due = configured || settled || resubscribed || (working && chat.info_due());
            if configured
                || settled
                || frame.reset
                || turns_changed
                || quota_changed
                || external_update
            {
                chat.invalidate_details();
            }
            chat.chat = Some(frame.chat);
            self.load_thumbs();
            if due {
                self.load_info();
            }
        }
        if moved {
            self.reload_completions();
        }
        self.load_details();
        self.sync_tick();
    }

    pub fn take_over(&mut self) {
        self.chat_command("take_over_chat", "Couldn't continue here");
    }

    pub fn stop(&mut self) {
        self.chat_command("interrupt_chat", "Couldn't stop");
    }

    fn chat_command(&self, method: &'static str, failed: &'static str) {
        let Some(chat) = self.chat().and_then(ChatPage::existing) else {
            return;
        };
        self.api.call(
            method,
            json!({"chat": chat.id}),
            move |s, result: Result<Value, String>, _| {
                if let Err(error) = result {
                    s.fail(failed, error);
                }
            },
        );
    }

    pub fn open_changes(&mut self, turn: &str) {
        self.load_changes(ChangeTarget::Turn(turn.to_owned()));
    }

    pub fn open_chat_changes(&mut self) {
        self.load_changes(ChangeTarget::Chat);
    }

    pub fn refresh_changes(&mut self) {
        let Some(target) = self
            .chat()
            .and_then(ChatPage::existing)
            .filter(|c| c.changes.is_some() && !c.changes_loading)
            .map(|c| c.changes_of.clone())
        else {
            return;
        };
        self.load_changes(target);
    }

    fn load_changes(&mut self, target: ChangeTarget) {
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let Some(chat) = page.existing_mut() else {
            return;
        };
        let keep_ready =
            chat.changes_of == target && matches!(chat.changes, Some(Changes::Ready(_)));
        if !keep_ready {
            chat.changes = Some(Changes::Loading);
        }
        chat.changes_of = target.clone();
        chat.changes_loading = true;
        chat.changes_req += 1;
        let req = chat.changes_req;
        let (method, args) = match &target {
            ChangeTarget::Turn(turn) => ("turn_changes", json!({"chat": chat.id, "turn": turn})),
            ChangeTarget::Chat => ("chat_changes", json!({"chat": chat.id})),
        };
        self.api
            .call(method, args, move |s, result: Result<Diff, String>, _| {
                let Some(chat) = s.existing_at(nav).filter(|c| {
                    c.changes.is_some() && c.changes_of == target && c.changes_req == req
                }) else {
                    return;
                };
                chat.changes_loading = false;
                if target == ChangeTarget::Chat {
                    chat.invalidate_details();
                }
                chat.changes = Some(match result {
                    Ok(got) => {
                        let mut page = DiffPage::new(&got.patch, got.truncated);
                        if let Some(Changes::Ready(previous)) = &chat.changes {
                            page.show_files = previous.show_files;
                        }
                        Changes::Ready(Box::new(page))
                    }
                    Err(e) => Changes::Failed(e),
                });
                s.sync_diff_annotations();
            });
    }

    pub fn load_earlier(&mut self) {
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let Some(chat) = page.existing_mut().filter(|c| !c.loading_earlier) else {
            return;
        };
        let Some(first) = chat.messages().next().map(|m| m.id.clone()) else {
            return;
        };
        chat.loading_earlier = true;
        let args = json!({"chat": chat.id, "from": first, "earlier": EARLIER, "thinking": true});
        self.api.call(
            "chat_view",
            args,
            move |s, result: Result<ChatView, String>, tx| {
                let Some(chat) = s.existing_at(nav) else {
                    return;
                };
                chat.loading_earlier = false;
                let read = match result {
                    Ok(ChatView { read: Some(read) }) => read,
                    Ok(ChatView { read: None }) => return,
                    Err(e) => return s.fail("Couldn't load earlier messages", e),
                };
                let Some(at) = read.messages.iter().position(|m| m.id == first) else {
                    return;
                };
                let mut earlier = read.messages;
                earlier.truncate(at);
                earlier.append(&mut chat.before);
                chat.before = earlier;
                chat.older_remaining = read.older_remaining;
                let mut earlier_changes = read.turn_changes;
                chat.before_changes
                    .retain(|old| !earlier_changes.iter().any(|new| new.turn == old.turn));
                earlier_changes.append(&mut chat.before_changes);
                chat.before_changes = earlier_changes;
                // Scroll anchoring lets content added at the very top show, and the
                // reader was at the top to press the button: keep their place instead.
                tx.keep_on_screen(format!("m-{first}"));
                s.load_thumbs();
            },
        );
    }

    pub fn toggle_tool_output(&mut self, call: &str) {
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let Some(chat) = page.existing_mut() else {
            return;
        };
        if chat.tool_outputs.remove(call).is_some() {
            return;
        }
        chat.tool_outputs.insert(call.to_owned(), None);
        self.fetch_tool_output(nav, call.to_owned(), None);
    }

    /// `partial` stays shown if the final output isn't readable yet, as before pi saves the result.
    fn fetch_tool_output(&mut self, nav: u64, call: String, partial: Option<ToolOutput>) {
        let Some(chat) = self.existing_at(nav) else {
            return;
        };
        let id = chat.id.clone();
        self.api.call(
            "tool_output",
            json!({"chat": id, "call": call}),
            move |s, result: Result<ToolOutput, String>, _| {
                if let Some(chat) = s.existing_at(nav)
                    && let Some(output) = chat.tool_outputs.get_mut(&call)
                {
                    *output = Some(match (result, partial) {
                        (Err(_), Some(partial)) => Ok(partial),
                        (result, _) => result,
                    });
                }
            },
        );
    }

    pub fn copy_message(&mut self, id: &str, tx: &mut Tx) {
        let Some(chat) = self.chat_mut().and_then(|p| p.existing_mut()) else {
            return;
        };
        let Some(answer) = chat
            .messages()
            .find(|m| m.id == id)
            .and_then(|m| match m.role {
                Role::User => Some(m.text()),
                _ => m.answer(),
            })
        else {
            return;
        };
        self.copy_text(id, &answer, tx);
    }

    pub fn copy_text(&mut self, key: &str, text: &str, tx: &mut Tx) {
        tx.copy(text.to_owned());
        if let Some(chat) = self.chat_mut().and_then(|p| p.existing_mut()) {
            chat.copied = Some((key.to_owned(), Instant::now()));
        }
        self.sync_tick();
    }

    pub fn toggle_code_wrap(&mut self, key: &str) {
        if let Some(chat) = self.chat_mut().and_then(|p| p.existing_mut())
            && !chat.wrapped_code.remove(key)
        {
            chat.wrapped_code.insert(key.to_owned());
        }
    }

    pub fn load_info(&mut self) {
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let args = page.composer_target();
        page.info_req += 1;
        let req = page.info_req;
        let project = match &mut page.target {
            Target::Existing(chat) => {
                chat.info_at = Some(Instant::now());
                None
            }
            Target::New(draft) => Some(draft.project.clone()),
        };
        self.api.call(
            "composer_info",
            args,
            move |s, result: Result<ComposerInfo, String>, _| {
                let Some(page) = s.page_at(nav).filter(|p| p.info_req == req) else {
                    return;
                };
                if let Some(project) = &project
                    && page.draft().is_none_or(|d| &d.project != project)
                {
                    return;
                }
                match result {
                    Ok(info) => {
                        page.info = Some(info);
                        s.load_catalog();
                    }
                    Err(e) => eprintln!("composer_info: {e}"),
                }
            },
        );
    }

    pub fn send(&mut self, tx: &mut Tx) {
        if self.chat().is_some_and(|page| page.queue_edit.is_some()) {
            self.save_queued(tx);
            return;
        }
        let Some(page) = self.chat_mut() else { return };
        let typed = crate::mentions::prompt(&page.composer).trim().to_owned();
        let creating = page.draft().is_some_and(|d| d.creating);
        if typed.is_empty() && page.attached.is_empty() && page.review_comments.is_empty()
            || creating
            || !page.can_send()
        {
            return;
        }
        let (images, thumbs) = match attach::ready(page) {
            Ok(ready) => ready,
            Err(why) => return self.fail(why, ""),
        };
        let nav = page.nav;
        let Target::Existing(chat) = &mut page.target else {
            self.create(typed, images, thumbs);
            return;
        };
        let id = chat.id.clone();
        let comments = std::mem::take(&mut page.review_comments);
        page.comment_draft = None;
        let prompt = review::format_prompt(&comments, &typed);
        let at = chrono::Utc::now().timestamp_millis();
        chat.top = Some(Top::new(at));
        chat.pending.push(Pending {
            text: prompt.clone(),
            images: thumbs,
            at,
        });
        if matches!(page.voice, Voice::Listening(_)) {
            page.voice = Voice::Idle;
        }
        page.composer.clear();
        let attached = std::mem::take(&mut page.attached);
        tx.scroll_to_bottom("transcript");
        self.sync_tick();
        self.send_to_chat(id, Some(nav), prompt, typed, images, attached, comments, at);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "keeps unsent composer text and review comments separate for error recovery"
    )]
    pub(super) fn send_to_chat(
        &mut self,
        id: String,
        nav: Option<u64>,
        prompt: String,
        typed: String,
        images: Option<Value>,
        attached: Vec<Attached>,
        comments: Vec<ReviewComment>,
        at: i64,
    ) {
        let mut args = json!({ "chat": id, "text": prompt });
        if let Some(images) = images {
            args["images"] = images;
        }
        self.api.call(
            "send_message",
            args,
            move |s, result: Result<Sent, String>, _| {
                let Some(page) = nav.and_then(|nav| s.page_at(nav)) else {
                    if let Err(e) = result {
                        s.fail("Not sent", e);
                    }
                    return;
                };
                // A command pi handled itself never shows as a message.
                let gone = result.is_err()
                    || result
                        .as_ref()
                        .is_ok_and(|sent| matches!(sent.delivery.as_str(), "handled" | "queued"));
                if let Some(chat) = page.existing_mut() {
                    if gone && chat.top.as_ref().is_some_and(|top| top.at == at) {
                        chat.top = None;
                    }
                    chat.pending.retain_mut(|p| {
                        if p.at == at && p.text == prompt {
                            if gone {
                                return false;
                            }
                            if let Ok(sent) = &result {
                                p.text.clone_from(&sent.text);
                            }
                        }
                        true
                    });
                    chat.confirm_pending(None);
                }
                let Err(e) = result else { return };
                if page.composer.text.trim().is_empty()
                    && page.attached.is_empty()
                    && page.review_comments.is_empty()
                {
                    page.composer = crate::mentions::composer(typed);
                    page.attached = attached;
                    page.review_comments = comments;
                }
                s.fail("Not sent", e);
            },
        );
    }

    pub fn dictate(&mut self) {
        let Some(page) = self.chat_mut() else { return };
        page.composer.focused = true;
        let nav = page.nav;
        match page.voice {
            Voice::Authorizing | Voice::Transcribing => return,
            Voice::Listening(_) | Voice::Note(_) => return self.stop_dictating(),
            Voice::Idle => page.voice = Voice::Authorizing,
        }
        page.next_dictation += 1;
        let id = page.next_dictation;
        let args = page.composer_target();
        self.api.call(
            "start_dictation",
            args,
            move |s, result: Result<String, String>, _| {
                let pending = s
                    .page_at(nav)
                    .filter(|p| p.next_dictation == id && matches!(p.voice, Voice::Authorizing));
                let session = match result {
                    Ok(session) => session,
                    Err(why) => {
                        if let Some(page) = pending {
                            page.voice = Voice::Note(why);
                        }
                        return;
                    }
                };
                let active = pending.is_some();
                let (send, receive) = tokio::sync::mpsc::channel(128);
                s.api.run(
                    move |client| dictation::upload(client, session, receive),
                    move |s, result, _| {
                        let Some(page) = s.page_at(nav) else { return };
                        if page.next_dictation != id || !page.voice.active() {
                            return;
                        }
                        page.voice = Voice::Idle;
                        match result {
                            Ok(words) if !words.is_empty() => s.add_dictated(nav, &words),
                            Ok(_) => s.notify("No speech detected"),
                            Err(e) => s.fail("Dictation stopped", e),
                        }
                    },
                );
                if !active {
                    return;
                }
                let app = s.api.app().clone();
                dictation::authorize(move |allowed| {
                    app.update(move |s, _| {
                        let Some(page) = s.page_at(nav) else { return };
                        if page.next_dictation != id || !matches!(page.voice, Voice::Authorizing) {
                            return;
                        }
                        if let Err(why) = allowed {
                            return s.fail_dictation(nav, why);
                        }
                        s.listen(nav, id, send);
                    });
                });
            },
        );
    }

    fn fail_dictation(&mut self, nav: u64, why: String) {
        if let Some(page) = self.page_at(nav) {
            page.voice = Voice::Idle;
        }
        self.fail("Can't dictate", why);
    }

    pub(super) fn stop_dictating(&mut self) {
        let Some(page) = self.chat_mut() else { return };
        match page.voice {
            Voice::Authorizing | Voice::Note(_) => page.voice = Voice::Idle,
            Voice::Listening(_) => {
                if let Voice::Listening(d) = std::mem::replace(&mut page.voice, Voice::Transcribing)
                {
                    d.session.stop();
                }
            }
            Voice::Idle | Voice::Transcribing => {}
        }
    }

    fn listen(&mut self, nav: u64, id: u64, frames: tokio::sync::mpsc::Sender<dictation::Frame>) {
        let app = self.api.app().clone();
        let session = Listening::start(frames, move |level| {
            app.update(move |s, _| {
                if let Some(page) = s.page_at(nav)
                    && let Voice::Listening(d) = &mut page.voice
                    && d.id == id
                {
                    d.levels.pop_front();
                    d.levels.push_back(level);
                }
            })
        });
        let session = match session {
            Ok(session) => session,
            Err(why) => return self.fail_dictation(nav, why),
        };
        let limit = self
            .api
            .after(Duration::from_secs(299), move |s| s.stop_dictating());
        if let Some(page) = self.page_at(nav) {
            page.voice = Voice::Listening(Dictating {
                id,
                session,
                started: Instant::now(),
                _limit: limit,
                // Fill the waveform with silence until samples arrive.
                levels: VecDeque::from([0.0; 72]),
            });
        }
    }

    fn add_dictated(&mut self, nav: u64, words: &str) {
        let Some(page) = self.page_at(nav) else {
            return;
        };
        let edit = &mut page.composer;
        let text = dictation::join(&edit.text, words);
        let end = edit.text.trim_end().len();
        edit.set_selection(end, edit.text.len());
        edit.insert(&text[end..]);
        page.composer.focused = true;
    }

    pub fn respond(&mut self, answer: Answer) {
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let Some(chat) = page.existing_mut() else {
            return;
        };
        let Some(form) = chat.question.as_mut().filter(|q| !q.sending) else {
            return;
        };
        form.sending = true;
        let id = form.dialog.id.clone();
        let args = match answer {
            Answer::Value(value) => json!({ "chat": chat.id, "id": id, "value": value }),
            Answer::Confirmed(yes) => json!({ "chat": chat.id, "id": id, "confirmed": yes }),
        };
        self.api.call(
            "respond_to_input",
            args,
            move |s, result: Result<Value, String>, _| {
                if let Err(e) = result {
                    if let Some(q) = s.existing_at(nav).and_then(|c| c.question.as_mut())
                        && q.dialog.id == id
                    {
                        q.sending = false;
                    }
                    s.fail("Not sent", e);
                }
            },
        );
    }

    pub fn respond_typed(&mut self) {
        let typed = self
            .chat()
            .and_then(ChatPage::existing)
            .and_then(|c| c.question.as_ref())
            .map(|q| q.field.text.clone());
        if let Some(typed) = typed {
            self.respond(Answer::Value(typed));
        }
    }

    pub fn open_link(&mut self, url: &str, tx: &mut Tx) {
        if let Some(name) = url.strip_prefix("skill:") {
            self.open_skill(name);
        } else if url.starts_with('/') {
            self.open_path(url, tx);
        } else if let Ok(file) = url::Url::parse(url)
            && file.scheme() == "file"
        {
            // On Windows, to_file_path also accepts remote shares.
            if !file.has_host()
                && let Ok(path) = file.to_file_path()
            {
                self.open_path(path, tx);
            } else {
                self.fail("Couldn't open the file", "Expected a local file path");
            }
        } else if let Err(e) = tx.open_url(url) {
            self.fail("Couldn't open the link", e.to_string());
        }
    }

    fn open_skill(&mut self, name: &str) {
        let Some(chat) = self.chat().and_then(ChatPage::existing) else {
            return;
        };
        let name = name.to_owned();
        self.api.call(
            "list_skills",
            json!({"chat": chat.id}),
            move |s, result: Result<Skills, String>, tx| match result.and_then(|got| {
                got.skills
                    .into_iter()
                    .find(|skill| skill.name == name)
                    .ok_or_else(|| format!("Skill ${name} isn't available in this chat"))
            }) {
                Ok(skill) => s.open_path(&skill.path, tx),
                Err(error) => s.fail("Couldn't open the skill", error),
            },
        );
    }

    pub fn open_chat_file(&mut self, path: &str, tx: &mut Tx) {
        let Some(chat) = self
            .chat()
            .and_then(ChatPage::existing)
            .and_then(|c| c.chat.as_ref())
        else {
            return;
        };
        let path = crate::paths::expand_home(&chat.cwd).join(crate::paths::expand_home(path));
        self.open_path(path, tx);
    }

    pub fn open_path(&mut self, path: impl AsRef<Path>, tx: &mut Tx) {
        #[cfg(windows)]
        if path.as_ref().to_string_lossy().starts_with('/') {
            self.fail(
                "Couldn't open the file",
                "Piron can't open files inside WSL yet",
            );
            return;
        }
        if let Err(e) = tx.open_path(path) {
            self.fail("Couldn't open the file", e.to_string());
        }
    }

    pub fn update_completions(&mut self) {
        let Page::Chat(page) = &mut self.page else {
            return;
        };
        if let Some((at, trigger)) = page.completions.dismissed
            && page.composer.text.as_bytes().get(at) != Some(&trigger)
        {
            page.completions.dismissed = None;
        }
        let query: Arc<str> = match page.completion() {
            Some((_, Completion::File(q))) => {
                if page
                    .completions
                    .files
                    .as_ref()
                    .is_some_and(|search| &*search.query == q)
                {
                    return;
                }
                q.into()
            }
            other => {
                let skills = matches!(other, Some((_, Completion::Skill(_))));
                if page.completions.files.take().is_some() {
                    page.completions.active = 0;
                }
                if skills {
                    self.load_skills();
                }
                return;
            }
        };
        let nav = page.nav;
        let request = Arc::clone(&query);
        let timer = self.api.after(Duration::from_millis(80), move |s| {
            if let Some(files) = s.page_at(nav).and_then(|p| p.completions.files.as_mut())
                && Arc::ptr_eq(&files.query, &request)
            {
                files.timer = None;
                s.search_files();
            }
        });
        page.completions.active = 0;
        page.completions.files = Some(FileSearch {
            query,
            result: None,
            timer: Some(timer),
        });
    }

    // Never overlap scans. If typing outruns Git, skip straight to the latest query.
    fn search_files(&mut self) {
        let Some(page) = self.chat_mut() else { return };
        let Some(files) = &page.completions.files else {
            return;
        };
        if page.searching_files || files.timer.is_some() || files.result.is_some() {
            return;
        }
        let request = Arc::clone(&files.query);
        let nav = page.nav;
        let mut args = page.composer_target();
        args["query"] = json!(&*request);
        page.searching_files = true;
        self.api.call("search_files", args, move |s, result, _| {
            let Some(page) = s.page_at(nav) else { return };
            page.searching_files = false;
            if let Some(files) = page.completions.files.as_mut()
                && Arc::ptr_eq(&files.query, &request)
            {
                files.result = Some(result);
            } else {
                s.search_files();
            }
        });
    }

    fn load_skills(&mut self) {
        let Some(page) = self.chat_mut() else { return };
        let args = page.composer_target();
        let key = args.to_string();
        if page.completions.skill_key == key {
            return;
        }
        page.completions.skill_key.clone_from(&key);
        page.completions.skills = SkillList::Loading;
        let nav = page.nav;
        self.api.call(
            "list_skills",
            args,
            move |s, result: Result<Skills, String>, _| {
                let Some(menu) = s
                    .page_at(nav)
                    .map(|p| &mut p.completions)
                    .filter(|m| m.skill_key == key)
                else {
                    return;
                };
                menu.skills = match result {
                    Ok(got) => SkillList::Ready(got.skills),
                    Err(e) => {
                        menu.skill_key.clear();
                        SkillList::Failed(e)
                    }
                };
            },
        );
    }

    pub(super) fn reload_completions(&mut self) {
        if let Some(page) = self.chat_mut() {
            page.completions = Completions::default();
        }
        self.load_skills();
        self.update_completions();
    }
}
