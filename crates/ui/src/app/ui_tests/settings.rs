use rune::{Runtime, TextEdit};

use super::{click, has_text, runtime, settle, test_settings};
use crate::app::{Section, State, Window};

#[test]
fn phone_settings_stop_showing_progress_when_loading_fails() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings_section(Section::Phone);
        s.settings_page_mut().unwrap().settings = Some(test_settings());
    });
    settle(&mut ui);
    assert!(ui.elements().iter().any(|e| e.role == "progressbar"));

    ui.update(|s, _| {
        s.settings_page_mut().unwrap().phone.error = Some("Engine offline".into());
    });
    settle(&mut ui);
    let elements = ui.elements();
    assert!(has_text(&elements, "Engine offline"));
    assert!(!elements.iter().any(|e| e.role == "progressbar"));
}

#[test]
fn skills_and_extensions_install_and_remove_packages() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings_section(Section::Resources);
        s.settings_page_mut().unwrap().resources = Some(Ok(vec![crate::data::Resource {
            kind: crate::data::ResourceKind::Extensions,
            name: "pi-tools".into(),
            path: "/npm/pi-tools/index.js".into(),
            group: "npm:pi-tools".into(),
            package: true,
            enabled: true,
        }]));
    });
    settle(&mut ui);
    let find = |ui: &Runtime<State>, key: &str| {
        ui.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
    };
    assert!(
        ui.elements().iter().any(|e| e
            .text
            .as_deref()
            .is_some_and(|t| t.starts_with("No skills yet"))),
        "an empty Skills section still shows, so skills can be added"
    );

    let add = find(&ui, "add-skills").expect("Add skills button");
    click(&mut ui, &add);
    assert!(find(&ui, "package-add-form").is_some());
    assert!(find(&ui, "add-extensions").is_none(), "one form at a time");
    ui.update(|s, _| {
        let page = s.settings_page_mut().unwrap();
        page.add_package
            .as_mut()
            .unwrap()
            .source
            .replace_text("anthropics/skills");
        s.install_package();
    });
    settle(&mut ui);
    let page = ui.state.settings_page().unwrap();
    assert!(page.resource_saving && page.add_package.as_ref().unwrap().installing);
    ui.update(|s, tx| {
        let esc = rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::default(),
        };
        assert!(crate::view::on_key(s, &esc, tx));
    });
    assert!(
        ui.state.settings_page().unwrap().add_package.is_some(),
        "Escape doesn't drop an install in progress"
    );

    ui.update(|s, _| {
        let page = s.settings_page_mut().unwrap();
        page.add_package = None;
        page.resource_saving = false;
    });
    settle(&mut ui);
    let remove = ui
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Remove npm:pi-tools"))
        .expect("a package offers Remove");
    click(&mut ui, &remove);
    let page = ui.state.settings_page().unwrap();
    assert_eq!(page.removing.as_deref(), Some("npm:pi-tools"));
    assert!(page.resource_saving);
}

#[test]
fn instructions_offer_other_agents_files_and_save_edits() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings_section(Section::Instructions);
        let editor = &mut s.settings_page_mut().unwrap().instructions;
        editor.busy = false;
        editor.loaded = Some(Ok(crate::data::Instructions {
            path: "~/.pi/agent/AGENTS.md".into(),
            target: None,
            content: None,
            others: vec![crate::data::OtherInstructions {
                agent: "Codex".into(),
                path: "~/.codex/AGENTS.md".into(),
            }],
        }));
    });
    settle(&mut ui);
    let elements = ui.elements();
    let codex = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("instructions-Codex"))
        .expect("Codex's instructions are offered");
    let use_it = elements
        .iter()
        .find(|e| e.path.starts_with(&codex.path) && e.role == "button")
        .expect("a Use button");
    click(&mut ui, use_it);
    assert!(ui.state.settings_page().unwrap().instructions.busy);

    ui.update(|s, _| {
        let editor = &mut s.settings_page_mut().unwrap().instructions;
        editor.busy = false;
        editor.loaded = Some(Ok(crate::data::Instructions {
            path: "~/.pi/agent/AGENTS.md".into(),
            target: Some("~/.codex/AGENTS.md".into()),
            content: Some("Be brief.\n".into()),
            others: Vec::new(),
        }));
        editor.text = TextEdit::new("Be brief.\n");
    });
    settle(&mut ui);
    let elements = ui.elements();
    assert!(
        elements
            .iter()
            .any(|e| e.text.as_deref() == Some("~/.pi/agent/AGENTS.md → ~/.codex/AGENTS.md"))
    );
    assert!(
        !elements
            .iter()
            .any(|e| e.key.as_deref() == Some("instructions-Codex"))
    );
    ui.update(|s, _| s.save_instructions());
    assert!(
        !ui.state.settings_page().unwrap().instructions.busy,
        "nothing to save"
    );

    ui.update(|s, _| {
        let editor = &mut s.settings_page_mut().unwrap().instructions;
        editor.text.replace_text("Be terse.\n");
    });
    settle(&mut ui);
    let save = ui
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("instructions-save"))
        .expect("Save button");
    click(&mut ui, &save);
    assert!(ui.state.settings_page().unwrap().instructions.busy);
}

#[test]
fn dictation_is_discoverable_before_opt_in_and_shows_download_progress() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| s.new_chat());
    settle(&mut ui);
    assert!(super::has_label(&ui.elements(), "Dictate"));
    ui.update(|s, _| {
        s.open_settings_section(Section::General);
        s.settings_page_mut().unwrap().settings = Some(test_settings());
    });
    settle(&mut ui);
    if cfg!(windows) {
        assert!(has_text(&ui.elements(), "Run pi in"));
    }
    assert!(super::has_label(&ui.elements(), "Dictation"));
    let size = if cfg!(target_os = "macos") {
        "556 MB"
    } else {
        "508 MB"
    };
    assert!(
        ui.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains(size)))
    );
    super::click_label(&mut ui, "Dictation");
    ui.update(|s, _| {
        let page = s.settings_page_mut().unwrap();
        assert!(page.settings.as_ref().unwrap().dictation);
        page.dictation = Some(crate::data::DictationStatus::Downloading(42));
    });
    settle(&mut ui);
    assert!(has_text(
        &ui.elements(),
        &format!("Downloading Ribbon… 42% of {size}")
    ));
}

#[test]
fn import_settings_checks_only_when_opened_and_imports_per_source() {
    use crate::client::EngineState;
    use crate::data::{Harness, HarnessImport, ImportReport};

    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.engine_changed(EngineState::Up);
        s.open_settings();
    });
    settle(&mut ui);
    assert!(
        !ui.state.settings_page().unwrap().import.loading
            && ui.state.settings_page().unwrap().import.status.is_none(),
        "opening Settings on General must not scan external harnesses"
    );

    ui.update(|s, _| s.show_settings_section(Section::Import));
    settle(&mut ui);
    assert!(
        ui.state.settings_page().unwrap().import.loading,
        "opening Import section starts scanning"
    );

    ui.update(|s, _| {
        let import = &mut s.settings_page_mut().unwrap().import;
        import.loading = false;
        import.status = Some(Ok(vec![
            HarnessImport {
                harness: Harness::Claude,
                other: false,
                history_dir: "/home/test/.claude/projects".into(),
                history_error: None,
                detected: false,
                total: 0,
                imported: 0,
                unsynced: 0,
            },
            HarnessImport {
                harness: Harness::Claude,
                other: true,
                history_dir: "/mnt/c/Users/Test/.claude/projects".into(),
                history_error: None,
                detected: true,
                total: 4,
                imported: 0,
                unsynced: 4,
            },
            HarnessImport {
                harness: Harness::Codex,
                other: false,
                history_dir: "/home/test/.codex/sessions".into(),
                history_error: None,
                detected: true,
                total: 2,
                imported: 2,
                unsynced: 0,
            },
        ]));
    });
    settle(&mut ui);
    let elements = ui.elements();
    assert!(has_text(&elements, "Claude Code"));
    assert!(has_text(&elements, "4 chats ready to import."));
    assert!(has_text(&elements, "Codex"));
    assert!(has_text(&elements, "All 2 chats imported."));

    let import_btn = elements
        .into_iter()
        .find(|e| e.key.as_deref() == Some("import-claude-other"))
        .expect("Claude import button");
    click(&mut ui, &import_btn);
    assert_eq!(
        ui.state.settings_page().unwrap().import.importing,
        Some((Harness::Claude, true))
    );

    ui.update(|s, _| {
        let import = &mut s.settings_page_mut().unwrap().import;
        import.importing = None;
        import.last_report = Some(ImportReport {
            harness: Harness::Claude,
            imported: 4,
            skipped: 0,
            failed: 0,
            errors: Vec::new(),
        });
        import.status = Some(Ok(vec![
            HarnessImport {
                harness: Harness::Claude,
                other: true,
                history_dir: "/mnt/c/Users/Test/.claude/projects".into(),
                history_error: None,
                detected: true,
                total: 4,
                imported: 4,
                unsynced: 0,
            },
            HarnessImport {
                harness: Harness::Codex,
                other: false,
                history_dir: "/home/test/.codex/sessions".into(),
                history_error: None,
                detected: true,
                total: 2,
                imported: 2,
                unsynced: 0,
            },
        ]));
    });
    settle(&mut ui);
    let elements = ui.elements();
    assert!(has_text(&elements, "All 4 chats imported."));
    assert!(!has_text(&elements, "Imported 4 chats from Claude Code."));
}
