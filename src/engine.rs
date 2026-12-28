use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use piron_engine::engine::{Config, Engine, SecretStore};
use piron_engine::server;
#[cfg(unix)]
use tokio::signal::unix::{SignalKind, signal};

#[cfg(not(target_os = "macos"))]
pub(crate) const LOCK_FILE: &str = "engine.lock";
const IDLE: Duration = Duration::from_secs(5 * 60);
const GRACE: Duration = Duration::from_secs(10);

#[tokio::main]
pub async fn run(state_dir: PathBuf) -> Result<()> {
    let home = crate::home()?;
    let agent_dir = std::env::var_os("PI_CODING_AGENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".pi/agent"));
    let exe = std::env::current_exe().context("finding the piron binary")?;
    let app = bundle_of(&exe)
        .filter(|_| piron_process::state_dir_override().is_none())
        .map(Path::to_owned);
    let extensions = extensions_dir(&exe)?;
    let speech = match bundle_of(&exe) {
        Some(app) => app.join("Contents/Helpers/sten"),
        None => extensions.with_file_name("sten"),
    };
    #[cfg(windows)]
    let speech = speech.with_extension("exe");
    let config = Config {
        pi: piron_process::find_pi().context("can't find pi: install it from https://pi.dev")?,
        sessions_dir: agent_dir.join("sessions"),
        state_dir,
        idle: IDLE,
        grace: GRACE,
        home,
        app,
        extensions,
        speech,
        #[cfg(target_os = "macos")]
        secrets: SecretStore::Keychain,
        #[cfg(not(target_os = "macos"))]
        secrets: SecretStore::File,
        gh: "gh".into(),
    };
    std::fs::create_dir_all(&config.state_dir)
        .with_context(|| format!("creating {}", config.state_dir.display()))?;
    // Only one engine may write the index. On Linux, piron connect also reads
    // the PID and version to replace an older engine after an upgrade.
    #[cfg(not(target_os = "macos"))]
    let _lock = {
        use std::io::Write;
        let path = config.state_dir.join(LOCK_FILE);
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .with_context(|| format!("opening {}", path.display()))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => anyhow::bail!("an engine is already running"),
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(e).with_context(|| format!("locking {}", path.display()));
            }
        }
        lock.set_len(0)
            .with_context(|| format!("truncating {}", path.display()))?;
        writeln!(&lock, "{}\n{}", std::process::id(), piron_engine::VERSION)
            .with_context(|| format!("writing {}", path.display()))?;
        lock
    };
    #[cfg(unix)]
    let socket = config.state_dir.join(piron_engine::ENGINE_SOCKET);
    #[cfg(unix)]
    let listener = server::bind(&socket)?;
    let engine = Engine::start(config).await?;
    tokio::spawn(piron_engine::agent_tools::ensure_search_tools(agent_dir));

    #[cfg(windows)]
    let served = server::serve_stdio(engine.clone()).await;
    #[cfg(unix)]
    let served = {
        let mut term = signal(SignalKind::terminate())?;
        let mut int = signal(SignalKind::interrupt())?;
        let served = tokio::select! {
            result = server::serve(engine.clone(), listener) => result,
            _ = term.recv() => Ok(()),
            _ = int.recv() => Ok(()),
        };
        // New clients get refused at once, rather than wait on a stopping engine.
        drop(std::fs::remove_file(&socket));
        served
    };
    served.and(engine.shutdown().await)
}

pub fn bundle_of(exe: &Path) -> Option<&Path> {
    exe.ancestors()
        .nth(3)
        .filter(|app| app.extension().is_some_and(|e| e == "app"))
}

/// pi's extensions that Piron ships: in the app bundle, under the install prefix on Linux
/// (`~/.local/bin/piron` has them in `~/.local/share/piron/pi`), or, for development
/// builds, in the target/pi folder the Makefile builds.
fn extensions_dir(exe: &Path) -> Result<PathBuf> {
    if let Some(bundle) = bundle_of(exe) {
        return Ok(bundle.join("Contents/Resources/pi"));
    }
    let dir = exe.parent().context("finding the binary's folder")?;
    #[cfg(windows)]
    if dir.join("pi").is_dir() {
        return Ok(dir.join("pi"));
    }
    if dir.ends_with("bin") {
        return Ok(dir.with_file_name("share/piron/pi"));
    }
    Ok(exe
        .ancestors()
        .nth(2)
        .context("finding the target folder")?
        .join("pi"))
}
