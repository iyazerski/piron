use rune::{El, TextStyle, col, icon, row, text};
use rune_kit::diff::DiffView;
use rune_kit::{IconButton, IconButtonVariant, Kit};

use super::icons;
use super::widgets::{busy, diff_stats, head, head_titles, hide_button};
use crate::app::{ChangeTarget, Changes, Existing, State, Window};
use crate::data::TurnChanges;

pub fn button(k: &Kit, counts: &TurnChanges) -> El {
    let small = TextStyle {
        size: 12.0,
        ..k.ty.ui
    };
    let files = match counts.files {
        1 => "1 file".to_owned(),
        n => format!("{n} files"),
    };
    let turn = counts.turn.clone();
    let face = row()
        .key("turn-changes")
        .gap(6.0)
        .px(6.0)
        .h(24.0)
        .center_y()
        .radius(8.0)
        .child(
            icon(&icons::DIFF, 12.0)
                .color(k.c.icon_base)
                .group_color(k.c.text_base),
        )
        .child(
            text(files)
                .font(small)
                .color(k.c.text_muted)
                .group_color(k.c.text_base)
                .truncate()
                .min_w(0.0),
        )
        .child(diff_stats(
            k,
            u64::from(counts.additions),
            u64::from(counts.deletions),
        ))
        .child(
            icon(&icons::CHEV_DOWN, 12.0)
                .color(k.c.icon_faint)
                .group_color(k.c.text_base)
                .rotate(-std::f32::consts::FRAC_PI_2),
        );
    face.shrink()
        .hover_group()
        .label("Show the changes of this turn")
        .on_press(move |s: &mut State| s.open_changes(&turn))
}

pub fn page(s: &State, chat: &Existing, changes: &Changes, k: &Kit) -> El {
    let prompt = match &chat.changes_of {
        ChangeTarget::Turn(turn) => turn.parse::<i64>().ok().and_then(|at| {
            chat.messages()
                .find(|m| m.created_at == at)
                .map(|m| m.text().split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|t| !t.is_empty())
        }),
        ChangeTarget::Chat => None,
    };
    let title = prompt.unwrap_or_else(|| {
        let title = chat.chat.as_ref().map(|c| c.title()).unwrap_or_default();
        title.to_owned()
    });
    let back = IconButton::new(&icons::BACK)
        .variant(IconButtonVariant::Ghost)
        .label("Back")
        .help("Back to the chat (⌘[)")
        .on_press(State::back)
        .build(k);
    let titles = head_titles()
        .gap(1.0)
        .child(
            text(match chat.changes_of {
                ChangeTarget::Turn(_) => "Turn changes",
                ChangeTarget::Chat => "Chat changes",
            })
            .font(k.ty.ui_medium)
            .color(k.c.text_base)
            .truncate(),
        )
        .child(
            text(title)
                .font(k.ty.text_xsmall)
                .color(k.c.text_faint)
                .truncate(),
        );
    let mut bar = head("changes-head").child(back).child(titles);
    if matches!(chat.changes_of, ChangeTarget::Chat) || matches!(changes, Changes::Failed(_)) {
        let refresh = IconButton::new(&icons::REFRESH)
            .variant(IconButtonVariant::Ghost)
            .label("Refresh changes")
            .help("Refresh changes")
            .disabled(chat.changes_loading)
            .on_press(State::refresh_changes)
            .build(k);
        bar = bar.child(refresh);
    }
    if s.window == Window::Quick {
        bar = bar.child(hide_button(k));
    }
    let body = match changes {
        Changes::Loading => note().child(busy(18.0, k)),
        Changes::Failed(why) => note().child(
            text(format!("Couldn't load the changes: {why}"))
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .wrap(),
        ),
        Changes::Ready { diff, .. } if diff.files().is_empty() => note().child(
            text(match chat.changes_of {
                ChangeTarget::Turn(_) => "No changes this turn",
                ChangeTarget::Chat => "No changes in this chat",
            })
            .font(k.ty.ui)
            .color(k.c.text_muted),
        ),
        Changes::Ready { truncated, .. } => {
            let mut out = col().w_full().grow(1.0).min_h(0.0);
            if *truncated {
                out = out.child(
                    text("The diff is too large to show whole.")
                        .font(k.ty.small)
                        .color(k.c.text_faint)
                        .px(14.0)
                        .py(6.0),
                );
            }
            out.child(
                DiffView::new(State::diff, State::diff_mut)
                    .key("turn-diff")
                    .build(s, k),
            )
        }
    };
    col().w_full().h_full().child(bar).child(body)
}

fn note() -> El {
    col()
        .w_full()
        .grow(1.0)
        .px(24.0)
        .justify_center()
        .items_center()
}
