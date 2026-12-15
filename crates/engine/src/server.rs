use std::collections::HashMap;
use std::io::ErrorKind;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, watch};
use tokio::task::{AbortHandle, JoinSet};

use crate::engine::{AlertKind, Engine};
use crate::feed::{self, Feed};
use crate::tools::{self, Tool};

/// Throttle layouts to about seven frames per second while replies stream.
const FRAME: Duration = Duration::from_millis(150);

const OUT_QUEUE: usize = 64;

pub const MAX_LINE: u64 = 64 << 20;
const MAX_RETAINED_LINE: usize = 64 << 10;

pub fn bind(path: &Path) -> Result<UnixListener> {
    match std::os::unix::net::UnixStream::connect(path) {
        Ok(_) => bail!("an engine is already running at {}", path.display()),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e)
            if e.kind() == ErrorKind::ConnectionRefused
                && path.symlink_metadata()?.file_type().is_socket() =>
        {
            std::fs::remove_file(path).with_context(|| format!("removing {}", path.display()))?;
        }
        Err(e) => return Err(e).with_context(|| format!("connecting to {}", path.display())),
    }
    let listener =
        UnixListener::bind(path).with_context(|| format!("listening on {}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

pub async fn serve(engine: Engine, listener: UnixListener) -> Result<()> {
    loop {
        let (stream, _) = listener.accept().await.context("accepting a client")?;
        tokio::spawn(connection(engine.clone(), stream));
    }
}

#[derive(Deserialize)]
struct Request {
    id: Value,
    call: Option<String>,
    #[serde(default)]
    args: Value,
    subscribe: Option<String>,
    unsubscribe: Option<Value>,
}

fn encode_line<T: Serialize>(record: &T) -> Vec<u8> {
    let mut line = serde_json::to_vec(record).expect("JSON values serialize");
    line.push(b'\n');
    line
}

async fn connection(engine: Engine, stream: UnixStream) {
    let (read, mut write) = stream.into_split();
    let (out, mut queue) = mpsc::channel::<Vec<u8>>(OUT_QUEUE);
    let writer = tokio::spawn(async move {
        while let Some(line) = queue.recv().await {
            if write.write_all(&line).await.is_err() {
                break;
            }
        }
    });
    let mut calls = JoinSet::new();
    let mut subscriptions = JoinSet::new();
    let mut handles: HashMap<String, AbortHandle> = HashMap::new();
    let mut reader = BufReader::new(read);
    let mut line = Vec::new();
    loop {
        // Reap finished requests on long-lived connections.
        while calls.try_join_next().is_some() {}
        while subscriptions.try_join_next().is_some() {}
        handles.retain(|_, handle| !handle.is_finished());
        if line.capacity() > MAX_RETAINED_LINE {
            line = Vec::new();
        } else {
            line.clear();
        }
        match (&mut reader)
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)
            .await
        {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        // An oversized line destroys request framing; close rather than keep reading.
        if !line.ends_with(b"\n") && line.len() as u64 > MAX_LINE {
            let refused =
                json!({"id": null, "error": format!("a request longer than {MAX_LINE} bytes")});
            let _ = out.send(encode_line(&refused)).await;
            break;
        }
        let record = match serde_json::from_slice::<Request>(&line) {
            Ok(Request {
                id,
                call: Some(name),
                args,
                subscribe: None,
                unsubscribe: None,
            }) => {
                calls.spawn(call(engine.clone(), id, name, args, out.clone()));
                continue;
            }
            Ok(Request {
                id,
                call: None,
                subscribe: Some(topic),
                args,
                unsubscribe: None,
            }) => match subscribe(
                &mut subscriptions,
                &engine,
                &topic,
                args,
                id.clone(),
                out.clone(),
            ) {
                Ok(handle) => {
                    if let Some(old) = handles.insert(id.to_string(), handle) {
                        old.abort();
                    }
                    json!({"id": id, "ok": null})
                }
                Err(e) => json!({"id": id, "error": format!("{e:#}")}),
            },
            Ok(Request {
                id,
                call: None,
                subscribe: None,
                unsubscribe: Some(subscription),
                ..
            }) => {
                if let Some(handle) = handles.remove(&subscription.to_string()) {
                    handle.abort();
                }
                json!({"id": id, "ok": null})
            }
            Ok(Request { id, .. }) => {
                json!({"id": id, "error": "a request needs one of call, subscribe or unsubscribe"})
            }
            Err(e) => json!({"id": null, "error": format!("invalid request: {e}")}),
        };
        if out.send(encode_line(&record)).await.is_err() {
            break;
        }
    }
    // A client may close its side once it has sent everything, and still
    // read the answers.
    while calls.join_next().await.is_some() {}
    subscriptions.abort_all();
    drop(out);
    let _ = writer.await;
}

async fn call(engine: Engine, id: Value, name: String, args: Value, out: mpsc::Sender<Vec<u8>>) {
    let answer = match name.parse::<Tool>() {
        Ok(tool) => tools::call(&engine, tool, args).await,
        Err(e) => Err(e),
    };
    let record = match answer {
        Ok(value) => json!({"id": id, "ok": value}),
        Err(e) => json!({"id": id, "error": format!("{e:#}")}),
    };
    let _ = out.send(encode_line(&record)).await;
}

fn subscribe(
    subscriptions: &mut JoinSet<()>,
    engine: &Engine,
    topic: &str,
    args: Value,
    id: Value,
    out: mpsc::Sender<Vec<u8>>,
) -> Result<AbortHandle> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ChatArgs {
        chat: String,
        #[serde(default)]
        thinking: bool,
    }
    let changes = match topic {
        "models" => engine.subscribe_models(),
        "chats" => engine.subscribe(),
        "sign_in" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct SignInArgs {
                #[serde(default)]
                target: piron_pi::sign_in::Target,
            }
            let args: SignInArgs =
                serde_json::from_value(if args.is_null() { json!({}) } else { args })
                    .context("invalid arguments")?;
            engine.sign_in(args.target).subscribe()
        }
        "job_notices" => {
            let mut alerts = engine.alerts();
            return Ok(subscriptions.spawn(async move {
                loop {
                    match alerts.recv().await {
                        Ok(alert) => {
                            if let AlertKind::Job { id: job, title, status } = alert.kind
                                && out.send(encode_line(&json!({
                                    "event": "job_notices", "subscription": id,
                                    "chat": alert.chat, "id": job, "title": title, "status": status,
                                }))).await.is_err()
                            {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            }));
        }
        "chat" => {
            let args: ChatArgs = serde_json::from_value(args).context("invalid arguments")?;
            let changes = engine.subscribe_chat(&args.chat)?;
            let feed = Feed::new(engine.clone(), args.chat.clone(), args.thinking);
            let chat = args.chat;
            return Ok(subscriptions.spawn(feed::follow(
                changes,
                feed,
                FRAME,
                async move |result: Result<feed::Frame, String>| {
                    let bytes = match result {
                        Ok(mut frame) => {
                            frame.event = Some("chat");
                            frame.chat_id = Some(chat.clone());
                            frame.subscription = Some(id.clone());
                            encode_line(&frame)
                        }
                        Err(error) => encode_line(&json!({
                            "event": "chat",
                            "chatId": chat,
                            "subscription": id,
                            "error": error,
                        })),
                    };
                    out.send(bytes).await.is_ok()
                },
            )));
        }
        _ => bail!("no subscription {topic}"),
    };
    let notice = json!({"event": topic, "subscription": id});
    Ok(subscriptions.spawn(push(changes, notice, out)))
}

async fn push(mut changes: watch::Receiver<u64>, mut notice: Value, out: mpsc::Sender<Vec<u8>>) {
    while changes.changed().await.is_ok() {
        notice["revision"] = json!(*changes.borrow_and_update());
        if out.send(encode_line(&notice)).await.is_err() {
            break;
        }
    }
}
