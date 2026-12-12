use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use rune::{App, AppSpec, ElementInfo, Env, Runtime, TextEdit};

use super::*;
use crate::api::{Api, Shared};
use crate::data::{Message, MessageStatus, Part, Role, ToolState};

fn runtime(width: f32, window: Window) -> (tokio::runtime::Runtime, Runtime<State>) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let path = std::env::temp_dir().join(format!("piron-ui-{}", uuid::Uuid::new_v4()));
    let shared = Shared::start(
        rt.handle().clone(),
        crate::client::Link::nowhere(),
        path.join("ui.json"),
        None,
        false,
    );
    let app = App::new(AppSpec::new(
        "test",
        (width, 620.0),
        || unreachable!(),
        crate::view::view,
    ));
    let api = Api::start(&shared, app.handle(), app.handle());
    let mut prefs = crate::prefs::Prefs::default();
    prefs.onboarding_done = Some(true);
    let state = State::new(
        api,
        window,
        Rc::new(RefCell::new(prefs)),
        Rc::new(Cell::new(None)),
        Rc::new(Cell::new(false)),
        Rc::new(OnceCell::new()),
    );
    let state = State {
        setup: SetupState {
            status: Some(crate::setup::Status::Ready),
            ..SetupState::default()
        },
        ..state
    };
    let text =
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
    let runtime = Runtime::with_text(
        state,
        crate::view::view,
        (width, 620.0),
        Env::new(true, 1.0),
        text,
    );
    (rt, runtime)
}

fn settle(runtime: &mut Runtime<State>) {
    for _ in 0..30 {
        runtime.frame(1.0 / 30.0);
    }
}

fn click(runtime: &mut Runtime<State>, element: &ElementInfo) {
    let [x, y, w, h] = element.rect;
    runtime.pointer_down(x + w / 2.0, y + h / 2.0);
    runtime.pointer_up(x + w / 2.0, y + h / 2.0);
    settle(runtime);
}

fn by_key<'a>(elements: &'a [ElementInfo], key: &str) -> Option<&'a ElementInfo> {
    elements.iter().find(|e| e.key.as_deref() == Some(key))
}

fn has_label(elements: &[ElementInfo], label: &str) -> bool {
    elements.iter().any(|e| e.label.as_deref() == Some(label))
}

fn has_text(elements: &[ElementInfo], text: &str) -> bool {
    elements.iter().any(|e| e.text.as_deref() == Some(text))
}

fn click_key(ui: &mut Runtime<State>, key: &str) {
    let el = by_key(&ui.elements(), key)
        .unwrap_or_else(|| panic!("missing element with key {key:?}"))
        .clone();
    click(ui, &el);
}

fn click_label(ui: &mut Runtime<State>, label: &str) {
    let el = ui
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("missing element with label {label:?}"));
    click(ui, &el);
}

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

    click_key(&mut ui, "project-chip");
    ui.key(rune::Key::Up.into());
    ui.key(rune::Key::Enter.into());
    settle(&mut ui);
    assert!(ui.state.chat().unwrap().draft().unwrap().project.is_none());
}

fn test_settings() -> crate::data::Settings {
    crate::data::Settings {
        sidecar_model: None,
        notify: crate::data::Notify::Away,
        open_at_login: false,
        expand_tools: false,
        send_behavior: crate::data::SendBehavior::Queue,
        tool_routing: true,
        background_jobs: true,
        second_opinion: false,
        browser_use: false,
        computer_use: false,
        gui_model: None,
        gui_thinking: None,
        chat_models: vec![],
    }
}

#[cfg(windows)]
#[test]
fn setup_explains_engine_consent_and_pi_steps() {
    use crate::setup::Status;
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| s.setup.status = Some(Status::NeedsEngine("Ubuntu".into())));
    settle(&mut ui);
    let elements = ui.elements();
    assert!(has_label(&elements, "Install engine"));
    assert!(elements.iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("Ubuntu") && t.contains("keep it in sync"))
    }));
    assert!(ui.state.prefs.borrow().managed_wsl.is_none());

    ui.update(|s, _| s.setup.status = Some(Status::NeedsPi(Some("Ubuntu".into()))));
    settle(&mut ui);
    let elements = ui.elements();
    for label in [
        "Install pi",
        "pi install instructions",
        "Open WSL terminal",
        "Check again",
    ] {
        assert!(has_label(&elements, label), "missing setup action: {label}");
    }
}

#[test]
fn guided_setup_tour_walks_pi_accounts_and_agent_tools() {
    use crate::data::{Account, Settings, ToolStatus, ToolStatuses};
    use crate::setup::{PiInfo, Status};

    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.prefs.borrow_mut().onboarding_done = None;
        s.setup.status = Some(Status::NeedsPi(None));
        s.setup.tour = Some(Tour::new(TourStep::Pi));
    });
    settle(&mut ui);
    let elements = ui.elements();
    for label in [
        "Install pi",
        "pi install instructions",
        "Check again",
        "Skip",
    ] {
        assert!(
            has_label(&elements, label),
            "missing step 1 button: {label}"
        );
    }

    ui.update(|s, _| {
        s.setup.pi = PiState::Installed(PiInfo {
            version: "1.7.0".into(),
            location: "/Users/test/.pi/agent/bin/pi".into(),
        });
        s.engine_changed(EngineState::Up);
        let tour = s.setup.tour.as_mut().unwrap();
        let account = |provider: &str, name: &str, oauth: bool, api_key: bool| Account {
            provider: provider.into(),
            name: name.into(),
            oauth,
            api_key,
            source: None,
            label: None,
        };
        tour.settings.accounts.list = Some(Ok(vec![
            account("anthropic", "Anthropic", true, true),
            account("google", "Google", false, true),
            account("google-ai-ultra", "Google AI Ultra plan", true, false),
            account("openai", "OpenAI", true, true),
            account("openrouter", "OpenRouter", true, true),
        ]));
        tour.settings.settings = Some(Settings {
            second_opinion: true,
            ..test_settings()
        });
        tour.settings.tools.status = Some(ToolStatuses {
            web: Some(ToolStatus::Missing),
            browser: Some(ToolStatus::Missing),
            computer: Some(ToolStatus::Missing),
            ..ToolStatuses::default()
        });
    });
    settle(&mut ui);
    assert_eq!(
        ui.state.setup.tour.as_ref().map(|t| t.step),
        Some(TourStep::Accounts)
    );
    let elements = ui.elements();
    assert!(has_text(&elements, "Sign in to a provider"));
    let featured_y = |key: &str| by_key(&elements, key).map(|e| e.rect[1]);
    let (openai_y, anthropic_y, google_y) = (
        featured_y("featured-provider-openai").expect("OpenAI shown up front"),
        featured_y("featured-provider-anthropic").expect("Anthropic shown up front"),
        featured_y("featured-provider-google").expect("Google shown up front"),
    );
    assert!(openai_y < anthropic_y && anthropic_y < google_y);
    assert!(
        by_key(&elements, "featured-provider-google-ai-ultra").is_none(),
        "google-ai-ultra merges into the Google row in the start guide"
    );
    assert!(
        has_label(&elements, "Other providers"),
        "other providers picker shown below featured providers"
    );
    click_key(&mut ui, "add-provider");
    let picker = ui.elements();
    assert!(by_key(&picker, "provider-option-openrouter").is_some());
    assert!(by_key(&picker, "provider-option-google-ai-ultra").is_none());
    click_key(&mut ui, "add-provider");

    // Clicking Sign in on the merged Google row starts google-ai-ultra OAuth and renders info links.
    let google_row = by_key(&ui.elements(), "featured-provider-google")
        .unwrap()
        .rect;
    let google_sign_in = ui
        .elements()
        .into_iter()
        .find(|e| {
            e.label.as_deref() == Some("Sign in")
                && e.rect[1] >= google_row[1] - 1.0
                && e.rect[1] + e.rect[3] <= google_row[1] + google_row[3] + 1.0
        })
        .expect("Google row offers Sign in via google-ai-ultra");
    click(&mut ui, &google_sign_in);
    ui.update(|s, _| {
        let sign_in = &mut s.setup.tour.as_mut().unwrap().settings.accounts.sign_in;
        sign_in.state.provider = Some("google-ai-ultra".into());
        sign_in.state.browser = Some("https://accounts.google.com/auth".into());
        sign_in.state.note = Some("Requests follow Google's Unpaid Services terms.".into());
        sign_in.state.note_links = vec![crate::data::SignInLink {
            url: "https://ai.google.dev/gemini-api/terms#unpaid-services".into(),
            label: Some("Unpaid Services terms".into()),
        }];
    });
    settle(&mut ui);
    let pending = ui.elements();
    assert!(has_text(&pending, "Google AI Ultra plan"));
    assert!(has_text(
        &pending,
        "Requests follow Google's Unpaid Services terms."
    ));
    assert!(has_label(&pending, "Unpaid Services terms"));
    click_label(&mut ui, "Cancel adding Google AI Ultra plan");

    click_label(&mut ui, "Continue");
    assert_eq!(
        ui.state.setup.tour.as_ref().map(|t| t.step),
        Some(TourStep::AgentTools)
    );
    let elements = ui.elements();
    assert!(has_text(&elements, "Enable agent tools"));
    assert!(has_text(&elements, "Tool routing"));
    assert!(has_text(&elements, "Background jobs"));
    assert!(has_text(&elements, "Second opinion"));

    click_label(&mut ui, "Start chatting");
    assert!(ui.state.setup.tour.is_none());
    assert_eq!(ui.state.prefs.borrow().onboarding_done, Some(true));
}

#[test]
fn about_settings_updates_pi_reports_bugs_and_opens_setup() {
    use crate::app::Update;
    use crate::data::{ToolStatus, ToolStatuses};
    use crate::setup::PiInfo;

    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings();
        s.show_settings_section(Section::About);
        s.setup.pi = PiState::Installed(PiInfo {
            version: "1.7.0".into(),
            location: "/Users/test/.pi/agent/bin/pi".into(),
        });
        s.settings_page_mut().unwrap().update = Update::Latest;
        s.setup.pi_update = Some(Update::Available("1.8.0".into()));
    });
    settle(&mut ui);
    let elements = ui.elements();
    let page = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("settings-about-page"))
        .unwrap();
    let in_page = |text: &str| {
        elements
            .iter()
            .any(|e| e.path.starts_with(&page.path) && e.text.as_deref() == Some(text))
    };
    assert!(in_page("Piron is up to date"));
    assert!(in_page("pi") && in_page("1.7.0"));
    assert!(has_label(&elements, "Version 1.8.0 is available"));
    assert!(!in_page("About"), "About omits the top section title");
    assert!(!in_page("Software update"));
    assert!(!in_page("A calm home for your coding agents."));
    assert!(!in_page("Help"));
    assert!(
        !elements.iter().any(|e| e.text.as_deref().is_some_and(|t| {
            t.contains("pi-web-access") || t.contains("browse") || t.contains("cua-driver")
        })),
        "disabled agent tools stay hidden on About"
    );

    let setup_link = elements
        .iter()
        .find(|e| e.text.as_deref() == Some("Setup guide"))
        .unwrap()
        .clone();
    let notes_link = elements
        .iter()
        .find(|e| e.text.as_deref() == Some("Release notes"))
        .unwrap()
        .clone();
    let report_link = elements
        .iter()
        .find(|e| e.text.as_deref() == Some("Report a bug"))
        .unwrap()
        .clone();
    assert!((setup_link.rect[1] - notes_link.rect[1]).abs() < 1.0);
    assert!((notes_link.rect[1] - report_link.rect[1]).abs() < 1.0);

    let update = elements
        .iter()
        .find(|e| e.label.as_deref() == Some("Update pi"))
        .unwrap()
        .clone();
    click(&mut ui, &update);
    assert!(matches!(
        ui.state.setup.pi_update,
        Some(Update::Installing(ref version)) if version == "1.8.0"
    ));

    click(&mut ui, &notes_link);
    assert_eq!(
        ui.take_url_requests(),
        [format!(
            "https://github.com/iyazerski/piron/releases/tag/v{}",
            crate::VERSION
        )]
    );

    click(&mut ui, &report_link);
    let urls = ui.take_url_requests();
    assert!(
        urls.first().is_some_and(|url| url.starts_with(&format!(
            "https://github.com/iyazerski/piron/issues/new?template=bug_report.yml&version={}&pi=1.7.0",
            crate::VERSION
        ))),
        "{urls:?}"
    );

    ui.update(|s, _| {
        let page = s.settings_page_mut().unwrap();
        let settings = page.settings.get_or_insert_with(test_settings);
        settings.browser_use = true;
        settings.computer_use = true;
        page.tools.status = Some(ToolStatuses {
            web: Some(ToolStatus::Ready),
            browser: Some(ToolStatus::Ready),
            computer: Some(ToolStatus::Ready),
            ..ToolStatuses::default()
        });
        page.tools.web_update.version = Some("0.48.0".into());
        page.tools.web_update.state = Some(Update::Available("0.49.0".into()));
        page.tools.browser_update.version = Some("0.3.0".into());
        page.tools.browser_update.state = Some(Update::Available("0.4.0".into()));
        page.tools.computer_update.version = Some("0.73.0".into());
        page.tools.computer_update.state = Some(Update::Latest);
    });
    settle(&mut ui);
    let updated = ui.elements();
    let has = |text: &str| has_text(&updated, text);
    assert!(has("pi-web-access") && has("0.48.0"));
    assert!(has_label(&updated, "Version 0.49.0 is available"));
    assert!(has("browse") && has("0.3.0"));
    assert!(has_label(&updated, "Version 0.4.0 is available"));
    if cfg!(target_os = "macos") {
        assert!(has("cua-driver") && has("0.73.0"));
    }
    let update_browse = updated
        .iter()
        .find(|e| e.label.as_deref() == Some("Update browse"))
        .unwrap()
        .clone();
    click(&mut ui, &update_browse);
    assert!(matches!(
        ui.state.settings_page().unwrap().tools.browser_update.state,
        Some(Update::Installing(ref version)) if version == "0.4.0"
    ));

    ui.update(|s, _| {
        s.setup.pi_update_finished(Ok(PiInfo {
            version: "not a version".into(),
            location: "/usr/local/bin/pi".into(),
        }));
    });
    settle(&mut ui);
    let failed = ui.elements();
    assert!(has_text(&failed, "not a version"));
    assert!(has_label(&failed, "Try again"));

    ui.update(|s, _| s.setup.pi = PiState::Missing);
    settle(&mut ui);
    let elements = ui.elements();
    assert!(has_label(&elements, "Install pi"));

    let open_setup = elements
        .iter()
        .find(|e| e.text.as_deref() == Some("Setup guide"))
        .unwrap()
        .clone();
    click(&mut ui, &open_setup);
    assert!(ui.state.setup.tour.is_some());
    assert!(ui.state.settings_page().is_none());
}

#[test]
fn chat_code_cards_wrap_independently_and_copy_without_changing_source() {
    let code = format!("print('{}')\n\n\tprint('héllo 世界')", "x".repeat(100));
    let source = format!("Before\n\n```python\n{code}\n```\n\nAfter\n\n```bash\necho done\n```");
    for (width, window) in [(420.0, Window::Quick), (1120.0, Window::Main)] {
        let mut prose_height = None;
        for role in [Role::User, Role::Assistant] {
            let (_rt, mut ui) = runtime(width, window);
            let mut chat = Existing::new("test".into(), None);
            chat.page = Some(vec![Message {
                id: "message".into(),
                role,
                created_at: 0,
                ended_at: 0,
                status: MessageStatus::Complete,
                parts: vec![Part::Text {
                    text: source.clone(),
                }],
            }]);
            ui.state.page = Page::Chat(Box::new(ChatPage::new(
                0,
                Target::Existing(chat),
                TextEdit::default(),
            )));
            settle(&mut ui);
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
            assert_eq!(
                clipboard.text().map(|text| text.to_string()),
                Some(code.clone())
            );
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
            let mut chat = Existing::new("test".into(), None);
            chat.page = Some(vec![Message {
                id: "message".into(),
                role,
                created_at: 0,
                ended_at: 0,
                status: MessageStatus::Complete,
                parts: vec![Part::Text {
                    text: source.into(),
                }],
            }]);
            ui.state.page = Page::Chat(Box::new(ChatPage::new(
                0,
                Target::Existing(chat),
                TextEdit::new(source),
            )));
            settle(&mut ui);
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

            let clipboard = rune::clipboard::memory();
            ui.use_clipboard(&clipboard);
            ui.update(|s, tx| {
                s.chat_mut().unwrap().composer.focused = false;
                tx.select_all_text("m-message");
            });
            settle(&mut ui);
            assert!(ui.selected_text().is_some());
            ui.key(rune::KeyEvent {
                key: rune::Key::Command('c'),
                mods: rune::Mods {
                    cmd: true,
                    ..Default::default()
                },
            });
            settle(&mut ui);
            let copied = clipboard.text().unwrap();
            assert!(copied.contains("$review"));
            assert!(!copied.contains("skill:"));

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
        page.skills.list = SkillList::Ready(vec![crate::data::Skill {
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
    page.skills.key = r#"{"chat":"test"}"#.into();
    page.skills.list = SkillList::Ready(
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
fn web_links_open_in_composer_and_sent_messages_without_rewriting() {
    let url = "https://example.com/a_(b)?one=1&two=2";
    let source = format!("See ({url}). Or run `curl https://example.org`.");
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    let mut chat = Existing::new("test".into(), None);
    chat.page = Some(vec![Message {
        id: "message".into(),
        role: Role::User,
        created_at: 0,
        ended_at: 0,
        status: MessageStatus::Complete,
        parts: vec![Part::Text {
            text: source.clone(),
        }],
    }]);
    ui.state.page = Page::Chat(Box::new(ChatPage::new(
        0,
        Target::Existing(chat),
        TextEdit::default(),
    )));
    settle(&mut ui);

    let (x, y) = ui.find(url).expect("the sent URL is linked in place");
    ui.pointer_down(x, y);
    ui.pointer_up(x, y);
    settle(&mut ui);
    assert_eq!(ui.take_url_requests(), [url]);
    assert!(
        ui.find("https://example.org").is_none(),
        "code stays literal"
    );
    let chat = ui.state.chat().unwrap().existing().unwrap();
    assert_eq!(chat.messages().next().unwrap().text(), source);

    let composer = ui
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("composer"))
        .unwrap();
    click(&mut ui, &composer);
    ui.paste(url);
    settle(&mut ui);
    let open = ui
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Open link"))
        .expect("a pasted URL can be opened from the composer");
    click(&mut ui, &open);
    assert_eq!(ui.take_url_requests(), [url]);
    assert_eq!(ui.state.chat().unwrap().composer.text, url);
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
fn sent_messages_start_at_the_top_then_follow_the_reply_unless_scrolled_up() {
    for (width, window) in [(420.0, Window::Quick), (1120.0, Window::Main)] {
        let (_rt, mut ui) = runtime(width, window);
        ui.state.engine_up = true;
        let mut chat = Existing::new("test".into(), None);
        chat.page = Some(vec![Message {
            id: "earlier".into(),
            role: Role::Assistant,
            created_at: 0,
            ended_at: 0,
            status: MessageStatus::Complete,
            parts: vec![Part::Text {
                text: "Earlier reply.\n\n".repeat(40),
            }],
        }]);
        ui.state.page = Page::Chat(Box::new(ChatPage::new(
            0,
            Target::Existing(chat),
            TextEdit::new("Next question"),
        )));
        settle(&mut ui);
        ui.update(|s, tx| s.send(tx));
        settle(&mut ui);
        let elements = ui.elements();
        let viewport = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("transcript"))
            .unwrap();
        let question = elements
            .iter()
            .find(|e| e.text.as_deref() == Some("Next question"))
            .unwrap();
        let top = question.rect[1];
        assert!(
            (top - viewport.rect[1] - 18.0).abs() < 1.0,
            "width={width}, top={top}, viewport={:?}",
            viewport.rect
        );
        let at = ui.state.chat().unwrap().existing().unwrap().pending[0].at;
        let reply = |ui: &mut Runtime<State>, lines: usize| {
            ui.update(|s, tx| s.frame(0, serde_json::json!({
                "chat": {"id":"test", "status":"working", "cwd":"/tmp", "createdAt":"2026-01-01T00:00:00Z"},
                "ids":["earlier", "sent", "reply"],
                "messages":[
                    {"id":"sent", "role":"user", "createdAt":at + 100, "endedAt":at + 100, "status":"complete", "parts":[{"kind":"text", "text":"Next question"}]},
                    {"id":"reply", "role":"assistant", "createdAt":at + 101, "endedAt":at + 101, "status":"streaming", "parts":[{"kind":"text", "text":"Reply line.\n\n".repeat(lines)}]}
                ],
                "queued":[], "turnChanges":[], "olderRemaining":0
            }), tx));
            settle(ui);
            ui.elements()
                .into_iter()
                .find(|e| e.text.as_deref() == Some("Next question"))
                .unwrap()
                .rect[1]
        };
        for lines in [1, 6] {
            let question = reply(&mut ui, lines);
            assert!(
                (question - top).abs() < 1.0,
                "a reply that fits holds the prompt: width={width}, lines={lines}, question={question}"
            );
        }
        assert!(reply(&mut ui, 40) < top - 100.0, "width={width}");
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(true),
            "width={width}"
        );
        let [x, y, w, h] = viewport.rect;
        ui.wheel(x + w / 2.0, y + h / 2.0, 300.0);
        settle(&mut ui);
        let read = reply(&mut ui, 40);
        assert!(
            (reply(&mut ui, 60) - read).abs() < 1.0,
            "growth doesn't move a chat scrolled up: width={width}"
        );
        let elements = ui.elements();
        let jump = elements
            .iter()
            .find(|e| e.label.as_deref() == Some("Scroll to bottom"))
            .unwrap();
        click(&mut ui, jump);
        reply(&mut ui, 80);
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(true),
            "width={width}"
        );
        ui.update(|s, tx| {
            s.chat_mut().unwrap().composer = TextEdit::new("Another question");
            s.send(tx);
        });
        settle(&mut ui);
        let elements = ui.elements();
        let question = elements
            .iter()
            .find(|e| e.text.as_deref() == Some("Another question"))
            .unwrap();
        assert!(
            (question.rect[1] - top).abs() < 1.0,
            "the next send must reset the anchor"
        );
    }
}

#[test]
fn release_and_updated_notices_fit_one_line_and_dismiss() {
    let center_y = |e: &ElementInfo| e.rect[1] + e.rect[3] / 2.0;
    let (_rt, mut ui) = runtime(420.0, Window::Quick);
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
        .find(|e| e.label.as_deref() == Some("Update"))
        .unwrap();
    let close = elements
        .iter()
        .find(|e| e.label.as_deref() == Some("Close"))
        .unwrap();
    assert!(
        (center_y(update) - center_y(close)).abs() < 1.0
            && (center_y(update) - center_y(release)).abs() < 1.0,
        "title, update button and close button share one line: release={:?} update={:?} close={:?}",
        release.rect,
        update.rect,
        close.rect
    );
    click(&mut ui, close);
    assert!(ui.state.release_notice.is_none());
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
        .find(|e| e.label.as_deref() == Some("Release notes"))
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
fn reopening_the_same_queued_message_keeps_edits_and_cancel_restores_the_draft() {
    let (_rt, mut ui) = single_message_ui(Role::User, "First");
    ui.update(|s, tx| {
        s.composer_field().insert("Draft");
        let chat = s.chat_mut().unwrap().existing_mut().unwrap();
        chat.queued.push(crate::data::Queued {
            id: "next".into(),
            text: "Next".into(),
            images: 0,
            error: None,
        });
        s.edit_queued("next", tx);
        s.composer_field().insert(" question");
        s.edit_queued("next", tx);
        assert_eq!(s.composer_field().text, "Next question");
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
fn sent_prompts_rise_into_place_and_keep_their_bubble_once_written() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.state.engine_up = true;
    let mut chat = Existing::new("test".into(), None);
    chat.page = Some(vec![Message {
        id: "earlier".into(),
        role: Role::Assistant,
        created_at: 0,
        ended_at: 0,
        status: MessageStatus::Complete,
        parts: vec![Part::Text {
            text: "Earlier reply.\n\n".repeat(40),
        }],
    }]);
    ui.state.page = Page::Chat(Box::new(ChatPage::new(
        0,
        Target::Existing(chat),
        TextEdit::new("Next question"),
    )));
    settle(&mut ui);
    ui.update(|s, tx| s.send(tx));
    let prompt = |ui: &Runtime<State>| {
        ui.elements()
            .into_iter()
            .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("prompt-")))
            .map(|e| (e.rect[1], e.opacity))
            .unwrap()
    };
    let mut path = Vec::new();
    for _ in 0..6 {
        ui.frame(1.0 / 120.0);
        path.push(prompt(&ui));
    }
    let at = ui.state.chat().unwrap().existing().unwrap().pending[0].at;
    ui.update(|s, tx| s.frame(0, serde_json::json!({
        "chat": {"id":"test", "status":"working", "cwd":"/tmp", "createdAt":"2026-01-01T00:00:00Z"},
        "ids":["earlier", "sent"],
        "messages":[
            {"id":"sent", "role":"user", "createdAt":at + 100, "endedAt":at + 100, "status":"complete", "parts":[{"kind":"text", "text":"Next question"}]}
        ],
        "queued":[], "turnChanges":[], "olderRemaining":0
    }), tx));
    for _ in 0..30 {
        ui.frame(1.0 / 120.0);
        path.push(prompt(&ui));
    }
    settle(&mut ui);
    let (top, opacity) = prompt(&ui);
    assert_eq!(opacity, 1.0);
    assert!(
        path.windows(2)
            .all(|w| w[1].0 <= w[0].0 && w[1].1 >= w[0].1),
        "it scrolls up smoothly without jumping back, pi's copy included: {path:?}"
    );
    assert!(
        path[0].0 > top + 200.0 && path[6].0 > top + 100.0,
        "sending scrolls smoothly from the bottom instead of jumping straight to the top: top={top}, path={:?}",
        &path[..8]
    );
    assert!(
        path[35].0 < top + 40.0,
        "the scroll glide finishes promptly, not slowly: top={top}, at_300ms={}",
        path[35].0
    );

    ui.update(|s, tx| {
        s.chat_mut().unwrap().composer = TextEdit::new("Follow-up question");
        s.send(tx);
    });
    let mut second = Vec::new();
    for _ in 0..12 {
        ui.frame(1.0 / 120.0);
        second.push(prompt(&ui).0);
    }
    settle(&mut ui);
    let second_top = prompt(&ui).0;
    assert!(
        second.windows(2).all(|w| w[1] <= w[0]),
        "second send glides up smoothly without jumping back: {second:?}"
    );
    assert!(
        second[0] > second_top + 40.0 && second[11] < second[0] - 20.0,
        "second send visibly scrolls up: top={second_top}, path={second:?}"
    );
}

#[test]
fn reasoning_rows_expand_and_collapse_smoothly_without_jumping_the_icon() {
    let thought_text = (1..=10)
        .map(|i| format!("Reasoning line {i} explaining the step in detail."))
        .collect::<Vec<_>>()
        .join("\n");
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.state.engine_up = true;
    let mut chat = Existing::new("test".into(), None);
    chat.open_groups.insert("reply#worked".into(), true);
    chat.open_groups.insert("reply#0".into(), true);
    chat.open_groups.insert("solo#worked".into(), true);
    chat.page = Some(vec![
        Message {
            id: "earlier".into(),
            role: Role::Assistant,
            created_at: 0,
            ended_at: 0,
            status: MessageStatus::Complete,
            parts: vec![Part::Text {
                text: "Earlier context.\n\n".repeat(30),
            }],
        },
        Message {
            id: "reply".into(),
            role: Role::Assistant,
            created_at: 1,
            ended_at: 2,
            status: MessageStatus::Complete,
            parts: vec![
                Part::Tool {
                    id: "t1".into(),
                    name: "read".into(),
                    subject: Some("a.rs".into()),
                    state: ToolState::Done,
                    calls: Vec::new(),
                },
                Part::Thinking {
                    text: thought_text.clone(),
                },
                Part::Tool {
                    id: "t2".into(),
                    name: "edit".into(),
                    subject: Some("b.rs".into()),
                    state: ToolState::Done,
                    calls: Vec::new(),
                },
                Part::Text {
                    text: "Done updating the files.".into(),
                },
            ],
        },
        Message {
            id: "solo".into(),
            role: Role::Assistant,
            created_at: 3,
            ended_at: 4,
            status: MessageStatus::Complete,
            parts: vec![
                Part::Thinking { text: thought_text },
                Part::Text {
                    text: "Standalone answer.".into(),
                },
            ],
        },
    ]);
    ui.state.page = Page::Chat(Box::new(ChatPage::new(
        0,
        Target::Existing(chat),
        TextEdit::default(),
    )));
    settle(&mut ui);

    let find_key = |ui: &Runtime<State>, key: &str| {
        ui.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element {key}"))
    };
    let thought = find_key(&ui, "thought-reply#0:1");
    let closed_h = thought.rect[3];
    let head_y = thought.rect[1];
    let head = ui
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&thought.path) && e.key.as_deref() == Some("head"))
        .unwrap();
    let head_path = format!("{}/head", thought.path);
    let head_sizes: Vec<(String, f32, f32)> = ui
        .elements()
        .into_iter()
        .filter(|e| e.path.starts_with(&head_path))
        .map(|e| (e.path, e.rect[2], e.rect[3]))
        .collect();
    assert!(
        head_sizes
            .iter()
            .any(|(_, w, h)| (*w - 14.0).abs() < 0.5 && (*h - 14.0).abs() < 0.5),
        "thought icon present in head: {head_sizes:?}"
    );
    let click_at = |ui: &mut Runtime<State>, rect: [f32; 4]| {
        let (x, y) = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
    };
    let sample = |ui: &mut Runtime<State>,
                  key: &str,
                  expected_head: Option<&[(String, f32, f32)]>| {
        let mut frames = Vec::new();
        for _ in 0..36 {
            ui.frame(1.0 / 120.0);
            let els = ui.elements();
            let row = els.iter().find(|e| e.key.as_deref() == Some(key)).unwrap();
            let body_opacity = els
                .iter()
                .find(|e| e.path.starts_with(&row.path) && e.key.as_deref() == Some("body"))
                .map(|e| e.opacity);
            if let Some(expected) = expected_head {
                for (path, w, h) in expected {
                    let el = els
                        .iter()
                        .find(|e| e.path == *path && !e.exiting)
                        .unwrap_or_else(|| panic!("missing head element {path}"));
                    assert!(
                        (el.rect[2] - *w).abs() < 0.5 && (el.rect[3] - *h).abs() < 0.5,
                        "head element {path} resized unexpectedly: expected ({w}, {h}), got {:?}",
                        el.rect
                    );
                }
            }
            frames.push((row.rect[1], row.rect[3], body_opacity));
        }
        frames
    };

    click_at(&mut ui, head.rect);
    let expand = sample(&mut ui, "thought-reply#0:1", Some(&head_sizes));
    settle(&mut ui);
    let open_h = find_key(&ui, "thought-reply#0:1").rect[3];
    assert!(
        open_h > closed_h + 100.0,
        "thought expanded: {closed_h} -> {open_h}"
    );
    assert!(
        expand[0].1 < closed_h + (open_h - closed_h) * 0.25,
        "expand animates smoothly instead of jumping open: closed={closed_h}, open={open_h}, frames={:?}",
        &expand[..5]
    );
    assert!(
        expand.windows(2).all(|w| w[1].1 >= w[0].1 - 0.1),
        "expand height increases monotonically: {expand:?}"
    );
    assert!(
        expand[35].1 > closed_h + (open_h - closed_h) * 0.85,
        "expand completes promptly: closed={closed_h}, open={open_h}, at_300ms={}",
        expand[35].1
    );
    assert!(
        expand.iter().all(|f| (f.0 - head_y).abs() < 1.5),
        "header stays under the cursor while expanding: head_y={head_y}, frames={expand:?}"
    );

    let head = ui
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&thought.path) && e.key.as_deref() == Some("head"))
        .unwrap();
    click_at(&mut ui, head.rect);
    let collapse = sample(&mut ui, "thought-reply#0:1", Some(&head_sizes));
    settle(&mut ui);
    assert!(
        (find_key(&ui, "thought-reply#0:1").rect[3] - closed_h).abs() < 0.5,
        "thought returned to closed height"
    );
    assert!(
        collapse[0].1 > open_h - (open_h - closed_h) * 0.25,
        "collapse animates smoothly instead of jumping shut: closed={closed_h}, open={open_h}, frames={:?}",
        &collapse[..5]
    );
    assert!(
        collapse.windows(2).all(|w| w[1].1 <= w[0].1 + 0.1),
        "collapse height decreases monotonically: {collapse:?}"
    );
    for (i, (e, c)) in expand.iter().zip(&collapse).enumerate() {
        let mirror_h = closed_h + open_h - e.1;
        assert!(
            (c.1 - mirror_h).abs() < 2.0,
            "frame {i}: collapse height {} should mirror expand {} (expected {mirror_h})",
            c.1,
            e.1
        );
        if let (Some(eo), Some(co)) = (e.2, c.2) {
            assert!(
                (eo + co - 1.0).abs() < 0.06,
                "frame {i}: collapse opacity {co} should mirror expand opacity {eo}"
            );
        }
    }

    let solo = find_key(&ui, "thinking-solo#0");
    let solo_closed = solo.rect[3];
    let solo_head = ui
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&solo.path) && e.key.as_deref() == Some("head"))
        .unwrap();
    click_at(&mut ui, solo_head.rect);
    let solo_expand = sample(&mut ui, "thinking-solo#0", None);
    settle(&mut ui);
    let solo_open = find_key(&ui, "thinking-solo#0").rect[3];
    assert!(solo_open > solo_closed + 100.0);
    let solo_head = ui
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&solo.path) && e.key.as_deref() == Some("head"))
        .unwrap();
    click_at(&mut ui, solo_head.rect);
    let solo_collapse = sample(&mut ui, "thinking-solo#0", None);
    settle(&mut ui);
    assert!((find_key(&ui, "thinking-solo#0").rect[3] - solo_closed).abs() < 0.5);
    for (i, (e, c)) in solo_expand.iter().zip(&solo_collapse).enumerate() {
        let mirror_h = solo_closed + solo_open - e.1;
        assert!(
            (c.1 - mirror_h).abs() < 2.0,
            "solo frame {i}: collapse height {} should mirror expand {} (expected {mirror_h})",
            c.1,
            e.1
        );
    }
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
            |s| s.show_settings_section(Section::Providers),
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
fn phone_settings_stop_showing_progress_when_loading_fails() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings();
        s.show_settings_section(Section::Phone);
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
fn adding_a_provider_shows_its_card_with_the_ways_to_sign_in() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings();
        s.show_settings_section(Section::Providers);
        let page = s.settings_page_mut().unwrap();
        page.settings = Some(test_settings());
        page.accounts.list = Some(Ok(vec![crate::data::Account {
            provider: "google".into(),
            name: "Google".into(),
            oauth: true,
            api_key: true,
            source: None,
            label: None,
        }]));
    });
    settle(&mut ui);
    assert!(has_text(
        &ui.elements(),
        "No providers yet. Add one to start chatting."
    ));
    click_key(&mut ui, "add-provider");
    click_key(&mut ui, "provider-option-google");
    let elements = ui.elements();
    assert!(by_key(&elements, "provider-pending").is_some());
    assert!(
        by_key(&elements, "add-provider").is_none(),
        "one provider is added at a time"
    );
    for way in ["Sign in", "Use API key"] {
        assert!(has_label(&elements, way));
    }
    click_label(&mut ui, "Cancel adding Google");
    let elements = ui.elements();
    assert!(by_key(&elements, "provider-pending").is_none());
    assert!(by_key(&elements, "add-provider").is_some());
}

#[test]
fn cancelled_sign_in_errors_do_not_interrupt_a_retry() {
    use super::settings::SignInTarget::Accounts;

    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, tx| {
        s.open_settings_section(Section::Providers);
        s.choose_provider("google");
        s.start_sign_in(false);
        let cancelled = s.sign_in_starts;
        s.close_sign_in();
        s.start_sign_in(true);

        s.started_sign_in_flow(Accounts, cancelled, Err("cancelled".into()), tx);
        assert!(s.toast.is_none());
        assert!(s.settings_page().unwrap().accounts.sign_in.is_running());

        s.started_sign_in_flow(Accounts, s.sign_in_starts, Err("failed".into()), tx);
        assert_eq!(s.toast.as_ref().unwrap().body, "failed");
        assert!(!s.settings_page().unwrap().accounts.sign_in.is_running());
    });
}

#[test]
fn provider_and_resource_settings_group_items_and_scroll_long_model_lists() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings();
        s.show_settings_section(Section::Providers);
        let account = |provider: &str, name: &str, source: &str| crate::data::Account {
            provider: provider.into(),
            name: name.into(),
            oauth: true,
            api_key: true,
            source: Some(source.into()),
            label: (source == "env").then(|| "OPENAI_API_KEY".into()),
        };
        s.settings_page_mut().unwrap().accounts.list = Some(Ok(vec![
            account("anthropic", "Anthropic", "stored"),
            account("openai", "OpenAI", "env"),
        ]));
        s.catalog = Catalog::Ready(
            serde_json::from_value(serde_json::json!({
                "models": [
                    {"id": "anthropic/claude-1", "label": "Claude 1", "reasoningLevels": ["low", "medium", "high"]},
                    {"id": "anthropic/claude-2", "label": "Claude 2", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-3", "label": "Claude 3", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-4", "label": "Claude 4", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-5", "label": "Claude 5", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-6", "label": "Claude 6", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-7", "label": "Claude 7", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-8", "label": "Claude 8", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-9", "label": "Claude 9", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-10", "label": "Claude 10", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-11", "label": "Claude 11", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-12", "label": "Claude 12", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-13", "label": "Claude 13", "reasoningLevels": ["medium"]},
                    {"id": "anthropic/claude-14", "label": "Claude 14", "reasoningLevels": ["medium"]},
                    {"id": "openai/gpt-1", "label": "GPT 1", "reasoningLevels": ["medium"]},
                    {"id": "openai/gpt-2", "label": "GPT 2", "reasoningLevels": ["medium"]}
                ],
                "default": "anthropic/claude-1",
                "defaultReasoning": "medium"
            }))
            .unwrap(),
        );
        s.settings_page_mut().unwrap().settings = Some(crate::data::Settings {
            sidecar_model: Some("openai-codex/gone".into()),
            ..test_settings()
        });
    });
    settle(&mut ui);

    ui.update(|s, _| s.show_settings_section(Section::General));
    settle(&mut ui);
    let general = ui.elements();
    assert!(
        general
            .iter()
            .any(|e| e.text.as_deref() == Some("openai-codex/gone (unavailable)")),
        "a saved background model pi no longer offers stays visible in General"
    );
    assert!(
        !general.iter().any(|e| e.label.as_deref() == Some("Quit")),
        "General no longer shows Quit Piron"
    );

    ui.update(|s, _| s.show_settings_section(Section::Providers));
    settle(&mut ui);
    let elements = ui.elements();
    let anthropic_card = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("provider-anthropic"))
        .expect("anthropic account and models share a card");
    let openai_card = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("provider-openai"))
        .expect("openai account and models share a card");
    let add = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("add-provider"))
        .unwrap();
    assert!(
        add.rect[1] < anthropic_card.rect[1],
        "the add button tops the list, so long cards don't hide it"
    );
    assert!(elements.iter().any(|e| {
        e.path.starts_with(&anthropic_card.path) && e.text.as_deref() == Some("Sign out")
    }));
    assert!(
        elements.iter().any(|e| {
            e.path.starts_with(&openai_card.path)
                && e.text.as_deref() == Some("From OPENAI_API_KEY")
        }),
        "credentials from outside pi's sign-ins say where they come from"
    );
    let anthropic_scroll = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("chat-models-scroll-anthropic"))
        .expect("provider with more than 10 models gets a scrollable grid");
    let anthropic_bar = elements
        .iter()
        .find(|e| {
            e.path
                .ends_with("/chat-models-scroll-anthropic-scroll-area/scroll-bar")
        })
        .expect("scrollable provider list has a scrollbar track");
    assert_eq!(anthropic_bar.opacity, 1.0);
    let anthropic_thumb = elements
        .iter()
        .find(|e| {
            e.path
                .ends_with("/chat-models-scroll-anthropic-scroll-area/scroll-bar/thumb-slot/thumb")
        })
        .expect("scrollable provider list has a visible scrollbar thumb");
    assert!(
        anthropic_thumb.rect[2] > 0.0 && anthropic_thumb.rect[3] >= 24.0,
        "scrollbar thumb is sized visibly at rest: {:?}",
        anthropic_thumb.rect
    );
    assert!(
        elements
            .iter()
            .all(|e| e.key.as_deref() != Some("chat-models-scroll-openai")),
        "provider with 10 or fewer models does not get a nested scroll list"
    );
    assert!(
        elements
            .iter()
            .all(|e| e.key.as_deref() != Some("chat-models-scroll-openai-scroll-area")),
        "short provider list has no scrollbar"
    );
    assert!(
        anthropic_scroll.rect[3] < 6.0 * 34.0,
        "provider scroll grid shows five and a half rows: {:?}",
        anthropic_scroll.rect
    );
    assert!(elements.iter().any(|e| {
        e.path.starts_with(&anthropic_card.path) && e.text.as_deref() == Some("14 of 14")
    }));
    assert!(
        elements.iter().any(|e| {
            e.path.starts_with(&openai_card.path) && e.text.as_deref() == Some("2 of 2")
        })
    );

    let page_scroll = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("settings-providers-page"))
        .unwrap();
    // At the page's edge, so the wheel can't land in a model list.
    let [px, py, _, ph] = page_scroll.rect;
    ui.wheel(px + 8.0, py + ph / 2.0, -400.0);
    settle(&mut ui);
    let elements = ui.elements();
    let anthropic_scroll = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("chat-models-scroll-anthropic"))
        .unwrap();
    let thumb_before = elements
        .iter()
        .find(|e| {
            e.path
                .ends_with("/chat-models-scroll-anthropic-scroll-area/scroll-bar/thumb-slot/thumb")
        })
        .unwrap()
        .rect[1];
    let last_before = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("anthropic/claude-14"))
        .unwrap()
        .rect[1];
    let [sx, sy, sw, sh] = anthropic_scroll.rect;
    ui.wheel(sx + sw / 2.0, sy + sh / 2.0, -200.0);
    settle(&mut ui);
    let after = ui.elements();
    let last_after = after
        .iter()
        .find(|e| e.key.as_deref() == Some("anthropic/claude-14"))
        .unwrap()
        .rect[1];
    let thumb_after = after
        .iter()
        .find(|e| {
            e.path
                .ends_with("/chat-models-scroll-anthropic-scroll-area/scroll-bar/thumb-slot/thumb")
        })
        .unwrap()
        .rect[1];
    assert!(
        last_after < last_before - 10.0,
        "scrolling inside the provider list moves later models into view: {last_before} -> {last_after}"
    );
    assert!(
        thumb_after > thumb_before + 5.0,
        "scrolling moves the visible scrollbar thumb down: {thumb_before} -> {thumb_after}"
    );

    ui.update(|s, _| {
        s.show_settings_section(Section::AgentTools);
        s.settings_page_mut().unwrap().tools.status = Some(crate::data::ToolStatuses {
            web: Some(crate::data::ToolStatus::Missing),
            browser: Some(crate::data::ToolStatus::Missing),
            computer: Some(crate::data::ToolStatus::Missing),
            ..crate::data::ToolStatuses::default()
        });
    });
    settle(&mut ui);
    let web_switch = ui
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Web access"))
        .expect("Web access toggle shown in Agent tools");
    click(&mut ui, &web_switch);
    assert!(
        ui.elements().iter().any(|e| e
            .text
            .as_deref()
            .is_some_and(|t| t.contains("Install pi-web-access from npm?"))),
        "toggling missing Web access asks for install confirmation"
    );
    let cancel = ui
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Cancel"))
        .unwrap();
    click(&mut ui, &cancel);
    assert!(ui.state.settings_page().unwrap().tools.confirm.is_none());
    assert!(
        ui.elements()
            .iter()
            .all(|e| e.key.as_deref() != Some("gui-model-trigger")),
        "tools that are off hide their model pickers"
    );
    ui.update(|s, _| {
        s.change_settings(|v| v.browser_use = true);
    });
    settle(&mut ui);
    let elements = ui.elements();
    assert!(
        elements
            .iter()
            .any(|e| e.key.as_deref() == Some("gui-model-trigger"))
    );

    ui.update(|s, _| {
        s.settings_page_mut().unwrap().tools.status = Some(crate::data::ToolStatuses {
            web: Some(crate::data::ToolStatus::Ready),
            browser: Some(crate::data::ToolStatus::Ready),
            computer: None,
            errors: crate::data::ToolErrors {
                computer: Some("cua-driver crashed".to_owned()),
                ..crate::data::ToolErrors::default()
            },
        });
    });
    settle(&mut ui);
    let partial = ui.elements();
    if cfg!(target_os = "macos") {
        assert!(
            partial.iter().any(|e| e
                .text
                .as_deref()
                .is_some_and(|t| t.contains("Couldn't check computer use: cua-driver crashed"))),
            "failing computer-use check reports its own error inline"
        );
    }
    let web_on = partial
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Web access"))
        .expect("Web access toggle shown");
    click(&mut ui, &web_on);
    assert_eq!(
        ui.state.settings_page().unwrap().tools.running,
        Some(crate::data::AgentTool::Web),
        "a failing computer-use probe leaves Web access interactive and ready"
    );
    ui.update(|s, _| s.settings_page_mut().unwrap().tools.running = None);

    ui.update(|s, _| {
        s.show_settings_section(Section::Resources);
        s.settings_page_mut().unwrap().resources = Some(Ok(vec![
            crate::data::Resource {
                kind: crate::data::ResourceKind::Skills,
                name: "review".into(),
                path: "/builtin/review/SKILL.md".into(),
                group: "Built-in".into(),
                package: false,
                enabled: true,
            },
            crate::data::Resource {
                kind: crate::data::ResourceKind::Skills,
                name: "commit".into(),
                path: "/builtin/commit/SKILL.md".into(),
                group: "Built-in".into(),
                package: false,
                enabled: false,
            },
            crate::data::Resource {
                kind: crate::data::ResourceKind::Skills,
                name: "deploy".into(),
                path: "/home/.agents/skills/deploy/SKILL.md".into(),
                group: "~/.agents/skills".into(),
                package: false,
                enabled: true,
            },
            crate::data::Resource {
                kind: crate::data::ResourceKind::Extensions,
                name: "browse".into(),
                path: "/builtin/browse.ts".into(),
                group: "Built-in".into(),
                package: false,
                enabled: true,
            },
        ]));
    });
    settle(&mut ui);
    let elements = ui.elements();
    let builtin_skills = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("resource-skills-Built-in"))
        .expect("Built-in skills grouped into their own card");
    let local_skills = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("resource-skills-~/.agents/skills"))
        .expect("local skills grouped into their own card");
    assert!(elements.iter().any(|e| {
        e.path.starts_with(&builtin_skills.path) && e.text.as_deref() == Some("1 of 2")
    }));
    assert!(elements.iter().any(|e| {
        e.path.starts_with(&local_skills.path) && e.text.as_deref() == Some("deploy")
    }));
    let review = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("/builtin/review/SKILL.md"))
        .expect("review toggle item");
    let commit = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("/builtin/commit/SKILL.md"))
        .expect("commit toggle item");
    assert!(
        (review.rect[1] - commit.rect[1]).abs() < 1.0 && commit.rect[0] > review.rect[0],
        "skills lay out in two columns: review={:?} commit={:?}",
        review.rect,
        commit.rect
    );
    assert!(
        elements
            .iter()
            .any(|e| e.key.as_deref() == Some("resource-extensions-Built-in"))
    );
}

#[test]
fn mcp_settings_shows_tool_counts_toggles_and_auth_controls() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings();
        s.show_settings_section(Section::Mcp);
        let page = s.settings_page_mut().unwrap();
        page.mcp.op = super::settings::McpOp::Idle;
        page.mcp.list = Some(Ok(crate::data::McpList {
            servers: vec![
                crate::data::McpServer {
                    name: "local".into(),
                    enabled: true,
                    state: crate::data::McpState::Connected,
                    transport: "lspyx mcp serve".into(),
                    tools: vec!["explore".into(), "diagnostics".into(), "rename".into()],
                    oauth: false,
                    has_stored_auth: false,
                    auth_provider: None,
                    error: None,
                },
                crate::data::McpServer {
                    name: "sentry".into(),
                    enabled: true,
                    state: crate::data::McpState::Connected,
                    transport: "https://mcp.sentry.dev/mcp".into(),
                    tools: vec!["search_issues".into()],
                    oauth: true,
                    has_stored_auth: true,
                    auth_provider: None,
                    error: None,
                },
                crate::data::McpServer {
                    name: "linear".into(),
                    enabled: true,
                    state: crate::data::McpState::NeedsAuth,
                    transport: "https://mcp.linear.app/mcp".into(),
                    tools: Vec::new(),
                    oauth: true,
                    has_stored_auth: false,
                    auth_provider: None,
                    error: None,
                },
                crate::data::McpServer {
                    name: "paused".into(),
                    enabled: false,
                    state: crate::data::McpState::Disabled,
                    transport: "npx paused-mcp".into(),
                    tools: Vec::new(),
                    oauth: false,
                    has_stored_auth: false,
                    auth_provider: None,
                    error: None,
                },
            ],
            errors: Vec::new(),
        }));
    });
    settle(&mut ui);

    let elements = ui.elements();
    let texts: Vec<&str> = elements.iter().filter_map(|e| e.text.as_deref()).collect();
    assert!(!texts.contains(&"3 of 4 enabled"), "{texts:?}");
    assert!(!texts.contains(&"Refresh"), "{texts:?}");
    assert!(
        elements
            .iter()
            .any(|e| e.key.as_deref() == Some("refresh-mcp-servers")),
        "expected refresh icon button in MCP page header"
    );
    assert!(
        elements
            .iter()
            .any(|e| e.key.as_deref() == Some("add-mcp-server")),
        "expected Add server button in Configured servers header"
    );
    assert!(texts.contains(&"3 tools"), "{texts:?}");
    assert!(texts.contains(&"1 tool"), "{texts:?}");
    assert!(texts.contains(&"Needs sign-in"), "{texts:?}");
    assert!(texts.contains(&"Disabled"), "{texts:?}");

    let sentry = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("mcp-sentry"))
        .expect("sentry row");
    assert!(
        elements
            .iter()
            .any(|e| { e.path.starts_with(&sentry.path) && e.label.as_deref() == Some("Re-auth") })
    );
    assert!(
        elements.iter().any(|e| {
            e.path.starts_with(&sentry.path) && e.label.as_deref() == Some("Sign out")
        })
    );

    let linear = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("mcp-linear"))
        .expect("linear row");
    assert!(
        elements
            .iter()
            .any(|e| { e.path.starts_with(&linear.path) && e.label.as_deref() == Some("Sign in") })
    );

    let local = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("mcp-local"))
        .expect("local row");
    assert!(!elements.iter().any(|e| {
        e.path.starts_with(&local.path)
            && matches!(e.label.as_deref(), Some("Sign in" | "Re-auth" | "Sign out"))
    }));

    ui.update(|s, _| {
        let mcp = &mut s.settings_page_mut().unwrap().mcp;
        mcp.sign_in.state = crate::data::SignIn {
            attempt: 1,
            revision: 1,
            provider: Some("linear".into()),
            browser: Some("https://auth.linear.app/authorize".into()),
            prompt: Some(crate::data::SignInPrompt {
                id: "p1".into(),
                kind: crate::data::PromptKind::ManualCode,
                message: "Paste the redirect URL from your browser".into(),
                placeholder: Some("http://127.0.0.1:.../callback?code=...".into()),
                options: Vec::new(),
            }),
            ..crate::data::SignIn::default()
        };
    });
    settle(&mut ui);
    let paste = ui
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Paste URL"))
        .expect("Paste URL button");
    click(&mut ui, &paste);
    let after_paste = ui.elements();
    assert!(after_paste.iter().any(|e| {
        e.label
            .as_deref()
            .is_some_and(|l| l.contains("Paste the redirect URL"))
    }));

    ui.update(|s, _| {
        s.settings_page_mut().unwrap().mcp.sign_in = Default::default();
        s.load_mcp_servers();
        s.toggle_mcp_server("local");
        let page = s.settings_page().unwrap();
        assert!(page.mcp.op.is_loading());
        let local = page
            .mcp
            .list
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap()
            .servers
            .iter()
            .find(|s| s.name == "local")
            .unwrap();
        assert!(local.enabled, "toggle during loading must be ignored");
    });

    ui.update(|s, tx| {
        s.settings_page_mut().unwrap().mcp.op = super::settings::McpOp::Idle;
        s.start_mcp_sign_in("linear", false);
        let start = s.sign_in_starts;
        s.started_sign_in_flow(
            super::settings::SignInTarget::Mcp,
            start,
            Ok(crate::data::SignIn {
                attempt: 1,
                revision: 1,
                provider: Some("linear".into()),
                ..Default::default()
            }),
            tx,
        );
        s.show_sign_in_flow(
            super::settings::SignInTarget::Mcp,
            crate::data::SignIn {
                attempt: 1,
                revision: 3,
                provider: Some("linear".into()),
                result: Some(crate::data::SignInResult {
                    signed_in: false,
                    error: Some("Signed in, but failed to reconnect".into()),
                }),
                ..Default::default()
            },
            tx,
        );
        s.show_sign_in_flow(
            super::settings::SignInTarget::Mcp,
            crate::data::SignIn {
                attempt: 1,
                revision: 2,
                provider: Some("linear".into()),
                prompt: Some(crate::data::SignInPrompt {
                    id: "p1".into(),
                    kind: crate::data::PromptKind::ManualCode,
                    message: "Paste redirect URL".into(),
                    placeholder: None,
                    options: Vec::new(),
                }),
                ..Default::default()
            },
            tx,
        );
        let page = s.settings_page().unwrap();
        assert!(
            page.mcp.sign_in.state.prompt.is_none(),
            "stale snapshot must not resurrect prompt"
        );
        assert!(page.mcp.sign_in.state.result.is_some());
        assert!(
            page.mcp.op.is_loading(),
            "terminal MCP sign-in error must still trigger a list refresh"
        );
    });
}

#[test]
fn mcp_settings_add_server_form_flow() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings();
        s.show_settings_section(Section::Mcp);
        let page = s.settings_page_mut().unwrap();
        page.mcp.op = super::settings::McpOp::Idle;
        page.mcp.list = Some(Ok(crate::data::McpList {
            servers: vec![crate::data::McpServer {
                name: "sentry".into(),
                enabled: true,
                state: crate::data::McpState::Connected,
                transport: "https://mcp.sentry.dev/mcp".into(),
                tools: vec!["search".into()],
                oauth: true,
                has_stored_auth: true,
                auth_provider: None,
                error: None,
            }],
            errors: Vec::new(),
        }));
    });
    settle(&mut ui);

    click_key(&mut ui, "add-mcp-server");
    let open_elements = ui.elements();
    assert!(by_key(&open_elements, "mcp-add-form").is_some());
    assert!(by_key(&open_elements, "add-mcp-server").is_none());

    ui.update(|s, _| {
        let form = s.settings_page_mut().unwrap().mcp.add.as_mut().unwrap();
        form.name.replace_text("sentry");
        form.url.replace_text("https://example.com/mcp");
        s.add_mcp_server();
    });
    settle(&mut ui);
    ui.update(|s, _| {
        let mcp = &s.settings_page().unwrap().mcp;
        assert!(!mcp.op.is_busy());
        assert!(
            mcp.add
                .as_ref()
                .unwrap()
                .error
                .as_deref()
                .is_some_and(|e| e.contains("already exists"))
        );
    });

    ui.update(|s, _| {
        s.set_add_mcp_kind(super::AddMcpKind::Command);
        let form = s.settings_page_mut().unwrap().mcp.add.as_mut().unwrap();
        assert!(form.error.is_none());
        form.name.replace_text("filesystem");
        form.command.replace_text("npx \"unterminated");
        s.add_mcp_server();
    });
    settle(&mut ui);
    ui.update(|s, _| {
        let mcp = &s.settings_page().unwrap().mcp;
        assert!(!mcp.op.is_busy());
        assert!(
            mcp.add
                .as_ref()
                .unwrap()
                .error
                .as_deref()
                .is_some_and(|e| e.contains("unclosed double quote"))
        );
    });

    let esc = rune::KeyEvent {
        key: rune::Key::Escape,
        mods: rune::Mods::default(),
    };
    ui.update(|s, tx| {
        assert!(crate::view::on_key(s, &esc, tx));
    });
    settle(&mut ui);
    ui.update(|s, _| {
        let page = s.settings_page().expect("settings must stay open");
        assert!(page.mcp.add.is_none(), "Escape must close the add form");
    });

    ui.update(|s, _| {
        s.settings_page_mut().unwrap().mcp.list = Some(Ok(crate::data::McpList::default()));
    });
    settle(&mut ui);
    click_key(&mut ui, "add-mcp-server");

    ui.update(|s, _| {
        let form = s.settings_page_mut().unwrap().mcp.add.as_mut().unwrap();
        form.name.replace_text("docs");
        form.url.replace_text("https://docs.example.com/mcp");
        form.headers
            .replace_text("Authorization: Bearer ${DOCS_TOKEN}");
        s.add_mcp_server();
    });
    settle(&mut ui);
    ui.update(|s, _| {
        let mcp = &s.settings_page().unwrap().mcp;
        assert!(mcp.op.is_adding());
        assert!(mcp.add.as_ref().unwrap().error.is_none());
    });
}

#[test]
fn skills_and_extensions_install_and_remove_packages() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings();
        s.show_settings_section(Section::Resources);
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
        s.open_settings();
        s.show_settings_section(Section::Instructions);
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

fn drag_and_copy(ui: &mut rune::Runtime<State>, from: (f32, f32), to: (f32, f32)) {
    ui.pointer_move(from.0, from.1);
    ui.pointer_down(from.0, from.1);
    settle(ui);
    ui.pointer_move(to.0, to.1);
    settle(ui);
    ui.pointer_up(to.0, to.1);
    settle(ui);
    ui.key(rune::KeyEvent {
        key: rune::Key::Command('c'),
        mods: rune::Mods {
            cmd: true,
            ..Default::default()
        },
    });
    settle(ui);
}

fn single_message_ui(role: Role, source: &str) -> (tokio::runtime::Runtime, rune::Runtime<State>) {
    message_ui(
        role,
        Part::Text {
            text: source.into(),
        },
    )
}

fn message_ui(role: Role, part: Part) -> (tokio::runtime::Runtime, rune::Runtime<State>) {
    let (rt, mut ui) = runtime(1120.0, Window::Main);
    let mut chat = Existing::new("test".into(), None);
    chat.page = Some(vec![Message {
        id: "message".into(),
        role,
        created_at: 1_700_000_000_000,
        ended_at: 1_700_000_000_000,
        status: MessageStatus::Complete,
        parts: vec![part],
    }]);
    ui.state.page = Page::Chat(Box::new(ChatPage::new(
        0,
        Target::Existing(chat),
        TextEdit::default(),
    )));
    settle(&mut ui);
    (rt, ui)
}

#[test]
fn clicking_a_tool_call_shows_the_whole_command() {
    let command = "cd /repo && \\\n  cargo test --workspace --all-features -- --nocapture";
    let (_rt, mut ui) = message_ui(
        Role::Assistant,
        Part::Tool {
            id: "t1".into(),
            name: "bash".into(),
            subject: Some(command.into()),
            state: ToolState::Done,
            calls: Vec::new(),
        },
    );
    let group = ui
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some("Ran 1 command"))
        .unwrap();
    click(&mut ui, &group);
    assert!(!has_text(&ui.elements(), command));
    let toggle = |ui: &mut Runtime<State>| {
        let els = ui.elements();
        let row = by_key(&els, "tool-message#0#tool#t1").unwrap();
        let head = els
            .iter()
            .find(|e| e.path.starts_with(&row.path) && e.key.as_deref() == Some("head"))
            .unwrap()
            .clone();
        click(ui, &head);
    };
    toggle(&mut ui);
    assert!(has_text(&ui.elements(), command));
    toggle(&mut ui);
    assert!(!has_text(&ui.elements(), command));
}

#[test]
fn partial_tool_output_stays_marked_until_the_final_result_arrives() {
    let (_rt, mut ui) = message_ui(
        Role::Assistant,
        Part::Tool {
            id: "outer".into(),
            name: "agent".into(),
            subject: None,
            state: ToolState::Done,
            calls: vec![crate::data::NestedCall {
                id: "inner".into(),
                name: "bash".into(),
                subject: Some("cargo test".into()),
                state: ToolState::Done,
                error: None,
            }],
        },
    );
    let group = ui
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some("Ran 1 command"))
        .unwrap();
    click(&mut ui, &group);
    for running in [true, false] {
        ui.update(|s, _| {
            let chat = s.chat_mut().unwrap().existing_mut().unwrap();
            chat.tool_outputs.insert(
                "outer".into(),
                Some(Ok(crate::data::ToolOutput {
                    args: serde_json::Value::Null,
                    text: "test output".into(),
                    truncated: false,
                    running,
                })),
            );
        });
        settle(&mut ui);
        let elements = ui.elements();
        assert!(has_text(&elements, "test output"));
        assert_eq!(
            has_text(&elements, "Live snapshot. Close and reopen to refresh."),
            running
        );
    }
}

#[test]
fn failed_turns_point_bad_keys_to_model_providers() {
    let error = |error: &str| Part::Error {
        error: error.into(),
        attempts: 1,
    };
    let (_rt, ui) = message_ui(Role::Assistant, error("503 no available server"));
    let elements = ui.elements();
    assert!(
        elements
            .iter()
            .any(|e| e.text.as_deref() == Some("Send a message to try again."))
    );
    assert!(
        !elements
            .iter()
            .any(|e| e.label.as_deref() == Some("Open Model providers"))
    );

    let (_rt, mut ui) = message_ui(
        Role::Assistant,
        error("OpenAI API error (401): Incorrect API key provided: sk-proj-****-123."),
    );
    let elements = ui.elements();
    assert!(
        elements
            .iter()
            .any(|e| e.text.as_deref() == Some("Check the API key or sign in again."))
    );
    let open = elements
        .iter()
        .find(|e| e.label.as_deref() == Some("Open Model providers"))
        .unwrap();
    click(&mut ui, open);
    assert_eq!(
        ui.state.settings_page().map(|p| p.section),
        Some(Section::Providers)
    );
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

    let sel_clipboard = rune::clipboard::memory();
    ui.use_clipboard(&sel_clipboard);
    ui.update(|s, tx| {
        s.chat_mut().unwrap().composer.focused = false;
        tx.select_all_text("m-message");
    });
    settle(&mut ui);
    ui.key(rune::KeyEvent {
        key: rune::Key::Command('c'),
        mods: rune::Mods {
            cmd: true,
            ..Default::default()
        },
    });
    settle(&mut ui);
    assert_eq!(
        sel_clipboard.text().as_deref().map(String::as_str),
        Some("First line\nSecond line")
    );

    for (source, after_text, expected) in [
        (
            "1. First\n2. Second\nAfter list",
            "After list",
            "2. Second\nAfter list",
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

        let clipboard = rune::clipboard::memory();
        ui.use_clipboard(&clipboard);
        let r1 = second.rect;
        let ra = after.rect;
        drag_and_copy(
            &mut ui,
            (r1[0] + 1.0, r1[1] + r1[3] / 2.0),
            (ra[0] + ra[2] - 1.0, ra[1] + ra[3] / 2.0),
        );
        assert_eq!(
            clipboard.text().as_deref().map(String::as_str),
            Some(expected)
        );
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

    let sel_clipboard = rune::clipboard::memory();
    ui.use_clipboard(&sel_clipboard);
    ui.update(|s, tx| {
        s.chat_mut().unwrap().composer.focused = false;
        tx.select_all_text("m-message");
    });
    settle(&mut ui);
    ui.key(rune::KeyEvent {
        key: rune::Key::Command('c'),
        mods: rune::Mods {
            cmd: true,
            ..Default::default()
        },
    });
    settle(&mut ui);
    assert_eq!(
        sel_clipboard.text().as_deref().map(String::as_str),
        Some(source.as_str())
    );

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
    let r0 = first.rect;
    let r1 = second.rect;

    let clipboard = rune::clipboard::memory();
    ui.use_clipboard(&clipboard);
    drag_and_copy(
        &mut ui,
        (r0[0] + 1.0, r0[1] + r0[3] / 2.0),
        (r0[0] + r0[2] - 1.0, r0[1] + r0[3] / 2.0),
    );
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("1. **First** item")
    );

    let clipboard = rune::clipboard::memory();
    ui.use_clipboard(&clipboard);
    drag_and_copy(
        &mut ui,
        (r0[0] + 1.0, r0[1] + r0[3] / 2.0),
        (r0[0] + 24.0, r0[1] + r0[3] / 2.0),
    );
    let copied = clipboard.text();
    let copied = copied.as_deref().map(String::as_str).unwrap_or("");
    assert!(
        !copied.is_empty() && !copied.starts_with("1. "),
        "copied={copied:?}"
    );

    let clipboard = rune::clipboard::memory();
    ui.use_clipboard(&clipboard);
    drag_and_copy(
        &mut ui,
        (r0[0] + 1.0, r0[1] + r0[3] / 2.0),
        (r1[0] + 24.0, r1[1] + r1[3] / 2.0),
    );
    let partial = clipboard.text();
    let partial = partial.as_deref().map(String::as_str).unwrap_or("");
    assert!(
        partial.starts_with("1. First item\n2. "),
        "partial multi-item selection keeps list markers: {partial:?}"
    );

    let clipboard = rune::clipboard::memory();
    ui.use_clipboard(&clipboard);
    drag_and_copy(
        &mut ui,
        (r0[0] + 1.0, r0[1] + r0[3] / 2.0),
        (r1[0] + r1[2] - 1.0, r1[1] + r1[3] / 2.0),
    );
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("1. **First** item\n2. `Second` item")
    );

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

    let clipboard = rune::clipboard::memory();
    ui.use_clipboard(&clipboard);
    drag_and_copy(
        &mut ui,
        (
            inner_a.rect[0] + 1.0,
            inner_a.rect[1] + inner_a.rect[3] / 2.0,
        ),
        (
            inner_a.rect[0] + inner_a.rect[2] - 1.0,
            inner_a.rect[1] + inner_a.rect[3] / 2.0,
        ),
    );
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("   - Inner A")
    );

    let clipboard = rune::clipboard::memory();
    ui.use_clipboard(&clipboard);
    drag_and_copy(
        &mut ui,
        (
            inner_a.rect[0] + 1.0,
            inner_a.rect[1] + inner_a.rect[3] / 2.0,
        ),
        (
            inner_b.rect[0] + inner_b.rect[2] - 1.0,
            inner_b.rect[1] + inner_b.rect[3] / 2.0,
        ),
    );
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("   - Inner A\n   - Inner B")
    );

    let marker_x = outer_li.rect[0] + (outer.rect[0] - outer_li.rect[0]) * 0.5;
    assert!(marker_x < outer.rect[0] - 1.0);
    let clipboard = rune::clipboard::memory();
    ui.use_clipboard(&clipboard);
    drag_and_copy(
        &mut ui,
        (marker_x, outer.rect[1] + outer.rect[3] / 2.0),
        (
            second.rect[0] + second.rect[2] - 1.0,
            second.rect[1] + second.rect[3] / 2.0,
        ),
    );
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("1. Outer\n   - Inner A\n   - Inner B\n2. Second")
    );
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
fn switching_windows_keeps_reading_position_when_scrolled_up() {
    let long_reply = |extra: usize| {
        let mut text = String::from("Opening paragraph of the reply.\n\n");
        for i in 1..=(40 + extra) {
            text.push_str(&format!("Reply paragraph {i}.\n\n"));
        }
        text
    };
    for (width, window) in [(420.0, Window::Quick), (1120.0, Window::Main)] {
        let (_rt, mut ui) = runtime(width, window);
        ui.state.engine_up = true;
        let mut chat = Existing::new("test".into(), None);
        chat.before = vec![Message {
            id: "old".into(),
            role: Role::Assistant,
            created_at: 0,
            ended_at: 0,
            status: MessageStatus::Complete,
            parts: vec![Part::Text {
                text: "Earlier loaded message.\n\n".repeat(10),
            }],
        }];
        chat.page = Some(vec![Message {
            id: "reply".into(),
            role: Role::Assistant,
            created_at: 1,
            ended_at: 1,
            status: MessageStatus::Complete,
            parts: vec![Part::Text {
                text: long_reply(0),
            }],
        }]);
        ui.state.page = Page::Chat(Box::new(ChatPage::new(
            0,
            Target::Existing(chat),
            TextEdit::default(),
        )));
        settle(&mut ui);
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(true),
            "width={width}: opens at bottom"
        );

        let viewport = ui
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("transcript"))
            .unwrap();
        let [x, y, w, h] = viewport.rect;
        for _ in 0..8 {
            ui.wheel(x + w / 2.0, y + h / 2.0, 220.0);
            ui.frame(1.0 / 60.0);
        }
        settle(&mut ui);
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(false),
            "width={width}: scrolled up"
        );
        let opening_y = |ui: &Runtime<State>| {
            ui.elements()
                .into_iter()
                .find(|e| e.text.as_deref() == Some("Opening paragraph of the reply."))
                .expect("opening paragraph present")
                .rect[1]
        };
        let before_switch = opening_y(&ui);

        ui.window_focus(false);
        ui.set_live_visible(false);
        ui.update(|s, _| s.visibility_changed(false));
        ui.frame(1.0 / 60.0);

        ui.set_live_visible(true);
        ui.update(|s, _| s.visibility_changed(true));
        ui.window_focus(true);
        settle(&mut ui);

        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(false),
            "width={width}: uncover must not jump back to the bottom"
        );
        assert!(
            (opening_y(&ui) - before_switch).abs() < 1.0,
            "width={width}: uncover shifted reading position from {before_switch} to {}",
            opening_y(&ui)
        );

        ui.update(|s, tx| {
            s.frame(
                0,
                serde_json::json!({
                    "reset": true,
                    "chat": {"id": "test", "status": "idle", "cwd": "/tmp", "createdAt": "2026-01-01T00:00:00Z"},
                    "ids": ["reply"],
                    "messages": [{
                        "id": "reply",
                        "role": "assistant",
                        "createdAt": 1,
                        "endedAt": 2,
                        "status": "complete",
                        "parts": [{"kind": "text", "text": long_reply(5)}]
                    }],
                    "queued": [],
                    "turnChanges": [],
                    "olderRemaining": 1
                }),
                tx,
            )
        });
        settle(&mut ui);

        assert_eq!(
            ui.state.chat().unwrap().existing().unwrap().before.len(),
            1,
            "width={width}: earlier loaded messages stay loaded across re-subscribe"
        );
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(false),
            "width={width}: reset frame must not jump to the bottom"
        );
        assert!(
            (opening_y(&ui) - before_switch).abs() < 1.0,
            "width={width}: reset frame shifted reading position from {before_switch} to {}",
            opening_y(&ui)
        );

        if window == Window::Quick {
            let jump = ui
                .elements()
                .into_iter()
                .find(|e| e.label.as_deref() == Some("Scroll to bottom"))
                .expect("jump button visible while scrolled up");
            click(&mut ui, &jump);
        } else {
            for _ in 0..12 {
                ui.wheel(x + w / 2.0, y + h / 2.0, -300.0);
                ui.frame(1.0 / 60.0);
            }
            settle(&mut ui);
        }
        assert_eq!(ui.scroll_at_bottom("transcript"), Some(true));

        ui.set_live_visible(false);
        ui.set_live_visible(true);
        ui.update(|s, tx| {
            s.frame(
                0,
                serde_json::json!({
                    "reset": false,
                    "chat": {"id": "test", "status": "working", "cwd": "/tmp", "createdAt": "2026-01-01T00:00:00Z"},
                    "ids": ["reply"],
                    "messages": [{
                        "id": "reply",
                        "role": "assistant",
                        "createdAt": 1,
                        "endedAt": 3,
                        "status": "streaming",
                        "parts": [{"kind": "text", "text": long_reply(20)}]
                    }],
                    "queued": [],
                    "turnChanges": [],
                    "olderRemaining": 1
                }),
                tx,
            )
        });
        settle(&mut ui);
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(true),
            "width={width}: at-bottom chat keeps following the reply after switching back"
        );
    }
}

#[test]
fn chat_changes_shows_refresh_button_and_keeps_diff_visible_while_refreshing() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.state.engine_up = true;
    let mut chat = Existing::new("test".into(), None);
    let patch = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1,2 @@\n one\n+two\n";
    let diff = Box::new(rune_kit::diff::DiffState::new(rune_kit::diff::parse(patch)));
    chat.changes = Some(Changes::Ready {
        diff,
        truncated: false,
    });
    chat.changes_of = ChangeTarget::Chat;
    ui.state.page = Page::Chat(Box::new(ChatPage::new(
        0,
        Target::Existing(chat),
        TextEdit::default(),
    )));
    settle(&mut ui);

    let refresh = ui
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Refresh changes"))
        .expect("refresh button visible on chat changes");
    click(&mut ui, &refresh);
    settle(&mut ui);

    let chat = ui.state.chat().unwrap().existing().unwrap();
    assert!(chat.changes_loading, "refresh marks changes as loading");
    assert!(
        matches!(chat.changes, Some(Changes::Ready { .. })),
        "refresh keeps the current diff visible while reloading"
    );

    ui.update(|s, _| {
        let chat = s.chat_mut().unwrap().existing_mut().unwrap();
        chat.changes_of = ChangeTarget::Turn("1".into());
        chat.changes_loading = false;
    });
    settle(&mut ui);
    assert!(
        ui.elements()
            .into_iter()
            .all(|e| e.label.as_deref() != Some("Refresh changes")),
        "finished turn changes hide the refresh button"
    );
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

    // When startup fails and transitions to Down, show a single warning banner (not two).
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

    // Once the engine connects, warnings clear and the updated notice appears.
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
