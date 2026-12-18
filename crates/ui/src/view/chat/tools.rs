use rune::{Color, El, Spring, SpringPair, TextStyle, Transition, Tx, col, el, icon, row, text};
use rune_kit::Kit;
use rune_theme_opencode::file_icons;

use super::disclosure::{
    RAIL_X, TOOL_HEADER_HEIGHT, TOOL_TEXT, chevron, disclosure_fade, is_open, rail_text,
    toggle_group,
};
use crate::app::{Existing, State};
use crate::data::ToolState;
use crate::labels::{ToolCall, tool_summary};
use crate::view::icons;
use crate::view::widgets::{busy, tones};

const TOOL_ROW_HEIGHT: f32 = 28.0;
const RAIL_TEXT_X: f32 = 12.0 + 4.0 + 14.0 + 8.0;

fn tool_entrance() -> Transition {
    Transition::offset(0.0, 5.0)
        .combined(Transition::opacity())
        .springs(SpringPair::new(Spring::new(0.18, 0.0), Spring::NONE))
}

fn status_icon(state: ToolState, icon: El) -> El {
    let key = if state == ToolState::Running {
        "running"
    } else {
        "result"
    };
    let fade = Spring::new(0.14, 0.0);
    icon.key(key)
        .transition(Transition::opacity().springs(SpringPair::new(fade, fade)))
}

pub(super) enum Step<'a> {
    Tool(ToolCall<'a>),
    Thought(usize, &'a str),
}

pub(super) fn tool_group(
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
    let toggle = key.to_owned();
    let head = row()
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
        )
        .radius(6.0)
        .shrink()
        .hover_group()
        .on_press(move |s: &mut State| toggle_group(s, &toggle, open));
    let mut group = col()
        .key(format!("tools-{key}"))
        .w_full()
        .transition(Transition::none())
        .child(row().w_full().transition(tool_entrance()).child(head));
    if open {
        let last = steps.len().saturating_sub(1);
        let rail = steps.iter().enumerate().map(|(n, step)| match step {
            Step::Tool(tool) => {
                tool_step(page, k, key, tool, n == last).transition(tool_entrance())
            }
            Step::Thought(i, text) => {
                let key = format!("{key}:{i}");
                let open = is_open(page, &key, false);
                thought_row(k, &key, text, live == Some(*i), open, n == last)
            }
        });
        group = group.child(col().w_full().ml(RAIL_X).children(rail));
    }
    group
}

fn tool_step(page: &Existing, k: &Kit, group_key: &str, tool: &ToolCall, last: bool) -> El {
    if tool.calls.is_empty() {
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
    let mut subject = row().center_y().gap(6.0).min_w(0.0);
    if tool.helper.is_some() {
        subject = subject.child(
            text(tool.preview())
                .font(rail_text(k))
                .color(tint)
                .group_color(hover)
                .truncate()
                .min_w(0.0),
        );
    }
    subject = subject.child(chevron(k, open));
    if tool.name != "codemode" {
        subject = subject.child(
            text(format!("{} calls", tool.calls.len()))
                .font(rail_text(k))
                .color(tint)
                .group_color(hover),
        );
    }
    let title = if tool.name == "codemode" {
        tool.verb()
    } else {
        tool.name
    };
    let lead = status_icon(tool.state, lead);
    let head = rail_row(k, last && !open, lead, title, tint, Some(hover), subject)
        .hover_group()
        .on_press(move |s: &mut State| toggle_group(s, &key, open));
    let mut out = col().key(format!("calls-{}", tool.id)).w_full().child(head);
    if open {
        let mut children = col().w_full().pl(RAIL_TEXT_X).border_sides(
            [0.0, 0.0, 0.0, if last { 0.0 } else { 1.0 }],
            k.c.border_muted,
        );
        for call in tool.calls {
            children = children.child(
                tool_row(page, k, group_key, &ToolCall::from(call), false)
                    .transition(tool_entrance()),
            );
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
                        if output.running {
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
    let lead = status_icon(tool.state, lead);
    let key = format!("{group_key}#tool#{}", tool.id);
    let anchor = format!("tool-{key}");
    if tool.on_file() {
        let subject = file_badge(k, tool.subject, failed);
        return rail_row(k, last, lead, tool.verb(), tint, None, subject).key(anchor);
    }
    // The row is cut to its width anyway, so don't shape the rest of a long command.
    let subject = text(tool.preview())
        .font(rail_text(k))
        .color(tint)
        .truncate()
        .min_w(0.0);
    if tool.subject.is_empty() && tool.error.is_none() {
        return rail_row(k, last, lead, tool.verb(), tint, None, subject).key(anchor);
    }
    let hover = if failed { tint } else { k.c.text_base };
    let open = is_open(page, &key, false);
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
        let mut body = col()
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
            );
        if let Some(error) = tool.error {
            body = body.child(
                text(error.to_owned())
                    .font(rail_text(k))
                    .color(tones(k).failed)
                    .wrap_anywhere()
                    .selectable(true),
            );
        }
        out = out.child(body);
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

pub(super) fn inline_files(md: rune_kit::Markdown, k: &Kit) -> rune_kit::Markdown {
    use rune::{InlineAlign, InlineBox};
    use rune_kit::markdown::{InlineBoxItem, InlineDecorations, Style};

    let k = k.clone();
    md.on_inline_text(move |ctx, text| {
        let mut out = InlineDecorations::new();
        // Include Rune's two padding spans around the code, not just the path.
        for spans in ctx.spans().windows(3) {
            let [
                (before, _, Style::CodePad),
                (start, end, Style::Code),
                (_, after, Style::CodePad),
            ] = spans
            else {
                continue;
            };
            let Some(at) = text[..*before as usize].strip_suffix('@').map(str::len) else {
                continue;
            };
            let path = &text[*start as usize..*end as usize];
            let label = crate::mentions::name(path);
            let width = rune::text::measure(label, &[], rail_text(&k), None)
                .0
                .ceil()
                + 33.0;
            let slot = InlineBox::new(width.min(250.0), 22.0).align(InlineAlign::TextCenter);
            let badge = file_badge(&k, path, false);
            out.push_inline_box(InlineBoxItem::replace(at..*after as usize, slot, badge));
        }
        out
    })
}
