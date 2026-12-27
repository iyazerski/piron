use rune::{ElementInfo, Runtime, TextEdit};

use super::{click, click_key, click_label, runtime, settle, show_message, single_message_ui};
use crate::app::{State, Window};
use crate::data::{Part, Role};

fn copy_whole_message(ui: &mut Runtime<State>) -> impl AsRef<str> + use<> {
    ui.update(|s, tx| {
        s.chat_mut().unwrap().composer.focused = false;
        tx.select_all_text("m-message");
    });
    settle(ui);
    assert!(ui.selected_text().is_some());
    copy_selection(ui)
}

fn drag_and_copy(
    ui: &mut Runtime<State>,
    from: (f32, f32),
    to: (f32, f32),
) -> impl AsRef<str> + use<> {
    ui.update(|_, tx| tx.clear_text_selection());
    settle(ui);
    ui.pointer_move(from.0, from.1);
    ui.pointer_down(from.0, from.1);
    settle(ui);
    ui.pointer_move(to.0, to.1);
    settle(ui);
    ui.pointer_up(to.0, to.1);
    settle(ui);
    copy_selection(ui)
}

fn copy_selection(ui: &mut Runtime<State>) -> impl AsRef<str> + use<> {
    let clipboard = rune::clipboard::memory();
    ui.use_clipboard(&clipboard);
    ui.key(rune::KeyEvent {
        key: rune::Key::Command('c'),
        mods: rune::Mods {
            cmd: true,
            ..Default::default()
        },
    });
    settle(ui);
    clipboard.text().expect("copy wrote text to the clipboard")
}

#[test]
fn chat_code_cards_wrap_independently_and_copy_without_changing_source() {
    let code = format!("print('{}')\n\n\tprint('héllo 世界')", "x".repeat(100));
    let source = format!("Before\n\n```python\n{code}\n```\n\nAfter\n\n```bash\necho done\n```");
    for (width, window) in [(420.0, Window::Quick), (1120.0, Window::Main)] {
        let mut prose_height = None;
        for role in [Role::User, Role::Assistant] {
            let (_rt, mut ui) = runtime(width, window);
            show_message(
                &mut ui,
                role,
                Part::Text {
                    text: source.clone(),
                },
                TextEdit::default(),
            );
            let elements = ui.elements();
            let card = elements.iter().find(|e| e.role == "code").unwrap();
            assert_eq!(card.radius, 18.0);
            assert!(
                card.rect[0] >= 0.0 && card.rect[0] + card.rect[2] <= width,
                "width={width}, role={role:?}, card={:?}",
                card.rect
            );
            assert_eq!(elements.iter().filter(|e| e.role == "code").count(), 2);
            assert!(elements.iter().any(|e| e.text.as_deref() == Some("Python")));
            let before = elements
                .iter()
                .find(|e| e.text.as_deref() == Some("Before"))
                .unwrap();
            if let Some(height) = prose_height.replace(before.rect[3]) {
                assert!(
                    (height - before.rect[3]).abs() < 0.5,
                    "user and agent prose should have the same line height"
                );
            }
            assert!(elements.iter().any(|e| e.text.as_deref() == Some("After")));
            let old_height = card.rect[3];
            let clipboard = rune::clipboard::memory();
            ui.use_clipboard(&clipboard);
            let wrap = elements
                .iter()
                .find(|e| e.label.as_deref() == Some("Enable word wrap"))
                .unwrap();
            click(&mut ui, wrap);
            let elements = ui.elements();
            assert!(
                elements
                    .iter()
                    .any(|e| e.label.as_deref() == Some("Disable word wrap"))
            );
            assert!(elements.iter().find(|e| e.role == "code").unwrap().rect[3] > old_height);
            assert!(
                elements
                    .iter()
                    .any(|e| e.label.as_deref() == Some("Enable word wrap"))
            );
            let copy = elements
                .iter()
                .find(|e| e.label.as_deref() == Some("Copy code"))
                .unwrap();
            click(&mut ui, copy);
            assert!(
                ui.elements()
                    .iter()
                    .any(|e| e.label.as_deref() == Some("Copied"))
            );
            assert_eq!(clipboard.text().unwrap().as_str(), code);
            let chat = ui.state.chat().unwrap().existing().unwrap();
            assert_eq!(chat.messages().next().unwrap().text(), source);
        }
    }
}

#[test]
fn sent_messages_share_markdown_rendering_while_the_composer_keeps_source() {
    let source = "# Heading\n\nUse $review and $team:lint: with **$bold_skill**, $5, `$literal` and [site $linked](https://example.org).\n\n**Bold** and *italic*, ~~old~~ and `code`.\n\n- First\n- Second\n\n[Example](https://example.com)";
    for (width, window) in [(420.0, Window::Quick), (1120.0, Window::Main)] {
        let mut rendered = None;
        for role in [Role::Assistant, Role::User] {
            let (_rt, mut ui) = runtime(width, window);
            show_message(
                &mut ui,
                role,
                Part::Text {
                    text: source.into(),
                },
                TextEdit::new(source),
            );
            let elements = ui.elements();
            let composer = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("composer"))
                .unwrap();
            assert_eq!(composer.text.as_deref(), Some(source));
            assert!(ui.find("skill:review").is_some());
            assert!(ui.find("skill:team:lint").is_some());
            assert!(ui.find("skill:bold_skill").is_some());
            for literal in ["literal", "linked", "5"] {
                assert!(ui.find(&format!("skill:{literal}")).is_none());
            }
            let message = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("m-message"))
                .unwrap();
            let text: Vec<_> = elements
                .iter()
                .filter(|e| e.path.starts_with(&message.path))
                .filter_map(|e| e.text.as_deref())
                .collect();
            assert!(
                text.iter()
                    .any(|line| line.starts_with("Bold and italic, old and ")
                        && line.contains("code")
                        && !line.contains('`')),
                "width={width}, role={role:?}: {text:?}"
            );
            for expected in ["Heading", "First", "Second", "Example"] {
                assert!(
                    text.contains(&expected),
                    "width={width}, role={role:?}, missing {expected:?}: {text:?}"
                );
            }
            if let Some(rendered) = &rendered {
                assert_eq!(
                    &text, rendered,
                    "user and agent messages render the same Markdown"
                );
            } else {
                rendered = Some(text.iter().map(|text| text.to_string()).collect::<Vec<_>>());
            }
            let chat = ui.state.chat().unwrap().existing().unwrap();
            assert_eq!(chat.messages().next().unwrap().text(), source);

            let copied = copy_whole_message(&mut ui);
            assert!(copied.as_ref().contains("$review"));
            assert!(!copied.as_ref().contains("skill:"));

            ui.update(|s, tx| {
                s.engine_up = true;
                s.send(tx);
            });
            settle(&mut ui);
            assert!(
                ui.elements()
                    .iter()
                    .all(|e| e.text.as_deref() != Some(source)),
                "newly sent messages hide Markdown syntax too"
            );
            let chat = ui.state.chat().unwrap().existing().unwrap();
            assert_eq!(chat.pending[0].text, source);
        }
    }
}

fn click_link(ui: &mut Runtime<State>, url: &str) {
    let (x, y) = ui.find(url).expect("link in the message");
    ui.pointer_down(x, y);
    ui.pointer_up(x, y);
    settle(ui);
}

#[test]
fn assistant_file_links_open_local_files_in_the_default_app() {
    let path = std::env::temp_dir().join("project picker.html");
    let url = url::Url::from_file_path(&path).unwrap();
    let source = format!("Created an [interactive HTML mockup]({url}) with six candidates.");
    let (_rt, mut ui) = single_message_ui(Role::Assistant, &source);

    click_link(&mut ui, url.as_str());
    assert_eq!(
        ui.take_path_requests(),
        [rune::PathRequest {
            path,
            action: rune::PathAction::Open,
        }]
    );
}

#[test]
fn remote_file_links_show_an_error_instead_of_opening_a_share() {
    let url = "file://server/share/mockup.html";
    let (_rt, mut ui) = single_message_ui(Role::Assistant, &format!("[Mockup]({url})"));

    click_link(&mut ui, url);
    assert!(ui.take_path_requests().is_empty());
    assert!(ui.take_url_requests().is_empty());
    assert_eq!(
        ui.state.toast.as_ref().unwrap().title,
        "Couldn't open the file"
    );
}

#[test]
fn web_links_open_in_composer_and_sent_messages_without_rewriting() {
    let url = "https://example.com/a_(b)?one=1&two=2";
    let source = format!("See ({url}). Or run `curl https://example.org`.");
    let (_rt, mut ui) = single_message_ui(Role::User, &source);

    click_link(&mut ui, url);
    assert_eq!(ui.take_url_requests(), [url]);
    assert!(
        ui.find("https://example.org").is_none(),
        "code stays literal"
    );
    let chat = ui.state.chat().unwrap().existing().unwrap();
    assert_eq!(chat.messages().next().unwrap().text(), source);

    click_key(&mut ui, "composer");
    ui.paste(url);
    settle(&mut ui);
    click_label(&mut ui, "Open link");
    assert_eq!(ui.take_url_requests(), [url]);
    assert_eq!(ui.state.chat().unwrap().composer.text, url);
}

#[test]
fn multiline_user_messages_preserve_line_breaks_and_list_exits() {
    let (_rt, mut ui) = single_message_ui(Role::User, "First line\nSecond line");
    let elements = ui.elements();
    let message = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("m-message"))
        .unwrap();
    assert!(
        elements.iter().any(|e| e.path.starts_with(&message.path)
            && e.text.as_deref() == Some("First line\nSecond line")),
        "single newline in user message renders as a line break"
    );

    let copy_clipboard = rune::clipboard::memory();
    ui.use_clipboard(&copy_clipboard);
    let copy_btn = elements
        .iter()
        .find(|e| e.path.starts_with(&message.path) && e.label.as_deref() == Some("Copy"))
        .expect("copy button");
    click(&mut ui, copy_btn);
    assert_eq!(
        copy_clipboard.text().as_deref().map(String::as_str),
        Some("First line\nSecond line")
    );

    assert_eq!(
        copy_whole_message(&mut ui).as_ref(),
        "First line\nSecond line"
    );

    for (source, after_text, expected) in [
        (
            "1. First\n2. Second\nAfter list",
            "After list",
            "2. Second\nAfter list",
        ),
        (
            "Intro\n| A | B |\n|---|---|\n| a | b |\n\n1. First\n2. Second\nAfter list",
            "After list",
            "2. Second\nAfter list",
        ),
        (
            "1. First\n2. **Second**\nAfter *list*",
            "After list",
            "2. **Second**\nAfter *list*",
        ),
        (
            "1. First\n2. Second\n  After list",
            "After list",
            "2. Second\n  After list",
        ),
        (
            "- 前\nIntro\n\n1. First\n2. Second\\\nAfter list",
            "After list",
            "2. Second\\\nAfter list",
        ),
        (
            "1. First\n2. Second\nUse $review",
            "Use $review",
            "2. Second\nUse $review",
        ),
    ] {
        let (_rt2, mut ui) = single_message_ui(Role::User, source);
        let elements = ui.elements();
        let message = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("m-message"))
            .unwrap();
        let second = elements
            .iter()
            .find(|e| e.path.starts_with(&message.path) && e.text.as_deref() == Some("Second"))
            .expect("second list item does not absorb trailing line");
        let after = elements
            .iter()
            .find(|e| {
                e.path.starts_with(&message.path)
                    && e.text.as_deref().is_some_and(|t| {
                        t == after_text || t.replace(['\u{2066}', '\u{2069}'], "") == after_text
                    })
            })
            .expect("trailing line renders as its own paragraph");
        assert!(after.rect[1] > second.rect[1]);
        if source.contains("$review") {
            assert!(
                ui.find("skill:review").is_some(),
                "skill mention stays linked after a list exit"
            );
        }

        let r1 = second.rect;
        let ra = after.rect;
        let copied = drag_and_copy(
            &mut ui,
            (r1[0] + 1.0, r1[1] + r1[3] / 2.0),
            (ra[0] + ra[2] - 1.0, ra[1] + ra[3] / 2.0),
        );
        assert_eq!(copied.as_ref(), expected);
    }

    let (_rt_bold, bold_ui) = single_message_ui(Role::Assistant, "**$bold_skill**");
    assert!(
        bold_ui.find("skill:bold_skill").is_some(),
        "sole emphasized skill mention is linked via Markdown::text_links"
    );

    let (_rt3, ui) = single_message_ui(Role::Assistant, "1. Long item\nwrapped line");
    let elements = ui.elements();
    let message = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("m-message"))
        .unwrap();
    assert!(
        elements.iter().any(|e| e.path.starts_with(&message.path)
            && e.text.as_deref() == Some("Long item wrapped line")),
        "assistant list item keeps standard CommonMark line wrapping"
    );
}

#[test]
fn copying_lists_preserves_markers_for_button_and_selection() {
    let path = "/Users/me/projects/piron/crates/ui/src/view/chat.rs";
    let source = format!("Use $review on `{path}`:\n\n1. **First** item\n2. `Second` item");
    let (_rt, mut ui) = single_message_ui(Role::Assistant, &source);
    let elements = ui.elements();
    let message = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("m-message"))
        .unwrap();

    let copy_clipboard = rune::clipboard::memory();
    ui.use_clipboard(&copy_clipboard);
    let copy_btn = elements
        .iter()
        .find(|e| e.path.starts_with(&message.path) && e.label.as_deref() == Some("Copy"))
        .expect("copy button");
    click(&mut ui, copy_btn);
    assert_eq!(
        copy_clipboard.text().as_deref().map(String::as_str),
        Some(source.as_str())
    );

    assert_eq!(copy_whole_message(&mut ui).as_ref(), source);

    let first = elements
        .iter()
        .find(|e| e.path.starts_with(&message.path) && e.text.as_deref() == Some("First item"))
        .expect("first list item");
    let second = elements
        .iter()
        .find(|e| {
            e.path.starts_with(&message.path)
                && e.text
                    .as_deref()
                    .is_some_and(|t| t.contains("Second") && t.contains("item"))
        })
        .expect("second list item");
    let start = |e: &ElementInfo| (e.rect[0] + 1.0, e.rect[1] + e.rect[3] / 2.0);
    let end = |e: &ElementInfo| (e.rect[0] + e.rect[2] - 1.0, e.rect[1] + e.rect[3] / 2.0);
    let inside = |e: &ElementInfo| (e.rect[0] + 24.0, e.rect[1] + e.rect[3] / 2.0);

    let copied = drag_and_copy(&mut ui, start(first), end(first));
    assert_eq!(copied.as_ref(), "1. **First** item");

    let copied = drag_and_copy(&mut ui, start(first), inside(first));
    let copied = copied.as_ref();
    assert!(
        !copied.is_empty() && !copied.starts_with("1. "),
        "copied={copied:?}"
    );

    let partial = drag_and_copy(&mut ui, start(first), inside(second));
    let partial = partial.as_ref();
    assert!(
        partial.starts_with("1. First item\n2. "),
        "partial multi-item selection keeps list markers: {partial:?}"
    );

    let copied = drag_and_copy(&mut ui, start(first), end(second));
    assert_eq!(copied.as_ref(), "1. **First** item\n2. `Second` item");

    let (_rt2, mut ui) = single_message_ui(
        Role::User,
        "1. Outer\n   - Inner A\n   - Inner B\n2. Second",
    );
    let elements = ui.elements();
    let message = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("m-message"))
        .unwrap();
    let inner_a = elements
        .iter()
        .find(|e| e.path.starts_with(&message.path) && e.text.as_deref() == Some("Inner A"))
        .expect("Inner A");
    let inner_b = elements
        .iter()
        .find(|e| e.path.starts_with(&message.path) && e.text.as_deref() == Some("Inner B"))
        .expect("Inner B");

    let outer_li = elements
        .iter()
        .find(|e| e.path.starts_with(&message.path) && e.path.ends_with("/b0/i0"))
        .expect("outer list item");
    let outer = elements
        .iter()
        .find(|e| e.path.starts_with(&message.path) && e.text.as_deref() == Some("Outer"))
        .expect("Outer");
    let second = elements
        .iter()
        .find(|e| e.path.starts_with(&message.path) && e.text.as_deref() == Some("Second"))
        .expect("Second");

    let copied = drag_and_copy(&mut ui, start(inner_a), end(inner_a));
    assert_eq!(copied.as_ref(), "   - Inner A");

    let copied = drag_and_copy(&mut ui, start(inner_a), end(inner_b));
    assert_eq!(copied.as_ref(), "   - Inner A\n   - Inner B");

    let marker_x = outer_li.rect[0] + (outer.rect[0] - outer_li.rect[0]) * 0.5;
    assert!(marker_x < outer.rect[0] - 1.0);
    let copied = drag_and_copy(
        &mut ui,
        (marker_x, outer.rect[1] + outer.rect[3] / 2.0),
        end(second),
    );
    assert_eq!(
        copied.as_ref(),
        "1. Outer\n   - Inner A\n   - Inner B\n2. Second"
    );
}

#[test]
fn long_reply_copies_offscreen_markdown() {
    let source = (0..250)
        .map(|i| format!("Paragraph **{i}**"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let (_rt, mut ui) = single_message_ui(Role::Assistant, &source);
    assert_eq!(copy_whole_message(&mut ui).as_ref(), source);

    let user = format!("1. First\n2. Second\nAfter list\n\n{source}");
    let (_rt, mut ui) = single_message_ui(Role::User, &user);
    assert_eq!(copy_whole_message(&mut ui).as_ref(), user);
}
