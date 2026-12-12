use std::hash::{Hash, Hasher};

use rune::{El, Transition, Tx, col, memo::memo_with_hash, row, text};
use rune_kit::{Button, ButtonVariant, Kit, TextArea, TextInput};
use rustc_hash::FxHasher;

use super::messages::{Shade, assistant, footer, note, user_bubble};
use crate::app::{Answer, ChatPage, Existing, QuestionForm, State, Top};
use crate::data::{DialogKind, Message, MessageStatus, Part, Role, Run};
use crate::view::code;
use crate::view::widgets::{busy, dot, rise, rise_into_view, tones};

pub(super) fn transcript(page: &Existing, k: &Kit, expanded: bool, height: f32) -> Vec<El> {
    let Some(shown) = &page.page else {
        return vec![
            row()
                .w_full()
                .py(32.0)
                .justify_center()
                .child(busy(18.0, k)),
        ];
    };
    let working = page.chat.as_ref().is_some_and(|c| c.is_working());
    let style = code::markdown_style(k);
    let mut out = Vec::new();
    if page.older_remaining > 0 {
        out.push(
            row().w_full().justify_center().child(
                Button::new("Load earlier messages")
                    .variant(ButtonVariant::Ghost)
                    .on_press(State::load_earlier)
                    .build(k),
            ),
        );
    }
    let last = shown.last().map(|m| m.id.as_str());
    let mut started = None;
    let mut top = None;
    let memo_ctx = MemoCtx {
        cwd: page.chat.as_ref().map(|c| c.cwd.as_str()),
        copied: page.copied_key(),
        text_size: k.ty.ui.size.to_bits(),
        accent: [
            k.c.text_accent.r.to_bits(),
            k.c.text_accent.g.to_bits(),
            k.c.text_accent.b.to_bits(),
            k.c.text_accent.a.to_bits(),
        ],
    };
    for m in page.messages() {
        let key = format!("m-{}", m.id);
        match m.role {
            Role::User => {
                let held = page.top.as_ref().filter(|t| t.at == m.created_at);
                if let Some(held) = held {
                    top = Some((out.len(), held.sent));
                }
                started = Some(m.created_at);
                let build = || {
                    let images = m
                        .images()
                        .map(|i| {
                            let thumb =
                                page.thumbs.get(&(m.id.clone(), i)).and_then(Option::as_ref);
                            (thumb, m.written().then(|| (m.id.clone(), i)))
                        })
                        .collect();
                    user_bubble(page, k, &style, &m.id, &m.text(), images, Shade::Sent)
                        .hover_group()
                        .child(footer(page, k, m).group_opacity(0.0, 1.0))
                };
                out.push(match held {
                    Some(held) => rise_held(build(), held),
                    None => {
                        let ver = message_memo_version(page, m, 0, false, memo_ctx);
                        memo_with_hash(key, ver, build)
                    }
                });
            }
            Role::Assistant => {
                let is_last = Some(m.id.as_str()) == last;
                let streaming = m.status == MessageStatus::Streaming || (is_last && working);
                let started = started.take().unwrap_or(m.created_at);
                if streaming {
                    out.push(assistant(page, k, &style, m, started, true, expanded).key(key));
                } else {
                    let ver = message_memo_version(page, m, started, is_last, memo_ctx);
                    out.push(memo_with_hash(key, ver, || {
                        assistant(page, k, &style, m, started, false, expanded)
                    }));
                }
            }
            Role::System => {
                let ver = message_memo_version(page, m, 0, false, memo_ctx);
                out.push(memo_with_hash(key, ver, || note(k, &m.text())));
            }
        }
    }
    for (i, p) in page.pending.iter().enumerate() {
        let held = page.top.as_ref().filter(|t| t.at == p.at);
        if let Some(held) = held {
            top = Some((out.len(), held.sent));
        }
        let images = p.images.iter().map(|t| (t.as_ref(), None)).collect();
        let key = format!("pending-{i}");
        let bubble = user_bubble(page, k, &style, &key, &p.text, images, Shade::Pending);
        out.push(match held {
            Some(held) => rise_held(bubble, held),
            None => bubble.transition(rise()).key(key),
        });
    }
    let queued = page
        .run
        .iter()
        .flat_map(|r| r.steering.iter().chain(&r.follow_up));
    for (i, text) in queued.enumerate() {
        let key = format!("queued-{i}");
        out.push(
            user_bubble(page, k, &style, &key, text, Vec::new(), Shade::Queued)
                .transition(rise())
                .key(key),
        );
    }
    if let Some(note) = run_note(k, page.run.as_ref()) {
        out.push(note.key("run-note"));
    } else if page.shows_clock() {
        let since = page
            .messages()
            .filter(|m| m.role == Role::User)
            .last()
            .map(|m| m.created_at);
        let secs = since.map(|t| (chrono::Utc::now().timestamp_millis() - t).max(0) / 1000);
        out.push(working_row(k, "Working", secs.map(|s| format!("{s}s"))).key("working"));
    }
    if let Some(form) = &page.question {
        let card = question(k, form).key(format!("q-{}", form.dialog.id));
        out.push(rise_into_view(card, form.shown, |s| {
            s.chat_mut()
                .and_then(ChatPage::existing_mut)
                .and_then(|c| c.question.as_mut())
                .is_some_and(|q| !std::mem::replace(&mut q.shown, true))
        }));
    }
    if let Some((index, sent)) = top {
        let turn = out.split_off(index);
        // Leave enough room below a new prompt to align it with the viewport's top.
        out.push(
            col()
                .key(format!("sent-turn-{sent}"))
                .w_full()
                .gap(32.0)
                .min_h((height - 20.0).max(0.0))
                .transition(Transition::none())
                .children(turn),
        );
    }
    out
}

fn belongs_to_message(key: &str, id: &str) -> bool {
    key.strip_prefix(id)
        .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('#'))
}

#[derive(Clone, Copy)]
struct MemoCtx<'a> {
    cwd: Option<&'a str>,
    copied: Option<&'a str>,
    text_size: u32,
    accent: [u32; 4],
}

fn message_memo_version(
    page: &Existing,
    m: &Message,
    started: i64,
    is_last: bool,
    ctx: MemoCtx<'_>,
) -> u64 {
    let mut h = FxHasher::default();
    ctx.text_size.hash(&mut h);
    ctx.accent.hash(&mut h);
    ctx.cwd.hash(&mut h);
    page.file_links_gen.hash(&mut h);
    started.hash(&mut h);
    is_last.hash(&mut h);
    m.hash(&mut h);
    ctx.copied
        .filter(|c| belongs_to_message(c, &m.id))
        .hash(&mut h);
    if !page.wrapped_code.is_empty() {
        let mut keys: Vec<&str> = page
            .wrapped_code
            .iter()
            .filter(|k| belongs_to_message(k, &m.id))
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        keys.hash(&mut h);
    }
    if !page.open_groups.is_empty() {
        let mut groups: Vec<(&str, bool)> = page
            .open_groups
            .iter()
            .filter(|(k, _)| belongs_to_message(k, &m.id))
            .map(|(k, &v)| (k.as_str(), v))
            .collect();
        groups.sort_unstable_by_key(|(k, _)| *k);
        groups.hash(&mut h);
    }
    if !page.tool_outputs.is_empty() {
        for part in &m.parts {
            if let Part::Tool { id, .. } = part
                && let Some(slot) = page.tool_outputs.get(id)
            {
                id.hash(&mut h);
                match slot {
                    None => 0u8.hash(&mut h),
                    Some(Ok(out)) => {
                        1u8.hash(&mut h);
                        out.running.hash(&mut h);
                        out.truncated.hash(&mut h);
                        out.text.hash(&mut h);
                    }
                    Some(Err(err)) => {
                        2u8.hash(&mut h);
                        err.hash(&mut h);
                    }
                }
            }
        }
    }
    if m.role == Role::User && !page.thumbs.is_empty() {
        for i in m.images() {
            page.thumbs
                .get(&(m.id.clone(), i))
                .and_then(Option::as_ref)
                .is_some()
                .hash(&mut h);
        }
    }
    if m.role == Role::Assistant {
        page.before_changes
            .iter()
            .chain(&page.turn_changes)
            .find(|counts| counts.after == m.id)
            .hash(&mut h);
    }
    h.finish()
}

fn rise_held(bubble: El, top: &Top) -> El {
    let bubble = bubble.key(format!("prompt-{}", top.sent));
    rise_into_view(bubble, top.shown, |s| {
        s.chat_mut()
            .and_then(ChatPage::existing_mut)
            .and_then(|c| c.top.as_mut())
            .is_some_and(|top| !std::mem::replace(&mut top.shown, true))
    })
}

fn working_row(k: &Kit, label: &str, detail: Option<String>) -> El {
    row()
        .gap(8.0)
        .center_y()
        .child(busy(12.0, k))
        .child(text(label.to_owned()).font(k.ty.ui).color(k.c.text_muted))
        .child(
            text(detail.unwrap_or_default())
                .font(k.ty.ui)
                .color(k.c.text_faint)
                .truncate()
                .min_w(0.0),
        )
}

fn run_note(k: &Kit, run: Option<&Run>) -> Option<El> {
    let run = run?;
    if let Some(retry) = &run.retry {
        let wait = retry
            .at
            .map(|at| (at - chrono::Utc::now()).num_seconds())
            .filter(|s| *s > 0)
            .map(|s| format!("in {s}s"));
        let label = format!("Retry {} of {}", retry.attempt, retry.max_attempts);
        let mut out = working_row(k, &label, wait);
        if let Some(why) = &retry.error {
            out = out.help(why.clone());
        }
        return Some(out);
    }
    run.compacting
        .as_ref()
        .map(|_| working_row(k, "Compacting context", None))
}

fn question(k: &Kit, form: &QuestionForm) -> El {
    let t = tones(k);
    let d = &form.dialog;
    let mut card = col()
        .w_full()
        .gap(10.0)
        .padding(12.0)
        .radius(12.0)
        .fill(k.c.layer_02)
        .border(1.0, k.c.border_base)
        .child(
            row().gap(6.0).center_y().child(dot(t.input)).child(
                text(d.title.clone())
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base)
                    .wrap()
                    .grow(1.0)
                    .min_w(0.0),
            ),
        );
    if let Some(message) = d.message.as_ref().filter(|m| !m.trim().is_empty()) {
        card = card.child(
            text(message.clone())
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .wrap()
                .selectable(true),
        );
    }
    match d.dialog {
        DialogKind::Select => {
            for (i, option) in d.options.iter().enumerate() {
                let value = option.clone();
                let opt = row()
                    .w_full()
                    .px(8.0)
                    .py(6.0)
                    .radius(8.0)
                    .center_y()
                    .fill(k.c.layer_01)
                    .child(
                        text(option.clone())
                            .font(k.ty.ui)
                            .color(k.c.text_base)
                            .wrap()
                            .grow(1.0)
                            .min_w(0.0),
                    );
                card = card.child(
                    k.interactive(opt)
                        .key(format!("opt-{i}"))
                        .on_press(move |s: &mut State| s.respond(Answer::Value(value.clone()))),
                );
            }
        }
        DialogKind::Confirm => {
            let button = |label: &'static str, yes: bool, variant| {
                Button::new(label)
                    .variant(variant)
                    .disabled(form.sending)
                    .on_press(move |s: &mut State| s.respond(Answer::Confirmed(yes)))
                    .build(k)
            };
            card = card.child(
                row()
                    .gap(8.0)
                    .justify_end()
                    .child(button("No", false, ButtonVariant::Outline))
                    .child(button("Yes", true, ButtonVariant::Contrast)),
            );
        }
        DialogKind::Input | DialogKind::Editor => {
            let field = if d.dialog == DialogKind::Editor {
                TextArea::new(&form.field)
                    .placeholder("Your answer")
                    .auto_grow(3, 12)
                    .return_inserts_newline(true)
                    .on_edit(State::answer_field)
                    .on_submit(|s: &mut State, _: &mut Tx| s.respond_typed())
                    .build(k)
            } else {
                TextInput::new(&form.field)
                    .placeholder("Your answer")
                    .on_edit(State::answer_field)
                    .on_submit(|s: &mut State, _: &mut Tx| s.respond_typed())
                    .build(k)
            };
            card = card.child(field.key("answer")).child(
                row().justify_end().child(
                    Button::new("Send")
                        .variant(ButtonVariant::Contrast)
                        .disabled(form.sending)
                        .on_press(State::respond_typed)
                        .build(k),
                ),
            );
        }
    }
    card
}
