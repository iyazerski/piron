use rune::TextEdit;

use super::{by_key, click, click_key, runtime, settle, single_message_ui};
use crate::app::{
    Catalog, ChatPage, Draft, Existing, Page, Pending, Section, SkillList, Target, Voice, Window,
};
use crate::data::Role;

#[test]
fn project_picker_navigates_filtered_paths_and_wraps_to_no_project() {
    let (_rt, mut ui) = runtime(420.0, Window::Quick);
    let mut draft = Draft::new(Default::default());
    draft.projects = ["/other/app", "/work/api", "/work/app"]
        .map(|path| crate::data::Project {
            id: path.into(),
            name: path.rsplit('/').next().unwrap().into(),
            path: path.into(),
        })
        .into();
    let page = ChatPage::new(0, Target::New(draft), TextEdit::default());
    ui.state.page = Page::Chat(Box::new(page));
    settle(&mut ui);
    click_key(&mut ui, "project-chip");
    ui.paste("WORK");
    settle(&mut ui);
    ui.key(rune::Key::Down.into());
    ui.key(rune::Key::Enter.into());
    settle(&mut ui);
    let draft = ui.state.chat().unwrap().draft().unwrap();
    assert_eq!(draft.project.as_deref(), Some("/work/app"));
    assert!(super::has_label(&ui.elements(), "Open in"));

    click_key(&mut ui, "project-chip");
    ui.key(rune::Key::Up.into());
    ui.key(rune::Key::Enter.into());
    settle(&mut ui);
    assert!(ui.state.chat().unwrap().draft().unwrap().project.is_none());
    assert!(super::has_text(&ui.elements(), "What are we building?"));
    assert!(!super::has_label(&ui.elements(), "Open in"));
}

#[test]
fn dictation_note_points_to_the_microphone_and_opens_general_settings() {
    for (window, width) in [(Window::Quick, 340.0), (Window::Main, 1120.0)] {
        let (_rt, mut ui) = runtime(width, window);
        ui.state.new_chat();
        settle(&mut ui);
        let composer = by_key(&ui.elements(), "composer-box").unwrap().rect;
        ui.update(|s, _| {
            s.chat_mut().unwrap().voice = Voice::Note(
                "Enable Dictation in Settings → General on your computer first.".into(),
            );
        });
        settle(&mut ui);
        let elements = ui.elements();
        let mic = by_key(&elements, "dictate").unwrap();
        let note = by_key(&elements, "dictation-note-content").unwrap();
        assert_eq!(by_key(&elements, "composer-box").unwrap().rect, composer);
        assert!(note.rect[1] >= 0.0 && note.rect[1] + note.rect[3] <= mic.rect[1]);
        if window == Window::Main {
            let settings = elements
                .iter()
                .find(|e| e.role == "link" && e.label.as_deref() == Some("Open Settings"))
                .unwrap();
            click(&mut ui, settings);
            assert!(matches!(
                ui.state.settings_page().unwrap().section,
                Section::General
            ));
        } else {
            ui.key(rune::Key::Escape.into());
            settle(&mut ui);
            assert!(by_key(&ui.elements(), "dictation-note-content").is_none());
        }
    }
}

#[test]
fn skill_selector_matches_the_composer_width_after_resizing() {
    for (window, widths) in [
        (Window::Quick, [420.0, 340.0, 520.0]),
        (Window::Main, [1120.0, 940.0, 1300.0]),
    ] {
        let (_rt, mut ui) = runtime(widths[0], window);
        let mut chat = Existing::new("test".into(), None);
        chat.page = Some(vec![]);
        let mut page = ChatPage::new(0, Target::Existing(chat), TextEdit::new("$"));
        page.composer.focused = true;
        page.completions.skill_key = r#"{"chat":"test"}"#.into();
        page.completions.skills = SkillList::Ready(vec![crate::data::Skill {
            name: "review".into(),
            description:
                "Review the current changes and check for bugs, regressions and missing tests"
                    .into(),
            path: "/tmp/review/SKILL.md".into(),
        }]);
        ui.state.page = Page::Chat(Box::new(page));
        for width in widths {
            ui.set_viewport((width, 620.0), 1.0);
            settle(&mut ui);
            let elements = ui.elements();
            let composer = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("composer-box"))
                .unwrap();
            let popup = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("skills-content"))
                .unwrap();
            assert!(
                (popup.rect[2] - composer.rect[2]).abs() < 1.0,
                "width={width}, popup={:?}, composer={:?}",
                popup.rect,
                composer.rect
            );
            assert!((popup.rect[0] - composer.rect[0]).abs() < 1.0);
        }
        ui.key(rune::Key::Enter.into());
        settle(&mut ui);
        assert_eq!(ui.state.chat().unwrap().composer.text, "$review ");
    }
}

#[test]
fn skill_picker_reopens_and_navigates_from_the_visible_selection() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    let mut chat = Existing::new("test".into(), None);
    chat.page = Some(vec![]);
    let mut page = ChatPage::new(0, Target::Existing(chat), TextEdit::new("$"));
    page.composer.focused = true;
    page.completions.skill_key = r#"{"chat":"test"}"#.into();
    page.completions.skills = SkillList::Ready(
        ["code-review", "review", "deploy"]
            .into_iter()
            .map(|name| crate::data::Skill {
                name: name.into(),
                description: String::new(),
                path: format!("/tmp/{name}/SKILL.md"),
            })
            .collect(),
    );
    ui.state.page = Page::Chat(Box::new(page));
    settle(&mut ui);
    assert!(by_key(&ui.elements(), "skills-content").is_some());
    ui.key(rune::Key::Escape.into());
    settle(&mut ui);
    assert!(by_key(&ui.elements(), "skills-content").is_none());
    ui.key(rune::Key::Backspace.into());
    settle(&mut ui);
    ui.paste("$");
    settle(&mut ui);
    assert!(by_key(&ui.elements(), "skills-content").is_some());

    ui.key(rune::Key::Down.into());
    ui.key(rune::Key::Down.into());
    settle(&mut ui);
    ui.paste("rev");
    settle(&mut ui);
    ui.key(rune::Key::Down.into());
    ui.key(rune::Key::Enter.into());
    settle(&mut ui);
    assert_eq!(ui.state.chat().unwrap().composer.text, "$review ");
}

#[test]
fn model_selector_navigates_filtered_results_in_display_order() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.state.catalog = Catalog::Ready(
        serde_json::from_value(serde_json::json!({
            "models": [
                {"id":"test/alpha-plus", "label":"Alpha Plus"},
                {"id":"test/other", "label":"Other"},
                {"id":"test/alpha", "label":"Alpha"}
            ],
            "default":"test/other", "defaultReasoning":"off"
        }))
        .unwrap(),
    );
    ui.state.new_chat();
    settle(&mut ui);
    let elements = ui.elements();
    click(
        &mut ui,
        by_key(&elements, "composer-model-trigger").unwrap(),
    );
    ui.key(rune::Key::Text("a".into()).into());
    settle(&mut ui);
    ui.key(rune::Key::Down.into());
    ui.key(rune::Key::Enter.into());
    settle(&mut ui);
    assert_eq!(ui.state.config().model, Some("test/alpha-plus"));
}

#[test]
fn saved_usage_shows_the_same_percentage_in_main_and_quick_windows() {
    for (width, window) in [(420.0, Window::Quick), (1120.0, Window::Main)] {
        let (_rt, mut ui) = runtime(width, window);
        let mut chat = Existing::new("test".into(), None);
        chat.page = Some(vec![]);
        let mut page = ChatPage::new(0, Target::Existing(chat), TextEdit::default());
        page.info = Some(
            serde_json::from_value(serde_json::json!({
                "contextUsage": {"tokens": 182_900, "window": 300_000}
            }))
            .unwrap(),
        );
        ui.state.page = Page::Chat(Box::new(page));
        settle(&mut ui);
        assert!(super::has_label(
            &ui.elements(),
            "61% of the context window used"
        ));
    }
}

#[test]
fn model_selector_unifies_model_and_reasoning_in_main_and_quick_windows() {
    for (width, window) in [(420.0, Window::Quick), (1120.0, Window::Main)] {
        let (_rt, mut ui) = runtime(width, window);
        ui.state.catalog = Catalog::Ready(serde_json::from_value(serde_json::json!({
            "models":[
                {"id":"test/model", "label":"Test", "reasoningLevels":["minimal", "low", "medium", "high", "xhigh", "max"]},
                {"id":"openai/gpt-5", "label":"GPT-5", "reasoningLevels":["low", "medium", "high"]}
            ],
            "default":"test/model", "defaultReasoning":"high"
        })).unwrap());
        let mut chat = Existing::new(
            "test".into(),
            Some(
                serde_json::from_value(serde_json::json!({
                    "id":"test", "status":"idle", "cwd":"/tmp", "createdAt":"2026-01-01T00:00:00Z", "reasoning":"high"
                }))
                .unwrap(),
            ),
        );
        chat.page = Some(vec![]);
        let mut page = ChatPage::new(0, Target::Existing(chat), TextEdit::default());
        page.info = Some(
            serde_json::from_value(serde_json::json!({
                "model": "test/model",
                "reasoning": "high"
            }))
            .unwrap(),
        );
        ui.state.page = Page::Chat(Box::new(page));
        settle(&mut ui);

        let elements = ui.elements();
        assert!(
            elements.iter().all(|e| e.role != "slider"),
            "no separate inline reasoning slider when closed: width={width}"
        );
        let trigger = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("composer-model-trigger"))
            .unwrap();
        assert_eq!(trigger.role, "combobox");
        assert!(
            elements.iter().any(|e| {
                e.key.as_deref() == Some("composer-model-trigger-effort")
                    && e.text.as_deref() == Some("High")
            }),
            "trigger shows active reasoning effort: width={width}"
        );

        click(&mut ui, trigger);
        let elements = ui.elements();
        let slider = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("composer-model-reasoning"))
            .expect("effort card mounts pill reasoning slider");
        assert_eq!(slider.role, "slider");
        let [sx, sy, sw, sh] = slider.rect;
        // Drag to stop 4 of 5 ("xhigh"): pad = 13, travel = sw - 26.
        let target_x = sx + 13.0 + (sw - 26.0) * (4.0 / 5.0);
        let mid_y = sy + sh / 2.0;
        ui.pointer_move(sx + 13.0, mid_y);
        ui.pointer_down(sx + 13.0, mid_y);
        ui.pointer_move(target_x, mid_y);
        settle(&mut ui);
        assert!(
            ui.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("composer-model-effort")
                    && e.text.as_deref() == Some("X-High")),
            "dragging previews the targeted reasoning level in the card header"
        );
        ui.pointer_up(target_x, mid_y);
        settle(&mut ui);
        assert_eq!(ui.state.config().reasoning, Some("xhigh"));

        let header = ui
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("composer-model-header"))
            .unwrap();
        click(&mut ui, &header);
        let gpt = ui
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("composer-model-option-openai/gpt-5"))
            .expect("model list shows available models");
        click(&mut ui, &gpt);
        assert_eq!(ui.state.config().model, Some("openai/gpt-5"));
        assert!(
            ui.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("composer-model-reasoning")),
            "picking a reasoning model returns to the effort card"
        );

        let esc = rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::default(),
        };
        ui.update(|s, tx| {
            assert!(crate::view::on_key(s, &esc, tx));
        });
        settle(&mut ui);
        assert!(
            ui.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("composer-model-content"))
        );
    }
}

#[test]
fn reopening_the_same_queued_message_keeps_edits_and_cancel_restores_the_draft() {
    let (_rt, mut ui) = single_message_ui(Role::User, "First");
    ui.update(|s, tx| {
        s.composer_field().insert("Draft");
        let chat = s.chat_mut().unwrap().existing_mut().unwrap();
        chat.queued.push(crate::data::Queued {
            id: "next".into(),
            text: "Next @`tests/some file.rs`".into(),
            images: 0,
            error: None,
        });
        s.edit_queued("next", tx);
        s.composer_field().insert(" question");
        s.edit_queued("next", tx);
        assert_eq!(s.composer_field().text, "Next some file.rs question");
        assert_eq!(
            s.composer_field().pills().next().unwrap().1,
            "tests/some file.rs"
        );
        s.cancel_queue_edit();
        assert_eq!(s.composer_field().text, "Draft");
    });
}

#[test]
fn starting_a_chat_preserves_edits_in_the_composer_or_saved_draft() {
    for navigate in [false, true] {
        let (_rt, mut ui) = runtime(1120.0, Window::Main);
        ui.update(|s, tx| {
            s.new_chat();
            let nav = s.chat().unwrap().nav;
            s.composer_field().insert("First");
            s.send(tx);
            if navigate {
                *s.composer_field() = TextEdit::new("Next question");
                s.open_chat("other".into());
            } else {
                let clip = rune::ClipboardContent::default().with_files(["next.png".into()]);
                assert!(s.paste(&clip, tx));
                // Removing the link doesn't remove the attachment.
                *s.composer_field() = TextEdit::new("First");
            }
            s.chat_created(
                nav,
                crate::data::Created {
                    chat_id: "started".into(),
                    send_error: None,
                },
                Pending {
                    text: "First".into(),
                    images: vec![],
                    at: 1,
                },
                None,
                vec![],
            );
            if navigate {
                assert!(s.shows_chat("other"));
                s.new_chat();
                assert_eq!(s.composer_field().text, "Next question");
            } else {
                assert!(s.shows_chat("started"));
                let page = s.chat().unwrap();
                assert_eq!(page.attached.len(), 1);
                assert_eq!(page.existing().unwrap().pending[0].text, "First");
            }
        });
    }
}

#[test]
fn file_mentions_keep_the_selected_path_through_editing_and_send() {
    let (_rt, mut ui) = single_message_ui(Role::User, "Previous");
    ui.update(|s, _| {
        let page = s.chat_mut().unwrap();
        page.composer.focused = true;
        page.completions.skill_key = r#"{"chat":"test"}"#.into();
        page.completions.skills = SkillList::Ready(vec![crate::data::Skill {
            name: "review".into(),
            description: String::new(),
            path: "/review/SKILL.md".into(),
        }]);
    });
    settle(&mut ui);
    ui.paste("dev@example.org https://example.org/src /tmp/foo");
    settle(&mut ui);
    assert!(by_key(&ui.elements(), "files-content").is_none());
    assert!(by_key(&ui.elements(), "skills-content").is_none());
    ui.update(|s, _| s.composer_field().clear());
    ui.paste("Check @main");
    settle(&mut ui);
    let menu = &mut ui.state.chat_mut().unwrap().completions;
    menu.files.as_mut().unwrap().result =
        Some(Ok(vec!["main.rs".into(), "src/main file.rs".into()]));
    settle(&mut ui);
    assert!(by_key(&ui.elements(), "files-content").is_some());
    ui.key(rune::Key::Down.into());
    ui.key(rune::Key::Tab.into());
    settle(&mut ui);
    ui.paste("/rev");
    settle(&mut ui);
    ui.key(rune::Key::Enter.into());
    settle(&mut ui);
    let field = &ui.state.chat().unwrap().composer;
    assert_eq!(field.text, "Check main file.rs $review ");
    assert_eq!(field.pills().next().unwrap().1, "src/main file.rs");

    let [x, y, w, h] = by_key(&ui.elements(), "composer").unwrap().rect;
    ui.pointer_move(x + 75.0, y + h / 2.0);
    settle(&mut ui);
    assert_eq!(
        by_key(&ui.elements(), "composer").unwrap().help.as_deref(),
        Some("src/main file.rs")
    );
    ui.pointer_move(x + w - 1.0, y + h / 2.0);
    settle(&mut ui);
    assert!(by_key(&ui.elements(), "composer").unwrap().help.is_none());

    ui.key(rune::Key::Enter.into());
    settle(&mut ui);
    let pending = &ui.state.chat().unwrap().existing().unwrap().pending;
    assert_eq!(pending[0].text, "Check @`src/main file.rs` $review");
    assert!(super::has_label(&ui.elements(), "Open main file.rs"));
}

#[test]
fn long_project_names_fit_inline_in_the_smallest_quick_window() {
    let (_rt, mut ui) = runtime(crate::MIN_SIZE.0, Window::Quick);
    let mut draft = Draft::new(Default::default());
    let name = "a-project-name-too-long-for-the-quick-window";
    draft.project = Some(name.into());
    draft.projects.push(crate::data::Project {
        id: name.into(),
        name: name.into(),
        path: name.into(),
    });
    let page = ChatPage::new(0, Target::New(draft), TextEdit::default());
    ui.state.page = Page::Chat(Box::new(page));
    settle(&mut ui);

    let elements = ui.elements();
    let [x, y, w, h] = by_key(&elements, "project-chip").unwrap().rect;
    let [left, top, width, _] = super::by_text(&elements, "What are we building in")
        .unwrap()
        .rect;
    assert!(!super::has_text(&elements, "?"));
    assert!((y..y + h).contains(&top));
    assert!(left >= 0.0 && left + width <= x);
    assert!(x + w <= crate::MIN_SIZE.0);
}
