use std::time::Duration;

use piron_engine::engine::{Status, View};
use piron_pi::transcript::{Part, Role, Window};
use serde_json::json;

use super::{engine, job, job_alert, last_prompt, view_until};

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
    // A job continuation doesn't go through pi's normal prompt input hook.
    super::tool(
        &engine,
        "set_settings",
        json!({"contextWindowLimit": 175_000}),
    )
    .await
    .unwrap();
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
    assert_eq!(super::last_reply(&engine, &chat).await, "175000");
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
