use std::ffi::{CStr, c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2_core_foundation::{CFArray, CFString};
use objc2_core_services::{
    ConstFSEventStreamRef, FSEventStreamContext, FSEventStreamCreate, FSEventStreamEventFlags,
    FSEventStreamEventId, FSEventStreamInvalidate, FSEventStreamRef, FSEventStreamRelease,
    FSEventStreamSetDispatchQueue, FSEventStreamStart, FSEventStreamStop,
    kFSEventStreamCreateFlagFileEvents, kFSEventStreamCreateFlagNoDefer,
    kFSEventStreamEventFlagKernelDropped, kFSEventStreamEventFlagMustScanSubDirs,
    kFSEventStreamEventFlagUserDropped, kFSEventStreamEventIdSinceNow,
};
use tokio::sync::Notify;

use super::Changes;

#[derive(Debug)]
pub struct Watcher {
    stream: FSEventStreamRef,
    shared: Arc<Shared>,
    // The stream calls back on this queue, so it lives as long as the stream.
    _queue: DispatchRetained<DispatchQueue>,
}

// SAFETY: an FSEvents stream may be stopped and released from any thread;
// its callbacks run on its own dispatch queue and only touch `Shared`.
unsafe impl Send for Watcher {}
// SAFETY: `&Watcher` only reaches `Shared`, which is `Sync`.
unsafe impl Sync for Watcher {}

#[derive(Debug)]
struct Shared {
    /// The watched folder as FSEvents reports it, with symlinks resolved,
    /// and as the caller gave it.
    reported: PathBuf,
    given: PathBuf,
    pending: Mutex<Changes>,
    notify: Notify,
}

impl Watcher {
    pub fn start(dir: &Path, latency: Duration) -> Result<Self> {
        let reported = dir
            .canonicalize()
            .with_context(|| format!("resolving {}", dir.display()))?;
        let shared = Arc::new(Shared {
            reported: reported.clone(),
            given: dir.to_owned(),
            pending: Mutex::default(),
            notify: Notify::new(),
        });
        let path = CFString::from_str(&reported.to_string_lossy());
        let paths = CFArray::from_retained_objects(&[path]);
        let mut context = FSEventStreamContext {
            version: 0,
            info: Arc::as_ptr(&shared).cast_mut().cast(),
            retain: Some(retain),
            release: Some(release),
            copyDescription: None,
        };
        // SAFETY: `shared` stays alive across `FSEventStreamCreate`. FSEvents
        // retains `info` via `retain` if it adopts the context and balances it
        // with `release` on deallocation, so creation failure cannot leak or double-free.
        let stream = unsafe {
            FSEventStreamCreate(
                None,
                Some(callback),
                &mut context,
                paths.as_opaque(),
                kFSEventStreamEventIdSinceNow,
                latency.as_secs_f64(),
                kFSEventStreamCreateFlagFileEvents | kFSEventStreamCreateFlagNoDefer,
            )
        };
        if stream.is_null() {
            bail!("FSEvents can't watch {}", dir.display());
        }
        let queue = DispatchQueue::new("app.piron.watch", None);
        // SAFETY: `stream` is non-null and `queue` outlives it while scheduled.
        let started = unsafe {
            FSEventStreamSetDispatchQueue(stream, Some(&queue));
            FSEventStreamStart(stream)
        };
        if !started {
            // SAFETY: `FSEventStreamStop` must not be called when start failed;
            // invalidate unschedules the queue and release frees the stream and context.
            unsafe {
                FSEventStreamInvalidate(stream);
                FSEventStreamRelease(stream);
            }
            bail!("FSEvents can't watch {}", dir.display());
        }
        Ok(Self {
            stream,
            shared,
            _queue: queue,
        })
    }

    pub async fn changes(&self) -> Changes {
        loop {
            let notified = self.shared.notify.notified();
            let changes = std::mem::take(&mut *self.shared.pending.lock().expect("lock poisoned"));
            if changes != Changes::default() {
                return changes;
            }
            notified.await;
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // SAFETY: the stream is valid until released here, once. After
        // invalidating it, FSEvents calls back no more, and frees the
        // context through `release`.
        unsafe {
            FSEventStreamStop(self.stream);
            FSEventStreamInvalidate(self.stream);
            FSEventStreamRelease(self.stream);
        }
    }
}

const DROPPED: u32 = kFSEventStreamEventFlagMustScanSubDirs
    | kFSEventStreamEventFlagUserDropped
    | kFSEventStreamEventFlagKernelDropped;

unsafe extern "C-unwind" fn callback(
    _stream: ConstFSEventStreamRef,
    info: *mut c_void,
    count: usize,
    paths: NonNull<c_void>,
    flags: NonNull<FSEventStreamEventFlags>,
    _ids: NonNull<FSEventStreamEventId>,
) {
    // SAFETY: `info` is the `Arc<Shared>` from `Watcher::start`, alive until
    // `release`. Without kFSEventStreamCreateFlagUseCFTypes, `paths` is an
    // array of `count` C strings, and `flags` has `count` entries.
    let (shared, paths, flags) = unsafe {
        (
            &*info.cast::<Shared>(),
            std::slice::from_raw_parts(paths.cast::<*const c_char>().as_ptr(), count),
            std::slice::from_raw_parts(flags.as_ptr(), count),
        )
    };
    let mut pending = shared.pending.lock().expect("lock poisoned");
    for (&path, &flag) in paths.iter().zip(flags) {
        if flag & DROPPED != 0 {
            pending.rescan = true;
            continue;
        }
        // SAFETY: FSEvents' paths are NUL-terminated.
        let path = Path::new(std::ffi::OsStr::from_bytes(
            unsafe { CStr::from_ptr(path) }.to_bytes(),
        ));
        if let Ok(rest) = path.strip_prefix(&shared.reported) {
            pending.paths.insert(shared.given.join(rest));
        }
    }
    let wake = pending.rescan || !pending.paths.is_empty();
    drop(pending);
    if wake {
        shared.notify.notify_one();
    }
}

unsafe extern "C-unwind" fn retain(info: *const c_void) -> *const c_void {
    // SAFETY: `info` is a live `Arc<Shared>` pointer from `Watcher::start`.
    unsafe { Arc::increment_strong_count(info.cast::<Shared>()) };
    info
}

unsafe extern "C-unwind" fn release(info: *const c_void) {
    // SAFETY: balances a prior `retain` call on the same `Arc<Shared>`.
    unsafe { Arc::decrement_strong_count(info.cast::<Shared>()) };
}
