use anyhow::Result;

#[cfg(unix)]
use std::time::Duration;

#[cfg(unix)]
use anyhow::{Context, bail};
#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Stdio;
#[cfg(unix)]
use tokio::io::AsyncWriteExt;
#[cfg(unix)]
use tokio::process::Command;

#[cfg(unix)]
const SHELL_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(unix)]
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(unix)]
const INSTALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
#[cfg(unix)]
const MARK: &str = "_PIRON_PATH_";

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
    NeedsWsl(String),
    #[cfg(windows)]
    NeedsEngine(String),
    /// On Windows, the WSL distribution name. On macOS and Linux, `None`.
    NeedsPi(Option<String>),
    #[cfg(windows)]
    InstallingEngine,
    InstallingPi,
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
    #[cfg(windows)]
    {
        crate::wsl::inspect().await
    }
    #[cfg(unix)]
    {
        #[cfg(target_os = "macos")]
        if running_from_ephemeral_bundle() {
            return Ok(Status::NeedsApplications);
        }
        match find_pi().await {
            Some(_) => Ok(Status::Ready),
            None => Ok(Status::NeedsPi(None)),
        }
    }
}

pub async fn inspect_pi() -> Result<Option<PiInfo>> {
    #[cfg(windows)]
    {
        crate::wsl::inspect_pi().await
    }
    #[cfg(unix)]
    {
        let Some(pi) = find_pi().await else {
            return Ok(None);
        };
        let version = read_pi_version(&pi).await?;
        Ok(Some(PiInfo {
            version,
            location: pi.display().to_string(),
        }))
    }
}

pub async fn install_pi(distribution: Option<&str>) -> std::result::Result<PiInfo, InstallError> {
    #[cfg(windows)]
    {
        crate::wsl::install_pi(distribution).await
    }
    #[cfg(unix)]
    {
        let _ = distribution;
        let mut command = Command::new("/bin/sh");
        command.arg("-s").stdin(Stdio::piped());
        run_pi_setup(
            command,
            Some(include_bytes!("../../../scripts/pi-install.sh")),
            "pi's installer",
        )
        .await
    }
}

/// Runs `pi update`, which knows how this pi was installed: by pi's installer, npm, Bun, or a
/// command the user set up.
pub async fn update_pi() -> std::result::Result<PiInfo, InstallError> {
    #[cfg(windows)]
    {
        crate::wsl::update_pi().await
    }
    #[cfg(unix)]
    {
        let pi = find_pi().await.ok_or_else(|| InstallError {
            message: "Piron couldn't find pi to update.".to_owned(),
            log: None,
        })?;
        let mut command = Command::new(pi);
        command.args(["update", "--self"]).stdin(Stdio::null());
        run_pi_setup(command, None, "pi update").await
    }
}

#[cfg(unix)]
async fn run_pi_setup(
    mut command: Command,
    script: Option<&[u8]>,
    what: &str,
) -> std::result::Result<PiInfo, InstallError> {
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(path) = login_path().await {
        command.env("PATH", path);
    }
    // SAFETY: `setsid` is async-signal-safe and detaches from any controlling terminal so
    // pi's installer runs non-interactively even when Piron is launched from a terminal.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = command.spawn().map_err(|e| InstallError {
        message: format!("starting {what}: {e}"),
        log: None,
    })?;
    if let Some(script) = script {
        let mut stdin = child.stdin.take().ok_or_else(|| InstallError {
            message: format!("opening {what} input"),
            log: None,
        })?;
        if let Err(e) = stdin.write_all(script).await {
            return Err(InstallError {
                message: format!("sending {what} script: {e}"),
                log: None,
            });
        }
    }
    let output = tokio::time::timeout(INSTALL_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| InstallError {
            message: format!(
                "{what} took over {} minutes",
                INSTALL_TIMEOUT.as_secs() / 60
            ),
            log: None,
        })?
        .map_err(|e| InstallError {
            message: format!("running {what}: {e}"),
            log: None,
        })?;
    if !output.status.success() {
        let both = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let log = piron_process::plain(&both);
        let message = match output.status.code() {
            Some(code) => format!("{what} failed (exit code {code})"),
            None => format!("{what} was stopped by a signal"),
        };
        return Err(InstallError {
            message,
            log: (!log.trim().is_empty()).then_some(log),
        });
    }
    match inspect_pi().await {
        Ok(Some(info)) => Ok(info),
        Ok(None) => Err(InstallError {
            message: format!("{what} finished, but Piron couldn't find pi afterwards."),
            log: None,
        }),
        Err(e) => Err(InstallError {
            message: format!("{what} finished, but checking pi's version failed: {e:#}"),
            log: None,
        }),
    }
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

#[cfg(unix)]
async fn run_pi_version(pi: &Path, path: Option<&str>) -> Result<String> {
    let mut command = Command::new(pi);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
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
async fn login_path() -> Option<String> {
    let shell = piron_process::login_shell();
    let output = tokio::time::timeout(
        SHELL_TIMEOUT,
        Command::new(&shell)
            .args([
                "-i",
                "-l",
                "-c",
                &format!("printf '{MARK}'; /usr/bin/env -0; printf '{MARK}'"),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    let out = String::from_utf8_lossy(&output.stdout);
    let (_, rest) = out.split_once(MARK)?;
    let (block, _) = rest.split_once(MARK)?;
    block
        .split('\0')
        .filter_map(|var| var.split_once('='))
        .find(|(name, _)| *name == "PATH")
        .map(|(_, value)| value.to_owned())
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
