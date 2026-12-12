use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use piron_engine::server;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use super::{all_exited, engine, last_prompt, tool, until};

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

#[tokio::test]
async fn binding_replaces_only_a_stale_socket() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("engine.sock");
    std::fs::write(&path, b"keep").unwrap();
    assert!(server::bind(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"keep");

    std::fs::remove_file(&path).unwrap();
    drop(server::bind(&path).unwrap());
    // A concurrent fork can keep the listener alive until exec.
    tokio::time::timeout(Duration::from_secs(2), async {
        while UnixStream::connect(&path).await.is_ok() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("socket did not become stale");
    let _listener = server::bind(&path).unwrap();
    UnixStream::connect(&path).await.unwrap();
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
    let created = seen.iter().find(|r| r["id"] == 2).unwrap();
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
    let page = page["read"]["messages"].as_array().unwrap();
    let seen = read_until(&mut reader, |seen| {
        replay(frames.iter().chain(seen)).eq(page)
    })
    .await;
    frames.extend(seen.into_iter().filter(|r| r["event"] == "chat"));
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

fn replay<'a>(frames: impl IntoIterator<Item = &'a Value>) -> impl Iterator<Item = &'a Value> {
    let mut have = std::collections::HashMap::new();
    let mut ids: &[Value] = &[];
    for frame in frames.into_iter().filter(|r| r["event"] == "chat") {
        if frame["reset"] == true {
            have.clear();
        }
        for message in frame["messages"].as_array().unwrap() {
            have.insert(message["id"].as_str().unwrap(), message);
        }
        ids = frame["ids"].as_array().unwrap();
    }
    ids.iter().map(move |id| have[id.as_str().unwrap()])
}
