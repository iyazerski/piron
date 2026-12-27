/// Limits shared by composer preparation and engine validation.
pub const MAX_IMAGES: usize = 8;
pub const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
pub const MAX_EDGE: u32 = 1600;
pub const KEEP_BYTES: usize = 1 << 20;
pub const JPEG_QUALITY: u8 = 85;

pub fn one_line(text: &str, max: usize) -> Option<String> {
    let text = text.trim_start();
    if text.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(text.len().min(max.saturating_mul(4)) + 3);
    let mut remaining = max;
    let mut space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            space = true;
            continue;
        }
        if space && remaining > 0 {
            out.push(' ');
            remaining -= 1;
            space = false;
        }
        if remaining == 0 {
            out.push('…');
            break;
        }
        out.push(ch);
        remaining -= 1;
    }
    Some(out)
}

fn name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | ':' | '-')
}

// Use a Markdown code span so pi sees the actual path, even with spaces or punctuation.
pub fn file_reference(path: &str) -> String {
    let longest = path.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let ticks = "`".repeat(longest + 1);
    let pad = if path.starts_with(['`', ' ']) || path.ends_with(['`', ' ']) {
        " "
    } else {
        ""
    };
    format!("@{ticks}{pad}{path}{pad}{ticks}")
}

pub enum Completion<'a> {
    Skill(&'a str),
    File(&'a str),
}

/// Only start a picker at a word boundary, never within an email, URL or path.
pub fn completion(text: &str, caret: usize) -> Option<(usize, Completion<'_>)> {
    let before = text.get(..caret)?;
    let word = before.rsplit(char::is_whitespace).next()?;
    let start = caret - word.len();
    if let Some(path) = word.strip_prefix('@') {
        return (!path.starts_with('`')).then_some((start, Completion::File(path)));
    }
    let name = word.strip_prefix(['$', '/'])?;
    name.chars()
        .all(name_char)
        .then_some((start, Completion::Skill(name)))
}

// The picker inserts $name anywhere. A fully typed slash command also works at
// the beginning of a prompt, but a route or an absolute path in prose stays literal.
pub fn slash_command(text: &str) -> Option<&str> {
    let word = text
        .trim_start()
        .strip_prefix('/')?
        .split(char::is_whitespace)
        .next()?;
    (word.starts_with(char::is_alphabetic) && word.chars().all(name_char)).then_some(word)
}

fn next_skill_word(text: &str, mut at: usize) -> Option<(usize, usize)> {
    while let Some(i) = text[at..].find(['$', '@']).map(|i| i + at) {
        at = i + 1;
        let after = &text[at..];
        // A file name can itself contain a space followed by a skill name.
        if text.as_bytes()[i] == b'@' {
            let ticks = after.bytes().take_while(|b| *b == b'`').count();
            if ticks > 0
                && let Some(end) = after[ticks..].find(&after[..ticks])
            {
                at += ticks + end + ticks;
            }
            continue;
        }
        if text[..i]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace())
        {
            continue;
        }
        let len = after.find(|c| !name_char(c)).unwrap_or(after.len());
        let name = after[..len].trim_end_matches(':');
        if name.starts_with(char::is_alphabetic) {
            return Some((i, at + name.len()));
        }
    }
    None
}

/// Fast zero-allocation check for whether `text` contains at least one `$skill` word.
pub fn has_skill_word(text: &str) -> bool {
    next_skill_word(text, 0).is_some()
}

/// Return (piece, is_skill) pairs without moving text; prices such as $5 are not skills.
pub fn skill_words(text: &str) -> Vec<(&str, bool)> {
    let mut out = Vec::new();
    let mut plain = 0;
    while let Some((start, end)) = next_skill_word(text, plain) {
        if start > plain {
            out.push((&text[plain..start], false));
        }
        out.push((&text[start..end], true));
        plain = end;
    }
    if plain < text.len() {
        out.push((&text[plain..], false));
    }
    out
}
