#[path = "../../../pi/tests/support/mod.rs"]
mod support;

mod attachments;
mod chats;
mod jobs;
mod lifecycle;
mod models;
mod queue;
mod relay;
mod settings;
mod skills;
mod socket;
mod turns;
mod views;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use piron_engine::engine::{AlertKind, ChatInfo, Config, Engine, SecretStore, Status, View};
use piron_engine::tools::{self, Tool};
use piron_pi::transcript::{Part, Window};
use serde_json::{Value, json};

// A valid one-pixel image. Pi drops malformed inline images.
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

fn kill_pi(dir: &Path, id: &str) {
    let pid = runtime(dir)[id]["pid"].as_u64().unwrap();
    assert!(
        std::process::Command::new("kill")
            .arg("-KILL")
            .arg(pid.to_string())
            .status()
            .unwrap()
            .success()
    );
}

async fn engine(dir: &Path, idle: Duration) -> Engine {
    let wrapper = support::pi(dir);
    let sessions = dir.join("sessions");
    let extensions = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pi");
    assert!(
        extensions.join("pi-setup.js").exists(),
        "run make extensions first"
    );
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
        speech: Some(dir.join("quill-speech")),
        extensions,
        secrets: SecretStore::File,
        gh,
    };
    Engine::start(config).await.unwrap()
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
    tokio::time::timeout(Duration::from_secs(15), wait)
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
    tokio::time::timeout(Duration::from_secs(15), wait)
        .await
        .expect("the chat view never got there")
}

fn session_file(dir: &Path, id: &str) -> std::path::PathBuf {
    piron_pi::session::files(&dir.join("sessions"))
        .unwrap()
        .into_iter()
        .find(|p| p.file_stem().unwrap().to_string_lossy().ends_with(id))
        .unwrap()
}

fn runtime(dir: &Path) -> Value {
    piron_json_file::load(&dir.join("state/runtime.json"))
        .unwrap()
        .unwrap()
}

async fn all_exited(dir: &Path) {
    for _ in 0..250 {
        if runtime(dir).as_object().unwrap().is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("pi never exited: {}", runtime(dir));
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
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let AlertKind::Job { id, status, .. } = alerts.recv().await.unwrap().kind {
                return (id, status);
            }
        }
    })
    .await
    .expect("the job should send its completion notice")
}

// Close the append before waiting: FSEvents reports a write when the file closes.
fn append(path: &Path, entry: &Value) {
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    std::io::Write::write_all(&mut file, format!("{entry}\n").as_bytes()).unwrap();
}

async fn tool(engine: &Engine, tool: &str, args: Value) -> anyhow::Result<Value> {
    piron_engine::tools::call(engine, tool.parse().unwrap(), args).await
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
