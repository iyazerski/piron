use chrono::{DateTime, TimeDelta, Utc};
use rune::{El, TextEdit, TextStyle, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, Kit, SegmentedControl, TextInput,
};

use super::icons;
use super::widgets::{busy, dot, engine_note, faint, head, head_titles, hide_button, tile, tones};
use crate::app::{DropProject, GROUP_CHATS, ListFilter, State, Window};
use crate::data::{Chat, Project, Status};
use crate::labels::{ago, short_model};

const SEARCH_HEIGHT: f32 = 32.0;
const RECENT: TimeDelta = TimeDelta::minutes(15);

pub fn view(s: &State, k: &Kit) -> El {
    let mut settings = IconButton::new(&icons::SETTINGS)
        .variant(IconButtonVariant::Ghost)
        .label("Settings")
        .help("Settings (⌘,)")
        .on_press(State::open_settings)
        .build(k);
    if s.prefs.borrow().available_release.is_some() {
        settings = settings
            .description("Piron update available")
            .child(super::widgets::update_dot(k).pin(None, Some(0.0), Some(0.0), None));
    }
    let header = head("list-head")
        .child(
            head_titles().pl(4.0).child(
                text("Chats")
                    .font(TextStyle {
                        size: 17.0,
                        ..k.ty.body_medium
                    })
                    .color(k.c.text_base),
            ),
        )
        .child(
            IconButton::new(&icons::PLUS)
                .variant(IconButtonVariant::Ghost)
                .label("New chat")
                .help("New chat (⌘N)")
                .on_press(State::new_chat)
                .build(k),
        )
        .child(settings)
        .child(
            IconButton::new(&icons::EXPAND)
                .variant(IconButtonVariant::Ghost)
                .label("Open the main window")
                .on_press(State::open_main)
                .build(k),
        )
        .child(hide_button(k));
    let search = search_field(s, k);
    let filter = filter_control(s, k);
    let mut body = col().key("rows").w_full().px(8.0).pb(12.0).gap(1.0);
    if let Some(note) = engine_note(s, k) {
        body = body.child(note.mb(8.0));
    }
    body = match &s.list.chats {
        None => body.child(waiting(s, k)),
        Some(chats) => body.children(rows(s, k, chats)),
    };
    col()
        .w_full()
        .h_full()
        .child(header)
        .child(row().w_full().px(12.0).pb(8.0).child(search))
        .child(row().w_full().px(12.0).pb(8.0).child(filter))
        .child(
            col()
                .key("list")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(body),
        )
}

pub(super) fn search_field(s: &State, k: &Kit) -> El {
    TextInput::new(&s.list.query)
        .width(None)
        .height(SEARCH_HEIGHT)
        .placeholder("Search")
        .leading_icon(&icons::SEARCH)
        .clear_button()
        .on_edit(|s: &mut State| &mut s.list.query)
        .on_action(|s: &mut State, _: &mut Tx| {
            let mut query = TextEdit::default();
            query.focused = true;
            s.list.query = query;
        })
        .on_key(|s: &mut State, key, tx: &mut Tx| {
            if key.key == rune::Key::Escape {
                let cleared = !s.list.query.text.is_empty();
                s.list.query = TextEdit::default();
                if s.window == Window::Main {
                    tx.blur();
                    return true;
                }
                return cleared;
            }
            if key.key != rune::Key::Enter {
                return false;
            }
            let first = filtered(s, Utc::now()).first().map(|c| c.id.clone());
            if let Some(id) = first {
                s.open_chat(id);
                tx.blur();
            }
            true
        })
        .build(k)
        .radius(SEARCH_HEIGHT / 2.0)
        .pl(4.0)
        .key("search")
}

fn filter_control(s: &State, k: &Kit) -> El {
    let labels = ListFilter::ALL.map(ListFilter::label);
    let picked = ListFilter::ALL.iter().position(|f| *f == s.list.filter);
    SegmentedControl::new(&labels, picked)
        .label("Show")
        .width(None)
        .on_pick(|s: &mut State, i, _: &mut Tx| s.list.filter = ListFilter::ALL[i])
        .build(k)
        .key("filter")
}

pub(super) fn waiting(s: &State, k: &Kit) -> El {
    if !s.engine_starting
        && let Some(why) = &s.list.error
    {
        return empty(k, why);
    }
    row()
        .w_full()
        .py(24.0)
        .justify_center()
        .child(busy(18.0, k))
}

pub(super) fn empty(k: &Kit, why: &str) -> El {
    row()
        .w_full()
        .py(24.0)
        .justify_center()
        .child(text(why).font(k.ty.ui).color(k.c.text_muted).wrap())
}

pub(super) fn filtered(s: &State, now: DateTime<Utc>) -> Vec<&Chat> {
    let trimmed = s.list.query.text.trim();
    let lower = (!trimmed.is_ascii()).then(|| trimmed.to_lowercase());
    let prefs = s.prefs.borrow();
    s.list
        .chats
        .iter()
        .flatten()
        .filter(|c| {
            keeps(s.list.filter, &prefs, c, now)
                && (trimmed.is_empty() || matches_query(c, trimmed, lower.as_deref()))
        })
        .collect()
}

fn keeps(filter: ListFilter, prefs: &crate::prefs::Prefs, c: &Chat, now: DateTime<Utc>) -> bool {
    match filter {
        ListFilter::All => true,
        ListFilter::Working => c.is_working(),
        ListFilter::Done => is_done_with(prefs, c),
        ListFilter::Recent => now - c.active_at() <= RECENT,
    }
}

pub(super) fn is_done_with(prefs: &crate::prefs::Prefs, c: &Chat) -> bool {
    matches!(c.status, Status::Idle) && prefs.unseen(c)
}

fn contains_ascii_ci(hay: &str, needle: &str) -> bool {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

fn matches_query(c: &Chat, trimmed: &str, lower: Option<&str>) -> bool {
    let project = c.project.as_ref().map_or("", |p| p.name.as_str());
    let hay = [
        c.title(),
        project,
        c.last_message_preview.as_deref().unwrap_or_default(),
    ];
    match lower {
        None => hay.iter().any(|h| contains_ascii_ci(h, trimmed)),
        Some(q) => hay.iter().any(|h| h.to_lowercase().contains(q)),
    }
}

pub(super) fn none_shown(s: &State, chats: &[Chat], shown: &[&Chat]) -> Option<&'static str> {
    if !shown.is_empty() {
        return None;
    }
    if !s.list.query.text.trim().is_empty() {
        return Some("No chats match your search");
    }
    if chats.is_empty() {
        return Some("No chats yet");
    }
    Some(match s.list.filter {
        ListFilter::All => "No chats yet",
        ListFilter::Working => "No chat is working",
        ListFilter::Done => "No finished chats to look at",
        ListFilter::Recent => "No chats active in the last 15 minutes",
    })
}

pub(super) fn groups<'a>(chats: Vec<&'a Chat>) -> Vec<(&'a str, Vec<&'a Chat>)> {
    let mut groups: Vec<(&'a str, Vec<&'a Chat>)> = Vec::new();
    let mut index: rustc_hash::FxHashMap<&'a str, usize> = rustc_hash::FxHashMap::default();
    for c in chats {
        let key = c.project.as_ref().map_or("home", |p| p.id.as_str());
        if let Some(&at) = index.get(key) {
            groups[at].1.push(c);
        } else {
            index.insert(key, groups.len());
            groups.push((key, vec![c]));
        }
    }
    groups
}

fn rows(s: &State, k: &Kit, chats: &[Chat]) -> Vec<El> {
    let now = Utc::now();
    let shown = filtered(s, now);
    if let Some(why) = none_shown(s, chats, &shown) {
        return vec![empty(k, why)];
    }
    let prefs = s.prefs.borrow();
    if !s.list.query.text.trim().is_empty() {
        return shown
            .into_iter()
            .map(|c| chat_row(s, &prefs, k, c, true, now))
            .collect();
    }
    let mut out = Vec::new();
    for (key, items) in groups(shown) {
        let collapsed = prefs.collapsed.contains(key);
        let mut area = project_area(s, k, key, items[0].project.as_ref())
            .gap(1.0)
            .child(section(k, key, &items, collapsed));
        if collapsed {
            out.push(area);
            continue;
        }
        let limit = s.list.more.get(key).copied().unwrap_or(GROUP_CHATS);
        area = area.children(
            items
                .iter()
                .take(limit)
                .map(|c| chat_row(s, &prefs, k, c, false, now)),
        );
        if items.len() > limit {
            let key = key.to_owned();
            area = area.child(
                row().key("more").w_full().pl(2.0).child(
                    Button::new("Show more")
                        .variant(ButtonVariant::Ghost)
                        .on_press(move |s: &mut State| {
                            let shown = s.list.more.entry(key.clone()).or_insert(GROUP_CHATS);
                            *shown += GROUP_CHATS;
                        })
                        .build(k),
                ),
            );
        }
        out.push(area);
    }
    out
}

/// Holds a project's header and chats. A chat can be dropped anywhere on it.
pub(super) fn project_area(s: &State, k: &Kit, key: &str, project: Option<&Project>) -> El {
    let area = col()
        .key(format!("project-{key}"))
        .w_full()
        .radius(8.0)
        .fill(if s.list.drop_project.as_deref() == Some(key) {
            k.c.text_accent.alpha(0.1)
        } else {
            rune::Color::TRANSPARENT
        });
    match project {
        Some(project) => area.data(DropProject(project.id.clone())),
        None => area,
    }
}

fn section(k: &Kit, key: &str, items: &[&Chat], collapsed: bool) -> El {
    let project = items[0].project.as_ref();
    let live = items.iter().any(|c| c.is_working());
    let toggle = key.to_owned();
    let mut head = row()
        .key("folder")
        .w_full()
        .gap(8.0)
        .px(6.0)
        .pt(10.0)
        .pb(4.0)
        .center_y()
        .child(tile(project, 16.0))
        .child(
            text(project.map_or("No project", |p| p.name.as_str()))
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .truncate(),
        )
        .child(
            text(items.len().to_string())
                .font(k.ty.small)
                .color(k.c.text_faint),
        );
    if live {
        head = head.child(busy(10.0, k));
    }
    let chevron = icon(&icons::CHEV_DOWN, 14.0)
        .color(k.c.icon_faint)
        .rotate(if collapsed {
            -std::f32::consts::FRAC_PI_2
        } else {
            0.0
        });
    head.child(rune::spacer())
        .child(chevron)
        .on_press(move |s: &mut State| {
            s.prefs.borrow_mut().toggle_collapsed(&toggle);
            s.save_prefs();
        })
}

fn chat_row(
    s: &State,
    prefs: &crate::prefs::Prefs,
    k: &Kit,
    c: &Chat,
    with_project: bool,
    now: DateTime<Utc>,
) -> El {
    let t = tones(k);
    let unseen = is_done_with(prefs, c);
    let corner = match c.status {
        Status::Working => row()
            .gap(5.0)
            .center_y()
            .child(busy(10.0, k))
            .child(text("Working").font(k.ty.small).color(t.working)),
        Status::AwaitingInput => labelled(k, dot(t.input), "Input", t.input),
        Status::Errored => labelled(k, dot(t.failed), "Failed", t.failed),
        Status::Interrupted => labelled(k, dot(t.failed), "Stopped", t.failed),
        Status::Idle if unseen => {
            labelled(k, icon(&icons::CHECK, 12.0).color(t.done), "Done", t.done)
        }
        Status::Idle => row().child(
            text(ago(c.active_at(), now))
                .font(k.ty.small)
                .color(k.c.text_muted),
        ),
    };
    let model = c.model.as_deref().unwrap_or_default();
    let weight = if unseen { k.ty.ui_medium } else { k.ty.ui };
    let top = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            icon(icons::mark(model), 14.0)
                .color(k.c.icon_muted)
                .help(short_model(model)),
        )
        .child(
            text(c.title())
                .font(weight)
                .color(k.c.text_base)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(corner);
    let mut item = col().w_full().gap(3.0).child(top);
    if with_project {
        item = item.child(
            row()
                .w_full()
                .gap(5.0)
                .pl(22.0)
                .center_y()
                .child(tile(c.project.as_ref(), 12.0))
                .child(faint(
                    k,
                    c.project.as_ref().map_or("No project", |p| p.name.as_str()),
                )),
        );
    }
    let id = c.id.clone();
    let dragging = id.clone();
    k.interactive(
        item.key(format!("chat-{}", c.id))
            .px(8.0)
            .py(7.0)
            .radius(8.0),
    )
    .on_press({
        let id = id.clone();
        move |s: &mut State| s.open_chat(id.clone())
    })
    .opacity(if s.list.drag_chat.as_ref() == Some(&c.id) {
        0.45
    } else {
        1.0
    })
    .on_drag(move |s: &mut State, drag, tx| s.drag_chat(&dragging, drag, tx))
    .on_secondary_press(move |s: &mut State, at, tx| s.chat_menu(id.clone(), at, tx))
}

fn labelled(k: &Kit, lead: El, label: &str, color: rune::Color) -> El {
    row()
        .gap(5.0)
        .center_y()
        .child(lead)
        .child(text(label).font(k.ty.small).color(color))
}
