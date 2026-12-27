use super::{
    by_key, by_text, click, click_key, click_label, click_text, has_label, has_text, runtime,
    settle, test_settings,
};
use crate::app::{PiState, Section, Tour, TourStep, Window};
use crate::client::EngineState;

#[cfg(windows)]
#[test]
fn setup_explains_engine_consent_and_pi_steps() {
    use crate::setup::Status;
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| s.setup.status = Some(Status::ChooseEnvironment));
    settle(&mut ui);
    for label in ["Use Windows", "Use WSL"] {
        assert!(has_label(&ui.elements(), label));
    }
    ui.update(|s, _| s.setup.status = Some(Status::NeedsPi(None)));
    settle(&mut ui);
    assert!(has_label(&ui.elements(), "Install pi"));
    assert!(!has_label(&ui.elements(), "Open WSL terminal"));

    ui.update(|s, _| {
        s.setup.status = Some(Status::ChooseWsl(vec!["Debian".into(), "Ubuntu".into()]))
    });
    settle(&mut ui);
    for distro in ["Debian", "Ubuntu"] {
        assert!(has_label(&ui.elements(), distro));
    }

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
fn setup_keeps_progress_and_cancel_available_until_pi_finishes() {
    use crate::setup::Status;
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    let (cancel, mut cancelled) = tokio::sync::oneshot::channel();
    ui.update(|s, _| {
        let stage = "Downloading Node.js 22... 45%".to_owned();
        s.setup.status = Some(Status::InstallingPi(stage.clone()));
        s.setup.pi = PiState::Installing(stage);
        s.setup.cancel_install = Some(cancel);
        s.setup.tour = Some(Tour::new(TourStep::Pi));
        s.on_engine_up_for_setup();
    });
    settle(&mut ui);
    assert!(has_text(&ui.elements(), "Downloading Node.js 22... 45%"));
    click_label(&mut ui, "Cancel");
    assert_eq!(cancelled.try_recv(), Ok(()));
}

#[test]
fn setup_offers_retry_when_the_engine_stops_responding() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.setup.status = Some(crate::setup::Status::Ready);
        s.setup.tour = Some(Tour::new(TourStep::Accounts));
        s.engine_changed(EngineState::TimedOut);
    });
    settle(&mut ui);
    assert!(has_text(&ui.elements(), "Engine connection timed out"));
    click_label(&mut ui, "Retry");
    ui.update(|s, _| s.engine_changed(EngineState::Up));
    settle(&mut ui);
    assert!(!has_label(&ui.elements(), "Retry"));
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
            browser_use: true,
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

    let elements = ui.elements();
    let google_row = by_key(&elements, "featured-provider-google").unwrap();
    let google_sign_in = elements
        .iter()
        .find(|e| e.path.starts_with(&google_row.path) && e.label.as_deref() == Some("Sign in"))
        .expect("Google row offers Sign in via google-ai-ultra");
    click(&mut ui, google_sign_in);
    ui.update(|s, _| {
        let sign_in = &mut s.setup.tour.as_mut().unwrap().settings.accounts.sign_in;
        assert_eq!(sign_in.state.provider.as_deref(), Some("google-ai-ultra"));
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
    assert!(
        !has_text(&elements, "Subagent"),
        "the tour leaves the browser and computer mode to Settings"
    );
    assert!(has_text(&elements, "Codemode only"));
    assert!(has_text(&elements, "Background jobs"));
    assert!(has_text(&elements, "Second opinion"));

    // Import checks must stay idle until the user enters the Import step.
    assert!(
        !ui.state
            .setup
            .tour
            .as_ref()
            .unwrap()
            .settings
            .import
            .loading,
        "import check shouldn't run before the Import step"
    );

    click_label(&mut ui, "Continue");
    assert_eq!(
        ui.state.setup.tour.as_ref().map(|t| t.step),
        Some(TourStep::Import)
    );
    assert!(
        ui.state
            .setup
            .tour
            .as_ref()
            .unwrap()
            .settings
            .import
            .loading,
        "entering Import step starts the check"
    );

    ui.update(|s, _| {
        let import = &mut s.setup.tour.as_mut().unwrap().settings.import;
        import.loading = false;
        import.status = Some(Ok(vec![
            crate::data::HarnessImport {
                harness: crate::data::Harness::Claude,
                other: false,
                history_dir: "/home/test/.claude/projects".into(),
                history_error: None,
                detected: true,
                total: 5,
                imported: 2,
                unsynced: 3,
            },
            crate::data::HarnessImport {
                harness: crate::data::Harness::Codex,
                other: false,
                history_dir: "/home/test/.codex/sessions".into(),
                history_error: None,
                detected: false,
                total: 0,
                imported: 0,
                unsynced: 0,
            },
        ]));
    });
    settle(&mut ui);
    let elements = ui.elements();
    assert!(has_text(&elements, "Import your chats"));
    assert!(has_text(&elements, "Claude Code"));
    assert!(has_text(&elements, "Codex"));
    assert!(has_label(&elements, "Import 3 chats from Claude Code"));
    assert!(elements.iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("/home/test/.codex/sessions"))
    }));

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
        s.open_settings_section(Section::About);
        s.setup.pi = PiState::Installed(PiInfo {
            version: "1.7.0".into(),
            location: "/Users/test/.pi/agent/bin/pi".into(),
        });
        s.settings_page_mut().unwrap().update = Update::Latest;
        s.setup.pi_update = Some(Update::Available("1.8.0".into()));
    });
    settle(&mut ui);
    let elements = ui.elements();
    let page = by_key(&elements, "settings-about-page").unwrap();
    let in_page = |text: &str| {
        elements
            .iter()
            .any(|e| e.path.starts_with(&page.path) && e.text.as_deref() == Some(text))
    };
    assert!(in_page(if cfg!(windows) {
        "Piron updates via Microsoft Store"
    } else {
        "Piron is up to date"
    }));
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

    let setup_link = by_text(&elements, "Setup guide").unwrap();
    let notes_link = by_text(&elements, "Release notes").unwrap();
    let report_link = by_text(&elements, "Report a bug").unwrap();
    assert!((setup_link.rect[1] - notes_link.rect[1]).abs() < 1.0);
    assert!((notes_link.rect[1] - report_link.rect[1]).abs() < 1.0);

    click_label(&mut ui, "Update pi");
    assert!(matches!(
        ui.state.setup.pi_update,
        Some(Update::Installing(ref version)) if version == "1.8.0"
    ));

    click_text(&mut ui, "Release notes");
    assert_eq!(
        ui.take_url_requests(),
        [format!(
            "https://github.com/iyazerski/piron/releases/tag/v{}",
            crate::VERSION
        )]
    );

    click_text(&mut ui, "Report AI content");
    assert_eq!(
        ui.take_url_requests(),
        ["mailto:ihar.yazerski@gmail.com?subject=Piron%20content%20report"]
    );

    click_text(&mut ui, "Report a bug");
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
    click_label(&mut ui, "Update browse");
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
    assert!(has_label(&ui.elements(), "Install pi"));

    click_text(&mut ui, "Setup guide");
    assert!(ui.state.setup.tour.is_some());
    assert!(ui.state.settings_page().is_none());
}
