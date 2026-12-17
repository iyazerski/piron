use std::os::windows::process::CommandExt;
use std::process::Output;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::process::Command;
use windows_sys::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};

use crate::setup::{PiInfo, Status, parse_version};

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

/// Map both mounted drives and Linux folders through the engine's default distribution.
pub async fn windows_folder(path: &str) -> Result<std::path::PathBuf> {
    let output = command()
        .args(["--exec", "wslpath", "-w", path])
        .output()
        .await?;
    if !output.status.success() {
        bail!("{}", detail(&output));
    }
    let path = String::from_utf8(output.stdout)?;
    let folder = std::path::PathBuf::from(path.trim_end_matches(['\r', '\n']));
    if !folder.is_absolute() || !tokio::fs::metadata(&folder).await?.is_dir() {
        bail!("Expected a project folder");
    }
    Ok(folder)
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
    // WSL can't rely on access to the MSIX installation under WindowsApps.
    // Open the matching archive in the Windows process and send it over stdin.
    let distro = ["--distribution", distribution, "--cd", "~", "--exec"];
    let output = tokio::time::timeout(
        Duration::from_secs(30),
        command().args(distro).args(["uname", "-m"]).output(),
    )
    .await
    .context("checking WSL architecture timed out")??;
    if !output.status.success() {
        bail!("checking WSL architecture: {}", detail(&output));
    }
    let arch = match std::str::from_utf8(&output.stdout)?.trim() {
        arch @ ("x86_64" | "aarch64") => arch,
        other => bail!("unsupported WSL architecture: {other}"),
    };
    let exe = std::env::current_exe().context("finding Piron")?;
    let archive = exe
        .parent()
        .context("finding Piron's folder")?
        .join(format!("wsl/piron-engine-linux-{arch}.tar.gz"));
    let file = std::fs::File::open(archive).context("opening the bundled WSL engine")?;
    let output = tokio::time::timeout(
        Duration::from_secs(180),
        command()
            .args(distro)
            .args([
                "sh",
                "-c",
                include_str!("../../../scripts/wsl-install.sh"),
                "sh",
                crate::VERSION,
            ])
            .stdin(file)
            .output(),
    )
    .await
    .context("engine setup took too long. Check WSL, then try again")??;
    if !output.status.success() {
        bail!("couldn't install the engine: {}", detail(&output));
    }
    inspect().await
}

pub fn pi_shell(distribution: Option<&str>) -> Command {
    let mut cmd = command();
    if let Some(distro) = distribution {
        cmd.args(["--distribution", distro]);
    }
    cmd.args(["--cd", "~", "--exec", "sh", "-s"]);
    cmd
}

pub fn pi_update_script() -> String {
    // A login shell puts npm or Bun on PATH for a pi they installed. pi's path goes in the
    // environment, which fish reads like sh, unlike positional arguments.
    format!(
        "set -eu\n{FIND_PI_SNIPPET}\n{}",
        r#"
if ! PIRON_PI=$(find_pi); then
    echo "Piron couldn't find pi to update." >&2
    exit 1
fi
export PIRON_PI
exec "${SHELL:-/bin/sh}" -ilc 'exec "$PIRON_PI" update --self' </dev/null
"#
    )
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
