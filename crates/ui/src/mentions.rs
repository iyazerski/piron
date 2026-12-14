use std::borrow::Cow;

use rune::{Mark, MarkRange, TextEdit};

pub fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

// Use a Markdown code span so pi sees the actual path, even with spaces or punctuation.
pub fn reference(path: &str) -> String {
    let longest = path.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let ticks = "`".repeat(longest + 1);
    let pad = if path.starts_with(['`', ' ']) || path.ends_with(['`', ' ']) {
        " "
    } else {
        ""
    };
    format!("@{ticks}{pad}{path}{pad}{ticks}")
}

pub fn prompt(edit: &TextEdit) -> Cow<'_, str> {
    if edit.pills().next().is_none() {
        return Cow::Borrowed(&edit.text);
    }
    let mut text = String::with_capacity(edit.text.len());
    let mut from = 0;
    for (range, path) in edit.pills() {
        text.push_str(&edit.text[from..range.start]);
        text.push_str(&reference(path));
        from = range.end;
    }
    text.push_str(&edit.text[from..]);
    Cow::Owned(text)
}

pub fn into_prompt(mut edit: TextEdit) -> String {
    match prompt(&edit) {
        Cow::Borrowed(_) => std::mem::take(&mut edit.text),
        Cow::Owned(text) => text,
    }
}

pub fn composer(source: String) -> TextEdit {
    if !source.contains("@`") {
        return TextEdit::new(source);
    }
    let mut marks = Vec::new();
    let mut text = String::new();
    let mut from = 0;
    for (event, range) in pulldown_cmark::Parser::new(&source).into_offset_iter() {
        if let pulldown_cmark::Event::Code(path) = event
            && source[..range.start].ends_with('@')
            && !name(&path).is_empty()
        {
            text.push_str(&source[from..range.start - 1]);
            let start = text.len();
            text.push_str(name(&path));
            marks.push(MarkRange::new(
                start..text.len(),
                Mark::Pill(path.into_string()),
            ));
            from = range.end;
        }
    }
    text.push_str(&source[from..]);
    let mut edit = TextEdit::new(text);
    edit.set_marks(marks);
    edit
}
