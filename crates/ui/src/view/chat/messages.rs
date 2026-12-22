use std::rc::Rc;

use rune::{El, Image, Tx, col, el, row, text};
use rune_kit::markdown::MarkdownStyle;
use rune_kit::{ControlSize, IconButton, IconButtonVariant, Kit, Markdown, TextLink};

use super::disclosure::{Fate, error_row, is_open, thinking, worked};
use super::single_line;
use super::tools::{Step, tool_group};
use crate::app::{Existing, PreparedText, State, reveal_key};
use crate::data::{Message, MessageStatus, Part, Role};
use crate::labels::ToolCall;
use crate::view::{breaks, changes, code, composer, icons, theme};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Shade {
    Sent,
    Pending,
    Queued,
}

type Tile<'a> = (Option<&'a Image>, Option<(String, usize)>);

pub(super) fn user_bubble(
    page: &Existing,
    k: &Kit,
    style: &MarkdownStyle,
    key: &str,
    text_in: &str,
    images: Vec<Tile>,
    shade: Shade,
) -> El {
    let opacity = if shade == Shade::Sent { 1.0 } else { 0.6 };
    let shown = text_in.trim();
    let mut out = col().w_full().pl(40.0).items_end().gap(4.0);
    if !images.is_empty() {
        out = out.child(row().gap(6.0).children(images.into_iter().enumerate().map(
            |(i, (thumb, open))| {
                let tile = composer::thumb(k, thumb, 72.0).opacity(opacity);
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
            .fill(theme::message_bg(k))
            .child(prose(page, k, style, key, shown, false, true));
        out = out.child(row().w_full().justify_end().child(body.opacity(opacity)));
    }
    if shade == Shade::Queued {
        out = out.child(text("Queued").font(k.ty.text_xsmall).color(k.c.text_faint));
    }
    out
}

pub(super) fn note(k: &Kit, line: &str) -> El {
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

fn pieces(parts: &[Part]) -> Vec<Piece<'_>> {
    let mut out: Vec<Piece> = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let step = match part {
            Part::Tool {
                id,
                name,
                subject,
                error,
                state,
                calls,
            } => Step::Tool(ToolCall {
                id,
                name,
                subject: subject.as_deref().unwrap_or_default(),
                error: error.as_deref(),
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

pub(super) fn assistant(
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
            head = head.child(rune::spacer()).child(changes::button(k, counts));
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
            Piece::Part(i, Part::Text { text }) => vec![prose(
                page,
                k,
                style,
                &reveal_key(&m.id, i),
                text,
                streaming && i == last,
                false,
            )],
            Piece::Part(i, Part::Error { error, attempts }) => {
                let fate = match (i == last, streaming) {
                    (false, _) => Fate::Recovered(*attempts),
                    (true, true) => Fate::Retrying,
                    (true, false) => Fate::Ended {
                        attempts: *attempts,
                        hint: page.messages().last().is_some_and(|l| l.id == m.id),
                    },
                };
                vec![error_row(page, k, &reveal_key(&m.id, i), error, fate)]
            }
            Piece::Part(_, Part::Note { text }) => vec![note(k, text)],
            Piece::Part(..) => Vec::new(),
            Piece::Work(_, steps) if !steps.iter().any(|s| matches!(s, Step::Tool(_))) => steps
                .iter()
                .filter_map(|step| match step {
                    Step::Thought(i, text) => Some(thinking(
                        page,
                        k,
                        &reveal_key(&m.id, *i),
                        text,
                        streaming && *i == last,
                    )),
                    Step::Tool(_) => None,
                })
                .collect(),
            Piece::Work(i, steps) => {
                let key = reveal_key(&m.id, i);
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
    let text = if streaming {
        page.reveal.shown(key, text)
    } else {
        text
    };
    let (original, shown) = if hard_breaks && text.contains('\n') {
        let mut cache = page.prepared.borrow_mut();
        if let Some(entry) = cache.get(key)
            && entry.source.as_ref() == text
        {
            (
                entry.modified.then(|| Rc::clone(&entry.source)),
                entry.shown.to_string(),
            )
        } else {
            let source: Rc<str> = Rc::from(text);
            let shown = breaks::list_exits(text);
            let modified = shown.is_some();
            if cache.len() >= 256 {
                cache.clear();
            }
            cache.insert(
                key.to_owned(),
                PreparedText {
                    source: Rc::clone(&source),
                    shown: shown
                        .as_deref()
                        .map_or_else(|| Rc::clone(&source), Rc::from),
                    modified,
                },
            );
            (
                modified.then_some(source),
                shown.unwrap_or_else(|| text.to_owned()),
            )
        }
    } else {
        (None, text.to_owned())
    };
    let has_files = hard_breaks && shown.contains("@`");
    let has_backtick = shown.contains('`');
    let has_fence = shown.contains("```") || shown.contains("~~~");
    let has_dollar = shown.contains('$');
    let mut md = Markdown::new(shown)
        .key(key)
        .style(style.clone())
        .streaming(streaming)
        .streaming_motion(false)
        .wrap_anywhere(true)
        .hard_breaks(hard_breaks)
        .selectable(true)
        // Even with InputTransform, Rune copies whole blocks across a list exit,
        // including earlier unselected items. Keep every block mounted so our
        // selection mapper can resolve both endpoints against the original text.
        .copy_source(original.is_none())
        .windowed(original.is_none())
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
    if has_files {
        md = super::tools::inline_files(md, k);
    }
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
    let built = if streaming {
        // Fade only new words, not their enclosing Markdown blocks.
        md.reveal(page.reveal.fade).build(k).instant_entrances()
    } else {
        md.build(k)
    };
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

pub(super) fn footer(page: &Existing, k: &Kit, m: &Message) -> El {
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
