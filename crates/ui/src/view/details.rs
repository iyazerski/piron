use rune::color::hex;
use rune::{El, Link, ScrollSpec, TextStyle, Tx, col, icon, rich, row, text};
use rune_kit::{IconButton, IconButtonVariant, Kit};

use super::icons;
use super::widgets::{busy, diff_stats, head, head_titles, hide_button};
use crate::app::{Existing, State, Window};
use crate::data::{ChatDetails, PrState, QuotaWindow};
use crate::labels::{context_readout, quota_reset, quota_used};

pub fn toggle(s: &State, k: &Kit) -> El {
    let shown = s.window == Window::Main && s.prefs.borrow().show_details;
    let tip = if shown {
        "Hide chat details"
    } else {
        "Show chat details"
    };
    IconButton::new(&icons::INFO)
        .variant(if shown {
            IconButtonVariant::Neutral
        } else {
            IconButtonVariant::GhostMuted
        })
        .label(tip)
        .help(tip)
        .expanded(shown)
        .on_press(State::toggle_details)
        .build(k)
}

pub fn page(chat: &Existing, k: &Kit) -> El {
    let back = IconButton::new(&icons::BACK)
        .variant(IconButtonVariant::Ghost)
        .label("Back")
        .help("Back to the chat (⌘[)")
        .on_press(State::back)
        .build(k);
    col()
        .w_full()
        .h_full()
        .child(
            head("details-head")
                .child(back)
                .child(
                    head_titles().child(
                        text("Chat details")
                            .font(k.ty.ui_medium)
                            .color(k.c.text_base),
                    ),
                )
                .child(hide_button(k)),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(14.0)
                .child(card(chat, k))
                .scroll(ScrollSpec {
                    stick_bottom: false,
                }),
        )
}

pub fn card(chat: &Existing, k: &Kit) -> El {
    let project = chat
        .chat
        .as_ref()
        .and_then(|chat| chat.project.as_ref())
        .map(|project| project.name.as_str())
        .unwrap_or("Chat details");
    let mut body = col().w_full().padding(14.0).gap(12.0).child(
        text(project.to_owned())
            .font(k.ty.small)
            .color(k.c.text_muted)
            .truncate(),
    );
    body = match &chat.details {
        None => body.child(busy(14.0, k)),
        Some(Err(error)) => body.child(
            text(error.clone())
                .font(k.ty.small)
                .color(k.c.danger.fg)
                .wrap(),
        ),
        Some(Ok(details)) => content(body, details, k),
    };
    body.key("chat-details")
        .radius(14.0)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
}

fn content(mut body: El, details: &ChatDetails, k: &Kit) -> El {
    if let Some(counts) = details.changes.as_ref().filter(|c| c.files > 0) {
        let line = row()
            .w_full()
            .h(30.0)
            .center_y()
            .gap(8.0)
            .child(
                icon(&icons::DIFF, 16.0)
                    .color(k.c.icon_base)
                    .group_color(k.c.text_base),
            )
            .child(
                text("Changes")
                    .font(k.ty.ui)
                    .color(k.c.text_muted)
                    .group_color(k.c.text_base)
                    .grow(1.0),
            )
            .child(diff_stats(k, counts.additions, counts.deletions));
        body = body.child(
            line.radius(6.0)
                .hover_group()
                .label(format!(
                    "Show this chat's changes in {} files",
                    counts.files
                ))
                .on_press(State::open_chat_changes),
        );
    } else {
        let label = details.changes_error.as_deref().unwrap_or("No changes yet");
        body = body.child(
            text(label.to_owned())
                .font(k.ty.small)
                .color(k.c.text_faint)
                .wrap(),
        );
    }
    body = body
        .child(rule(k))
        .child(text("Pull requests").font(k.ty.small).color(k.c.text_faint));
    if details.pull_requests.is_empty() {
        body = body.child(
            text("No PR links yet")
                .font(k.ty.small)
                .color(k.c.text_faint),
        );
    } else {
        let links = details.pull_requests.iter().map(|pr| {
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(icon(icons::pr_host(&pr.url), 14.0).color(k.c.icon_faint))
                .children(pr.state.map(pr_state))
                .child(
                    rich(&pr.label, Vec::new())
                        .font(k.ty.small)
                        .color(k.c.text_base)
                        .truncate()
                        .min_w(0.0)
                        .link(Link::new(0..pr.label.len(), pr.url.clone()))
                        .on_link(|s: &mut State, url: &str, tx: &mut Tx| s.open_link(url, tx)),
                )
        });
        body = body.child(
            col()
                .w_full()
                .max_h(150.0)
                .gap(8.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(links),
        );
    }
    if !details.quota.is_empty() {
        let now = chrono::Utc::now();
        body = body
            .child(rule(k))
            .child(text("Usage limits").font(k.ty.small).color(k.c.text_faint))
            .children(
                details
                    .quota
                    .iter()
                    .map(|window| limit(window, now, k, k.c.text_accent)),
            );
    }
    let compactions = format!(
        "{} {}",
        details.compactions,
        if details.compactions == 1 {
            "compaction"
        } else {
            "compactions"
        }
    );
    let usage = details.context_usage;
    let context = usage
        .window
        .filter(|w| *w > 0)
        .map(|window| format!("{} context", context_readout(usage.tokens, window)));
    let cost = crate::labels::dollars(details.spent.cost);
    let totals = [Some(compactions), context, Some(cost)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    body.child(rule(k))
        .child(text("Current session").font(k.ty.small).color(k.c.text_faint))
        .child(
            text(totals)
                .font(TextStyle {
                    size: 11.0,
                    ..k.ty.ui
                })
                .color(k.c.text_muted)
                .wrap()
                .label("Session totals: compactions, context used of the model's window, and cost in US dollars"),
        )
}

/// GitHub's dark-theme colours, since Piron is dark only.
fn pr_state(state: PrState) -> El {
    let (glyph, colour, label) = match state {
        PrState::Open => (&icons::PR_OPEN, "#3fb950", "Open"),
        PrState::Draft => (&icons::PR_DRAFT, "#9198a1", "Draft"),
        PrState::Merged => (&icons::PR_MERGED, "#ab7df8", "Merged"),
        PrState::Closed => (&icons::PR_CLOSED, "#f85149", "Closed"),
    };
    icon(glyph, 14.0)
        .color(hex(colour).unwrap_or_else(|| panic!("bad colour {colour}")))
        .label(label)
}

pub(super) fn quota_meter(window: &QuotaWindow, k: &Kit, height: f32, normal: rune::Color) -> El {
    let fraction = if window.used.is_finite() {
        window.used.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let fill = if fraction >= 0.9 {
        k.c.danger.fg
    } else if fraction >= 0.75 {
        k.c.warning.fg
    } else {
        normal
    };
    rune::el()
        .w_full()
        .h(height)
        .radius(2.0)
        .fill(k.c.border_muted)
        .child(
            rune::el()
                .w_frac(fraction as f32)
                .h(height)
                .radius(2.0)
                .fill(fill),
        )
}

pub(super) fn limit(
    window: &QuotaWindow,
    now: chrono::DateTime<chrono::Utc>,
    k: &Kit,
    normal: rune::Color,
) -> El {
    let used = quota_used(window);
    let reset = quota_reset(window, now);
    let mut out = col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    text(window.label.clone())
                        .font(k.ty.small)
                        .color(k.c.text_base)
                        .grow(1.0),
                )
                .child(text(used.clone()).font(k.ty.small).color(k.c.text_muted)),
        )
        .child(quota_meter(window, k, 4.0, normal));
    if let Some(reset) = &reset {
        out = out.child(
            text(reset.clone())
                .font(TextStyle {
                    size: 11.0,
                    ..k.ty.ui
                })
                .color(k.c.text_faint),
        );
    }
    out.key(format!("limit-{}", window.label)).label(format!(
        "{}: {used}{}",
        window.label,
        reset
            .map(|r| format!(", {}", r.to_lowercase()))
            .unwrap_or_default()
    ))
}

fn rule(k: &Kit) -> El {
    rune::el().w_full().h(1.0).fill(k.c.border_muted)
}
