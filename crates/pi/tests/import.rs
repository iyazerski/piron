use std::fs;
use std::path::Path;

use piron_pi::import::{Harness, Roots, imported_session_id, prepare_import, status};
use piron_pi::session::Summary;
use piron_pi::transcript::{Part, Role, Tail, Transcripts, Window};
use rustc_hash::FxHashSet;
use serde_json::json;
use tempfile::tempdir;

const TINY_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn write_jsonl(path: &Path, records: &[serde_json::Value]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut body = String::new();
    for rec in records {
        body.push_str(&serde_json::to_string(rec).unwrap());
        body.push('\n');
    }
    fs::write(path, body).unwrap();
}

#[test]
fn claude_import_covers_tools_images_commands_compaction_and_skips_subagents() {
    let dir = tempdir().unwrap();
    let claude_dir = dir.path().join(".claude");
    let sessions_dir = dir.path().join("pi-sessions");
    let project_dir = claude_dir.join("projects/-tmp-demo");

    // 1. Main session with title, image, command, split assistant chunks, tool_use, compaction, and dangling tool call.
    let main_id = "11111111-1111-1111-1111-111111111111";
    write_jsonl(
        &project_dir.join(format!("{main_id}.jsonl")),
        &[
            json!({
                "type": "custom-title",
                "customTitle": "Claude Full Demo",
                "sessionId": main_id
            }),
            json!({
                "type": "user",
                "uuid": "u1",
                "parentUuid": null,
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:00:00.000Z",
                "message": {
                    "role": "user",
                    "content": [
                        { "type": "text", "text": "Inspect this image" },
                        { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": TINY_PNG_B64 } }
                    ]
                }
            }),
            // Meta image reminder should be skipped, but tree chain must stay intact.
            json!({
                "type": "user",
                "uuid": "u1-meta",
                "parentUuid": "u1",
                "isMeta": true,
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:00:00.100Z",
                "message": { "role": "user", "content": [{ "type": "text", "text": "[Image: source: /tmp/x]" }] }
            }),
            // Attachment node in tree chain.
            json!({
                "type": "attachment",
                "uuid": "att1",
                "parentUuid": "u1-meta",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:00:00.200Z"
            }),
            // Split assistant response with empty thinking + tool_use sharing message.id.
            json!({
                "type": "assistant",
                "uuid": "a1-think",
                "parentUuid": "att1",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:00:01.000Z",
                "message": {
                    "id": "msg_1",
                    "role": "assistant",
                    "model": "claude-haiku-5-5",
                    "stop_reason": "tool_use",
                    "usage": { "input_tokens": 100, "output_tokens": 20 },
                    "content": [{ "type": "thinking", "thinking": "", "signature": "opaque" }]
                }
            }),
            json!({
                "type": "assistant",
                "uuid": "a1-tool",
                "parentUuid": "a1-think",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:00:01.500Z",
                "message": {
                    "id": "msg_1",
                    "role": "assistant",
                    "model": "claude-haiku-5-5",
                    "stop_reason": "tool_use",
                    "usage": { "input_tokens": 100, "output_tokens": 50 },
                    "content": [{
                        "type": "tool_use",
                        "id": "toolu_1",
                        "name": "Read",
                        "input": { "file_path": "/tmp/demo/hello.txt" }
                    }]
                }
            }),
            json!({
                "type": "user",
                "uuid": "tr1",
                "parentUuid": "a1-tool",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:00:02.000Z",
                "message": {
                    "role": "user",
                    "content": [{
                        "type": "tool_result",
                        "tool_use_id": "toolu_1",
                        "content": "hello world"
                    }]
                }
            }),
            // A parallel call written after the first result. Nothing below links back to tr1.
            json!({
                "type": "assistant",
                "uuid": "a1-tool2",
                "parentUuid": "a1-tool",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:00:02.100Z",
                "message": {
                    "id": "msg_1",
                    "role": "assistant",
                    "model": "claude-haiku-5-5",
                    "stop_reason": "tool_use",
                    "usage": { "input_tokens": 100, "output_tokens": 60 },
                    "content": [{
                        "type": "tool_use",
                        "id": "toolu_2",
                        "name": "Read",
                        "input": { "file_path": "/tmp/demo/bye.txt" }
                    }]
                }
            }),
            json!({
                "type": "user",
                "uuid": "tr2",
                "parentUuid": "a1-tool2",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:00:02.200Z",
                "message": {
                    "role": "user",
                    "content": [{ "type": "tool_result", "tool_use_id": "toolu_2", "content": "goodbye" }]
                }
            }),
            json!({
                "type": "assistant",
                "uuid": "a2",
                "parentUuid": "tr2",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:00:03.000Z",
                "message": {
                    "id": "msg_2",
                    "role": "assistant",
                    "model": "claude-haiku-5-5",
                    "stop_reason": "end_turn",
                    "usage": { "input_tokens": 150, "output_tokens": 10 },
                    "content": [
                        { "type": "thinking", "thinking": "Looks red.", "signature": "sig_drop" },
                        { "type": "text", "text": "Red" }
                    ]
                }
            }),
            // Compaction boundary linked via logicalParentUuid.
            json!({
                "type": "system",
                "subtype": "compact_boundary",
                "uuid": "cb1",
                "parentUuid": null,
                "logicalParentUuid": "a2",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:01:00.000Z",
                "compactMetadata": { "preTokens": 12000 }
            }),
            json!({
                "type": "user",
                "uuid": "cs1",
                "parentUuid": "cb1",
                "isCompactSummary": true,
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:01:00.100Z",
                "message": {
                    "role": "user",
                    "content": "<system-reminder>ignore</system-reminder>Summary: talked about red image."
                }
            }),
            // Local /compact echo should be ignored.
            json!({
                "type": "user",
                "uuid": "lc1",
                "parentUuid": "cs1",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:01:00.200Z",
                "message": {
                    "role": "user",
                    "content": "<command-name>/compact</command-name><command-args></command-args>"
                }
            }),
            json!({
                "type": "user",
                "uuid": "lc2",
                "parentUuid": "lc1",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:01:00.300Z",
                "message": {
                    "role": "user",
                    "content": "<local-command-stdout>Compacted</local-command-stdout>"
                }
            }),
            // Custom slash command invocation.
            json!({
                "type": "user",
                "uuid": "u2",
                "parentUuid": "lc2",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:02:00.000Z",
                "message": {
                    "role": "user",
                    "content": "<command-message>greet</command-message>\n<command-name>/greet</command-name>\n<command-args>Piron</command-args>"
                }
            }),
            // Dangling tool call at end of chat should get a synthesized error toolResult.
            json!({
                "type": "assistant",
                "uuid": "a3",
                "parentUuid": "u2",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:02:05.000Z",
                "message": {
                    "id": "msg_3",
                    "role": "assistant",
                    "model": "claude-haiku-5-5",
                    "stop_reason": "tool_use",
                    "usage": { "input_tokens": 50, "output_tokens": 15 },
                    "content": [{
                        "type": "tool_use",
                        "id": "toolu_dangling",
                        "name": "Bash",
                        "input": { "command": "echo hi" }
                    }]
                }
            }),
            // Claude Code's own error notice must not become the chat's model.
            json!({
                "type": "assistant",
                "uuid": "a4",
                "parentUuid": "a3",
                "isSidechain": false,
                "cwd": "/tmp/demo",
                "sessionId": main_id,
                "timestamp": "2026-12-21T10:02:06.000Z",
                "message": {
                    "id": "msg_4",
                    "role": "assistant",
                    "model": "<synthetic>",
                    "content": [{ "type": "text", "text": "API Error" }]
                }
            }),
        ],
    );

    // 2. Subagent file inside <session>/subagents/ must be ignored.
    write_jsonl(
        &project_dir.join(format!("{main_id}/subagents/agent-abc.jsonl")),
        &[json!({
            "type": "user",
            "uuid": "sub1",
            "isSidechain": true,
            "cwd": "/tmp/demo",
            "sessionId": main_id,
            "timestamp": "2026-12-21T10:00:05.000Z",
            "message": { "role": "user", "content": "Subagent task" }
        })],
    );

    // 3. Empty/metadata-only file must be ignored.
    write_jsonl(
        &project_dir.join("22222222-2222-2222-2222-222222222222.jsonl"),
        &[json!({ "type": "queue-operation", "operation": "enqueue" })],
    );

    let roots = Roots {
        mapping: None,
        claude_dir,
        codex_dir: dir.path().join(".codex"),
        home_dir: dir.path().to_owned(),
    };

    let mut existing = FxHashSet::default();
    let before = status(&roots, &existing);
    assert_eq!(before[0].harness, Harness::Claude);
    assert!(before[0].detected);
    assert_eq!(before[0].total, 1);
    assert_eq!(before[0].unsynced, 1);
    assert!(!before[1].detected);

    let prepared = prepare_import(
        &roots,
        Harness::Claude,
        &sessions_dir,
        existing.clone(),
        &[],
    );
    assert_eq!(prepared.staged.len(), 1);
    assert_eq!(prepared.report.failed, 0);

    let staged = prepared.staged.into_iter().next().unwrap();
    let expected_id = imported_session_id(Harness::Claude, main_id);
    assert_eq!(staged.id, expected_id);
    staged.temp.persist_noclobber(&staged.target).unwrap();
    existing.insert(staged.id);

    // Verify Piron's session Summary and Transcript parse the imported file cleanly.
    let summary = Summary::read(&staged.target).unwrap().unwrap();
    assert_eq!(summary.id, expected_id);
    assert_eq!(summary.cwd, Path::new("/tmp/demo"));
    assert_eq!(summary.title.as_deref(), Some("Claude Full Demo"));
    assert_eq!(summary.first_prompt.as_deref(), Some("Inspect this image"));
    assert_eq!(summary.model.as_deref(), Some("anthropic/claude-haiku-5-5"));

    let mut transcript = Transcripts::default();
    let page = transcript
        .page(Some(&staged.target), &Tail::default(), &Window::Latest(50))
        .unwrap();
    assert_eq!(transcript.details(&staged.target).unwrap().compactions, 1);
    assert!(page.messages.iter().any(|m| {
        m.role == Role::User
            && m.parts.iter().any(|p| matches!(p, Part::Image { .. }))
            && m.parts
                .iter()
                .any(|p| matches!(p, Part::Text { text } if text.contains("Inspect this image")))
    }));
    assert!(page.messages.iter().any(|m| {
        m.role == Role::User
            && m.parts
                .iter()
                .any(|p| matches!(p, Part::Text { text } if text == "/greet Piron"))
    }));
    assert!(page.messages.iter().any(|m| {
        m.role == Role::Assistant
            && m.parts.iter().any(|p| {
                matches!(
                    p,
                    Part::Tool {
                        name,
                        subject: Some(subj),
                        ..
                    } if name == "Read" && subj == "/tmp/demo/hello.txt"
                )
            })
    }));
    // Verify image and synthesized dangling tool output are readable.
    let user_img_msg = page
        .messages
        .iter()
        .find(|m| m.parts.iter().any(|p| matches!(p, Part::Image { .. })))
        .unwrap();
    let img = transcript
        .image(&staged.target, &user_img_msg.id, 0)
        .unwrap()
        .unwrap();
    assert_eq!(img.mime_type, "image/png");
    assert_eq!(img.data, TINY_PNG_B64);

    for (id, output) in [("toolu_1", "hello world"), ("toolu_2", "goodbye")] {
        let result = transcript.tool(&staged.target, id).unwrap().unwrap();
        assert_eq!(result.text, output);
    }
    let dangling_out = transcript
        .tool(&staged.target, "toolu_dangling")
        .unwrap()
        .unwrap();
    assert!(dangling_out.text.contains("did not complete"));

    // Re-checking status now reports 0 unsynced and 1 imported.
    let after = status(&roots, &existing);
    assert_eq!(after[0].total, 1);
    assert_eq!(after[0].imported, 1);
    assert_eq!(after[0].unsynced, 0);
}

#[test]
fn codex_config_without_history_reports_the_missing_sessions_folder() {
    let dir = tempdir().unwrap();
    let roots = Roots {
        mapping: None,
        home_dir: dir.path().into(),
        claude_dir: dir.path().join(".claude"),
        codex_dir: dir.path().join("custom-codex"),
    };
    fs::create_dir(&roots.codex_dir).unwrap();
    let sources = status(&roots, &FxHashSet::default());
    let codex = sources
        .iter()
        .find(|s| s.harness == Harness::Codex)
        .unwrap();
    assert!(codex.detected);
    assert_eq!(codex.total, 0);
    assert_eq!(codex.history_dir, roots.codex_dir.join("sessions"));
    assert_eq!(
        codex.history_error.as_deref(),
        Some("History folder not found.")
    );
}

#[test]
fn codex_import_covers_tools_images_reasoning_compaction_and_skips_subagents() {
    let dir = tempdir().unwrap();
    let codex_dir = dir.path().join(".codex");
    let sessions_dir = dir.path().join("pi-sessions");
    let day_dir = codex_dir.join("sessions/2026/12/21");

    let main_id = "01a29891-75e4-73b0-a997-08fec3187b87";
    write_jsonl(
        &day_dir.join(format!("rollout-2026-12-21T13-00-00-{main_id}.jsonl")),
        &[
            json!({
                "timestamp": "2026-12-21T12:00:00.000Z",
                "type": "session_meta",
                "payload": {
                    "id": main_id,
                    "timestamp": "2026-12-21T12:00:00.000Z",
                    "cwd": "/tmp/codex-demo",
                    "source": "exec"
                }
            }),
            // A forked chat repeats its parent's metadata.
            json!({
                "timestamp": "2026-12-21T12:00:00.050Z",
                "type": "session_meta",
                "payload": { "id": "parent", "cwd": "/tmp/parent", "source": "exec" }
            }),
            json!({
                "timestamp": "2026-12-21T12:00:00.100Z",
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "developer",
                    "content": [{ "type": "input_text", "text": "System prompt" }]
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:00:00.200Z",
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "user",
                    "content": [{ "type": "input_text", "text": "<environment_context>\n<cwd>/tmp/codex-demo</cwd>\n</environment_context>" }]
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:00:00.300Z",
                "type": "turn_context",
                "payload": {
                    "cwd": "/tmp/codex-demo",
                    "model": "gpt-6-luna",
                    "effort": "medium"
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:00:01.000Z",
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "user",
                    "content": [
                        { "type": "input_text", "text": "<image name=[Image #1] path=\"/tmp/red.png\">" },
                        { "type": "input_image", "image_url": format!("data:image/png;base64,{TINY_PNG_B64}") },
                        { "type": "input_text", "text": "</image>" },
                        { "type": "input_text", "text": "Check this image and run ls" }
                    ]
                }
            }),
            // Auto-injected skill body should be ignored.
            json!({
                "timestamp": "2026-12-21T12:00:01.100Z",
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "user",
                    "content": [{ "type": "input_text", "text": "<skill>\n<name>hello</name>\n</skill>" }]
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:00:02.000Z",
                "type": "response_item",
                "payload": {
                    "type": "reasoning",
                    "summary": [{ "type": "summary_text", "text": "Checking files first." }],
                    "encrypted_content": "opaque"
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:00:02.100Z",
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call",
                    "call_id": "call_1",
                    "name": "exec",
                    "input": "await tools.exec_command({cmd: \"ls\"})"
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:00:02.500Z",
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call_output",
                    "call_id": "call_1",
                    "output": [
                        { "type": "input_text", "text": "Output:\n" },
                        { "type": "input_text", "text": "hello.txt\n" }
                    ]
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:00:03.000Z",
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "assistant",
                    "phase": "final_answer",
                    "content": [{ "type": "output_text", "text": "It is red and hello.txt exists." }]
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:00:03.100Z",
                "type": "event_msg",
                "payload": {
                    "type": "token_count",
                    "info": {
                        "last_token_usage": {
                            "input_tokens": 1000,
                            "cached_input_tokens": 200,
                            "output_tokens": 50,
                            "total_tokens": 1050
                        }
                    }
                }
            }),
            // Duplicate handoff assistant turn right before compacted entry should be dropped.
            json!({
                "timestamp": "2026-12-21T12:01:00.000Z",
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "assistant",
                    "phase": "final_answer",
                    "content": [{ "type": "output_text", "text": "## Handoff summary\n- Red image checked." }]
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:01:00.100Z",
                "type": "compacted",
                "payload": {
                    "message": "Another language model started to solve this problem... use the information in this summary to assist with your own analysis:\n## Handoff summary\n- Red image checked."
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:02:00.000Z",
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "user",
                    "content": [{ "type": "input_text", "text": "Thanks!" }]
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:02:01.000Z",
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "assistant",
                    "phase": "final_answer",
                    "content": [{ "type": "output_text", "text": "You're welcome." }]
                }
            }),
        ],
    );

    // Subagent rollout (source is an object) must be skipped.
    let sub_id = "01a29891-0000-7000-8000-000000000001";
    write_jsonl(
        &day_dir.join(format!("rollout-2026-12-21T13-01-00-{sub_id}.jsonl")),
        &[
            json!({
                "timestamp": "2026-12-21T12:01:00.000Z",
                "type": "session_meta",
                "payload": {
                    "id": sub_id,
                    "cwd": "/tmp/codex-demo",
                    "source": { "subagent": { "parent_thread_id": main_id } }
                }
            }),
            json!({
                "timestamp": "2026-12-21T12:01:01.000Z",
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "user",
                    "content": [{ "type": "input_text", "text": "Subagent work" }]
                }
            }),
        ],
    );

    write_jsonl(
        &codex_dir.join("session_index.jsonl"),
        &[
            json!({"id": "01a29891-75e4-73b0-a997-08fec3187b87", "thread_name": "Initial name", "updated_at": "2026-12-21T12:00:00Z"}),
            json!({"id": "01a29891-75e4-73b0-a997-08fec3187b87", "thread_name": "Inspect image and files", "updated_at": "2026-12-21T12:05:00Z"}),
        ],
    );

    let roots = Roots {
        mapping: None,
        claude_dir: dir.path().join(".claude"),
        codex_dir,
        home_dir: dir.path().to_owned(),
    };

    let mut existing = FxHashSet::default();
    let before = status(&roots, &existing);
    assert_eq!(before[1].harness, Harness::Codex);
    assert!(before[1].detected);
    assert_eq!(before[1].total, 1);
    assert_eq!(before[1].unsynced, 1);

    let prepared = prepare_import(&roots, Harness::Codex, &sessions_dir, existing.clone(), &[]);
    assert_eq!(prepared.staged.len(), 1);
    assert_eq!(prepared.report.failed, 0);

    let staged = prepared.staged.into_iter().next().unwrap();
    staged.temp.persist_noclobber(&staged.target).unwrap();
    existing.insert(staged.id.clone());

    let summary = Summary::read(&staged.target).unwrap().unwrap();
    assert_eq!(summary.cwd, Path::new("/tmp/codex-demo"));
    assert_eq!(summary.title.as_deref(), Some("Inspect image and files"));
    assert_eq!(
        summary.first_prompt.as_deref(),
        Some("Check this image and run ls")
    );
    assert_eq!(summary.thinking.as_deref(), Some("medium"));
    assert_eq!(summary.model.as_deref(), Some("openai-codex/gpt-6-luna"));

    let mut transcript = Transcripts::default();
    let page = transcript
        .page(Some(&staged.target), &Tail::default(), &Window::Latest(50))
        .unwrap();
    assert_eq!(transcript.details(&staged.target).unwrap().compactions, 1);
    // Duplicate handoff assistant turn must have been popped.
    assert!(!page.messages.iter().any(|m| {
        m.role == Role::Assistant
            && m.parts
                .iter()
                .any(|p| matches!(p, Part::Text { text } if text.contains("## Handoff summary")))
    }));
    // Image, reasoning, and tool call all preserved.
    let img_msg = page
        .messages
        .iter()
        .find(|m| m.parts.iter().any(|p| matches!(p, Part::Image { .. })))
        .unwrap();
    let img = transcript
        .image(&staged.target, &img_msg.id, 0)
        .unwrap()
        .unwrap();
    assert_eq!(img.data, TINY_PNG_B64);

    assert!(page.messages.iter().any(|m| {
        m.role == Role::Assistant
            && m.parts
                .iter()
                .any(|p| matches!(p, Part::Thinking { text } if text == "Checking files first."))
            && m.parts
                .iter()
                .any(|p| matches!(p, Part::Tool { name, .. } if name == "exec"))
    }));
    let out = transcript.tool(&staged.target, "call_1").unwrap().unwrap();
    assert!(out.text.contains("hello.txt"));
}

#[cfg(unix)]
#[test]
fn same_project_across_claude_codex_and_piron_unifies_cwd() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let real_repo = dir.path().join("real-repo");
    let link_repo = dir.path().join("link-repo");
    fs::create_dir_all(real_repo.join(".git/worktrees/wt1")).unwrap();
    symlink(&real_repo, &link_repo).unwrap();

    let claude_dir = dir.path().join(".claude");
    let codex_dir = dir.path().join(".codex");
    let sessions_dir = dir.path().join("pi-sessions");

    // Claude session using canonical real_repo with a trailing slash.
    let claude_proj = claude_dir.join("projects/-repo");
    let claude_cwd = format!("{}/", real_repo.display());
    write_jsonl(
        &claude_proj.join("c1.jsonl"),
        &[
            json!({
                "type": "user",
                "uuid": "u1",
                "parentUuid": null,
                "sessionId": "c1",
                "cwd": claude_cwd,
                "timestamp": "2026-12-21T12:00:00Z",
                "message": {"role": "user", "content": "Hello from Claude"}
            }),
            json!({
                "type": "assistant",
                "uuid": "a1",
                "parentUuid": "u1",
                "sessionId": "c1",
                "cwd": claude_cwd,
                "timestamp": "2026-12-21T12:00:01Z",
                "message": {"id": "m1", "role": "assistant", "model": "claude-haiku-5-5", "stop_reason": "end_turn", "content": [{"type": "text", "text": "Hi"}]}
            }),
        ],
    );

    // Claude session inside a Claude-managed worktree: <repo>/.claude/worktrees/feat
    let claude_wt = real_repo.join(".claude/worktrees/feat");
    write_jsonl(
        &claude_proj.join("c2.jsonl"),
        &[
            json!({
                "type": "user",
                "uuid": "u1",
                "parentUuid": null,
                "sessionId": "c2",
                "cwd": claude_wt.to_string_lossy(),
                "timestamp": "2026-12-21T12:01:00Z",
                "message": {"role": "user", "content": "From Claude worktree"}
            }),
            json!({
                "type": "assistant",
                "uuid": "a1",
                "parentUuid": "u1",
                "sessionId": "c2",
                "cwd": claude_wt.to_string_lossy(),
                "timestamp": "2026-12-21T12:01:01Z",
                "message": {"id": "m2", "role": "assistant", "model": "claude-haiku-5-5", "stop_reason": "end_turn", "content": [{"type": "text", "text": "Done"}]}
            }),
        ],
    );

    // Codex session using the symlink path.
    let codex_day = codex_dir.join("sessions/2026/12/21");
    write_jsonl(
        &codex_day.join("rollout-2026-12-21T12-02-00-01a29891-75e4-73b0-a997-08fec3187b01.jsonl"),
        &[
            json!({"timestamp": "2026-12-21T12:02:00Z", "type": "session_meta", "payload": {"id": "01a29891-75e4-73b0-a997-08fec3187b01", "cwd": link_repo.to_string_lossy()}}),
            json!({"timestamp": "2026-12-21T12:02:01Z", "type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "Hello from Codex"}]}}),
            json!({"timestamp": "2026-12-21T12:02:02Z", "type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Hi"}]}}),
        ],
    );

    // Codex session inside a Codex-managed worktree pointing back to real_repo.
    let codex_wt = codex_dir.join("worktrees/abc/real-repo");
    fs::create_dir_all(&codex_wt).unwrap();
    fs::write(
        codex_wt.join(".git"),
        format!("gitdir: {}/.git/worktrees/wt1\n", real_repo.display()),
    )
    .unwrap();
    write_jsonl(
        &codex_day.join("rollout-2026-12-21T12-03-00-01a29891-75e4-73b0-a997-08fec3187b02.jsonl"),
        &[
            json!({"timestamp": "2026-12-21T12:03:00Z", "type": "session_meta", "payload": {"id": "01a29891-75e4-73b0-a997-08fec3187b02", "cwd": codex_wt.to_string_lossy()}}),
            json!({"timestamp": "2026-12-21T12:03:01Z", "type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "From Codex worktree"}]}}),
            json!({"timestamp": "2026-12-21T12:03:02Z", "type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Done"}]}}),
        ],
    );

    let roots = Roots {
        mapping: None,
        claude_dir,
        codex_dir,
        home_dir: dir.path().to_owned(),
    };

    // Piron already has this project open via the symlink path: all 4 imported chats must adopt it.
    let known = vec![link_repo.clone()];
    let existing = FxHashSet::default();
    let claude = prepare_import(
        &roots,
        Harness::Claude,
        &sessions_dir,
        existing.clone(),
        &known,
    );
    let codex = prepare_import(
        &roots,
        Harness::Codex,
        &sessions_dir,
        existing.clone(),
        &known,
    );
    assert_eq!(claude.staged.len(), 2);
    assert_eq!(codex.staged.len(), 2);

    for staged in claude.staged.into_iter().chain(codex.staged) {
        staged.temp.persist_noclobber(&staged.target).unwrap();
        let summary = Summary::read(&staged.target).unwrap().unwrap();
        assert_eq!(summary.cwd, link_repo);
    }
}
