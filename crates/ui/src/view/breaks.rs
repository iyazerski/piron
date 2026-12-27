//! Display-only user-message list exits and source-preserving selection copy so synthetic blank
//! lines never leak to the clipboard.

use std::ops::Range;

use rune::TextSelection;
use rune_kit::{InputEdit, MarkdownSourceMap};
use rune_markdown::{Event, Options, Parser, Tag, TagEnd};

const MARKDOWN: Options = Options::ENABLE_STRIKETHROUGH
    .union(Options::ENABLE_TABLES)
    .union(Options::TABLES_INTERRUPT_PARAGRAPH)
    .union(Options::NO_TABLE_CELL_PADDING)
    .union(Options::ENABLE_TASKLISTS);

// Rune's default copy takes entire blocks across a list exit, even when the
// selection starts in the second item. Map just the selected text instead.
pub fn copy_selection(
    original: &str,
    sel: &TextSelection,
    source: &MarkdownSourceMap,
) -> Option<String> {
    // Let Rune copy the full source, including any offscreen blocks.
    if sel.texts().iter().all(|t| t.is_whole() || t.is_empty()) {
        return None;
    }
    let mut selected = sel.texts().iter().filter(|t| t.is_selected());
    let first = selected.next()?;
    let last = selected.next_back()?;
    let mut range = source.selection_range(sel)?;
    if !list_exits(original)
        .iter()
        .any(|edit| range.contains(&edit.range.start))
    {
        return None;
    }

    // The source map skips hidden Markdown. Include markers and delimiters
    // at whole-line edges, but never extend a selection inside a word.
    if first.range().start == 0 {
        range.start = original[..range.start].rfind('\n').map_or(0, |i| i + 1);
    }
    if last.range().end == last.len() {
        range.end += original[range.end..]
            .find('\n')
            .unwrap_or(original.len() - range.end);
    }
    Some(dedent_slice(original, range))
}

struct ListScope {
    content_col: usize,
    quote_depth: usize,
    exited: bool,
}

pub fn list_exits(src: &str) -> Vec<InputEdit> {
    let mut edits = Vec::new();
    let mut lists: Vec<ListScope> = Vec::new();
    let mut quote_depth = 0usize;
    let mut inline_depth = 0usize;

    for (event, range) in Parser::new_ext(src, MARKDOWN).into_offset_iter() {
        match &event {
            Event::Start(Tag::Item) => {
                let line_start = src[..range.start].rfind('\n').map_or(0, |i| i + 1);
                let content_col = item_content_col(&src[line_start..], quote_depth);
                lists.push(ListScope {
                    content_col,
                    quote_depth,
                    exited: false,
                });
            }
            Event::End(TagEnd::Item) => {
                lists.pop();
            }
            Event::Start(Tag::BlockQuote(_)) => quote_depth += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote_depth = quote_depth.saturating_sub(1),
            Event::Start(
                Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Link { .. }
                | Tag::Image { .. },
            ) => inline_depth += 1,
            Event::End(
                TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image,
            ) => inline_depth = inline_depth.saturating_sub(1),
            Event::SoftBreak | Event::HardBreak => {
                let Some(quotes) =
                    exit_lists(src, range.end, &mut lists, quote_depth, inline_depth)
                else {
                    continue;
                };
                // Replace the escape in a backslash hard break rather than displaying it.
                let at = range.start + usize::from(src[range.clone()].starts_with('\\'));
                edits.push(InputEdit::new(
                    range.start..at,
                    format!("\n{}", ">".repeat(quotes)),
                ));
            }
            _ => {}
        }
    }
    edits
}

/// Return the quote depth for a blank line that prevents a CommonMark lazy continuation.
fn exit_lists(
    src: &str,
    next_line_start: usize,
    lists: &mut [ListScope],
    quote_depth: usize,
    inline_depth: usize,
) -> Option<usize> {
    if inline_depth > 0 || !lists.iter().any(|l| !l.exited) {
        return None;
    }
    let (next_quotes, next_indent, _) =
        strip_quotes_and_indent(&src[next_line_start..], quote_depth);
    let mut exited_any = false;
    for list in lists.iter_mut() {
        if !list.exited
            && (next_quotes < list.quote_depth
                || (next_quotes == list.quote_depth && next_indent < list.content_col))
        {
            list.exited = true;
            exited_any = true;
        }
    }
    exited_any.then_some(next_quotes)
}

fn item_content_col(line: &str, max_quotes: usize) -> usize {
    let (_, mut col, rest_idx) = strip_quotes_and_indent(line, max_quotes);
    let bytes = &line.as_bytes()[rest_idx..];
    let marker_bytes = match bytes.first() {
        Some(b'-' | b'*' | b'+') => 1,
        Some(b) if b.is_ascii_digit() => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            if matches!(bytes.get(digits), Some(b'.' | b')')) {
                digits + 1
            } else {
                0
            }
        }
        _ => 0,
    };
    col += marker_bytes;
    let mut space_cols = 0usize;
    for &b in &bytes[marker_bytes..] {
        match b {
            b' ' => space_cols += 1,
            b'\t' => space_cols += 4 - ((col + space_cols) % 4),
            _ => break,
        }
    }
    // CommonMark: a marker followed by EOL or >=5 spaces has content column `marker + 1`.
    col + if space_cols == 0 || space_cols > 4 {
        1
    } else {
        space_cols
    }
}

fn strip_quotes_and_indent(line: &str, max_quotes: usize) -> (usize, usize, usize) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut quotes = 0;
    while quotes < max_quotes {
        let mut j = i;
        let mut spaces = 0;
        while j < bytes.len() && bytes[j] == b' ' && spaces < 3 {
            j += 1;
            spaces += 1;
        }
        if j < bytes.len() && bytes[j] == b'>' {
            i = j + 1;
            if i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
            quotes += 1;
        } else {
            break;
        }
    }
    let mut col = 0;
    while i < bytes.len() {
        match bytes[i] {
            b' ' => col += 1,
            b'\t' => col += 4 - (col % 4),
            _ => break,
        }
        i += 1;
    }
    (quotes, col, i)
}

fn dedent_slice(original: &str, range: Range<usize>) -> String {
    let slice = original[range.clone()].trim_end_matches(['\n', '\r']);
    let line_start = original[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let prefix = &original[line_start..range.start];
    if prefix.is_empty()
        || !slice.contains('\n')
        || !prefix.bytes().all(|b| matches!(b, b' ' | b'\t' | b'>'))
    {
        return slice.to_owned();
    }
    let trimmed_prefix = prefix.trim_end();
    let mut out = String::with_capacity(slice.len());
    for (i, line) in slice.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
            if let Some(rest) = line.strip_prefix(prefix) {
                out.push_str(rest);
                continue;
            }
            if !trimmed_prefix.is_empty() && line.trim_end() == trimmed_prefix {
                continue;
            }
        }
        out.push_str(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exits_lists_only_on_under_indented_lines() {
        let cases: &[(&str, Option<&str>)] = &[
            ("single line", None),
            ("para one\n\npara two", None),
            ("First line\nSecond line", None),
            ("First line\r\nSecond line", None),
            ("1. First\n2. Second", None),
            ("1. First\n   continued\n2. Second", None),
            ("1. **bold\ncontinued**", None),
            ("```\nline 1\nline 2\n```", None),
            ("| a | b |\n| - | - |\n| 1 | 2 |", None),
            (
                "1. First\n2. Second\nAfter list",
                Some("1. First\n2. Second\n\nAfter list"),
            ),
            (
                "1. First\n2. Second\nAfter 1\nAfter 2",
                Some("1. First\n2. Second\n\nAfter 1\nAfter 2"),
            ),
            (
                "1. Outer\n   - Inner\n   Outer line 2\nAfter all",
                Some("1. Outer\n   - Inner\n\n   Outer line 2\n\nAfter all"),
            ),
            (
                "> 1. First\n> 2. Second\n> After list",
                Some("> 1. First\n> 2. Second\n>\n> After list"),
            ),
            ("1. a\nb\n2. c\nd", Some("1. a\n\nb\n2. c\n\nd")),
            ("1. First\n  After list", Some("1. First\n\n  After list")),
            (
                "- > Quote\n  Still in item\nOutside",
                Some("- > Quote\n  Still in item\n\nOutside"),
            ),
            (
                "1. First\n2. Second\\\nAfter list",
                Some("1. First\n2. Second\n\nAfter list"),
            ),
        ];
        for &(src, want) in cases {
            let edits = list_exits(src);
            let shown = (!edits.is_empty()).then(|| {
                let mut shown = src.to_owned();
                for edit in edits.into_iter().rev() {
                    shown.replace_range(edit.range, &edit.replacement);
                }
                shown
            });
            assert_eq!(shown.as_deref(), want, "source {src:?}");
        }
    }

    #[test]
    fn dedent_strips_bare_quote_lines_and_keeps_trailing_nbsp() {
        let quote = "> p1\n>\n> p2\u{00A0}\n";
        assert_eq!(dedent_slice(quote, 2..quote.len()), "p1\n\np2\u{00A0}");
    }
}
