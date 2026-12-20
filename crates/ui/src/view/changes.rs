use rune::{El, TextStyle, auto_grow, col, icon, row, text, text_input};
use rune_kit::diff::{Annotation, DiffView};
use rune_kit::{
    Button, ButtonVariant, ControlSize, FileNode, IconButton, IconButtonVariant, Kit, Tree,
    TreeItem,
};
use rune_theme_opencode::file_icons;

use super::icons;
use super::widgets::{busy, diff_stats, head, head_titles, hide_button};
use crate::app::{ChangeTarget, Changes, CommentDraft, Existing, ReviewComment, State, Window};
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

pub fn page(s: &State, chat: &Existing, changes: &Changes, k: &Kit, width: f32) -> El {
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
    let wide = width >= 720.0;
    let show_tree = matches!(changes, Changes::Ready(page) if page.diff.files().len() > 1);
    let expanded = show_tree && s.diff_page().show_files.unwrap_or(wide);
    if show_tree {
        let tip = if expanded {
            "Hide changed files"
        } else {
            "Show changed files"
        };
        bar = bar.child(
            IconButton::new(&icons::FOLDER)
                .variant(if expanded {
                    IconButtonVariant::Neutral
                } else {
                    IconButtonVariant::Ghost
                })
                .label(tip)
                .help(tip)
                .expanded(expanded)
                .on_press(move |s: &mut State| s.diff_page_mut().show_files = Some(!expanded))
                .build(k),
        );
    }
    let comment_count = s.chat().map_or(0, |page| page.review_comments.len());
    if comment_count > 0 {
        let label = match comment_count {
            1 => "1 comment".to_owned(),
            n => format!("{n} comments"),
        };
        bar = bar.child(
            Button::new(label)
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .on_press(State::back)
                .build(k)
                .key("review-comments-count")
                .help("Return to chat to send comments"),
        );
    }
    let can_show_undo = matches!(changes, Changes::Ready(page) if !page.diff.files().is_empty());
    if can_show_undo {
        let working = chat.chat.as_ref().is_some_and(|c| c.is_working());
        let tip = if working {
            "Stop the chat before undoing its changes"
        } else {
            match chat.changes_of {
                ChangeTarget::Turn(_) => "Undo all changes in this turn",
                ChangeTarget::Chat => "Undo all changes in this chat",
            }
        };
        bar = bar.child(
            Button::new("Undo")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .disabled(chat.changes_loading || working)
                .on_press(State::ask_undo_changes)
                .build(k)
                .key("undo-changes")
                .help(tip),
        );
    }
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
        Changes::Ready(page) if page.diff.files().is_empty() => note().child(
            text(match chat.changes_of {
                ChangeTarget::Turn(_) => "No changes this turn",
                ChangeTarget::Chat => "No changes in this chat",
            })
            .font(k.ty.ui)
            .color(k.c.text_muted),
        ),
        Changes::Ready(page) => {
            let mut out = col().grow(1.0).min_w(0.0).min_h(0.0);
            if expanded && !wide {
                out = out.child(
                    file_tree(s, k)
                        .w_full()
                        .h(160.0)
                        .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted),
                );
            }
            if page.truncated {
                out = out.child(
                    text("The diff is too large to show whole.")
                        .font(k.ty.small)
                        .color(k.c.text_faint)
                        .px(14.0)
                        .py(6.0),
                );
            }
            let ann_kit = k.clone();
            let diff = DiffView::new(
                |s: &State| &s.diff_page().diff,
                |s| &mut s.diff_page_mut().diff,
            )
            .key("turn-diff")
            .on_comment(|s: &mut State, range, _| s.start_review_comment(range))
            .marked_line(|s: &State, file, side, line| {
                s.diff_page().marked_lines.contains(&(file, side, line))
            })
            .annotation(move |s: &State, ann: &Annotation| comment_annotation(s, ann, &ann_kit))
            .build(s, k);
            let mut panes = row().w_full().grow(1.0).min_h(0.0).child(out.child(diff));
            if expanded && wide {
                panes = panes.child(
                    file_tree(s, k)
                        .w(280.0)
                        .h_full()
                        .border_sides([0.0, 0.0, 0.0, 1.0], k.c.border_muted),
                );
            }
            panes
        }
    };
    col().w_full().h_full().child(bar).child(body)
}

fn file_tree(s: &State, k: &Kit) -> El {
    let tree = Tree::new(
        |s: &State| &s.diff_page().files,
        |s| &mut s.diff_page_mut().files,
        FileNode::label,
    )
    .name("Changed files")
    .row(|node, row| {
        let item = TreeItem::new(&node.name);
        match &node.data {
            Some(file) => item
                .icon(file_icons::file(&node.path))
                .changes(file.additions, file.deletions),
            None => item.icon(file_icons::folder(&node.path, row.expanded == Some(true))),
        }
    })
    .scroll_bar(true)
    .on_select(|s, path, tx| {
        let page = s.diff_page_mut();
        if let Some(file) = page.files.get(path).and_then(|node| node.data.as_ref()) {
            page.diff.set_collapsed(file.index, false);
            page.diff.scroll_to_file(file.index, tx);
        }
    })
    .build(s, k);
    col()
        .key("changes-tree")
        .padding(6.0)
        .fill(k.c.bg_base)
        .child(tree.grow(1.0).min_h(0.0))
}

fn comment_annotation(s: &State, ann: &Annotation, k: &Kit) -> El {
    let Some(page) = s.chat() else {
        return col();
    };
    if ann.id == "draft"
        && let Some(draft) = &page.comment_draft
    {
        return comment_editor(draft, k);
    }
    if let Some(id) = ann
        .id
        .strip_prefix("comment-")
        .and_then(|id| id.parse::<u64>().ok())
        && let Some(comment) = page.review_comments.iter().find(|c| c.id == id)
    {
        return comment_card(comment, k);
    }
    col()
}

fn comment_editor(draft: &CommentDraft, k: &Kit) -> El {
    let can_save = !draft.field.text.trim().is_empty();
    let field = text_input(&draft.field, k.ty.ui.lh(19.0))
        .key("review-comment-input")
        .label("Review comment")
        .description(
            "Press Return to save. Press Shift-Return for a new line. Press Escape to cancel.",
        )
        .w_full()
        .color(k.c.text_base)
        .placeholder("Write a review comment…", k.c.text_faint)
        .caret(k.c.text_base, k.selection())
        .spellcheck(true)
        .on_edit(State::review_comment_field)
        .on_submit(|s: &mut State, _| s.save_review_comment());
    let save_label = if draft.editing_id.is_some() {
        "Save"
    } else {
        "Add comment"
    };
    let card = col()
        .key("review-comment-editor")
        .w_full()
        .radius(12.0)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_base)
        .px(12.0)
        .pt(10.0)
        .pb(8.0)
        .gap(8.0)
        .child(auto_grow(field, 1, 6))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(draft.location())
                        .font(k.ty.text_xsmall)
                        .color(k.c.text_faint)
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0),
                )
                .child(
                    Button::new("Cancel")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .on_press(State::cancel_review_comment)
                        .build(k)
                        .key("review-comment-cancel"),
                )
                .child(
                    Button::new(save_label)
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Small)
                        .disabled(!can_save)
                        .on_press(State::save_review_comment)
                        .build(k)
                        .key("review-comment-save"),
                ),
        );
    col().w_full().px(12.0).py(6.0).child(card)
}

fn comment_card(comment: &ReviewComment, k: &Kit) -> El {
    let edit_id = comment.id;
    let delete_id = comment.id;
    let card = col()
        .key(format!("review-comment-{}", comment.id))
        .w_full()
        .radius(10.0)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
        .px(12.0)
        .py(8.0)
        .gap(4.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(icon(&icons::DIFF, 12.0).color(k.c.icon_faint))
                .child(
                    text(comment.location())
                        .font(k.ty.text_xsmall)
                        .color(k.c.text_faint)
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0),
                )
                .child(
                    IconButton::new(&icons::EDIT)
                        .variant(IconButtonVariant::GhostMuted)
                        .control_size(ControlSize::Small)
                        .label("Edit comment")
                        .on_press(move |s: &mut State| s.edit_review_comment(edit_id))
                        .build(k),
                )
                .child(
                    IconButton::new(&icons::DELETE)
                        .variant(IconButtonVariant::GhostDanger)
                        .control_size(ControlSize::Small)
                        .label("Delete comment")
                        .on_press(move |s: &mut State| s.delete_review_comment(delete_id))
                        .build(k),
                ),
        )
        .child(
            text(comment.body.as_str())
                .font(k.ty.small)
                .color(k.c.text_base)
                .wrap()
                .selectable(true),
        );
    col().w_full().px(12.0).py(6.0).child(card)
}

fn note() -> El {
    col()
        .w_full()
        .grow(1.0)
        .px(24.0)
        .justify_center()
        .items_center()
}
