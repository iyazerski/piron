use std::time::Duration;

use piron_engine::engine::Engine;
use piron_pi::sign_in::Target;
use serde_json::{Value, json};

use super::{engine, tool};

async fn sign_in_until(engine: &Engine, field: &str) -> Value {
    let mut changes = engine.sign_in(Target::Accounts).subscribe();
    let wait = async {
        loop {
            let state = tool(engine, "sign_in_state", json!({})).await.unwrap();
            if !state[field].is_null() {
                return state;
            }
            changes.changed().await.unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap_or_else(|_| panic!("sign-in never returned {field}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_relays_pis_steps_and_the_users_answer() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let answer =
        |state: &Value, value: &str| json!({"prompt": state["prompt"]["id"], "value": value});

    let args = json!({"provider": "openai", "apiKey": true});
    tool(&engine, "sign_in", args.clone()).await.unwrap();
    let asking = sign_in_until(&engine, "prompt").await;
    assert_eq!(asking["prompt"]["kind"], "secret");
    tool(
        &engine,
        "answer_sign_in",
        answer(&asking, "offline-test-key"),
    )
    .await
    .unwrap();
    let done = sign_in_until(&engine, "result").await;
    assert_eq!(done["result"]["signedIn"], true, "{done}");
    let source = |accounts: Value| {
        accounts
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["provider"] == "openai")
            .unwrap()["source"]
            .clone()
    };
    let accounts = tool(&engine, "list_accounts", json!({})).await.unwrap();
    assert_eq!(source(accounts), "stored");
    let after = tool(&engine, "sign_out", json!({"provider": "openai"}))
        .await
        .unwrap();
    assert!(source(after).is_null());

    let revisions = engine.sign_in(Target::Accounts).subscribe();
    let old = tool(&engine, "sign_in", args.clone()).await.unwrap();
    let new = tool(&engine, "sign_in", args).await.unwrap();
    let asking = sign_in_until(&engine, "prompt").await;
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
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_servers_can_be_added_and_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let spec =
        json!({"name":"local","transport":{"type":"stdio","command":"false","args":[],"env":{}}});
    let listed = tool(&engine, "add_mcp_server", spec.clone()).await.unwrap();
    assert_eq!(listed["servers"][0]["name"], "local");
    assert_eq!(listed["servers"][0]["enabled"], true);
    assert!(tool(&engine, "add_mcp_server", spec).await.is_err());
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
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn packages_install_and_remove_and_one_without_resources_is_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Duration::from_secs(60)).await;
    let package = dir.path().join("local-package");
    let skill = package.join("skills/review");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: review\ndescription: Review changes\n---\nReview the diff.",
    )
    .unwrap();
    let groups = |list: &Value| -> Vec<String> {
        list.as_array()
            .unwrap()
            .iter()
            .filter(|r| r["package"] == true)
            .map(|r| r["group"].as_str().unwrap().to_owned())
            .collect()
    };
    let installed = tool(&engine, "install_package", json!({"source": package}))
        .await
        .unwrap();
    let packages = groups(&installed);
    assert_eq!(packages.len(), 1, "{installed}");
    let empty = dir.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    std::fs::write(
        empty.join("package.json"),
        r#"{"name":"empty","pi":{"skills":["./skills"]}}"#,
    )
    .unwrap();
    let error = tool(&engine, "install_package", json!({"source":empty}))
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("no extensions or skills"),
        "{error:#}"
    );
    assert_eq!(piron_pi::packages::configured(dir.path()), packages);
    let removed = tool(&engine, "remove_package", json!({"source": packages[0]}))
        .await
        .unwrap();
    assert!(groups(&removed).is_empty());
    engine.shutdown().await.unwrap();
}
