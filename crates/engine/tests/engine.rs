use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use futures_util::{SinkExt, StreamExt};
use piron_engine::engine::{
    AlertKind, ChatInfo, Config, Delivery, Engine, SecretStore, Status, View,
};
use piron_engine::seal::{Keys, Purpose};
use piron_engine::server;
use piron_engine::settings::{Notify, Settings};
use piron_engine::tools::{self, Tool};
use piron_engine::transcript::{Part, Role, ToolState, Window};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, UnixStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{
    Callback, ErrorResponse, Request, Response,
};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

async fn engine(dir: &Path, idle: Duration) -> Engine {
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake-pi.py");
    let sessions = dir.join("sessions");
    let wrapper = dir.join("pi");
    let script = format!(
        "#!/bin/sh\nFAKE_PI_SESSIONS='{}' FAKE_PI_LOG='{}' exec '{}' \"$@\"\n",
        sessions.display(),
        dir.join("pi.log").display(),
        fake.display()
    );
    std::fs::write(&wrapper, script).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let gh = dir.join("gh");
    let script = r#"#!/bin/sh
case "$3" in
  */pull/7) echo '{"state":"MERGED","isDraft":false}' ;;
  */pull/8) echo '{"state":"OPEN","isDraft":true}' ;;
  *) exit 1 ;;
esac
"#;
    std::fs::write(&gh, script).unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let config = Config {
        pi: wrapper,
        sessions_dir: sessions,
        state_dir: dir.join("state"),
        idle,
        grace: Duration::from_secs(2),
        home: dir.to_owned(),
        app: Some(dir.join("Piron.app")),
        extensions: dir.join("extensions"),
        secrets: SecretStore::File,
        gh,
    };
    Engine::start(config)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
}

async fn until(engine: &Engine, check: impl Fn(&[ChatInfo]) -> bool) -> Vec<ChatInfo> {
    let mut changes = engine.subscribe();
    let wait = async {
        loop {
            let chats = engine.chats();
            if check(&chats) {
                return chats;
            }
            changes.changed().await.unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(5), wait)
        .await
        .expect("the chat list never got there")
}

async fn view_until(engine: &Engine, id: &str, check: impl Fn(&View) -> bool) -> View {
    let mut changes = engine.subscribe_chat(id).unwrap();
    let wait = async {
        loop {
            let view = engine.view(id, Window::Latest(40)).await.unwrap();
            if check(&view) {
                return view;
            }
            changes.changed().await.unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(5), wait)
        .await
        .expect("the chat view never got there")
}

async fn log_until(dir: &Path, lines: usize) -> Vec<String> {
    for _ in 0..250 {
        let log = std::fs::read_to_string(dir.join("pi.log")).unwrap_or_default();
        let log: Vec<String> = log.lines().map(str::to_owned).collect();
        if log.len() >= lines {
            return log;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("pi's log never got {lines} lines");
}

async fn all_exited(dir: &Path) {
    for _ in 0..250 {
        let log = std::fs::read_to_string(dir.join("pi.log")).unwrap_or_default();
        let starts = log.lines().filter(|l| l.starts_with("start")).count();
        if starts > 0 && starts == log.lines().filter(|l| *l == "exit").count() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("pi never exited");
}

fn last_prompt(chat: &ChatInfo) -> Option<&str> {
    chat.summary.as_ref()?.last_prompt.as_deref()
}

async fn job(engine: &Engine, chat: &str, request: Value) -> Value {
    tools::call(
        engine,
        Tool::BackgroundJob,
        json!({"chat": chat, "request": request}),
    )
    .await
    .unwrap()
}

async fn job_alert(
    alerts: &mut tokio::sync::broadcast::Receiver<piron_engine::engine::Alert>,
) -> (String, String) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let AlertKind::Job { id, status, .. } = alerts.recv().await.unwrap().kind {
                return (id, status);
            }
        }
    })
    .await
    .expect("the job should send its completion notice")
}

#[tokio::test]
async fn background_job_runs_its_hook_then_resumes_after_the_chat_is_idle() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(30)).await;
    let id = engine.create(dir.path()).await.unwrap();
    engine.send(&id, "ask", Vec::new()).await.unwrap();
    let waiting = view_until(&engine, &id, |view| view.question.is_some()).await;
    let question = waiting.question.unwrap();
    let mut alerts = engine.alerts();
    let started = job(
        &engine,
        &id,
        json!({
            "action": "start", "title": "Check build", "command": "! read -r input && printf 'build passed\\n'",
            "timeout_seconds": 5,
            "on_success": {"command": "printf 'cleaned up\\n'", "notify_user": true, "resume_chat": "Review the build result."},
            "on_failure": {"command": "printf 'unexpected\\n'"},
        }),
    )
    .await;
    assert_eq!(started["status"], "running");
    let (job_id, notice) = job_alert(&mut alerts).await;
    assert_eq!(started["id"], job_id);
    assert_eq!(notice, "Command: Succeeded. Hook: Succeeded");
    let status = job(&engine, &id, json!({"action": "status", "id": job_id})).await;
    assert_eq!(status["job"]["hook"]["status"], "succeeded");
    assert_eq!(status["output"], "build passed\ncleaned up\n");

    let view = engine.view(&id, Window::Latest(10)).await.unwrap();
    assert!(
        view.page
            .messages
            .iter()
            .all(|message| message.role != Role::System)
    );
    engine
        .respond(
            &id,
            &question.id,
            piron_engine::engine::Reply::Value("red".into()),
        )
        .await
        .unwrap();
    fn completion(view: &View) -> Option<&str> {
        view.page
            .messages
            .iter()
            .filter(|message| message.role == Role::System)
            .flat_map(|message| &message.parts)
            .find_map(|part| match part {
                Part::Text { text } if text.starts_with("Piron background job: Check build") => {
                    Some(text.as_str())
                }
                _ => None,
            })
    }
    let view = view_until(&engine, &id, |view| {
        view.chat.status == Status::Idle && completion(view).is_some()
    })
    .await;
    let message = completion(&view).unwrap();
    assert!(message.contains("Review the build result."));
    assert!(!message.contains("cleaned up"));
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn background_job_resumes_on_failed_cleanup_without_running_another_hook() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(30)).await;
    let chat = engine.create(dir.path()).await.unwrap();
    engine.send(&chat, "hello", Vec::new()).await.unwrap();
    view_until(&engine, &chat, |view| view.chat.status == Status::Idle).await;
    let started = job(
        &engine,
        &chat,
        json!({
            "action": "start", "title": "Release", "command": "printf released", "timeout_seconds": 5,
            "on_success": {"command": "exit 3", "resume_chat": "Report the release."},
            "on_failure": {"command": "printf unexpected", "resume_chat": "Inspect the cleanup failure."},
        }),
    ).await;
    let view = view_until(&engine, &chat, |view| {
        view.chat.status == Status::Idle
            && view.page.messages.iter().any(|message| {
                message.role == Role::System
                    && message.parts.iter().any(|part| {
                        matches!(
                            part,
                            Part::Text { text } if text.contains("Inspect the cleanup failure.") &&
                                text.contains("Command: Succeeded. Hook: Failed (exit code 3)") &&
                                !text.contains("Report the release.")
                        )
                    })
            })
    })
    .await;
    assert_eq!(last_prompt(&view.chat), Some("hello"));
    let result = job(
        &engine,
        &chat,
        json!({"action": "status", "id": started["id"]}),
    )
    .await;
    assert_eq!(result["job"]["status"], "succeeded");
    assert_eq!(result["job"]["hook"]["status"], "failed");
    assert_eq!(result["output"], "released");
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn background_job_keeps_main_failure_and_can_cancel_a_running_command() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(30)).await;
    let chat = engine.create(dir.path()).await.unwrap();
    let mut alerts = engine.alerts();
    let failed = job(
        &engine,
        &chat,
        json!({
            "action": "start", "title": "Fail and report", "command": "exit 7",
            "timeout_seconds": 5, "on_failure": {"command": "printf diagnostic", "notify_user": true},
        }),
    )
    .await;
    let (id, _) = job_alert(&mut alerts).await;
    assert_eq!(id, failed["id"]);
    let result = job(&engine, &chat, json!({"action": "status", "id": id})).await;
    assert_eq!(result["job"]["status"], "failed");
    assert_eq!(result["job"]["code"], 7);
    assert_eq!(result["job"]["hook"]["status"], "succeeded");
    assert_eq!(result["output"], "diagnostic");

    let waiting = job(
        &engine,
        &chat,
        json!({
            "action": "start", "title": "Long check", "command": "sleep 30",
            "timeout_seconds": 60, "on_failure": {"command": "printf unexpected", "notify_user": true},
        }),
    )
    .await;
    let cancelled = job(
        &engine,
        &chat,
        json!({"action": "cancel", "id": waiting["id"]}),
    )
    .await;
    assert_eq!(cancelled["cancelRequested"], true);
    let result = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let status = job(
                &engine,
                &chat,
                json!({"action": "status", "id": waiting["id"]}),
            )
            .await;
            if status["job"]["status"] != "running" {
                break status;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the cancelled job should stop");
    assert_eq!(result["output"], "");
    assert_eq!(result["job"]["status"], "cancelled");
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_runs_stops_when_idle_and_resumes() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("app");
    std::fs::create_dir(&project).unwrap();
    let engine = engine(dir.path(), Duration::from_millis(300)).await;

    let id = engine.create(&project).await.unwrap();
    let chats = engine.chats();
    assert_eq!((chats.len(), &chats[0].id), (1, &id));
    assert_eq!(
        (chats[0].summary.as_ref(), chats[0].status),
        (None, Status::Idle)
    );

    assert_eq!(
        engine.send(&id, "hi", Vec::new()).await.unwrap().0,
        Delivery::Started
    );
    let chats = until(&engine, |c| {
        c[0].status == Status::Idle && last_prompt(&c[0]) == Some("hi")
    })
    .await;
    assert_eq!(chats.len(), 1, "the draft became the session file's row");
    let view = engine.view(&id, Window::Latest(40)).await.unwrap();
    let shown: Vec<(Role, Vec<Part>)> = view
        .page
        .messages
        .into_iter()
        .map(|m| (m.role, m.parts.clone()))
        .collect();
    let text = |text: &str| Part::Text { text: text.into() };
    assert_eq!(
        shown,
        [
            (Role::User, vec![text("hi")]),
            (
                Role::Assistant,
                vec![
                    text("Hello!"),
                    Part::Tool {
                        id: "c1".into(),
                        name: "bash".into(),
                        subject: Some("ls".into()),
                        state: ToolState::Done,
                        calls: Vec::new(),
                    },
                    text("Done.")
                ]
            ),
        ]
    );
    let output = engine.tool_output(&id, "c1").await.unwrap();
    assert_eq!(
        (output.text.as_str(), output.args["command"].as_str()),
        ("a.txt", Some("ls"))
    );

    let log = log_until(dir.path(), 2).await;
    let extensions = dir.path().join("extensions");
    assert_eq!(
        log[0],
        format!(
            "start --mode rpc --session-id {id} --extension {} --extension {} --extension {} --extension {}",
            extensions.join("background-jobs.js").display(),
            extensions.join("quota.js").display(),
            extensions.join("routing.js").display(),
            extensions.join("second-opinion.js").display()
        )
    );
    assert_eq!(log[1], "exit");
    engine.send(&id, "again", Vec::new()).await.unwrap();
    until(&engine, |c| last_prompt(&c[0]) == Some("again")).await;
    let log = log_until(dir.path(), 3).await;
    assert!(
        log[2].starts_with("start --mode rpc --session "),
        "{}",
        log[2]
    );

    let empty = engine.create(&project).await.unwrap();
    assert!(engine.chats().iter().any(|c| c.id == empty));
    until(&engine, |c| !c.iter().any(|c| c.id == empty)).await;
    engine.shutdown().await.unwrap();
}

// Close the append before waiting: FSEvents reports a write when the file closes.
fn append(path: &Path, entry: &Value) {
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    std::io::Write::write_all(&mut file, format!("{entry}\n").as_bytes()).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn another_pis_writes_reach_the_chat_and_turn_sending_off() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let path = dir.path().join("sessions/--app--/s1.jsonl");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let user = |id: &str, parent: Option<&str>, text: &str, at: i64| {
        let message = json!({"role": "user", "content": text, "timestamp": at});
        json!({"type": "message", "id": id, "parentId": parent, "timestamp": "2026-05-01T10:00:00.000Z", "message": message})
    };
    let header = json!({"type": "session", "version": 3, "id": "s1", "timestamp": "2026-05-01T10:00:00.000Z", "cwd": dir.path()});
    std::fs::write(
        &path,
        format!("{header}\n{}\n", user("a", None, "first", 1)),
    )
    .unwrap();
    let chats = until(&engine, |c| {
        c.len() == 1 && last_prompt(&c[0]) == Some("first")
    })
    .await;
    assert_eq!((chats[0].id.as_str(), chats[0].elsewhere), ("s1", true));

    let mut changes = engine.subscribe_chat("s1").unwrap();
    append(&path, &user("b", Some("a"), "second", 2));
    tokio::time::timeout(Duration::from_secs(5), changes.changed())
        .await
        .expect("the chat never changed")
        .unwrap();
    assert_eq!(
        engine
            .view("s1", Window::Latest(40))
            .await
            .unwrap()
            .page
            .total,
        2
    );

    let refused = engine.send("s1", "mine", Vec::new()).await.unwrap_err();
    assert!(refused.to_string().contains("another pi"), "{refused:#}");
    let refused = tool(
        &engine,
        "move_chat",
        json!({"chat": "s1", "project": dir.path()}),
    )
    .await
    .unwrap_err();
    assert!(refused.to_string().contains("another pi"), "{refused:#}");
    assert!(path.exists());
    engine.take_over("s1").await.unwrap();
    engine.send("s1", "mine", Vec::new()).await.unwrap();
    until(&engine, |c| {
        c[0].status == Status::Idle && last_prompt(&c[0]) == Some("mine")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!engine.chats()[0].elsewhere);

    let leaf = engine.chats()[0].summary.as_ref().unwrap().leaf.clone();
    append(&path, &user("c", leaf.as_deref(), "theirs", 3));
    until(&engine, |c| c[0].elsewhere).await;
    all_exited(dir.path()).await;

    let copy = dir.path().join("sessions/--fallback--/s1.jsonl");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::copy(&path, &copy).unwrap();
    // Linux file times are coarse, so the append alone may not make the original newer.
    std::fs::File::options()
        .write(true)
        .open(&copy)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH)
        .unwrap();
    append(&path, &user("d", Some("c"), "latest", 4));
    until(&engine, |c| last_prompt(&c[0]) == Some("latest")).await;
    let mut feed = piron_engine::feed::Feed::new(engine.clone(), "s1".into(), true);
    let frame = feed.frame().await.unwrap();
    assert!(frame["ids"].as_array().unwrap().contains(&json!("d")));
    changes.borrow_and_update();
    std::fs::remove_file(&path).unwrap();
    tokio::time::timeout(Duration::from_secs(5), changes.changed())
        .await
        .expect("deleting the winning copy must update the chat feed")
        .unwrap();
    let frame = feed.frame().await.unwrap();
    assert!(!frame["ids"].as_array().unwrap().contains(&json!("d")));
    assert_eq!(last_prompt(&engine.chats()[0]), Some("theirs"));

    changes.borrow_and_update();
    std::fs::remove_file(&copy).unwrap();
    tokio::time::timeout(Duration::from_secs(5), changes.changed())
        .await
        .expect("deleting the last copy must end the chat feed")
        .unwrap();
    assert!(feed.frame().await.is_err());
    until(&engine, <[ChatInfo]>::is_empty).await;
    engine.shutdown().await.unwrap();
}

async fn tool(engine: &Engine, tool: &str, args: Value) -> anyhow::Result<Value> {
    piron_engine::tools::call(engine, tool.parse().unwrap(), args).await
}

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

async fn last_reply(engine: &Engine, id: &str) -> String {
    until(engine, |c| c[0].status == Status::Idle).await;
    let view = engine.view(id, Window::Latest(40)).await.unwrap();
    let parts = &view.page.messages.last().unwrap().parts;
    match parts.last().unwrap() {
        Part::Text { text } => text.clone(),
        other => panic!("{other:?}"),
    }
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
    assert_eq!(view["chat"]["status"], "awaitingInput");
    assert_eq!(
        view["read"]["pendingInput"],
        json!({"id": "d1", "dialog": "select", "title": "Pick one", "message": null,
               "options": ["red", "blue"], "prefill": null})
    );
    let wrong = json!({"chat": id, "id": "d1", "value": "green"});
    let refused = tool(&engine, "respond_to_input", wrong).await.unwrap_err();
    assert!(refused.to_string().contains("options"), "{refused:#}");
    let answer = json!({"chat": id, "id": "d1", "value": "blue"});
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
    assert_eq!(last_reply(&engine, &id).await, "You picked cancelled.");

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
async fn queued_prompts_can_be_edited_deleted_and_sent_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    assert_eq!(
        tool(&engine, "get_settings", json!({})).await.unwrap()["sendBehavior"],
        "queue"
    );
    let id = engine.create(dir.path()).await.unwrap();
    engine.send(&id, "ask", Vec::new()).await.unwrap();
    until(&engine, |c| c[0].status == Status::AwaitingInput).await;
    assert!(
        tool(
            &engine,
            "move_chat",
            json!({"chat": id, "project": dir.path()}),
        )
        .await
        .is_err()
    );
    let image = piron_engine::transcript::Image {
        mime_type: "image/png".into(),
        data: "aGk=".into(),
    };
    assert_eq!(
        tool(
            &engine,
            "send_message",
            json!({"chat": id, "text": "first", "images": [image]})
        )
        .await
        .unwrap()["delivery"],
        "queued"
    );
    engine
        .send(&id, "steer this now", Vec::new())
        .await
        .unwrap();
    let view = engine.view(&id, Window::Latest(40)).await.unwrap();
    let steering = view
        .queued
        .iter()
        .find(|message| message.text == "steer this now")
        .unwrap();
    let steer_id = steering.id.clone();
    tool(
        &engine,
        "steer_queued_message",
        json!({"chat": id, "id": steer_id}),
    )
    .await
    .unwrap();
    let steered = view_until(&engine, &id, |view| {
        view.run
            .as_ref()
            .is_some_and(|run| run.steering == ["steer this now"])
    })
    .await;
    assert_eq!(steered.queued.len(), 1);
    assert_eq!(steered.queued[0].text, "first");
    assert!(
        tool(
            &engine,
            "steer_queued_message",
            json!({"chat": id, "id": steer_id})
        )
        .await
        .is_err()
    );
    assert_eq!(
        tool(&engine, "get_settings", json!({})).await.unwrap()["sendBehavior"],
        "queue"
    );
    engine.send(&id, "remove this", Vec::new()).await.unwrap();
    engine.send(&id, "last", Vec::new()).await.unwrap();
    let mut feed = piron_engine::feed::Feed::new(engine.clone(), id.clone(), true);
    let frame = feed.frame().await.unwrap();
    let queued = frame["queued"].as_array().unwrap();
    assert_eq!(queued.len(), 3);
    assert_eq!(queued[0]["images"], 1);
    let first = queued[0]["id"].clone();
    let removed = queued[1]["id"].clone();
    tool(
        &engine,
        "edit_queued_message",
        json!({"chat": id, "id": first, "text": "revised"}),
    )
    .await
    .unwrap();
    tool(
        &engine,
        "delete_queued_message",
        json!({"chat": id, "id": removed}),
    )
    .await
    .unwrap();
    let view = engine.view(&id, Window::Latest(40)).await.unwrap();
    assert_eq!(
        view.queued
            .iter()
            .map(|q| q.text.as_str())
            .collect::<Vec<_>>(),
        ["revised", "last"]
    );
    assert_eq!(
        view.page
            .messages
            .iter()
            .filter(|m| m.role == Role::User)
            .count(),
        1,
        "waiting prompts aren't transcript messages"
    );
    assert!(
        tool(
            &engine,
            "delete_queued_message",
            json!({"chat": id, "id": removed})
        )
        .await
        .is_err()
    );
    tool(
        &engine,
        "respond_to_input",
        json!({"chat": id, "id": "d1", "value": "blue"}),
    )
    .await
    .unwrap();
    // The run can settle before its RPC acknowledgement removes the queued draft.
    let view = view_until(&engine, &id, |view| {
        view.chat.status == Status::Idle
            && last_prompt(&view.chat) == Some("last")
            && view.queued.is_empty()
    })
    .await;
    let prompts: Vec<_> = view
        .page
        .messages
        .iter()
        .filter(|m| m.role == Role::User)
        .map(|m| {
            m.parts
                .iter()
                .filter_map(|part| match part {
                    Part::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<String>()
        })
        .collect();
    assert_eq!(prompts, ["ask", "steer this now", "revised", "last"]);
    let revised = view
        .page
        .messages
        .iter()
        .find(|m| {
            m.role == Role::User
                && matches!(m.parts.first(), Some(Part::Text { text }) if text == "revised")
        })
        .unwrap();
    assert_eq!(engine.image(&id, &revised.id, 0).await.unwrap(), image);
    assert!(
        tool(
            &engine,
            "edit_queued_message",
            json!({"chat": id, "id": first, "text": "too late"})
        )
        .await
        .is_err()
    );

    engine.send(&id, "ask", Vec::new()).await.unwrap();
    until(&engine, |c| c[0].status == Status::AwaitingInput).await;
    engine
        .send(&id, "compaction-budget", Vec::new())
        .await
        .unwrap();
    engine
        .send(&id, "after budget failure", Vec::new())
        .await
        .unwrap();
    tool(
        &engine,
        "respond_to_input",
        json!({"chat": id, "id": "d1", "value": "blue"}),
    )
    .await
    .unwrap();
    let failed = view_until(&engine, &id, |view| {
        view.chat.status == Status::Failed && view.queued.len() == 1
    })
    .await;
    assert_eq!(
        failed.failure.as_deref(),
        Some("Auto-compaction failed: monthly spend limit")
    );
    assert_eq!(failed.queued[0].text, "after budget failure");
    let mut alerts = engine.alerts();
    job(
        &engine,
        &id,
        json!({
            "action": "start", "title": "Check build", "command": "true", "timeout_seconds": 5,
            "on_success": {"notify_user": true, "resume_chat": "Review the result."},
        }),
    )
    .await;
    job_alert(&mut alerts).await;
    let dispatched = view_until(&engine, &id, |view| view.queued.is_empty());
    assert!(
        tokio::time::timeout(Duration::from_millis(250), dispatched)
            .await
            .is_err(),
        "job completion must not restart a paused queue"
    );
    tool(&engine, "resume_queue", json!({"chat": id}))
        .await
        .unwrap();
    view_until(&engine, &id, |view| {
        view.chat.status == Status::Idle
            && last_prompt(&view.chat) == Some("after budget failure")
            && view
                .page
                .messages
                .iter()
                .rev()
                .find(|m| matches!(m.role, Role::User | Role::System))
                .is_some_and(|m| m.role == Role::System)
    })
    .await;

    engine.send(&id, "ask", Vec::new()).await.unwrap();
    until(&engine, |c| c[0].status == Status::AwaitingInput).await;
    engine.send(&id, "never send", Vec::new()).await.unwrap();
    engine.interrupt(&id).await.unwrap();
    until(&engine, |c| c[0].status == Status::Idle).await;
    assert!(
        engine
            .view(&id, Window::Latest(40))
            .await
            .unwrap()
            .queued
            .is_empty()
    );

    tool(&engine, "set_settings", json!({"sendBehavior": "steer"}))
        .await
        .unwrap();
    engine.send(&id, "ask", Vec::new()).await.unwrap();
    until(&engine, |c| c[0].status == Status::AwaitingInput).await;
    assert_eq!(
        engine
            .send(&id, "change direction", Vec::new())
            .await
            .unwrap()
            .0,
        Delivery::Queued
    );
    let mut changes = engine.subscribe_chat(&id).unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let view = engine.view(&id, Window::Latest(40)).await.unwrap();
            if view
                .run
                .as_ref()
                .is_some_and(|run| run.steering == ["change direction"])
            {
                assert!(
                    view.queued.is_empty(),
                    "steering goes to pi, not the waiting queue"
                );
                break;
            }
            changes.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    engine.interrupt(&id).await.unwrap();
    engine.shutdown().await.unwrap();
}

async fn listed(engine: &Engine, args: Value) -> Vec<String> {
    let chats = tool(engine, "list_chats", args).await.unwrap();
    ids(&chats["chats"])
}

fn ids(chats: &Value) -> Vec<String> {
    let chats = chats.as_array().unwrap().iter();
    chats
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect()
}

async fn groups(engine: &Engine, args: Value) -> Vec<(Value, u64, Vec<String>)> {
    let groups = tool(engine, "list_chat_groups", args).await.unwrap();
    let groups = groups["groups"].as_array().unwrap().iter();
    groups
        .map(|g| {
            (
                g["project"]["id"].clone(),
                g["total"].as_u64().unwrap(),
                ids(&g["chats"]),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn chats_list_by_project_until_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("sessions/--app--");
    std::fs::create_dir_all(&folder).unwrap();
    let user = |at: i64| {
        let message = json!({"role": "user", "content": "hi", "timestamp": at});
        json!({"type": "message", "id": format!("m{at}"), "parentId": null, "timestamp": "2026-05-01T10:00:00.000Z", "message": message})
    };
    let home = dir.path().display().to_string();
    for (id, at, cwd) in [
        ("a", 1_000, "/work/app"),
        ("b", 2_000, "/work/app"),
        ("c", 3_000, "/work/app"),
        ("d", 4_000, home.as_str()),
    ] {
        let header = json!({"type": "session", "version": 3, "id": id, "timestamp": "2026-05-01T10:00:00.000Z", "cwd": cwd});
        std::fs::write(
            folder.join(format!("{id}.jsonl")),
            format!("{header}\n{}\n", user(at)),
        )
        .unwrap();
    }
    let copy = dir.path().join("sessions/--elsewhere--");
    std::fs::create_dir_all(&copy).unwrap();
    std::fs::copy(folder.join("b.jsonl"), copy.join("b.jsonl")).unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let app = json!("/work/app");
    assert_eq!(
        groups(&engine, json!({"limit": 2})).await,
        [
            (Value::Null, 1, vec!["d".into()]),
            (app.clone(), 3, vec!["c".into(), "b".into()])
        ]
    );
    let more = json!({"limit": 2, "more": [{"project": "/work/app", "limit": 12}]});
    assert_eq!(groups(&engine, more).await[1].2, ["c", "b", "a"]);

    let destination = dir.path().join("another-project");
    let real = dir.path().join("project-folder");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &destination).unwrap();
    tool(
        &engine,
        "move_chat",
        json!({"chat": "b", "project": destination}),
    )
    .await
    .unwrap();
    assert!(!folder.join("b.jsonl").exists() && !copy.join("b.jsonl").exists());
    let index =
        piron_engine::index::Index::load(&engine.config().state_dir.join("index.json")).unwrap();
    let moved = index.find("b").unwrap().0.to_owned();
    assert!(moved.exists());
    let moved_groups = groups(&engine, json!({})).await;
    assert_eq!(moved_groups.len(), 3);
    assert!(moved_groups.iter().any(|(project, total, chats)| {
        *project == json!(destination) && *total == 1 && chats == &["b"]
    }));
    tool(&engine, "delete_chat", json!({"chat": "b"}))
        .await
        .unwrap();
    assert!(!moved.exists());
    assert_eq!(listed(&engine, json!({})).await, ["d", "c", "a"]);
    assert_eq!(groups(&engine, json!({})).await[1].1, 2);
    assert!(!folder.join("b.jsonl").exists() && !copy.join("b.jsonl").exists());
    assert!(
        tool(&engine, "delete_chat", json!({"chat": "b"}))
            .await
            .is_err()
    );
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_a_chat_preserves_its_session_and_resumes_in_the_destination() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("old");
    let destination = dir.path().join("new project");
    std::fs::create_dir(&original).unwrap();
    std::fs::create_dir(&destination).unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(&original).await.unwrap();
    engine.send(&id, "hi", Vec::new()).await.unwrap();
    until(&engine, |c| {
        c[0].status == Status::Idle && last_prompt(&c[0]) == Some("hi")
    })
    .await;
    tool(
        &engine,
        "rename_chat",
        json!({"chat": id, "title": "Keep this title"}),
    )
    .await
    .unwrap();
    let source = dir.path().join(format!("sessions/--fake--/{id}.jsonl"));
    let before = std::fs::read_to_string(&source).unwrap();
    let page = engine.view(&id, Window::Latest(40)).await.unwrap().page;
    let mut changed = engine.subscribe_chat(&id).unwrap();

    assert!(
        tool(
            &engine,
            "move_chat",
            json!({"chat": id, "project": dir.path().join("missing")})
        )
        .await
        .is_err()
    );
    assert_eq!(std::fs::read_to_string(&source).unwrap(), before);

    tool(
        &engine,
        "move_chat",
        json!({"chat": id, "project": destination}),
    )
    .await
    .unwrap();
    changed.changed().await.unwrap();
    let listed = tool(&engine, "list_chats", json!({})).await.unwrap();
    let cwd = destination.clone();
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["chats"][0]["id"], id);
    assert_eq!(listed["chats"][0]["cwd"], json!(cwd));
    assert_eq!(listed["chats"][0]["title"], "Keep this title");
    assert!(!source.exists());

    let index =
        piron_engine::index::Index::load(&engine.config().state_dir.join("index.json")).unwrap();
    let (moved, _) = index.find(&id).unwrap();
    let moved = moved.to_owned();
    let contents = std::fs::read_to_string(&moved).unwrap();
    let (header, history) = contents.split_once('\n').unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(header).unwrap()["cwd"],
        json!(cwd)
    );
    assert_eq!(history, before.split_once('\n').unwrap().1);
    assert_eq!(
        engine.view(&id, Window::Latest(40)).await.unwrap().page,
        page
    );
    all_exited(dir.path()).await;

    tool(
        &engine,
        "move_chat",
        json!({"chat": id, "project": destination}),
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read_to_string(&moved).unwrap(), contents);
    engine.shutdown().await.unwrap();

    let restarted = self::engine(dir.path(), Duration::from_secs(60)).await;
    assert_eq!(restarted.chats()[0].cwd, cwd);
    restarted.send(&id, "edit", Vec::new()).await.unwrap();
    until(&restarted, |c| {
        c[0].status == Status::Idle && last_prompt(&c[0]) == Some("edit")
    })
    .await;
    assert!(destination.join("new.txt").exists());
    assert!(!original.join("new.txt").exists());
    assert!(
        std::fs::read_to_string(&moved)
            .unwrap()
            .starts_with(&contents)
    );
    restarted.shutdown().await.unwrap();
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

async fn turn_changes(engine: &Engine, id: &str, runs: usize) -> (Vec<Value>, Vec<Value>) {
    for _ in 0..250 {
        // Wait for both the removed snapshot and saved diff before reading the view.
        let saved = engine.run_counts(id).await.unwrap().len() == runs;
        let stored = saved && std::fs::read_dir(state_runs(engine)).map_or(0, Iterator::count) == 0;
        let view = tool(engine, "chat_view", json!({"chat": id}))
            .await
            .unwrap();
        let read = &view["read"];
        let messages = read["messages"].as_array().unwrap().clone();
        let settled = view["chat"]["status"] == "idle";
        let changes = read["turnChanges"].as_array().unwrap().clone();
        let users = messages.iter().filter(|m| m["role"] == "user").count();
        if stored && settled && users == runs && !changes.is_empty() {
            return (changes, messages);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the run's changes never showed");
}

fn state_runs(engine: &Engine) -> PathBuf {
    engine.config().state_dir.join("changes/runs")
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_changes_leave_out_what_the_chat_didnt_change() {
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("not-git");
    std::fs::create_dir(&other).unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(&other).await.unwrap();
    let details = tool(&engine, "chat_details", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        details["changes"],
        json!({"files": 0, "additions": 0, "deletions": 0})
    );
    assert_eq!(details["changesError"], Value::Null);
    assert_eq!(details["spent"], json!({"tokens": 0, "cost": 0.0}));

    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("old.txt"), "old\n").unwrap();
    let id = engine.create(&repo).await.unwrap();
    engine.send(&id, "edit", Vec::new()).await.unwrap();
    turn_changes(&engine, &id, 1).await;
    let diff = tool(&engine, "chat_changes", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        diff["files"],
        json!([{"path": "a.txt"}, {"path": "new.txt"}, {"path": "secret.env"}]),
        "a repo without commits, and old.txt was there before the chat"
    );
    assert_eq!(
        git(&repo, &["status", "--porcelain"]),
        "?? a.txt\n?? new.txt\n?? old.txt\n?? secret.env\n"
    );
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn each_run_keeps_what_it_changed_without_touching_the_repo() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    std::fs::write(repo.join("b.txt"), "one\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "secret.env\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "start"]);
    std::fs::write(repo.join("b.txt"), "two\n").unwrap();
    git(&repo, &["add", "b.txt"]);
    let status = git(&repo, &["status", "--porcelain"]);
    let objects = git(&repo, &["count-objects"]);

    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(&repo).await.unwrap();
    engine.send(&id, "edit", Vec::new()).await.unwrap();
    let (changes, messages) = turn_changes(&engine, &id, 1).await;
    assert_eq!(changes.len(), 1);
    let run = &changes[0];
    assert_eq!(
        (&run["files"], &run["additions"], &run["deletions"]),
        (&json!(2), &json!(2), &json!(0))
    );
    assert_eq!(run["after"], messages.last().unwrap()["id"]);
    until(&engine, |chats| chats[0].title.is_some()).await;
    append(
        &dir.path().join(format!("sessions/--fake--/{id}.jsonl")),
        &json!({
            "type": "compaction", "id": "footer-compaction", "parentId": run["after"],
            "timestamp": chrono::Utc::now().to_rfc3339(), "summary": "Earlier work",
            "firstKeptEntryId": messages[0]["id"], "tokensBefore": 1000
        }),
    );
    let (noted, with_note) = turn_changes(&engine, &id, 1).await;
    assert_eq!(with_note.last().unwrap()["role"], "system");
    assert_eq!(
        noted[0]["after"], run["after"],
        "a trailing compaction does not take the reply's diff"
    );

    let diff = tool(
        &engine,
        "turn_changes",
        json!({"chat": id, "turn": run["turn"]}),
    )
    .await
    .unwrap();
    assert_eq!(
        diff["files"],
        json!([{"path": "a.txt"}, {"path": "new.txt"}])
    );
    let patch = diff["patch"].as_str().unwrap();
    assert!(
        patch.contains("+changed") && !patch.contains("secret"),
        "{patch}"
    );

    let mut feed = piron_engine::feed::Feed::new(engine.clone(), id.clone(), true);
    let first = feed.frame().await.unwrap();
    assert_eq!(first["turnChanges"][0]["after"], run["after"]);
    engine.send(&id, "ask", Vec::new()).await.unwrap();
    view_until(&engine, &id, |view| {
        view.chat.status == Status::AwaitingInput
    })
    .await;
    let running = tool(&engine, "chat_view", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(running["read"]["turnChanges"][0]["after"], run["after"]);
    let frame = feed.frame().await.unwrap();
    assert_eq!(frame["turnChanges"][0]["after"], run["after"]);

    tool(
        &engine,
        "respond_to_input",
        json!({"chat": id, "id": "d1", "value": "red"}),
    )
    .await
    .unwrap();
    let (changes, messages) = turn_changes(&engine, &id, 2).await;
    let second = messages.iter().rposition(|m| m["role"] == "user").unwrap();
    assert_eq!(changes.len(), 1);
    let reply = messages[..second]
        .iter()
        .rfind(|message| message["role"] == "assistant")
        .unwrap();
    assert_eq!(changes[0]["after"], reply["id"]);

    let details = tool(&engine, "chat_details", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        details["changes"],
        json!({"files": 2, "additions": 2, "deletions": 0}),
        "b.txt was staged before the chat"
    );
    assert_eq!(details["compactions"], 1);
    assert_eq!(details["pullRequests"], json!([]));

    assert_eq!(status, "M  b.txt\n");
    let status = git(&repo, &["status", "--porcelain"]);
    assert_eq!(
        status, " M a.txt\nM  b.txt\n?? new.txt\n",
        "your staged change stays staged"
    );
    assert_eq!(
        git(&repo, &["count-objects"]),
        objects,
        "the repo got no objects"
    );

    engine.send(&id, "commit", Vec::new()).await.unwrap();
    turn_changes(&engine, &id, 3).await;
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    let chat = tool(&engine, "chat_changes", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        chat["files"],
        json!([{"path": "a.txt"}, {"path": "new.txt"}]),
        "the chat's work outlives its commit"
    );
    assert_eq!(
        (&chat["additions"], &chat["deletions"]),
        (&json!(3), &json!(0))
    );
    let patch = chat["patch"].as_str().unwrap();
    assert!(
        patch.contains(" one\n+changed\n+again\n") && !patch.contains("secret"),
        "{patch}"
    );
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_changes_and_details_show_live_edits_during_a_running_turn() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    std::fs::write(repo.join("b.txt"), "one\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "secret.env\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "start"]);
    std::fs::write(repo.join("b.txt"), "preexisting\n").unwrap();
    let objects = git(&repo, &["count-objects"]);

    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(&repo).await.unwrap();

    engine.send(&id, "ask", Vec::new()).await.unwrap();
    view_until(&engine, &id, |view| {
        view.chat.status == Status::AwaitingInput
    })
    .await;
    let empty = tool(&engine, "chat_details", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        empty["changes"],
        json!({"files": 0, "additions": 0, "deletions": 0})
    );

    std::fs::write(repo.join("a.txt"), "one\nturn1\n").unwrap();
    std::fs::write(repo.join("new.txt"), "hello\n").unwrap();
    std::fs::write(repo.join("secret.env"), "secret\n").unwrap();

    let live_details = tool(&engine, "chat_details", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        live_details["changes"],
        json!({"files": 2, "additions": 2, "deletions": 0}),
        "first turn shows live edits while leaving out pre-existing and ignored files"
    );
    let live_diff = tool(&engine, "chat_changes", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        live_diff["files"],
        json!([{"path": "a.txt"}, {"path": "new.txt"}])
    );
    let patch = live_diff["patch"].as_str().unwrap();
    assert!(
        patch.contains("+turn1")
            && patch.contains("+hello")
            && !patch.contains("preexisting")
            && !patch.contains("secret"),
        "{patch}"
    );
    assert_eq!(
        git(&repo, &["count-objects"]),
        objects,
        "live preview must not write objects into the user's repo"
    );

    tool(
        &engine,
        "respond_to_input",
        json!({"chat": id, "id": "d1", "value": "red"}),
    )
    .await
    .unwrap();
    turn_changes(&engine, &id, 1).await;
    git(&repo, &["add", "a.txt", "new.txt"]);
    git(&repo, &["commit", "-qm", "turn 1"]);

    engine.send(&id, "ask", Vec::new()).await.unwrap();
    view_until(&engine, &id, |view| {
        view.chat.status == Status::AwaitingInput
    })
    .await;
    std::fs::write(repo.join("a.txt"), "one\nturn1\nturn2\n").unwrap();
    std::fs::remove_file(repo.join("new.txt")).unwrap();
    std::fs::write(repo.join("second.txt"), "two\n").unwrap();

    let combined_details = tool(&engine, "chat_details", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        combined_details["changes"],
        json!({"files": 2, "additions": 3, "deletions": 0}),
        "second turn folds live edits onto saved runs and drops reverted files"
    );
    let combined_diff = tool(&engine, "chat_changes", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(
        combined_diff["files"],
        json!([{"path": "a.txt"}, {"path": "second.txt"}])
    );
    let patch = combined_diff["patch"].as_str().unwrap();
    assert!(
        patch.contains(" one\n+turn1\n+turn2\n")
            && patch.contains("+two")
            && !patch.contains("new.txt"),
        "{patch}"
    );

    tool(
        &engine,
        "respond_to_input",
        json!({"chat": id, "id": "d1", "value": "blue"}),
    )
    .await
    .unwrap();
    turn_changes(&engine, &id, 2).await;
    let remaining: Vec<_> = std::fs::read_dir(state_runs(&engine)).unwrap().collect();
    assert!(
        remaining.is_empty(),
        "live previews and finished runs must clean up scratch dirs: {remaining:?}"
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
    let vocabulary = || {
        let bytes = std::fs::read(dir.path().join("pi.log-vocabulary")).unwrap();
        serde_json::from_slice::<Vec<String>>(&bytes).unwrap()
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

    tool(
        &engine,
        "polish_dictation",
        json!({"project": project, "text": "uh fix room"}),
    )
    .await
    .unwrap();
    let draft = vocabulary();
    assert_eq!(draft, ["Piron", "rune", "happy-dom", "httpx"]);

    std::fs::write(project.join("package.json"), "not JSON").unwrap();
    let result = tool(
        &engine,
        "polish_dictation",
        json!({"chat": id, "text": "uh fix room"}),
    )
    .await
    .unwrap();
    assert_eq!(result["text"], "Fix room. (default, low)");
    let chat = vocabulary();
    for term in ["Piron", "rune", "relay.rs", "WebSocket", "GPUI", "Parakeet"] {
        assert!(
            chat.iter().any(|t| t == term),
            "{term} missing from {chat:?}"
        );
    }
    assert!(!chat.iter().any(|t| t == "happy-dom" || t == "Check"));
    tool(&engine, "polish_dictation", json!({"text": "uh fix room"}))
        .await
        .unwrap();
    assert!(vocabulary().is_empty());
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn chats_are_titled_as_soon_as_they_start() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("sessions/--old--/old.jsonl");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    let header = json!({"type": "session", "version": 3, "id": "old", "timestamp": "2026-05-01T10:00:00.000Z", "cwd": dir.path()});
    let message = json!({"role": "user", "content": "rename the old module", "timestamp": 1_000});
    let first = json!({"type": "message", "id": "m1", "parentId": null, "timestamp": "2026-05-01T10:00:00.000Z", "message": message});
    std::fs::write(&old, format!("{header}\n{first}\n")).unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let title = |chat: &ChatInfo| chat.title.clone();
    let saved = |chat: &ChatInfo| chat.summary.as_ref().and_then(|s| s.title.clone());

    let id = engine.create(dir.path()).await.unwrap();
    engine
        .send(&id, "fix the build please", Vec::new())
        .await
        .unwrap();
    let chats = until(&engine, |c| c.iter().any(|c| title(c).is_some())).await;
    let chat = chats.iter().find(|c| c.id == id).unwrap();
    assert_eq!(title(chat).as_deref(), Some("Fix The Build"));
    until(&engine, |c| {
        c.iter()
            .any(|c| saved(c).as_deref() == Some("Fix The Build"))
    })
    .await;
    engine.send(&id, "and the tests", Vec::new()).await.unwrap();

    engine.send("old", "more", Vec::new()).await.unwrap();
    let old = |c: &[ChatInfo]| c.iter().any(|c| c.id == "old" && saved(c).is_some());
    let chats = until(&engine, old).await;
    let chat = chats.iter().find(|c| c.id == "old").unwrap();
    assert_eq!(saved(chat).as_deref(), Some("Rename The Old"));
    let asked = std::fs::read_to_string(dir.path().join("pi.log-titles")).unwrap();
    assert_eq!(asked, "fix the build\nrename the old\n");

    let heard = json!({"text": " uh fix the um build "});
    let polished = tool(&engine, "polish_dictation", heard.clone())
        .await
        .unwrap();
    assert_eq!(polished, json!({"text": "Fix the build. (default, low)"}));
    let blank = tool(&engine, "polish_dictation", json!({"text": " "})).await;
    assert!(blank.is_err());

    let unknown = json!({"sidecarModel": "fake/none"});
    let refused = tool(&engine, "set_settings", unknown).await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("no model fake/none"),
        "{refused:#}"
    );
    let unknown = json!({"guiModel": "fake/none"});
    assert!(tool(&engine, "set_settings", unknown).await.is_err());
    let picked = json!({"sidecarModel": "fake/quick", "notify": "always", "openAtLogin": false, "expandTools": true, "sendBehavior": "queue",
        "toolRouting": false, "backgroundJobs": false, "secondOpinion": true, "browserUse": true, "computerUse": false, "guiModel": "fake/quick", "guiThinking": "low",
        "chatModels": ["fake/quick"]});
    let saved = tool(&engine, "set_settings", picked.clone()).await.unwrap();
    assert_eq!(saved, picked);
    let polished = tool(&engine, "polish_dictation", heard).await.unwrap();
    assert_eq!(
        polished,
        json!({"text": "Fix the build. (fake/quick, low)"})
    );
    assert_eq!(
        tool(&engine, "get_settings", json!({})).await.unwrap(),
        picked
    );
    let gui = engine.create(dir.path()).await.unwrap();
    engine
        .send(&gui, "open the page", Vec::new())
        .await
        .unwrap();
    until(&engine, |c| {
        c.iter()
            .any(|c| c.id == gui && last_prompt(c) == Some("open the page"))
    })
    .await;
    let log = std::fs::read_to_string(dir.path().join("pi.log")).unwrap();
    let start = log
        .lines()
        .find(|l| l.starts_with("start") && l.contains(&gui))
        .unwrap();
    assert!(
        start.ends_with(&format!(
            " --extension {} --extension {}",
            dir.path().join("extensions/second-opinion.js").display(),
            dir.path().join("extensions/gui.js").display()
        )),
        "{start}"
    );
    let kept = Settings::load(&engine.config().state_dir).unwrap();
    assert_eq!(
        (
            kept.sidecar_model.as_deref(),
            kept.notify,
            kept.background_jobs
        ),
        (Some("fake/quick"), Notify::Always, false)
    );
    let (_, env) = piron_engine::agent_tools::pi_options(dir.path(), &kept);
    assert!(
        env.iter()
            .any(|(k, v)| k == "PIRON_BACKGROUND_JOBS" && v == "0")
    );
    assert!(
        env.iter()
            .any(|(k, v)| k == "PIRON_CHAT_MODELS" && v == "fake/quick")
    );
    let old = tempfile::tempdir().unwrap();
    std::fs::write(
        Settings::path(old.path()),
        r#"{"secondOpinion": false, "secondOpinionReviewers": [{"model": "fake/quick", "thinking": "high"}]}"#,
    )
    .unwrap();
    assert!(!Settings::load(old.path()).unwrap().second_opinion);

    let item = piron_engine::login::path(&engine.config().home);
    assert!(!item.exists());
    let on = json!({"sidecarModel": "fake/quick", "notify": "always", "openAtLogin": true, "expandTools": true});
    tool(&engine, "set_settings", on).await.unwrap();
    let written = std::fs::read_to_string(&item).unwrap();
    assert!(
        written.contains("Piron.app") && written.contains("--hidden"),
        "{written}"
    );
    tool(&engine, "set_settings", picked).await.unwrap();
    assert!(!item.exists());
    engine.shutdown().await.unwrap();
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
    changes.changed().await.unwrap();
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
    let wait = async {
        let mut changes = engine.subscribe_chat(&id).unwrap();
        loop {
            let log = std::fs::read_to_string(dir.path().join("pi.log")).unwrap();
            if log.lines().any(|line| line == "compacting") {
                break;
            }
            changes.changed().await.unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(5), wait)
        .await
        .unwrap();
    let compacting = engine.view(&id, Window::Latest(40)).await.unwrap();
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
async fn a_message_can_carry_images() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let png = json!({"mimeType": "image/png", "data": "iVBORw0KGgo="});
    let made = tool(
        &engine,
        "create_chat",
        json!({"project": dir.path(), "images": [png]}),
    )
    .await
    .unwrap();
    assert_eq!(made["delivery"], "run", "{made}");
    let id = made["chatId"].as_str().unwrap().to_owned();
    until(&engine, |c| {
        c[0].status == Status::Idle && c[0].summary.is_some()
    })
    .await;
    let view = tool(&engine, "chat_view", json!({"chat": id}))
        .await
        .unwrap();
    let first = &view["read"]["messages"][0];
    assert_eq!(
        first["parts"],
        json!([{"kind": "image", "index": 0}]),
        "{first}"
    );
    let image = json!({"chat": id, "message": first["id"], "index": 0});
    assert_eq!(tool(&engine, "chat_image", image).await.unwrap(), png);
    assert_eq!(engine.chats()[0].title, None);

    let tiff = json!({"chat": id, "text": "and this", "images": [{"mimeType": "image/tiff", "data": "AA=="}]});
    let refused = tool(&engine, "send_message", tiff).await.unwrap_err();
    assert!(refused.to_string().contains("image/tiff"), "{refused:#}");
    let empty = json!({"chat": id, "text": " "});
    assert!(tool(&engine, "send_message", empty).await.is_err());
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn attachment_files_belong_to_sessions_and_survive_terminal_forks() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("pi data ü");
    std::fs::create_dir(&home).unwrap();
    let app = engine(&home, Duration::from_secs(60)).await;
    let image_id = uuid::Uuid::new_v4().to_string();
    let image = json!({
        "mimeType": "image/jpeg", "data": "aGk=",
        "file": {"id": image_id, "original": {"mimeType": "image/png", "data": "b3JpZ2luYWw="}}
    });
    let prompt = format!("before [Image 1](attachment:{image_id}) after");
    let first = tool(
        &app,
        "create_chat",
        json!({"project": home, "prompt": prompt, "images": [image]}),
    )
    .await
    .unwrap();
    let id = first["chatId"].as_str().unwrap();
    let folder = home.join("attachments").join(id);
    let path = folder.join(format!("{image_id}.png"));
    assert_eq!(
        first["text"],
        format!("before [Image 1](<{}>) after", path.display())
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"original");
    assert_eq!(
        std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    until(&app, |chats| {
        chats
            .iter()
            .all(|c| c.status == Status::Idle && c.summary.is_some())
    })
    .await;
    let view = app.view(id, Window::Latest(40)).await.unwrap();
    let user = view
        .page
        .messages
        .iter()
        .find(|m| m.role == Role::User)
        .unwrap();
    let saved_image = app.image(id, &user.id, 0).await.unwrap();
    assert_eq!(
        saved_image.data, "aGk=",
        "pi keeps the model image, not the original PNG"
    );

    let second = tool(
        &app,
        "create_chat",
        json!({"project": home, "images": [image]}),
    )
    .await
    .unwrap();
    let second_id = second["chatId"].as_str().unwrap();
    let second_path = home
        .join("attachments")
        .join(second_id)
        .join(format!("{image_id}.png"));
    assert_ne!(path, second_path);
    assert_eq!(std::fs::read(&second_path).unwrap(), b"original");
    until(&app, |chats| {
        chats
            .iter()
            .all(|c| c.status == Status::Idle && c.summary.is_some())
    })
    .await;
    app.shutdown().await.unwrap();
    drop(app);
    assert!(
        path.exists(),
        "attachments do not need a running GUI or engine"
    );

    let fork = uuid::Uuid::new_v4().to_string();
    let sessions = home.join("sessions/--fake--");
    let original = std::fs::read_to_string(sessions.join(format!("{id}.jsonl"))).unwrap();
    let (header, entries) = original.split_once('\n').unwrap();
    let mut header: Value = serde_json::from_str(header).unwrap();
    header["id"] = json!(fork);
    // The copied attachment is on an inactive branch, and another writer escapes Unicode.
    let branch = json!({"type": "message", "id": "new-leaf", "parentId": null,
        "timestamp": "2026-05-02T10:00:00.000Z", "message": {"role": "user", "content": "another branch", "timestamp": 1777716000000_i64}});
    let contents = format!("{header}\n{entries}{branch}\n").replace('ü', "\\u00fc");
    std::fs::write(sessions.join(format!("{fork}.jsonl")), contents).unwrap();
    // Cleanup runs after a delete answers; shutting down waits for it.
    let app = engine(&home, Duration::from_secs(60)).await;
    app.delete(id).await.unwrap();
    app.shutdown().await.unwrap();
    assert!(
        path.exists(),
        "the terminal fork still references this image"
    );
    let app = engine(&home, Duration::from_secs(60)).await;
    app.delete(&fork).await.unwrap();
    app.shutdown().await.unwrap();
    assert!(!folder.exists(), "the last referencing session was deleted");
    assert!(second_path.exists(), "another chat owns its own copy");
    let app = engine(&home, Duration::from_secs(60)).await;
    app.delete(second_id).await.unwrap();
    app.shutdown().await.unwrap();
    assert!(!second_path.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_attachments_are_only_written_when_dispatched() {
    let dir = tempfile::tempdir().unwrap();
    let app = engine(dir.path(), Duration::from_secs(60)).await;
    let id = app.create(dir.path()).await.unwrap();
    app.send(&id, "ask", Vec::new()).await.unwrap();
    until(&app, |chats| chats[0].status == Status::AwaitingInput).await;
    let image_id = uuid::Uuid::new_v4().to_string();
    let image = json!({"mimeType": "image/png", "data": "aGk=", "file": {"id": image_id}});
    let sent = tool(
        &app,
        "send_message",
        json!({"chat": id, "text": "queued", "images": [image]}),
    )
    .await
    .unwrap();
    assert_eq!(sent["delivery"], "queued");
    let path = dir
        .path()
        .join("attachments")
        .join(&id)
        .join(format!("{image_id}.png"));
    assert!(!path.exists());
    let view = app.view(&id, Window::Latest(40)).await.unwrap();
    app.delete_queued(&id, &view.queued[0].id).await.unwrap();
    assert!(!path.exists(), "discarding a queued image leaves no files");
    tool(
        &app,
        "send_message",
        json!({"chat": id, "text": "queued", "images": [image]}),
    )
    .await
    .unwrap();
    tool(
        &app,
        "respond_to_input",
        json!({"chat": id, "id": "d1", "value": "blue"}),
    )
    .await
    .unwrap();
    view_until(&app, &id, |v| {
        v.chat.status == Status::Idle
            && v.queued.is_empty()
            && v.page.messages.iter().any(|m| {
                m.parts.iter().any(
                    |p| matches!(p, Part::Text { text } if text.contains(path.to_str().unwrap())),
                )
            })
    })
    .await;
    assert_eq!(std::fs::read(&path).unwrap(), b"hi");

    let external = dir.path().join("external.png");
    std::fs::write(&external, b"external").unwrap();
    tool(
        &app,
        "send_message",
        json!({"chat": id, "text": format!("[Image 1](<{}>)", external.display()),
        "images": [{"mimeType": "image/png", "data": "aGk="}]}),
    )
    .await
    .unwrap();
    until(&app, |chats| chats[0].status == Status::Idle).await;
    app.delete(&id).await.unwrap();
    app.shutdown().await.unwrap();
    assert!(!path.exists());
    assert_eq!(
        std::fs::read(&external).unwrap(),
        b"external",
        "Finder originals are not owned attachments"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_runs_from_wherever_it_was_typed() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let path = dir.path().join(".pi/skills/review/SKILL.md");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        "---\nname: review\ndisable-model-invocation: true\n---\nRead the diff.",
    )
    .unwrap();
    let review = json!([{"name": "review", "description": "Review the diff", "ref": "$review", "path": path.canonicalize().unwrap()}]);
    let skills = tool(&engine, "list_skills", json!({"project": dir.path()}))
        .await
        .unwrap();
    assert_eq!(skills["skills"], review, "for a new chat");

    let id = engine.create(dir.path()).await.unwrap();
    let skills = tool(&engine, "list_skills", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(skills["skills"], review, "for a chat");
    let text = "please $review\nthe last commit, then $review with $unknown";
    tool(&engine, "send_message", json!({"chat": id, "text": text}))
        .await
        .unwrap();
    until(&engine, |c| {
        last_prompt(&c[0]) == Some("please $review the last commit, then $review with $unknown")
    })
    .await;
    let view = tool(&engine, "chat_view", json!({"chat": id}))
        .await
        .unwrap();
    let user = &view["read"]["messages"][0];
    assert_eq!(
        user["parts"],
        json!([{"kind": "text", "text": text}]),
        "the transcript keeps the wording and mention positions"
    );
    let session = dir.path().join(format!("sessions/--fake--/{id}.jsonl"));
    let saved = std::fs::read_to_string(session).unwrap();
    let user = saved
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|entry| entry["message"]["role"] == "user")
        .unwrap();
    let prompt = user["message"]["content"].as_str().unwrap();
    assert!(
        prompt.starts_with("please <skill name=\"review\""),
        "{prompt}"
    );
    assert_eq!(prompt.matches("Read the diff.").count(), 2, "{prompt}");
    assert!(prompt.ends_with(" with $unknown"), "{prompt}");

    view_until(&engine, &id, |view| view.chat.status == Status::Idle).await;
    engine.send(&id, "ask", Vec::new()).await.unwrap();
    view_until(&engine, &id, |view| {
        view.chat.status == Status::AwaitingInput
    })
    .await;
    assert_eq!(
        engine
            .send(&id, "later $review", Vec::new())
            .await
            .unwrap()
            .0,
        Delivery::Queued
    );
    let queued = engine.view(&id, Window::Latest(40)).await.unwrap().queued;
    engine
        .edit_queued(&id, &queued[0].id, "please $review next")
        .await
        .unwrap();
    engine.steer_queued(&id, &queued[0].id).await.unwrap();
    let steering = view_until(&engine, &id, |view| {
        view.run
            .as_ref()
            .is_some_and(|run| run.steering == ["please $review next"])
    })
    .await;
    assert!(steering.queued.is_empty());
    tool(
        &engine,
        "respond_to_input",
        json!({"chat": id, "id": "d1", "value": "red"}),
    )
    .await
    .unwrap();
    let done = view_until(&engine, &id, |view| view.chat.status == Status::Idle).await;
    assert_eq!(
        done.page
            .messages
            .iter()
            .rfind(|message| message.role == Role::User)
            .unwrap()
            .parts,
        vec![Part::Text {
            text: "please $review next".into()
        }],
    );

    std::fs::remove_file(path).unwrap();
    let error = engine
        .send(&id, "again $review", Vec::new())
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("reading skill review"),
        "{error:#}"
    );

    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let path = dir.path().join(".pi/skills/review/SKILL.md");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let (sending, chat) = (engine.clone(), id.clone());
    let send = tokio::spawn(async move { sending.send(&chat, "cancel $review", Vec::new()).await });
    let mut writer = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&path)
            {
                Ok(writer) => break writer,
                Err(error) if error.raw_os_error() == Some(libc::ENXIO) => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Err(error) => panic!("opening the skill pipe: {error}"),
            }
        }
    })
    .await
    .expect("the send never started reading the skill");
    engine.interrupt(&id).await.unwrap();
    writer.write_all(b"Read the diff.").unwrap();
    drop(writer);
    let error = send.await.unwrap().unwrap_err();
    assert!(
        error.to_string().contains("stopped before it was sent"),
        "{error:#}"
    );
    assert_eq!(
        last_prompt(&engine.chats()[0]),
        Some("please $review next"),
        "Stop must cancel a send still loading its skill"
    );
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pi_that_dies_mid_run_leaves_the_chat_interrupted() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(dir.path()).await.unwrap();
    engine.send(&id, "crash", Vec::new()).await.unwrap();
    until(&engine, |c| c[0].status == Status::Interrupted).await;

    engine.send(&id, "retry", Vec::new()).await.unwrap();
    until(&engine, |c| {
        c[0].status == Status::Idle && last_prompt(&c[0]) == Some("retry")
    })
    .await;

    engine.send(&id, "ask", Vec::new()).await.unwrap();
    until(&engine, |c| c[0].status == Status::AwaitingInput).await;
    let mut alerts = engine.alerts();
    engine.shutdown().await.unwrap();
    while let Ok(alert) = alerts.try_recv() {
        assert_ne!(alert.kind, AlertKind::Interrupted);
    }
    drop(engine);
    let restarted = self::engine(dir.path(), Duration::from_secs(60)).await;
    until(&restarted, |c| c[0].status == Status::Interrupted).await;
    restarted.shutdown().await.unwrap();
}

async fn read_until(
    reader: &mut BufReader<tokio::net::unix::OwnedReadHalf>,
    check: impl Fn(&[Value]) -> bool,
) -> Vec<Value> {
    let mut seen = Vec::new();
    let read = async {
        while !check(&seen) {
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            seen.push(serde_json::from_str(&line).unwrap());
        }
    };
    tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .expect("no such record");
    seen
}

#[tokio::test(flavor = "multi_thread")]
async fn the_socket_answers_calls_and_pushes_list_changes() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_millis(200)).await;
    let socket = dir.path().join("state/engine.sock");
    let listener = server::bind(&socket).unwrap();
    assert!(
        server::bind(&socket).is_err(),
        "a second engine starts on the same socket"
    );
    assert_eq!(
        std::fs::metadata(&socket).unwrap().permissions().mode() & 0o777,
        0o600
    );
    tokio::spawn(server::serve(engine.clone(), listener));

    let (read, mut write) = UnixStream::connect(&socket).await.unwrap().into_split();
    let mut reader = BufReader::new(read);
    // Not the home folder, which isn't a project.
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let requests = [
        json!({"id": 1, "subscribe": "chats"}),
        json!({"id": 2, "call": "create_chat", "args": {"project": project, "prompt": "hi"}}),
        json!({"id": 3, "call": "nope"}),
    ];
    for request in requests {
        write
            .write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
    }
    let seen = read_until(&mut reader, |seen| {
        let has = |key: &str, value: Value| seen.iter().any(|r| r[key] == value);
        has("id", json!(2)) && has("id", json!(3)) && has("event", json!("chats"))
    })
    .await;
    assert!(seen.contains(&json!({"id": 1, "ok": null})));
    let notice = seen.iter().find(|r| r["event"] == "chats").unwrap();
    assert_eq!(notice["subscription"], 1, "{notice}");
    assert!(seen.contains(&json!({"id": 3, "error": "no tool nope"})));

    let (huge_read, mut huge_write) = UnixStream::connect(&socket).await.unwrap().into_split();
    let huge = vec![b'x'; usize::try_from(server::MAX_LINE).unwrap() + 1];
    let writing = tokio::spawn(async move { huge_write.write_all(&huge).await });
    let mut huge_read = BufReader::new(huge_read);
    let mut refused = String::new();
    huge_read.read_line(&mut refused).await.unwrap();
    assert!(refused.contains("a request longer than"), "{refused}");
    refused.clear();
    assert_eq!(huge_read.read_line(&mut refused).await.unwrap(), 0);
    let _ = writing.await;
    let created = seen.iter().find(|r| r["id"] == 2).unwrap().clone();
    assert_eq!(created["ok"]["delivery"], "run", "{created}");
    assert_eq!(created["ok"]["project"]["name"], "project");

    write
        .write_all(format!("{}\n", json!({"id": 4, "call": "list_chats"})).as_bytes())
        .await
        .unwrap();
    let seen = read_until(&mut reader, |seen| seen.iter().any(|r| r["id"] == 4)).await;
    let listed = &seen.iter().find(|r| r["id"] == 4).unwrap()["ok"];
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["chats"][0]["id"], created["ok"]["chatId"]);

    let chat = &created["ok"]["chatId"];
    let requests = [
        json!({"id": 6, "subscribe": "chat", "args": {"chat": chat}}),
        json!({"id": 7, "call": "send_message", "args": {"chat": chat, "text": "more"}}),
    ];
    for request in requests {
        write
            .write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
    }
    let seen = read_until(&mut reader, |seen| {
        seen.iter().any(|r| r["id"] == 7) && seen.iter().any(|r| r["event"] == "chat")
    })
    .await;
    assert!(seen.contains(&json!({"id": 6, "ok": null})));
    let mut frames: Vec<Value> = seen.into_iter().filter(|r| r["event"] == "chat").collect();
    assert_eq!(frames[0]["reset"], true, "{}", frames[0]);
    assert_eq!(frames[0]["subscription"], 6, "{}", frames[0]);
    until(&engine, |c| last_prompt(&c[0]) == Some("more")).await;
    all_exited(dir.path()).await;
    let request = json!({"id": 8, "call": "chat_view", "args": {"chat": chat, "limit": 3}});
    write
        .write_all(format!("{request}\n").as_bytes())
        .await
        .unwrap();
    let seen = read_until(&mut reader, |seen| seen.iter().any(|r| r["id"] == 8)).await;
    frames.extend(seen.iter().filter(|r| r["event"] == "chat").cloned());
    let view = &seen.iter().find(|r| r["id"] == 8).unwrap()["ok"];
    assert_eq!(view["read"]["total"], 4, "{view}");
    assert_eq!(view["read"]["olderRemaining"], 1, "{view}");
    let more = &view["read"]["messages"][1];
    assert_eq!(
        (&more["role"], &more["parts"]),
        (&json!("user"), &json!([{"kind": "text", "text": "more"}])),
        "{view}"
    );
    let request = json!({
        "id": 9, "call": "chat_view", "args": {"chat": chat, "limit": 3, "known": view["version"]},
    });
    write
        .write_all(format!("{request}\n").as_bytes())
        .await
        .unwrap();
    let seen = read_until(&mut reader, |seen| seen.iter().any(|r| r["id"] == 9)).await;
    let unchanged = seen.iter().find(|r| r["id"] == 9).unwrap();
    assert_eq!(unchanged["ok"]["read"], Value::Null, "{unchanged}");
    frames.extend(seen.into_iter().filter(|r| r["event"] == "chat"));

    let page = tool(&engine, "chat_view", json!({"chat": chat}))
        .await
        .unwrap();
    let page = page["read"]["messages"].as_array().unwrap().clone();
    let seen = read_until(&mut reader, |seen| {
        replay(frames.iter().chain(seen)) == page
    })
    .await;
    frames.extend(seen);
    assert!(
        frames.iter().any(|f| f["reset"] == false
            && f["messages"].as_array().unwrap().len() < f["ids"].as_array().unwrap().len()),
        "{frames:#?}"
    );
    assert!(
        frames
            .iter()
            .all(|f| f["chatId"] == *chat && f["error"].is_null())
    );
    let last = frames.last().unwrap();
    assert_eq!(
        (&last["total"], &last["olderRemaining"]),
        (&json!(4), &json!(0)),
        "{last}"
    );

    let (read, mut write) = UnixStream::connect(&socket).await.unwrap().into_split();
    let request = json!({"id": 5, "call": "list_projects"});
    write
        .write_all(format!("{request}\n").as_bytes())
        .await
        .unwrap();
    write.shutdown().await.unwrap();
    let seen = read_until(&mut BufReader::new(read), |seen| !seen.is_empty()).await;
    assert_eq!(seen[0]["ok"]["projects"].as_array().unwrap().len(), 1);
    engine.shutdown().await.unwrap();
}

fn replay<'a>(frames: impl IntoIterator<Item = &'a Value>) -> Vec<Value> {
    let mut have = std::collections::HashMap::new();
    let mut ids = Vec::new();
    for frame in frames.into_iter().filter(|r| r["event"] == "chat") {
        if frame["reset"] == true {
            have.clear();
        }
        for message in frame["messages"].as_array().unwrap() {
            have.insert(message["id"].as_str().unwrap().to_owned(), message.clone());
        }
        ids = frame["ids"].as_array().unwrap().clone();
    }
    ids.iter()
        .map(|id| have[id.as_str().unwrap()].clone())
        .collect()
}

struct Handshake<'a>(&'a mut (String, Option<String>));

impl Callback for Handshake<'_> {
    fn on_request(self, request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        let header = request.headers().get("authorization");
        *self.0 = (
            request.uri().path().to_owned(),
            header
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned),
        );
        Ok(response)
    }
}

type MacSocket = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

async fn accept_mac(listener: &TcpListener) -> (MacSocket, String, Option<String>) {
    let (tcp, _) = listener.accept().await.unwrap();
    let mut handshake = (String::new(), None);
    let socket = tokio_tungstenite::accept_hdr_async(tcp, Handshake(&mut handshake))
        .await
        .unwrap();
    (socket, handshake.0, handshake.1)
}

async fn phone_link_until(engine: &Engine, wanted: impl Fn(&Value) -> bool) -> Value {
    let wait = async {
        loop {
            let link = tool(engine, "get_phone_link", json!({})).await.unwrap();
            if wanted(&link) {
                return link;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap()
}

async fn to_mac(socket: &mut MacSocket, message: Value) {
    let text = message.to_string();
    socket.send(Message::Text(text.into())).await.unwrap();
}

async fn from_mac(socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>) -> Value {
    loop {
        if let Message::Text(body) = socket.next().await.unwrap().unwrap() {
            return serde_json::from_str(&body).unwrap();
        }
    }
}

fn sealed_call(phone: &Keys, id: u64, tool: &str, args: Value) -> (Value, [u8; 12]) {
    sealed(phone, id, &json!({"tool": tool, "args": args}))
}

fn sealed(phone: &Keys, id: u64, call: &Value) -> (Value, [u8; 12]) {
    let (data, nonce) = phone.seal(Purpose::Call, &call.to_string()).unwrap();
    let message = json!({"type": "call", "id": id, "sealed": {"phone": phone.phone, "data": data}});
    (message, nonce)
}

fn opened_reply(phone: &Keys, nonce: [u8; 12], reply: &Value) -> Value {
    let data = reply["result"]["Ok"].as_str().unwrap();
    let opened = phone.open(Purpose::Reply(nonce), data).unwrap();
    serde_json::from_str(&opened.text).unwrap()
}

fn opened_notice(phone: &Keys, notify: &Value) -> Value {
    let notices = notify["notices"].as_array().unwrap();
    let mine = notices
        .iter()
        .find(|n| n["phone"] == phone.phone.as_str())
        .unwrap();
    let opened = phone
        .open(Purpose::Notice, mine["data"].as_str().unwrap())
        .unwrap();
    serde_json::from_str(&opened.text).unwrap()
}

async fn until_from_mac(
    socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    wanted: impl Fn(&Value) -> bool,
) -> Value {
    let wait = async {
        loop {
            let message = from_mac(socket).await;
            if wanted(&message) {
                return message;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_relay_link_answers_the_phones_calls_and_tells_it_what_happened() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;

    assert_eq!(
        tool(&engine, "get_phone_link", json!({})).await.unwrap(),
        json!({"link": null, "phones": [], "pairing": null, "relay": "https://piron.iyazerski.dev"})
    );
    let plain = json!({"relay": "http://relay.example.com"});
    let plain = tool(&engine, "link_phone", plain).await.unwrap_err();
    assert!(format!("{plain:#}").contains("https://"), "{plain:#}");

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("http://{}", listener.local_addr().unwrap());
    tool(&engine, "set_settings", json!({"notify": "always"}))
        .await
        .unwrap();
    let pairing = |state: &'static str| move |link: &Value| link["pairing"]["state"] == state;
    let started = tool(&engine, "link_phone", json!({"relay": relay})).await;
    assert_eq!(started.unwrap()["pairing"], json!({"state": "starting"}));
    let (mut waiting, path, bearer) = accept_mac(&listener).await;
    assert_eq!((path.as_str(), bearer), ("/pair", None));
    let start = from_mac(&mut waiting).await;
    assert_eq!(start["protocol"], 7);
    assert!(!start["name"].as_str().unwrap().is_empty(), "{start}");
    let expired = CloseFrame {
        code: CloseCode::Policy,
        reason: "the code expired".into(),
    };
    waiting.close(Some(expired)).await.unwrap();
    let failed = phone_link_until(&engine, pairing("failed")).await;
    assert_eq!(failed["pairing"]["error"], "the code expired");

    tool(&engine, "link_phone", json!({"relay": relay}))
        .await
        .unwrap();
    let (mut waiting, _, _) = accept_mac(&listener).await;
    from_mac(&mut waiting).await;
    to_mac(
        &mut waiting,
        json!({"type": "code", "code": "c0de", "expiresIn": 600}),
    )
    .await;
    let shown = phone_link_until(&engine, pairing("waiting")).await;
    let url = shown["pairing"]["url"].as_str().unwrap();
    let secret = url.strip_prefix(&format!("{relay}/#/pair/c0de/")).unwrap();
    let phone = Keys::derive(secret).unwrap();
    to_mac(&mut waiting, json!({"type": "linked", "token": "t0ken"})).await;
    let (mut socket, path, bearer) = accept_mac(&listener).await;
    assert_eq!(
        (path.as_str(), bearer.as_deref()),
        ("/connect", Some("Bearer t0ken"))
    );
    assert_eq!(from_mac(&mut socket).await["protocol"], 7);
    let linked = phone_link_until(&engine, |link| link["link"]["status"] == "connected").await;
    assert_eq!(
        linked,
        json!({"link": {"relay": relay, "status": "connected", "error": null},
               "phones": [phone.phone], "pairing": {"state": "linked"}, "relay": relay})
    );
    assert!(dir.path().join("state/relay.json").exists());
    let power = from_mac(&mut socket).await;
    let battery = &power["battery"];
    assert_eq!(power["type"], "power");
    assert!(
        battery.is_null() || battery["percent"].as_u64().is_some_and(|p| p <= 100),
        "{power}"
    );

    let (list, list_nonce) = sealed_call(&phone, 7, "list_chats", json!({}));
    let (open, open_nonce) = sealed_call(&phone, 8, "open_terminal", json!({}));
    let (settings, settings_nonce) =
        sealed_call(&phone, 6, "set_settings", json!({"sidecarModel": null}));
    let forged = json!({"type": "call", "id": 5, "sealed": {"phone": phone.phone, "data": "AQID"}});
    let mut replayed = list.clone();
    replayed["id"] = json!(4);
    let calls = [json!("nonsense"), list, open, settings, forged, replayed];
    for call in calls {
        let text = call
            .as_str()
            .map_or_else(|| call.to_string(), str::to_owned);
        socket.send(Message::Text(text.into())).await.unwrap();
    }
    let mut replies = std::collections::BTreeMap::new();
    while replies.len() < 5 {
        let reply = from_mac(&mut socket).await;
        replies.insert(reply["id"].as_u64().unwrap(), reply);
    }
    assert_eq!(
        opened_reply(&phone, list_nonce, &replies[&7]),
        json!({"ok": {"total": 0, "chats": []}})
    );
    assert!(
        phone
            .open(
                Purpose::Reply(open_nonce),
                replies[&7]["result"]["Ok"].as_str().unwrap()
            )
            .is_err()
    );
    assert_eq!(
        opened_reply(&phone, open_nonce, &replies[&8]),
        json!({"error": "no tool open_terminal"})
    );
    assert_eq!(
        opened_reply(&phone, settings_nonce, &replies[&6]),
        json!({"error": "the phone can't call set_settings"})
    );
    assert!(replies[&5]["result"]["Err"].is_string(), "{}", replies[&5]);
    let replay = replies[&4]["result"]["Err"].as_str().unwrap();
    assert!(replay.contains("replay"), "{replay}");

    let project = json!({"project": dir.path(), "prompt": "ask"});
    let create = json!({"tool": "create_chat", "args": project, "op": "op-1"});
    let (create, create_nonce) = sealed(&phone, 9, &create);
    socket
        .send(Message::Text(create.to_string().into()))
        .await
        .unwrap();
    let made = until_from_mac(&mut socket, |m| m["id"] == 9).await;
    let made = opened_reply(&phone, create_nonce, &made);
    let chat = made["ok"]["chatId"].as_str().unwrap().to_owned();
    let asked = until_from_mac(&mut socket, |m| m["type"] == "notify").await;
    let asked = opened_notice(&phone, &asked);
    assert_eq!(
        (&asked["kind"], &asked["chat"]),
        (&json!("input"), &json!(chat))
    );
    assert_eq!(asked["body"], "Needs your answer: Pick one");
    let args = json!({"chat": chat, "id": "d1", "value": "red"});
    let (answer, _) = sealed_call(&phone, 10, "respond_to_input", args);
    socket
        .send(Message::Text(answer.to_string().into()))
        .await
        .unwrap();
    let finished = until_from_mac(&mut socket, |m| m["type"] == "notify").await;
    let finished = opened_notice(&phone, &finished);
    assert_eq!(
        (&finished["kind"], &finished["body"]),
        (&json!("finished"), &json!("You picked red."))
    );
    let args = json!({"chat": chat, "request": {"action": "list"}});
    let (list_jobs, nonce) = sealed_call(&phone, 11, "background_job", args);
    socket
        .send(Message::Text(list_jobs.to_string().into()))
        .await
        .unwrap();
    let rejected = until_from_mac(&mut socket, |m| m["id"] == 11).await;
    assert_eq!(
        opened_reply(&phone, nonce, &rejected),
        json!({"error": "the phone can't call background_job"})
    );
    let started = job(
        &engine,
        &chat,
        json!({
            "action": "start", "title": "Check publication", "command": "printf private-output",
            "timeout_seconds": 5,
            "on_success": {"command": "printf private-hook-output", "notify_user": true},
        }),
    )
    .await;
    let notice = until_from_mac(&mut socket, |m| m["type"] == "notify").await;
    assert_eq!(
        opened_notice(&phone, &notice),
        json!({
            "kind": "job", "job": started["id"], "chat": chat, "title": "Check publication",
            "body": "Command: Succeeded. Hook: Succeeded",
        })
    );

    let again = json!({"tool": "create_chat", "args": project, "op": "op-1"});
    let (again, again_nonce) = sealed(&phone, 19, &again);
    socket
        .send(Message::Text(again.to_string().into()))
        .await
        .unwrap();
    let again = until_from_mac(&mut socket, |m| m["id"] == 19).await;
    assert_eq!(opened_reply(&phone, again_nonce, &again), made);
    let mut nonces = std::collections::BTreeMap::new();
    for (id, chat) in [(20, chat.as_str()), (21, "nope")] {
        let request = json!({"chat": chat}).to_string();
        let (data, nonce) = phone.seal(Purpose::Watch, &request).unwrap();
        nonces.insert(id, nonce);
        let watch =
            json!({"type": "watch", "id": id, "sealed": {"phone": phone.phone, "data": data}});
        socket
            .send(Message::Text(watch.to_string().into()))
            .await
            .unwrap();
    }
    let mut frames = std::collections::BTreeMap::new();
    while frames.len() < 2 {
        let frame = until_from_mac(&mut socket, |m| m["type"] == "frame").await;
        let id = frame["id"].as_u64().unwrap();
        let data = frame["frame"]["Ok"].as_str().unwrap();
        let opened = phone.open(Purpose::Frame(nonces[&id], 0), data).unwrap();
        let opened: Value = serde_json::from_str(&opened.text).unwrap();
        frames.entry(id).or_insert(opened);
    }
    assert_eq!(frames[&20]["reset"], true, "{}", frames[&20]);
    assert_eq!(
        frames[&20]["ids"].as_array().unwrap().len(),
        2,
        "{}",
        frames[&20]
    );
    assert_eq!(frames[&21], json!({"error": "no chat nope"}));
    let unwatch = json!({"type": "unwatch", "id": 20});
    socket
        .send(Message::Text(unwatch.to_string().into()))
        .await
        .unwrap();

    let (crash, _) = sealed_call(
        &phone,
        11,
        "send_message",
        json!({"chat": chat, "text": "crash"}),
    );
    socket
        .send(Message::Text(crash.to_string().into()))
        .await
        .unwrap();
    let cut = until_from_mac(&mut socket, |m| m["type"] == "notify").await;
    let cut = opened_notice(&phone, &cut);
    assert_eq!(
        (&cut["kind"], &cut["body"]),
        (&json!("interrupted"), &json!("The run stopped: pi exited."))
    );

    let other = json!({"relay": "https://relay.example.com"});
    let other = tool(&engine, "link_phone", other).await.unwrap_err();
    assert!(
        format!("{other:#}").contains("unlink it first"),
        "{other:#}"
    );
    tool(&engine, "link_phone", json!({})).await.unwrap();
    let (mut waiting, path, bearer) = accept_mac(&listener).await;
    assert_eq!(
        (path.as_str(), bearer.as_deref()),
        ("/pair", Some("Bearer t0ken"))
    );
    from_mac(&mut waiting).await;
    to_mac(
        &mut waiting,
        json!({"type": "code", "code": "c0de2", "expiresIn": 600}),
    )
    .await;
    let shown = phone_link_until(&engine, pairing("waiting")).await;
    let url = shown["pairing"]["url"].as_str().unwrap();
    let second = Keys::derive(url.rsplit('/').next().unwrap()).unwrap();
    assert_ne!(second.phone, phone.phone);
    to_mac(&mut waiting, json!({"type": "linked", "token": null})).await;
    phone_link_until(&engine, pairing("linked")).await;
    for (id, keys) in [(12, &second), (13, &phone)] {
        let (call, nonce) = sealed_call(keys, id, "list_chats", json!({}));
        socket
            .send(Message::Text(call.to_string().into()))
            .await
            .unwrap();
        let reply = until_from_mac(&mut socket, |m| m["id"] == id).await;
        assert_eq!(opened_reply(keys, nonce, &reply)["ok"]["total"], 1);
    }

    engine.shutdown().await.unwrap();
    drop(socket);
    let engine = self::engine(dir.path(), Duration::from_secs(60)).await;
    let (mut socket, path, bearer) = accept_mac(&listener).await;
    assert_eq!(
        (path.as_str(), bearer.as_deref()),
        ("/connect", Some("Bearer t0ken"))
    );
    assert_eq!(from_mac(&mut socket).await["type"], "hello");
    to_mac(&mut socket, create).await;
    let replay = until_from_mac(&mut socket, |m| m["id"] == 9).await;
    assert!(
        replay["result"]["Err"]
            .as_str()
            .is_some_and(|error| error.contains("replay")),
        "an accepted create must not run again after restart: {replay}"
    );
    let (list, nonce) = sealed_call(&phone, 22, "list_chats", json!({}));
    to_mac(&mut socket, list).await;
    let listed = until_from_mac(&mut socket, |m| m["id"] == 22).await;
    assert_eq!(opened_reply(&phone, nonce, &listed)["ok"]["total"], 1);

    let replay_path = dir
        .path()
        .join("state/relay-replays")
        .join(format!("{}.json", phone.phone));
    let saved_replays = std::fs::read(&replay_path).unwrap();
    std::fs::remove_file(&replay_path).unwrap();
    std::fs::create_dir(&replay_path).unwrap();
    let (blocked, _) = sealed_call(&phone, 23, "create_chat", project.clone());
    to_mac(&mut socket, blocked).await;
    let blocked = until_from_mac(&mut socket, |m| m["id"] == 23).await;
    assert!(blocked["result"]["Err"].is_string(), "{blocked}");
    assert_eq!(
        engine.chats().len(),
        1,
        "a failed replay save must block dispatch"
    );
    std::fs::remove_dir(&replay_path).unwrap();
    std::fs::write(&replay_path, saved_replays).unwrap();

    let mut ids = vec![phone.phone.clone(), second.phone.clone()];
    ids.sort();
    let linked = tool(&engine, "get_phone_link", json!({})).await.unwrap();
    assert_eq!(linked["phones"], json!(ids));
    assert!(tool(&engine, "unlink_phone", json!({})).await.is_err());
    assert!(
        tool(&engine, "unlink_phone", json!({"phone": "unknown"}))
            .await
            .is_err()
    );

    for (id, keys) in [(30, &phone), (31, &second)] {
        let (data, _) = keys
            .seal(Purpose::Watch, &json!({"chat": chat}).to_string())
            .unwrap();
        to_mac(
            &mut socket,
            json!({"type": "watch", "id": id, "sealed": {"phone": keys.phone, "data": data}}),
        )
        .await;
        let frame = until_from_mac(&mut socket, |m| m["type"] == "frame" && m["id"] == id).await;
        assert!(frame["frame"]["Ok"].is_string(), "{frame}");
    }
    let unlinked = tool(&engine, "unlink_phone", json!({"phone": phone.phone}))
        .await
        .unwrap();
    assert_eq!(unlinked["phones"], json!([second.phone]));
    assert_eq!(unlinked["link"]["status"], "connected");
    let ended = until_from_mac(&mut socket, |m| m["type"] == "frame" && m["id"] == 30).await;
    assert!(ended["frame"]["Err"].as_str().unwrap().contains("unlinked"));
    let (blocked, _) = sealed_call(&phone, 32, "list_chats", json!({}));
    to_mac(&mut socket, blocked).await;
    let blocked = until_from_mac(&mut socket, |m| m["id"] == 32 && m["type"] == "reply").await;
    assert!(
        blocked["result"]["Err"]
            .as_str()
            .unwrap()
            .contains("isn't linked")
    );
    let (send, _) = sealed_call(
        &second,
        33,
        "send_message",
        json!({"chat": chat, "text": "after unlink"}),
    );
    to_mac(&mut socket, send).await;
    let frame = until_from_mac(&mut socket, |m| m["type"] == "frame" && m["id"] == 31).await;
    assert!(
        frame["frame"]["Ok"].is_string(),
        "other phone keeps streaming: {frame}"
    );

    engine.shutdown().await.unwrap();
    drop(socket);
    let engine = self::engine(dir.path(), Duration::from_secs(60)).await;
    let (mut socket, _, _) = accept_mac(&listener).await;
    assert_eq!(from_mac(&mut socket).await["type"], "hello");
    let linked = phone_link_until(&engine, |link| link["link"]["status"] == "connected").await;
    assert_eq!(linked["phones"], json!([second.phone]));
    let (blocked, _) = sealed_call(&phone, 34, "list_chats", json!({}));
    to_mac(&mut socket, blocked).await;
    let blocked = until_from_mac(&mut socket, |m| m["id"] == 34 && m["type"] == "reply").await;
    assert!(
        blocked["result"]["Err"].is_string(),
        "unlink survives restart: {blocked}"
    );
    let (list, nonce) = sealed_call(&second, 35, "list_chats", json!({}));
    to_mac(&mut socket, list).await;
    let listed = until_from_mac(&mut socket, |m| m["id"] == 35 && m["type"] == "reply").await;
    assert_eq!(opened_reply(&second, nonce, &listed)["ok"]["total"], 1);

    let unlinked = tool(&engine, "unlink_phone", json!({"phone": second.phone}))
        .await
        .unwrap();
    assert_eq!(unlinked["phones"], json!([]));
    assert_eq!(unlinked["link"], Value::Null);
    let closed = async {
        while let Some(Ok(message)) = socket.next().await {
            if message.is_close() {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), closed)
        .await
        .unwrap();
    let (mut forgetting, path, bearer) = accept_mac(&listener).await;
    assert_eq!(
        (path.as_str(), bearer.as_deref()),
        ("/connect", Some("Bearer t0ken"))
    );
    assert_eq!(from_mac(&mut forgetting).await["type"], "hello");
    assert_eq!(from_mac(&mut forgetting).await, json!({"type": "forget"}));
    forgetting.close(None).await.unwrap();
    assert!(!dir.path().join("state/relay.json").exists());
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_relays_pis_steps_and_the_users_answer() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let state_until = |check: fn(&Value) -> bool| {
        let engine = engine.clone();
        async move {
            let mut changes = engine
                .sign_in(piron_engine::sign_in::Target::Accounts)
                .subscribe();
            let wait = async {
                loop {
                    let state = tool(&engine, "sign_in_state", json!({})).await.unwrap();
                    if check(&state) {
                        return state;
                    }
                    changes.changed().await.unwrap();
                }
            };
            tokio::time::timeout(Duration::from_secs(10), wait)
                .await
                .expect("the sign-in never got there")
        }
    };

    let asked = |s: &Value| !s["prompt"].is_null();
    let ended = |s: &Value| !s["result"].is_null();
    let answer =
        |state: &Value, value: &str| json!({"prompt": state["prompt"]["id"], "value": value});

    let args = json!({"provider": "fake", "apiKey": true});
    tool(&engine, "sign_in", args).await.unwrap();
    let asking = state_until(asked).await;
    assert_eq!(asking["prompt"]["kind"], "secret");
    assert_eq!(asking["prompt"]["message"], "Enter Fake API key");
    tool(&engine, "answer_sign_in", answer(&asking, "bad-key"))
        .await
        .unwrap();
    let failed = state_until(ended).await;
    assert_eq!(
        failed["result"],
        json!({"signedIn": false, "error": "that key is wrong"})
    );

    tool(&engine, "sign_in", json!({"provider": "fake"}))
        .await
        .unwrap();
    let asking = state_until(asked).await;
    let code = json!({"code": "ABCD-1234", "url": "https://example.com/device", "open": false});
    assert_eq!(asking["deviceCode"], code);
    assert_eq!(asking["note"], "Requests follow Unpaid Services terms.");
    assert_eq!(
        asking["noteLinks"],
        json!([{"label": "Unpaid Services terms", "url": "https://example.com/terms"}])
    );
    tool(&engine, "answer_sign_in", answer(&asking, "good-key"))
        .await
        .unwrap();
    let done = state_until(ended).await;
    assert_eq!(done["result"]["signedIn"], true, "{done}");
    let accounts = tool(&engine, "list_accounts", json!({})).await.unwrap();
    assert_eq!(accounts[0]["provider"], "fake", "{accounts}");
    let after = tool(&engine, "sign_out", json!({"provider": "fake"}))
        .await
        .unwrap();
    assert_eq!(after, json!([]));

    let old = tool(&engine, "sign_in", json!({"provider": "fake"}))
        .await
        .unwrap();
    let new = tool(&engine, "sign_in", json!({"provider": "fake"}))
        .await
        .unwrap();
    let asking = state_until(asked).await;
    // A late cancel for a replaced sign-in leaves the new one alone.
    let late = json!({"attempt": old["attempt"]});
    let still = tool(&engine, "cancel_sign_in", late).await.unwrap();
    assert_eq!(still["prompt"], asking["prompt"], "{still}");
    let cancel = json!({"attempt": new["attempt"]});
    let cleared = tool(&engine, "cancel_sign_in", cancel).await.unwrap();
    assert!(cleared["provider"].is_null(), "{cleared}");
    let stale = tool(&engine, "answer_sign_in", answer(&asking, "x")).await;
    assert!(stale.is_err());
    let setup = dir.path().join("extensions/pi-setup.js");
    let running = || {
        let pgrep = std::process::Command::new("pgrep")
            .arg("-f")
            .arg(&setup)
            .output()
            .unwrap();
        !pgrep.stdout.is_empty()
    };
    for _ in 0..50 {
        if !running() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!running(), "a sign-in kept running");
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_servers_toggle_sign_in_reauth_and_sign_out() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("mcp.json"),
        json!({
            "mcpServers": {
                "sentry": { "url": "https://mcp.sentry.dev/mcp" },
                "local": { "command": "echo", "args": ["ok"] }
            }
        })
        .to_string(),
    )
    .unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;

    let listed = tool(&engine, "list_mcp_servers", json!({})).await.unwrap();
    let servers = listed["servers"].as_array().unwrap();
    assert_eq!(servers.len(), 2);
    assert_eq!(servers[0]["name"], "local");
    assert_eq!(servers[0]["state"], "connected");
    assert_eq!(servers[0]["tools"].as_array().unwrap().len(), 3);
    assert_eq!(servers[0]["oauth"], false);
    assert_eq!(servers[1]["name"], "sentry");
    assert_eq!(servers[1]["state"], "needs-auth");
    assert_eq!(servers[1]["oauth"], true);
    assert_eq!(servers[1]["hasStoredAuth"], false);

    let disabled = tool(
        &engine,
        "set_mcp_server",
        json!({"server": "local", "enabled": false}),
    )
    .await
    .unwrap();
    assert_eq!(disabled["servers"][0]["enabled"], false);
    assert_eq!(disabled["servers"][0]["state"], "disabled");
    assert_eq!(disabled["servers"][0]["tools"], json!([]));

    let enabled = tool(
        &engine,
        "set_mcp_server",
        json!({"server": "local", "enabled": true}),
    )
    .await
    .unwrap();
    assert_eq!(enabled["servers"][0]["enabled"], true);
    assert_eq!(enabled["servers"][0]["state"], "connected");
    assert_eq!(enabled["servers"][0]["tools"].as_array().unwrap().len(), 3);

    let state_until = |check: fn(&Value) -> bool| {
        let engine = engine.clone();
        async move {
            let mut changes = engine
                .sign_in(piron_engine::sign_in::Target::Mcp)
                .subscribe();
            let wait = async {
                loop {
                    let state = tool(&engine, "sign_in_state", json!({"target": "mcp"}))
                        .await
                        .unwrap();
                    if check(&state) {
                        return state;
                    }
                    changes.changed().await.unwrap();
                }
            };
            tokio::time::timeout(Duration::from_secs(10), wait)
                .await
                .expect("MCP sign-in never reached expected state")
        }
    };
    let asked = |s: &Value| !s["prompt"].is_null();
    let ended = |s: &Value| !s["result"].is_null();

    tool(&engine, "mcp_sign_in", json!({"server": "sentry"}))
        .await
        .unwrap();
    let asking = state_until(asked).await;
    assert_eq!(
        asking["browser"],
        "https://auth.example.com/authorize?server=sentry"
    );
    assert_eq!(asking["prompt"]["kind"], "manual_code");
    tool(
        &engine,
        "answer_sign_in",
        json!({"target": "mcp", "prompt": asking["prompt"]["id"], "value": "http://127.0.0.1:9999/callback?code=one"}),
    )
    .await
    .unwrap();
    let done = state_until(ended).await;
    assert_eq!(done["result"]["signedIn"], true, "{done}");
    assert!(done["revision"].as_u64().unwrap() > asking["revision"].as_u64().unwrap());

    let signed_in = tool(&engine, "list_mcp_servers", json!({})).await.unwrap();
    assert_eq!(signed_in["servers"][1]["state"], "connected");
    assert_eq!(
        signed_in["servers"][1]["tools"].as_array().unwrap().len(),
        2
    );
    assert_eq!(signed_in["servers"][1]["hasStoredAuth"], true);

    tool(
        &engine,
        "mcp_sign_in",
        json!({"server": "sentry", "reauth": true}),
    )
    .await
    .unwrap();
    let reauth = state_until(asked).await;
    tool(
        &engine,
        "answer_sign_in",
        json!({"target": "mcp", "prompt": reauth["prompt"]["id"], "value": "http://127.0.0.1:9999/callback?code=two"}),
    )
    .await
    .unwrap();
    let reauth_done = state_until(ended).await;
    assert_eq!(reauth_done["result"]["signedIn"], true, "{reauth_done}");

    let after_out = tool(&engine, "mcp_sign_out", json!({"server": "sentry"}))
        .await
        .unwrap();
    assert_eq!(after_out["servers"][1]["state"], "needs-auth");
    assert_eq!(after_out["servers"][1]["hasStoredAuth"], false);
    assert_eq!(after_out["servers"][1]["tools"], json!([]));

    let started = tool(&engine, "mcp_sign_in", json!({"server": "sentry"}))
        .await
        .unwrap();
    state_until(asked).await;
    let cleared = tool(
        &engine,
        "cancel_sign_in",
        json!({"target": "mcp", "attempt": started["attempt"]}),
    )
    .await
    .unwrap();
    assert!(cleared["provider"].is_null(), "{cleared}");

    let added_http = tool(
        &engine,
        "add_mcp_server",
        json!({
            "name": "linear",
            "transport": {
                "type": "http",
                "url": "https://mcp.linear.app/mcp"
            }
        }),
    )
    .await
    .unwrap();
    let linear = added_http["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "linear")
        .expect("linear added");
    assert_eq!(linear["state"], "needs-auth");
    assert_eq!(linear["oauth"], true);

    let added_stdio = tool(
        &engine,
        "add_mcp_server",
        json!({
            "name": "tools",
            "transport": {
                "type": "stdio",
                "command": "uvx",
                "args": ["tools-mcp", "--port", "9000"],
                "env": {"API_KEY": "${TOOLS_KEY}"}
            }
        }),
    )
    .await
    .unwrap();
    let tools_server = added_stdio["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "tools")
        .expect("tools added");
    assert_eq!(tools_server["state"], "connected");
    assert_eq!(tools_server["transport"], "uvx tools-mcp --port 9000");

    let dup = tool(
        &engine,
        "add_mcp_server",
        json!({
            "name": "linear",
            "transport": {
                "type": "http",
                "url": "https://example.com/mcp"
            }
        }),
    )
    .await;
    assert!(dup.is_err(), "duplicate server must be rejected");

    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn packages_install_and_remove_and_one_without_resources_is_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let groups = |list: &Value| -> Vec<String> {
        let list = list.as_array().unwrap();
        list.iter()
            .map(|r| r["group"].as_str().unwrap().to_owned())
            .collect()
    };

    let installed = tool(
        &engine,
        "install_package",
        json!({"source": "$ pi install npm:pi-tools"}),
    )
    .await
    .unwrap();
    assert_eq!(groups(&installed), ["npm:pi-tools"]);

    let empty = tool(&engine, "install_package", json!({"source": "owner/empty"}))
        .await
        .unwrap_err();
    assert!(
        empty.to_string().contains("no extensions or skills"),
        "{empty}"
    );
    let broken = tool(
        &engine,
        "install_package",
        json!({"source": "owner/broken"}),
    )
    .await
    .unwrap_err();
    assert_eq!(
        broken.to_string(),
        "Couldn't install git:github.com/owner/broken: git clone git:github.com/owner/broken failed with code 128"
    );
    let listed = tool(&engine, "list_resources", json!({})).await.unwrap();
    assert_eq!(groups(&listed), ["npm:pi-tools"]);

    let removed = tool(&engine, "remove_package", json!({"source": "npm:pi-tools"}))
        .await
        .unwrap();
    assert!(groups(&removed).is_empty());

    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_racing_with_send_does_not_poison_engine() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake-pi.py");
    let sessions = dir.path().join("sessions");
    let wrapper = dir.path().join("pi");
    let script = format!(
        "#!/bin/sh\nFAKE_PI_STUBBORN=1 FAKE_PI_SESSIONS='{}' exec '{}' \"$@\"\n",
        sessions.display(),
        fake.display()
    );
    std::fs::write(&wrapper, script).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let engine = Engine::start(Config {
        pi: wrapper,
        sessions_dir: sessions,
        state_dir: dir.path().join("state"),
        idle: Duration::from_secs(60),
        grace: Duration::from_millis(200),
        home: dir.path().to_owned(),
        app: Some(dir.path().join("Piron.app")),
        extensions: dir.path().join("extensions"),
        secrets: SecretStore::File,
        gh: dir.path().join("gh"),
    })
    .await
    .unwrap();
    let doomed = engine.create(&repo).await.unwrap();
    let survivor = engine.create(&repo).await.unwrap();

    // Hold ops in delete while stubborn pi waits out grace; send queues on the same ops mutex.
    let deleting = {
        let engine = engine.clone();
        let id = doomed.clone();
        tokio::spawn(async move { engine.delete(&id).await })
    };
    tokio::time::sleep(Duration::from_millis(40)).await;
    let send_result = engine.send(&doomed, "too late", Vec::new()).await;
    deleting.await.unwrap().unwrap();
    assert!(
        send_result.is_err(),
        "send to deleted chat should fail cleanly"
    );

    // Global state mutex must stay healthy for other chats.
    assert!(engine.chats().iter().any(|c| c.id == survivor));
    engine
        .send(&survivor, "still works", Vec::new())
        .await
        .unwrap();
    engine.shutdown().await.unwrap();
}
