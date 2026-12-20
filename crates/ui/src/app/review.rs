use rune::TextEdit;
use rune_kit::diff::{Annotation, DiffState, LineRange, LineRef, Side};

use super::{Changes, ChatPage, Page, State, Target};

/// A saved diff review comment waiting to be sent with the next chat message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewComment {
    pub id: u64,
    pub path: String,
    pub start: LineRef,
    pub end: LineRef,
    pub anchor_line: String,
    pub snippet: String,
    pub body: String,
}

impl ReviewComment {
    pub fn location(&self) -> String {
        format_location(&self.path, self.start, self.end)
    }

    pub fn short_location(&self) -> String {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        format_location(name, self.start, self.end)
    }
}

/// The open inline comment editor in the diff viewer.
pub struct CommentDraft {
    pub editing_id: Option<u64>,
    pub path: String,
    pub start: LineRef,
    pub end: LineRef,
    pub anchor_line: String,
    pub snippet: String,
    pub field: TextEdit,
}

impl CommentDraft {
    pub fn location(&self) -> String {
        format_location(&self.path, self.start, self.end)
    }
}

fn format_location(path: &str, start: LineRef, end: LineRef) -> String {
    let side_tag = |s: Side| if s == Side::Old { " (old)" } else { "" };
    if start == end {
        return format!("{path}:{}{}", start.line, side_tag(start.side));
    }
    if start.side == end.side {
        let (lo, hi) = (start.line.min(end.line), start.line.max(end.line));
        return format!("{path}:{lo}–{hi}{}", side_tag(start.side));
    }
    format!(
        "{path}:{}{}–{}{}",
        start.line,
        side_tag(start.side),
        end.line,
        side_tag(end.side)
    )
}

fn code_fence(code: &str) -> String {
    let mut longest = 0usize;
    let mut run = 0usize;
    for byte in code.bytes() {
        if byte == b'`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat(longest.max(2) + 1)
}

/// Format queued review comments and optional composer text as one message.
pub fn format_prompt(comments: &[ReviewComment], typed: &str) -> String {
    if comments.is_empty() {
        return typed.to_owned();
    }
    let mut out = String::from("Review comments:\n");
    for comment in comments {
        out.push_str("\n- `");
        out.push_str(&comment.location());
        out.push_str("`\n");
        if !comment.snippet.is_empty() {
            let fence = code_fence(&comment.snippet);
            out.push_str("  ");
            out.push_str(&fence);
            out.push('\n');
            for line in comment.snippet.lines() {
                out.push_str("  ");
                out.push_str(line);
                out.push('\n');
            }
            out.push_str("  ");
            out.push_str(&fence);
            out.push('\n');
        }
        for line in comment.body.lines() {
            out.push_str("  ");
            out.push_str(line);
            out.push('\n');
        }
    }
    if !typed.is_empty() {
        out.push('\n');
        out.push_str(typed);
    }
    out.trim_end().to_owned()
}

fn extract_snippet(diff: &DiffState, range: LineRange) -> Option<(String, String, String)> {
    let file = diff.files().get(range.file)?;
    let path = file.path().to_owned();
    let anchor_line = diff
        .line_text(range.file, range.end)
        .unwrap_or_default()
        .to_owned();
    let snippet = if range.start.side == range.end.side {
        let (lo, hi) = (
            range.start.line.min(range.end.line),
            range.start.line.max(range.end.line),
        );
        (lo..=hi)
            .filter_map(|line| diff.line_text(range.file, LineRef::new(range.start.side, line)))
            .collect::<Vec<_>>()
            .join("\n")
    } else if diff.selection() == Some(range)
        && let Some(selected) = diff.selected_text()
    {
        selected
    } else {
        range_hunk_lines(file, range.start, range.end)
            .into_iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    Some((path, anchor_line, snippet))
}

fn line_matches(line: &rune_kit::diff::Line, target: LineRef) -> bool {
    match target.side {
        Side::Old => line.old == Some(target.line),
        Side::New => line.new == Some(target.line),
    }
}

fn range_hunk_lines(
    file: &rune_kit::diff::FileDiff,
    start: LineRef,
    end: LineRef,
) -> Vec<&rune_kit::diff::Line> {
    let mut lines = Vec::new();
    let mut closing = None;
    for line in file.hunks.iter().flat_map(|h| &h.lines) {
        if let Some(target) = closing {
            lines.push(line);
            if line_matches(line, target) {
                break;
            }
        } else if line_matches(line, start) {
            lines.push(line);
            if line_matches(line, end) {
                break;
            }
            closing = Some(end);
        } else if line_matches(line, end) {
            lines.push(line);
            closing = Some(start);
        }
    }
    lines
}

fn matched_lines(
    diff: &DiffState,
    file: usize,
    start: LineRef,
    end: LineRef,
    out: &mut Vec<(usize, Side, u32)>,
) {
    if start.side == end.side {
        let (lo, hi) = (start.line.min(end.line), start.line.max(end.line));
        for line in lo..=hi {
            out.push((file, start.side, line));
        }
        return;
    }
    let Some(file_diff) = diff.files().get(file) else {
        return;
    };
    for line in range_hunk_lines(file_diff, start, end) {
        if let Some(n) = line.old {
            out.push((file, Side::Old, n));
        }
        if let Some(n) = line.new {
            out.push((file, Side::New, n));
        }
    }
}

impl State {
    pub fn start_review_comment(&mut self, range: LineRange) {
        let Some(page) = self.chat_mut() else { return };
        let Some(Changes::Ready(diff_page)) =
            page.existing().and_then(|chat| chat.changes.as_ref())
        else {
            return;
        };
        let Some((path, anchor_line, snippet)) = extract_snippet(&diff_page.diff, range) else {
            return;
        };
        let mut field = TextEdit::default();
        field.focused = true;
        page.comment_draft = Some(CommentDraft {
            editing_id: None,
            path,
            start: range.start,
            end: range.end,
            anchor_line,
            snippet,
            field,
        });
        self.sync_diff_annotations();
    }

    pub fn edit_review_comment(&mut self, id: u64) {
        let Some(page) = self.chat_mut() else { return };
        let Some(comment) = page.review_comments.iter().find(|c| c.id == id) else {
            return;
        };
        let mut field = TextEdit::new(comment.body.clone());
        field.set_selection(field.text.len(), field.text.len());
        field.focused = true;
        page.comment_draft = Some(CommentDraft {
            editing_id: Some(id),
            path: comment.path.clone(),
            start: comment.start,
            end: comment.end,
            anchor_line: comment.anchor_line.clone(),
            snippet: comment.snippet.clone(),
            field,
        });
        self.sync_diff_annotations();
    }

    pub fn save_review_comment(&mut self) {
        let next_id = self.next_comment + 1;
        let mut used_next = false;
        let Some(page) = self.chat_mut() else { return };
        let Some(draft) = page.comment_draft.take() else {
            return;
        };
        let body = draft.field.text.trim().to_owned();
        if !body.is_empty() {
            if let Some(editing_id) = draft.editing_id {
                if let Some(existing) = page.review_comments.iter_mut().find(|c| c.id == editing_id)
                {
                    existing.body = body;
                }
            } else {
                used_next = true;
                page.review_comments.push(ReviewComment {
                    id: next_id,
                    path: draft.path,
                    start: draft.start,
                    end: draft.end,
                    anchor_line: draft.anchor_line,
                    snippet: draft.snippet,
                    body,
                });
            }
        }
        if used_next {
            self.next_comment = next_id;
        }
        self.sync_diff_annotations();
    }

    pub fn cancel_review_comment(&mut self) {
        if let Some(page) = self.chat_mut()
            && page.comment_draft.take().is_some()
        {
            self.sync_diff_annotations();
        }
    }

    pub fn delete_review_comment(&mut self, id: u64) {
        let Some(page) = self.chat_mut() else { return };
        let before = page.review_comments.len();
        page.review_comments.retain(|c| c.id != id);
        let cleared_draft = page
            .comment_draft
            .as_ref()
            .is_some_and(|d| d.editing_id == Some(id));
        if cleared_draft {
            page.comment_draft = None;
        }
        if page.review_comments.len() != before || cleared_draft {
            self.sync_diff_annotations();
        }
    }

    pub fn clear_review_comments(&mut self) {
        let Some(page) = self.chat_mut() else { return };
        if page.review_comments.is_empty() && page.comment_draft.is_none() {
            return;
        }
        page.review_comments.clear();
        page.comment_draft = None;
        self.sync_diff_annotations();
    }

    pub fn review_comment_field(&mut self) -> &mut TextEdit {
        match &mut self.page {
            super::Page::Chat(page) => match &mut page.comment_draft {
                Some(draft) => &mut draft.field,
                None => &mut page.scratch,
            },
            super::Page::List | super::Page::Settings(_) => &mut self.list.query,
        }
    }

    pub fn sync_diff_annotations(&mut self) {
        let Page::Chat(page) = &mut self.page else {
            return;
        };
        let ChatPage {
            review_comments,
            comment_draft,
            target,
            ..
        } = page.as_mut();
        let Target::Existing(chat) = target else {
            return;
        };
        let Some(Changes::Ready(diff_page)) = chat.changes.as_mut() else {
            return;
        };
        let draft = comment_draft.as_ref();
        let editing_id = draft.and_then(|d| d.editing_id);
        let mut annotations = Vec::new();
        let mut marked = Vec::new();
        for comment in review_comments.iter() {
            if editing_id == Some(comment.id) {
                continue;
            }
            if let Some(file) = diff_page.diff.file_index(&comment.path)
                && diff_page.diff.line_text(file, comment.end) == Some(comment.anchor_line.as_str())
            {
                annotations.push(Annotation::new(
                    file,
                    comment.end,
                    format!("comment-{}", comment.id),
                ));
                matched_lines(
                    &diff_page.diff,
                    file,
                    comment.start,
                    comment.end,
                    &mut marked,
                );
            }
        }
        if let Some(draft) = draft
            && let Some(file) = diff_page.diff.file_index(&draft.path)
            && diff_page.diff.line_text(file, draft.end) == Some(draft.anchor_line.as_str())
        {
            annotations.push(Annotation::new(file, draft.end, "draft"));
            matched_lines(&diff_page.diff, file, draft.start, draft.end, &mut marked);
        }
        diff_page.marked_lines = marked;
        diff_page.diff.set_annotations(annotations);
    }
}
