// A GUI app on Windows, which opens no console window.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod agent;
#[cfg(target_os = "linux")]
mod connect;
mod engine;
#[cfg(unix)]
mod shell;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};

#[cfg(target_os = "macos")]
const USAGE: &str = "usage: piron [--hidden]\n       piron engine\n       piron uninstall";
#[cfg(target_os = "linux")]
const USAGE: &str = "usage: piron [--hidden]\n       piron engine\n       piron connect";
#[cfg(windows)]
const USAGE: &str = "usage: piron [--hidden]\n       piron engine";

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let result = match (args.next().as_deref(), args.next()) {
        #[cfg(target_os = "linux")]
        (Some(arg), Some(action)) if arg == "pi-setup" && args.next().is_none() => {
            // SAFETY: as for engine startup, there are no other threads yet.
            unsafe { shell::adopt_login_env() };
            shell::pi_setup(&action)
        }
        #[cfg(feature = "desktop")]
        (None, None) => app(false),
        #[cfg(feature = "desktop")]
        (Some(arg), None) if arg == "--hidden" => app(true),
        (Some(arg), None) if arg == "--version" => {
            println!(
                "{}",
                option_env!("PIRON_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
            );
            Ok(())
        }
        #[cfg(windows)]
        (Some(arg), None) if arg == "engine" => {
            state_dir().and_then(|dir| engine::run(dir.join("native")))
        }
        #[cfg(unix)]
        // The state folder comes first, so the login shell can't move it away from
        // where `piron connect` looks.
        (Some(arg), None) if arg == "engine" => state_dir().and_then(|dir| {
            // SAFETY: the engine's runtime, and so its threads, start after.
            unsafe { shell::adopt_login_env() };
            engine::run(dir)
        }),
        #[cfg(target_os = "linux")]
        (Some(arg), None) if arg == "connect" => state_dir().and_then(|dir| connect::run(&dir)),
        #[cfg(target_os = "macos")]
        (Some(arg), None) if arg == "uninstall" => uninstall(),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("piron: {e:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(feature = "desktop")]
fn app(hidden: bool) -> Result<()> {
    let state_dir = state_dir()?;
    // Outside the bundle, or with a development folder, you run the engine yourself.
    // Elsewhere the app reaches the engine through `piron connect`, which starts it.
    #[cfg(target_os = "macos")]
    let start_engine: Option<piron_ui::EngineStart> = {
        let exe = std::env::current_exe().context("finding the piron binary")?;
        if let Some(bundle) = engine::bundle_of(&exe)
            && !piron_ui::is_ephemeral_bundle(bundle)
            && std::env::var_os("PIRON_DIR").is_none()
        {
            let (home, state_dir) = (home()?, state_dir.clone());
            let replacing = agent::needs_replace(&home, &state_dir)?;
            let run = std::sync::Arc::new(move || agent::start(&home, &state_dir));
            Some(piron_ui::EngineStart { replacing, run })
        } else {
            None
        }
    };
    #[cfg(not(target_os = "macos"))]
    let start_engine = None;
    piron_ui::run(piron_ui::Opts {
        state_dir,
        hidden,
        start_engine,
    })
}

#[cfg(target_os = "macos")]
fn uninstall() -> Result<()> {
    let stopped = agent::stop()?;
    let item = piron_engine::login::path(&home()?);
    let removed = match std::fs::remove_file(&item) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e).with_context(|| format!("removing {}", item.display())),
    };
    println!(
        "{} {}",
        if stopped {
            "The engine stopped."
        } else {
            "The engine wasn't running."
        },
        if removed {
            "Piron won't open at login."
        } else {
            "Piron wasn't set to open at login."
        }
    );
    Ok(())
}

#[cfg(windows)]
fn home() -> Result<PathBuf> {
    std::env::home_dir().context("finding the Windows user profile")
}

#[cfg(unix)]
fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("HOME").context("HOME isn't set")?,
    ))
}

fn state_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("PIRON_DIR") {
        return Ok(PathBuf::from(dir));
    }
    #[cfg(target_os = "macos")]
    let dir = home()?.join("Library/Application Support/Piron");
    #[cfg(target_os = "linux")]
    let dir = match std::env::var_os("XDG_STATE_HOME").map(PathBuf::from) {
        Some(state) if state.is_absolute() => state,
        _ => home()?.join(".local/state"),
    }
    .join("piron");
    #[cfg(windows)]
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA isn't set")?)
        .join("Piron");
    Ok(dir)
}
