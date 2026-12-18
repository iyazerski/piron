use std::os::unix::fs::PermissionsExt;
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
    assert!(tool(&engine, "start_dictation", json!({})).await.is_err());
    // Stand-in for the external Swift executable: echo the request's terms as a transcript.
    let helper = dir.path().join("quill-speech");
    std::fs::write(&helper, r#"#!/usr/bin/env bun
if (process.argv[2] === "install") {
    console.log('{"installed":true}');
} else {
    console.log('{"ready":1}');
    let buffer = Buffer.alloc(0);
    for await (const chunk of Bun.stdin.stream()) {
        buffer = Buffer.concat([buffer,chunk]);
        if (buffer.length < 4) continue;
        const end = buffer.readUInt32BE() + 4;
        if (buffer.length < end) continue;
        const {bytes,sampleRate,vocabulary} = JSON.parse(buffer.subarray(4,end));
        if (buffer.length < end + bytes) continue;
        if (sampleRate !== 16000 || buffer.subarray(end,end+bytes).toString() !== "pcm!") process.exit(1);
        console.log(JSON.stringify({text:JSON.stringify(vocabulary)}));
        buffer = buffer.subarray(end+bytes);
    }
}
"#).unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
    tool(&engine, "set_settings", json!({"dictation": true}))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while tool(&engine, "dictation_status", json!({})).await.unwrap() != "ready" {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let vocabulary = async |target: Value| {
        let session = tool(&engine, "start_dictation", target).await.unwrap();
        let chunk = json!({"session":session, "sequence":0, "data":"cGNtIQ=="});
        tool(&engine, "dictation_audio", chunk.clone())
            .await
            .unwrap();
        assert!(tool(&engine, "dictation_audio", chunk).await.is_err());
        let finish = json!({"session":session,"sequence":1,"sampleRate":16000});
        let result = tool(&engine, "finish_dictation", finish.clone())
            .await
            .unwrap();
        assert!(tool(&engine, "finish_dictation", finish).await.is_err());
        serde_json::from_str::<Vec<String>>(result["text"].as_str().unwrap()).unwrap()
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

    let draft = vocabulary(json!({"project":project})).await;
    assert_eq!(draft, ["Piron", "rune", "happy-dom", "httpx"]);

    std::fs::write(project.join("package.json"), "not JSON").unwrap();
    let chat = vocabulary(json!({"chat":id})).await;
    for term in ["Piron", "rune", "relay.rs", "WebSocket", "GPUI", "Parakeet"] {
        assert!(
            chat.iter().any(|t| t == term),
            "{term} missing from {chat:?}"
        );
    }
    assert!(!chat.iter().any(|t| t == "happy-dom" || t == "Check"));
    assert!(vocabulary(json!({})).await.is_empty());
    let session = tool(&engine, "start_dictation", json!({})).await.unwrap();
    tool(&engine, "set_settings", json!({"dictation": false}))
        .await
        .unwrap();
    assert!(
        tool(
            &engine,
            "dictation_audio",
            json!({"session":session,"sequence":0,"data":"cGNtIQ=="})
        )
        .await
        .is_err()
    );
    engine.shutdown().await.unwrap();
}
