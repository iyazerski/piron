use std::time::Duration;

use piron_engine::engine::{ChatInfo, Engine, Status};
use piron_engine::settings::{Notify, Settings};
use piron_pi::transcript::Window;
use serde_json::{Value, json};

use super::{all_exited, append, engine, last_prompt, tool, until};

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
async fn chats_and_projects_move_on_turn_completion_not_tool_activity() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("sessions/--app--");
    std::fs::create_dir_all(&folder).unwrap();
    let at = |seconds| chrono::DateTime::from_timestamp(seconds, 0).unwrap();
    for (id, created, cwd) in [("a", 1, "/app"), ("b", 3, "/app"), ("c", 5, "/other")] {
        let header = json!({"type": "session", "version": 3, "id": id, "timestamp": at(created), "cwd": cwd});
        std::fs::write(folder.join(format!("{id}.jsonl")), format!("{header}\n")).unwrap();
    }
    let path = folder.join("a.jsonl");
    let reply = |start: i64, end, reason: &str| {
        json!({"type": "message", "id": format!("a{end}"), "timestamp": at(end),
               "message": {"role": "assistant", "timestamp": start * 1000, "stopReason": reason}})
    };
    append(&path, &reply(2, 4, "stop"));
    append(
        &path,
        &json!({
            "type": "message", "id": "u", "timestamp": at(6),
            "message": {"role": "user", "timestamp": 6000, "content": "continue"}
        }),
    );
    append(&path, &reply(7, 8, "toolUse"));

    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let list = tool(&engine, "list_chats", json!({})).await.unwrap();
    assert_eq!(ids(&list["chats"]), ["c", "a", "b"]);
    assert_eq!(list["chats"][1]["lastMessageAt"], json!(at(7)));
    assert_eq!(listed(&engine, json!({"limit": 1})).await, ["c"]);
    assert_eq!(groups(&engine, json!({})).await[0].0, "/other");

    append(&path, &reply(9, 10, "stop"));
    until(&engine, |chats| chats[0].id == "a").await;
    assert_eq!(listed(&engine, json!({})).await, ["a", "c", "b"]);
    assert_eq!(groups(&engine, json!({})).await[0].0, "/app");
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn new_chats_and_stopped_or_failed_runs_move_to_the_top() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let older = engine.create(dir.path()).await.unwrap();
    engine.send(&older, "hi", Vec::new()).await.unwrap();
    until(&engine, |c| {
        c[0].status == Status::Idle && last_prompt(&c[0]) == Some("hi")
    })
    .await;

    let newer = engine.create(dir.path()).await.unwrap();
    assert_eq!(engine.chats()[0].id, newer);
    engine.send(&older, "ask", Vec::new()).await.unwrap();
    let chats = until(&engine, |c| {
        c.iter()
            .any(|chat| chat.status == Status::AwaitingInput && last_prompt(chat) == Some("ask"))
    })
    .await;
    assert_eq!(chats[0].id, newer);

    engine.interrupt(&older).await.unwrap();
    let chats = until(&engine, |c| {
        c.iter().all(|chat| chat.status == Status::Idle)
    })
    .await;
    assert_eq!(chats[0].id, older);

    engine.send(&newer, "budget", Vec::new()).await.unwrap();
    let chats = until(&engine, |c| {
        c.iter().any(|chat| chat.status == Status::Failed)
    })
    .await;
    assert_eq!(chats[0].id, newer);
    engine.shutdown().await.unwrap();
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
        let header = json!({"type": "session", "version": 3, "id": id, "timestamp": chrono::DateTime::from_timestamp_millis(at), "cwd": cwd});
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
    let moved = index.find("b").unwrap().0;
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
    let source = super::session_file(dir.path(), &id);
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
    tokio::time::timeout(Duration::from_secs(5), changed.changed())
        .await
        .expect("moving the chat must notify subscribers")
        .unwrap();
    let listed = tool(&engine, "list_chats", json!({})).await.unwrap();
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["chats"][0]["id"], id);
    assert_eq!(listed["chats"][0]["cwd"], json!(destination));
    assert_eq!(listed["chats"][0]["title"], "Keep this title");
    assert!(!source.exists());

    let index =
        piron_engine::index::Index::load(&engine.config().state_dir.join("index.json")).unwrap();
    let (moved, _) = index.find(&id).unwrap();
    let contents = std::fs::read_to_string(moved).unwrap();
    let (header, history) = contents.split_once('\n').unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(header).unwrap()["cwd"],
        json!(destination)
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
    assert_eq!(std::fs::read_to_string(moved).unwrap(), contents);
    engine.shutdown().await.unwrap();

    let restarted = self::engine(dir.path(), Duration::from_secs(60)).await;
    assert_eq!(restarted.chats()[0].cwd, destination);
    restarted.send(&id, "edit", Vec::new()).await.unwrap();
    until(&restarted, |c| {
        c[0].status == Status::Idle && last_prompt(&c[0]) == Some("edit")
    })
    .await;
    assert!(destination.join("new.txt").exists());
    assert!(!original.join("new.txt").exists());
    assert!(
        std::fs::read_to_string(moved)
            .unwrap()
            .starts_with(&contents)
    );
    restarted.shutdown().await.unwrap();
}

#[test]
fn tool_calls_default_to_expanded_unless_saved_as_collapsed() {
    let dir = tempfile::tempdir().unwrap();
    assert!(Settings::load(dir.path()).unwrap().expand_tools);

    std::fs::write(Settings::path(dir.path()), r#"{"notify":"always"}"#).unwrap();
    let mut settings = Settings::load(dir.path()).unwrap();
    assert!(settings.expand_tools);

    settings.expand_tools = false;
    settings.save(dir.path()).unwrap();
    assert!(!Settings::load(dir.path()).unwrap().expand_tools);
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
    assert_eq!(title(chat).as_deref(), Some("fix the build"));
    until(&engine, |c| {
        c.iter()
            .any(|c| saved(c).as_deref() == Some("fix the build"))
    })
    .await;
    engine.send(&id, "and the tests", Vec::new()).await.unwrap();

    engine.send("old", "more", Vec::new()).await.unwrap();
    let old = |c: &[ChatInfo]| c.iter().any(|c| c.id == "old" && saved(c).is_some());
    let chats = until(&engine, old).await;
    let chat = chats.iter().find(|c| c.id == "old").unwrap();
    assert_eq!(saved(chat).as_deref(), Some("rename the old"));
    let heard = json!({"text": " uh fix the um build "});
    let polished = tool(&engine, "polish_dictation", heard.clone())
        .await
        .unwrap();
    let response: Value = serde_json::from_str(polished["text"].as_str().unwrap()).unwrap();
    assert_eq!(response["transcript"], "uh fix the um build");
    assert_eq!(response["contextWindow"], 300_000);
    assert_eq!(response["model"], "deep");
    assert_eq!(response["thinking"], "low");
    let blank = tool(&engine, "polish_dictation", json!({"text": " "})).await;
    assert!(blank.is_err());

    let unknown = json!({"sidecarModel": "faux/none"});
    let refused = tool(&engine, "set_settings", unknown).await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("no model faux/none"),
        "{refused:#}"
    );
    let unknown = json!({"guiModel": "faux/none"});
    assert!(tool(&engine, "set_settings", unknown).await.is_err());
    let picked = json!({"sidecarModel": "faux/quick", "notify": "always", "openAtLogin": false, "expandTools": true, "sendBehavior": "queue",
        "codemodeOnly": false, "backgroundJobs": false, "secondOpinion": true, "browserUse": true, "computerUse": false, "guiModel": "faux/quick", "guiThinking": "low",
        "contextWindowLimit": 180_000, "chatModels": ["faux/quick"]});
    let saved = tool(&engine, "set_settings", picked.clone()).await.unwrap();
    assert_eq!(saved, picked);
    let polished = tool(&engine, "polish_dictation", heard).await.unwrap();
    let response: Value = serde_json::from_str(polished["text"].as_str().unwrap()).unwrap();
    assert_eq!(response["model"], "quick");
    assert_eq!(response["contextWindow"], 180_000);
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
    let kept = Settings::load(&engine.config().state_dir).unwrap();
    assert_eq!(
        (
            kept.sidecar_model.as_deref(),
            kept.notify,
            kept.background_jobs
        ),
        (Some("faux/quick"), Notify::Always, false)
    );
    let (_, env) = piron_engine::agent_tools::pi_options(dir.path(), &kept);
    assert!(
        env.iter()
            .any(|(k, v)| k == "PIRON_BACKGROUND_JOBS" && v == "0")
    );
    assert!(
        env.iter()
            .any(|(k, v)| k == "PIRON_CHAT_MODELS" && v == "faux/quick")
    );
    let old = tempfile::tempdir().unwrap();
    std::fs::write(
        Settings::path(old.path()),
        r#"{"toolRouting": false, "secondOpinion": false, "secondOpinionReviewers": [{"model": "faux/quick", "thinking": "high"}]}"#,
    )
    .unwrap();
    let migrated = Settings::load(old.path()).unwrap();
    assert!(!migrated.second_opinion);
    assert!(!migrated.codemode_only);

    let item = piron_engine::login::path(&engine.config().home);
    assert!(!item.exists());
    let on = json!({"sidecarModel": "faux/quick", "notify": "always", "openAtLogin": true, "expandTools": true});
    tool(&engine, "set_settings", on).await.unwrap();
    let written = std::fs::read_to_string(&item).unwrap();
    assert!(
        written.contains("Piron.app") && written.contains("--hidden"),
        "{written}"
    );
    let mut cleared = picked;
    cleared["contextWindowLimit"] = Value::Null;
    tool(&engine, "set_settings", cleared).await.unwrap();
    assert!(!item.exists());
    let polished = tool(&engine, "polish_dictation", json!({"text": "test"}))
        .await
        .unwrap();
    let response: Value = serde_json::from_str(polished["text"].as_str().unwrap()).unwrap();
    assert_eq!(response["contextWindow"], 100_000);
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn an_extension_can_name_a_draft_before_the_first_message() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let id = engine.create(dir.path()).await.unwrap();
    engine.send(&id, "/name-draft", vec![]).await.unwrap();
    let chats = until(&engine, |chats| {
        chats[0].title.as_deref() == Some("From extension")
    })
    .await;
    assert!(chats[0].summary.is_none());

    // A catalog change must not discard Pi's in-memory draft.
    std::fs::write(dir.path().join("models.json"), "{}").unwrap();
    engine.send(&id, "hello", vec![]).await.unwrap();
    until(&engine, |chats| {
        chats[0].summary.as_ref().and_then(|s| s.title.as_deref()) == Some("From extension")
    })
    .await;
    engine.shutdown().await.unwrap();
}
