pub(crate) fn one_line(text: &str, max: usize) -> Option<String> {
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
