//! Keep the launchd plist outside LaunchAgents: only openAtLogin may persist across logins.

#[cfg(feature = "desktop")]
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail};
#[cfg(feature = "desktop")]
use serde::Serialize;

const LABEL: &str = "dev.iyazerski.piron.engine";

#[cfg(feature = "desktop")]
fn log_path(home: &Path) -> PathBuf {
    home.join("Library/Logs/Piron/engine.log")
}

#[cfg(feature = "desktop")]
pub fn needs_replace(home: &Path, state_dir: &Path) -> Result<bool> {
    let xml = plist_xml(home)?;
    let path = state_dir.join("engine.plist");
    Ok(std::fs::read(&path).map_or(true, |old| old != xml))
}

#[cfg(feature = "desktop")]
pub fn start(home: &Path, state_dir: &Path) -> Result<()> {
    let log = log_path(home);
    if let Some(dir) = log.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let xml = plist_xml(home)?;
    let path = state_dir.join("engine.plist");
    let changed = std::fs::read(&path).map_or(true, |old| old != xml);
    if changed {
        std::fs::create_dir_all(state_dir)
            .with_context(|| format!("creating {}", state_dir.display()))?;
        // If bootout fails, the next start must still see the old job as outdated.
        let pending = state_dir.join("engine.plist.new");
        std::fs::write(&pending, xml).with_context(|| format!("writing {}", pending.display()))?;
        stop()?;
        std::fs::rename(&pending, &path)
            .with_context(|| format!("replacing {}", path.display()))?;
    } else if loaded() {
        return launchctl(&["kickstart", &target()]);
    }
    launchctl(&["bootstrap", &domain(), &path.to_string_lossy()])
}

#[cfg(feature = "desktop")]
fn plist_xml(home: &Path) -> Result<Vec<u8>> {
    let exe = std::env::current_exe().context("finding the piron binary")?;
    let log = log_path(home);
    let job = Job {
        label: LABEL,
        program_arguments: vec![exe.to_string_lossy().into_owned(), "engine".into()],
        keep_alive: KeepAlive {
            successful_exit: false,
        },
        throttle_interval: 30,
        standard_out_path: log.clone(),
        standard_error_path: log,
        environment_variables: Env {
            piron_build: piron_engine::VERSION,
        },
    };
    let mut xml = Vec::new();
    plist::to_writer_xml(&mut xml, &job).context("writing the engine's job")?;
    Ok(xml)
}

pub fn stop() -> Result<bool> {
    if !loaded() {
        return Ok(false);
    }
    unload()?;
    Ok(true)
}

fn loaded() -> bool {
    launchctl(&["print", &target()]).is_ok()
}

/// Wait after bootout: bootstrap fails until launchd actually releases the label.
fn unload() -> Result<()> {
    drop(launchctl(&["bootout", &target()]));
    for _ in 0..100 {
        if !loaded() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!("launchd didn't stop {} in 10 s", target())
}

#[cfg(feature = "desktop")]
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Job {
    label: &'static str,
    program_arguments: Vec<String>,
    keep_alive: KeepAlive,
    throttle_interval: u32,
    standard_out_path: PathBuf,
    standard_error_path: PathBuf,
    environment_variables: Env,
}

/// Record the version so replacing the binary at the same path still restarts the job.
#[cfg(feature = "desktop")]
#[derive(Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
struct Env {
    piron_build: &'static str,
}

/// Restart after a crash, but not after the clean exit SIGTERM brings.
#[cfg(feature = "desktop")]
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct KeepAlive {
    successful_exit: bool,
}

fn target() -> String {
    format!("{}/{LABEL}", domain())
}

fn domain() -> String {
    // SAFETY: `getuid` has no preconditions and can't fail.
    format!("gui/{}", unsafe { libc::getuid() })
}

fn launchctl(args: &[&str]) -> Result<()> {
    let out = Command::new("/bin/launchctl")
        .args(args)
        .output()
        .context("running launchctl")?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("launchctl {}: {}", args.join(" "), stderr.trim());
    }
    Ok(())
}
