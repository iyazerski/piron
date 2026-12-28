//! launchd, and on Linux whatever ran `piron connect`, gives a bare environment; import the
//! login shell's tool paths, API keys and proxy settings.

#[cfg(target_os = "linux")]
use std::ffi::OsStr;
use std::ffi::OsString;
use std::io::Read;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};

use piron_process::LOGIN_SHELL_TIMEOUT;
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
    if let Some(path) = piron_process::tool_path(&[]) {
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
                return Err(piron_process::pi_installer().exec().into());
            }
        }
        Some("update") => {
            let pi = pi.context("Piron couldn't find pi to update.")?;
            return Err(Command::new(pi)
                .args(piron_process::PI_UPDATE_ARGS)
                .exec()
                .into());
        }
        _ => bail!("expected pi-setup find, version, install or update"),
    }
    Ok(())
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
    // Shell startup files must not change the launcher's choice of Piron instance.
    vars.retain(|(name, _)| {
        !name.as_encoded_bytes().starts_with(b"PIRON_") && !SKIP.iter().any(|skip| name == skip)
    });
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
    let deadline = Instant::now() + LOGIN_SHELL_TIMEOUT;
    let remaining = || {
        deadline
            .checked_duration_since(Instant::now())
            .with_context(|| {
                format!(
                    "{} didn't answer in {}s",
                    shell.display(),
                    LOGIN_SHELL_TIMEOUT.as_secs()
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
