use std::collections::VecDeque;
use std::time::Instant;

use rune::{TextEdit, Tx};
use rune_kit::diff::{self, DiffState};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;
use serde_json::{Value, json};

use super::attach::Attached;
use super::page::{ChangeTarget, Changes, Dictating, LEVELS_KEPT, SkillList, SkillMenu, Voice};
use super::{ChatPage, Pending, QuestionForm, State, Target, Top, attach};
use crate::data::{
    ChatView, ComposerInfo, Diff, Frame, Message, MessageStatus, Part, Polished, Skills,
    ToolOutput, ToolState,
};
use crate::dictation::{self, Heard, Listening};

const EARLIER: usize = 40;

enum ChatAction {
    Stop,
    Respond(Answer),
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
        // Springs would relayout each streaming update at the display refresh rate.
        if !frame.reset
            && frame
                .messages
                .iter()
                .any(|m| m.status == MessageStatus::Streaming)
        {
            tx.instant();
        }
        let old_page = chat.page.take().unwrap_or_default();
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
            let due = configured || settled || (working && chat.info_due());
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
            self.reload_skills();
        }
        self.load_details();
        self.sync_tick();
    }

    pub fn take_over(&mut self) {
        let Some(chat) = self.chat().and_then(|page| page.existing()) else {
            return;
        };
        self.api.call(
            "take_over_chat",
            json!({"chat": chat.id}),
            |s, result: Result<Value, String>, _| {
                if let Err(error) = result {
                    s.fail("Couldn't continue here", error);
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
            chat.changes_of == target && matches!(chat.changes, Some(Changes::Ready { .. }));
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
                        let mut diff = Box::new(DiffState::new(diff::parse(&got.patch)));
                        diff.set_wrap(true);
                        Changes::Ready {
                            diff,
                            truncated: got.truncated,
                        }
                    }
                    Err(e) => Changes::Failed(e),
                });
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
                crate::data::Role::User => Some(m.text()),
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
        let (args, project) = match &mut page.target {
            Target::Existing(chat) => {
                chat.info_at = Some(Instant::now());
                (json!({ "chat": chat.id }), None)
            }
            Target::New(draft) => (
                draft
                    .project
                    .as_ref()
                    .map_or_else(|| json!({}), |p| json!({ "project": p })),
                Some(draft.project.clone()),
            ),
        };
        self.api.call(
            "composer_info",
            args,
            move |s, result: Result<ComposerInfo, String>, _| {
                let Some(page) = s.page_at(nav) else { return };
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
        let typed = page.composer.text.trim().to_owned();
        let creating = page.draft().is_some_and(|d| d.creating);
        if typed.is_empty() && page.attached.is_empty() || creating || !page.can_send() {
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
        let at = chrono::Utc::now().timestamp_millis();
        chat.top = Some(Top::new(at));
        chat.pending.push(Pending {
            text: typed.clone(),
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
        self.send_to_chat(id, Some(nav), typed, images, attached, at);
    }

    pub(super) fn send_to_chat(
        &mut self,
        id: String,
        nav: Option<u64>,
        typed: String,
        images: Option<Value>,
        attached: Vec<Attached>,
        at: i64,
    ) {
        let mut args = json!({ "chat": id, "text": typed });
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
                        if p.text == typed {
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
                if page.composer.text.trim().is_empty() && page.attached.is_empty() {
                    page.composer = TextEdit::new(typed);
                    page.composer.set_caret(page.composer.text.len());
                    page.attached = attached;
                }
                s.fail("Not sent", e);
            },
        );
    }

    fn chat_action(&mut self, action: ChatAction) {
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let Some(chat) = page.existing() else { return };
        let (tool, failed) = match &action {
            ChatAction::Stop => ("interrupt_chat", "Couldn't stop"),
            ChatAction::Respond(_) => ("respond_to_input", "Not sent"),
        };
        let args = match action {
            ChatAction::Stop => json!({ "chat": chat.id }),
            ChatAction::Respond(answer) => {
                let id = chat.question.as_ref().map(|q| q.dialog.id.as_str());
                match answer {
                    Answer::Value(value) => json!({ "chat": chat.id, "id": id, "value": value }),
                    Answer::Confirmed(yes) => {
                        json!({ "chat": chat.id, "id": id, "confirmed": yes })
                    }
                }
            }
        };
        self.api.call(
            tool,
            args,
            move |s, result: Result<Value, String>, _| match result {
                Ok(_) => {}
                Err(e) => {
                    if let Some(q) = s.existing_at(nav).and_then(|c| c.question.as_mut()) {
                        q.sending = false;
                    }
                    s.fail(failed, e);
                }
            },
        );
    }

    pub fn stop(&mut self) {
        self.chat_action(ChatAction::Stop);
    }

    pub fn dictate(&mut self) {
        let Some(page) = self.chat_mut() else { return };
        page.composer.focused = true;
        match page.voice {
            Voice::Authorizing | Voice::Polishing => return,
            Voice::Listening(_) => return self.stop_dictating(),
            Voice::Idle => page.voice = Voice::Authorizing,
        }
        let nav = page.nav;
        let app = self.api.app().clone();
        dictation::authorize(move |allowed| {
            app.update(move |s, _| match allowed {
                Ok(()) => s.listen(nav),
                Err(why) => {
                    if let Some(page) = s.page_at(nav) {
                        page.voice = Voice::Idle;
                    }
                    s.fail("Can't dictate", why);
                }
            });
        });
    }

    pub fn stop_dictating(&mut self) {
        if let Some(d) = self.chat_mut().and_then(|p| p.voice.listening()) {
            d.session.stop();
        }
    }

    fn listen(&mut self, nav: u64) {
        let app = self.api.app().clone();
        let Some(page) = self.page_at(nav) else {
            return;
        };
        if !matches!(page.voice, Voice::Authorizing) {
            return;
        }
        let id = page.next_dictation;
        page.next_dictation += 1;
        let heard = move |heard: Heard| app.update(move |s, _| s.heard(nav, id, heard));
        match Listening::start(heard) {
            Ok(session) => {
                page.voice = Voice::Listening(Dictating {
                    id,
                    session,
                    started: Instant::now(),
                    heard: String::new(),
                    levels: VecDeque::new(),
                });
            }
            Err(why) => {
                page.voice = Voice::Idle;
                self.fail("Couldn't start dictation", why);
            }
        }
    }

    fn heard(&mut self, nav: u64, id: u64, heard: Heard) {
        let Some(page) = self.page_at(nav) else {
            return;
        };
        let Voice::Listening(d) = &mut page.voice else {
            return;
        };
        if d.id != id {
            return;
        }
        match heard {
            Heard::Words(words) => d.heard = words,
            Heard::Level(level) => {
                if d.levels.len() == LEVELS_KEPT {
                    d.levels.pop_front();
                }
                d.levels.push_back(level);
            }
            Heard::Done => {
                let Voice::Listening(d) = std::mem::replace(&mut page.voice, Voice::Idle) else {
                    return;
                };
                if !d.heard.trim().is_empty() {
                    self.polish(nav, d.heard);
                }
            }
            Heard::Failed(why) => {
                let Voice::Listening(d) = std::mem::replace(&mut page.voice, Voice::Idle) else {
                    return;
                };
                if !d.heard.trim().is_empty() {
                    self.add_dictated(nav, &d.heard);
                }
                self.fail("Dictation stopped", why);
            }
        }
    }

    fn polish(&mut self, nav: u64, heard: String) {
        let Some(page) = self.page_at(nav) else {
            return;
        };
        page.voice = Voice::Polishing;
        self.api.call(
            "polish_dictation",
            json!({ "text": heard }),
            move |s, result: Result<Polished, String>, _| {
                let words = match result {
                    Ok(polished) => polished.text,
                    Err(e) => {
                        s.fail(
                            "Couldn't clean up dictation",
                            format!("{e}. The words are as heard."),
                        );
                        heard
                    }
                };
                if let Some(page) = s.page_at(nav) {
                    page.voice = Voice::Idle;
                }
                s.add_dictated(nav, &words);
            },
        );
    }

    fn add_dictated(&mut self, nav: u64, words: &str) {
        let Some(page) = self.page_at(nav) else {
            return;
        };
        let text = dictation::join(&page.composer.text, words);
        page.composer.replace_text(text);
        page.composer.focused = true;
    }

    pub fn respond(&mut self, answer: Answer) {
        let Some(form) = self
            .chat_mut()
            .and_then(ChatPage::existing_mut)
            .and_then(|c| c.question.as_mut())
            .filter(|q| !q.sending)
        else {
            return;
        };
        form.sending = true;
        self.chat_action(ChatAction::Respond(answer));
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
        } else {
            drop(tx.open_url(url));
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
        self.open_path(&path.to_string_lossy(), tx);
    }

    pub fn open_path(&mut self, path: &str, tx: &mut Tx) {
        #[cfg(windows)]
        if path.starts_with('/') {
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

    pub fn load_skills(&mut self) {
        let Some(page) = self.chat_mut() else { return };
        let args = match &page.target {
            Target::Existing(chat) => json!({ "chat": chat.id }),
            Target::New(d) => json!({ "project": d.project }),
        };
        let key = args.to_string();
        if page.skills.key == key {
            return;
        }
        page.skills.key.clone_from(&key);
        page.skills.list = SkillList::Loading;
        let nav = page.nav;
        self.api.call(
            "list_skills",
            args,
            move |s, result: Result<Skills, String>, _| {
                let Some(skills) = s
                    .page_at(nav)
                    .map(|p| &mut p.skills)
                    .filter(|m| m.key == key)
                else {
                    return;
                };
                skills.list = match result {
                    Ok(got) => SkillList::Ready(got.skills),
                    Err(e) => {
                        skills.key.clear();
                        SkillList::Failed(e)
                    }
                };
            },
        );
    }

    pub(super) fn reload_skills(&mut self) {
        if let Some(page) = self.chat_mut() {
            page.skills = SkillMenu::default();
        }
        self.load_skills();
    }
}
