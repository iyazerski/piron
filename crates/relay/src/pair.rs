use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Result, anyhow};
use axum::extract::ws::{Message, WebSocket};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use futures_util::StreamExt;
use piron_relay_proto::{PROTOCOL, PairStart, Paired};
use ring::rand::{SecureRandom, SystemRandom};
use tokio::sync::oneshot;
use tokio::time::Instant;
use uuid::Uuid;

use crate::hub::close;
use crate::store::Machine;

pub const CODE_TTL: Duration = Duration::from_secs(600);
const MAX_CODES: usize = 32;
const START_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);
const PING_EVERY: Duration = Duration::from_secs(25);
const MAX_NAME: usize = 60;

struct Waiting {
    name: String,
    machine: Option<Machine>,
    at: Instant,
    /// Hands the Mac its new token, or `None` if it has one.
    linked: oneshot::Sender<Option<String>>,
}

pub struct Code {
    pub name: String,
    pub known: bool,
    pub owner: Option<Uuid>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ClaimError {
    NotFound,
    WrongOwner,
}

pub struct Claim {
    pub name: String,
    pub machine: Option<Machine>,
    linked: oneshot::Sender<Option<String>>,
}

impl Claim {
    pub fn finish(self, token: Option<String>) -> bool {
        self.linked.send(token).is_ok()
    }
}

pub struct Pairings {
    codes: Mutex<HashMap<String, Waiting>>,
    rng: SystemRandom,
}

impl Default for Pairings {
    fn default() -> Self {
        Self {
            codes: Mutex::default(),
            rng: SystemRandom::new(),
        }
    }
}

impl Pairings {
    pub fn code(&self, code: &str) -> Option<Code> {
        let codes = self.lock();
        let waiting = codes.get(code).filter(|w| live(w))?;
        Some(Code {
            name: waiting.name.clone(),
            known: waiting.machine.is_some(),
            owner: waiting.machine.as_ref().map(|m| m.user),
        })
    }

    pub fn claim_for(&self, code: &str, user: Uuid) -> Result<Claim, ClaimError> {
        let mut codes = self.lock();
        match codes.get(code) {
            Some(waiting) if !live(waiting) => {
                codes.remove(code);
                return Err(ClaimError::NotFound);
            }
            Some(waiting) if waiting.machine.as_ref().is_some_and(|m| m.user != user) => {
                return Err(ClaimError::WrongOwner);
            }
            None => return Err(ClaimError::NotFound),
            Some(_) => {}
        }
        let waiting = codes.remove(code).expect("checked above");
        Ok(Claim {
            name: waiting.name,
            machine: waiting.machine,
            linked: waiting.linked,
        })
    }

    pub async fn serve(&self, mut socket: WebSocket, machine: Option<Machine>) {
        if let Err(e) = self.serve_inner(&mut socket, machine).await {
            eprintln!("pairing: {e:#}");
            let _ = socket.send(close(&e.to_string())).await;
        }
    }

    async fn serve_inner(&self, socket: &mut WebSocket, machine: Option<Machine>) -> Result<()> {
        let start = tokio::time::timeout(START_TIMEOUT, socket.next()).await;
        let Ok(Some(Ok(Message::Text(body)))) = start else {
            return Err(anyhow!("the Mac didn't say who it is"));
        };
        let start: PairStart = serde_json::from_str(&body)?;
        if start.protocol != PROTOCOL {
            return Err(anyhow!(
                "this Mac speaks another relay protocol; update Piron or the relay"
            ));
        }
        let name = start.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(anyhow!("a Mac's name must be 1 to {MAX_NAME} characters"));
        }
        let (code, linked) = self.start(name, machine)?;
        let sent = Paired::Code {
            code: code.clone(),
            expires_in: CODE_TTL.as_secs(),
        };
        let result = async {
            send_frame(socket, text(&sent)?).await?;
            let deadline = Instant::now() + CODE_TTL;
            let mut ping = tokio::time::interval(PING_EVERY);
            let mut linked = std::pin::pin!(linked);
            loop {
                tokio::select! {
                    token = &mut linked => match token {
                        Ok(token) => {
                            send_frame(socket, text(&Paired::Linked { token })?).await?;
                            let _ = send_frame(socket, Message::Close(None)).await;
                            return Ok(());
                        }
                        Err(_) => return Err(anyhow!("the link didn't finish; try again")),
                    },
                    () = tokio::time::sleep_until(deadline) => return Err(anyhow!("the code expired")),
                    _ = ping.tick() => send_frame(socket, Message::Ping(Default::default())).await?,
                    frame = socket.next() => match frame {
                        Some(Ok(Message::Close(_)) | Err(_)) | None => return Ok(()),
                        Some(Ok(_)) => {}
                    },
                }
            }
        }
        .await;
        self.lock().remove(&code);
        result
    }

    fn start(
        &self,
        name: &str,
        machine: Option<Machine>,
    ) -> Result<(String, oneshot::Receiver<Option<String>>)> {
        let mut bytes = [0u8; 16];
        self.rng
            .fill(&mut bytes)
            .map_err(|_| anyhow!("making a code"))?;
        let code = B64.encode(bytes);
        let (linked, wait) = oneshot::channel();
        let mut codes = self.lock();
        codes.retain(|_, w| live(w));
        while codes.len() >= MAX_CODES {
            let Some(oldest) = codes
                .iter()
                .min_by_key(|(_, w)| w.at)
                .map(|(code, _)| code.clone())
            else {
                break;
            };
            codes.remove(&oldest);
        }
        let waiting = Waiting {
            name: name.to_owned(),
            machine,
            at: Instant::now(),
            linked,
        };
        codes.insert(code.clone(), waiting);
        Ok((code, wait))
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Waiting>> {
        self.codes
            .lock()
            .expect("the pairing codes lock is poisoned")
    }
}

fn live(waiting: &Waiting) -> bool {
    waiting.at.elapsed() < CODE_TTL && !waiting.linked.is_closed()
}

async fn send_frame(socket: &mut WebSocket, message: Message) -> Result<()> {
    tokio::time::timeout(WRITE_TIMEOUT, socket.send(message))
        .await
        .map_err(|_| anyhow!("writing to the Mac timed out"))??;
    Ok(())
}

fn text(paired: &Paired) -> Result<Message> {
    Ok(Message::Text(serde_json::to_string(paired)?.into()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::extract::WebSocketUpgrade;
    use futures_util::SinkExt;
    use tokio_tungstenite::tungstenite::Message as Frame;

    use super::*;

    type MacSocket = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    async fn start(pairings: &Arc<Pairings>, name: &str, machine: Option<Machine>) -> MacSocket {
        let serve = pairings.clone();
        let app = axum::Router::new().route(
            "/pair",
            axum::routing::get(move |ws: WebSocketUpgrade| {
                let pairings = serve.clone();
                let machine = machine.clone();
                async move {
                    ws.on_upgrade(
                        move |socket| async move { pairings.serve(socket, machine).await },
                    )
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/pair"))
            .await
            .unwrap();
        let start = PairStart {
            protocol: PROTOCOL,
            name: name.into(),
        };
        socket
            .send(Frame::text(serde_json::to_string(&start).unwrap()))
            .await
            .unwrap();
        socket
    }

    async fn next(socket: &mut MacSocket) -> Option<Paired> {
        loop {
            match socket.next().await? {
                Ok(Frame::Text(body)) => return Some(serde_json::from_str(&body).unwrap()),
                Ok(Frame::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    #[tokio::test]
    async fn a_code_links_its_mac_once() {
        let pairings = Arc::new(Pairings::default());
        let mut mac = start(&pairings, "Work Mac", None).await;
        let Some(Paired::Code { code, expires_in }) = next(&mut mac).await else {
            panic!("no code");
        };
        assert_eq!(expires_in, CODE_TTL.as_secs());
        let shown = pairings.code(&code).unwrap();
        assert_eq!((shown.name.as_str(), shown.known), ("Work Mac", false));
        assert!(pairings.code("guess").is_none());

        let user = Uuid::new_v4();
        let claim = pairings.claim_for(&code, user).unwrap();
        assert_eq!(
            pairings.claim_for(&code, user).err(),
            Some(ClaimError::NotFound),
            "single-use"
        );
        assert!(claim.finish(Some("t0ken".into())));
        let linked = Paired::Linked {
            token: Some("t0ken".into()),
        };
        assert_eq!(next(&mut mac).await, Some(linked));
        assert_eq!(next(&mut mac).await, None);
    }

    #[tokio::test]
    async fn a_mac_that_stops_waiting_takes_its_code_away() {
        let pairings = Arc::new(Pairings::default());
        let mut mac = start(&pairings, "Work Mac", None).await;
        let Some(Paired::Code { code, .. }) = next(&mut mac).await else {
            panic!("no code");
        };
        mac.close(None).await.unwrap();
        for _ in 0..100 {
            if pairings.code(&code).is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the code still works");
    }

    #[tokio::test]
    async fn a_known_mac_refuses_another_user_without_spending_the_code() {
        let pairings = Arc::new(Pairings::default());
        let owner = Uuid::new_v4();
        let other = Uuid::new_v4();
        let machine = Machine {
            id: "m1".into(),
            name: "Owner Mac".into(),
            user: owner,
        };
        let mut mac = start(&pairings, "Owner Mac", Some(machine)).await;
        let Some(Paired::Code { code, .. }) = next(&mut mac).await else {
            panic!("no code");
        };
        assert_eq!(
            pairings.claim_for(&code, other).err(),
            Some(ClaimError::WrongOwner)
        );
        let claim = pairings.claim_for(&code, owner).unwrap();
        assert!(claim.finish(None));
    }
}
