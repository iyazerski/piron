use super::{
    by_key, by_text, click, click_key, click_label, click_text, has_label, has_text, runtime,
    settle, test_settings,
};
use crate::app::{Catalog, Section, State, Window};
use rune::Runtime;

#[test]
fn the_context_limit_accepts_grouped_tokens_and_clears_to_model_defaults() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings_section(Section::Models);
        s.settings_page_mut().unwrap().settings = Some(test_settings());
    });
    settle(&mut ui);
    click_label(&mut ui, "Context window limit");
    let select_all = rune::KeyEvent {
        key: rune::Key::Command('a'),
        mods: rune::Mods {
            cmd: true,
            ..Default::default()
        },
    };
    ui.key(select_all.clone());
    ui.paste("250,000");
    click_text(&mut ui, "General");
    let limit = |s: &crate::app::State| {
        s.settings_page()
            .unwrap()
            .settings
            .as_ref()
            .unwrap()
            .context_window_limit
    };
    assert_eq!(limit(&ui.state), Some(250_000));

    click_text(&mut ui, "Models");
    click_label(&mut ui, "Context window limit");
    ui.key(select_all);
    ui.key(rune::Key::Backspace.into());
    ui.key(rune::Key::Enter.into());
    settle(&mut ui);
    assert_eq!(limit(&ui.state), None);
}

#[test]
fn adding_a_provider_shows_its_card_with_the_ways_to_sign_in() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings_section(Section::Models);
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
fn custom_provider_form_supports_multi_endpoint_add_and_edit() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings_section(Section::Models);
        let page = s.settings_page_mut().unwrap();
        page.settings = Some(test_settings());
        page.accounts.list = Some(Ok(vec![
            crate::data::Account {
                provider: "bifrost".into(),
                name: "Bifrost".into(),
                oauth: false,
                api_key: true,
                source: Some("stored".into()),
                label: None,
            },
            crate::data::Account {
                provider: "google".into(),
                name: "Google".into(),
                oauth: true,
                api_key: true,
                source: None,
                label: None,
            },
        ]));
        page.accounts.custom = vec![crate::data::CustomProvider {
            id: "bifrost".into(),
            name: Some("Bifrost".into()),
            auth_header: true,
            api_key: None,
            endpoints: vec![
                crate::data::ProviderEndpoint {
                    api: "anthropic-messages".into(),
                    base_url: "https://bifrost.example.com/anthropic".into(),
                    models: vec![crate::data::ProviderModelSpec {
                        id: "claude-opus".into(),
                        name: Some("Claude Opus".into()),
                    }],
                },
                crate::data::ProviderEndpoint {
                    api: "openai-responses".into(),
                    base_url: "https://bifrost.example.com/openai/v1".into(),
                    models: vec![crate::data::ProviderModelSpec {
                        id: "gpt-luna".into(),
                        name: Some("GPT Luna".into()),
                    }],
                },
            ],
        }];
    });
    settle(&mut ui);

    click_key(&mut ui, "add-provider");
    let picker = ui.elements();
    let custom_opt = by_key(&picker, "provider-option-custom").expect("custom provider option");
    let google_opt = by_key(&picker, "provider-option-google").expect("google option");
    assert!(custom_opt.rect[1] < google_opt.rect[1]);
    let sep = by_key(&picker, "provider-divider-custom-divider")
        .expect("separator under custom provider");
    assert!(custom_opt.rect[1] < sep.rect[1] && sep.rect[1] < google_opt.rect[1]);
    click_key(&mut ui, "provider-option-custom");
    let elements = ui.elements();
    assert!(by_key(&elements, "custom-provider-form").is_some());
    assert!(by_key(&elements, "add-provider").is_none());
    click_label(&mut ui, "Display name");
    ui.paste("LiteLLM Proxy");
    settle(&mut ui);
    let form = ui
        .state
        .settings_page()
        .unwrap()
        .accounts
        .custom_form
        .as_ref()
        .unwrap();
    assert_eq!(form.name.text, "LiteLLM Proxy");
    assert_eq!(form.id.text, "litellm-proxy");
    click_key(&mut ui, "custom-provider-add-endpoint");
    let elements = ui.elements();
    assert!(by_key(&elements, "custom-endpoint-url-0").is_some());
    assert!(by_key(&elements, "custom-endpoint-url-1").is_some());
    click_label(&mut ui, "Cancel custom provider");
    assert!(by_key(&ui.elements(), "custom-provider-form").is_none());

    click_key(&mut ui, "edit-custom-provider");
    let elements = ui.elements();
    assert!(has_text(&elements, "Edit Bifrost"));
    assert!(by_key(&elements, "custom-endpoint-url-1").is_some());
    click_key(&mut ui, "custom-provider-remove");
    assert!(has_text(
        &ui.elements(),
        "Remove this provider from models.json?"
    ));
}

#[test]
fn cancelled_sign_in_errors_do_not_interrupt_a_retry() {
    use crate::app::settings::SignInTarget::Accounts;

    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, tx| {
        s.open_settings_section(Section::Models);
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
fn switching_providers_shows_only_their_models_and_scrolls_long_lists() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings_section(Section::Models);
        let account = |provider: &str, name: &str, source: &str| crate::data::Account {
            provider: provider.into(),
            name: name.into(),
            oauth: true,
            api_key: true,
            source: Some(source.into()),
            label: (source == "env").then(|| "OPENAI_API_KEY".into()),
        };
        let accounts = &mut s.settings_page_mut().unwrap().accounts;
        let quota = |label: &str, used| crate::data::QuotaWindow {
            label: label.into(),
            used,
            resets_at: None,
            spent: None,
            limit: None,
        };
        accounts.quota.insert(
            "anthropic".into(),
            vec![quota("Week", 0.924), quota("Session", 0.4)],
        );
        accounts.list = Some(Ok(vec![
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
    assert!(!has_label(&general, "Background model"));
    assert!(
        !general.iter().any(|e| e.label.as_deref() == Some("Quit")),
        "General no longer shows Quit Piron"
    );

    ui.update(|s, _| s.show_settings_section(Section::Models));
    settle(&mut ui);
    let elements = ui.elements();
    assert!(has_text(&elements, "openai-codex/gone (unavailable)"));
    assert!(has_label(&elements, "Context window limit"));
    let anthropic = by_key(&elements, "provider-anthropic").unwrap();
    let openai = by_key(&elements, "provider-openai").unwrap();
    let detail = by_key(&elements, "provider-detail-anthropic").unwrap();
    assert!(by_key(&elements, "add-provider").unwrap().rect[1] < anthropic.rect[1]);
    assert!(openai.rect[1] > anthropic.rect[1]);
    let rail = by_key(&elements, "provider-rail").unwrap();
    assert_eq!(rail.rect[3], detail.rect[3], "rail fills the card");
    assert!(anthropic.rect[0] > rail.rect[0]);
    assert!(detail.rect[0] > anthropic.rect[0] + anthropic.rect[2]);
    assert!(has_text(&elements, "Sign out"));
    assert!(has_text(&elements, "92.4%"));
    assert!(has_text(&elements, "Session"));
    assert!(has_text(&elements, "14 of 14"));
    assert!(has_text(&elements, "2 in chat"));
    assert!(!has_text(&elements, "GPT 1"));

    click_key(&mut ui, "provider-openai");
    let elements = ui.elements();
    assert!(has_text(&elements, "From OPENAI_API_KEY"));
    assert!(!has_text(&elements, "Session"));
    assert!(!has_text(&elements, "Sign out"));
    assert!(has_text(&elements, "2 of 2"));
    assert!(!has_text(&elements, "Claude 1"));
    assert!(by_key(&elements, "chat-models-scroll-openai").is_none());
    click_text(&mut ui, "GPT 1");
    assert!(has_text(&ui.elements(), "1 of 2"));

    ui.set_viewport((720.0, 980.0), 1.0);
    settle(&mut ui);
    let narrow = ui.elements();
    let openai = by_key(&narrow, "provider-openai").unwrap();
    let detail = by_key(&narrow, "provider-detail-openai").unwrap();
    assert!(detail.rect[1] >= openai.rect[1] + openai.rect[3]);
    assert!(has_text(&narrow, "1 of 2"));
    ui.set_viewport((1120.0, 620.0), 1.0);
    settle(&mut ui);
    click_key(&mut ui, "provider-anthropic");
    let elements = ui.elements();
    assert!(has_text(&elements, "1 in chat"));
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
    let page_scroll = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("settings-models-page"))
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
        let settings = s.settings_page_mut().unwrap().settings.as_mut().unwrap();
        settings.chat_models = vec!["openai/gpt-2".into()];
    });
    settle(&mut ui);
    click_key(&mut ui, "provider-openai");
    click_label(&mut ui, "Show GPT 2 in the chat model picker");
    assert!(has_text(&ui.elements(), "1 of 2"));
    click_text(&mut ui, "GPT 2");
    assert!(
        has_text(&ui.elements(), "1 of 2"),
        "the last model stays on"
    );
}

#[test]
fn agent_tools_keep_working_when_a_tool_check_fails() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings_section(Section::AgentTools);
        s.settings_page_mut().unwrap().settings = Some(test_settings());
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
        .expect("Web access toggle shown in Tools");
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
    assert!(
        by_key(&ui.elements(), "gui-model-trigger").is_none(),
        "direct mode uses the chat's model"
    );
    // The mode is below the fold of the test window.
    let [px, py, _, ph] = by_key(&ui.elements(), "settings-agent-tools-page")
        .unwrap()
        .rect;
    ui.wheel(px + 8.0, py + ph / 2.0, -400.0);
    settle(&mut ui);
    let mode_top = |ui: &Runtime<State>| by_text(&ui.elements(), "Subagent").unwrap().rect[1];
    let before = mode_top(&ui);
    click_text(&mut ui, "Subagent");
    assert!(by_key(&ui.elements(), "gui-model-trigger").is_some());
    assert!(
        (mode_top(&ui) - before).abs() < 0.5,
        "switching the mode keeps the control in place"
    );
    ui.wheel(px + 8.0, py + ph / 2.0, 400.0);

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
}

#[test]
fn skills_and_extensions_keep_separate_source_selections() {
    use crate::data::{
        Resource,
        ResourceKind::{Extensions, Skills},
    };

    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings_section(Section::Resources);
        let resource = |kind, group: &str, name: &str, enabled| Resource {
            kind,
            name: name.into(),
            path: format!("/{group}/{name}"),
            group: group.into(),
            package: group.starts_with("npm:"),
            enabled,
        };
        s.settings_page_mut().unwrap().resources = Some(Ok(vec![
            resource(Skills, "npm:dev-tools", "review", true),
            resource(Skills, "npm:dev-tools", "commit", false),
            resource(Skills, "~/.agents/skills", "deploy", true),
            resource(Extensions, "Built-in", "mcp", true),
            resource(Extensions, "npm:dev-tools", "browse", true),
        ]));
    });
    settle(&mut ui);
    let elements = ui.elements();
    let source = by_key(&elements, "resource-skills-npm:dev-tools").unwrap();
    let review = by_key(&elements, "/npm:dev-tools/review").unwrap();
    let commit = by_key(&elements, "/npm:dev-tools/commit").unwrap();
    assert!(review.rect[0] >= source.rect[0] + source.rect[2]);
    assert!(commit.rect[1] > review.rect[1]);
    assert!(has_text(&elements, "1 of 2 enabled"));
    assert!(has_label(&elements, "Remove npm:dev-tools"));
    assert!(!has_label(&elements, "Load deploy"));

    click_key(&mut ui, "resource-skills-~/.agents/skills");
    let elements = ui.elements();
    assert!(has_label(&elements, "Load deploy"));
    assert!(!has_label(&elements, "Load review"));
    assert!(has_label(&elements, "Load mcp"));
    assert!(!has_label(&elements, "Remove npm:dev-tools"));

    click_key(&mut ui, "resource-extensions-npm:dev-tools");
    let elements = ui.elements();
    assert!(has_label(&elements, "Load browse"));
    assert!(!has_label(&elements, "Load mcp"));
    assert!(has_label(&elements, "Load deploy"));
    assert!(has_label(&elements, "Remove npm:dev-tools"));

    click_label(&mut ui, "Load browse");
    assert!(has_text(&ui.elements(), "0 of 1 enabled"));
}
