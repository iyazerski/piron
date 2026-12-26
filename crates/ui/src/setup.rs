use std::ffi::OsStr;
#[cfg(unix)]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

#[cfg(unix)]
const SHELL_TIMEOUT: Duration = Duration::from_secs(10);
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiInfo {
    pub version: String,
    pub location: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallError {
    pub message: String,
    pub log: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Checking,
    #[cfg(target_os = "macos")]
    NeedsApplications,
    #[cfg(windows)]
    ChooseEnvironment,
    #[cfg(windows)]
    NeedsWsl(String),
    #[cfg(windows)]
    ChooseWsl(Vec<String>),
    #[cfg(windows)]
    NeedsEngine(String),
    /// Only WSL has a distribution name.
    NeedsPi(Option<String>),
    #[cfg(windows)]
    InstallingEngine,
    InstallingPi(String),
    Ready,
    Failed {
        message: String,
        log: Option<String>,
    },
}

/// True when Piron.app is launched directly from a mounted disk image or macOS App Translocation.
/// Registering launchd against those paths breaks as soon as the DMG is ejected or the Mac reboots.
#[cfg(target_os = "macos")]
pub fn is_ephemeral_bundle(bundle: &Path) -> bool {
    bundle.starts_with("/Volumes")
        || bundle
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation")
}

#[cfg(target_os = "macos")]
pub fn open_applications() -> Result<()> {
    std::process::Command::new("/usr/bin/open")
        .arg("/Applications")
        .spawn()
        .context("opening /Applications")?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn running_from_ephemeral_bundle() -> bool {
    if std::env::var_os("PIRON_DIR").is_some() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    exe.ancestors()
        .nth(3)
        .filter(|app| app.extension().is_some_and(|e| e == "app"))
        .is_some_and(is_ephemeral_bundle)
}

pub async fn inspect() -> Result<Status> {
    #[cfg(target_os = "macos")]
    if running_from_ephemeral_bundle() {
        return Ok(Status::NeedsApplications);
    }
    match find_pi().await {
        Some(_) => Ok(Status::Ready),
        None => Ok(Status::NeedsPi(None)),
    }
}

pub async fn inspect_pi() -> Result<Option<PiInfo>> {
    #[cfg(windows)]
    if !crate::native_windows() {
        return crate::wsl::inspect_pi().await;
    }
    let Some(pi) = find_pi().await else {
        return Ok(None);
    };
    let version = read_pi_version(&pi).await?;
    Ok(Some(PiInfo {
        version,
        location: pi.display().to_string(),
    }))
}

#[cfg(windows)]
fn wsl_setup(action: &str) -> Result<Command, InstallError> {
    crate::wsl::pi_setup(action).map_err(|e| InstallError {
        message: e.to_string(),
        log: None,
    })
}

pub async fn install_pi(
    cancel: tokio::sync::oneshot::Receiver<()>,
    progress: impl FnMut(String),
) -> Result<PiInfo, InstallError> {
    #[cfg(windows)]
    let command = if crate::native_windows() {
        if let Some(info) = inspect_pi().await.map_err(|e| InstallError {
            message: e.to_string(),
            log: None,
        })? {
            return Ok(info);
        }
        let system = PathBuf::from(std::env::var_os("SystemRoot").ok_or_else(|| InstallError {
            message: "Can't find Windows PowerShell.".into(),
            log: None,
        })?);
        let mut command = Command::from(rune::process::command(
            system.join("System32/WindowsPowerShell/v1.0/powershell.exe"),
        ));
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("../../../scripts/windows-pi-install.ps1"),
        ]);
        command
    } else {
        wsl_setup("install")?
    };
    #[cfg(unix)]
    let command = {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", include_str!("../../../scripts/pi-install.sh")]);
        command
    };
    run_pi_setup(
        command,
        "pi's installer",
        async {
            let _ = cancel.await;
        },
        progress,
    )
    .await
}

/// Runs `pi update`, which knows how this pi was installed: by pi's installer, npm, Bun, or a
/// command the user set up.
pub async fn update_pi() -> Result<PiInfo, InstallError> {
    #[cfg(windows)]
    if !crate::native_windows() {
        return run_pi_setup(
            wsl_setup("update")?,
            "pi update",
            std::future::pending(),
            |_| {},
        )
        .await;
    }
    let command = {
        let pi = find_pi().await.ok_or_else(|| InstallError {
            message: "Piron couldn't find pi to update.".to_owned(),
            log: None,
        })?;
        let mut command = Command::from(rune::process::command(pi));
        command.args(["update", "--self"]);
        command
    };
    run_pi_setup(command, "pi update", std::future::pending(), |_| {}).await
}

// Only show our own stage labels and curl's percentages, never arbitrary installer output.
async fn read_progress(
    mut stdout: tokio::process::ChildStdout,
    log: &mut Vec<u8>,
    mut progress: impl FnMut(String),
) -> std::io::Result<()> {
    let mut buffer = [0; 4096];
    let mut start = 0;
    let mut stage = String::new();
    loop {
        let n = stdout.read(&mut buffer).await?;
        if n == 0 {
            return Ok(());
        }
        for &byte in &buffer[..n] {
            log.push(byte);
            if byte != b'\n' && byte != b'\r' {
                continue;
            }
            let line = String::from_utf8_lossy(&log[start..]);
            start = log.len();
            if let Some(label) = line.trim().strip_prefix("Piron: ") {
                stage = label.to_owned();
                progress(stage.clone());
            } else if stage.starts_with("Downloading Node.js")
                && let Some(percent) = line.split_whitespace().last()
                && let Some(value) = percent
                    .strip_suffix('%')
                    .and_then(|n| n.parse::<f32>().ok())
                && (0.0..=100.0).contains(&value)
            {
                progress(format!("{stage} {value:.0}%"));
            }
        }
    }
}

async fn run_pi_setup(
    mut command: Command,
    what: &str,
    cancel: impl Future<Output = ()>,
    progress: impl FnMut(String),
) -> Result<PiInfo, InstallError> {
    command.kill_on_drop(true);
    #[cfg(unix)]
    {
        if let Some(path) = login_path().await {
            command.env("PATH", path);
        }
        // SAFETY: `setsid` is async-signal-safe and detaches from any controlling terminal so
        // pi's installer runs non-interactively even when Piron is launched from a terminal.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    if crate::native_windows()
        && let Ok(path) = piron_process::windows::tool_path()
    {
        command.env("PATH", path);
    }
    command.stdin(Stdio::null());
    #[cfg(windows)]
    if !crate::native_windows() {
        command.stdin(Stdio::piped());
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| InstallError {
            message: format!("running {what}: {e}"),
            log: None,
        })?;
    #[cfg(windows)]
    let _job = if crate::native_windows() {
        Some(
            piron_process::windows::job(&child).map_err(|error| InstallError {
                message: format!("Supervising {what}: {error}"),
                log: None,
            })?,
        )
    } else {
        None
    };
    // Keep the WSL supervisor's stdin open until cancellation or exit.
    let lease = child.stdin.take();
    let stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let run = async {
        let (_, _, status) = tokio::try_join!(
            read_progress(stdout, &mut out, progress),
            stderr.read_to_end(&mut err),
            child.wait()
        )?;
        Ok::<_, std::io::Error>(status)
    };
    let message = tokio::select! {
        result = run => match result {
            Ok(status) if status.success() => None,
            Ok(status) => Some(format!("{what} failed ({status})")),
            Err(e) => Some(format!("running {what}: {e}")),
        },
        () = cancel => Some("Installation cancelled.".to_owned()),
        () = tokio::time::sleep(INSTALL_TIMEOUT) => Some(format!(
            "{what} took over {} minutes. Check your connection and try again.",
            INSTALL_TIMEOUT.as_secs() / 60
        )),
    };
    drop(lease);
    let message = if let Some(message) = message {
        #[cfg(unix)]
        if let Some(pid) = child.id() {
            // SAFETY: setsid above made this child the leader of its own group.
            unsafe {
                libc::killpg(pid as i32, libc::SIGKILL);
            }
        }
        #[cfg(windows)]
        let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        message
    } else {
        match inspect_pi().await {
            Ok(Some(info)) => return Ok(info),
            Ok(None) => format!("{what} finished, but Piron couldn't find pi afterwards."),
            Err(e) => format!("{what} finished, but checking pi's version failed: {e:#}"),
        }
    };
    out.push(b'\n');
    out.extend(err);
    let log = piron_process::plain(&String::from_utf8_lossy(&out));
    Err(InstallError {
        message,
        log: (!log.trim().is_empty()).then_some(log),
    })
}

#[cfg(windows)]
async fn find_pi() -> Option<PathBuf> {
    piron_process::find_pi()
}

#[cfg(windows)]
async fn read_pi_version(pi: &Path) -> Result<String> {
    run_pi_version(pi, None).await
}

#[cfg(unix)]
async fn find_pi() -> Option<PathBuf> {
    if let Some(pi) = piron_process::find_pi() {
        return Some(pi);
    }
    let path = login_path().await?;
    which::which_in_global("pi", Some(path)).ok()?.next()
}

#[cfg(unix)]
async fn read_pi_version(pi: &Path) -> Result<String> {
    if let Ok(version) = run_pi_version(pi, None).await {
        return Ok(version);
    }
    let path = login_path().await;
    run_pi_version(pi, path.as_deref()).await
}

async fn run_pi_version(pi: &Path, path: Option<&OsStr>) -> Result<String> {
    let mut command = Command::from(rune::process::command(pi));
    command
        .arg("--version")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.env("PATH", piron_process::windows::tool_path()?);
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let output = tokio::time::timeout(VERSION_TIMEOUT, command.output())
        .await
        .context("pi --version timed out")?
        .with_context(|| format!("running {}", pi.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("pi --version failed: {}", stderr.trim());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_version(&stdout).context("pi --version printed no version")
}

#[cfg(unix)]
async fn login_path() -> Option<OsString> {
    let mut command = Command::from(piron_process::login_env_command());
    let output = tokio::time::timeout(SHELL_TIMEOUT, command.kill_on_drop(true).output())
        .await
        .ok()?
        .ok()?;
    piron_process::parse_login_env(&output.stdout)?
        .into_iter()
        .find_map(|(name, value)| (name == "PATH").then_some(value))
}

pub(crate) fn parse_version(stdout: &str) -> Option<String> {
    stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn detects_dmg_and_translocated_bundles() {
        assert!(is_ephemeral_bundle(Path::new("/Volumes/Piron/Piron.app")));
        assert!(is_ephemeral_bundle(Path::new(
            "/private/var/folders/ab/cd/T/AppTranslocation/1234/d/Piron.app"
        )));
        assert!(!is_ephemeral_bundle(Path::new("/Applications/Piron.app")));
        assert!(!is_ephemeral_bundle(Path::new(
            "/Users/alice/Applications/Piron.app"
        )));
    }
}
