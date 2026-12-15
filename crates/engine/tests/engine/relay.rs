use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use piron_engine::engine::Engine;
use piron_relay_client::seal::{Keys, Purpose};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{
    Callback, ErrorResponse, Request, Response,
};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use super::{engine, job, tool};

struct Handshake<'a>(&'a mut (String, Option<String>));

impl Callback for Handshake<'_> {
    fn on_request(self, request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        let header = request.headers().get("authorization");
        *self.0 = (
            request.uri().path().to_owned(),
            header
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned),
        );
        Ok(response)
    }
}

type MacSocket = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

async fn accept_mac(listener: &TcpListener) -> (MacSocket, String, Option<String>) {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut handshake = (String::new(), None);
        let socket = tokio_tungstenite::accept_hdr_async(tcp, Handshake(&mut handshake))
            .await
            .unwrap();
        (socket, handshake.0, handshake.1)
    })
    .await
    .expect("the engine never connected to the relay")
}

async fn phone_link_until(engine: &Engine, wanted: impl Fn(&Value) -> bool) -> Value {
    let wait = async {
        loop {
            let link = tool(engine, "get_phone_link", json!({})).await.unwrap();
            if wanted(&link) {
                return link;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap()
}

async fn to_mac(socket: &mut MacSocket, message: Value) {
    let text = message.to_string();
    socket.send(Message::Text(text.into())).await.unwrap();
}

async fn from_mac(socket: &mut MacSocket) -> Value {
    until_from_mac(socket, |_| true).await
}

fn sealed_call(phone: &Keys, id: u64, tool: &str, args: Value) -> (Value, [u8; 12]) {
    sealed(phone, id, &json!({"tool": tool, "args": args}))
}

fn sealed(phone: &Keys, id: u64, call: &Value) -> (Value, [u8; 12]) {
    let (data, nonce) = phone.seal(Purpose::Call, &call.to_string()).unwrap();
    let message = json!({"type": "call", "id": id, "sealed": {"phone": phone.phone, "data": data}});
    (message, nonce)
}

fn opened_reply(phone: &Keys, nonce: [u8; 12], reply: &Value) -> Value {
    let data = reply["result"]["Ok"].as_str().unwrap();
    let opened = phone.open(Purpose::Reply(nonce), data).unwrap();
    serde_json::from_str(&opened.text).unwrap()
}

fn opened_notice(phone: &Keys, notify: &Value) -> Value {
    let notices = notify["notices"].as_array().unwrap();
    let mine = notices
        .iter()
        .find(|n| n["phone"] == phone.phone.as_str())
        .unwrap();
    let opened = phone
        .open(Purpose::Notice, mine["data"].as_str().unwrap())
        .unwrap();
    serde_json::from_str(&opened.text).unwrap()
}

async fn until_from_mac(socket: &mut MacSocket, wanted: impl Fn(&Value) -> bool) -> Value {
    let wait = async {
        loop {
            let Message::Text(body) = socket.next().await.unwrap().unwrap() else {
                continue;
            };
            let message = serde_json::from_str(&body).unwrap();
            if wanted(&message) {
                return message;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap()
}

#[tokio::test]
async fn stopping_pairing_closes_the_socket_and_clears_the_code() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("http://{}", listener.local_addr().unwrap());
    tool(&engine, "link_phone", json!({"relay": relay}))
        .await
        .unwrap();
    let (mut socket, _, _) = accept_mac(&listener).await;
    from_mac(&mut socket).await;
    to_mac(
        &mut socket,
        json!({"type": "code", "code": "c0de", "expiresIn": 600}),
    )
    .await;
    phone_link_until(&engine, |link| link["pairing"]["state"] == "waiting").await;

    let stopped = tool(&engine, "stop_linking_phone", json!({}))
        .await
        .unwrap();
    assert_eq!(stopped["pairing"], Value::Null);
    let end = tokio::time::timeout(Duration::from_secs(5), socket.next())
        .await
        .unwrap();
    assert!(matches!(end, None | Some(Err(_) | Ok(Message::Close(_)))));
    assert_eq!(
        tool(&engine, "get_phone_link", json!({})).await.unwrap(),
        stopped
    );
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_relay_link_answers_the_phones_calls_and_tells_it_what_happened() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;

    assert_eq!(
        tool(&engine, "get_phone_link", json!({})).await.unwrap(),
        json!({"link": null, "phones": [], "pairing": null, "relay": "https://piron.iyazerski.dev"})
    );
    let plain = json!({"relay": "http://relay.example.com"});
    let plain = tool(&engine, "link_phone", plain).await.unwrap_err();
    assert!(format!("{plain:#}").contains("https://"), "{plain:#}");

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("http://{}", listener.local_addr().unwrap());
    tool(&engine, "set_settings", json!({"notify": "always"}))
        .await
        .unwrap();
    let pairing = |state: &'static str| move |link: &Value| link["pairing"]["state"] == state;
    let started = tool(&engine, "link_phone", json!({"relay": relay})).await;
    assert_eq!(started.unwrap()["pairing"], json!({"state": "starting"}));
    let (mut waiting, path, bearer) = accept_mac(&listener).await;
    assert_eq!((path.as_str(), bearer), ("/pair", None));
    let start = from_mac(&mut waiting).await;
    assert_eq!(start["protocol"], 7);
    assert!(!start["name"].as_str().unwrap().is_empty(), "{start}");
    let expired = CloseFrame {
        code: CloseCode::Policy,
        reason: "the code expired".into(),
    };
    waiting.close(Some(expired)).await.unwrap();
    let failed = phone_link_until(&engine, pairing("failed")).await;
    assert_eq!(failed["pairing"]["error"], "the code expired");

    tool(&engine, "link_phone", json!({"relay": relay}))
        .await
        .unwrap();
    let (mut waiting, _, _) = accept_mac(&listener).await;
    from_mac(&mut waiting).await;
    to_mac(
        &mut waiting,
        json!({"type": "code", "code": "c0de", "expiresIn": 600}),
    )
    .await;
    let shown = phone_link_until(&engine, pairing("waiting")).await;
    let url = shown["pairing"]["url"].as_str().unwrap();
    let secret = url.strip_prefix(&format!("{relay}/#/pair/c0de/")).unwrap();
    let phone = Keys::derive(secret).unwrap();
    to_mac(&mut waiting, json!({"type": "linked", "token": "t0ken"})).await;
    let (mut socket, path, bearer) = accept_mac(&listener).await;
    assert_eq!(
        (path.as_str(), bearer.as_deref()),
        ("/connect", Some("Bearer t0ken"))
    );
    let hello = from_mac(&mut socket).await;
    assert_eq!(hello["protocol"], 7);
    assert_eq!(hello["version"], piron_engine::VERSION);
    let linked = phone_link_until(&engine, |link| link["link"]["status"] == "connected").await;
    assert_eq!(
        linked,
        json!({"link": {"relay": relay, "status": "connected", "error": null},
               "phones": [phone.phone], "pairing": {"state": "linked"}, "relay": relay})
    );
    assert!(dir.path().join("state/relay.json").exists());
    let (list, list_nonce) = sealed_call(&phone, 7, "list_chats", json!({}));
    let (open, open_nonce) = sealed_call(&phone, 8, "open_terminal", json!({}));
    let (settings, settings_nonce) =
        sealed_call(&phone, 6, "set_settings", json!({"sidecarModel": null}));
    let forged = json!({"type": "call", "id": 5, "sealed": {"phone": phone.phone, "data": "AQID"}});
    let mut replayed = list.clone();
    replayed["id"] = json!(4);
    let calls = [json!("nonsense"), list, open, settings, forged, replayed];
    for call in calls {
        let text = call
            .as_str()
            .map_or_else(|| call.to_string(), str::to_owned);
        socket.send(Message::Text(text.into())).await.unwrap();
    }
    let mut replies = std::collections::BTreeMap::new();
    while replies.len() < 5 {
        let reply = from_mac(&mut socket).await;
        replies.insert(reply["id"].as_u64().unwrap(), reply);
    }
    assert_eq!(
        opened_reply(&phone, list_nonce, &replies[&7]),
        json!({"ok": {"total": 0, "chats": []}})
    );
    assert!(
        phone
            .open(
                Purpose::Reply(open_nonce),
                replies[&7]["result"]["Ok"].as_str().unwrap()
            )
            .is_err()
    );
    assert_eq!(
        opened_reply(&phone, open_nonce, &replies[&8]),
        json!({"error": "no tool open_terminal"})
    );
    assert_eq!(
        opened_reply(&phone, settings_nonce, &replies[&6]),
        json!({"error": "the phone can't call set_settings"})
    );
    assert!(replies[&5]["result"]["Err"].is_string(), "{}", replies[&5]);
    let replay = replies[&4]["result"]["Err"].as_str().unwrap();
    assert!(replay.contains("replay"), "{replay}");

    let project = json!({"project": dir.path(), "prompt": "ask"});
    let create = json!({"tool": "create_chat", "args": project, "op": "op-1"});
    let (create, create_nonce) = sealed(&phone, 9, &create);
    socket
        .send(Message::Text(create.to_string().into()))
        .await
        .unwrap();
    // The relay sends the call reply and the input alert from independent tasks.
    let reply = |m: &Value| m["id"] == 9;
    let notice = |m: &Value| m["type"] == "notify";
    let first = until_from_mac(&mut socket, |m| reply(m) || notice(m)).await;
    let (made, asked) = if reply(&first) {
        (first, until_from_mac(&mut socket, notice).await)
    } else {
        (until_from_mac(&mut socket, reply).await, first)
    };
    let made = opened_reply(&phone, create_nonce, &made);
    let chat = made["ok"]["chatId"].as_str().unwrap().to_owned();
    let asked = opened_notice(&phone, &asked);
    assert_eq!(
        (&asked["kind"], &asked["chat"]),
        (&json!("input"), &json!(chat))
    );
    assert_eq!(asked["body"], "Needs your answer: Pick one");
    let args = json!({"chat": chat, "id": engine.question(&chat).unwrap().id, "value": "red"});
    let (answer, _) = sealed_call(&phone, 10, "respond_to_input", args);
    to_mac(&mut socket, answer).await;
    let finished = until_from_mac(&mut socket, |m| m["type"] == "notify").await;
    let finished = opened_notice(&phone, &finished);
    assert_eq!(
        (&finished["kind"], &finished["body"]),
        (&json!("finished"), &json!("You picked red."))
    );
    let args = json!({"chat": chat, "request": {"action": "list"}});
    let (list_jobs, nonce) = sealed_call(&phone, 11, "background_job", args);
    to_mac(&mut socket, list_jobs).await;
    let rejected = until_from_mac(&mut socket, |m| m["id"] == 11).await;
    assert_eq!(
        opened_reply(&phone, nonce, &rejected),
        json!({"error": "the phone can't call background_job"})
    );
    let started = job(
        &engine,
        &chat,
        json!({
            "action": "start", "title": "Check publication", "command": "printf private-output",
            "timeout_seconds": 5,
            "on_success": {"command": "printf private-hook-output", "notify_user": true},
        }),
    )
    .await;
    let notice = until_from_mac(&mut socket, |m| m["type"] == "notify").await;
    assert_eq!(
        opened_notice(&phone, &notice),
        json!({
            "kind": "job", "job": started["id"], "chat": chat, "title": "Check publication",
            "body": "Command: Succeeded. Hook: Succeeded",
        })
    );

    let again = json!({"tool": "create_chat", "args": project, "op": "op-1"});
    let (again, again_nonce) = sealed(&phone, 19, &again);
    to_mac(&mut socket, again).await;
    let again = until_from_mac(&mut socket, |m| m["id"] == 19).await;
    assert_eq!(opened_reply(&phone, again_nonce, &again), made);
    let mut nonces = std::collections::BTreeMap::new();
    for (id, chat) in [(20, chat.as_str()), (21, "nope")] {
        let request = json!({"chat": chat}).to_string();
        let (data, nonce) = phone.seal(Purpose::Watch, &request).unwrap();
        nonces.insert(id, nonce);
        let watch =
            json!({"type": "watch", "id": id, "sealed": {"phone": phone.phone, "data": data}});
        to_mac(&mut socket, watch).await;
    }
    let mut frames = std::collections::BTreeMap::new();
    while frames.len() < 2 {
        let frame = until_from_mac(&mut socket, |m| m["type"] == "frame").await;
        let id = frame["id"].as_u64().unwrap();
        let data = frame["frame"]["Ok"].as_str().unwrap();
        let opened = phone.open(Purpose::Frame(nonces[&id], 0), data).unwrap();
        let opened: Value = serde_json::from_str(&opened.text).unwrap();
        frames.entry(id).or_insert(opened);
    }
    assert_eq!(frames[&20]["reset"], true, "{}", frames[&20]);
    assert_eq!(
        frames[&20]["ids"].as_array().unwrap().len(),
        2,
        "{}",
        frames[&20]
    );
    assert_eq!(frames[&21], json!({"error": "no chat nope"}));
    to_mac(&mut socket, json!({"type": "unwatch", "id": 20})).await;

    let (crash, _) = sealed_call(
        &phone,
        11,
        "send_message",
        json!({"chat": chat, "text": "ask"}),
    );
    to_mac(&mut socket, crash).await;
    let waiting = until_from_mac(&mut socket, |m| m["type"] == "notify").await;
    assert_eq!(opened_notice(&phone, &waiting)["kind"], "input");
    super::kill_pi(dir.path(), &chat);
    let cut = until_from_mac(&mut socket, |m| m["type"] == "notify").await;
    let cut = opened_notice(&phone, &cut);
    assert_eq!(
        (&cut["kind"], &cut["body"]),
        (&json!("interrupted"), &json!("The run stopped: pi exited."))
    );

    let other = json!({"relay": "https://relay.example.com"});
    let other = tool(&engine, "link_phone", other).await.unwrap_err();
    assert!(
        format!("{other:#}").contains("unlink it first"),
        "{other:#}"
    );
    tool(&engine, "link_phone", json!({})).await.unwrap();
    let (mut waiting, path, bearer) = accept_mac(&listener).await;
    assert_eq!(
        (path.as_str(), bearer.as_deref()),
        ("/pair", Some("Bearer t0ken"))
    );
    from_mac(&mut waiting).await;
    to_mac(
        &mut waiting,
        json!({"type": "code", "code": "c0de2", "expiresIn": 600}),
    )
    .await;
    let shown = phone_link_until(&engine, pairing("waiting")).await;
    let url = shown["pairing"]["url"].as_str().unwrap();
    let second = Keys::derive(url.rsplit('/').next().unwrap()).unwrap();
    assert_ne!(second.phone, phone.phone);
    to_mac(&mut waiting, json!({"type": "linked", "token": null})).await;
    phone_link_until(&engine, pairing("linked")).await;
    for (id, keys) in [(12, &second), (13, &phone)] {
        let (call, nonce) = sealed_call(keys, id, "list_chats", json!({}));
        to_mac(&mut socket, call).await;
        let reply = until_from_mac(&mut socket, |m| m["id"] == id).await;
        assert_eq!(opened_reply(keys, nonce, &reply)["ok"]["total"], 1);
    }

    engine.shutdown().await.unwrap();
    drop(socket);
    let engine = self::engine(dir.path(), Duration::from_secs(60)).await;
    let (mut socket, path, bearer) = accept_mac(&listener).await;
    assert_eq!(
        (path.as_str(), bearer.as_deref()),
        ("/connect", Some("Bearer t0ken"))
    );
    assert_eq!(from_mac(&mut socket).await["type"], "hello");
    to_mac(&mut socket, create).await;
    let replay = until_from_mac(&mut socket, |m| m["id"] == 9).await;
    assert!(
        replay["result"]["Err"]
            .as_str()
            .is_some_and(|error| error.contains("replay")),
        "an accepted create must not run again after restart: {replay}"
    );
    let (list, nonce) = sealed_call(&phone, 22, "list_chats", json!({}));
    to_mac(&mut socket, list).await;
    let listed = until_from_mac(&mut socket, |m| m["id"] == 22).await;
    assert_eq!(opened_reply(&phone, nonce, &listed)["ok"]["total"], 1);

    let replay_path = dir
        .path()
        .join("state/relay-replays")
        .join(format!("{}.json", phone.phone));
    let saved_replays = std::fs::read(&replay_path).unwrap();
    std::fs::remove_file(&replay_path).unwrap();
    std::fs::create_dir(&replay_path).unwrap();
    let (blocked, _) = sealed_call(&phone, 23, "create_chat", project);
    to_mac(&mut socket, blocked).await;
    let blocked = until_from_mac(&mut socket, |m| m["id"] == 23).await;
    assert!(blocked["result"]["Err"].is_string(), "{blocked}");
    assert_eq!(
        engine.chats().len(),
        1,
        "a failed replay save must block dispatch"
    );
    std::fs::remove_dir(&replay_path).unwrap();
    std::fs::write(&replay_path, saved_replays).unwrap();

    let mut ids = vec![phone.phone.clone(), second.phone.clone()];
    ids.sort();
    let linked = tool(&engine, "get_phone_link", json!({})).await.unwrap();
    assert_eq!(linked["phones"], json!(ids));
    assert!(tool(&engine, "unlink_phone", json!({})).await.is_err());
    assert!(
        tool(&engine, "unlink_phone", json!({"phone": "unknown"}))
            .await
            .is_err()
    );

    for (id, keys) in [(30, &phone), (31, &second)] {
        let (data, _) = keys
            .seal(Purpose::Watch, &json!({"chat": chat}).to_string())
            .unwrap();
        to_mac(
            &mut socket,
            json!({"type": "watch", "id": id, "sealed": {"phone": keys.phone, "data": data}}),
        )
        .await;
        let frame = until_from_mac(&mut socket, |m| m["type"] == "frame" && m["id"] == id).await;
        assert!(frame["frame"]["Ok"].is_string(), "{frame}");
    }
    let unlinked = tool(&engine, "unlink_phone", json!({"phone": phone.phone}))
        .await
        .unwrap();
    assert_eq!(unlinked["phones"], json!([second.phone]));
    assert_eq!(unlinked["link"]["status"], "connected");
    let ended = until_from_mac(&mut socket, |m| m["type"] == "frame" && m["id"] == 30).await;
    assert!(ended["frame"]["Err"].as_str().unwrap().contains("unlinked"));
    let (blocked, _) = sealed_call(&phone, 32, "list_chats", json!({}));
    to_mac(&mut socket, blocked).await;
    let blocked = until_from_mac(&mut socket, |m| m["id"] == 32 && m["type"] == "reply").await;
    assert!(
        blocked["result"]["Err"]
            .as_str()
            .unwrap()
            .contains("isn't linked")
    );
    let (send, _) = sealed_call(
        &second,
        33,
        "send_message",
        json!({"chat": chat, "text": "after unlink"}),
    );
    to_mac(&mut socket, send).await;
    let frame = until_from_mac(&mut socket, |m| m["type"] == "frame" && m["id"] == 31).await;
    assert!(
        frame["frame"]["Ok"].is_string(),
        "other phone keeps streaming: {frame}"
    );

    engine.shutdown().await.unwrap();
    drop(socket);
    let engine = self::engine(dir.path(), Duration::from_secs(60)).await;
    let (mut socket, _, _) = accept_mac(&listener).await;
    assert_eq!(from_mac(&mut socket).await["type"], "hello");
    let linked = phone_link_until(&engine, |link| link["link"]["status"] == "connected").await;
    assert_eq!(linked["phones"], json!([second.phone]));
    let (blocked, _) = sealed_call(&phone, 34, "list_chats", json!({}));
    to_mac(&mut socket, blocked).await;
    let blocked = until_from_mac(&mut socket, |m| m["id"] == 34 && m["type"] == "reply").await;
    assert!(
        blocked["result"]["Err"].is_string(),
        "unlink survives restart: {blocked}"
    );
    let (list, nonce) = sealed_call(&second, 35, "list_chats", json!({}));
    to_mac(&mut socket, list).await;
    let listed = until_from_mac(&mut socket, |m| m["id"] == 35 && m["type"] == "reply").await;
    assert_eq!(opened_reply(&second, nonce, &listed)["ok"]["total"], 1);

    let unlinked = tool(&engine, "unlink_phone", json!({"phone": second.phone}))
        .await
        .unwrap();
    assert_eq!(unlinked["phones"], json!([]));
    assert_eq!(unlinked["link"], Value::Null);
    let closed = async {
        while let Some(Ok(message)) = socket.next().await {
            if message.is_close() {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), closed)
        .await
        .unwrap();
    let (mut forgetting, path, bearer) = accept_mac(&listener).await;
    assert_eq!(
        (path.as_str(), bearer.as_deref()),
        ("/connect", Some("Bearer t0ken"))
    );
    assert_eq!(from_mac(&mut forgetting).await["type"], "hello");
    assert_eq!(from_mac(&mut forgetting).await, json!({"type": "forget"}));
    forgetting.close(None).await.unwrap();
    assert!(!dir.path().join("state/relay.json").exists());
    engine.shutdown().await.unwrap();
}
