use std::time::Duration;

use piron_engine::engine::Status;
use serde_json::json;

use super::{all_exited, append, engine, git, last_prompt, tool, until};

#[tokio::test(flavor = "multi_thread")]
async fn piron_overrides_every_model_window_until_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let config = json!({"providers": {"proxy": {
        "baseUrl": "http://127.0.0.1:1/v1", "api": "openai-completions", "apiKey": "test",
        "models": [
            {"id": "deep"},
            {"id": "quick", "contextWindow": 64_000},
            {"id": "wide", "contextWindow": 1_000_000}
        ]
    }}});
    std::fs::write(dir.path().join("models.json"), config.to_string()).unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(dir.path()).await.unwrap();
    let pick = |model| engine.set_model(&id, Some(model), None);

    let defaults = [
        ("faux/quick", 100_000),
        ("proxy/deep", 128_000),
        ("proxy/quick", 64_000),
        ("proxy/wide", 1_000_000),
    ];
    let models = engine.models().await.unwrap();
    for (model, _) in defaults {
        assert_eq!(models.find(model).unwrap().context_window, Some(300_000));
        assert_eq!(pick(model).await.unwrap().context_window, Some(300_000));
    }

    // Clearing the override should reuse the native catalog, even if pi is now offline.
    let pi = dir.path().join("pi");
    let offline = dir.path().join("pi-offline");
    std::fs::rename(&pi, &offline).unwrap();
    tool(&engine, "set_settings", json!({"contextWindowLimit": null}))
        .await
        .unwrap();
    let models = engine.models().await.unwrap();
    std::fs::rename(offline, pi).unwrap();
    for (model, size) in defaults {
        assert_eq!(models.find(model).unwrap().context_window, Some(size));
        assert_eq!(pick(model).await.unwrap().context_window, Some(size));
    }
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn context_limit_follows_the_model_and_changes_without_restarting_a_chat() {
    let dir = tempfile::tempdir().unwrap();
    let first = engine(dir.path(), Duration::from_secs(60)).await;
    let config =
        json!({"providers": {"faux": {"modelOverrides": {"deep": {"contextWindow": 500_000}}}}});
    std::fs::write(dir.path().join("models.json"), config.to_string()).unwrap();
    let set = |limit| tool(&first, "set_settings", json!({"contextWindowLimit": limit}));
    let id = first.create(dir.path()).await.unwrap();
    assert_eq!(
        first.composer(&id).await.unwrap().context_window,
        Some(300_000)
    );
    let quick = first
        .set_model(&id, Some("faux/quick"), None)
        .await
        .unwrap();
    assert_eq!(quick.context_window, Some(300_000));
    set(None).await.unwrap();
    assert_eq!(
        first.composer(&id).await.unwrap().context_window,
        Some(100_000)
    );
    let deep = first.set_model(&id, Some("faux/deep"), None).await.unwrap();
    assert_eq!(deep.context_window, Some(500_000));

    set(Some(125_000)).await.unwrap();
    assert_eq!(
        first.composer(&id).await.unwrap().context_window,
        Some(125_000),
        "a settings change must not wait for the next prompt"
    );
    first.send(&id, "context window", vec![]).await.unwrap();
    assert_eq!(super::last_reply(&first, &id).await, "125000");
    assert_eq!(
        first.composer(&id).await.unwrap().context_window,
        Some(125_000)
    );
    first.shutdown().await.unwrap();

    let resumed = engine(dir.path(), Duration::from_secs(60)).await;
    // The ring and details must work from saved usage even if pi can't list the model.
    let pi = dir.path().join("pi");
    let offline = dir.path().join("pi-offline");
    std::fs::rename(&pi, &offline).unwrap();
    let args = json!({"chat": id});
    let info = tool(&resumed, "composer_info", args.clone()).await.unwrap();
    let details = tool(&resumed, "chat_details", args).await.unwrap();
    assert!(info["contextUsage"]["tokens"].as_u64().unwrap() > 0);
    assert_eq!(info["contextUsage"]["window"], 125_000);
    assert_eq!(details["contextUsage"], info["contextUsage"]);

    std::fs::rename(offline, pi).unwrap();
    let mut changes = resumed.subscribe_chat(&id).unwrap();
    let mut feed = piron_engine::feed::Feed::new(resumed.clone(), id.clone(), true);
    assert!(!feed.next_frame().await.unwrap().context_window_changed);
    changes.borrow_and_update();
    tool(
        &resumed,
        "set_settings",
        json!({"contextWindowLimit": null}),
    )
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(2), changes.changed())
        .await
        .unwrap()
        .unwrap();
    assert!(feed.next_frame().await.unwrap().context_window_changed);
    assert_eq!(
        resumed.composer(&id).await.unwrap().context_window,
        Some(500_000)
    );
    resumed.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn chats_use_the_model_and_thinking_level_picked_for_them() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    let first = engine(dir.path(), Duration::from_secs(60)).await;
    let made = tool(
        &first,
        "create_chat",
        json!({"project": repo, "prompt": "hi", "model": "faux/deep", "reasoning": "high"}),
    )
    .await
    .unwrap();
    let id = made["chatId"].as_str().unwrap().to_owned();
    until(&first, |c| {
        c[0].status == Status::Idle && last_prompt(&c[0]) == Some("hi")
    })
    .await;
    let composer = |engine| tool(engine, "composer_info", json!({"chat": id}));
    let info = composer(&first).await.unwrap();
    assert_eq!(info["checkout"], "local");
    assert_eq!(info["branch"], "main");
    assert_eq!(info["model"], "faux/deep");
    assert_eq!(info["reasoning"], "high");
    assert_eq!(info["contextUsage"]["window"], 300_000);
    let tokens = info["contextUsage"]["tokens"].as_u64().unwrap();
    assert!(tokens > 0 && info["spent"]["tokens"].as_u64().unwrap() > tokens);
    first.shutdown().await.unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    assert_eq!(composer(&engine).await.unwrap(), info, "as its file says");
    let details = tool(&engine, "chat_details", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        details["spent"], info["spent"],
        "details use the same session-wide totals"
    );
    assert_eq!(details["contextUsage"], info["contextUsage"]);
    all_exited(dir.path()).await;

    let models = tool(&engine, "list_models", json!({})).await.unwrap();
    assert_eq!(
        models["models"],
        json!([
            {"id": "faux/deep", "label": "Deep", "defaultReasoning": "medium", "reasoningLevels": ["off", "minimal", "low", "medium", "high"]},
            {"id": "faux/quick", "label": "Quick", "defaultReasoning": "off", "reasoningLevels": ["off"]},
        ])
    );
    assert_eq!(
        models["default"], "faux/deep",
        "the model a new pi starts on"
    );
    let mut changes = engine.subscribe_models();
    let picked = json!({"chatModels": ["faux/quick"]});
    tool(&engine, "set_settings", picked).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), changes.changed())
        .await
        .expect("changing the model picker must notify subscribers")
        .unwrap();
    let models = tool(&engine, "list_models", json!({})).await.unwrap();
    assert_eq!(
        models["models"][0]["hidden"], true,
        "left out of the picker"
    );
    assert_eq!(models["models"][1].get("hidden"), None);
    tool(&engine, "set_settings", json!({})).await.unwrap();

    let quick = json!({"chat": id, "model": "faux/quick"});
    let saved = tool(&engine, "set_chat_model", quick).await.unwrap();
    assert_eq!(
        saved,
        json!({"model": "faux/quick", "reasoning": "off", "contextUsage": {"tokens": tokens, "window": 300_000},
               "spent": info["spent"]}),
        "the level fits the model"
    );
    let unknown = json!({"chat": id, "model": "nope/x"});
    let refused = tool(&engine, "set_chat_model", unknown).await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("Model not found"),
        "{refused:#}"
    );

    let draft = tool(&engine, "composer_info", json!({"project": dir.path()}))
        .await
        .unwrap();
    assert_eq!(draft, json!({"checkout": null, "branch": null}));

    let rename = json!({"chat": id, "title": " Fix the build "});
    tool(&engine, "rename_chat", rename).await.unwrap();
    assert_eq!(engine.chats()[0].title.as_deref(), Some("Fix the build"));
    let file = super::session_file(dir.path(), &id);
    let chats = until(&engine, |c| {
        c[0].summary.as_ref().unwrap().title.as_deref() == Some("Fix the build")
    })
    .await;
    let leaf = &chats[0].summary.as_ref().unwrap().leaf;
    append(
        &file,
        &json!({"type": "session_info", "id": "renamed", "parentId": leaf,
                "timestamp": "2026-05-01T10:01:00.000Z", "name": "Terminal title"}),
    );
    let chats = until(&engine, |c| {
        c[0].summary.as_ref().unwrap().title.as_deref() == Some("Terminal title")
    })
    .await;
    assert_eq!(chats[0].title.as_deref(), Some("Terminal title"));
    let empty = json!({"chat": id, "title": " "});
    assert!(tool(&engine, "rename_chat", empty).await.is_err());
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn terminal_model_changes_refresh_the_catalog_and_an_existing_pi() {
    let dir = tempfile::tempdir().unwrap();
    let links = tempfile::tempdir().unwrap();
    let alias = links.path().join("agent");
    std::os::unix::fs::symlink(dir.path(), &alias).unwrap();
    let engine = engine(&alias, Duration::from_secs(60)).await;
    let id = engine.create(dir.path()).await.unwrap();
    engine.send(&id, "hello", vec![]).await.unwrap();
    until(&engine, |c| {
        c[0].status == Status::Idle && last_prompt(&c[0]) == Some("hello")
    })
    .await;
    let original = tool(&engine, "list_models", json!({})).await.unwrap();
    assert_eq!(original["default"], "faux/deep");
    let mut changes = engine.subscribe_models();
    let models = json!({"providers": {"local": {
        "baseUrl": "http://127.0.0.1:1/v1",
        "api": "openai-completions",
        "apiKey": "local-test",
        "models": [{"id": "custom", "name": "Local"}]
    }}});
    std::fs::write(dir.path().join("models.json"), models.to_string()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), changes.changed())
        .await
        .unwrap()
        .unwrap();
    let refreshed = tool(&engine, "list_models", json!({})).await.unwrap();
    assert!(
        refreshed["models"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "local/custom"),
        "{refreshed}"
    );
    let picked = engine
        .set_model(&id, Some("local/custom"), None)
        .await
        .unwrap();
    assert_eq!(picked.model.as_deref(), Some("local/custom"));
    assert!(picked.spent.tokens > 0);
    engine
        .set_model(&id, Some("faux/deep"), None)
        .await
        .unwrap();
    std::fs::remove_file(dir.path().join("models.json")).unwrap();
    assert_eq!(
        tool(&engine, "list_models", json!({})).await.unwrap()["models"],
        original["models"]
    );
    engine
        .send(&id, "please continue", Vec::new())
        .await
        .unwrap();
    until(&engine, |c| {
        c[0].status == Status::Idle && last_prompt(&c[0]) == Some("please continue")
    })
    .await;
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_continuation_uses_the_window_selected_during_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(dir.path()).await.unwrap();
    engine.send(&id, "window after tool", vec![]).await.unwrap();
    let waiting = super::view_until(&engine, &id, |view| view.question.is_some()).await;
    tool(
        &engine,
        "set_settings",
        json!({"contextWindowLimit": 175_000}),
    )
    .await
    .unwrap();
    engine
        .respond(
            &id,
            &waiting.question.unwrap().id,
            piron_engine::engine::Reply::Value("yes".into()),
        )
        .await
        .unwrap();
    assert_eq!(super::last_reply(&engine, &id).await, "175000");
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_models_unblocks_compaction_before_prompt_acceptance() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(dir.path()).await.unwrap();
    for text in ["first", "second"] {
        engine.send(&id, text, vec![]).await.unwrap();
        until(&engine, |chats| {
            chats[0].status == Status::Idle && last_prompt(&chats[0]) == Some(text)
        })
        .await;
    }
    // Only the capped window should trigger compaction during the next prompt's preflight.
    tool(
        &engine,
        "set_settings",
        json!({"contextWindowLimit": 150_000}),
    )
    .await
    .unwrap();
    let settings = dir.path().join("settings.json");
    let mut config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    config["compaction"] =
        json!({"modelOverrides": {"faux/deep": {"reserveTokens": 149_999, "keepRecentTokens": 1}}});
    std::fs::write(&settings, config.to_string()).unwrap();
    let sending = {
        let (engine, id) = (engine.clone(), id.clone());
        tokio::spawn(async move { engine.send(&id, "third", vec![]).await })
    };
    super::view_until(&engine, &id, |view| {
        view.run.as_ref().and_then(|run| run.compacting.as_deref()) == Some("threshold")
    })
    .await;
    let picked = tokio::time::timeout(
        Duration::from_secs(6),
        engine.set_model(&id, Some("faux/quick"), None),
    )
    .await
    .expect("model change waited for the blocked prompt")
    .unwrap();
    assert_eq!(picked.model.as_deref(), Some("faux/quick"));
    assert!(sending.await.unwrap().is_err());
    assert_eq!(last_prompt(&engine.chats()[0]), Some("second"));
    engine.send(&id, "third", vec![]).await.unwrap();
    until(&engine, |chats| {
        chats[0].status == Status::Idle && last_prompt(&chats[0]) == Some("third")
    })
    .await;
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn file_search_uses_the_selected_checkout_and_respects_ignores() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("src/Main file.rs"), "").unwrap();
    git(&repo, &["add", "src"]);
    std::fs::write(repo.join(".gitignore"), "*.secret\n").unwrap();
    std::fs::write(repo.join("main.secret"), "").unwrap();
    std::fs::write(repo.join("domain.rs"), "").unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let results = piron_relay_client::Handler::call(
        &engine,
        "search_files",
        json!({"project":repo,"query":"main"}),
    )
    .await
    .unwrap();
    assert_eq!(results, json!(["src/Main file.rs", "domain.rs"]));
    let id = engine.create(&repo).await.unwrap();
    let results = tool(&engine, "search_files", json!({"chat":id,"query":"srMfl"}))
        .await
        .unwrap();
    assert_eq!(results, json!(["src/Main file.rs"]));
}
