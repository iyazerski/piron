//! Display-only user-message list exits and source-preserving selection copy so synthetic blank
//! lines never leak to the clipboard.

use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use rune::{SelectedText, TextSelection};

const MARKDOWN: Options = Options::ENABLE_STRIKETHROUGH
    .union(Options::ENABLE_TABLES)
    .union(Options::ENABLE_TASKLISTS);

pub fn list_exits(src: &str) -> Option<String> {
    apply_edits_only(src, &list_exit_edits(src))
}

pub fn copy_selection(original: &str, sel: &TextSelection) -> Option<String> {
    if !sel.texts().iter().any(SelectedText::is_selected) {
        return None;
    }
    if sel.texts().iter().all(|t| t.is_whole() || t.is_empty()) {
        return Some(original.to_owned());
    }
    let (shown, map) = apply_edits_mapped(original, &list_exit_edits(original))?;
    let nodes = parse_nodes(&shown)?;
    let parsed: Vec<ParsedText<'_>> = sel
        .texts()
        .iter()
        .map(|text| ParsedText {
            steps: parse_path(text.path()),
            text,
        })
        .collect();
    let refs: Vec<&ParsedText<'_>> = parsed.iter().collect();
    let shown_range = resolve_nodes(&nodes, &refs, 0)?;
    let orig_range = map.map_range(shown_range);
    if orig_range.start <= orig_range.end
        && original.is_char_boundary(orig_range.start)
        && original.is_char_boundary(orig_range.end)
    {
        return Some(dedent_slice(original, orig_range));
    }
    None
}

struct ListScope {
    content_col: usize,
    quote_depth: usize,
    exited: bool,
}

fn list_exit_edits(src: &str) -> Vec<(Range<usize>, String)> {
    if !src.contains('\n') {
        return Vec::new();
    }
    let mut edits = Vec::new();
    let mut lists: Vec<ListScope> = Vec::new();
    let mut quote_depth = 0usize;
    let mut inline_depth = 0usize;

    for (event, range) in Parser::new_ext(src, MARKDOWN).into_offset_iter() {
        match &event {
            Event::Start(Tag::List(_)) => {
                let line_start = src[..range.start].rfind('\n').map_or(0, |i| i + 1);
                let content_col = item_content_col(&src[line_start..], quote_depth);
                lists.push(ListScope {
                    content_col,
                    quote_depth,
                    exited: false,
                });
            }
            Event::Start(Tag::Item) => {
                if let Some(list) = lists.last_mut() {
                    let line_start = src[..range.start].rfind('\n').map_or(0, |i| i + 1);
                    list.content_col = item_content_col(&src[line_start..], list.quote_depth);
                    list.exited = false;
                }
            }
            Event::End(TagEnd::List(_)) => {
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
            Event::SoftBreak => {
                if let Some(blank) =
                    exit_lists(src, range.end, &mut lists, quote_depth, inline_depth)
                {
                    edits.push((range.start..range.start, blank));
                }
            }
            Event::HardBreak => {
                if let Some(blank) =
                    exit_lists(src, range.end, &mut lists, quote_depth, inline_depth)
                {
                    if src[range.clone()].starts_with('\\') {
                        edits.push((range.start..range.start + 1, blank));
                    } else {
                        edits.push((range.start..range.start, blank));
                    }
                }
            }
            _ => {}
        }
    }
    edits
}

/// Inserts a blank line when an unindented line follows a list item, ending the list instead
/// of letting CommonMark attach it as a lazy continuation.
fn exit_lists(
    src: &str,
    next_line_start: usize,
    lists: &mut [ListScope],
    quote_depth: usize,
    inline_depth: usize,
) -> Option<String> {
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
    if !exited_any {
        return None;
    }
    let mut blank = String::with_capacity(1 + next_quotes);
    blank.push('\n');
    for _ in 0..next_quotes {
        blank.push('>');
    }
    Some(blank)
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

struct EditStage {
    spans: Vec<(Range<usize>, Range<usize>)>,
}

impl EditStage {
    fn map_pos(&self, pos: usize, is_end: bool) -> usize {
        let mut delta: isize = 0;
        for (orig, out) in &self.spans {
            if pos < out.start {
                return (pos as isize - delta) as usize;
            }
            if pos == out.start {
                return if out.start == out.end && is_end {
                    orig.end
                } else {
                    orig.start
                };
            }
            if pos < out.end {
                return if is_end { orig.end } else { orig.start };
            }
            if pos == out.end {
                return orig.end;
            }
            delta += (out.end - out.start) as isize - (orig.end - orig.start) as isize;
        }
        (pos as isize - delta) as usize
    }

    fn map_range(&self, range: Range<usize>) -> Range<usize> {
        self.map_pos(range.start, false)..self.map_pos(range.end, true)
    }
}

fn apply_edits_only(src: &str, edits: &[(Range<usize>, String)]) -> Option<String> {
    if edits.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(src.len() + src.len() / 8);
    let mut at = 0;
    for (range, with) in edits {
        out.push_str(&src[at..range.start]);
        out.push_str(with);
        at = range.end;
    }
    out.push_str(&src[at..]);
    Some(out)
}

fn apply_edits_mapped(src: &str, edits: &[(Range<usize>, String)]) -> Option<(String, EditStage)> {
    if edits.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(src.len() + src.len() / 8);
    let mut spans = Vec::with_capacity(edits.len());
    let mut at = 0;
    for (range, with) in edits {
        out.push_str(&src[at..range.start]);
        let out_start = out.len();
        out.push_str(with);
        let out_end = out.len();
        spans.push((range.clone(), out_start..out_end));
        at = range.end;
    }
    out.push_str(&src[at..]);
    Some((out, EditStage { spans }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathStep {
    Block(usize),
    Item(usize),
}

struct Node {
    step: PathStep,
    range: Range<usize>,
    children: Vec<Node>,
}

struct ParseFrame {
    range: Range<usize>,
    children: Vec<Node>,
    kind: FrameKind,
}

enum FrameKind {
    Root,
    List,
    Item { inline: Option<Range<usize>> },
    Quote,
    Leaf { para: bool },
}

fn parse_nodes(shown: &str) -> Option<Vec<Node>> {
    let mut stack = vec![ParseFrame {
        range: 0..shown.len(),
        children: Vec::new(),
        kind: FrameKind::Root,
    }];
    for (event, range) in Parser::new_ext(shown, MARKDOWN).into_offset_iter() {
        match event {
            Event::Start(Tag::Paragraph) => {
                flush_item_inline(stack.last_mut());
                stack.push(ParseFrame {
                    range,
                    children: Vec::new(),
                    kind: FrameKind::Leaf { para: true },
                });
            }
            Event::Start(
                Tag::Heading { .. }
                | Tag::CodeBlock(_)
                | Tag::Table(_)
                | Tag::HtmlBlock
                | Tag::MetadataBlock(_)
                | Tag::DefinitionList
                | Tag::FootnoteDefinition(_),
            ) => {
                flush_item_inline(stack.last_mut());
                stack.push(ParseFrame {
                    range,
                    children: Vec::new(),
                    kind: FrameKind::Leaf { para: false },
                });
            }
            Event::Start(Tag::List(_)) => {
                flush_item_inline(stack.last_mut());
                stack.push(ParseFrame {
                    range,
                    children: Vec::new(),
                    kind: FrameKind::List,
                });
            }
            Event::Start(Tag::Item) => {
                stack.push(ParseFrame {
                    range,
                    children: Vec::new(),
                    kind: FrameKind::Item { inline: None },
                });
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush_item_inline(stack.last_mut());
                stack.push(ParseFrame {
                    range,
                    children: Vec::new(),
                    kind: FrameKind::Quote,
                });
            }
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::Table
                | TagEnd::HtmlBlock
                | TagEnd::MetadataBlock(_)
                | TagEnd::DefinitionList
                | TagEnd::FootnoteDefinition
                | TagEnd::List(_)
                | TagEnd::Item
                | TagEnd::BlockQuote(_),
            ) => {
                flush_item_inline(stack.last_mut());
                if let Some(frame) = stack.pop()
                    && let Some(parent) = stack.last_mut()
                {
                    let step = match frame.kind {
                        FrameKind::Item { .. } => PathStep::Item(parent.children.len()),
                        _ => PathStep::Block(parent.children.len()),
                    };
                    parent.children.push(Node {
                        step,
                        range: frame.range,
                        children: frame.children,
                    });
                }
            }
            Event::Rule => {
                flush_item_inline(stack.last_mut());
                if let Some(parent) = stack.last_mut() {
                    let step = PathStep::Block(parent.children.len());
                    parent.children.push(Node {
                        step,
                        range,
                        children: Vec::new(),
                    });
                }
            }
            // Rune splits paragraphs around standalone images and non-1 ordered list interrupts,
            // which shifts block indices relative to pulldown_cmark's events.
            Event::Start(Tag::Image { .. }) => return None,
            Event::SoftBreak | Event::HardBreak => {
                if matches!(
                    stack.last().map(|f| &f.kind),
                    Some(FrameKind::Leaf { para: true } | FrameKind::Item { .. })
                ) && starts_ordered_marker(&shown[range.end..])
                {
                    return None;
                }
                extend_item_inline(stack.last_mut(), &range);
            }
            Event::Text(_)
            | Event::Code(_)
            | Event::InlineHtml(_)
            | Event::TaskListMarker(_)
            | Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. }) => {
                extend_item_inline(stack.last_mut(), &range)
            }
            _ => {}
        }
    }
    stack
        .pop()
        .filter(|f| matches!(f.kind, FrameKind::Root))
        .map(|f| f.children)
}

fn flush_item_inline(frame: Option<&mut ParseFrame>) {
    if let Some(ParseFrame {
        children,
        kind: FrameKind::Item { inline },
        ..
    }) = frame
        && let Some(range) = inline.take()
    {
        let step = PathStep::Block(children.len());
        children.push(Node {
            step,
            range,
            children: Vec::new(),
        });
    }
}

fn extend_item_inline(frame: Option<&mut ParseFrame>, range: &Range<usize>) {
    if let Some(ParseFrame {
        kind: FrameKind::Item { inline },
        ..
    }) = frame
    {
        match inline {
            Some(span) => {
                span.start = span.start.min(range.start);
                span.end = span.end.max(range.end);
            }
            None => *inline = Some(range.clone()),
        }
    }
}

fn starts_ordered_marker(rest: &str) -> bool {
    let trimmed = rest.trim_start_matches(' ');
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 9 {
        return false;
    }
    matches!(
        trimmed.as_bytes().get(digits..digits + 2),
        Some([b'.' | b')', b' ' | b'\t'])
    )
}

struct ParsedText<'a> {
    steps: Vec<PathStep>,
    text: &'a SelectedText,
}

fn parse_path(path: &str) -> Vec<PathStep> {
    path.split('/')
        .filter_map(|seg| {
            let rest = seg.get(1..)?;
            if seg.starts_with('b') {
                rest.parse().ok().map(PathStep::Block)
            } else if seg.starts_with('i') {
                rest.parse().ok().map(PathStep::Item)
            } else {
                None
            }
        })
        .collect()
}

fn resolve_nodes(nodes: &[Node], texts: &[&ParsedText<'_>], depth: usize) -> Option<Range<usize>> {
    let mut first = usize::MAX;
    let mut last = 0usize;
    let mut any = false;

    for t in texts {
        if !t.text.is_selected() {
            continue;
        }
        let step = t.steps.get(depth).copied()?;
        let idx = nodes.iter().position(|n| n.step == step)?;
        first = first.min(idx);
        last = last.max(idx);
        any = true;
    }
    if !any {
        return None;
    }

    if first < last {
        let start = node_edge(&nodes[first], texts, depth, false)?;
        let end = node_edge(&nodes[last], texts, depth, true)?;
        return Some(start..end);
    }

    let node = &nodes[first];
    let in_node: Vec<&ParsedText<'_>> = texts
        .iter()
        .copied()
        .filter(|t| t.steps.get(depth) == Some(&node.step))
        .collect();
    if in_node
        .iter()
        .all(|t| t.text.is_whole() || t.text.is_empty())
    {
        return Some(node.range.clone());
    }

    // Selecting only an item's lead paragraph (excluding nested sub-lists) keeps its marker.
    if matches!(node.step, PathStep::Item(_))
        && let Some(lead) = node.children.first()
    {
        let only_lead = in_node
            .iter()
            .filter(|t| t.text.is_selected())
            .all(|t| t.steps.get(depth + 1) == Some(&lead.step));
        let lead_whole = in_node
            .iter()
            .filter(|t| t.steps.get(depth + 1) == Some(&lead.step))
            .all(|t| t.text.is_whole() || t.text.is_empty());
        if only_lead && lead_whole {
            return Some(node.range.start..lead.range.end);
        }
    }

    resolve_nodes(&node.children, &in_node, depth + 1)
}

fn node_edge(node: &Node, texts: &[&ParsedText<'_>], depth: usize, is_end: bool) -> Option<usize> {
    let in_node: Vec<&ParsedText<'_>> = texts
        .iter()
        .copied()
        .filter(|t| t.steps.get(depth) == Some(&node.step))
        .collect();
    let edge_text = if is_end {
        in_node.iter().rev().find(|t| !t.text.is_empty())?
    } else {
        in_node.iter().find(|t| !t.text.is_empty())?
    };
    let at_edge = edge_text.text.is_whole()
        || (edge_text.text.is_selected()
            && if is_end {
                edge_text.text.range().end == edge_text.text.len()
            } else {
                edge_text.text.range().start == 0
            });
    if at_edge {
        return Some(if is_end {
            node.range.end
        } else {
            node.range.start
        });
    }
    let sel_text = if is_end {
        in_node.iter().rev().find(|t| t.text.is_selected())?
    } else {
        in_node.iter().find(|t| t.text.is_selected())?
    };
    let child_step = sel_text.steps.get(depth + 1).copied()?;
    let child = node.children.iter().find(|c| c.step == child_step)?;
    node_edge(child, &in_node, depth + 1, is_end)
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
            assert_eq!(list_exits(src).as_deref(), want, "source {src:?}");
        }
    }

    #[test]
    fn dedent_strips_bare_quote_lines_and_keeps_trailing_nbsp() {
        let quote = "> p1\n>\n> p2\u{00A0}\n";
        assert_eq!(dedent_slice(quote, 2..quote.len()), "p1\n\np2\u{00A0}");
    }
}
