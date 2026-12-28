use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use notify::event::CreateKind;
use notify::{Config, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};

#[derive(Debug)]
pub struct Watcher {
    _watcher: RecommendedWatcher,
    shared: Arc<Pending>,
    latency: Duration,
}

impl Watcher {
    pub fn start(dir: &Path, latency: Duration) -> Result<Self> {
        let shared = Arc::new(Pending::default());
        let events = shared.clone();
        // Exclude access events at the kernel level so the engine's own reads never wake the watcher.
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        // FSEvents batches at the source. Don't debounce those events twice.
        #[cfg(target_os = "macos")]
        let (config, latency) = (config.with_fsevent_latency(latency), Duration::ZERO);
        let mut watcher = RecommendedWatcher::new(
            move |event: notify::Result<notify::Event>| {
                events.record(|pending| {
                    match event {
                        // Files written into a new folder before its watch begins send no events.
                        Ok(event)
                            if event.need_rescan()
                                || event.kind == EventKind::Create(CreateKind::Folder) =>
                        {
                            pending.rescan = true;
                        }
                        Ok(event) => pending.paths.extend(event.paths),
                        Err(e) => {
                            eprintln!("watching pi's folder: {e}");
                            pending.rescan = true;
                        }
                    }
                });
            },
            config,
        )
        .context("starting watcher")?;
        watcher
            .watch(dir, RecursiveMode::Recursive)
            .with_context(|| format!("watching {}", dir.display()))?;
        Ok(Self {
            _watcher: watcher,
            shared,
            latency,
        })
    }

    pub async fn changes(&self) -> Changes {
        self.shared.drain(self.latency).await
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub paths: HashSet<PathBuf>,
    /// The system dropped events, so anything may have changed.
    pub rescan: bool,
}

#[derive(Debug, Default)]
struct Pending {
    changes: std::sync::Mutex<Changes>,
    ready: tokio::sync::Notify,
}

impl Pending {
    fn record(&self, update: impl FnOnce(&mut Changes)) {
        let mut pending = self.changes.lock().expect("lock poisoned");
        update(&mut pending);
        let wake = pending.rescan || !pending.paths.is_empty();
        drop(pending);
        if wake {
            self.ready.notify_one();
        }
    }

    async fn drain(&self, latency: Duration) -> Changes {
        loop {
            let notified = self.ready.notified();
            let changes = std::mem::take(&mut *self.changes.lock().expect("lock poisoned"));
            if changes != Changes::default() {
                return changes;
            }
            notified.await;
            // FSEvents already batches changes before calling us.
            if !latency.is_zero() {
                tokio::time::sleep(latency).await;
            }
        }
    }
}
