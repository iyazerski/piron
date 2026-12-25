//! launchd, and on Linux whatever ran `piron connect`, gives a bare environment; import the
//! login shell's tool paths, API keys and proxy settings.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};

const TIMEOUT: Duration = Duration::from_secs(10);
const SKIP: [&str; 4] = ["PWD", "OLDPWD", "SHLVL", "_"];

/// Add the login shell's environment to the engine's from now on, or keep
/// the inherited one alone if it can't be read. Also ensures standard user bin
/// folders (~/.local/bin, $XDG_BIN_HOME) are on PATH so tools installed by
/// Piron (such as browse and cua-driver) work without restarting.
///
/// # Safety
///
/// No other thread may be running, since it changes the environment.
pub unsafe fn adopt_login_env() {
    match login_env() {
        Ok(vars) => {
            for (name, value) in vars {
                // SAFETY: the caller promises there's only this thread.
                unsafe { std::env::set_var(name, value) };
            }
        }
        Err(e) => eprintln!("keeping the inherited environment: {e:#}"),
    }
    if let Some(path) = augmented_path(
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("XDG_BIN_HOME").as_deref(),
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("PI_CODING_AGENT_DIR").as_deref(),
        std::env::var_os("HOME").as_deref(),
    ) {
        // SAFETY: the caller promises there's only this thread.
        unsafe { std::env::set_var("PATH", path) };
    }
}

/// The Windows app delegates discovery and setup to the bundled Linux binary so
/// pi, Node, npm and proxies resolve exactly as they do when the engine starts.
#[cfg(target_os = "linux")]
pub fn pi_setup(action: &OsStr) -> Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    let pi = piron_process::find_pi();
    match action.to_str() {
        Some("find") => {
            if let Some(pi) = pi {
                println!("{}", pi.display());
            }
        }
        Some("version") => {
            if let Some(pi) = pi {
                println!("{}", pi.display());
                return Err(Command::new(pi).arg("--version").exec().into());
            }
        }
        Some("install") => {
            // A manual install may have finished while the setup screen was open.
            if pi.is_none() {
                return Err(Command::new("/bin/sh")
                    .args(["-c", include_str!("../scripts/pi-install.sh")])
                    .exec()
                    .into());
            }
        }
        Some("update") => {
            let pi = pi.context("Piron couldn't find pi to update.")?;
            return Err(Command::new(pi).args(["update", "--self"]).exec().into());
        }
        _ => bail!("expected pi-setup find, version, install or update"),
    }
    Ok(())
}

fn augmented_path(
    current: Option<&OsStr>,
    xdg_bin: Option<&OsStr>,
    xdg_data: Option<&OsStr>,
    pi_agent_dir: Option<&OsStr>,
    home: Option<&OsStr>,
) -> Option<OsString> {
    let mut dirs: Vec<_> = current
        .into_iter()
        .flat_map(std::env::split_paths)
        .collect();
    let original_len = dirs.len();
    let mut append = |dir| {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    let home = home.filter(|h| !h.is_empty()).map(Path::new);
    if let Some(dir) = xdg_bin.filter(|d| !d.is_empty()) {
        append(PathBuf::from(dir));
    }
    if let Some(home) = home {
        append(home.join(".local/bin"));
    }
    // Managed search tools (rg, fd) live in pi's bin dir; keep it on PATH for engine-run jobs too.
    if let Some(dir) = pi_agent_dir.filter(|d| !d.is_empty()) {
        append(Path::new(dir).join("bin"));
    } else if let Some(home) = home {
        append(home.join(".pi/agent/bin"));
    }
    // Piron's pi installer puts a standalone Node.js here when none was installed; keep it as a
    // fallback so `pi install` / `pi update` can run npm without a shell profile edit.
    if let Some(dir) = xdg_data.filter(|d| !d.is_empty()) {
        append(Path::new(dir).join("pi-node/current/bin"));
    } else if let Some(home) = home {
        append(home.join(".local/share/pi-node/current/bin"));
    }
    if dirs.len() == original_len {
        return None;
    }
    std::env::join_paths(dirs).ok()
}

fn login_env() -> Result<Vec<(OsString, OsString)>> {
    let mut command = piron_process::login_env_command();
    let shell = PathBuf::from(command.get_program());
    let mut child = command
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("running {}", shell.display()))?;
    let out = read_shell(&mut child, &shell).inspect_err(|_| {
        drop(child.kill());
        drop(child.wait());
    })?;
    let mut vars = piron_process::parse_login_env(&out).unwrap_or_default();
    vars.retain(|(name, _)| !SKIP.iter().any(|skip| name == skip));
    if !vars.iter().any(|(name, _)| name == "PATH") {
        bail!("{} printed no environment", shell.display());
    }
    Ok(vars)
}

fn read_shell(child: &mut Child, shell: &Path) -> Result<Vec<u8>> {
    let mut stdout = child.stdout.take().context("the shell has no stdout")?;
    // Poll on this thread rather than spawning a reader thread so no background
    // thread can still be alive when `adopt_login_env` calls `set_var`.
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    let deadline = Instant::now() + TIMEOUT;
    let remaining = || {
        deadline
            .checked_duration_since(Instant::now())
            .with_context(|| {
                format!(
                    "{} didn't answer in {}s",
                    shell.display(),
                    TIMEOUT.as_secs()
                )
            })
    };
    loop {
        let mut fds = [PollFd::new(stdout.as_fd(), PollFlags::POLLIN)];
        match poll(&mut fds, PollTimeout::try_from(remaining()?)?) {
            Ok(0) | Err(nix::errno::Errno::EINTR) => continue,
            Err(e) => return Err(e).context("reading shell environment"),
            Ok(_) => {}
        }
        match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e).context("reading shell environment"),
        }
    }
    while child.try_wait()?.is_none() {
        std::thread::sleep(remaining()?.min(Duration::from_millis(20)));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::PathBuf;

    use super::augmented_path;

    #[test]
    fn augmented_path_appends_missing_user_bins_without_duplicating() {
        let out = augmented_path(
            Some(OsStr::new("/usr/bin:/bin")),
            None,
            None,
            None,
            Some(OsStr::new("/Users/alice")),
        )
        .expect("appended user bin folders");
        let parts: Vec<PathBuf> = std::env::split_paths(&out).collect();
        assert_eq!(
            parts,
            vec![
                PathBuf::from("/usr/bin"),
                PathBuf::from("/bin"),
                PathBuf::from("/Users/alice/.local/bin"),
                PathBuf::from("/Users/alice/.pi/agent/bin"),
                PathBuf::from("/Users/alice/.local/share/pi-node/current/bin"),
            ]
        );
        assert!(
            augmented_path(
                Some(&out),
                None,
                None,
                None,
                Some(OsStr::new("/Users/alice"))
            )
            .is_none()
        );
    }
}
