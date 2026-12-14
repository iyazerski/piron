use std::time::Duration;

use piron_engine::engine::Status;
use serde_json::json;

use super::{all_exited, append, engine, git, last_prompt, tool, until, view_until};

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
        json!({"project": repo, "prompt": "hi", "model": "fake/deep", "reasoning": "high"}),
    )
    .await
    .unwrap();
    let id = made["chatId"].as_str().unwrap().to_owned();
    until(&first, |c| {
        c[0].status == Status::Idle && last_prompt(&c[0]) == Some("hi")
    })
    .await;
    let info = json!({"checkout": "local", "branch": "main", "model": "fake/deep",
                      "reasoning": "high", "contextUsage": {"tokens": 1500, "window": 200_000},
                      "spent": {"tokens": 2500, "cost": 0.625}});
    let composer = |engine| tool(engine, "composer_info", json!({"chat": id}));
    assert_eq!(composer(&first).await.unwrap(), info, "as its pi says");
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
            {"id": "fake/deep", "label": "Deep", "reasoningLevels": ["off", "low", "medium", "high", "xhigh"]},
            {"id": "fake/quick", "label": "Quick", "reasoningLevels": ["off"]},
        ])
    );
    assert_eq!(
        models["default"], "fake/deep",
        "the model a new pi starts on"
    );
    let mut changes = engine.subscribe_models();
    let picked = json!({"chatModels": ["fake/quick"]});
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

    let quick = json!({"chat": id, "model": "fake/quick"});
    let saved = tool(&engine, "set_chat_model", quick).await.unwrap();
    assert_eq!(
        saved,
        json!({"model": "fake/quick", "reasoning": "off", "contextUsage": {"tokens": null, "window": 100_000},
               "spent": {"tokens": 2500, "cost": 0.625}}),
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
    let file = dir.path().join(format!("sessions/--fake--/{id}.jsonl"));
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
    let log = std::fs::read_to_string(dir.path().join("pi.log")).unwrap();
    let listing = log.lines().filter(|l| l.ends_with("--no-session")).count();
    assert_eq!(listing, 1, "the models are listed once");
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn terminal_model_changes_refresh_the_catalog_and_an_existing_pi() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let made = tool(
        &engine,
        "create_chat",
        json!({"prompt": "compaction-budget"}),
    )
    .await
    .unwrap();
    let id = made["chatId"].as_str().unwrap().to_owned();
    until(&engine, |chats| chats[0].status == Status::Failed).await;
    let failed = tool(&engine, "chat_view", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        failed["read"]["failure"],
        "Auto-compaction failed: monthly spend limit"
    );
    let original = tool(&engine, "list_models", json!({})).await.unwrap();
    assert_eq!(original["default"], "fake/deep");
    assert_eq!(original["defaultReasoning"], "medium");
    tool(&engine, "set_settings", json!({"guiModel": "fake/quick"}))
        .await
        .unwrap();
    let mut changes = engine.subscribe_models();
    let signed_in = json!([{"provider": "openai", "id": "gpt", "name": "GPT",
                            "reasoning": true, "contextWindow": 300000}]);
    let path = dir.path().join("models.json");
    std::fs::write(&path, serde_json::to_vec(&signed_in).unwrap()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), changes.changed())
        .await
        .unwrap()
        .unwrap();
    let refreshed = tool(&engine, "list_models", json!({})).await.unwrap();
    assert_eq!(refreshed["default"], "openai/gpt");
    assert_eq!(refreshed["models"].as_array().unwrap().len(), 1);
    assert_eq!(refreshed["models"][0]["id"], "openai/gpt");
    let stale = json!({"guiModel": "fake/quick", "sidecarModel": "openai/gpt"});
    tool(&engine, "set_settings", stale).await.unwrap();

    let picked = tool(
        &engine,
        "set_chat_model",
        json!({"chat": id, "model": "openai/gpt"}),
    )
    .await
    .unwrap();
    assert_eq!(picked["model"], "openai/gpt");
    assert_eq!(picked["spent"], json!({"tokens": 2500, "cost": 0.625}));
    engine
        .send(&id, "please continue", Vec::new())
        .await
        .unwrap();
    until(&engine, |chats| {
        chats[0].status == Status::Idle && last_prompt(&chats[0]) == Some("please continue")
    })
    .await;
    assert_eq!(
        engine.composer(&id).await.unwrap().model.as_deref(),
        Some("openai/gpt")
    );

    std::fs::write(
        dir.path().join("settings.json"),
        r#"{"defaultThinkingLevel":"high"}"#,
    )
    .unwrap();
    let defaults = tool(&engine, "list_models", json!({})).await.unwrap();
    assert_eq!(defaults["defaultReasoning"], "high");

    for file in ["auth.json", "settings.json"] {
        let mut changes = engine.subscribe_models();
        let temporary = dir.path().join("replacement.json");
        std::fs::write(&temporary, r#"{"defaultThinkingLevel":null}"#).unwrap();
        std::fs::rename(temporary, dir.path().join(file)).unwrap();
        tokio::time::timeout(Duration::from_secs(5), changes.changed())
            .await
            .unwrap()
            .unwrap();
        tool(&engine, "list_models", json!({})).await.unwrap();
    }
    let mut changes = engine.subscribe_models();
    std::fs::remove_file(&path).unwrap();
    tokio::time::timeout(Duration::from_secs(5), changes.changed())
        .await
        .unwrap()
        .unwrap();
    let signed_out = tool(&engine, "list_models", json!({})).await.unwrap();
    assert_eq!(signed_out["default"], "fake/deep");
    assert_eq!(
        signed_out["defaultReasoning"], "medium",
        "pi may omit its thinking level"
    );
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_provider_unblocks_compaction_before_prompt_acceptance() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let made = tool(&engine, "create_chat", json!({"prompt": "hi"}))
        .await
        .unwrap();
    let id = made["chatId"].as_str().unwrap().to_owned();
    until(&engine, |chats| chats[0].status == Status::Idle).await;
    let sending = {
        let (engine, id) = (engine.clone(), id.clone());
        tokio::spawn(async move { engine.send(&id, "compact-before-prompt", Vec::new()).await })
    };
    let compacting = view_until(&engine, &id, |view| {
        view.run
            .as_ref()
            .is_some_and(|run| run.compacting.is_some())
    })
    .await;
    assert_eq!(compacting.chat.status, Status::Working);
    assert_eq!(
        compacting.run.unwrap().compacting.as_deref(),
        Some("threshold")
    );
    let signed_in = json!([{"provider":"openai", "id":"gpt", "name":"GPT",
                           "reasoning":true, "contextWindow":300000}]);
    std::fs::write(
        dir.path().join("models.json"),
        serde_json::to_vec(&signed_in).unwrap(),
    )
    .unwrap();
    let picked = tokio::time::timeout(
        Duration::from_secs(3),
        tool(
            &engine,
            "set_chat_model",
            json!({"chat":id, "model":"openai/gpt"}),
        ),
    )
    .await;
    if picked.is_err() {
        engine.shutdown().await.unwrap();
        let _ = sending.await;
        panic!("model change waited for the blocked prompt");
    }
    assert_eq!(picked.unwrap().unwrap()["model"], "openai/gpt");
    assert!(
        sending.await.unwrap().is_err(),
        "the unaccepted message must be available for retry"
    );
    assert_ne!(
        last_prompt(&engine.chats()[0]),
        Some("compact-before-prompt")
    );
    engine
        .send(&id, "please continue", Vec::new())
        .await
        .unwrap();
    until(&engine, |chats| {
        chats[0].status == Status::Idle && last_prompt(&chats[0]) == Some("please continue")
    })
    .await;
    assert_eq!(
        engine.composer(&id).await.unwrap().model.as_deref(),
        Some("openai/gpt")
    );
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
    let results = tool(
        &engine,
        "search_files",
        json!({"project":repo,"query":"main"}),
    )
    .await
    .unwrap();
    assert_eq!(results, json!(["src/Main file.rs", "domain.rs"]));
    let id = engine.create(&repo).await.unwrap();
    let results = tool(&engine, "search_files", json!({"chat":id,"query":"src/"}))
        .await
        .unwrap();
    assert_eq!(results, json!(["src/Main file.rs"]));
}
