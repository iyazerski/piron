use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use notify::event::CreateKind;
use notify::{Config, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};

use super::{Changes, Pending};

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

    /// Waits `latency` after the first event, so a burst of writes comes as one change,
    /// as FSEvents batches them on macOS.
    pub async fn changes(&self) -> Changes {
        self.shared.drain(self.latency).await
    }
}
