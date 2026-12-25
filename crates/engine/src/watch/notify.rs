use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use notify::event::CreateKind;
use notify::{Config, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};
use tokio::sync::Notify;

use super::Changes;

#[derive(Debug)]
pub struct Watcher {
    _watcher: RecommendedWatcher,
    shared: Arc<Shared>,
    latency: Duration,
}

#[derive(Debug, Default)]
struct Shared {
    pending: Mutex<Changes>,
    notify: Notify,
}

impl Watcher {
    pub fn start(dir: &Path, latency: Duration) -> Result<Self> {
        let shared = Arc::new(Shared::default());
        let events = shared.clone();
        // Exclude access events at the kernel level so the engine's own reads never wake the watcher.
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let mut watcher = RecommendedWatcher::new(
            move |event: notify::Result<notify::Event>| {
                let mut pending = events.pending.lock().expect("lock poisoned");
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
                drop(pending);
                events.notify.notify_one();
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

    /// Waits `latency` after the first event, so a burst of writes comes as one change,
    /// as FSEvents batches them on macOS.
    pub async fn changes(&self) -> Changes {
        loop {
            let notified = self.shared.notify.notified();
            if *self.shared.pending.lock().expect("lock poisoned") == Changes::default() {
                notified.await;
                tokio::time::sleep(self.latency).await;
            }
            let changes = std::mem::take(&mut *self.shared.pending.lock().expect("lock poisoned"));
            if changes != Changes::default() {
                return changes;
            }
        }
    }
}
