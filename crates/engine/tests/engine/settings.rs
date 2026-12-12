use std::time::Duration;

use piron_engine::engine::Engine;
use piron_engine::sign_in::Target;
use serde_json::{Value, json};

use super::{engine, tool};

async fn sign_in_until(engine: &Engine, target: Target, field: &str) -> Value {
    let mut changes = engine.sign_in(target).subscribe();
    let wait = async {
        loop {
            let args = match target {
                Target::Accounts => json!({}),
                Target::Mcp => json!({"target": "mcp"}),
            };
            let state = tool(engine, "sign_in_state", args).await.unwrap();
            if !state[field].is_null() {
                return state;
            }
            changes.changed().await.unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap_or_else(|_| panic!("{target:?} sign-in never returned {field}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_relays_pis_steps_and_the_users_answer() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let state_until = |field| sign_in_until(&engine, Target::Accounts, field);
    let answer =
        |state: &Value, value: &str| json!({"prompt": state["prompt"]["id"], "value": value});

    let args = json!({"provider": "fake", "apiKey": true});
    tool(&engine, "sign_in", args).await.unwrap();
    let asking = state_until("prompt").await;
    assert_eq!(asking["prompt"]["kind"], "secret");
    assert_eq!(asking["prompt"]["message"], "Enter Fake API key");
    tool(&engine, "answer_sign_in", answer(&asking, "bad-key"))
        .await
        .unwrap();
    let failed = state_until("result").await;
    assert_eq!(
        failed["result"],
        json!({"signedIn": false, "error": "that key is wrong"})
    );

    tool(&engine, "sign_in", json!({"provider": "fake"}))
        .await
        .unwrap();
    let asking = state_until("prompt").await;
    let code = json!({"code": "ABCD-1234", "url": "https://example.com/device", "open": false});
    assert_eq!(asking["deviceCode"], code);
    assert_eq!(asking["note"], "Requests follow Unpaid Services terms.");
    assert_eq!(
        asking["noteLinks"],
        json!([{"label": "Unpaid Services terms", "url": "https://example.com/terms"}])
    );
    tool(&engine, "answer_sign_in", answer(&asking, "good-key"))
        .await
        .unwrap();
    let done = state_until("result").await;
    assert_eq!(done["result"]["signedIn"], true, "{done}");
    let accounts = tool(&engine, "list_accounts", json!({})).await.unwrap();
    assert_eq!(accounts[0]["provider"], "fake", "{accounts}");
    let after = tool(&engine, "sign_out", json!({"provider": "fake"}))
        .await
        .unwrap();
    assert_eq!(after, json!([]));

    let revisions = engine.sign_in(Target::Accounts).subscribe();
    let old = tool(&engine, "sign_in", json!({"provider": "fake"}))
        .await
        .unwrap();
    let new = tool(&engine, "sign_in", json!({"provider": "fake"}))
        .await
        .unwrap();
    let asking = state_until("prompt").await;
    // A late cancel for a replaced sign-in leaves the new one alone.
    let late = json!({"attempt": old["attempt"]});
    let still = tool(&engine, "cancel_sign_in", late).await.unwrap();
    assert_eq!(still["prompt"], asking["prompt"], "{still}");
    let cancel = json!({"attempt": new["attempt"]});
    let cleared = tool(&engine, "cancel_sign_in", cancel).await.unwrap();
    assert!(cleared["provider"].is_null(), "{cleared}");
    let latest = *revisions.borrow();
    assert_eq!(cleared["revision"], latest);
    assert!(latest > asking["revision"].as_u64().unwrap());
    let stale = tool(&engine, "answer_sign_in", answer(&asking, "x")).await;
    assert!(stale.is_err());
    let setup = dir.path().join("extensions/pi-setup.js");
    let running = || {
        let pgrep = std::process::Command::new("pgrep")
            .arg("-f")
            .arg(&setup)
            .output()
            .unwrap();
        !pgrep.stdout.is_empty()
    };
    for _ in 0..50 {
        if !running() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!running(), "a sign-in kept running");
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_servers_toggle_sign_in_reauth_and_sign_out() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("mcp.json"),
        json!({
            "mcpServers": {
                "sentry": { "url": "https://mcp.sentry.dev/mcp" },
                "local": { "command": "echo", "args": ["ok"] }
            }
        })
        .to_string(),
    )
    .unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;

    let listed = tool(&engine, "list_mcp_servers", json!({})).await.unwrap();
    let servers = listed["servers"].as_array().unwrap();
    assert_eq!(servers.len(), 2);
    assert_eq!(servers[0]["name"], "local");
    assert_eq!(servers[0]["state"], "connected");
    assert_eq!(servers[0]["tools"].as_array().unwrap().len(), 3);
    assert_eq!(servers[0]["oauth"], false);
    assert_eq!(servers[1]["name"], "sentry");
    assert_eq!(servers[1]["state"], "needs-auth");
    assert_eq!(servers[1]["oauth"], true);
    assert_eq!(servers[1]["hasStoredAuth"], false);

    let disabled = tool(
        &engine,
        "set_mcp_server",
        json!({"server": "local", "enabled": false}),
    )
    .await
    .unwrap();
    assert_eq!(disabled["servers"][0]["enabled"], false);
    assert_eq!(disabled["servers"][0]["state"], "disabled");
    assert_eq!(disabled["servers"][0]["tools"], json!([]));

    let enabled = tool(
        &engine,
        "set_mcp_server",
        json!({"server": "local", "enabled": true}),
    )
    .await
    .unwrap();
    assert_eq!(enabled["servers"][0]["enabled"], true);
    assert_eq!(enabled["servers"][0]["state"], "connected");
    assert_eq!(enabled["servers"][0]["tools"].as_array().unwrap().len(), 3);

    let state_until = |field| sign_in_until(&engine, Target::Mcp, field);

    tool(&engine, "mcp_sign_in", json!({"server": "sentry"}))
        .await
        .unwrap();
    let asking = state_until("prompt").await;
    assert_eq!(
        asking["browser"],
        "https://auth.example.com/authorize?server=sentry"
    );
    assert_eq!(asking["prompt"]["kind"], "manual_code");
    tool(
        &engine,
        "answer_sign_in",
        json!({"target": "mcp", "prompt": asking["prompt"]["id"], "value": "http://127.0.0.1:9999/callback?code=one"}),
    )
    .await
    .unwrap();
    let done = state_until("result").await;
    assert_eq!(done["result"]["signedIn"], true, "{done}");
    assert!(done["revision"].as_u64().unwrap() > asking["revision"].as_u64().unwrap());

    let signed_in = tool(&engine, "list_mcp_servers", json!({})).await.unwrap();
    assert_eq!(signed_in["servers"][1]["state"], "connected");
    assert_eq!(
        signed_in["servers"][1]["tools"].as_array().unwrap().len(),
        2
    );
    assert_eq!(signed_in["servers"][1]["hasStoredAuth"], true);

    tool(
        &engine,
        "mcp_sign_in",
        json!({"server": "sentry", "reauth": true}),
    )
    .await
    .unwrap();
    let reauth = state_until("prompt").await;
    tool(
        &engine,
        "answer_sign_in",
        json!({"target": "mcp", "prompt": reauth["prompt"]["id"], "value": "http://127.0.0.1:9999/callback?code=two"}),
    )
    .await
    .unwrap();
    let reauth_done = state_until("result").await;
    assert_eq!(reauth_done["result"]["signedIn"], true, "{reauth_done}");

    let after_out = tool(&engine, "mcp_sign_out", json!({"server": "sentry"}))
        .await
        .unwrap();
    assert_eq!(after_out["servers"][1]["state"], "needs-auth");
    assert_eq!(after_out["servers"][1]["hasStoredAuth"], false);
    assert_eq!(after_out["servers"][1]["tools"], json!([]));

    let started = tool(&engine, "mcp_sign_in", json!({"server": "sentry"}))
        .await
        .unwrap();
    state_until("prompt").await;
    let cleared = tool(
        &engine,
        "cancel_sign_in",
        json!({"target": "mcp", "attempt": started["attempt"]}),
    )
    .await
    .unwrap();
    assert!(cleared["provider"].is_null(), "{cleared}");

    let added_http = tool(
        &engine,
        "add_mcp_server",
        json!({
            "name": "linear",
            "transport": {
                "type": "http",
                "url": "https://mcp.linear.app/mcp"
            }
        }),
    )
    .await
    .unwrap();
    let linear = added_http["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "linear")
        .expect("linear added");
    assert_eq!(linear["state"], "needs-auth");
    assert_eq!(linear["oauth"], true);

    let added_stdio = tool(
        &engine,
        "add_mcp_server",
        json!({
            "name": "tools",
            "transport": {
                "type": "stdio",
                "command": "uvx",
                "args": ["tools-mcp", "--port", "9000"],
                "env": {"API_KEY": "${TOOLS_KEY}"}
            }
        }),
    )
    .await
    .unwrap();
    let tools_server = added_stdio["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "tools")
        .expect("tools added");
    assert_eq!(tools_server["state"], "connected");
    assert_eq!(tools_server["transport"], "uvx tools-mcp --port 9000");

    let dup = tool(
        &engine,
        "add_mcp_server",
        json!({
            "name": "linear",
            "transport": {
                "type": "http",
                "url": "https://example.com/mcp"
            }
        }),
    )
    .await;
    assert!(dup.is_err(), "duplicate server must be rejected");

    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn packages_install_and_remove_and_one_without_resources_is_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let groups = |list: &Value| -> Vec<String> {
        let list = list.as_array().unwrap();
        list.iter()
            .map(|r| r["group"].as_str().unwrap().to_owned())
            .collect()
    };

    let installed = tool(
        &engine,
        "install_package",
        json!({"source": "$ pi install npm:pi-tools"}),
    )
    .await
    .unwrap();
    assert_eq!(groups(&installed), ["npm:pi-tools"]);

    let empty = tool(&engine, "install_package", json!({"source": "owner/empty"}))
        .await
        .unwrap_err();
    assert!(
        empty.to_string().contains("no extensions or skills"),
        "{empty}"
    );
    let broken = tool(
        &engine,
        "install_package",
        json!({"source": "owner/broken"}),
    )
    .await
    .unwrap_err();
    assert_eq!(
        broken.to_string(),
        "Couldn't install git:github.com/owner/broken: git clone git:github.com/owner/broken failed with code 128"
    );
    let listed = tool(&engine, "list_resources", json!({})).await.unwrap();
    assert_eq!(groups(&listed), ["npm:pi-tools"]);

    let removed = tool(&engine, "remove_package", json!({"source": "npm:pi-tools"}))
        .await
        .unwrap();
    assert!(groups(&removed).is_empty());

    engine.shutdown().await.unwrap();
}
