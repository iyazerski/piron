use std::collections::HashSet;
use std::path::PathBuf;

#[cfg_attr(target_os = "macos", path = "watch/fsevents.rs")]
#[cfg_attr(not(target_os = "macos"), path = "watch/notify.rs")]
mod backend;

pub use backend::Watcher;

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

    async fn drain(&self, latency: std::time::Duration) -> Changes {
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
