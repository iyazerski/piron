use std::time::Duration;

use piron_engine::engine::{Delivery, Status};
use piron_engine::transcript::{Part, Role, Window};
use serde_json::json;

use super::{engine, job, job_alert, last_prompt, tool, until, view_until};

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
    let steer_id = &steering.id;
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
    let first = &queued[0]["id"];
    let removed = &queued[1]["id"];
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
    let view = view_until(&engine, &id, |view| {
        view.run
            .as_ref()
            .is_some_and(|run| run.steering == ["change direction"])
    })
    .await;
    assert!(
        view.queued.is_empty(),
        "steering goes to pi, not the waiting queue"
    );
    engine.interrupt(&id).await.unwrap();
    engine.shutdown().await.unwrap();
}
