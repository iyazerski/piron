mod auth;
mod hub;
mod pair;
mod push;
mod store;

use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::extract::{DefaultBodyLimit, Extension, Path, Query, Request, State, WebSocketUpgrade};
use axum::http::{Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use axum_extra::TypedHeader;
use axum_extra::extract::cookie::CookieJar;
use axum_extra::headers::Authorization;
use axum_extra::headers::authorization::Bearer;
use clap::Parser;
use piron_relay_proto::{CONNECT_PATH, PAIR_PATH, Sealed};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;
use uuid::Uuid;
use webauthn_rs::prelude::{PublicKeyCredential, RegisterPublicKeyCredential};

use auth::Auth;
use hub::Hub;
use pair::{ClaimError, Code, Pairings};
use push::{Payload, Push, Subscription};
use store::{Machine, Store};

/// Allow photos plus base64 and sealing overhead; the engine accepts 24 MiB frames.
const MAX_CALL: usize = 20 << 20;
const MAX_WS_MESSAGE: usize = 24 << 20;
const MAX_PAIR_MESSAGE: usize = 64 << 10;

const ASSETS: &[(&str, &str, &[u8])] = &[
    (
        "/",
        "text/html; charset=utf-8",
        include_bytes!("../assets/index.html"),
    ),
    (
        "/app.css",
        "text/css; charset=utf-8",
        include_bytes!("../assets/app.css"),
    ),
    (
        "/app.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../assets/app.js"),
    ),
    (
        "/hljs.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../assets/hljs.js"),
    ),
    (
        "/file-icons.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../assets/file-icons.js"),
    ),
    (
        "/provider-marks.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../assets/provider-marks.js"),
    ),
    (
        "/seal.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../assets/seal.js"),
    ),
    (
        "/sw.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../assets/sw.js"),
    ),
    (
        "/manifest.webmanifest",
        "application/manifest+json",
        include_bytes!("../assets/manifest.webmanifest"),
    ),
    (
        "/icon.svg",
        "image/svg+xml",
        include_bytes!("../assets/icon.svg"),
    ),
    (
        "/icon-192.png",
        "image/png",
        include_bytes!("../assets/icon-192.png"),
    ),
    (
        "/icon-512.png",
        "image/png",
        include_bytes!("../assets/icon-512.png"),
    ),
    (
        "/icon-maskable.png",
        "image/png",
        include_bytes!("../assets/icon-maskable.png"),
    ),
    (
        "/badge.png",
        "image/png",
        include_bytes!("../assets/badge.png"),
    ),
];

#[derive(Parser)]
#[command(version, about)]
struct Opts {
    /// The address people open, like <https://piron.example.com> (passkeys
    /// are bound to its host)
    #[arg(long, env = "PUBLIC_URL")]
    public_url: Url,
    /// Where to listen
    #[arg(long, env = "BIND_ADDR", default_value = "0.0.0.0:8080")]
    bind: SocketAddr,
    /// Where the passkeys, Macs, and push key are kept
    #[arg(long, env = "DATA_DIR", default_value = "data")]
    data_dir: PathBuf,
}

#[derive(Clone)]
struct App {
    store: Arc<Store>,
    auth: Arc<Auth>,
    hub: Arc<Hub>,
    pairings: Arc<Pairings>,
    push: Arc<Push>,
    origin: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    let opts = Opts::parse();
    let store = Arc::new(Store::open(&opts.data_dir)?);
    let app = App {
        auth: Arc::new(Auth::new(&opts.public_url)?),
        push: Arc::new(Push::open(&opts.data_dir)?),
        hub: Arc::default(),
        pairings: Arc::default(),
        origin: opts.public_url.origin().ascii_serialization(),
        store,
    };
    if !app.store.has_any_passkey() {
        eprintln!("no passkeys yet: link a phone from Piron Settings to get started");
    }
    let mut router = Router::new();
    for &(path, mime, bytes) in ASSETS {
        router = router.route(
            path,
            get(move || async move {
                (
                    [
                        (header::CONTENT_TYPE, mime),
                        (header::CACHE_CONTROL, "no-cache"),
                    ],
                    bytes,
                )
            }),
        );
    }
    let signed_in = Router::new()
        .route("/api/machines", post(machines))
        .route("/api/machines/remove", post(remove_machine))
        .route(
            "/api/call/{machine}",
            post(call_tool).layer(DefaultBodyLimit::max(MAX_CALL)),
        )
        .route("/api/watch/{machine}", get(watch_chat))
        .route("/push/key", post(push_key))
        .route("/push/subscribe", post(push_subscribe))
        .route("/push/unsubscribe", post(push_unsubscribe))
        .route("/push/test", post(push_test))
        .route("/api/pair/claim", post(claim_pairing))
        .route_layer(middleware::from_fn_with_state(app.clone(), require_session));
    let router = router
        .merge(signed_in)
        .route("/healthz", get(|| async { "ok" }))
        .route("/auth/status", post(auth_status))
        .route("/auth/register/start", post(register_start))
        .route("/auth/register/finish", post(register_finish))
        .route("/auth/login/start", post(login_start))
        .route("/auth/login/finish", post(login_finish))
        .route("/auth/logout", post(logout))
        .route("/auth/pair", post(pairing))
        .route(CONNECT_PATH, get(connect))
        .route(PAIR_PATH, get(pair))
        .layer(middleware::from_fn_with_state(app.clone(), check_origin))
        .with_state(app);
    let listener = tokio::net::TcpListener::bind(opts.bind)
        .await
        .with_context(|| format!("binding {}", opts.bind))?;
    eprintln!("listening on {} for {}", opts.bind, opts.public_url);
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown()?)
        .await?;
    Ok(())
}

/// Handle SIGTERM explicitly: PID 1 ignores its default disposition in the relay container.
fn shutdown() -> Result<impl std::future::Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).context("listening for SIGTERM")?;
    Ok(async move {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
        eprintln!("shutting down");
    })
}

async fn check_origin(State(app): State<App>, request: Request, next: Next) -> Response {
    if request.method() == Method::POST {
        let origin = request
            .headers()
            .get(header::ORIGIN)
            .and_then(|o| o.to_str().ok());
        // Browsers always send Origin on POST; a missing one isn't a browser.
        if origin != Some(app.origin.as_str()) {
            return failure(StatusCode::FORBIDDEN, "wrong origin");
        }
    }
    next.run(request).await
}

#[derive(Clone, Copy)]
struct UserId(Uuid);

async fn require_session(State(app): State<App>, mut request: Request, next: Next) -> Response {
    if let Some(user) = session_user(&app, &CookieJar::from_headers(request.headers())) {
        request.extensions_mut().insert(UserId(user));
        next.run(request).await
    } else {
        failure(StatusCode::UNAUTHORIZED, "sign in first")
    }
}

fn session_user(app: &App, jar: &CookieJar) -> Option<Uuid> {
    auth::session_cookie(jar).and_then(|t| app.store.session_user(t))
}

async fn auth_status(State(app): State<App>, jar: CookieJar) -> Response {
    Json(json!({
        "signedIn": session_user(&app, &jar).is_some(),
        "hasPasskey": app.store.has_any_passkey(),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct RegisterStart {
    pair: Option<String>,
}

async fn register_start(
    State(app): State<App>,
    jar: CookieJar,
    Json(body): Json<RegisterStart>,
) -> Response {
    let current = session_user(&app, &jar);
    let code = body.pair.as_deref().and_then(|c| app.pairings.code(c));
    let target = match (code, current) {
        // An already-linked computer only adds passkeys to its own owner.
        (
            Some(Code {
                owner: Some(owner), ..
            }),
            _,
        ) => owner,
        (_, Some(user)) => user,
        // A new computer with no active session starts a fresh account on this relay.
        (Some(Code { owner: None, .. }), None) => Uuid::new_v4(),
        (None, None) => {
            return failure(
                StatusCode::FORBIDDEN,
                "scan a pairing code from Piron first",
            );
        }
    };
    respond(app.auth.start_register(&app.store, target))
}

#[derive(Deserialize)]
struct PairCode {
    code: String,
}

async fn pairing(State(app): State<App>, jar: CookieJar, Json(body): Json<PairCode>) -> Response {
    let Some(code) = app.pairings.code(&body.code) else {
        return failure(StatusCode::NOT_FOUND, "this code expired");
    };
    let signed_in =
        session_user(&app, &jar).is_some_and(|user| code.owner.is_none_or(|owner| owner == user));
    Json(json!({
        "name": code.name,
        "known": code.known,
        "hasPasskey": app.store.has_any_passkey(),
        "signedIn": signed_in,
    }))
    .into_response()
}

async fn claim_pairing(
    State(app): State<App>,
    Extension(UserId(user)): Extension<UserId>,
    Json(body): Json<PairCode>,
) -> Response {
    let mut claim = match app.pairings.claim_for(&body.code, user) {
        Ok(claim) => claim,
        Err(ClaimError::NotFound) => return failure(StatusCode::NOT_FOUND, "this code expired"),
        Err(ClaimError::WrongOwner) => {
            return failure(
                StatusCode::FORBIDDEN,
                "this computer is linked to another passkey; sign in with that passkey or create a new one for it",
            );
        }
    };
    let (machine, token) = match claim.machine.take() {
        Some(machine) => (machine, None),
        None => match app.store.add_machine(user, &claim.name) {
            Ok((machine, token)) => (machine, Some(token)),
            Err(e) => return failure(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
        },
    };
    let new = token.is_some();
    if !claim.finish(token) {
        if new {
            // The computer left before it got its token, so nothing can use the record.
            drop(app.store.remove_machine(&machine.id));
        }
        return failure(StatusCode::GONE, "the Mac stopped waiting");
    }
    Json(json!({ "machine": machine })).into_response()
}

#[derive(Deserialize)]
struct Finish<T> {
    flow: String,
    credential: T,
}

async fn register_finish(
    State(app): State<App>,
    jar: CookieJar,
    Json(body): Json<Finish<RegisterPublicKeyCredential>>,
) -> Response {
    // The flow itself proves setup was allowed when it started.
    let result = app
        .auth
        .finish_register(&app.store, &body.flow, &body.credential)
        .and_then(|user| app.store.new_session(user));
    signed_in_response(jar, result)
}

async fn login_start(State(app): State<App>, Json(_): Json<Value>) -> Response {
    respond(app.auth.start_login())
}

async fn login_finish(
    State(app): State<App>,
    jar: CookieJar,
    Json(body): Json<Finish<PublicKeyCredential>>,
) -> Response {
    let result = app
        .auth
        .finish_login(&app.store, &body.flow, &body.credential)
        .and_then(|user| app.store.new_session(user));
    signed_in_response(jar, result)
}

fn signed_in_response(jar: CookieJar, session: Result<String>) -> Response {
    match session {
        Ok(token) => (auth::set_cookie(jar, token), Json(json!({ "ok": true }))).into_response(),
        Err(e) => failure(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

async fn logout(State(app): State<App>, jar: CookieJar) -> Response {
    if let Some(token) = auth::session_cookie(&jar)
        && let Err(e) = app.store.end_session(token)
    {
        return failure(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"));
    }
    (auth::clear_cookie(jar), Json(json!({ "ok": true }))).into_response()
}

async fn machines(
    State(app): State<App>,
    Extension(UserId(user)): Extension<UserId>,
    Json(_): Json<Value>,
) -> Response {
    let list: Vec<Value> = app
        .store
        .machines_for(user)
        .into_iter()
        .map(|m| {
            let mut value = json!(m);
            value["status"] = json!(app.hub.status(&m.id));
            value
        })
        .collect();
    Json(json!({ "machines": list })).into_response()
}

#[derive(Deserialize)]
struct MachineId {
    id: String,
}

async fn remove_machine(
    State(app): State<App>,
    Extension(UserId(user)): Extension<UserId>,
    Json(body): Json<MachineId>,
) -> Response {
    match app.store.remove_machine_for(user, &body.id) {
        Ok(true) => {
            app.hub.drop_machine(&body.id);
            done(Ok(()))
        }
        Ok(false) => failure(StatusCode::NOT_FOUND, "unknown machine"),
        Err(e) => done(Err(e)),
    }
}

async fn call_tool(
    State(app): State<App>,
    Extension(UserId(user)): Extension<UserId>,
    Path(machine): Path<String>,
    Json(sealed): Json<Sealed>,
) -> Response {
    if !app.store.machine_owned_by(user, &machine) {
        return failure(StatusCode::NOT_FOUND, "unknown machine");
    }
    match app.hub.call(&machine, sealed).await {
        Ok(sealed) => Json(json!({ "sealed": sealed })).into_response(),
        Err(error) => failure(StatusCode::BAD_REQUEST, error),
    }
}

async fn watch_chat(
    State(app): State<App>,
    Extension(UserId(user)): Extension<UserId>,
    Path(machine): Path<String>,
    Query(sealed): Query<Sealed>,
) -> Response {
    if !app.store.machine_owned_by(user, &machine) {
        return failure(StatusCode::NOT_FOUND, "unknown machine");
    }
    match app.hub.watch(&machine, sealed).await {
        Ok(watch) => {
            let frames = futures_util::stream::unfold(watch, |mut watch| async move {
                let frame = match watch.frames.recv().await? {
                    Ok(sealed) => json!({ "sealed": sealed }),
                    Err(error) => json!({ "error": error }),
                };
                Some((
                    Ok::<_, Infallible>(Event::default().data(frame.to_string())),
                    watch,
                ))
            });
            // Comments keep proxies and phones from closing a quiet stream.
            Sse::new(frames)
                .keep_alive(KeepAlive::default())
                .into_response()
        }
        Err(error) => failure(StatusCode::BAD_REQUEST, error),
    }
}

async fn connect(
    State(app): State<App>,
    bearer: Option<TypedHeader<Authorization<Bearer>>>,
    ws: WebSocketUpgrade,
) -> Response {
    let token = bearer.as_ref().map(|TypedHeader(auth)| auth.token());
    let Some(machine) = token.and_then(|t| app.store.machine_for_token(t)) else {
        return failure(StatusCode::UNAUTHORIZED, "unknown Mac token");
    };
    let (hub, push, store) = (app.hub.clone(), app.push.clone(), app.store.clone());
    ws.max_frame_size(MAX_WS_MESSAGE)
        .max_message_size(MAX_WS_MESSAGE)
        .on_upgrade(move |socket| {
            let known = {
                let store = store.clone();
                move |id: &str| store.has_machine(id)
            };
            let forget = {
                let store = store.clone();
                move |machine: &Machine| {
                    if let Err(e) = store.remove_machine(&machine.id) {
                        eprintln!("{}: forgetting it: {e:#}", machine.name);
                    }
                }
            };
            let notify = move |machine: &Machine, notices: Vec<Sealed>| {
                let several = store.machine_count_for(machine.user) > 1;
                let machine = machine.clone();
                let push = push.clone();
                tokio::spawn(async move {
                    push.broadcast(|sub| payload(&machine, &notices, several, sub))
                        .await
                });
            };
            hub.serve(machine, socket, known, notify, forget)
        })
}

async fn pair(
    State(app): State<App>,
    bearer: Option<TypedHeader<Authorization<Bearer>>>,
    ws: WebSocketUpgrade,
) -> Response {
    let machine = match bearer {
        Some(TypedHeader(auth)) => match app.store.machine_for_token(auth.token()) {
            Some(machine) => Some(machine),
            None => return failure(StatusCode::UNAUTHORIZED, "unknown Mac token"),
        },
        None => None,
    };
    ws.max_frame_size(MAX_PAIR_MESSAGE)
        .max_message_size(MAX_PAIR_MESSAGE)
        .on_upgrade(move |socket| async move { app.pairings.serve(socket, machine).await })
}

fn payload(
    machine: &Machine,
    notices: &[Sealed],
    several: bool,
    sub: &Subscription,
) -> Option<Payload> {
    if sub.user.is_some_and(|u| u != machine.user) {
        return None;
    }
    let notice = notices.iter().find(|n| sub.phones.contains(&n.phone))?;
    Some(Payload::Notice {
        machine: machine.id.clone(),
        mac: several.then(|| machine.name.clone()),
        sealed: notice.clone(),
    })
}

async fn push_key(State(app): State<App>, Json(_): Json<Value>) -> Response {
    Json(json!({ "publicKey": app.push.public_key() })).into_response()
}

async fn push_subscribe(
    State(app): State<App>,
    Extension(UserId(user)): Extension<UserId>,
    Json(sub): Json<Subscription>,
) -> Response {
    done(app.push.subscribe(user, sub).await)
}

#[derive(Deserialize)]
struct Endpoint {
    endpoint: String,
}

async fn push_unsubscribe(
    State(app): State<App>,
    Extension(UserId(user)): Extension<UserId>,
    Json(e): Json<Endpoint>,
) -> Response {
    done(app.push.unsubscribe(user, &e.endpoint).await)
}

async fn push_test(
    State(app): State<App>,
    Extension(UserId(user)): Extension<UserId>,
    Json(e): Json<Endpoint>,
) -> Response {
    let payload = Payload::Test {
        title: "Notifications work".into(),
        body: "You'll hear from your computers when a chat finishes or needs you.".into(),
    };
    done(app.push.send_to(user, &e.endpoint, &payload).await)
}

fn respond<T: serde::Serialize>(result: Result<T>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(e) => failure(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

fn done(result: Result<()>) -> Response {
    respond(result.map(|()| json!({ "ok": true })))
}

fn failure(status: StatusCode, error: impl Into<String>) -> Response {
    (status, Json(json!({ "error": error.into() }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::push::SubscriptionKeys;

    #[test]
    fn push_payload_never_crosses_tenants() {
        let alice = Uuid::new_v4();
        let bob = Uuid::new_v4();
        let machine = Machine {
            id: "m1".into(),
            name: "Alice Mac".into(),
            user: alice,
        };
        let notices = [Sealed {
            phone: "p1".into(),
            data: "sealed".into(),
        }];
        let keys = SubscriptionKeys {
            p256dh: "k".into(),
            auth: "a".into(),
        };
        let bob_sub = Subscription {
            endpoint: "https://push.example/bob".into(),
            keys: keys.clone(),
            phones: vec!["p1".into()],
            user: Some(bob),
        };
        let alice_sub = Subscription {
            endpoint: "https://push.example/alice".into(),
            keys,
            phones: vec!["p1".into()],
            user: Some(alice),
        };
        assert!(payload(&machine, &notices, false, &bob_sub).is_none());
        assert!(payload(&machine, &notices, false, &alice_sub).is_some());
    }
}
