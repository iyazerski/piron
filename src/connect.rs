//! The app's link to a Linux engine, run locally or in WSL by the Windows app, which can't reach
//! a socket inside WSL. It joins stdin and stdout to the engine's socket, and starts the engine
//! first if none answers, as launchd does on macOS.

use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use nix::errno::Errno;
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use tokio::io::AsyncWriteExt;
use tokio::net::UnixStream;
use tokio::process::Command;
use tokio::runtime::Builder;
use tokio::time::Instant;

/// Reading the login shell and reaping old pi processes may each take up to 10 s.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// Slightly above the engine's 10 s shutdown grace period.
const STOP_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(50);

pub fn run(state_dir: &Path) -> Result<()> {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    let result = runtime.block_on(relay(state_dir));
    // Tokio reads stdin on a blocking thread, which a closed engine leaves waiting.
    runtime.shutdown_background();
    result
}

async fn relay(state_dir: &Path) -> Result<()> {
    let socket = state_dir.join(piron_engine::ENGINE_SOCKET);
    let engine = match UnixStream::connect(&socket).await {
        Ok(stream) => {
            if let Some(pid) = outdated_engine_pid(state_dir) {
                drop(stream);
                stop_engine(pid).await?;
                start(state_dir, &socket).await?
            } else {
                stream
            }
        }
        Err(_) => start(state_dir, &socket).await?,
    };
    let (mut from_engine, mut to_engine) = engine.into_split();
    let mut stdout = tokio::io::stdout();
    // An empty line tells the app the engine answered.
    stdout.write_all(b"\n").await?;
    stdout.flush().await?;
    tokio::spawn(async move {
        drop(tokio::io::copy(&mut tokio::io::stdin(), &mut to_engine).await);
        // The app is gone: the engine then closes its end too.
        drop(to_engine.shutdown().await);
    });
    // Ends when the engine closes, so the app sees it and reconnects.
    tokio::io::copy(&mut from_engine, &mut stdout)
        .await
        .context("relaying from the engine")?;
    Ok(())
}

fn outdated_engine_pid(state_dir: &Path) -> Option<Pid> {
    let contents = std::fs::read_to_string(state_dir.join(crate::engine::LOCK_FILE)).ok()?;
    let (pid, version) = parse_engine_lock(&contents)?;
    if version == piron_engine::VERSION {
        return None;
    }
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    is_piron_engine_cmdline(&cmdline).then(|| Pid::from_raw(pid))
}

fn parse_engine_lock(contents: &str) -> Option<(i32, &str)> {
    let mut lines = contents.lines();
    let pid: i32 = lines.next()?.trim().parse().ok()?;
    let version = lines.next()?.trim();
    (pid > 0 && !version.is_empty()).then_some((pid, version))
}

fn is_piron_engine_cmdline(cmdline: &[u8]) -> bool {
    let mut parts = cmdline.split(|&b| b == 0);
    let (Some(arg0), Some(arg1)) = (parts.next(), parts.next()) else {
        return false;
    };
    Path::new(OsStr::from_bytes(arg0)).file_name() == Some(OsStr::new("piron")) && arg1 == b"engine"
}

async fn stop_engine(pid: Pid) -> Result<()> {
    match kill(pid, Signal::SIGTERM) {
        Ok(()) | Err(Errno::ESRCH) => {}
        Err(e) => return Err(e).with_context(|| format!("stopping previous engine (pid {pid})")),
    }
    let deadline = Instant::now() + STOP_TIMEOUT;
    loop {
        match kill(pid, None) {
            Err(Errno::ESRCH) => return Ok(()),
            Ok(()) | Err(Errno::EPERM) => {}
            Err(e) => {
                return Err(e).with_context(|| format!("waiting for previous engine (pid {pid})"));
            }
        }
        if Instant::now() > deadline {
            bail!("previous engine (pid {pid}) didn't stop");
        }
        tokio::time::sleep(POLL).await;
    }
}

async fn start(state_dir: &Path, socket: &Path) -> Result<UnixStream> {
    std::fs::create_dir_all(state_dir)
        .with_context(|| format!("creating {}", state_dir.display()))?;
    let log_path = state_dir.join("engine.log");
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| format!("opening {}", log_path.display()))?;
    // Not killed with this process: the engine outlives the app. Its own process group keeps
    // a terminal's signals for the app away from it.
    Command::new(std::env::current_exe().context("finding the piron binary")?)
        .arg("engine")
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .process_group(0)
        .spawn()
        .context("starting the engine")?;
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        if let Ok(stream) = UnixStream::connect(socket).await {
            return Ok(stream);
        }
        if Instant::now() > deadline {
            bail!("the engine didn't start; see {}", log_path.display());
        }
        tokio::time::sleep(POLL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::{is_piron_engine_cmdline, parse_engine_lock};

    #[test]
    fn parses_engine_lock_metadata() {
        assert_eq!(parse_engine_lock("1234\n0.3.1\n"), Some((1234, "0.3.1")));
        assert_eq!(parse_engine_lock(""), None);
        assert_eq!(parse_engine_lock("0\n0.3.1\n"), None);
        assert_eq!(parse_engine_lock("-5\n0.3.1\n"), None);
        assert_eq!(parse_engine_lock("1234\n"), None);
    }

    #[test]
    fn checks_piron_engine_cmdline() {
        assert!(is_piron_engine_cmdline(b"/usr/bin/piron\0engine\0"));
        assert!(is_piron_engine_cmdline(
            b"/home/user/.local/bin/piron\0engine\0"
        ));
        assert!(!is_piron_engine_cmdline(b"/usr/bin/piron\0connect\0"));
        assert!(!is_piron_engine_cmdline(b"/usr/bin/python3\0engine\0"));
        assert!(!is_piron_engine_cmdline(b""));
    }
}
