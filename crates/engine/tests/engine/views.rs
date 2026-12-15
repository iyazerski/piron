use std::time::Duration;

use piron_engine::engine::Status;
use serde_json::{Value, json};

use super::{append, engine, last_reply, tool, until};

#[tokio::test(flavor = "multi_thread")]
async fn chat_view_refreshes_when_thinking_visibility_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions/--app--/s1.jsonl");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let header = json!({"type": "session", "version": 3, "id": "s1", "timestamp": "2026-05-01T10:00:00.000Z", "cwd": dir.path()});
    std::fs::write(&path, format!("{header}\n")).unwrap();
    append(
        &path,
        &json!({
            "type": "message", "id": "a", "parentId": null, "timestamp": "2026-05-01T10:00:01.000Z",
            "message": {"role": "assistant", "timestamp": 1, "stopReason": "stop", "content": [
                {"type": "thinking", "thinking": "hmm"}, {"type": "text", "text": "Done"}
            ]}
        }),
    );
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let hidden = tool(&engine, "chat_view", json!({"chat": "s1"}))
        .await
        .unwrap();
    assert_eq!(
        hidden["read"]["messages"][0]["parts"],
        json!([{"kind": "text", "text": "Done"}])
    );

    let args = json!({"chat": "s1", "known": hidden["version"], "thinking": true});
    let shown = tool(&engine, "chat_view", args).await.unwrap();
    assert_eq!(shown["read"]["messages"][0]["parts"][0]["kind"], "thinking");
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_extensions_dialog_waits_for_an_answer() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(dir.path()).await.unwrap();

    engine.send(&id, "ask", Vec::new()).await.unwrap();
    until(&engine, |c| c[0].status == Status::AwaitingInput).await;
    let view = tool(&engine, "chat_view", json!({"chat": id}))
        .await
        .unwrap();
    let question = engine.question(&id).unwrap().id;
    assert_eq!(view["chat"]["status"], "awaitingInput");
    assert_eq!(
        view["read"]["pendingInput"],
        json!({"id": question, "dialog": "select", "title": "Pick one", "message": null,
               "options": ["red", "blue"], "prefill": null})
    );
    let wrong = json!({"chat": id, "id": question, "value": "green"});
    let refused = tool(&engine, "respond_to_input", wrong).await.unwrap_err();
    assert!(refused.to_string().contains("options"), "{refused:#}");
    let answer = json!({"chat": id, "id": question, "value": "blue"});
    tool(&engine, "respond_to_input", answer.clone())
        .await
        .unwrap();
    assert_eq!(last_reply(&engine, &id).await, "You picked blue.");
    let again = tool(&engine, "respond_to_input", answer).await.unwrap_err();
    assert!(
        again.to_string().contains("no such open question"),
        "{again:#}"
    );

    engine.send(&id, "ask", Vec::new()).await.unwrap();
    until(&engine, |c| c[0].status == Status::AwaitingInput).await;
    engine.interrupt(&id).await.unwrap();
    until(&engine, |c| c[0].status == Status::Idle).await;
    assert!(engine.question(&id).is_none());

    engine.send(&id, "ask-briefly", Vec::new()).await.unwrap();
    until(&engine, |c| c[0].status == Status::AwaitingInput).await;
    assert_eq!(last_reply(&engine, &id).await, "You picked nothing.");
    assert_eq!(engine.question(&id), None);
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_details_show_the_providers_quota() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(dir.path()).await.unwrap();

    engine.send(&id, "quota", Vec::new()).await.unwrap();
    last_reply(&engine, &id).await;
    let details = tool(&engine, "chat_details", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        details["quota"],
        json!([
            {"label": "5h", "used": 0.0, "resetsAt": null},
            {"label": "Week", "used": 0.25, "resetsAt": 4102444800000_i64},
        ])
    );
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_details_show_pr_states_from_github() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(dir.path()).await.unwrap();

    engine.send(&id, "prs", Vec::new()).await.unwrap();
    last_reply(&engine, &id).await;
    let details = tool(&engine, "chat_details", json!({"chat": id}))
        .await
        .unwrap();
    let states: Vec<_> = details["pullRequests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pr| (pr["label"].as_str().unwrap(), pr["state"].clone()))
        .collect();
    assert_eq!(
        states,
        [
            ("acme/repo #7", json!("merged")),
            ("acme/repo #8", json!("draft")),
            ("acme/repo #9", json!(null)),
            ("acme/web #3", json!(null)),
        ],
        "gh failures and Bitbucket PRs show no state"
    );
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn dictation_uses_only_the_selected_project_and_chat() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Piron");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(
        project.join("Cargo.toml"),
        r#"
        [package]
        name = "piron"
        [workspace.dependencies]
        rune = { git = "https://example.org/private" }
    "#,
    )
    .unwrap();
    std::fs::write(
        project.join("package.json"),
        r#"{"dependencies":{"@org/happy-dom":"1"}}"#,
    )
    .unwrap();
    std::fs::write(
        project.join("pyproject.toml"),
        "[project]\ndependencies = ['httpx>=1']",
    )
    .unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let vocabulary = |result: Value| {
        let response: Value = serde_json::from_str(result["text"].as_str().unwrap()).unwrap();
        serde_json::from_value::<Vec<String>>(response["vocabulary"].clone()).unwrap()
    };
    let id = engine.create(&project).await.unwrap();
    engine
        .send(
            &id,
            "Check `src/relay.rs` and WebSocket for GPUI and Parakeet",
            Vec::new(),
        )
        .await
        .unwrap();
    last_reply(&engine, &id).await;

    let result = tool(
        &engine,
        "polish_dictation",
        json!({"project": project, "text": "uh fix room"}),
    )
    .await
    .unwrap();
    let draft = vocabulary(result);
    assert_eq!(draft, ["Piron", "rune", "happy-dom", "httpx"]);

    std::fs::write(project.join("package.json"), "not JSON").unwrap();
    let result = tool(
        &engine,
        "polish_dictation",
        json!({"chat": id, "text": "uh fix room"}),
    )
    .await
    .unwrap();
    let chat = vocabulary(result);
    for term in ["Piron", "rune", "relay.rs", "WebSocket", "GPUI", "Parakeet"] {
        assert!(
            chat.iter().any(|t| t == term),
            "{term} missing from {chat:?}"
        );
    }
    assert!(!chat.iter().any(|t| t == "happy-dom" || t == "Check"));
    let result = tool(&engine, "polish_dictation", json!({"text": "uh fix room"}))
        .await
        .unwrap();
    assert!(vocabulary(result).is_empty());
    engine.shutdown().await.unwrap();
}
