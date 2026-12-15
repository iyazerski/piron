use std::time::Duration;

use piron_engine::engine::{ChatInfo, Engine, Status};
use piron_engine::settings::{Notify, Settings};
use piron_engine::transcript::Window;
use serde_json::{Value, json};

use super::{all_exited, engine, last_prompt, tool, until};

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
    engine.shutdown().await.unwrap();
}
