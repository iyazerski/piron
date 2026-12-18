use rune::{ElementInfo, TextEdit};

use super::{by_key, click, click_key, runtime, settle};
use crate::app::{ChatPage, Existing, Page, Section, State, Target, Voice, Window};
use crate::client::EngineState;
use crate::data::{Message, MessageStatus, Part, Role};

#[test]
fn open_in_remembers_the_selected_app_for_the_open_button() {
    let path = std::env::temp_dir();
    let chat = serde_json::from_value(serde_json::json!({
        "id": "test", "status": "idle", "createdAt": "2026-01-01T00:00:00Z",
        "cwd": path, "project": {"id": path, "name": "app", "path": path},
    }))
    .unwrap();
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.state.project_apps.push(crate::app::ProjectApp::editor(
        "VS Code",
        path.join("code"),
        None,
    ));
    let chat = Existing::new("test".into(), Some(chat));
    ui.state.page = Page::Chat(Box::new(ChatPage::new(
        0,
        Target::Existing(chat),
        TextEdit::default(),
    )));
    settle(&mut ui);

    assert!(super::has_label(&ui.elements(), "Open project in VS Code"));
    #[cfg(not(windows))]
    {
        super::click_text(&mut ui, "Open");
        assert_eq!(
            ui.take_open_with_requests(),
            [rune::OpenWithRequest::new(path.join("code"), [&path])]
        );
    }
    super::click_label(&mut ui, "Open in");
    #[cfg(windows)]
    assert!(super::has_text(&ui.elements(), "Explorer"));
    #[cfg(not(windows))]
    {
        let files = if cfg!(target_os = "macos") {
            "Finder"
        } else {
            "File Manager"
        };
        super::click_text(&mut ui, files);
        assert_eq!(
            ui.take_path_requests(),
            [rune::PathRequest {
                path,
                action: rune::PathAction::Open
            }]
        );
        assert!(!super::has_text(&ui.elements(), files));
        assert!(super::has_label(
            &ui.elements(),
            &format!("Open project in {files}")
        ));
        super::click_text(&mut ui, "Open");
        assert_eq!(ui.take_path_requests()[0].path, std::env::temp_dir());
    }
}

#[test]
fn release_and_updated_notices_fit_one_line_and_dismiss() {
    let center_y = |e: &ElementInfo| e.rect[1] + e.rect[3] / 2.0;
    let (_rt, mut ui) = runtime(420.0, Window::Quick);
    ui.state.prefs.borrow_mut().available_release = Some("9.9.9".into());
    ui.state.release_notice = Some("9.9.9".into());
    settle(&mut ui);
    let elements = ui.elements();
    let release = elements
        .iter()
        .find(|e| e.role == "status" && e.label.as_deref() == Some("Piron 9.9.9 is out"))
        .unwrap();
    assert!((release.rect[1] - 16.0).abs() < 1.0);
    assert!(
        release.rect[3] <= 44.0,
        "release notice should be one line: {:?}",
        release.rect
    );
    assert!(
        !elements
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains("restarts"))),
        "release notice should omit the description"
    );
    let update = elements
        .iter()
        .find(|e| e.role == "link" && e.label.as_deref() == Some("Update"))
        .unwrap();
    let close = elements
        .iter()
        .find(|e| e.label.as_deref() == Some("Close"))
        .unwrap();
    assert!(
        (center_y(update) - center_y(close)).abs() < 1.0
            && (center_y(update) - center_y(release)).abs() < 1.0,
        "title, update link and close button share one line: release={:?} update={:?} close={:?}",
        release.rect,
        update.rect,
        close.rect
    );
    click(&mut ui, close);
    assert!(ui.state.release_notice.is_none());
    assert!(by_key(&ui.elements(), "update-dot").is_some());
    assert_eq!(
        ui.state.prefs.borrow().dismissed_release.as_deref(),
        Some("9.9.9")
    );

    ui.update(|s, _| s.updated_notice = Some("0.2.19".into()));
    settle(&mut ui);
    let elements = ui.elements();
    let notice = elements
        .iter()
        .find(|e| e.role == "status" && e.label.as_deref() == Some("Piron updated to 0.2.19"))
        .unwrap();
    assert!((notice.rect[1] - 16.0).abs() < 1.0);
    assert!(
        notice.rect[3] <= 44.0,
        "updated notice should be one line: {:?}",
        notice.rect
    );
    let notes = elements
        .iter()
        .find(|e| e.role == "link" && e.label.as_deref() == Some("Release notes"))
        .unwrap();
    let close = elements
        .iter()
        .find(|e| e.label.as_deref() == Some("Close"))
        .unwrap();
    assert!((center_y(notes) - center_y(close)).abs() < 1.0);
    assert!(
        notice.rect[0] >= 15.0 && notice.rect[0] + notice.rect[2] <= 405.0,
        "updated notice fits inside the quick window: {:?}",
        notice.rect
    );
    click(&mut ui, notes);
    assert_eq!(
        ui.take_url_requests(),
        ["https://github.com/iyazerski/piron/releases/tag/v0.2.19"]
    );
    assert!(ui.state.updated_notice.is_none());

    ui.update(|s, _| s.updated_notice = Some("0.2.19".into()));
    settle(&mut ui);
    let close = ui
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Close"))
        .unwrap();
    click(&mut ui, &close);
    assert!(ui.state.updated_notice.is_none());
    assert!(ui.take_url_requests().is_empty());

    let (_rt, mut main) = runtime(1120.0, Window::Main);
    main.state.prefs.borrow_mut().release_checked = Some(chrono::Utc::now());
    main.state.release_notice = Some("0.0.1".into());
    settle(&mut main);
    let update = main
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Update"))
        .unwrap();
    click(&mut main, &update);
    assert!(main.state.release_notice.is_none());
    assert_eq!(
        main.state.settings_page().map(|p| p.section),
        Some(Section::About)
    );
}

#[test]
fn dismissed_update_marks_settings_and_about_until_piron_is_current() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    settle(&mut ui);
    assert!(by_key(&ui.elements(), "update-dot").is_none());

    ui.update(|s, _| {
        let mut prefs = s.prefs.borrow_mut();
        prefs.release_checked = Some(chrono::Utc::now());
        prefs.available_release = Some("9.9.9".into());
        prefs.dismissed_release = prefs.available_release.clone();
    });
    settle(&mut ui);
    let dot_color = |elements: &[ElementInfo], key: &str| {
        let row = by_key(elements, key).unwrap();
        let dot = by_key(elements, "update-dot").unwrap();
        let label = elements
            .iter()
            .find(|e| e.path.starts_with(&row.path) && e.text == row.label)
            .unwrap();
        assert!(dot.path.starts_with(&row.path));
        let gap = dot.rect[0] - label.rect[0] - label.rect[2];
        assert!((4.0..=8.0).contains(&gap), "{key} dot gap: {gap}");
        let center_y = |e: &ElementInfo| e.rect[1] + e.rect[3] / 2.0;
        assert!((center_y(dot) - center_y(label)).abs() <= 1.0);
        dot.fill
    };
    let blue = dot_color(&ui.elements(), "settings");
    ui.update(|s, _| s.prefs.borrow_mut().accent = crate::prefs::Accent::Green);
    settle(&mut ui);
    let green = dot_color(&ui.elements(), "settings");
    assert_ne!(green, blue);

    click_key(&mut ui, "settings");
    assert_eq!(dot_color(&ui.elements(), "about"), green);
    click_key(&mut ui, "about");
    assert_eq!(ui.state.settings_page().unwrap().section, Section::About);

    ui.update(|s, _| s.prefs.borrow_mut().available_release = None);
    settle(&mut ui);
    assert!(by_key(&ui.elements(), "update-dot").is_none());
    click_key(&mut ui, "back");
    assert!(by_key(&ui.elements(), "update-dot").is_none());
}

#[test]
fn hiding_details_slides_messages_and_composer_together() {
    let (_rt, mut ui) = super::single_message_ui(Role::Assistant, "Hello");
    let center = |[x, _, w, _]: [f32; 4]| x + w / 2.0;
    let before = by_key(&ui.elements(), "composer").unwrap().rect;

    ui.update(|s, tx| {
        tx.animated();
        s.toggle_details();
    });
    ui.frame(1.0 / 60.0);

    let elements = ui.elements();
    let composer = by_key(&elements, "composer").unwrap();
    let messages = by_key(&elements, "messages").unwrap();
    let x = center(composer.rect);
    assert_eq!(composer.opacity, 1.0);
    assert_eq!(composer.rect[1], before[1]);
    assert!(center(before) < x && x < center(composer.target));
    assert!((center(messages.rect) - x).abs() < 1.0);
}

#[test]
fn pages_swap_without_showing_through_or_sliding() {
    type Change = fn(&mut State);
    let sequences: [&[Change]; 4] = [
        &[|s| s.open_changes("0"), State::back],
        &[State::open_settings, State::close_settings],
        &[
            State::open_settings,
            |s| s.show_settings_section(Section::Appearance),
            |s| s.show_settings_section(Section::Models),
            |s| s.show_settings_section(Section::AgentTools),
            |s| s.show_settings_section(Section::Instructions),
            |s| s.show_settings_section(Section::Resources),
            |s| s.show_settings_section(Section::Mcp),
            |s| s.show_settings_section(Section::Phone),
            State::close_settings,
        ],
        &[
            |s| s.open_chat("other".into()),
            State::new_chat,
            |s| s.open_chat("test".into()),
        ],
    ];
    for sequence in sequences {
        let (_rt, mut ui) = runtime(1120.0, Window::Main);
        ui.state.engine_up = true;
        ui.state.prefs.borrow_mut().show_details = true;
        let mut chat = Existing::new("test".into(), None);
        chat.page = Some(vec![Message {
            id: "earlier".into(),
            role: Role::Assistant,
            created_at: 0,
            ended_at: 0,
            status: MessageStatus::Complete,
            parts: vec![Part::Text {
                text: "Earlier reply.".into(),
            }],
        }]);
        ui.state.page = Page::Chat(Box::new(ChatPage::new(
            0,
            Target::Existing(chat),
            TextEdit::default(),
        )));
        settle(&mut ui);
        for &change in sequence {
            ui.update(move |s, tx| {
                tx.animated();
                change(s);
            });
            ui.frame(1.0 / 120.0);
            let elements = ui.elements();
            let page = elements
                .iter()
                .find(|e| e.key.as_deref().is_some_and(|k| k.ends_with("-page")))
                .unwrap();
            assert!(page.opacity < 1.0, "the new page {:?} fades in", page.key);
            for e in elements.iter().filter(|e| e.path.starts_with(&page.path)) {
                let moved = (e.rect[0] - e.target[0])
                    .abs()
                    .max((e.rect[1] - e.target[1]).abs());
                assert!(
                    moved < 0.5,
                    "{:?} ({:?}) slides into place inside {:?}",
                    e.key,
                    e.text,
                    page.key
                );
            }
            let exiting: Vec<_> = elements
                .iter()
                .filter(|e| e.exiting)
                .map(|e| (&e.key, e.role, e.opacity, &e.path))
                .collect();
            assert!(
                exiting.is_empty(),
                "the old page stays on screen: {exiting:?}"
            );
            settle(&mut ui);
        }
    }
}

#[test]
fn hiding_quick_window_cancels_dictation_while_awaiting_permission() {
    let (_rt, mut ui) = runtime(420.0, Window::Quick);
    ui.state.new_chat();
    ui.state.chat_mut().unwrap().voice = Voice::Authorizing;
    ui.state.hide();
    assert!(matches!(ui.state.chat().unwrap().voice, Voice::Idle));
}

#[test]
fn engine_starting_blurs_window_and_hides_down_warnings() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.updated_notice = Some("0.2.20".into());
        s.list.error = Some(crate::client::DOWN.into());
        s.engine_changed(EngineState::Starting);
    });
    settle(&mut ui);

    let elements = ui.elements();
    let overlay = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("engine-starting"))
        .expect("engine-starting overlay should be mounted");
    assert!(
        overlay.backdrop_blur > 0.0,
        "engine-starting overlay should blur the window"
    );
    assert!(
        elements
            .iter()
            .all(|e| e.text.as_deref() != Some(crate::client::DOWN)),
        "engine-down warning should stay hidden while starting"
    );
    assert!(
        elements.iter().all(|e| e.key.as_deref() != Some("updated")),
        "updated notice should wait until the engine finishes starting"
    );

    ui.update(|s, _| s.engine_changed(EngineState::Down));
    settle(&mut ui);
    let elements = ui.elements();
    assert!(
        elements
            .iter()
            .all(|e| e.key.as_deref() != Some("engine-starting")),
        "overlay should disappear once startup ends"
    );
    let warnings = elements
        .iter()
        .filter(|e| e.text.as_deref() == Some(crate::client::DOWN))
        .count();
    assert_eq!(warnings, 2, "sidebar empty text and single warning banner");

    ui.update(|s, _| s.engine_changed(EngineState::Up));
    settle(&mut ui);
    let elements = ui.elements();
    assert!(
        elements
            .iter()
            .all(|e| e.text.as_deref() != Some(crate::client::DOWN)),
        "warnings should clear when engine comes up"
    );
    assert!(
        elements.iter().any(|e| e.key.as_deref() == Some("updated")),
        "updated notice should appear once engine is up"
    );
}
