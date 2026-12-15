use std::time::Duration;

use piron_engine::engine::{Delivery, Status};
use piron_pi::transcript::{Part, Role, Window};
use serde_json::{Value, json};

use super::{engine, last_prompt, tool, until, view_until};

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_runs_from_wherever_it_was_typed() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let path = dir.path().join("skills/review/SKILL.md");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        "---\nname: review\ndescription: Review the diff\ndisable-model-invocation: true\n---\nRead the diff.",
    )
    .unwrap();
    let review = json!([{"name": "review", "description": "Review the diff", "ref": "$review", "path": path}]);
    let skills = tool(&engine, "list_skills", json!({"project": dir.path()}))
        .await
        .unwrap();
    assert_eq!(skills["skills"], review, "for a new chat");

    let id = engine.create(dir.path()).await.unwrap();
    let skills = tool(&engine, "list_skills", json!({"chat": id}))
        .await
        .unwrap();
    assert_eq!(skills["skills"], review, "for a chat");
    let text = "/review\nthe /review route in @`src/a $review file.rs`, then $review with $unknown";
    tool(&engine, "send_message", json!({"chat": id, "text": text}))
        .await
        .unwrap();
    until(&engine, |c| {
        last_prompt(&c[0])
            == Some(
                "$review the /review route in @`src/a $review file.rs`, then $review with $unknown",
            )
    })
    .await;
    let view = tool(&engine, "chat_view", json!({"chat": id}))
        .await
        .unwrap();
    let user = &view["read"]["messages"][0];
    assert_eq!(
        user["parts"],
        json!([{"kind": "text", "text": text.replacen("/review", "$review", 1)}]),
        "both triggers resolve to the same skill mention"
    );
    view_until(&engine, &id, |view| view.chat.status == Status::Idle).await;
    let session = super::session_file(dir.path(), &id);
    let saved = std::fs::read_to_string(session).unwrap();
    let user = saved
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|entry| entry["message"]["role"] == "user")
        .unwrap();
    let prompt = user["message"]["content"][0]["text"].as_str().unwrap();
    assert!(prompt.starts_with("<skill name=\"review\""), "{prompt}");
    assert_eq!(prompt.matches("Read the diff.").count(), 2, "{prompt}");
    assert!(prompt.ends_with(" with $unknown"), "{prompt}");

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
        json!({"chat": id, "id": engine.question(&id).unwrap().id, "value": "red"}),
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

    let path = dir.path().join("skills/review/SKILL.md");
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
