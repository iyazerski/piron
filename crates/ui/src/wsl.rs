use std::os::windows::process::CommandExt;
use std::process::{Output, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use windows_sys::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};

use crate::setup::{InstallError, PiInfo, Status, parse_version};

const PI_INSTALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);

const FIND_PI_SNIPPET: &str = r#"
find_pi() {
    agent_dir="${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}"
    for candidate in \
        "$agent_dir/bin/pi" \
        "$HOME/.pi/agent/bin/pi" \
        "$HOME/.local/bin/pi" \
        "$HOME/.bun/bin/pi" \
        "$HOME/.npm-global/bin/pi" \
        "/opt/homebrew/bin/pi" \
        "/usr/local/bin/pi"; do
        if [ -x "$candidate" ]; then
            printf '%s\n' "$candidate"
            return 0
        fi
    done
    if found=$("${SHELL:-/bin/sh}" -ilc 'command -v pi' </dev/null 2>/dev/null) && [ -n "$found" ] && [ -x "$found" ]; then
        case "$(wslpath -w "$found" 2>/dev/null || true)" in
            [A-Za-z]:\\*) ;;
            *) printf '%s\n' "$found"; return 0 ;;
        esac
    fi
    return 1
}
"#;

fn command() -> Command {
    let mut command = Command::new("wsl.exe");
    command.creation_flags(CREATE_NO_WINDOW).kill_on_drop(true);
    command
}

fn detail(output: &Output) -> String {
    let bytes = if output.stderr.is_empty() {
        &output.stdout
    } else {
        &output.stderr
    };
    if bytes.contains(&0) {
        String::from_utf16_lossy(
            &bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect::<Vec<_>>(),
        )
        .trim_start_matches('\u{feff}')
        .trim()
        .to_owned()
    } else {
        String::from_utf8_lossy(bytes).trim().to_owned()
    }
}

pub async fn inspect() -> Result<Status> {
    let script = format!(
        "set -eu\n{FIND_PI_SNIPPET}\n{}",
        r#"
printf '%s\n' "$WSL_DISTRO_NAME"
if [ "$("$HOME/.local/bin/piron" --version 2>/dev/null || true)" != "$1" ]; then
    echo engine
elif find_pi >/dev/null; then
    echo ready
else
    echo pi
fi
"#
    );
    let output = tokio::time::timeout(
        Duration::from_secs(30),
        command()
            .args([
                "--cd",
                "~",
                "--exec",
                "sh",
                "-c",
                &script,
                "sh",
                crate::VERSION,
            ])
            .output(),
    )
    .await
    .context(
        "WSL didn't answer within 30 seconds. Finish setting up its Linux user, then try again",
    )?;
    let output = match output {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Status::NeedsWsl(String::new()));
        }
        Err(error) => return Err(error).context("checking WSL"),
    };
    if !output.status.success() {
        return Ok(Status::NeedsWsl(detail(&output)));
    }
    let text = String::from_utf8(output.stdout).context("reading WSL's response")?;
    let mut lines = text.lines();
    let distribution = lines
        .next()
        .filter(|s| !s.is_empty())
        .context("WSL didn't name its distribution")?
        .to_owned();
    match lines.next() {
        Some("engine") => Ok(Status::NeedsEngine(distribution)),
        Some("pi") => Ok(Status::NeedsPi(Some(distribution))),
        Some("ready") => Ok(Status::Ready),
        _ => bail!("unexpected WSL setup response"),
    }
}

pub async fn inspect_pi() -> Result<Option<PiInfo>> {
    let script = format!(
        "set -eu\n{FIND_PI_SNIPPET}\n{}",
        r#"
printf '%s\n' "$WSL_DISTRO_NAME"
if PIRON_PI=$(find_pi); then
    printf '%s\n' "$PIRON_PI"
    export PIRON_PI
    "$PIRON_PI" --version 2>/dev/null || "${SHELL:-/bin/sh}" -ilc 'exec "$PIRON_PI" --version' </dev/null
fi
"#
    );
    let output = tokio::time::timeout(
        Duration::from_secs(30),
        command()
            .args(["--cd", "~", "--exec", "sh", "-c", &script])
            .output(),
    )
    .await
    .context("checking pi in WSL timed out")?
    .context("checking pi in WSL")?;
    if !output.status.success() {
        bail!("couldn't check pi in WSL: {}", detail(&output));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.splitn(3, '\n');
    let distribution = lines.next().unwrap_or("").trim();
    let Some(path) = lines.next().map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let version = lines
        .next()
        .and_then(parse_version)
        .context("pi --version printed no version")?;
    let location = if distribution.is_empty() {
        path.to_owned()
    } else {
        format!("{distribution} · {path}")
    };
    Ok(Some(PiInfo { version, location }))
}

pub async fn install(distribution: &str) -> Result<Status> {
    let exe = std::env::current_exe().context("finding Piron")?;
    let assets = exe.parent().context("finding Piron's folder")?.join("wsl");
    let assets = assets
        .to_str()
        .context("the installation path isn't Unicode")?;
    let mut child = command()
        .args([
            "--distribution",
            distribution,
            "--cd",
            "~",
            "--exec",
            "sh",
            "-c",
            r#"assets=$(wslpath -a -u "$1") && exec sh -s -- "$assets" "$2""#,
            "sh",
            assets,
            crate::VERSION,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting engine setup in WSL")?;
    let mut stdin = child.stdin.take().context("opening WSL setup input")?;
    stdin
        .write_all(include_bytes!("../../../scripts/wsl-install.sh"))
        .await?;
    drop(stdin);
    let output = tokio::time::timeout(Duration::from_secs(180), child.wait_with_output())
        .await
        .context("engine setup took too long. Check WSL, then try again")??;
    if !output.status.success() {
        bail!("couldn't install the engine: {}", detail(&output));
    }
    inspect().await
}

pub async fn install_pi(distribution: Option<&str>) -> std::result::Result<PiInfo, InstallError> {
    run_pi_setup(
        distribution,
        include_bytes!("../../../scripts/pi-install.sh"),
        "pi's installer",
    )
    .await
}

pub async fn update_pi() -> std::result::Result<PiInfo, InstallError> {
    // A login shell puts npm or Bun on PATH for a pi they installed. pi's path goes in the
    // environment, which fish reads like sh, unlike positional arguments.
    let script = format!(
        "set -eu\n{FIND_PI_SNIPPET}\n{}",
        r#"
if ! PIRON_PI=$(find_pi); then
    echo "Piron couldn't find pi to update." >&2
    exit 1
fi
export PIRON_PI
exec "${SHELL:-/bin/sh}" -ilc 'exec "$PIRON_PI" update --self' </dev/null
"#
    );
    run_pi_setup(None, script.as_bytes(), "pi update").await
}

async fn run_pi_setup(
    distribution: Option<&str>,
    script: &[u8],
    what: &str,
) -> std::result::Result<PiInfo, InstallError> {
    let mut cmd = command();
    if let Some(distro) = distribution {
        cmd.args(["--distribution", distro]);
    }
    let mut child = cmd
        .args(["--cd", "~", "--exec", "sh", "-s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| InstallError {
            message: format!("starting {what} in WSL: {e}"),
            log: None,
        })?;
    let mut stdin = child.stdin.take().ok_or_else(|| InstallError {
        message: format!("opening {what} input in WSL"),
        log: None,
    })?;
    if let Err(e) = stdin.write_all(script).await {
        return Err(InstallError {
            message: format!("sending {what} script to WSL: {e}"),
            log: None,
        });
    }
    drop(stdin);
    let output = tokio::time::timeout(PI_INSTALL_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| InstallError {
            message: format!(
                "{what} took over {} minutes",
                PI_INSTALL_TIMEOUT.as_secs() / 60
            ),
            log: None,
        })?
        .map_err(|e| InstallError {
            message: format!("running {what} in WSL: {e}"),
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
            Some(code) => format!("{what} failed in WSL (exit code {code})"),
            None => format!("{what} was stopped in WSL"),
        };
        return Err(InstallError {
            message,
            log: (!log.trim().is_empty()).then_some(log),
        });
    }
    match inspect_pi().await {
        Ok(Some(info)) => Ok(info),
        Ok(None) => Err(InstallError {
            message: format!("{what} finished in WSL, but Piron couldn't find pi afterwards."),
            log: None,
        }),
        Err(e) => Err(InstallError {
            message: format!("{what} finished in WSL, but checking pi's version failed: {e:#}"),
            log: None,
        }),
    }
}

pub fn install_wsl() -> Result<()> {
    std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            "Start-Process wsl.exe -Verb RunAs -ArgumentList '--install'",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .context("opening Windows' WSL installer")?;
    Ok(())
}

pub fn open_terminal() -> Result<()> {
    // A visible Linux shell lets the user install pi and sign in themselves.
    std::process::Command::new("wsl.exe")
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .context("opening the WSL terminal")?;
    Ok(())
}
