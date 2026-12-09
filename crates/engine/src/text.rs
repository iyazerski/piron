pub(crate) fn one_line(text: &str, max: usize) -> Option<String> {
    let mut words = text.split_whitespace();
    let first = words.next()?;
    let mut out = String::with_capacity(text.len().min(max.saturating_mul(4)) + 3);
    let mut count = 0usize;
    let mut truncated = false;

    let mut push_word = |word: &str, sep: bool| -> bool {
        if sep {
            if count >= max {
                truncated = true;
                return false;
            }
            out.push(' ');
            count += 1;
        }
        for ch in word.chars() {
            if count >= max {
                truncated = true;
                return false;
            }
            out.push(ch);
            count += 1;
        }
        true
    };

    if push_word(first, false) {
        for word in words {
            if !push_word(word, true) {
                break;
            }
        }
    }
    if truncated {
        out.push('…');
    }
    Some(out)
}

/// Keeps line breaks so a long tool call can be read whole when its row is opened.
pub(crate) fn clipped(text: &str, max: usize) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    Some(match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_owned(),
    })
}
