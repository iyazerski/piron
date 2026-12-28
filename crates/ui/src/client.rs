use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

const RETRY_MIN: Duration = Duration::from_millis(250);
const RETRY_MAX: Duration = Duration::from_secs(4);
const START_GRACE: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineState {
    Starting,
    Up,
    Down,
    TimedOut,
}

pub struct EngineStart {
    /// True when the launchd job changed (e.g. after an update), so the client waits for
    /// replacement to finish instead of connecting to the dying old engine.
    pub replacing: bool,
    pub run: Arc<dyn Fn() -> anyhow::Result<()> + Send + Sync>,
}

pub const DOWN: &str = "Not connected to Piron's engine";

/// How the app reaches the engine: its socket, which launchd keeps served.
#[cfg(target_os = "macos")]
pub struct Link(PathBuf);

/// How the app reaches the engine: `piron connect`, which starts the engine if it isn't
/// running.
#[cfg(not(target_os = "macos"))]
pub struct Link {
    program: PathBuf,
    args: &'static [&'static str],
}

impl Link {
    #[cfg(target_os = "macos")]
    pub fn new(state_dir: &Path) -> std::io::Result<Self> {
        Ok(Self(state_dir.join(piron_api::ENGINE_SOCKET)))
    }

    #[cfg(target_os = "linux")]
    pub fn new(_state_dir: &Path) -> std::io::Result<Self> {
        Ok(Self {
            program: std::env::current_exe()?,
            args: &["connect"],
        })
    }

    #[cfg(windows)]
    pub fn new(_state_dir: &Path) -> std::io::Result<Self> {
        Ok(Self {
            program: std::env::current_exe()?,
            args: &["engine"],
        })
    }

    #[cfg(windows)]
    fn command(&self) -> Option<tokio::process::Command> {
        match crate::ENVIRONMENT.get()? {
            crate::prefs::Environment::Windows => {
                piron_process::find_pi()?;
                let mut command =
                    tokio::process::Command::from(rune::process::command(&self.program));
                command
                    .args(self.args)
                    .env("PATH", piron_process::windows::tool_path().ok()?);
                Some(command)
            }
            crate::prefs::Environment::Wsl => {
                let mut command = crate::wsl::command().ok()?;
                command.args([
                    "--cd", "~", "--exec", "sh", "-c",
                    r#"test "$("$HOME/.local/bin/piron" --version 2>/dev/null)" = "$1" && exec "$HOME/.local/bin/piron" connect"#,
                    "sh", crate::VERSION,
                ]);
                Some(command)
            }
        }
    }

    /// A link to no engine, for tests.
    #[cfg(test)]
    pub fn nowhere() -> Self {
        #[cfg(target_os = "macos")]
        return Self(PathBuf::from("/nonexistent/engine.sock"));
        #[cfg(not(target_os = "macos"))]
        Self {
            program: PathBuf::from("/nonexistent/piron"),
            args: &[],
        }
    }

    #[cfg(target_os = "macos")]
    async fn connect(&self) -> Option<Connection> {
        let (read, write) = tokio::net::UnixStream::connect(&self.0)
            .await
            .ok()?
            .into_split();
        Some(Connection {
            read: Box::new(BufReader::new(read)),
            write: Box::new(write),
        })
    }

    #[cfg(not(target_os = "macos"))]
    async fn connect(&self) -> Option<Connection> {
        #[cfg(windows)]
        let mut command = self.command()?;
        #[cfg(target_os = "linux")]
        let mut command = {
            let mut cmd = tokio::process::Command::from(rune::process::command(&self.program));
            cmd.args(self.args);
            cmd
        };
        let mut bridge = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let mut read = BufReader::new(bridge.stdout.take()?);
        let write = bridge.stdin.take()?;
        // `connect` sends an empty line once the engine answers.
        let mut ready = String::new();
        match read.read_line(&mut ready).await {
            Ok(1..) if ready.trim().is_empty() => Some(Connection {
                read: Box::new(read),
                write: Box::new(write),
                _bridge: bridge,
            }),
            _ => None,
        }
    }
}

struct Connection {
    read: Box<dyn AsyncBufRead + Send + Unpin>,
    write: Box<dyn AsyncWrite + Send + Unpin>,
    /// Killed when the connection drops.
    #[cfg(not(target_os = "macos"))]
    _bridge: tokio::process::Child,
}

pub type Sink = Arc<dyn Fn(Value) + Send + Sync>;

enum Request {
    Call {
        tool: String,
        args: Value,
        reply: oneshot::Sender<Result<Value, String>>,
    },
    Subscribe(u64, Followed),
    Unsubscribe(u64),
    Kickstart,
}

#[derive(Clone)]
pub struct Client {
    requests: mpsc::UnboundedSender<Request>,
    next: Arc<AtomicU64>,
    state: watch::Receiver<EngineState>,
}

impl Client {
    pub fn start(link: Link, start_engine: Option<EngineStart>, expect_start: bool) -> Self {
        let (requests, queue) = mpsc::unbounded_channel();
        let initial = if start_engine.is_some() || expect_start {
            EngineState::Starting
        } else {
            EngineState::Down
        };
        let (state, watching) = watch::channel(initial);
        tokio::spawn(run(
            link,
            queue,
            state,
            start_engine,
            initial == EngineState::Starting,
        ));
        Self {
            requests,
            next: Arc::new(AtomicU64::new(1)),
            state: watching,
        }
    }

    pub fn state(&self) -> watch::Receiver<EngineState> {
        self.state.clone()
    }

    pub fn kickstart(&self) {
        let _ = self.requests.send(Request::Kickstart);
    }

    pub async fn call(&self, tool: &str, args: Value) -> Result<Value, String> {
        let (reply, answer) = oneshot::channel();
        let request = Request::Call {
            tool: tool.to_owned(),
            args,
            reply,
        };
        self.requests.send(request).map_err(|_| DOWN.to_owned())?;
        // Offline requests and in-flight calls on disconnect lose their reply sender.
        answer.await.unwrap_or_else(|_| Err(DOWN.to_owned()))
    }

    pub fn subscribe(&self, topic: &'static str, args: Value, sink: Sink) -> Subscription {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let subscription = Followed { topic, args, sink };
        let _ = self.requests.send(Request::Subscribe(id, subscription));
        Subscription {
            id,
            requests: self.requests.clone(),
        }
    }
}

pub struct Subscription {
    id: u64,
    requests: mpsc::UnboundedSender<Request>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = self.requests.send(Request::Unsubscribe(self.id));
    }
}

struct Followed {
    topic: &'static str,
    args: Value,
    sink: Sink,
}

fn offline(request: Request, followed: &mut HashMap<u64, Followed>) {
    match request {
        Request::Subscribe(id, subscription) => {
            followed.insert(id, subscription);
        }
        Request::Unsubscribe(id) => {
            followed.remove(&id);
        }
        Request::Call { .. } | Request::Kickstart => {}
    }
}

fn spawn_start(run: &Arc<dyn Fn() -> anyhow::Result<()> + Send + Sync>) -> oneshot::Receiver<bool> {
    let (tx, rx) = oneshot::channel();
    let run = run.clone();
    tokio::task::spawn_blocking(move || {
        let ok = match run() {
            Ok(()) => true,
            Err(e) => {
                eprintln!("piron: {e:#}");
                false
            }
        };
        let _ = tx.send(ok);
    });
    rx
}

async fn run(
    link: Link,
    mut queue: mpsc::UnboundedReceiver<Request>,
    state: watch::Sender<EngineState>,
    start_engine: Option<EngineStart>,
    expect_start: bool,
) {
    let mut followed: HashMap<u64, Followed> = HashMap::new();
    let mut wait = RETRY_MIN;
    let mut starting_until = expect_start.then(|| Instant::now() + START_GRACE);
    let mut start_rx = None;

    if let Some(engine) = &start_engine {
        let mut rx = spawn_start(&engine.run);
        if engine.replacing {
            loop {
                tokio::select! {
                    outcome = &mut rx => {
                        if outcome == Ok(true) {
                            starting_until = Some(Instant::now() + START_GRACE);
                        } else {
                            starting_until = None;
                            state.send_replace(EngineState::Down);
                        }
                        break;
                    }
                    request = queue.recv() => match request {
                        None => return,
                        Some(request) => offline(request, &mut followed),
                    },
                }
            }
        } else {
            start_rx = Some(rx);
        }
    }

    'reconnect: loop {
        // Allow for WSL startup plus the bridge's 15 s stop and 30 s start budgets.
        let connection = tokio::time::timeout(Duration::from_secs(60), link.connect());
        tokio::pin!(connection);
        // A background bridge can hang too. Let Retry replace it immediately.
        let background_bridge = cfg!(not(target_os = "macos")) && starting_until.is_none();
        let result = loop {
            tokio::select! {
                result = &mut connection => break result,
                request = queue.recv(), if background_bridge => match request {
                    None => return,
                    Some(Request::Kickstart) => {
                        starting_until = Some(Instant::now() + START_GRACE);
                        state.send_replace(EngineState::Starting);
                        wait = RETRY_MIN;
                        continue 'reconnect;
                    }
                    Some(request) => offline(request, &mut followed),
                }
            }
        };
        if result.is_err() {
            starting_until = None;
            state.send_replace(EngineState::TimedOut);
        }
        if let Ok(Some(connection)) = result {
            start_rx = None;
            wait = RETRY_MIN;
            state.send_replace(EngineState::Up);
            let open = serve(connection, &mut queue, &mut followed).await;
            if !open {
                return;
            }
            starting_until = None;
            state.send_replace(EngineState::Down);
        }
        if starting_until.is_some_and(|until| Instant::now() >= until) {
            starting_until = None;
            state.send_replace(EngineState::Down);
        }
        let delay = match starting_until {
            Some(until) => RETRY_MIN.min(until.saturating_duration_since(Instant::now())),
            None => wait,
        };
        let sleep = tokio::time::sleep(delay);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                () = &mut sleep => break,
                outcome = async {
                    match start_rx.as_mut() {
                        Some(rx) => rx.await,
                        None => std::future::pending().await,
                    }
                } => {
                    start_rx = None;
                    if outcome == Ok(true) {
                        wait = RETRY_MIN;
                        break;
                    }
                    starting_until = None;
                    state.send_replace(EngineState::Down);
                }
                request = queue.recv() => match request {
                    None => return,
                    Some(Request::Kickstart) => {
                        if start_rx.is_none() {
                            if let Some(engine) = &start_engine {
                                start_rx = Some(spawn_start(&engine.run));
                            }
                            starting_until = Some(Instant::now() + START_GRACE);
                            state.send_replace(EngineState::Starting);
                            wait = RETRY_MIN;
                            break;
                        }
                    }
                    Some(request) => offline(request, &mut followed),
                },
            }
        }
        if starting_until.is_none() {
            wait = (wait * 2).min(RETRY_MAX);
        }
    }
}

async fn serve(
    connection: Connection,
    queue: &mut mpsc::UnboundedReceiver<Request>,
    followed: &mut HashMap<u64, Followed>,
) -> bool {
    let mut write = connection.write;
    let mut lines = connection.read.lines();
    let mut calls: HashMap<String, oneshot::Sender<Result<Value, String>>> = HashMap::new();
    let mut next_call = 0u64;
    let mut out = Vec::new();
    for (id, f) in followed.iter() {
        line(&mut out, &subscribe(*id, f));
    }
    loop {
        if !out.is_empty() {
            if write.write_all(&out).await.is_err() {
                return true;
            }
            if out.capacity() > 64 << 10 {
                out = Vec::new();
            } else {
                out.clear();
            }
        }
        tokio::select! {
            request = queue.recv() => match request {
                None => return false,
                Some(Request::Call { tool, args, reply }) => {
                    next_call += 1;
                    let id = format!("c{next_call}");
                    line(&mut out, &json!({"id": id, "call": tool, "args": args}));
                    calls.insert(id, reply);
                }
                Some(Request::Subscribe(id, subscription)) => {
                    line(&mut out, &subscribe(id, &subscription));
                    followed.insert(id, subscription);
                }
                Some(Request::Unsubscribe(id)) => {
                    if followed.remove(&id).is_some() {
                        line(&mut out, &json!({"id": format!("u{id}"), "unsubscribe": sub_id(id)}));
                    }
                }
                Some(Request::Kickstart) => {}
            },
            read = lines.next_line() => match read {
                Ok(Some(text)) => receive(&text, &mut calls, followed),
                Ok(None) | Err(_) => return true,
            },
        }
    }
}

fn sub_id(id: u64) -> String {
    format!("s{id}")
}

fn subscribe(id: u64, f: &Followed) -> Value {
    json!({"id": sub_id(id), "subscribe": f.topic, "args": f.args})
}

fn line(out: &mut Vec<u8>, record: &Value) {
    serde_json::to_writer(&mut *out, record).expect("JSON values serialize");
    out.push(b'\n');
}

fn receive(
    text: &str,
    calls: &mut HashMap<String, oneshot::Sender<Result<Value, String>>>,
    followed: &mut HashMap<u64, Followed>,
) {
    let Ok(mut record) = serde_json::from_str::<Value>(text) else {
        eprintln!("the engine sent a line that isn't JSON");
        return;
    };
    let of = |key: &str| {
        record[key]
            .as_str()
            .and_then(|id| id.strip_prefix('s'))
            .and_then(|n| n.parse::<u64>().ok())
    };
    if record.get("event").is_some() {
        if let Some(f) = of("subscription").and_then(|id| followed.get(&id)) {
            (f.sink)(record);
        }
        return;
    }
    let reply = record["id"].as_str().and_then(|id| calls.remove(id));
    if let Some(reply) = reply {
        let answer = match record.get_mut("error") {
            Some(error) => Err(error.as_str().unwrap_or("the engine failed").to_owned()),
            None => Ok(record["ok"].take()),
        };
        let _ = reply.send(answer);
    } else if let Some(error) = record.get("error").filter(|e| !e.is_null())
        && let Some(f) = of("id").and_then(|id| followed.remove(&id))
    {
        (f.sink)(json!({"error": error}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn client_transitions_starting_to_down_when_starter_fails() {
        let start = EngineStart {
            replacing: false,
            run: Arc::new(|| anyhow::bail!("launchctl failed")),
        };
        let client = Client::start(Link::nowhere(), Some(start), false);
        let mut state = client.state();
        assert_eq!(*state.borrow(), EngineState::Starting);
        tokio::time::timeout(
            Duration::from_secs(2),
            state.wait_for(|s| *s == EngineState::Down),
        )
        .await
        .expect("client should fall back to Down promptly when start fails")
        .unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn pending_call_fails_when_engine_disconnects() {
        let sock = std::env::temp_dir().join(format!("piron-client-{}.sock", uuid::Uuid::new_v4()));
        let listener = tokio::net::UnixListener::bind(&sock).unwrap();
        let client = Client::start(Link(sock.clone()), None, false);
        let disconnect = async {
            let (stream, _) = listener.accept().await.unwrap();
            std::fs::remove_file(&sock).unwrap();
            let mut requests = BufReader::new(stream).lines();
            requests.next_line().await.unwrap().expect("a pending call");
        };
        let (answer, ()) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(client.call("list_chats", json!({})), disconnect)
        })
        .await
        .unwrap();
        assert_eq!(answer, Err(DOWN.to_owned()));
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn client_waits_for_replacing_engine_before_connecting() {
        use std::sync::{Mutex, mpsc};

        let sock = std::env::temp_dir().join(format!("piron-client-{}.sock", uuid::Uuid::new_v4()));
        let _listener = tokio::net::UnixListener::bind(&sock).unwrap();
        let (replace, wait) = mpsc::channel();
        let wait = Mutex::new(wait);
        let start = EngineStart {
            replacing: true,
            run: Arc::new(move || {
                wait.lock().unwrap().recv()?;
                Ok(())
            }),
        };
        let client = Client::start(Link(sock.clone()), Some(start), false);
        let mut state = client.state();
        // The old engine is still listening, but calls must fail without waiting for it.
        let answer =
            tokio::time::timeout(Duration::from_secs(2), client.call("list_chats", json!({})))
                .await
                .unwrap();
        assert_eq!(answer, Err(DOWN.to_owned()));
        assert_eq!(*state.borrow(), EngineState::Starting);

        replace.send(()).unwrap();
        tokio::time::timeout(
            Duration::from_secs(2),
            state.wait_for(|s| *s == EngineState::Up),
        )
        .await
        .expect("client should connect once replacement finishes")
        .unwrap();
        std::fs::remove_file(&sock).unwrap();
    }
}
