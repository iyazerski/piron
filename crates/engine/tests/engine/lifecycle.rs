use std::path::Path;
use std::time::{Duration, SystemTime};

use piron_engine::engine::{AlertKind, ChatInfo, Delivery, Status};
use piron_engine::transcript::{Part, Role, ToolState, Window};
use serde_json::json;

use super::{all_exited, append, engine, last_prompt, tool, until};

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

#[tokio::test]
async fn delete_racing_with_send_does_not_poison_engine() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let doomed = engine.create(dir.path()).await.unwrap();
    let survivor = engine.create(dir.path()).await.unwrap();

    // Poll delete first. On this single-thread runtime, send queues on the chat lock
    // before the reaper can report pi's exit and let delete finish.
    let (deleted, send_result) = tokio::join!(
        biased;
        engine.delete(&doomed),
        engine.send(&doomed, "too late", Vec::new()),
    );
    deleted.unwrap();
    assert!(
        send_result.is_err(),
        "send to deleted chat should fail cleanly"
    );

    assert!(engine.chats().iter().any(|c| c.id == survivor));
    engine
        .send(&survivor, "still works", Vec::new())
        .await
        .unwrap();
    engine.shutdown().await.unwrap();
}
