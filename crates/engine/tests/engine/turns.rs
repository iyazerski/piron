use std::path::{Path, PathBuf};
use std::time::Duration;

use piron_engine::engine::{Engine, Status};
use serde_json::{Value, json};

use super::{append, engine, git, tool, until, view_until};

fn committed_repo(dir: &Path) -> PathBuf {
    let repo = dir.join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    std::fs::write(repo.join("b.txt"), "one\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "secret.env\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "start"]);
    repo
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
        let messages = read["messages"].as_array().unwrap();
        let settled = view["chat"]["status"] == "idle";
        let changes = read["turnChanges"].as_array().unwrap();
        let users = messages.iter().filter(|m| m["role"] == "user").count();
        if stored && settled && users == runs && !changes.is_empty() {
            return (changes.clone(), messages.clone());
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
    let repo = committed_repo(dir.path());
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
        &super::session_file(dir.path(), &id),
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
        json!({"chat": id, "id": engine.question(&id).unwrap().id, "value": "red"}),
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
    let repo = committed_repo(dir.path());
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
        json!({"chat": id, "id": engine.question(&id).unwrap().id, "value": "red"}),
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
        json!({"chat": id, "id": engine.question(&id).unwrap().id, "value": "blue"}),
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
