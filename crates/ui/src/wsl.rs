use std::os::windows::process::CommandExt;
use std::process::Output;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::process::Command;
use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;

use crate::setup::{PiInfo, Status, parse_version};

// Both windows and the reconnect loop must use the same distribution for the
// lifetime of the app, even if the user changes WSL's default mid-install.
static DISTRIBUTION: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn distribution() -> Option<&'static str> {
    DISTRIBUTION.get().map(String::as_str)
}

fn wsl() -> Command {
    let mut command = Command::from(rune::process::command("wsl.exe"));
    command.kill_on_drop(true);
    command
}

pub fn command() -> Result<Command> {
    let mut command = wsl();
    command.args([
        "--distribution",
        distribution().context("Choose a WSL distribution first")?,
    ]);
    Ok(command)
}

fn detail(output: &Output) -> String {
    let bytes = if output.stderr.is_empty() {
        &output.stdout
    } else {
        &output.stderr
    };
    decode(bytes)
}

fn decode(bytes: &[u8]) -> String {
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

/// Map both mounted drives and Linux folders through the engine's distribution.
pub async fn windows_folder(path: &str) -> Result<std::path::PathBuf> {
    if crate::native_windows() {
        return Ok(path.into());
    }
    let output = command()?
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

pub async fn distributions() -> Result<Vec<String>> {
    let output = tokio::time::timeout(
        Duration::from_secs(30),
        wsl().args(["--list", "--quiet"]).output(),
    )
    .await
    .context("Listing WSL distributions timed out")?;
    let output = match output {
        Ok(output) => output,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    if !output.status.success() {
        bail!("{}", detail(&output));
    }
    Ok(decode(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

pub async fn inspect(preferred: Option<&str>) -> Result<Status> {
    if let Some(name) = distribution() {
        return probe(name).await;
    }
    let names = match distributions().await {
        Ok(names) => names,
        Err(error) => return Ok(Status::NeedsWsl(error.to_string())),
    };
    if names.is_empty() {
        return Ok(Status::NeedsWsl(String::new()));
    }
    if let Some(name) = preferred.filter(|name| names.iter().any(|n| n == name)) {
        return probe(name).await;
    }
    if names.len() == 1 && preferred.is_none() {
        return probe(&names[0]).await;
    }
    Ok(Status::ChooseWsl(names))
}

pub async fn probe(name: &str) -> Result<Status> {
    let script = r#"
set -eu
piron="$HOME/.local/bin/piron"
if [ "$("$piron" --version 2>/dev/null || true)" != "$1" ]; then
    echo engine
else
    pi=$("$piron" pi-setup find)
    if [ -n "$pi" ]; then echo ready; else echo pi; fi
fi
"#;
    let output = tokio::time::timeout(
        Duration::from_secs(30),
        wsl()
            .args([
                "--distribution",
                name,
                "--cd",
                "~",
                "--exec",
                "sh",
                "-c",
                script,
                "sh",
                crate::VERSION,
            ])
            .output(),
    )
    .await
    .context(
        "WSL didn't answer within 30 seconds. Finish setting up its Linux user, then try again",
    )??;
    if !output.status.success() {
        return Ok(Status::NeedsWsl(detail(&output)));
    }
    let status = match std::str::from_utf8(&output.stdout)?.trim() {
        "engine" => return Ok(Status::NeedsEngine(name.to_owned())),
        "pi" => Status::NeedsPi(Some(name.to_owned())),
        "ready" => Status::Ready,
        _ => bail!("unexpected WSL setup response"),
    };
    if DISTRIBUTION.get_or_init(|| name.to_owned()) != name {
        bail!("Restart Piron to change WSL distributions");
    }
    Ok(status)
}

pub async fn inspect_pi() -> Result<Option<PiInfo>> {
    let mut cmd = command()?;
    let output = tokio::time::timeout(
        Duration::from_secs(30),
        cmd.args([
            "--cd",
            "~",
            "--exec",
            "sh",
            "-c",
            r#"exec "$HOME/.local/bin/piron" pi-setup version"#,
        ])
        .output(),
    )
    .await
    .context("checking pi in WSL timed out")??;
    if !output.status.success() {
        bail!("couldn't check pi in WSL: {}", detail(&output));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let Some((path, version)) = text.split_once('\n') else {
        if text.is_empty() {
            return Ok(None);
        }
        bail!("pi --version printed no version");
    };
    Ok(Some(PiInfo {
        version: parse_version(version).context("pi --version printed no version")?,
        location: format!("{} · {}", distribution().unwrap(), path.trim()),
    }))
}

pub async fn install(distribution: &str) -> Result<Status> {
    // WSL can't rely on access to the MSIX installation under WindowsApps.
    // Open the matching archive in the Windows process and send it over stdin.
    let distro = ["--distribution", distribution, "--cd", "~", "--exec"];
    let output = tokio::time::timeout(
        Duration::from_secs(30),
        wsl().args(distro).args(["uname", "-m"]).output(),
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
        wsl()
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
    match probe(distribution).await? {
        Status::NeedsEngine(_) => {
            bail!("The installed engine doesn't match this version of Piron.")
        }
        status => Ok(status),
    }
}

pub fn pi_setup(action: &str) -> Result<Command> {
    let mut cmd = command()?;
    cmd.args([
        "--cd",
        "~",
        "--exec",
        "sh",
        "-c",
        include_str!("../../../scripts/wsl-pi-setup.sh"),
        "sh",
        action,
    ]);
    Ok(cmd)
}

pub fn open_terminal() -> Result<()> {
    // A visible Linux shell lets the user install pi and sign in themselves.
    std::process::Command::new("wsl.exe")
        .args([
            "--distribution",
            distribution().context("Choose a WSL distribution first")?,
        ])
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .context("opening the WSL terminal")?;
    Ok(())
}

/// Resolve paths once per scan, without installing Piron or changing the active environment.
pub async fn import_peer(name: &str) -> Result<serde_json::Value> {
    use serde_json::json;
    // SAFETY: GetLogicalDrives takes no pointers or handles.
    let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
    let drives = ('a'..='z')
        .enumerate()
        .filter(|(i, _)| mask & (1 << i) != 0)
        .map(|(_, letter)| letter.to_string());
    let script = r#"
printf '%s\n' "$HOME" "$CLAUDE_CONFIG_DIR" "$CODEX_HOME"
for d do
    mount=$(wslpath -u "$d:\\" 2>/dev/null) || continue
    printf '%s%s\n' "$d" "$mount"
done
"#;
    let output = tokio::time::timeout(
        Duration::from_secs(15),
        wsl()
            .args([
                "--distribution",
                name,
                "--cd",
                "~",
                "--exec",
                "sh",
                "-c",
                script,
                "sh",
            ])
            .args(drives)
            .output(),
    )
    .await
    .context("WSL didn't answer within 15 seconds")??;
    if !output.status.success() {
        bail!("{}", detail(&output));
    }
    let stdout = std::str::from_utf8(&output.stdout)?;
    let mut lines = stdout.lines();
    let home = lines.next().context("Missing WSL home folder")?;
    let claude = lines.next().context("Missing Claude folder")?;
    let codex = lines.next().context("Missing Codex folder")?;
    let drives: Vec<_> = lines
        .filter_map(|line| {
            let (drive, mount) = line.split_at_checked(1)?;
            (drive.as_bytes()[0].is_ascii_alphabetic() && mount.starts_with('/') && mount.len() > 1)
                .then_some((drive, mount.trim_end_matches('/')))
        })
        .collect();
    let mapping = json!({"distribution": name, "drives": drives});
    if crate::native_windows() {
        let dir = |value: &str, default: &str| {
            if value.starts_with('/') {
                value.to_owned()
            } else {
                format!("{home}/{default}")
            }
        };
        Ok(json!({"homeDir": home, "claudeDir": dir(claude, ".claude"),
            "codexDir": dir(codex, ".codex"), "mapping": mapping}))
    } else {
        let home = std::env::home_dir().context("Missing Windows profile")?;
        let dir = |key: &str, default: &str| {
            std::env::var_os(key)
                .map(std::path::PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(default))
        };
        Ok(
            json!({"homeDir": home, "claudeDir": dir("CLAUDE_CONFIG_DIR", ".claude"),
            "codexDir": dir("CODEX_HOME", ".codex"), "mapping": mapping}),
        )
    }
}
