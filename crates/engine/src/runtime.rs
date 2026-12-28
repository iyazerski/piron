use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

use anyhow::Result;
#[cfg(unix)]
use nix::sys::signal::{Signal, kill};
#[cfg(unix)]
use nix::unistd::Pid;
use serde::{Deserialize, Serialize};

#[cfg(unix)]
use piron_process::kill_group;

#[cfg(unix)]
const POLL: Duration = Duration::from_millis(50);

#[derive(Debug)]
pub struct Runtime {
    path: PathBuf,
    processes: BTreeMap<String, Process>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Process {
    pid: u32,
    /// The process's start time, in the system's own unit; a reused pid is not the same process.
    #[cfg(unix)]
    started: u64,
    running: bool,
}

#[cfg(unix)]
impl Process {
    fn is_alive(&self) -> bool {
        start_time(self.pid) == Some(self.started)
    }

    fn terminate(&self) {
        if let Ok(pid) = i32::try_from(self.pid) {
            // It may have just exited.
            let _ = kill(Pid::from_raw(pid), Signal::SIGTERM);
        }
    }
}

impl Runtime {
    /// Reap a crashed engine's processes before reopening their sessions.
    pub async fn reap(path: &Path, grace: Duration) -> Result<(Self, Vec<String>)> {
        let leftovers: BTreeMap<String, Process> = piron_json_file::load(path)?.unwrap_or_default();
        let mut interrupted = Vec::new();
        #[cfg(windows)]
        let _ = grace;
        #[cfg(unix)]
        let mut alive = Vec::new();
        for (session, process) in leftovers {
            if process.running {
                interrupted.push(session);
            }
            #[cfg(unix)]
            if process.is_alive() {
                process.terminate();
                alive.push(process);
            }
        }
        #[cfg(unix)]
        {
            let deadline = Instant::now() + grace;
            while Instant::now() < deadline && alive.iter().any(Process::is_alive) {
                tokio::time::sleep(POLL).await;
            }
            for process in alive {
                if process.is_alive() {
                    kill_group(process.pid);
                }
            }
        }
        Ok((Self::reset(path)?, interrupted))
    }

    pub(crate) fn recover_jobs(path: &Path) -> Result<Self> {
        #[cfg(unix)]
        let leftovers: BTreeMap<String, Process> = piron_json_file::load(path)?.unwrap_or_default();
        #[cfg(unix)]
        for process in leftovers.into_values() {
            if process.is_alive() {
                // Stop the whole job at once: ending only its shell could orphan the command.
                kill_group(process.pid);
            }
        }
        Self::reset(path)
    }

    fn reset(path: &Path) -> Result<Self> {
        let runtime = Self {
            path: path.to_owned(),
            processes: BTreeMap::new(),
        };
        runtime.save()?;
        Ok(runtime)
    }

    pub fn add(&mut self, session: &str, pid: u32) -> Result<()> {
        #[cfg(unix)]
        let started = start_time(pid)
            .ok_or_else(|| anyhow::anyhow!("process {pid} exited before it could be recorded"))?;
        let process = Process {
            pid,
            #[cfg(unix)]
            started,
            running: false,
        };
        self.processes.insert(session.to_owned(), process);
        self.save()
    }

    pub fn set_running(&mut self, session: &str, running: bool) -> Result<()> {
        match self.processes.get_mut(session) {
            Some(process) if process.running != running => process.running = running,
            _ => return Ok(()),
        }
        self.save()
    }

    pub fn remove(&mut self, session: &str, pid: u32) -> Result<()> {
        if self
            .processes
            .get(session)
            .is_none_or(|process| process.pid != pid)
        {
            return Ok(());
        }
        self.processes.remove(session);
        self.save()
    }

    fn save(&self) -> Result<()> {
        piron_json_file::save_compact(&self.path, &self.processes)
    }
}

#[cfg(target_os = "macos")]
fn start_time(pid: u32) -> Option<u64> {
    let pid = libc::c_int::try_from(pid).ok()?;
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = libc::c_int::try_from(size_of::<libc::proc_bsdinfo>()).ok()?;
    // SAFETY: `info` is a writable buffer of `size` bytes, which is what
    // PROC_PIDTBSDINFO fills.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if written != size {
        return None;
    }
    // SAFETY: proc_pidinfo filled the whole struct, and it was zeroed before.
    let info = unsafe { info.assume_init() };
    Some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

/// Clock ticks after boot, field 22 of `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
fn start_time(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name in field 2 may hold spaces and parentheses, so count after its end.
    let (_, fields) = stat.rsplit_once(')')?;
    fields.split_whitespace().nth(19)?.parse().ok()
}
