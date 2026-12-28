mod chats;
mod composer;
mod dictation;
mod import;
mod jobs;
mod phone;
mod process;
mod queue;
mod send;
mod sessions;
mod settings;
mod views;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use tokio::sync::{broadcast, oneshot, watch};
use tokio::task::{AbortHandle, JoinHandle};

use crate::index::Index;
use crate::login;
use crate::pull_requests;
use crate::quota;
use crate::runtime::Runtime;
use crate::settings::Settings;
use crate::title::Titler;
use crate::watch::Watcher;
pub(crate) use jobs::Request as JobRequest;
use piron_git::turns::{Snapshot, Turns};
use piron_pi::Pi;
use piron_pi::live::Live;
use piron_pi::models::{Catalog, Sources};
use piron_pi::sign_in::SignIn;
use piron_pi::transcript::Transcripts;
pub use piron_pi::{Composer, Delivery, Reply};
use piron_relay_client::Client;
pub use piron_relay_client::SecretStore;
pub use process::{Dialog, Question};
pub use queue::Queued;
use sessions::follow;
pub use views::{ChatInfo, Status, View};

const WATCH_LATENCY: Duration = Duration::from_millis(100);
const ALERTS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub pi: PathBuf,
    pub sessions_dir: PathBuf,
    pub state_dir: PathBuf,
    pub idle: Duration,
    pub grace: Duration,
    pub home: PathBuf,
    /// `None` outside Piron.app; development engines must not change its login item.
    pub app: Option<PathBuf>,
    pub extensions: PathBuf,
    pub speech: PathBuf,
    pub secrets: SecretStore,
    /// The GitHub CLI, for PR states.
    pub gh: PathBuf,
}

impl Config {
    pub fn agent_dir(&self) -> PathBuf {
        self.sessions_dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.home.join(".pi/agent"))
    }

    pub fn attachments_dir(&self) -> PathBuf {
        self.sessions_dir.with_file_name("attachments")
    }

    pub fn scratch_dir(&self) -> PathBuf {
        self.state_dir.join("scratch")
    }

    pub fn is_project(&self, cwd: &Path) -> bool {
        cwd != self.home && !cwd.starts_with(self.scratch_dir())
    }
}

#[derive(Debug, Clone)]
pub struct Engine(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    config: Config,
    state: Mutex<State>,
    list: watch::Sender<u64>,
    alerts: broadcast::Sender<Alert>,
    jobs: jobs::Jobs,
    transcripts: Arc<Mutex<Transcripts>>,
    watching: AbortHandle,
    titler: Arc<Titler>,
    dictation: dictation::Dictation,
    /// Hold through persistence so concurrent settings writes land in order.
    settings: Mutex<Settings>,
    /// Serialize background index saves so older snapshots never overwrite newer ones.
    index_save: tokio::sync::Mutex<()>,
    turns: Arc<Turns>,
    catalog: Catalog,
    relay: Arc<Client>,
    /// The latest attachment cleanup; each waits for the one before, so they never race.
    cleanup: Mutex<Option<JoinHandle<()>>>,
    /// Each resource change rewrites pi's settings, so they run one at a time.
    resources: tokio::sync::Mutex<()>,
    /// Each MCP toggle rewrites mcp.json, so they run one at a time.
    mcp_servers: tokio::sync::Mutex<()>,
    custom_providers: tokio::sync::Mutex<()>,
    sign_in: SignIn,
    mcp_sign_in: SignIn,
    pull_requests: pull_requests::States,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.watching.abort();
    }
}

#[derive(Debug)]
struct State {
    index: Index,
    runtime: Runtime,
    chats: HashMap<String, Chat>,
    quotas: HashMap<String, Vec<quota::Window>>,
    quota_revision: u64,
    stopping: bool,
}

#[derive(Debug, Default)]
struct Chat {
    /// Held by commands that start or stop the chat's pi, so they don't overlap.
    ops: Arc<tokio::sync::Mutex<()>>,
    draft: Option<Draft>,
    process: Option<Running>,
    /// Stop generation: reject sends that began before the latest Stop.
    stops: u64,
    sent: VecDeque<i64>,
    waiting: VecDeque<queue::Waiting>,
    job_results: VecDeque<jobs::Continuation>,
    /// Another pi wrote a prompt to the session, so sending waits for a
    /// take-over.
    elsewhere: bool,
    /// Newer than the session file until pi records the rename.
    named: Option<String>,
    titling: bool,
    run: Option<Run>,
    latest_turn: Option<i64>,
    turns_revision: u64,
    changes: watch::Sender<u64>,
}

impl Chat {
    fn changed(&self) {
        self.changes.send_modify(|revision| *revision += 1);
    }

    fn pi(&self) -> Option<Arc<Pi>> {
        self.process.as_ref().map(|running| running.pi.clone())
    }

    fn working(&self) -> bool {
        self.process.as_ref().is_some_and(|r| r.live.working())
    }

    /// Working, or keeping pi for an open question: an extension command waits on it.
    fn busy(&self) -> bool {
        self.working()
            || self
                .process
                .as_ref()
                .is_some_and(|r| !r.questions.is_empty())
    }
}

#[derive(Debug)]
struct Run {
    before: Snapshot,
    /// User-message timestamp; views use it to identify this run.
    key: Option<i64>,
    settled: bool,
}

#[derive(Debug)]
struct Draft {
    cwd: PathBuf,
    path: Option<PathBuf>,
    created: DateTime<Utc>,
}

impl Draft {
    /// Whether pi hasn't written the chat's session file, so only the draft knows it.
    fn unwritten(&self, index: &Index) -> bool {
        let path = self.path.as_deref();
        path.and_then(|path| index.get(path)).is_none()
    }
}

#[derive(Debug)]
struct Running {
    pi: Arc<Pi>,
    sources: Sources,
    live: Live,
    /// Keep the previous list position through intermediate replies and retries.
    pinned_recency: Option<DateTime<Utc>>,
    questions: Vec<Question>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub chat: String,
    pub kind: AlertKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlertKind {
    Finished,
    /// A failed run; explicitly stopped runs don't alert.
    Failed,
    Interrupted,
    Input,
    Job {
        id: String,
        title: String,
        status: String,
    },
}

impl Engine {
    pub async fn start(config: Config) -> Result<Self> {
        std::fs::create_dir_all(&config.state_dir)
            .with_context(|| format!("creating {}", config.state_dir.display()))?;
        let jobs = jobs::Jobs::open(&config.state_dir)?;
        let runtime_path = config.state_dir.join("runtime.json");
        let (runtime, interrupted) = Runtime::reap(&runtime_path, config.grace).await?;
        std::fs::create_dir_all(&config.sessions_dir)
            .with_context(|| format!("creating {}", config.sessions_dir.display()))?;
        // Watching starts first, so writes during the refresh aren't missed.
        let agent = config.agent_dir();
        let watcher = Watcher::start(&agent, WATCH_LATENCY)?;
        let index_path = config.state_dir.join("index.json");
        let sessions_dir = config.sessions_dir.clone();
        let index = tokio::task::spawn_blocking(move || -> Result<Index> {
            // The index is disposable; session files remain the source of truth.
            let mut index = Index::load(&index_path).unwrap_or_else(|e| {
                eprintln!("rebuilding the index: {e:#}");
                Index::default()
            });
            index.refresh(&sessions_dir)?;
            for id in &interrupted {
                index.set_interrupted(id);
            }
            index.save(&index_path)?;
            Ok(index)
        })
        .await??;
        let state = State {
            index,
            runtime,
            chats: HashMap::new(),
            quotas: HashMap::new(),
            quota_revision: 0,
            stopping: false,
        };
        let settings = crate::settings::load(&config.state_dir)?;
        if let Err(e) = login::apply(&config.home, config.app.as_deref(), settings.open_at_login) {
            eprintln!("login item: {e:#}");
        }
        let turns = Arc::new(Turns::new(config.state_dir.join("changes"))?);
        // The engine's folder has no `.pi` settings to change the list.
        let catalog = Catalog::new(
            config.pi.clone(),
            config.state_dir.clone(),
            &agent,
            config.grace,
        )?;
        let relay = Arc::new(Client::new(
            config.state_dir.clone(),
            config.secrets,
            crate::VERSION,
        )?);
        // Following starts once the engine exists: inotify reports the writes made while
        // starting, and a weak reference made before the engine can't reach it.
        let (start, started) = oneshot::channel();
        let watching = tokio::spawn(async move {
            if let Ok(engine) = started.await {
                follow(engine, watcher).await;
            }
        });
        let engine = Self(Arc::new(Inner {
            turns,
            catalog,
            state: Mutex::new(state),
            list: watch::channel(0).0,
            alerts: broadcast::channel(ALERTS).0,
            jobs,
            transcripts: Arc::default(),
            watching: watching.abort_handle(),
            titler: Arc::new(Titler::new(config.pi.clone(), config.extensions.clone())),
            dictation: dictation::Dictation::default(),
            settings: Mutex::new(settings),
            index_save: tokio::sync::Mutex::default(),
            relay,
            cleanup: Mutex::default(),
            resources: tokio::sync::Mutex::default(),
            mcp_servers: tokio::sync::Mutex::default(),
            custom_providers: tokio::sync::Mutex::default(),
            sign_in: SignIn::default(),
            mcp_sign_in: SignIn::default(),
            pull_requests: pull_requests::States::new(config.gh.clone()),
            config,
        }));
        drop(start.send(Arc::downgrade(&engine.0)));
        if engine.settings().dictation {
            engine.configure_dictation(true);
        }
        engine.relay().restore(engine.clone());
        Ok(engine)
    }

    pub fn config(&self) -> &Config {
        &self.0.config
    }

    pub(crate) fn relay(&self) -> &Arc<Client> {
        &self.0.relay
    }

    pub async fn shutdown(&self) -> Result<()> {
        self.state().stopping = true;
        self.configure_dictation(false);
        self.0.watching.abort();
        self.relay().shutdown();
        self.0.jobs.shutdown().await;
        let cleanup = self
            .0
            .cleanup
            .lock()
            .expect("the cleanup lock isn't poisoned")
            .take();
        if let Some(cleanup) = cleanup {
            _ = cleanup.await;
        }
        let (mut processes, mut working) = (Vec::new(), Vec::new());
        {
            let state = self.state();
            for (id, chat) in &state.chats {
                processes.extend(chat.pi());
                if chat.working() {
                    working.push(id.clone());
                }
            }
        }
        let grace = self.0.config.grace;
        let stops: Vec<_> = processes
            .into_iter()
            .map(|pi| tokio::spawn(async move { pi.stop(grace).await }))
            .collect();
        for stop in stops {
            if let Err(e) = stop.await? {
                eprintln!("stopping pi: {e:#}");
            }
        }
        // Marked after pi's last write, its abort, which would end the mark.
        {
            let mut state = self.state();
            let State { index, chats, .. } = &mut *state;
            for id in working {
                let draft = chats.get(&id).and_then(|chat| chat.draft.as_ref());
                if let Some(path) = file_of(index, &id, draft)
                    && let Err(e) = index.refresh_file(&path)
                {
                    eprintln!("chat {id}: reading its last changes: {e:#}");
                }
                index.set_interrupted(&id);
            }
        }
        self.save_index().await
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().expect("lock poisoned")
    }

    /// Fail if chat `id` was deleted while waiting on `ops` or is open in
    /// another pi, since two writers would split its session.
    fn refuse_elsewhere(&self, id: &str) -> Result<()> {
        let state = self.state();
        known(&state, id)?;
        if state.chats.get(id).is_some_and(|chat| chat.elsewhere) {
            bail!("this chat is open in another pi; take it over to change it from Piron");
        }
        Ok(())
    }

    fn ops(&self, id: &str) -> Result<Arc<tokio::sync::Mutex<()>>> {
        let mut state = self.state();
        known(&state, id)?;
        Ok(state.chats.entry(id.to_owned()).or_default().ops.clone())
    }

    fn stops(&self, id: &str) -> u64 {
        self.state().chats.get(id).map_or(0, |chat| chat.stops)
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.0.list.subscribe()
    }

    pub fn alerts(&self) -> broadcast::Receiver<Alert> {
        self.0.alerts.subscribe()
    }

    pub fn subscribe_chat(&self, id: &str) -> Result<watch::Receiver<u64>> {
        let mut state = self.state();
        known(&state, id)?;
        Ok(state
            .chats
            .entry(id.to_owned())
            .or_default()
            .changes
            .subscribe())
    }

    fn alert(&self, id: &str, kind: AlertKind) {
        let alert = Alert {
            chat: id.to_owned(),
            kind,
        };
        drop(self.0.alerts.send(alert));
    }

    fn changed(&self) {
        self.0.list.send_modify(|revision| *revision += 1);
    }
}

impl State {
    fn file_of(&self, id: &str) -> Option<PathBuf> {
        let draft = self.chats.get(id).and_then(|chat| chat.draft.as_ref());
        file_of(&self.index, id, draft)
    }

    fn pi_of(&self, id: &str) -> Option<Arc<Pi>> {
        self.chats.get(id)?.pi()
    }
}

fn known(state: &State, id: &str) -> Result<()> {
    if !state.chats.contains_key(id) && state.index.find(id).is_none() {
        bail!("no chat {id}");
    }
    Ok(())
}

fn cwd_of(state: &State, id: &str) -> Option<PathBuf> {
    let draft = state.chats.get(id).and_then(|chat| chat.draft.as_ref());
    let session = state.index.find(id).map(|(_, s)| s.cwd.clone());
    session.or_else(|| draft.map(|draft| draft.cwd.clone()))
}

fn file_of(index: &Index, id: &str, draft: Option<&Draft>) -> Option<PathBuf> {
    index
        .find(id)
        .map(|(path, _)| path.to_owned())
        .or_else(|| draft?.path.clone())
}
