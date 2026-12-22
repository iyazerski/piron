use std::io::Write;
use std::path::Path;

use piron_pi::live::Live;
use piron_pi::transcript::{MessageStatus, Page, Part, Role, Tail, ToolState, Transcripts, Window};
use piron_pi::{Event, Image};
use serde_json::{Value, json};

const HEADER: &str = r#"{"type":"session","version":3,"id":"s1","timestamp":"2026-05-01T10:00:00.000Z","cwd":"/tmp"}"#;

fn streaming_tail(messages: impl IntoIterator<Item = Value>, streaming: Value) -> Live {
    let mut live = Live::new();
    for message in messages {
        live.apply(Event::MessageEnd { message });
    }
    live.apply(Event::MessageStart { message: streaming });
    live
}

fn append(path: &Path, entries: &[Value]) {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for entry in entries {
        writeln!(file, "{entry}").unwrap();
    }
}

fn message(id: &str, parent: Option<&str>, message: Value) -> Value {
    json!({
        "type": "message", "id": id, "parentId": parent,
        "timestamp": "2026-05-01T10:00:00.000Z", "message": message,
    })
}

fn user(text: &str, time: i64) -> Value {
    json!({"role": "user", "content": text, "timestamp": time})
}

fn bash(id: &str, command: &str) -> Value {
    json!({"type": "toolCall", "id": id, "name": "bash", "arguments": {"command": command}})
}

fn text(text: &str) -> Part {
    Part::Text { text: text.into() }
}

fn tool(id: &str, name: &str, subject: &str, state: ToolState) -> Part {
    Part::Tool {
        id: id.into(),
        name: name.into(),
        subject: Some(subject.into()),
        error: None,
        state,
        calls: Vec::new(),
    }
}

fn shown(page: &Page) -> Vec<(Role, MessageStatus, Vec<Part>)> {
    page.messages
        .iter()
        .map(|m| (m.role, m.status, m.parts.clone()))
        .collect()
}

#[test]
fn details_follow_final_answers_on_the_current_branch_but_count_all_compactions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    std::fs::write(&path, format!("{HEADER}\n")).unwrap();
    let answer = |text: &str, reason: &str| json!({"role":"assistant", "timestamp":2, "stopReason":reason, "content":[{"type":"text","text":text}]});
    append(
        &path,
        &[
            message("u1", None, user("review", 1)),
            message(
                "a1",
                Some("u1"),
                answer("Checking https://github.com/acme/repo/pull/99", "toolUse"),
            ),
            message(
                "r1",
                Some("a1"),
                json!({"role":"toolResult","timestamp":2,"toolCallId":"c1","content":[{"type":"text","text":"https://github.com/acme/repo/pull/98"}]}),
            ),
            message(
                "a2",
                Some("r1"),
                answer(
                    "Opened [PR](https://github.com/acme/repo/pull/10#discussion). Also https://git.corp.test/team/repo/pull/20/files. Duplicate https://github.com/acme/repo/pull/10?x=y. Not a PR: https://github.com/acme/repo/issues/7. `https://github.com/acme/repo/pull/97`\n\n```\nhttps://github.com/acme/repo/pull/96\n```",
                    "stop",
                ),
            ),
            message(
                "old",
                Some("a2"),
                answer("Abandoned https://github.com/acme/repo/pull/999", "stop"),
            ),
            json!({"type":"compaction", "id":"old-c", "parentId":"old", "summary":"old branch"}),
            message("u2", Some("a2"), user("continue", 3)),
            message(
                "a3",
                Some("u2"),
                answer(
                    "Still [the same PR](https://github.com/acme/repo/pull/10), plus https://bitbucket.org/acme/web/pull-requests/15/diff and https://bitbucket.corp.test/projects/ENG/repos/api/pull-requests/7/overview.",
                    "stop",
                ),
            ),
            json!({"type":"compaction", "id":"c2", "parentId":"a3", "summary":"current branch"}),
        ],
    );
    let mut transcripts = Transcripts::default();
    let first = transcripts.details(&path).unwrap();
    assert_eq!(first.compactions, 2);
    assert_eq!(
        first
            .pull_requests
            .iter()
            .map(|pr| pr.url.as_str())
            .collect::<Vec<_>>(),
        [
            "https://github.com/acme/repo/pull/10",
            "https://git.corp.test/team/repo/pull/20",
            "https://bitbucket.org/acme/web/pull-requests/15",
            "https://bitbucket.corp.test/projects/ENG/repos/api/pull-requests/7",
        ]
    );
    assert_eq!(first.pull_requests[0].label, "acme/repo #10");
    assert_eq!(first.pull_requests[2].label, "acme/web #15");
    assert_eq!(first.pull_requests[3].label, "ENG/api #7");
    append(
        &path,
        &[
            message("u3", Some("c2"), user("next", 4)),
            message(
                "a4",
                Some("u3"),
                answer("Done: https://github.com/acme/repo/pull/42.", "stop"),
            ),
        ],
    );
    let updated = transcripts.details(&path).unwrap();
    assert_eq!(updated.pull_requests.len(), 5);
    let mut parent = "a4".to_owned();
    for i in 0..45 {
        let (user_id, answer_id) = (format!("later-u{i}"), format!("later-a{i}"));
        append(
            &path,
            &[
                message(&user_id, Some(&parent), user("more", 100 + i)),
                message(&answer_id, Some(&user_id), answer("Done.", "stop")),
            ],
        );
        parent = answer_id;
    }
    assert_eq!(
        transcripts
            .page(Some(&path), &Tail::default(), &Window::Latest(40))
            .unwrap()
            .messages
            .len(),
        40
    );
    assert_eq!(
        transcripts.details(&path).unwrap(),
        updated,
        "PR links survive outside the visible transcript page"
    );
    assert_eq!(Transcripts::default().details(&path).unwrap(), updated);
    append(
        &path,
        &[message(
            "new-branch",
            Some("u1"),
            answer("Only https://github.com/acme/repo/pull/33", "stop"),
        )],
    );
    let switched = transcripts.details(&path).unwrap();
    assert_eq!(switched.compactions, 2);
    assert_eq!(switched.pull_requests.len(), 1);
    assert_eq!(switched.pull_requests[0].label, "acme/repo #33");
}

#[test]
fn script_only_calls_keep_the_input_and_only_the_failure_detail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    std::fs::write(&path, format!("{HEADER}\n")).unwrap();
    let definition = r#"define("verify", async () => bash("cargo test"))"#;
    let code = "const data = load('results');\nreturn data.length";
    let call = |id: &str, code: &str| json!({"type":"toolCall","id":id,"name":"codemode","arguments":{"code":code}});
    let entries = [
        message(
            "m1",
            None,
            json!({"role":"assistant","content":[call("a", definition),call("b", code)],"timestamp":1,"stopReason":"toolUse"}),
        ),
        message(
            "m2",
            Some("m1"),
            json!({"role":"toolResult","toolName":"codemode","toolCallId":"a","timestamp":2,
            "content":[{"type":"text","text":"42"}]}),
        ),
        message(
            "m3",
            Some("m2"),
            json!({"role":"toolResult","toolName":"codemode","toolCallId":"b","timestamp":3,"isError":true,
            "content":[{"type":"text","text":"Script failed\nWall time 0.1 seconds\nOutput:\n"},{"type":"text","text":"debug text\nScript error:\nTypeError: data is undefined"}]}),
        ),
    ];
    let mut live = Live::new();
    for entry in &entries {
        live.apply(Event::MessageEnd {
            message: entry["message"].clone(),
        });
    }
    let mut transcripts = Transcripts::default();
    let page = transcripts
        .page(None, live.tail(), &Window::Latest(40))
        .unwrap();
    let defined = tool("a", "codemode", definition, ToolState::Done);
    let mut failed = tool("b", "codemode", code, ToolState::Failed);
    if let Part::Tool { error, .. } = &mut failed {
        *error = Some("TypeError: data is undefined".into());
    }
    assert_eq!(page.messages[0].parts, [defined, failed]);

    append(&path, &entries);
    let saved = transcripts
        .page(Some(&path), &Tail::default(), &Window::Latest(40))
        .unwrap();
    assert_eq!(shown(&page), shown(&saved));
}

#[test]
fn nested_calls_show_live_and_reopen_without_losing_their_own_outcomes() {
    let read_path = format!("src/{}a  file.rs", "long-directory/".repeat(14));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    std::fs::write(&path, format!("{HEADER}\n")).unwrap();
    let call = json!({"type": "toolCall", "id": "c1", "name": "codemode", "arguments": {"code": "// @options: {}\nreturn await use('verify')()"}});
    append(
        &path,
        &[
            message("u1", None, user("check", 1)),
            message(
                "a1",
                Some("u1"),
                json!({"role": "assistant", "content": [call], "timestamp": 2, "stopReason": "toolUse"}),
            ),
        ],
    );
    let mut transcripts = Transcripts::default();
    let original = transcripts
        .page(Some(&path), &Tail::default(), &Window::Latest(40))
        .unwrap();
    let mut live = Live::new();
    for event in [
        json!({"type": "tool_execution_start", "toolCallId": "c1", "toolName": "codemode", "args": {}}),
        json!({"type": "tool_execution_update", "toolCallId": "c1", "partialResult": {"details": {"calls": [
            {"id": "c1/?", "name": "bash", "args": "{truncated", "status": "running"},
            {"id": "c1/?", "name": "mcp__check", "args": "{}", "status": "running"}
        ]}}}),
        json!({"type": "tool_execution_start", "toolCallId": "c1/1", "parentToolCallId": "c1", "toolName": "bash", "args": {"command": "cargo test"}}),
        json!({"type": "tool_execution_start", "toolCallId": "c1/2", "parentToolCallId": "c1", "toolName": "mcp__check", "args": {"query": "diagnostics"}}),
        json!({"type": "tool_execution_end", "toolCallId": "c1/2", "parentToolCallId": "c1", "isError": true, "durationMs": 4, "result": {"content": [{"type": "text", "text": "permission denied"}]}}),
    ] {
        live.apply(serde_json::from_value::<Event>(event).unwrap());
    }
    let running = transcripts
        .page(Some(&path), live.tail(), &Window::Latest(40))
        .unwrap();
    let Part::Tool {
        calls,
        state,
        subject: None,
        ..
    } = &running.messages[1].parts[0]
    else {
        panic!("expected a tool")
    };
    assert_eq!(*state, ToolState::Running);
    assert_eq!(
        calls.len(),
        2,
        "provisional ids must not duplicate actual calls"
    );
    assert_eq!(calls[0].state, ToolState::Running);
    assert_eq!(calls[0].subject.as_deref(), Some("cargo test"));
    assert_eq!(calls[1].state, ToolState::Failed);
    assert_eq!(calls[1].error.as_deref(), Some("permission denied"));
    assert_eq!(
        transcripts
            .page(Some(&path), &Tail::default(), &Window::Latest(40))
            .unwrap(),
        original,
        "live overlays must not alter the cached page"
    );

    let result = json!({
        "role": "toolResult", "toolName": "codemode", "toolCallId": "c1", "timestamp": 3,
        "isError": true, "content": [{"type": "text", "text": "Script failed"}],
        "nestedCalls": {"calls": [
            {"id": "c1/1", "name": "bash", "arguments": {"command": "cargo test"}, "status": "ok", "durationMs": 10},
            {"id": "c1/2", "name": "mcp__check", "arguments": {"query": "diagnostics"}, "status": "error", "error": "permission denied"},
            {"id": "c1/3", "name": "read", "arguments": {"path": read_path}, "status": "unfinished"},
            {"id": "c1/4", "name": "bash", "arguments": {"command": "cargo check"}, "status": "ok"}
        ]},
        "details": {"calls": [
            {"id": "c1/1", "name": "bash", "args": "{truncated", "status": "ok"},
            {"id": "c1/2", "name": "mcp__check", "args": "{}", "status": "error"},
            {"id": "c1/model1", "name": "models.classify", "args": "{truncated", "status": "ok", "durationMs": 20},
            {"id": "c1/3", "name": "read", "args": "{}", "status": "cancelled"}
        ]}
    });
    live.apply(Event::MessageEnd {
        message: result.clone(),
    });
    let completed = transcripts
        .page(Some(&path), live.tail(), &Window::Latest(40))
        .unwrap();
    append(&path, &[message("r1", Some("a1"), result)]);
    let saved = transcripts
        .page(Some(&path), &Tail::default(), &Window::Latest(40))
        .unwrap();
    assert_eq!(
        shown(&completed),
        shown(&saved),
        "the result replaces live metadata"
    );
    assert_eq!(saved.messages[1].ended_at, 3);
    let Part::Tool {
        calls,
        state,
        subject: None,
        ..
    } = &saved.messages[1].parts[0]
    else {
        panic!("expected a tool")
    };
    assert_eq!(*state, ToolState::Failed);
    assert_eq!(
        calls.iter().map(|call| call.state).collect::<Vec<_>>(),
        [
            ToolState::Done,
            ToolState::Failed,
            ToolState::Done,
            ToolState::Cancelled,
            ToolState::Done,
        ]
    );
    assert_eq!(
        calls[0].subject.as_deref(),
        Some("cargo test"),
        "prefer recorded arguments over truncated display JSON"
    );
    assert_eq!(calls[1].error.as_deref(), Some("permission denied"));
    assert_eq!(calls[3].subject.as_deref(), Some(read_path.as_str()));
    assert_eq!(
        calls[2].name, "models.classify",
        "preserve helper launch order"
    );
    assert_eq!(calls[2].subject.as_deref(), Some("{truncated"));
    assert_eq!(calls[0].duration_ms, Some(10.0));
    assert_eq!(calls[4].subject.as_deref(), Some("cargo check"));
    let reopened = Transcripts::default()
        .page(Some(&path), &Tail::default(), &Window::Latest(40))
        .unwrap();
    assert_eq!(saved, reopened);
}

#[test]
fn codemode_truncated_args_keep_file_paths_and_hide_raw_params() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    std::fs::write(&path, format!("{HEADER}\n")).unwrap();
    let call =
        json!({"type": "toolCall", "id": "c1", "name": "codemode", "arguments": {"code": ""}});
    let result = json!({
        "role": "toolResult", "toolName": "codemode", "toolCallId": "c1", "timestamp": 3,
        "isError": false, "content": [{"type": "text", "text": "ok"}],
        "nestedCalls": {"calls": [
            {"id": "c1/1", "name": "edit", "status": "ok", "argumentsBytes": 24968},
            {"id": "c1/2", "name": "edit", "status": "ok", "argumentsBytes": 14194},
            {"id": "c1/3", "name": "write", "status": "ok", "argumentsBytes": 45208},
            {"id": "c1/4", "name": "edit", "status": "ok", "argumentsBytes": 9000},
            {"id": "c1/5", "name": "bash", "status": "ok", "argumentsBytes": 12000},
            {"id": "c1/6", "name": "background_job", "status": "ok", "argumentsBytes": 12000},
            {"id": "c1/7", "name": "background_job", "status": "ok", "argumentsBytes": 12000},
            {"id": "c1/8", "name": "background_job", "status": "ok", "arguments": {"action":"status", "id":"a"}},
            {"id": "c1/9", "name": "background_job", "status": "ok", "arguments": {"action":"cancel", "id":"b"}},
            {"id": "c1/10", "name": "background_job", "status": "ok", "arguments": {"action":"list"}},
            {"id": "c1/11", "name": "background_job", "status": "ok", "arguments": {"action":"update", "id":"c", "on_success":{"resume_chat":"private"}}}
        ]},
        "details": {"calls": [
            {"id": "c1/1", "name": "edit", "args": "{\"path\":\"crates/ui/src/app/settings.rs\",\"edits\":[{\"oldText\":\" Account, GuiTool, LinkStatus...", "status": "ok"},
            {"id": "c1/2", "name": "edit", "args": "{\"edits\":[{\"oldText\":\"a\",\"newText\":\"b\"}],\"path\":\"C:\\\\src\\\\lib.rs\",\"extra\":\"...", "status": "ok"},
            {"id": "c1/3", "name": "write", "args": "{\"content\":\"very long body that pushes path out of the preview...", "status": "ok"},
            {"id": "c1/4", "name": "edit", "args": "{\"path\":\"crates/ui/src/app/truncated...", "status": "ok"},
            {"id": "c1/5", "name": "bash", "args": "{\"command\":\"git diff --stat | tail -n 5\\nprintf 'done'...", "status": "ok"},
            {"id": "c1/6", "name": "background_job", "args": r#"{"action":"start","command":"gh pr checks --watch","on_success":{"resume_chat":"private..."#, "status":"ok"},
            {"id": "c1/7", "name": "background_job", "args": r#"{"on_success":{"resume_chat":"private..."#, "status":"ok"}
        ]}
    });
    append(
        &path,
        &[
            message("u1", None, user("edit", 1)),
            message(
                "a1",
                Some("u1"),
                json!({"role": "assistant", "content": [call], "timestamp": 2, "stopReason": "toolUse"}),
            ),
            message("r1", Some("a1"), result),
        ],
    );
    let mut transcripts = Transcripts::default();
    let page = transcripts
        .page(Some(&path), &Tail::default(), &Window::Latest(40))
        .unwrap();
    let Part::Tool { calls, .. } = &page.messages[1].parts[0] else {
        panic!("expected a tool")
    };
    let subjects: Vec<_> = calls.iter().map(|c| c.subject.as_deref()).collect();
    assert_eq!(
        subjects,
        vec![
            Some("crates/ui/src/app/settings.rs"),
            Some("C:\\src\\lib.rs"),
            None,
            None,
            Some("git diff --stat | tail -n 5\nprintf 'done'..."),
            Some("gh pr checks --watch"),
            None,
            Some("status a"),
            Some("cancel b"),
            Some("list"),
            Some("update c"),
        ]
    );
}

#[test]
fn a_transcript_follows_the_leafs_branch_and_groups_turns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s1.jsonl");
    std::fs::write(&path, format!("{HEADER}\n")).unwrap();
    let read_path = format!("src/{}a  file.rs", "long-directory/".repeat(14));
    let read = json!({"type": "toolCall", "id": "c3", "name": "read", "arguments": {"path": read_path, "content": "big"}});
    append(
        &path,
        &[
            message(
                "sys",
                None,
                json!({"role": "system", "content": "", "timestamp": 1}),
            ),
            message("u1", Some("sys"), user("fix it", 2)),
            message(
                "a1",
                Some("u1"),
                json!({
                    "role": "assistant", "stopReason": "toolUse", "timestamp": 3,
                    "content": [
                        {"type": "thinking", "thinking": "hmm"},
                        {"type": "text", "text": "Looking."},
                        bash("c1", "cargo test"),
                        bash("c2", "ls"),
                    ],
                }),
            ),
            message(
                "r1",
                Some("a1"),
                json!({"role": "toolResult", "toolCallId": "c1", "toolName": "bash", "isError": true, "details": [{"calls": "not nested metadata"}], "content": [{"type": "text", "text": "1 failed"}], "timestamp": 4}),
            ),
            message(
                "r2",
                Some("r1"),
                json!({"role": "toolResult", "toolCallId": "c2", "content": [], "timestamp": 5}),
            ),
            message(
                "x1",
                Some("u1"),
                json!({"role": "assistant", "content": [{"type": "text", "text": "old"}], "stopReason": "stop", "timestamp": 6}),
            ),
            message(
                "a2",
                Some("r2"),
                json!({
                    "role": "assistant", "stopReason": "error", "errorMessage": "overloaded", "timestamp": 7,
                    "content": [read],
                }),
            ),
            json!({"type": "context_edit", "id": "e1", "parentId": "a2", "timestamp": "2026-05-01T10:00:00.000Z", "targetId": "a2", "replacement": null}),
            message(
                "a2b",
                Some("e1"),
                json!({"role": "assistant", "stopReason": "error", "errorMessage": "still overloaded", "timestamp": 7, "content": []}),
            ),
            json!({"type": "model_change", "id": "m1", "parentId": "a2b", "timestamp": "2026-05-01T10:00:00.000Z", "provider": "p", "modelId": "m"}),
            json!({"type": "compaction", "id": "k1", "parentId": "m1", "timestamp": "2026-05-01T10:00:01.000Z", "summary": "…", "firstKeptEntryId": "a2", "tokensBefore": 9}),
            message(
                "b1",
                Some("k1"),
                json!({"role": "bashExecution", "command": "make", "output": "", "exitCode": 2, "cancelled": false, "truncated": false, "timestamp": 8}),
            ),
            message(
                "u2",
                Some("b1"),
                json!({
                    "role": "user", "timestamp": 9,
                    "content": [{"type": "text", "text": "see"}, {"type": "image", "data": "AAAA", "mimeType": "image/png"}],
                }),
            ),
        ],
    );
    // A lone surrogate, as pi writes half an emoji, which serde can't build.
    let cut = r#"{"type":"message","id":"a3","parentId":"u2","timestamp":"2026-05-01T10:00:00.000Z","message":{"role":"assistant","stopReason":"aborted","timestamp":10,"content":[{"type":"text","text":"cut \ud83d"}]}}"#;
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    writeln!(file, "{cut}").unwrap();

    let mut transcripts = Transcripts::default();
    let page = transcripts
        .page(Some(&path), &Tail::default(), &Window::Latest(40))
        .unwrap();
    assert_eq!(
        shown(&page),
        [
            (Role::User, MessageStatus::Complete, vec![text("fix it")]),
            (
                Role::Assistant,
                MessageStatus::Complete,
                vec![
                    Part::Thinking { text: "hmm".into() },
                    text("Looking."),
                    tool("c1", "bash", "cargo test", ToolState::Failed),
                    tool("c2", "bash", "ls", ToolState::Done),
                    tool("c3", "read", &read_path, ToolState::Done),
                    Part::Error {
                        error: "still overloaded".into(),
                        attempts: 2,
                    },
                ]
            ),
            (
                Role::System,
                MessageStatus::Complete,
                vec![text("Compacted the conversation.")]
            ),
            (
                Role::User,
                MessageStatus::Complete,
                vec![tool("b1", "bash", "make", ToolState::Failed)]
            ),
            (
                Role::User,
                MessageStatus::Complete,
                vec![text("see"), Part::Image { index: 0 }]
            ),
            (
                Role::Assistant,
                MessageStatus::Aborted,
                vec![text("cut \u{fffd}")]
            ),
        ]
    );
    assert_eq!(page.messages[1].id, "a1");
    assert_eq!(page.messages[1].created_at, 3);
    assert_eq!(page.messages[1].ended_at, 7);
    assert_eq!(page.leaf.as_deref(), Some("a3"));

    let failed = transcripts.tool(&path, "c1").unwrap().unwrap();
    assert_eq!(failed.name, "bash");
    assert_eq!(failed.args, json!({"command": "cargo test"}));
    assert_eq!(
        (failed.text.as_str(), failed.failed, failed.running),
        ("1 failed", true, false)
    );
    let make = transcripts.tool(&path, "b1").unwrap().unwrap();
    assert_eq!((make.args, make.failed), (json!({"command": "make"}), true));
    assert_eq!(transcripts.tool(&path, "c3").unwrap(), None);
    let image = Image {
        mime_type: "image/png".into(),
        data: "AAAA".into(),
    };
    assert_eq!(transcripts.image(&path, "u2", 0).unwrap(), Some(image));
    assert_eq!(transcripts.image(&path, "u2", 1).unwrap(), None);

    append(&path, &[message("u3", Some("a3"), user("next", 11))]);
    let page = transcripts
        .page(Some(&path), &Tail::default(), &Window::Latest(2))
        .unwrap();
    assert_eq!((page.total, page.older()), (7, 5));
    assert_eq!(shown(&page)[1].2, [text("next")]);

    let from = |id: &str, earlier| Window::From {
        id: id.into(),
        earlier,
    };
    append(&path, &[message("u4", Some("u3"), user("more", 12))]);
    let page = transcripts
        .page(Some(&path), &Tail::default(), &from("u3", 0))
        .unwrap();
    let ids: Vec<&str> = page.messages.iter().map(|m| m.id.as_str()).collect();
    assert_eq!((ids, page.older()), (vec!["u3", "u4"], 6));
    let page = transcripts
        .page(Some(&path), &Tail::default(), &from("u3", 2))
        .unwrap();
    assert_eq!((page.messages.len(), page.older()), (4, 4));
    let page = transcripts
        .page(Some(&path), &Tail::default(), &from("nope", 2))
        .unwrap();
    assert_eq!((page.messages.len(), page.older()), (8, 0));
}

#[test]
fn a_compaction_the_agent_works_on_after_stays_in_its_turn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s1.jsonl");
    std::fs::write(&path, format!("{HEADER}\n")).unwrap();
    append(
        &path,
        &[
            message("u1", None, user("ship it", 1)),
            message(
                "a1",
                Some("u1"),
                json!({"role": "assistant", "stopReason": "toolUse", "timestamp": 2, "content": [{"type": "text", "text": "Testing."}, bash("c1", "make test")]}),
            ),
            message(
                "r1",
                Some("a1"),
                json!({"role": "toolResult", "toolCallId": "c1", "content": [], "timestamp": 3}),
            ),
            json!({"type": "compaction", "id": "k1", "parentId": "r1", "timestamp": "2026-05-01T10:00:01.000Z", "summary": "…", "firstKeptEntryId": "a1", "tokensBefore": 9}),
            message(
                "a2",
                Some("k1"),
                json!({"role": "assistant", "stopReason": "stop", "timestamp": 5, "content": [{"type": "text", "text": "Shipped."}]}),
            ),
        ],
    );
    let page = Transcripts::default()
        .page(Some(&path), &Tail::default(), &Window::Latest(40))
        .unwrap();
    assert_eq!(
        shown(&page),
        [
            (Role::User, MessageStatus::Complete, vec![text("ship it")]),
            (
                Role::Assistant,
                MessageStatus::Complete,
                vec![
                    text("Testing."),
                    tool("c1", "bash", "make test", ToolState::Done),
                    Part::Note {
                        text: "Compacted the conversation.".into()
                    },
                    text("Shipped."),
                ]
            ),
        ]
    );
    assert_eq!(page.messages[1].ended_at, 5);
}

#[test]
fn a_job_result_appears_once_before_and_after_it_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s1.jsonl");
    std::fs::write(&path, format!("{HEADER}\n")).unwrap();
    let result_text =
        "Piron background job: Check release\nStatus: Failed (exit code 1)\nJob ID: job-1";
    let content = json!([
        {"type": "text", "text": result_text},
        {"type": "image", "mimeType": "image/png", "data": "aGk="},
    ]);
    let result = json!({"role": "custom", "customType": "piron-job-result", "display": true,
        "content": content, "timestamp": 1777629600000_i64});
    let first = json!({"role": "assistant", "stopReason": "toolUse", "timestamp": 1777629600002_i64,
        "content": [bash("c1", "make test")]});
    let streaming = json!({"role": "assistant", "timestamp": 1777629600003_i64,
        "content": [{"type": "text", "text": "Checking the failure."}]});
    let output = json!({"role": "toolResult", "toolCallId": "c1", "content": [], "timestamp": 1777629600003_i64});
    let pending = streaming_tail([result, first.clone(), output.clone()], streaming);
    let tail = pending.tail();
    let mut transcripts = Transcripts::default();
    let before = transcripts
        .page(Some(&path), tail, &Window::Latest(40))
        .unwrap();
    assert_eq!(before.messages.len(), 2);
    assert_eq!(
        before.messages[0].parts,
        [text(result_text), Part::Image { index: 0 }]
    );

    append(
        &path,
        &[
            json!({"type": "custom_message", "id": "job", "parentId": null,
            "timestamp": "2026-05-01T10:00:00.001Z", "customType": "piron-job-result",
            "display": true, "content": content}),
            message("a1", Some("job"), first),
            message("r1", Some("a1"), output),
        ],
    );
    let written = transcripts
        .page(Some(&path), tail, &Window::Latest(40))
        .unwrap();
    assert_eq!(shown(&written), shown(&before));
    assert_eq!(written.messages[0].id, "job");
    assert_eq!(written.messages[1].id, "a1");
    let restored = transcripts
        .page(Some(&path), &Tail::default(), &Window::Latest(40))
        .unwrap();
    assert_eq!(restored.messages.len(), 2);
    assert_eq!(restored.messages[0], written.messages[0]);
}

#[test]
fn the_live_tail_adds_what_the_file_lacks_to_the_running_turn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s1.jsonl");
    std::fs::write(&path, format!("{HEADER}\n")).unwrap();
    let first = json!({"role": "assistant", "stopReason": "toolUse", "timestamp": 3, "content": [bash("c1", "ls")]});
    let result = json!({"role": "toolResult", "toolCallId": "c1", "content": [], "timestamp": 4});
    append(
        &path,
        &[
            message("u1", None, user("go", 2)),
            message("a1", Some("u1"), first.clone()),
        ],
    );
    let second = json!({"role": "assistant", "stopReason": "toolUse", "timestamp": 5, "content": [bash("c2", "make")]});
    let streaming = json!({"role": "assistant", "stopReason": "pending", "timestamp": 6, "content": [{"type": "text", "text": "Buil"}]});
    let pending = streaming_tail([user("go", 2), first, result, second], streaming);
    let tail = pending.tail();

    let mut transcripts = Transcripts::default();
    let page = transcripts
        .page(Some(&path), tail, &Window::Latest(40))
        .unwrap();
    assert_eq!(
        shown(&page),
        [
            (Role::User, MessageStatus::Complete, vec![text("go")]),
            (
                Role::Assistant,
                MessageStatus::Streaming,
                vec![
                    tool("c1", "bash", "ls", ToolState::Done),
                    tool("c2", "bash", "make", ToolState::Running),
                    text("Buil"),
                ]
            ),
        ]
    );
    assert_eq!(page.messages[1].id, "a1");

    let page = transcripts.page(None, tail, &Window::Latest(40)).unwrap();
    assert_eq!(page.messages.len(), 2);
    assert_eq!(page.messages[0].id, "live-0");
}

#[test]
fn cached_branch_merges_trailing_compaction_with_live_tail_and_handles_branching() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("branch.jsonl");
    std::fs::write(&path, format!("{HEADER}\n")).unwrap();
    let a1 = json!({"role": "assistant", "stopReason": "toolUse", "timestamp": 2, "content": [{"type": "text", "text": "part 1"}]});
    append(
        &path,
        &[
            message("u1", None, user("go", 1)),
            message("a1", Some("u1"), a1),
            json!({"type": "compaction", "id": "c1", "parentId": "a1", "summary": "trimmed"}),
        ],
    );
    let mut transcripts = Transcripts::default();
    let idle = transcripts
        .page(Some(&path), &Tail::default(), &Window::Latest(40))
        .unwrap();
    assert_eq!(idle.messages.len(), 3);
    assert_eq!(idle.messages[2].role, Role::System);

    // When a live assistant turn follows a trailing compaction, the compaction joins the open turn.
    let streaming = json!({"role": "assistant", "stopReason": "pending", "timestamp": 3, "content": [{"type": "text", "text": "part 2"}]});
    let live = transcripts
        .page(
            Some(&path),
            streaming_tail([], streaming).tail(),
            &Window::Latest(40),
        )
        .unwrap();
    assert_eq!(live.messages.len(), 2);
    assert_eq!(live.messages[1].id, "a1");
    assert_eq!(live.messages[1].status, MessageStatus::Streaming);

    // Appending a branch off u1 drops the old a1/c1 branch from the cached chain.
    append(
        &path,
        &[message(
            "a2",
            Some("u1"),
            json!({"role": "assistant", "stopReason": "stop", "timestamp": 4, "content": [{"type": "text", "text": "branched"}]}),
        )],
    );
    let branched = transcripts
        .page(Some(&path), &Tail::default(), &Window::Latest(40))
        .unwrap();
    assert_eq!(
        shown(&branched),
        [
            (Role::User, MessageStatus::Complete, vec![text("go")]),
            (
                Role::Assistant,
                MessageStatus::Complete,
                vec![text("branched")]
            ),
        ]
    );
}

#[test]
fn extension_arguments_do_not_hide_the_assistant_reply() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    std::fs::write(&path, format!("{HEADER}\n")).unwrap();
    let reply = json!({"role":"assistant", "timestamp":2, "content":[
        {"type":"text", "text":"Checking."},
        {"type":"toolCall", "id":"c1", "name":"run", "arguments":{"command":["cargo", "test"]}}
    ]});
    let mut transcripts = Transcripts::default();
    let live = transcripts
        .page(
            None,
            streaming_tail([], reply.clone()).tail(),
            &Window::Latest(1),
        )
        .unwrap();
    append(&path, &[message("a1", None, reply)]);
    let saved = transcripts
        .page(Some(&path), &Tail::default(), &Window::Latest(1))
        .unwrap();
    for page in [live, saved] {
        assert_eq!(page.messages[0].parts[0], text("Checking."));
        assert!(
            matches!(&page.messages[0].parts[1], Part::Tool { name, subject: None, .. } if name == "run")
        );
    }
}

#[test]
fn tool_subjects_keep_whole_commands_with_line_breaks_up_to_a_cap() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    std::fs::write(&path, format!("{HEADER}\n")).unwrap();
    let long = format!("cd /repo && \\\n  {}", "cargo test --workspace ".repeat(10));
    let huge = "x".repeat(5000);
    append(
        &path,
        &[
            message("u1", None, user("test", 1)),
            message(
                "a1",
                Some("u1"),
                json!({
                    "role": "assistant", "stopReason": "toolUse", "timestamp": 2,
                    "content": [bash("c1", &format!("  {long}\n")), bash("c2", &huge),
                        {"type":"toolCall","id":"c3","name":"background_job","arguments":{
                            "action":"start","title":"Test","command":"cargo test","on_failure":{"command":"echo failed"}
                        }}],
                }),
            ),
        ],
    );
    let page = Transcripts::default()
        .page(Some(&path), &Tail::default(), &Window::Latest(40))
        .unwrap();
    let subjects: Vec<&str> = page.messages[1]
        .parts
        .iter()
        .filter_map(|part| match part {
            Part::Tool { subject, .. } => subject.as_deref(),
            _ => None,
        })
        .collect();
    assert_eq!(subjects[0], long.trim_end());
    assert_eq!(subjects[1].chars().count(), 4001);
    assert!(subjects[1].ends_with('…'));
    assert_eq!(subjects[2], "cargo test");
}
