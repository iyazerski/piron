use super::{by_key, click, click_key, runtime, settle};
use crate::app::settings::{McpOp, SignInTarget};
use crate::app::{AddMcpKind, Section, Window};

#[test]
fn mcp_settings_shows_tool_counts_toggles_and_auth_controls() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.update(|s, _| {
        s.open_settings_section(Section::Mcp);
        let page = s.settings_page_mut().unwrap();
        page.mcp.op = McpOp::Idle;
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
        s.settings_page_mut().unwrap().mcp.op = McpOp::Idle;
        s.start_mcp_sign_in("linear", false);
        let start = s.sign_in_starts;
        s.started_sign_in_flow(
            SignInTarget::Mcp,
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
            SignInTarget::Mcp,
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
            SignInTarget::Mcp,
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
        s.open_settings_section(Section::Mcp);
        let page = s.settings_page_mut().unwrap();
        page.mcp.op = McpOp::Idle;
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
        s.set_add_mcp_kind(AddMcpKind::Command);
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
