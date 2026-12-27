use std::fs;
use std::time::Duration;

use serde_json::json;

use super::{Tool, engine, tools};

#[tokio::test]
async fn import_status_and_import_chats_index_without_marking_elsewhere() {
    assert!(!Tool::ImportStatus.for_phone());
    assert!(!Tool::ImportChats.for_phone());

    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("repo");
    fs::create_dir_all(&project).unwrap();

    // Seed one Claude Code chat and one Codex chat under the engine's home directory.
    let claude_dir = dir.path().join(".claude/projects/-tmp-repo");
    fs::create_dir_all(&claude_dir).unwrap();
    let claude_id = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    let claude_lines = [
        json!({
            "type": "custom-title",
            "customTitle": "Imported Claude Chat",
            "sessionId": claude_id
        }),
        json!({
            "type": "user",
            "uuid": "u1",
            "parentUuid": null,
            "isSidechain": false,
            "cwd": project,
            "sessionId": claude_id,
            "timestamp": "2026-12-21T10:00:00.000Z",
            "message": { "role": "user", "content": "Hello from Claude" }
        }),
        json!({
            "type": "assistant",
            "uuid": "a1",
            "parentUuid": "u1",
            "isSidechain": false,
            "cwd": project,
            "sessionId": claude_id,
            "timestamp": "2026-12-21T10:00:02.000Z",
            "message": {
                "id": "msg_1",
                "role": "assistant",
                "model": "claude-haiku-5-5",
                "stop_reason": "end_turn",
                "usage": { "input_tokens": 10, "output_tokens": 5 },
                "content": [{ "type": "text", "text": "Hi from Claude!" }]
            }
        }),
    ];
    fs::write(
        claude_dir.join(format!("{claude_id}.jsonl")),
        claude_lines
            .iter()
            .map(|v| serde_json::to_string(v).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .unwrap();

    let codex_dir = dir.path().join(".codex/sessions/2026/12/21");
    fs::create_dir_all(&codex_dir).unwrap();
    let codex_id = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
    let codex_lines = [
        json!({
            "timestamp": "2026-12-21T11:00:00.000Z",
            "type": "session_meta",
            "payload": { "id": codex_id, "cwd": project, "source": "exec" }
        }),
        json!({
            "timestamp": "2026-12-21T11:00:01.000Z",
            "type": "response_item",
            "payload": {
                "type": "message",
                "role": "user",
                "content": [{ "type": "input_text", "text": "Hello from Codex" }]
            }
        }),
        json!({
            "timestamp": "2026-12-21T11:00:02.000Z",
            "type": "response_item",
            "payload": {
                "type": "message",
                "role": "assistant",
                "content": [{ "type": "output_text", "text": "Hi from Codex!" }]
            }
        }),
    ];
    fs::write(
        codex_dir.join(format!("rollout-2026-12-21T11-00-00-{codex_id}.jsonl")),
        codex_lines
            .iter()
            .map(|v| serde_json::to_string(v).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .unwrap();

    let engine = engine(dir.path(), Duration::from_secs(60)).await;

    // 1. Status detects both harnesses with 1 unsynced chat each.
    let status = tools::call(&engine, Tool::ImportStatus, json!({}))
        .await
        .unwrap();
    let harnesses = status["harnesses"].as_array().unwrap();
    assert_eq!(harnesses.len(), 2);
    assert_eq!(harnesses[0]["harness"], "claude");
    assert_eq!(harnesses[0]["unsynced"], 1);
    assert_eq!(harnesses[1]["harness"], "codex");
    assert_eq!(harnesses[1]["unsynced"], 1);

    // 2. Import Claude chats only.
    let res = tools::call(&engine, Tool::ImportChats, json!({ "harness": "claude" }))
        .await
        .unwrap();
    assert_eq!(res["report"]["imported"], 1);
    assert_eq!(res["report"]["failed"], 0);
    assert_eq!(res["harnesses"][0]["unsynced"], 0);
    assert_eq!(res["harnesses"][0]["imported"], 1);
    assert_eq!(res["harnesses"][1]["unsynced"], 1);

    // Wait briefly for watcher to confirm imported chat is not marked open_elsewhere.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let chats = engine.chats();
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].title.as_deref(), Some("Imported Claude Chat"));
    assert!(!chats[0].elsewhere);

    // 3. Re-importing Claude is idempotent.
    let again = tools::call(&engine, Tool::ImportChats, json!({ "harness": "claude" }))
        .await
        .unwrap();
    assert_eq!(again["report"]["imported"], 0);
    assert_eq!(again["report"]["skipped"], 1);

    // 4. Import Codex chats.
    let codex_res = tools::call(&engine, Tool::ImportChats, json!({ "harness": "codex" }))
        .await
        .unwrap();
    assert_eq!(codex_res["report"]["imported"], 1);
    assert_eq!(codex_res["harnesses"][1]["unsynced"], 0);
    assert_eq!(engine.chats().len(), 2);
    assert!(engine.chats().iter().all(|c| !c.elsewhere));

    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn windows_history_uses_the_selected_mount_and_shared_import_ids() {
    let dir = tempfile::tempdir().unwrap();
    let drive = dir.path().join("custom drive");
    let project = drive.join("Projects/My App");
    fs::create_dir_all(&project).unwrap();
    let sessions = drive.join("Users/Alex/.codex/sessions");
    fs::create_dir_all(&sessions).unwrap();
    let source = sessions.join("rollout.jsonl");
    let metadata = json!({"timestamp":"2026-12-21T11:00:00Z","type":"session_meta",
        "payload":{"id":"win-chat","cwd":r"\\?\C:\Projects\My App","source":"cli"}});
    let message = json!({"timestamp":"2026-12-21T11:00:01Z","type":"response_item",
        "payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"hello"}]}});
    let contents = format!("{metadata}\n{message}\n");
    fs::write(&source, &contents).unwrap();
    let peer = json!({
        "homeDir":r"C:\Users\Alex", "claudeDir":r"C:\Users\Alex\.claude",
        "codexDir":r"C:\Users\Alex\.codex",
        "mapping":{"distribution":"Ubuntu", "drives":[["c", drive]]}
    });
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let status = tools::call(&engine, Tool::ImportStatus, json!({"peer":peer}))
        .await
        .unwrap();
    let rows = status["harnesses"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[1]["unsynced"], 0);
    assert_eq!(rows[3]["other"], true);
    assert_eq!(rows[3]["historyDir"], json!(sessions));
    assert_eq!(rows[3]["unsynced"], 1);

    let result = tools::call(
        &engine,
        Tool::ImportChats,
        json!({"harness":"codex","peer":peer,"other":true}),
    )
    .await
    .unwrap();
    assert_eq!(result["report"]["imported"], 1, "{result}");
    assert_eq!(engine.chats()[0].cwd, project.canonicalize().unwrap());
    assert_eq!(fs::read_to_string(source).unwrap(), contents);

    let local = dir.path().join(".codex/sessions");
    fs::create_dir_all(&local).unwrap();
    fs::write(local.join("copy.jsonl"), contents).unwrap();
    let again = tools::call(&engine, Tool::ImportChats, json!({"harness":"codex"}))
        .await
        .unwrap();
    assert_eq!(again["report"]["skipped"], 1);
    assert_eq!(engine.chats().len(), 1);
    engine.shutdown().await.unwrap();
}
