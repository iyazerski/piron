use std::hash::{Hash, Hasher};

use rune::{
    Color, El, ScrollSpec, SpringPair, TextStyle, Transition, Tx, col, el, icon, memo, row, text,
};
use rune_kit::markdown::MarkdownStyle;
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, Markdown, Menu,
    MenuItem, TextArea, TextInput, TextLink,
};
use rustc_hash::FxHasher;

use super::{breaks, code, icons, widgets};

use super::widgets::{
    busy, dot, engine_note, head, head_titles, hide_button, rise, rise_into_view, tones,
};
use crate::app::{
    Answer, ChatPage, Existing, Overlay, QuestionForm, Section, State, Target, Top, Window,
};
use crate::data::{DialogKind, Message, MessageStatus, Part, Role, Run, ToolState};
use crate::labels::{self, ToolCall, tool_summary};
use rune::Image;
use rune_theme_opencode::file_icons;

const READING_WIDTH: f32 = 780.0;

pub fn view(s: &State, page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    if let Some(chat) = page.existing()
        && let Some(changes) = &chat.changes
    {
        return widgets::page(super::changes::page(s, chat, changes, k), "changes-page");
    }
    if let Some(chat) = page.existing().filter(|chat| chat.details_open) {
        return widgets::page(super::details::page(chat, k), "details-page");
    }
    let chat = col()
        .w_full()
        .h_full()
        .child(header(s, page, k, layer))
        .child(body(s, page, k, layer));
    widgets::page(chat, page_key(page))
}

pub fn pane(s: &State, page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    if let Some(chat) = page.existing()
        && let Some(changes) = &chat.changes
    {
        return widgets::page(super::changes::page(s, chat, changes, k), "changes-page");
    }
    widgets::page(body(s, page, k, layer), page_key(page))
}

fn page_key(page: &ChatPage) -> String {
    match &page.target {
        Target::New(_) => "new-chat-page".to_owned(),
        Target::Existing(chat) => format!("chat-{}-page", chat.id),
    }
}

fn body(s: &State, page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let chat = chat_body(s, page, k, layer);
    let Some(existing) = page
        .existing()
        .filter(|_| s.window == Window::Main && s.prefs.borrow().show_details)
    else {
        return chat;
    };
    let card = super::details::card(existing, k);
    row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(chat.min_w(0.0))
        .child(col().w(280.0).shrink().pt(12.0).pr(12.0).child(card))
}

fn chat_body(s: &State, page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let wide = s.window == Window::Main;
    let measure_height = |s: &mut State, [_, _, _, height]: [f32; 4], tx: &mut Tx| {
        if let Some(page) = s.chat_mut() {
            if (page.transcript_height - height).abs() < 0.5 {
                tx.live_only();
            } else {
                page.transcript_height = height;
            }
        }
    };
    let mut stack = match &page.target {
        Target::New(_) => {
            let mut center = col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .justify_center()
                .items_center()
                .child(hero(page, k, layer));
            if wide {
                center = center.max_w(READING_WIDTH);
            }
            let mut area = col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(14.0)
                .py(10.0)
                .on_layout_tx(measure_height)
                .children(engine_note(s, k).map(|note| {
                    if wide {
                        note.max_w(READING_WIDTH)
                    } else {
                        note
                    }
                }))
                .child(center);
            if wide {
                area = area.items_center();
            }
            rune::el().w_full().grow(1.0).min_h(0.0).child(area)
        }
        Target::Existing(chat) => {
            let mut body = col().key("transcript").w_full().px(14.0).py(10.0).gap(32.0);
            if wide {
                body = body.max_w(READING_WIDTH);
            }
            let error = chat.error.as_deref().filter(|why| {
                !chat.messages().any(|message| {
                    message
                        .parts
                        .iter()
                        .any(|part| matches!(part, Part::Error { error, .. } if error == why))
                })
            });
            if let Some(note) = engine_note(s, k) {
                body = body.child(note);
            } else if let Some(why) = error {
                body = body.child(error_row(
                    chat,
                    k,
                    "chat",
                    why,
                    Fate::Ended {
                        attempts: 1,
                        hint: labels::is_auth_error(why),
                    },
                ));
            }
            if !page.can_send() {
                body = body.child(row().w_full().gap(10.0).padding(10.0).center_y().radius(10.0).fill(k.c.warning.bg)
                    .child(text("Open in terminal pi. Stop it there before continuing here to send or change models.")
                        .font(k.ty.ui).color(k.c.text_base).wrap().grow(1.0).min_w(0.0))
                    .child(Button::new("Continue here").variant(ButtonVariant::Outline).on_press(State::take_over).build(k)));
            }
            let expanded = s.expand_tools.get();
            body = body.children(transcript(chat, k, expanded, page.transcript_height));
            // Hold off bottom-pinning on the send commit so `scroll_to_bottom` glides smoothly up
            // to the new turn instead of snapping straight to the new max.
            let stick_bottom = chat.top.as_ref().is_none_or(|top| top.shown);
            let mut scroll = col()
                .key("transcript")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom })
                .scroll_anchor()
                .on_layout_tx(measure_height)
                .on_far_from_bottom_if(160.0, None, |s: &mut State, far| {
                    s.chat_mut().is_some_and(|page| {
                        std::mem::replace(&mut page.far_from_bottom, far) != far
                    })
                })
                .child(body.key("messages"));
            if wide {
                scroll = scroll.items_center();
            }
            rune::el().w_full().grow(1.0).min_h(0.0).child(scroll)
        }
    };
    if page.far_from_bottom {
        let jump = IconButton::new(&icons::CHEV_DOWN)
            .variant(IconButtonVariant::Neutral)
            .label("Scroll to bottom")
            .on_press(|s: &mut State, tx: &mut Tx| {
                if let Some(chat) = s.chat_mut().and_then(ChatPage::existing_mut) {
                    chat.top = None;
                }
                tx.scroll_to_bottom("transcript");
            })
            .build(k);
        stack = stack.child(
            row()
                .pin(None, None, Some(0.0), Some(10.0))
                .w_full()
                .justify_center()
                .transition(Transition::scale(0.9))
                .child(jump),
        );
    }
    let mut composer = super::composer::view(s, page, k, layer);
    if wide {
        composer = row()
            .w_full()
            .justify_center()
            .child(composer.max_w(READING_WIDTH));
    }
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(stack)
        .child(composer)
}

pub fn titles(page: &ChatPage) -> (String, String) {
    match &page.target {
        Target::New(d) => {
            let project = d
                .project
                .as_ref()
                .and_then(|id| d.projects.iter().find(|p| &p.id == id));
            (
                "New chat".to_owned(),
                project.map(|p| p.name.clone()).unwrap_or_default(),
            )
        }
        Target::Existing(Existing { chat: Some(c), .. }) => (
            c.title().to_owned(),
            c.project
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_default(),
        ),
        Target::Existing(_) => (String::new(), String::new()),
    }
}

fn header(s: &State, page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let (title, sub) = titles(page);
    let back = IconButton::new(&icons::BACK)
        .variant(IconButtonVariant::Ghost)
        .label("Back")
        .help("Back (⌘[)")
        .on_press(State::back)
        .build(k);
    let titles = head_titles()
        .gap(1.0)
        .child(
            text(title)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate(),
        )
        .child(
            text(sub)
                .font(k.ty.text_xsmall)
                .color(k.c.text_faint)
                .truncate(),
        );
    let mut bar = head("chat-head").child(back).child(titles);
    if let Some(chat) = page.existing() {
        let id = chat.id.clone();
        bar = bar
            .child(
                IconButton::new(&icons::EXPAND)
                    .variant(IconButtonVariant::Ghost)
                    .label("Open in the main window")
                    .help("Open in the main window")
                    .on_press(move |s: &mut State| s.open_in_peer(id.clone()))
                    .build(k),
            )
            .child(super::details::toggle(s, k))
            .child(more_menu(page, k, layer));
    }
    bar = bar.child(hide_button(k));
    bar
}

pub fn more_menu(page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let trigger = IconButton::new(&icons::MORE)
        .variant(IconButtonVariant::Ghost)
        .label("More")
        .expanded(page.overlay == Overlay::Menu)
        .on_press(|s: &mut State| {
            if let Some(p) = s.chat_mut() {
                p.overlay = match p.overlay {
                    Overlay::Menu => Overlay::Closed,
                    Overlay::Closed => Overlay::Menu,
                };
            }
        })
        .build(k);
    let mut menu = Menu::new("chat-menu")
        .trigger(trigger)
        .open(page.overlay == Overlay::Menu)
        .on_close(close_menu);
    if page.is_working() {
        menu = menu.item(
            MenuItem::new("Stop the agent")
                .icon(&icons::STOP)
                .danger(true)
                .on_select(|s: &mut State| {
                    close_menu(s);
                    s.stop();
                }),
        );
    }
    let Some(chat) = page.existing() else {
        return menu.build(k, layer);
    };
    let (rename, delete) = (chat.id.clone(), chat.id.clone());
    let copy = chat.id.clone();
    menu.item(
        MenuItem::new("Copy Chat ID")
            .icon(&icons::COPY)
            .on_select_tx(move |s: &mut State, tx| {
                close_menu(s);
                tx.copy(&copy);
            }),
    )
    .item(
        MenuItem::new("Rename…")
            .icon(&icons::EDIT)
            .on_select(move |s: &mut State| {
                close_menu(s);
                s.ask_rename(rename.clone());
            }),
    )
    .item(
        MenuItem::new("Delete…")
            .icon(&icons::DELETE)
            .danger(true)
            .on_select(move |s: &mut State| {
                close_menu(s);
                s.ask_delete(delete.clone());
            }),
    )
    .build(k, layer)
}

fn close_menu(s: &mut State) {
    if let Some(p) = s.chat_mut().filter(|p| p.overlay == Overlay::Menu) {
        p.overlay = Overlay::Closed;
    }
}

fn hero(page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    col()
        .w_full()
        .items_center()
        .gap(12.0)
        .child(
            text("What are we building?")
                .font(TextStyle {
                    size: 20.0,
                    ..k.ty.body_medium
                })
                .color(k.c.text_muted),
        )
        .child(super::project::picker(page, k, layer))
}

#[derive(Clone, Copy)]
enum Fate {
    /// pi is waiting to retry; the run note counts the attempts.
    Retrying,
    Recovered(u32),
    /// `hint` offers the next step when the error ended the chat's last turn.
    Ended {
        attempts: u32,
        hint: bool,
    },
}

/// Most errors come from the model provider and can't be fixed here, so show one quiet line
/// and keep the raw text behind a disclosure for reporting.
fn error_row(page: &Existing, k: &Kit, key: &str, raw: &str, fate: Fate) -> El {
    let summary = labels::error_summary(raw);
    let expandable = summary != raw || raw.chars().count() > 120;
    let key = format!("{key}#error");
    let open = expandable && is_open(page, &key, false);
    let (tint, color, label) = match fate {
        Fate::Ended { .. } => (tones(k).failed, k.c.text_base, summary),
        Fate::Retrying => (
            k.c.icon_faint,
            k.c.text_faint,
            format!("Retrying · {summary}"),
        ),
        Fate::Recovered(1) => (
            k.c.icon_faint,
            k.c.text_faint,
            format!("Retried · {summary}"),
        ),
        Fate::Recovered(n) => (
            k.c.icon_faint,
            k.c.text_faint,
            format!("Retried {n} times · {summary}"),
        ),
    };
    let mut head = row()
        .h(TOOL_HEADER_HEIGHT)
        .gap(8.0)
        .pr(6.0)
        .center_y()
        .min_w(0.0)
        .child(icon(&icons::ALERT, 14.0).color(tint))
        .child(text(label).font(k.ty.ui).color(color).truncate().min_w(0.0));
    if expandable {
        let toggle = key.clone();
        head = head
            .child(chevron(k, open))
            .radius(6.0)
            .shrink()
            .hover_group()
            .label(if open {
                "Hide the error details"
            } else {
                "Show the error details"
            })
            .on_press(move |s: &mut State| toggle_group(s, &toggle, open));
    }
    let mut out = col()
        .key(format!("error-{key}"))
        .w_full()
        .gap(2.0)
        .child(row().w_full().child(head));
    let auth = matches!(fate, Fate::Ended { hint: true, .. }) && labels::is_auth_error(raw);
    let next = if auth {
        "Check the API key or sign in again."
    } else {
        "Send a message to try again."
    };
    let note = match fate {
        Fate::Ended {
            attempts: n @ 2..,
            hint: true,
        } => Some(format!("Failed after {n} attempts. {next}")),
        Fate::Ended {
            attempts: n @ 2..,
            hint: false,
        } => Some(format!("Failed after {n} attempts.")),
        Fate::Ended { hint: true, .. } => Some(next.to_owned()),
        _ => None,
    };
    if let Some(note) = note {
        let mut line = row().w_full().gap(4.0).pl(22.0).center_y().child(
            text(note)
                .font(k.ty.small)
                .color(k.c.text_faint)
                .wrap()
                .shrink()
                .min_w(0.0),
        );
        if auth {
            line = line.child(
                Button::new("Open Model providers")
                    .variant(ButtonVariant::GhostMuted)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut State| s.open_settings_section(Section::Providers))
                    .build(k),
            );
        }
        out = out.child(line);
    }
    if open {
        out = out.child(
            text(raw.to_owned())
                .font(rail_text(k))
                .color(k.c.text_muted)
                .wrap()
                .selectable(true)
                .pl(22.0)
                .pt(4.0)
                .transition(disclosure_fade(k)),
        );
    }
    out
}

fn transcript(page: &Existing, k: &Kit, expanded: bool, height: f32) -> Vec<El> {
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
                        memo(key.clone(), ver, || build().key(key))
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
                    out.push(memo(key.clone(), ver, || {
                        assistant(page, k, &style, m, started, false, expanded).key(key)
                    }));
                }
            }
            Role::System => {
                let ver = message_memo_version(page, m, 0, false, memo_ctx);
                out.push(memo(key.clone(), ver, || system_note(k, m).key(key)));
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
        out.push(
            user_bubble(
                page,
                k,
                &style,
                &format!("queued-{i}"),
                text,
                Vec::new(),
                Shade::Queued,
            )
            .transition(rise())
            .key(format!("queued-{i}")),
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
    key == id || (key.len() > id.len() && key.starts_with(id) && key.as_bytes()[id.len()] == b'#')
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shade {
    Sent,
    Pending,
    Queued,
}

type Tile<'a> = (Option<&'a Image>, Option<(String, usize)>);

fn user_bubble(
    page: &Existing,
    k: &Kit,
    style: &MarkdownStyle,
    key: &str,
    text_in: &str,
    images: Vec<Tile>,
    shade: Shade,
) -> El {
    let opacity = if shade == Shade::Sent { 1.0 } else { 0.6 };
    let shown = text_in.trim().to_owned();
    let mut out = col().w_full().pl(40.0).items_end().gap(4.0);
    if !images.is_empty() {
        out = out.child(row().gap(6.0).children(images.into_iter().enumerate().map(
            |(i, (thumb, open))| {
                let tile = super::composer::thumb(k, thumb, 72.0).opacity(opacity);
                match open {
                    Some((message, index)) => k
                        .interactive(tile)
                        .key(format!("img-{message}-{index}"))
                        .label("Open the image")
                        .on_press(move |s: &mut State| s.open_image(message.clone(), index)),
                    None => tile.key(format!("img-{i}")),
                }
            },
        )));
    }
    if !shown.is_empty() {
        let body = col()
            .shrink()
            .min_w(0.0)
            .px(12.0)
            .py(8.0)
            .radius(14.0)
            .fill(super::theme::message_bg(k))
            .child(prose(page, k, style, key, &shown, false, true));
        out = out.child(row().w_full().justify_end().child(body.opacity(opacity)));
    }
    if shade == Shade::Queued {
        out = out.child(text("Queued").font(k.ty.text_xsmall).color(k.c.text_faint));
    }
    out
}

fn system_note(k: &Kit, m: &Message) -> El {
    note(k, &m.text())
}

fn note(k: &Kit, line: &str) -> El {
    row().w_full().justify_center().child(
        text(single_line(line))
            .font(k.ty.small)
            .color(k.c.text_faint)
            .truncate()
            .min_w(0.0),
    )
}

enum Piece<'a> {
    Part(usize, &'a Part),
    Work(usize, Vec<Step<'a>>),
}

enum Step<'a> {
    Tool(ToolCall<'a>),
    Thought(usize, &'a str),
}

fn pieces(parts: &[Part]) -> Vec<Piece<'_>> {
    let mut out: Vec<Piece> = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let step = match part {
            Part::Tool {
                id,
                name,
                subject,
                state,
                calls,
            } => Step::Tool(ToolCall {
                id,
                name,
                subject: subject.as_deref().unwrap_or_default(),
                state: *state,
                calls,
            }),
            Part::Thinking { text } => Step::Thought(i, text),
            Part::Image { .. } => continue,
            Part::Text { .. } | Part::Error { .. } | Part::Note { .. } => {
                out.push(Piece::Part(i, part));
                continue;
            }
        };
        match out.last_mut() {
            Some(Piece::Work(_, steps)) => steps.push(step),
            _ => out.push(Piece::Work(i, vec![step])),
        }
    }
    out
}

fn assistant(
    page: &Existing,
    k: &Kit,
    style: &MarkdownStyle,
    m: &Message,
    started: i64,
    streaming: bool,
    expanded: bool,
) -> El {
    let mut out = col().w_full().gap(10.0);
    let last = m.parts.len().saturating_sub(1);
    let pieces = pieces(&m.parts);
    let tail = pieces.len().saturating_sub(1);
    let answer = pieces
        .iter()
        .rposition(|p| matches!(p, Piece::Part(_, Part::Text { .. })));
    let fold = answer.filter(|&n| n > 0 && !streaming);
    let worked_key = format!("{}#worked", m.id);
    let worked_open = is_open(page, &worked_key, false);
    let changes = if streaming {
        None
    } else {
        page.before_changes
            .iter()
            .chain(&page.turn_changes)
            .find(|counts| counts.after == m.id)
    };
    if fold.is_some() || changes.is_some() {
        let mut head = if fold.is_some() {
            worked(k, &worked_key, m.ended_at - started, worked_open)
        } else {
            row().w_full()
        };
        if let Some(counts) = changes {
            head = head
                .child(rune::spacer())
                .child(super::changes::button(k, counts));
        }
        out = out.child(head.center_y().gap(8.0));
    }
    for (n, piece) in pieces.into_iter().enumerate() {
        if fold.is_some_and(|f| n < f) && !worked_open {
            continue;
        }
        if Some(n) == fold {
            out = out.child(el().w_full().h(1.0).fill(k.c.border_muted));
        }
        out = out.children(match piece {
            Piece::Part(i, Part::Text { text }) => vec![
                prose(
                    page,
                    k,
                    style,
                    &format!("{}#{i}", m.id),
                    text,
                    streaming && i == last,
                    false,
                )
                .key(format!("{}#{i}", m.id)),
            ],
            Piece::Part(i, Part::Error { error, attempts }) => {
                let fate = match (i == last, streaming) {
                    (false, _) => Fate::Recovered(*attempts),
                    (true, true) => Fate::Retrying,
                    (true, false) => Fate::Ended {
                        attempts: *attempts,
                        hint: page.messages().last().is_some_and(|l| l.id == m.id),
                    },
                };
                vec![error_row(page, k, &format!("{}#{i}", m.id), error, fate)]
            }
            Piece::Part(_, Part::Note { text }) => vec![note(k, text)],
            Piece::Part(..) => Vec::new(),
            Piece::Work(_, steps) if !steps.iter().any(|s| matches!(s, Step::Tool(_))) => steps
                .iter()
                .filter_map(|step| match step {
                    Step::Thought(i, text) => Some(thinking(
                        page,
                        k,
                        &format!("{}#{i}", m.id),
                        text,
                        streaming && *i == last,
                    )),
                    Step::Tool(_) => None,
                })
                .collect(),
            Piece::Work(i, steps) => {
                let key = format!("{}#{i}", m.id);
                let live = streaming.then_some(last);
                let open = streaming && expanded && n == tail;
                vec![tool_group(page, k, &key, &steps, live, open)]
            }
        });
    }
    if m.status == MessageStatus::Aborted {
        out = out.child(text("Stopped").font(k.ty.small).color(k.c.text_faint));
    }
    if !streaming {
        out = out.child(footer(page, k, m));
    }
    out
}

fn prose(
    page: &Existing,
    k: &Kit,
    style: &MarkdownStyle,
    key: &str,
    text: &str,
    streaming: bool,
    hard_breaks: bool,
) -> El {
    let (original, shown): (Option<std::rc::Rc<str>>, std::borrow::Cow<'_, str>) =
        if hard_breaks && text.contains('\n') {
            let mut cache = page.prepared.borrow_mut();
            if let Some(entry) = cache.get(key)
                && entry.source.as_ref() == text
            {
                if entry.modified {
                    (
                        Some(std::rc::Rc::clone(&entry.source)),
                        std::borrow::Cow::Owned(entry.shown.as_ref().to_owned()),
                    )
                } else {
                    (None, std::borrow::Cow::Borrowed(text))
                }
            } else {
                let source: std::rc::Rc<str> = std::rc::Rc::from(text);
                let (shown, modified) = match breaks::list_exits(text) {
                    Some(s) => (std::rc::Rc::from(s), true),
                    None => (std::rc::Rc::clone(&source), false),
                };
                if cache.len() >= 256 {
                    cache.clear();
                }
                cache.insert(
                    key.to_owned(),
                    crate::app::PreparedText {
                        source: std::rc::Rc::clone(&source),
                        shown: std::rc::Rc::clone(&shown),
                        modified,
                    },
                );
                if modified {
                    (
                        Some(source),
                        std::borrow::Cow::Owned(shown.as_ref().to_owned()),
                    )
                } else {
                    (None, std::borrow::Cow::Borrowed(text))
                }
            }
        } else {
            (None, std::borrow::Cow::Borrowed(text))
        };
    let modified = original.is_some();
    let has_backtick = shown.contains('`');
    let has_fence = shown.contains("```") || shown.contains("~~~");
    let has_dollar = shown.contains('$');
    let mut md = Markdown::new(shown.into_owned())
        .style(style.clone())
        .streaming(streaming)
        .streaming_motion(false)
        .wrap_anywhere(true)
        .hard_breaks(hard_breaks)
        .selectable(true)
        // Even with InputTransform, Rune copies whole blocks across a list exit,
        // including earlier unselected items. Map these selections ourselves.
        .copy_source(!modified)
        .link_style({
            let color = k.c.text_accent;
            move |url| {
                url.starts_with("skill:").then(|| {
                    (
                        rune::Span::new(0, 0).color(color).weight(600.0),
                        rune::LinkPaint::new().color(color),
                    )
                })
            }
        })
        .on_link_tx(|s: &mut State, url: &str, tx: &mut Tx| {
            s.open_link(url, tx);
        });
    if has_dollar {
        md = md.text_links((), skill_text_links);
    }
    if has_backtick && let Some(chat) = page.chat.as_ref() {
        md = md.code_link(
            k.c.text_accent,
            code::file_links(&chat.cwd, &page.file_links),
        );
    }
    let md = if has_fence {
        code::frames(md, page, k, key)
    } else {
        md
    };
    let built = md.build(k);
    let Some(original) = original else {
        return built;
    };
    built.selection_copy(move |sel| breaks::copy_selection(&original, sel))
}

fn skill_text_links(run: &str) -> Vec<TextLink> {
    if !piron_prompt::has_skill_word(run) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut at = 0;
    for (piece, skill) in piron_prompt::skill_words(run) {
        let end = at + piece.len();
        if skill {
            out.push(TextLink::new(at..end, format!("skill:{}", &piece[1..])));
        }
        at = end;
    }
    out
}

fn worked(k: &Kit, key: &str, millis: i64, open: bool) -> El {
    let toggle = key.to_owned();
    let label = match millis {
        1.. => format!("Worked for {}", labels::worked(millis / 1000)),
        _ => "Worked".to_owned(),
    };
    let head = row()
        .h(TOOL_HEADER_HEIGHT)
        .gap(4.0)
        .pr(6.0)
        .center_y()
        .child(
            text(label)
                .font(k.ty.ui)
                .color(k.c.text_faint)
                .group_color(k.c.text_base),
        )
        .child(chevron(k, open));
    let head = head
        .radius(6.0)
        .shrink()
        .hover_group()
        .label(if open {
            "Hide the work"
        } else {
            "Show the work"
        })
        .on_press(move |s: &mut State| toggle_group(s, &toggle, open));
    row().key(format!("worked-{key}")).w_full().child(head)
}

fn is_open(page: &Existing, key: &str, default: bool) -> bool {
    page.open_groups.get(key).copied().unwrap_or(default)
}

fn thinking(page: &Existing, k: &Kit, key: &str, text_in: &str, live: bool) -> El {
    let open = is_open(page, key, false);
    let toggle = key.to_owned();
    let anchor = format!("thinking-{key}");
    let mut head = row()
        .h(TOOL_HEADER_HEIGHT)
        .gap(RAIL_X)
        .pr(6.0)
        .center_y()
        .child(chevron(k, open))
        .child(
            text(if live { "Thinking" } else { "Thought" })
                .font(TextStyle {
                    size: TOOL_TEXT,
                    ..k.ty.ui
                })
                .color(k.c.text_muted)
                .group_color(k.c.text_base),
        );
    if live {
        head = head.child(busy(11.0, k));
    }
    let head = head
        .key("head")
        .radius(6.0)
        .shrink()
        .hover_group()
        .on_press(move |s: &mut State, tx: &mut Tx| {
            tx.keep_on_screen(anchor.clone());
            toggle_group(s, &toggle, open);
        });
    let mut out = col()
        .key(format!("thinking-{key}"))
        .w_full()
        .clip_soft(0.0)
        .motion(k.motion.disclosure)
        .child(row().key("head-row").w_full().child(head));
    if open {
        out = out.child(
            col()
                .key("body")
                .w_full()
                .pl(RAIL_X * 3.0)
                .pt(4.0)
                .transition(disclosure_fade(k))
                .child(
                    text(text_in.trim().to_owned())
                        .font(TextStyle {
                            size: TOOL_TEXT,
                            line_height: 18.0,
                            ..k.ty.ui
                        })
                        .color(k.c.text_faint)
                        .wrap()
                        .selectable(true),
                ),
        );
    }
    out
}

fn disclosure_fade(k: &Kit) -> Transition {
    Transition::opacity().springs(SpringPair::new(k.motion.disclosure, k.motion.disclosure))
}

fn chevron(k: &Kit, open: bool) -> El {
    icon(&icons::CHEV_DOWN, RAIL_X * 2.0)
        .color(k.c.icon_faint)
        .group_color(k.c.text_base)
        .rotate(if open {
            0.0
        } else {
            -std::f32::consts::FRAC_PI_2
        })
}

fn toggle_group(s: &mut State, key: &str, open: bool) {
    if let Some(chat) = s.chat_mut().and_then(ChatPage::existing_mut) {
        chat.open_groups.insert(key.to_owned(), !open);
    }
}

fn footer(page: &Existing, k: &Kit, m: &Message) -> El {
    let mut out = row().w_full().gap(8.0).center_y();
    if m.role == Role::User {
        out = out.justify_end();
    }
    if m.has_answer()
        || (m.role == Role::User && m.parts.iter().any(|p| matches!(p, Part::Text { .. })))
    {
        let copied = page.just_copied(&m.id);
        let id = m.id.clone();
        out = out.child(
            IconButton::new(if copied { &icons::CHECK } else { &icons::COPY })
                .variant(IconButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .label(if copied { "Copied" } else { "Copy" })
                .help(if copied {
                    "Copied"
                } else if m.role == Role::User {
                    "Copy the message"
                } else {
                    "Copy the answer"
                })
                .on_press(move |s: &mut State, tx: &mut Tx| s.copy_message(&id, tx))
                .build(k)
                .help_open(copied),
        );
    }
    if let Some(at) = chrono::DateTime::from_timestamp_millis(m.created_at) {
        out = out.child(
            text(
                at.with_timezone(&chrono::Local)
                    .format("%b %-d, %-I:%M %p")
                    .to_string(),
            )
            .font(k.ty.small)
            .color(k.c.text_faint),
        );
    }
    out
}

fn tool_group(
    page: &Existing,
    k: &Kit,
    key: &str,
    steps: &[Step],
    live: Option<usize>,
    default: bool,
) -> El {
    let open = is_open(page, key, default);
    let tools: Vec<ToolCall> = steps
        .iter()
        .filter_map(|step| match step {
            Step::Tool(tool) => Some(*tool),
            Step::Thought(..) => None,
        })
        .collect();
    let thinking = |i: usize| live == Some(i);
    let busy_now = steps.iter().any(|step| match step {
        Step::Tool(tool) => tool.state == ToolState::Running,
        Step::Thought(i, _) => thinking(*i),
    });
    let toggle = key.to_owned();
    let mut head = row()
        .h(TOOL_HEADER_HEIGHT)
        .gap(RAIL_X)
        .pr(6.0)
        .center_y()
        .min_w(0.0)
        .child(chevron(k, open))
        .child(
            text(tool_summary(&tools))
                .font(TextStyle {
                    size: TOOL_TEXT,
                    ..k.ty.ui
                })
                .color(k.c.text_muted)
                .group_color(k.c.text_base)
                .truncate()
                .min_w(0.0),
        );
    if busy_now {
        head = head.child(busy(11.0, k));
    }
    let head = head
        .radius(6.0)
        .shrink()
        .hover_group()
        .on_press(move |s: &mut State| toggle_group(s, &toggle, open));
    let mut group = col()
        .key(format!("tools-{key}"))
        .w_full()
        .child(row().w_full().child(head));
    if open {
        let last = steps.len().saturating_sub(1);
        let rail = steps.iter().enumerate().map(|(n, step)| match step {
            Step::Tool(tool) => tool_step(page, k, key, tool, n == last),
            Step::Thought(i, text) => {
                let key = format!("{key}:{i}");
                let open = is_open(page, &key, false);
                thought_row(k, &key, text, thinking(*i), open, n == last)
            }
        });
        group = group.child(col().w_full().ml(RAIL_X).children(rail));
    }
    group
}

fn tool_step(page: &Existing, k: &Kit, group_key: &str, tool: &ToolCall, last: bool) -> El {
    if tool.calls.is_empty() && tool.name != "codemode" {
        return tool_row(page, k, group_key, tool, last);
    }
    let key = format!("{group_key}#calls#{}", tool.id);
    let open = is_open(page, &key, true);
    let tint = if tool.state == ToolState::Failed {
        tones(k).failed
    } else {
        k.c.text_muted
    };
    let hover = if tool.state == ToolState::Failed {
        tint
    } else {
        k.c.text_base
    };
    let lead = if tool.state == ToolState::Running {
        busy(12.0, k)
    } else {
        icon(icons::tool(tool.name), 14.0)
            .color(tint)
            .group_color(hover)
    };
    let mut subject = row().center_y().gap(6.0).child(chevron(k, open));
    if tool.name != "codemode" {
        subject = subject.child(
            text(format!("{} calls", tool.calls.len()))
                .font(rail_text(k))
                .color(tint)
                .group_color(hover),
        );
    }
    let title = if tool.name == "codemode" {
        "Codemode"
    } else {
        tool.name
    };
    let head = rail_row(k, last && !open, lead, title, tint, Some(hover), subject)
        .hover_group()
        .on_press(move |s: &mut State| toggle_group(s, &key, open));
    let mut out = col().w_full().child(head);
    if open {
        let mut children = col().w_full().pl(RAIL_TEXT_X).border_sides(
            [0.0, 0.0, 0.0, if last { 0.0 } else { 1.0 }],
            k.c.border_muted,
        );
        for call in tool.calls {
            children = children.child(tool_row(page, k, group_key, &ToolCall::from(call), false));
            let detail = call.error.clone().or_else(|| {
                (call.state == ToolState::Cancelled).then(|| "Cancelled or unfinished".to_owned())
            });
            if let Some(detail) = detail {
                children = children.child(
                    text(detail)
                        .font(rail_text(k))
                        .color(if call.error.is_some() {
                            tones(k).failed
                        } else {
                            k.c.text_faint
                        })
                        .wrap()
                        .selectable(true)
                        .pl(RAIL_TEXT_X)
                        .border_sides([0.0, 0.0, 0.0, 1.0], k.c.border_muted),
                );
            }
        }
        if tool.name != "codemode" {
            let call = tool.id.to_owned();
            let opened = page.tool_outputs.contains_key(tool.id);
            let label = "Arguments & output";
            let details = rail_row(
                k,
                true,
                chevron(k, opened),
                label,
                k.c.text_faint,
                Some(k.c.text_base),
                el(),
            );
            children = children.child(
                details
                    .hover_group()
                    .on_press(move |s: &mut State| s.toggle_tool_output(&call)),
            );
            if let Some(output) = page.tool_outputs.get(tool.id) {
                let body = match output {
                    None => busy(12.0, k),
                    Some(Err(error)) => text(error.clone())
                        .font(rail_text(k))
                        .color(tones(k).failed)
                        .wrap(),
                    Some(Ok(output)) => {
                        let args = serde_json::to_string_pretty(&output.args).unwrap_or_default();
                        let mut body = col()
                            .w_full()
                            .gap(8.0)
                            .child(
                                text(args)
                                    .font(rail_text(k))
                                    .color(k.c.text_faint)
                                    .wrap()
                                    .selectable(true),
                            )
                            .child(
                                text(output.text.clone())
                                    .font(rail_text(k))
                                    .color(k.c.text_muted)
                                    .wrap()
                                    .selectable(true),
                            );
                        if output.truncated {
                            body = body.child(
                                text("Output truncated")
                                    .font(rail_text(k))
                                    .color(k.c.text_faint),
                            );
                        }
                        if tool.state == ToolState::Running {
                            body = body.child(
                                text("Live snapshot. Close and reopen to refresh.")
                                    .font(rail_text(k))
                                    .color(k.c.text_faint),
                            );
                        }
                        body
                    }
                };
                children = children.child(col().w_full().pl(RAIL_TEXT_X).pb(8.0).child(body));
            }
        }
        out = out.child(children);
    }
    out
}

const RAIL_X: f32 = 8.0;
const TOOL_ROW_HEIGHT: f32 = 28.0;
const TOOL_HEADER_HEIGHT: f32 = 24.0;
const TOOL_TEXT: f32 = 12.0;

fn tool_row(page: &Existing, k: &Kit, group_key: &str, tool: &ToolCall, last: bool) -> El {
    let failed = tool.state == ToolState::Failed;
    let tint = if failed {
        tones(k).failed
    } else {
        k.c.text_muted
    };
    let lead = match tool.state {
        ToolState::Running => busy(12.0, k),
        ToolState::Done => icon(icons::tool(tool.name), 14.0).color(tones(k).done),
        ToolState::Cancelled => icon(&icons::STOP, 14.0).color(k.c.text_faint),
        ToolState::Failed => icon(icons::tool(tool.name), 14.0).color(tint),
    };
    if tool.on_file() {
        let subject = file_badge(k, tool.subject, failed);
        return rail_row(k, last, lead, tool.verb(), tint, None, subject);
    }
    // The row is cut to its width anyway, so don't shape the rest of a long command.
    let line: String = single_line(&tool.arg()).chars().take(300).collect();
    let subject = text(line)
        .font(rail_text(k))
        .color(tint)
        .truncate()
        .min_w(0.0);
    if tool.subject.is_empty() {
        return rail_row(k, last, lead, tool.verb(), tint, None, subject);
    }
    let hover = if failed { tint } else { k.c.text_base };
    let key = format!("{group_key}#tool#{}", tool.id);
    let open = is_open(page, &key, false);
    let anchor = format!("tool-{key}");
    let line = rail_row(
        k,
        last && !open,
        lead,
        tool.verb(),
        tint,
        Some(hover),
        subject.group_color(hover),
    )
    .key("head")
    .hover_group()
    .on_press({
        let anchor = anchor.clone();
        move |s: &mut State, tx: &mut Tx| {
            tx.keep_on_screen(anchor.clone());
            toggle_group(s, &key, open);
        }
    });
    let mut out = col()
        .key(anchor)
        .w_full()
        .clip_soft(0.0)
        .motion(k.motion.disclosure)
        .child(line);
    if open {
        let trunk = if last { 0.0 } else { 1.0 };
        out = out.child(
            col()
                .key("body")
                .w_full()
                .pl(RAIL_TEXT_X)
                .pb(6.0)
                .border_sides([0.0, 0.0, 0.0, trunk], k.c.border_muted)
                .transition(disclosure_fade(k))
                .child(
                    text(tool.subject.to_owned())
                        .font(rail_text(k))
                        .color(k.c.text_faint)
                        .wrap_anywhere()
                        .selectable(true),
                ),
        );
    }
    out
}

fn thought_row(k: &Kit, key: &str, text_in: &str, live: bool, open: bool, last: bool) -> El {
    let tint = k.c.text_muted;
    let lead = if live {
        busy(12.0, k)
    } else {
        icon(&icons::THOUGHT, 14.0)
            .color(tint)
            .group_color(k.c.text_base)
    };
    let first = text_in.lines().map(str::trim).find(|l| !l.is_empty());
    let subject = text(first.unwrap_or_default().replace("**", ""))
        .font(rail_text(k))
        .color(k.c.text_faint)
        .group_color(k.c.text_base)
        .truncate()
        .min_w(0.0);
    let verb = if live { "Thinking" } else { "Thought" };
    let toggle = key.to_owned();
    let anchor = format!("thought-{key}");
    let line = rail_row(
        k,
        last && !open,
        lead,
        verb,
        tint,
        Some(k.c.text_base),
        subject,
    )
    .key("head")
    .hover_group()
    .on_press(move |s: &mut State, tx: &mut Tx| {
        tx.keep_on_screen(anchor.clone());
        toggle_group(s, &toggle, open);
    });
    let mut out = col()
        .key(format!("thought-{key}"))
        .w_full()
        .clip_soft(0.0)
        .motion(k.motion.disclosure)
        .child(line);
    if open {
        let trunk = if last { 0.0 } else { 1.0 };
        let body = col()
            .key("body")
            .w_full()
            .pl(RAIL_TEXT_X)
            .pb(6.0)
            .border_sides([0.0, 0.0, 0.0, trunk], k.c.border_muted)
            .transition(disclosure_fade(k))
            .child(
                text(text_in.trim().to_owned())
                    .font(rail_text(k))
                    .color(k.c.text_faint)
                    .wrap()
                    .selectable(true),
            );
        out = out.child(body);
    }
    out
}

const RAIL_TEXT_X: f32 = 12.0 + 4.0 + 14.0 + 8.0;

fn rail_text(k: &Kit) -> TextStyle {
    TextStyle {
        size: TOOL_TEXT,
        line_height: 18.0,
        ..k.ty.ui
    }
}

fn rail_row(
    k: &Kit,
    last: bool,
    lead: El,
    verb: &str,
    tint: Color,
    hover: Option<Color>,
    subject: El,
) -> El {
    let mut label = text(verb.to_owned()).font(rail_text(k)).color(tint).mr(8.0);
    if let Some(hover) = hover {
        label = label.group_color(hover);
    }
    let elbow = rune::el()
        .w(12.0)
        .h(TOOL_ROW_HEIGHT / 2.0)
        .border_sides([0.0, 0.0, 1.0, 1.0], k.c.border_muted)
        .corners([0.0, 0.0, 0.0, 6.0]);
    let mut branch = col().w(12.0).h(TOOL_ROW_HEIGHT).child(elbow);
    if !last {
        branch = branch.border_sides([0.0, 0.0, 0.0, 1.0], k.c.border_muted);
    }
    row()
        .w_full()
        .h(TOOL_ROW_HEIGHT)
        .center_y()
        .child(branch)
        .child(rune::el().w(14.0).center().child(lead).ml(4.0).mr(8.0))
        .child(label)
        .child(subject.shrink())
}

fn file_badge(k: &Kit, path: &str, failed: bool) -> El {
    let open = path.to_owned();
    let name = path
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(path);
    let well = Color::BLACK.alpha(0.16);
    row()
        .h(22.0)
        .gap(6.0)
        .pl(1.0)
        .pr(6.0)
        .radius(5.0)
        .center_y()
        .min_w(0.0)
        .fill(k.c.text_base.alpha(0.06))
        .hover_group()
        .role("link")
        .label(format!("Open {name}"))
        .help(path)
        .on_press(move |s: &mut State, tx: &mut Tx| s.open_chat_file(&open, tx))
        .child(
            rune::el()
                .size(20.0, 20.0)
                .radius(4.0)
                .fill(well)
                .center()
                .child(icon(file_icons::file(path), 14.0)),
        )
        .child(
            text(name.to_owned())
                .font(TextStyle {
                    size: TOOL_TEXT,
                    ..k.ty.ui
                })
                .color(if failed {
                    tones(k).failed
                } else {
                    k.c.text_base.alpha(0.85)
                })
                .group_color(if failed {
                    tones(k).failed
                } else {
                    k.c.text_base
                })
                .truncate()
                .min_w(0.0),
        )
}

fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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
