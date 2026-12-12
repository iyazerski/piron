use rune::{El, SpringPair, TextStyle, Transition, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use crate::app::{ChatPage, Existing, Section, State};
use crate::labels;
use crate::view::icons;
use crate::view::widgets::{busy, tones};

pub(super) const RAIL_X: f32 = 8.0;
pub(super) const TOOL_HEADER_HEIGHT: f32 = 24.0;
pub(super) const TOOL_TEXT: f32 = 12.0;

pub(super) fn is_open(page: &Existing, key: &str, default: bool) -> bool {
    page.open_groups.get(key).copied().unwrap_or(default)
}

pub(super) fn disclosure_fade(k: &Kit) -> Transition {
    Transition::opacity().springs(SpringPair::new(k.motion.disclosure, k.motion.disclosure))
}

pub(super) fn chevron(k: &Kit, open: bool) -> El {
    icon(&icons::CHEV_DOWN, RAIL_X * 2.0)
        .color(k.c.icon_faint)
        .group_color(k.c.text_base)
        .rotate(if open {
            0.0
        } else {
            -std::f32::consts::FRAC_PI_2
        })
}

pub(super) fn toggle_group(s: &mut State, key: &str, open: bool) {
    if let Some(chat) = s.chat_mut().and_then(ChatPage::existing_mut) {
        chat.open_groups.insert(key.to_owned(), !open);
    }
}

pub(super) fn rail_text(k: &Kit) -> TextStyle {
    TextStyle {
        size: TOOL_TEXT,
        line_height: 18.0,
        ..k.ty.ui
    }
}

#[derive(Clone, Copy)]
pub(super) enum Fate {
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
pub(super) fn error_row(page: &Existing, k: &Kit, key: &str, raw: &str, fate: Fate) -> El {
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

pub(super) fn worked(k: &Kit, key: &str, millis: i64, open: bool) -> El {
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

pub(super) fn thinking(page: &Existing, k: &Kit, key: &str, text_in: &str, live: bool) -> El {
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
