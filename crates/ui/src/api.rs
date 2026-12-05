use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rune::{AppHandle, Tx};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::watch;

use crate::State;
use crate::client::{Client, EngineStart, EngineState, Link, Subscription};
use crate::prefs::Prefs;

const TICK: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub struct Shared {
    rt: Handle,
    client: Client,
    prefs: Arc<watch::Sender<Value>>,
}

impl Shared {
    pub fn start(
        rt: Handle,
        link: Link,
        prefs_path: PathBuf,
        start_engine: Option<EngineStart>,
        expect_start: bool,
    ) -> Self {
        let client = {
            let _entered = rt.enter();
            Client::start(link, start_engine, expect_start)
        };
        let prefs = Arc::new(write_prefs(&rt, prefs_path));
        Self { rt, client, prefs }
    }

    pub(crate) fn job_notices(&self, app: &AppHandle<State>) -> Subscription {
        #[derive(serde::Deserialize)]
        struct Notice {
            chat: String,
            id: String,
            title: String,
            status: String,
        }

        let window = app.clone();
        rune_notify::on_click(move |click| {
            if let Some(chat) = click.get("chat").map(str::to_owned) {
                window.update(move |s, _| s.present(&chat));
            }
        });
        let app = app.clone();
        self.client.subscribe(
            "job_notices",
            serde_json::json!({}),
            Arc::new(move |record| {
                let Ok(notice) = serde_json::from_value::<Notice>(record) else {
                    return;
                };
                app.update(move |s, _| {
                    let notification = rune_notify::Notification::new(notice.id, &notice.title)
                        .body(&notice.status)
                        .info("chat", notice.chat);
                    if !rune_notify::post(&notification) {
                        s.notify(&format!("{}: {}", notice.title, notice.status));
                    }
                });
            }),
        )
    }
}

/// Cancels a scheduled one-shot UI callback when dropped.
pub struct Timer(tokio::task::AbortHandle);

impl Drop for Timer {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub struct Api {
    rt: Handle,
    client: Client,
    app: AppHandle<State>,
    peer: AppHandle<State>,
    prefs: Arc<watch::Sender<Value>>,
    ticking: watch::Sender<bool>,
}

impl Api {
    pub fn start(shared: &Shared, app: AppHandle<State>, peer: AppHandle<State>) -> Self {
        let Shared { rt, client, prefs } = shared.clone();
        let mut state = client.state();
        let to_ui = app.clone();
        rt.spawn(async move {
            loop {
                let now = *state.borrow_and_update();
                to_ui.update(move |s, _| s.engine_changed(now));
                if state.changed().await.is_err() {
                    break;
                }
            }
        });
        let (ticking, mut wanted) = watch::channel(false);
        let ticks = app.clone();
        rt.spawn(async move {
            loop {
                if wanted.wait_for(|on| *on).await.is_err() {
                    break;
                }
                let mut every = tokio::time::interval(TICK);
                every.tick().await;
                while *wanted.borrow() {
                    tokio::select! {
                        _ = every.tick() => ticks.update_if(State::tick),
                        changed = wanted.changed() => if changed.is_err() { return },
                    }
                }
            }
        });
        Self {
            rt,
            client,
            app,
            peer,
            prefs,
            ticking,
        }
    }

    pub fn tick(&self, on: bool) {
        self.ticking
            .send_if_modified(|was| std::mem::replace(was, on) != on);
    }

    pub fn after(&self, delay: Duration, done: impl FnOnce(&mut State) + Send + 'static) -> Timer {
        let app = self.app.clone();
        let task = self.rt.spawn(async move {
            tokio::time::sleep(delay).await;
            app.update(move |s, _| done(s));
        });
        Timer(task.abort_handle())
    }

    pub fn save_prefs(&self, prefs: &Prefs) {
        match serde_json::to_value(prefs) {
            Ok(prefs) => {
                self.prefs.send_replace(prefs);
            }
            Err(e) => eprintln!("{e:#}"),
        }
        self.peer.update(|_, _| {});
    }

    pub fn engine_state(&self) -> EngineState {
        *self.client.state().borrow()
    }

    pub fn kickstart_engine(&self) {
        self.client.kickstart();
    }

    pub fn app(&self) -> &AppHandle<State> {
        &self.app
    }

    pub fn peer(&self) -> &AppHandle<State> {
        &self.peer
    }

    pub fn call<T: DeserializeOwned + Send + 'static>(
        &self,
        tool: &'static str,
        args: Value,
        done: impl FnOnce(&mut State, Result<T, String>, &mut Tx) + Send + 'static,
    ) {
        self.run(
            move |client| async move {
                let answer = client.call(tool, args).await?;
                serde_json::from_value(answer).map_err(|e| format!("unexpected {tool} answer: {e}"))
            },
            done,
        );
    }

    pub fn run<R: Send + 'static, F: Future<Output = R> + Send + 'static>(
        &self,
        work: impl FnOnce(Client) -> F + Send + 'static,
        done: impl FnOnce(&mut State, R, &mut Tx) + Send + 'static,
    ) {
        let (app, client) = (self.app.clone(), self.client.clone());
        // `work` runs inside the runtime: the UI thread isn't in it, and futures like
        // `tokio::time::sleep` panic if built outside it.
        self.rt.spawn(async move {
            let result = work(client).await;
            app.update(move |s, tx| done(s, result, tx));
        });
    }

    pub fn subscribe(
        &self,
        topic: &'static str,
        args: Value,
        on: impl Fn(&mut State, Value, &mut Tx) + Send + Sync + 'static,
    ) -> Subscription {
        let (app, on) = (self.app.clone(), Arc::new(on));
        self.client.subscribe(
            topic,
            args,
            Arc::new(move |record| {
                let on = on.clone();
                app.update(move |s, tx| on(s, record, tx));
            }),
        )
    }
}

/// Collapse pending prefs writes to the latest value while one save is in progress.
fn write_prefs(rt: &Handle, path: PathBuf) -> watch::Sender<Value> {
    let (saves, mut latest) = watch::channel(Value::Null);
    rt.spawn(async move {
        while latest.changed().await.is_ok() {
            let prefs = latest.borrow_and_update().clone();
            let path = path.clone();
            let written =
                tokio::task::spawn_blocking(move || piron_json_file::save_compact(&path, &prefs));
            if let Ok(Err(e)) = written.await {
                eprintln!("{e:#}");
            }
        }
    });
    saves
}
