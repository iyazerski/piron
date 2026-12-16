use std::hash::{Hash, Hasher};

use chrono::{DateTime, Utc};
use rune::{Anim, El, Icon, col, el, icon, memo, row, text};
use rune_kit::shell::{ROW_HEIGHT, RowStatus, Sidebar, SidebarRow};
use rune_kit::{ControlSize, IconButton, IconButtonVariant, Kit};
use rustc_hash::FxHasher;

use super::icons;
use super::list;
use super::widgets::{busy, dot, tones, update_dot};
use crate::app::{GROUP_CHATS, ListFilter, State, project_drop_key};
use crate::data::{Chat, Status};
use crate::labels::ago;
use crate::prefs::Prefs;

const NAME_X: f32 = 16.0 + 6.0;

pub fn view(s: &State, k: &Kit) -> El {
    let now = Utc::now();
    let on_new = s.chat().is_some_and(|p| p.draft().is_some());
    let selected_chat = s.chat().and_then(|p| p.existing()).map(|c| c.id.as_str());
    let time_bucket = if s.list.filter == ListFilter::Recent {
        now.timestamp() / 5
    } else {
        now.timestamp() / 60
    };
    let version = {
        let mut h = FxHasher::default();
        k.ty.ui.size.to_bits().hash(&mut h);
        on_new.hash(&mut h);
        selected_chat.hash(&mut h);
        s.engine_starting.hash(&mut h);
        s.list.error.hash(&mut h);
        s.list.filter.hash(&mut h);
        s.list.query.hash(&mut h);
        s.list.drag_chat.hash(&mut h);
        s.list.drop_project.hash(&mut h);
        if !s.list.more.is_empty() {
            let mut more: Vec<(&str, usize)> = s
                .list
                .more
                .iter()
                .map(|(key, &limit)| (key.as_str(), limit))
                .collect();
            more.sort_unstable_by_key(|(key, _)| *key);
            more.hash(&mut h);
        }
        s.list.chats.hash(&mut h);
        let prefs = s.prefs.borrow();
        (prefs.accent as u8).hash(&mut h);
        prefs.available_release.is_some().hash(&mut h);
        prefs.collapsed.hash(&mut h);
        prefs.seen_rev().hash(&mut h);
        time_bucket.hash(&mut h);
        h.finish()
    };
    memo("sidebar", version, || build_view(s, k, on_new, now))
}

fn build_view(s: &State, k: &Kit, on_new: bool, now: DateTime<Utc>) -> El {
    let search = if s.list.query.focused || !s.list.query.text.is_empty() {
        list::search_field(s, k)
    } else {
        SidebarRow::new("Search")
            .icon(&icons::SEARCH)
            .detail("⌘F")
            .on_select(|s: &mut State, _| s.list.query.focused = true)
            .build(k)
            .key("search-row")
    };
    let settings = if s.prefs.borrow().available_release.is_some() {
        update_row(k, "Settings", &icons::SETTINGS, false)
            .description("⌘, · Piron update available")
            .child(el().grow(1.0))
            .child(
                text("⌘,")
                    .font(k.ty.small)
                    .color(k.c.text_faint)
                    .a11y_hidden(),
            )
    } else {
        SidebarRow::new("Settings")
            .icon(&icons::SETTINGS)
            .detail("⌘,")
            .build(k)
    }
    .key("settings")
    .on_press(State::open_settings)
    .role("listitem");
    let mut bar = Sidebar::new()
        .label("Chats")
        .header(
            SidebarRow::new("New chat")
                .icon(&icons::NEW_CHAT)
                .detail("⌘N")
                .selected(on_new)
                .on_select(|s: &mut State, _| {
                    if s.chat().and_then(|p| p.draft()).is_none() {
                        s.new_chat();
                    }
                })
                .build(k)
                .key("new"),
        )
        .header(search)
        .footer(settings);
    let Some(chats) = &s.list.chats else {
        return bar.child(list::waiting(s, k)).build(k);
    };
    let shown = list::filtered(s, now);
    if let Some(why) = list::none_shown(s, chats, &shown) {
        return bar.child(list::empty(k, why)).build(k);
    }
    let prefs = s.prefs.borrow();
    if !s.list.query.text.trim().is_empty() {
        return shown
            .into_iter()
            .fold(bar, |bar, c| {
                bar.child(chat_row(s, &prefs, k, c, true, now))
            })
            .build(k);
    }
    bar = bar.child(
        text("Projects")
            .font(k.ty.small)
            .color(k.c.text_faint)
            .px(8.0)
            .pt(10.0)
            .pb(4.0)
            .key("projects"),
    );
    for (key, items) in list::groups(shown) {
        bar = bar.child(project(s, &prefs, k, key, &items, now));
    }
    bar.build(k)
}

// SidebarRow stretches its label, so its status and trailing slots both sit at the far edge.
pub(super) fn update_row(k: &Kit, title: &str, glyph: &'static Icon, selected: bool) -> El {
    let (ink, tint) = if selected {
        (k.c.text_base, k.c.icon_base)
    } else {
        (k.c.text_muted, k.c.icon_muted)
    };
    let mut item = row()
        .label(title)
        .description("Piron update available")
        .w_full()
        .h(k.text_size(ROW_HEIGHT))
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(k.radius.md)
        .motion(k.motion.control)
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .focusable(true)
        .focus_selected(selected)
        .child(icon(glyph, k.text_size(16.0)).color(tint).a11y_hidden())
        .child(text(title).font(k.ty.ui).color(ink).a11y_hidden())
        .child(update_dot(k));
    if selected {
        item = item.fill(k.c.pressed);
    }
    k.interactive(item)
}

fn project(
    s: &State,
    prefs: &Prefs,
    k: &Kit,
    key: &str,
    items: &[&Chat],
    now: DateTime<Utc>,
) -> El {
    let project = items[0].project.as_ref();
    let name = project.map_or("No project", |p| p.name.as_str());
    let collapsed = prefs.collapsed.contains(key);
    let toggle = key.to_owned();
    let id = project.map(|p| p.id.clone());
    let folder = SidebarRow::new(name)
        .icon(if collapsed {
            &icons::FOLDER
        } else {
            &icons::FOLDER_OPEN
        })
        .on_select(move |s: &mut State, _| {
            s.prefs.borrow_mut().toggle_collapsed(&toggle);
            s.save_prefs();
        })
        .trailing(
            IconButton::new(&icons::PLUS)
                .variant(IconButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .label(format!("New chat in {name}"))
                .help(format!("New chat in {name}"))
                .on_press(move |s: &mut State| s.new_chat_in(id.clone()))
                .build(k)
                .focusable(false)
                .group_opacity(0.0, 1.0),
        );
    // Pointer only: with selection following focus, the arrows would open and
    // close it as they passed.
    let folder = folder
        .build(k)
        .focusable(false)
        .expanded(!collapsed)
        .key("folder");
    let mut out = col()
        .key(project_drop_key(key))
        .radius(8.0)
        .fill(if s.list.drop_project.as_deref() == Some(key) {
            k.c.text_accent.alpha(0.1)
        } else {
            rune::Color::TRANSPARENT
        })
        .w_full()
        .gap(2.0)
        .pb(8.0)
        .motion(k.motion.disclosure)
        .child(folder);
    if collapsed {
        return out;
    }
    let limit = s.list.more.get(key).copied().unwrap_or(GROUP_CHATS);
    out = out.children(
        items
            .iter()
            .take(limit)
            .map(|c| chat_row(s, prefs, k, c, false, now)),
    );
    if items.len() > limit {
        let more_key = key.to_owned();
        let more = row()
            .w_full()
            .h(ROW_HEIGHT)
            .pl(8.0 + NAME_X)
            .center_y()
            .radius(k.radius.md)
            .child(text("Show more").font(k.ty.ui).color(k.c.text_faint));
        out = out.child(
            k.interactive(more)
                .key("more")
                .role("button")
                .label(format!("Show more chats in {name}"))
                .on_press(move |s: &mut State| {
                    *s.list.more.entry(more_key.clone()).or_insert(GROUP_CHATS) += GROUP_CHATS;
                }),
        );
    }
    out
}

fn chat_row(
    s: &State,
    prefs: &Prefs,
    k: &Kit,
    c: &Chat,
    with_project: bool,
    now: DateTime<Utc>,
) -> El {
    let t = tones(k);
    let unseen = list::is_done_with(prefs, c);
    let (status, said) = match c.status {
        // Not `RowStatus::Busy`: its spinner redraws the window at 60 frames a second.
        Status::Working => (Some(RowStatus::Other(busy(12.0, k))), Some("Working")),
        Status::AwaitingInput => (Some(RowStatus::Attention), Some("Needs your input")),
        Status::Errored => (Some(RowStatus::Other(dot(t.failed))), Some("Failed")),
        Status::Interrupted => (Some(RowStatus::Other(dot(t.failed))), Some("Stopped")),
        Status::Idle if unseen => (Some(RowStatus::Unread), None),
        Status::Idle => (None, None),
    };
    let id = c.id.clone();
    let mut r = SidebarRow::new(c.title());
    if c.status != Status::Working {
        r = r.detail(ago(c.active_at(), now));
    }
    r = r
        .selected(s.shows_chat(&c.id))
        .on_select(move |s: &mut State, _| {
            if !s.shows_chat(&id) {
                s.open_chat(id.clone());
            }
        });
    if let Some(status) = status {
        r = r.status(status);
    }
    if unseen {
        r = r.title_style(k.ty.ui_medium);
    }
    if with_project {
        r = r.subtitle(c.project.as_ref().map_or("No project", |p| p.name.as_str()));
    } else {
        r = r.avatar(el());
    }
    let id = c.id.clone();
    let dragging = id.clone();
    let mut out = r
        .build(k)
        .key(format!("chat-{}", c.id))
        .opacity(if s.list.drag_chat.as_ref() == Some(&c.id) {
            0.45
        } else {
            1.0
        })
        .on_drag(move |s: &mut State, drag, tx| s.drag_chat(&dragging, drag, tx))
        .on_secondary_press(move |s: &mut State, at, tx| s.chat_menu(id.clone(), at, tx));
    if let Some(said) = said {
        out = out.help(said);
    }
    out
}
