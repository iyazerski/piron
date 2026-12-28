use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use futures_util::{SinkExt, StreamExt};
use piron_relay_proto::{
    CONNECT_PATH, Down, PAIR_PATH, PING_EVERY, PROTOCOL, PairStart, Paired, Up,
};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, StatusCode, header};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Bytes, Message};

use crate::link::{Link, LinkStatus, Phone};
#[cfg(target_os = "macos")]
use crate::network;
use crate::phones::{self, Phones};
use crate::{Handler, seal::Purpose};

/// The relay answers every ping, so this is two missed pongs.
const SILENCE_LIMIT: Duration = Duration::from_secs(30);
/// Cap WebSocket writes so a half-open link can't stall past the silence deadline.
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);
/// After a network change, such as a VPN coming up, the old link is often
/// open but dead, so it gets a quick ping that must be answered.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// A network that accepts the connection but never answers must not block reconnecting.
const DIAL_TIMEOUT: Duration = Duration::from_secs(30);
const MIN_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// Back off across short-lived connections too, such as protocol refusals after hello.
const STABLE_AFTER: Duration = Duration::from_secs(60);
const MAX_CALLS: usize = 16;
const MAX_QUEUED_CALLS: usize = 64;
const MAX_WATCHES: usize = 32;
const FRAME_QUEUE: usize = 16;
const FORGET_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_MESSAGE: usize = 24 << 20;

/// Reconnect until the relay rejects the token; retrying a rejected token cannot help.
pub async fn run(
    handler: impl Handler,
    version: &'static str,
    link: Link,
    phones: Arc<Phones>,
    phone: watch::Sender<Phone>,
) {
    let report = |status, error: Option<String>| {
        phone.send_replace(Phone {
            relay: link.relay.clone(),
            status,
            error,
        });
    };
    let url = match socket_url(&link.relay, CONNECT_PATH) {
        Ok(url) => url,
        Err(e) => {
            eprintln!("relay: {e:#}");
            report(LinkStatus::Connecting, Some(e.root_cause().to_string()));
            return;
        }
    };
    let slots = Arc::new(Semaphore::new(MAX_CALLS));
    let mut backoff = MIN_BACKOFF;
    loop {
        let mut connected = None;
        let result = async {
            let socket = dial(&url, Some(&link.token)).await?;
            eprintln!("relay: connected to {url}");
            report(LinkStatus::Connected, None);
            connected = Some(Instant::now());
            serve(socket, &handler, version, &phones, &slots).await
        }
        .await;
        if connected.is_some_and(|at| at.elapsed() >= STABLE_AFTER) {
            backoff = MIN_BACKOFF;
        }
        match result {
            Ok(()) => {
                eprintln!("relay: the relay closed the link; reconnecting");
                report(LinkStatus::Connecting, None);
            }
            Err(e) if is_rejected(&e) => {
                eprintln!("relay: the relay rejected this computer's token; link a phone again");
                report(LinkStatus::Rejected, None);
                return;
            }
            Err(e) => {
                eprintln!("relay: {e:#}");
                report(LinkStatus::Connecting, Some(e.root_cause().to_string()));
            }
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

/// Put the pairing code and secret in the fragment so neither reaches the relay or its logs.
fn pair_url(relay: &str, code: &str, secret: &str) -> Result<String> {
    let mut url = url::Url::parse(relay)?;
    url.path_segments_mut()
        .map_err(|_| anyhow!("invalid relay URL"))?
        .pop_if_empty()
        .push("");
    url.set_fragment(Some(&format!("/pair/{code}/{secret}")));
    Ok(url.into())
}

pub async fn pair(
    relay: &str,
    token: Option<&str>,
    secret: &str,
    mut shown: impl FnMut(String, u64),
) -> Result<Option<String>> {
    let mut socket = dial(&socket_url(relay, PAIR_PATH)?, token).await?;
    let start = PairStart {
        protocol: PROTOCOL,
        name: computer_name(),
    };
    socket
        .send(Message::Text(serde_json::to_string(&start)?.into()))
        .await?;
    while let Some(message) = socket.next().await {
        match message? {
            Message::Text(body) => match serde_json::from_str(&body)? {
                Paired::Code { code, expires_in } => {
                    shown(pair_url(relay, &code, secret)?, expires_in);
                }
                Paired::Linked { token } => return Ok(token),
            },
            Message::Close(Some(frame)) if !frame.reason.is_empty() => bail!("{}", frame.reason),
            Message::Close(_) => break,
            _ => {}
        }
    }
    bail!("the relay closed the link before a phone linked")
}

pub async fn forget(link: &Link, version: &str) -> Result<()> {
    let url = socket_url(&link.relay, CONNECT_PATH)?;
    let confirmed = async {
        let mut socket = dial(&url, Some(&link.token)).await?;
        socket.send(encode(&hello(version))?).await?;
        socket.send(encode(&Up::Forget)?).await?;
        // The relay closes once it has forgotten the computer.
        while let Some(message) = socket.next().await {
            if message?.is_close() {
                break;
            }
        }
        anyhow::Ok(())
    };
    tokio::time::timeout(FORGET_TIMEOUT, confirmed)
        .await
        .context("the relay didn't answer")?
}

fn computer_name() -> String {
    #[cfg(target_os = "macos")]
    let name = std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok());
    // WSL names itself after the Windows computer.
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(target_os = "linux")]
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    let name: String = name
        .as_deref()
        .map(str::trim)
        .unwrap_or_default()
        .chars()
        .take(60)
        .collect();
    if name.is_empty() {
        if cfg!(target_os = "macos") {
            "Mac"
        } else {
            "Computer"
        }
        .to_owned()
    } else {
        name
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn send_frame(
    sink: &mut futures_util::stream::SplitSink<Socket, Message>,
    message: Message,
    deadline: Instant,
) -> Result<()> {
    let wait = WRITE_TIMEOUT.min(deadline.saturating_duration_since(Instant::now()));
    tokio::time::timeout(wait, sink.send(message))
        .await
        .context("writing to the relay timed out")?
        .context("writing to the relay")
}

async fn send_up(
    sink: &mut futures_util::stream::SplitSink<Socket, Message>,
    up: &Up,
    deadline: Instant,
) -> Result<()> {
    send_frame(sink, encode(up)?, deadline).await
}

async fn serve(
    socket: Socket,
    handler: &impl Handler,
    version: &str,
    phones: &Arc<Phones>,
    slots: &Arc<Semaphore>,
) -> Result<()> {
    let mut alerts = handler.alerts();
    let (mut sink, mut stream) = socket.split();
    let mut deadline = Instant::now() + SILENCE_LIMIT;
    send_up(&mut sink, &hello(version), deadline).await?;
    #[cfg(target_os = "macos")]
    let network = network::changes();
    #[cfg(not(target_os = "macos"))]
    let network = futures_util::stream::pending::<()>();
    tokio::pin!(network);
    let mut calls: JoinSet<Option<Up>> = JoinSet::new();
    let mut watches: JoinSet<()> = JoinSet::new();
    let mut watching: HashMap<u64, AbortHandle> = HashMap::new();
    let (frames_tx, mut frames) = mpsc::channel::<Up>(FRAME_QUEUE);
    let mut ping = tokio::time::interval(PING_EVERY);
    loop {
        tokio::select! {
            () = tokio::time::sleep_until(deadline) => bail!("the relay stopped answering"),
            frame = stream.next() => {
                deadline = Instant::now() + SILENCE_LIMIT;
                match frame {
                    Some(Ok(Message::Text(body))) => match serde_json::from_str::<Down>(&body) {
                        Ok(Down::Call { id, .. }) if calls.len() >= MAX_QUEUED_CALLS => {
                            let busy = Up::Reply { id, result: Err(piron_relay_proto::CallError::Busy.wire().into()) };
                            send_up(&mut sink, &busy, deadline).await?;
                        }
                        Ok(Down::Call { id, sealed }) => {
                            let reply = match phones.open(sealed, Purpose::Call).await {
                                Ok((phone, call)) => {
                                    let reply = phones::answer(handler.clone(), slots.clone(), phone, call);
                                    calls.spawn(async move { Some(Up::Reply { id, result: reply.await }) });
                                    continue;
                                }
                                Err(e) => Up::Reply { id, result: Err(format!("{e:#}")) },
                            };
                            send_up(&mut sink, &reply, deadline).await?;
                        }
                        Ok(Down::Watch { id, sealed }) => {
                            while watches.try_join_next().is_some() {}
                            watching.retain(|_, handle| !handle.is_finished());
                            let opened = if watching.len() >= MAX_WATCHES {
                                Err(anyhow!("this computer follows too many chats; close some"))
                            } else {
                                phones.open(sealed, Purpose::Watch).await
                            };
                            let (phone, request) = match opened {
                                Ok(opened) => opened,
                                Err(e) => {
                                    let refused = Up::Frame { id, frame: Err(format!("{e:#}")) };
                                    send_up(&mut sink, &refused, deadline).await?;
                                    continue;
                                }
                            };
                            let follow = phones::watch(handler.clone(), id, phone, request, frames_tx.clone());
                            let handle = watches.spawn(follow);
                            if let Some(old) = watching.insert(id, handle) {
                                old.abort();
                            }
                        }
                        Ok(Down::Unwatch { id }) => {
                            if let Some(handle) = watching.remove(&id) {
                                handle.abort();
                            }
                        }
                        Err(e) => eprintln!("relay: skipped a bad message: {e}"),
                    },
                    Some(Ok(Message::Close(_))) | None => return Ok(()),
                    Some(Ok(_)) => {}
                    Some(Err(e)) => return Err(e.into()),
                }
            }
            alert = alerts.recv() => match alert {
                Ok(alert) => _ = calls.spawn(phones::tell(handler.clone(), phones.clone(), alert)),
                Err(RecvError::Lagged(missed)) => eprintln!("relay: skipped {missed} notifications"),
                Err(RecvError::Closed) => bail!("the engine stopped"),
            },
            Some(()) = network.next() => {
                deadline = deadline.min(Instant::now() + PROBE_TIMEOUT);
                send_frame(&mut sink, Message::Ping(Bytes::new()), deadline).await?;
            }
            Some(joined) = calls.join_next() => match joined {
                Ok(Some(up)) => send_up(&mut sink, &up, deadline).await?,
                Ok(None) => {}
                Err(e) => eprintln!("relay: call task failed: {e}"),
            },
            Some(frame) = frames.recv() => send_up(&mut sink, &frame, deadline).await?,
            _ = ping.tick() => send_frame(&mut sink, Message::Ping(Bytes::new()), deadline).await?,
        }
    }
}

async fn dial(url: &str, token: Option<&str>) -> Result<Socket> {
    let mut request = url.into_client_request()?;
    if let Some(token) = token {
        let bearer = HeaderValue::from_str(&format!("Bearer {token}")).context("a bad token")?;
        request.headers_mut().insert(header::AUTHORIZATION, bearer);
    }
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    let connect = tokio_tungstenite::connect_async_with_config(request, Some(config), false);
    let (socket, _) = tokio::time::timeout(DIAL_TIMEOUT, connect)
        .await
        .context("connecting to the relay timed out")??;
    Ok(socket)
}

fn hello(version: &str) -> Up {
    Up::Hello {
        protocol: PROTOCOL,
        version: version.into(),
    }
}

pub fn socket_url(relay: &str, path: &str) -> Result<String> {
    use url::Host;
    let mut url = url::Url::parse(relay)?;
    if url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("expected a relay address without credentials, query or fragment");
    }
    // Permit plaintext tokens only on loopback.
    let loopback = match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    let scheme = match url.scheme() {
        "https" => "wss",
        "http" if loopback => "ws",
        _ => bail!("the relay address must start with https:// (got {relay})"),
    };
    url.set_scheme(scheme)
        .expect("switching between special URL schemes");
    url.path_segments_mut()
        .expect("HTTP URL")
        .pop_if_empty()
        .push(path.trim_start_matches('/'));
    Ok(url.into())
}

pub fn is_rejected(error: &anyhow::Error) -> bool {
    use tokio_tungstenite::tungstenite::Error;
    matches!(
        error.downcast_ref::<Error>(),
        Some(Error::Http(response)) if response.status() == StatusCode::UNAUTHORIZED
    )
}

fn encode(up: &Up) -> Result<Message> {
    Ok(Message::Text(serde_json::to_string(up)?.into()))
}
