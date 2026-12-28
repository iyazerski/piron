mod group;
pub use group::Group;
#[cfg(unix)]
pub use group::kill_group;
#[cfg(windows)]
pub mod windows;

#[cfg(unix)]
use std::ffi::{OsStr, OsString};
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
#[cfg(unix)]
use std::process::{Command, Stdio};

/// An explicit development root keeps Piron separate from the installed app.
pub fn state_dir_override() -> Option<PathBuf> {
    std::env::var_os("PIRON_DIR").map(PathBuf::from)
}

#[cfg(unix)]
pub const LOGIN_SHELL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Sets the environment apart from whatever the shell's startup files print.
#[cfg(unix)]
const ENV_MARK: &str = "_PIRON_ENV_";

/// launchd may not set SHELL. Read the login shell from the user database.
#[cfg(unix)]
fn login_shell() -> PathBuf {
    use nix::unistd::{Uid, User};

    User::from_uid(Uid::current())
        .ok()
        .flatten()
        .map(|user| user.shell)
        .filter(|shell| !shell.as_os_str().is_empty())
        .unwrap_or_else(|| "/bin/zsh".into())
}

/// Prints the login shell's environment, for `parse_login_env` to read.
#[cfg(unix)]
pub fn login_env_command() -> Command {
    let mut command = Command::new(login_shell());
    // Interactive and login, so both `.zprofile` and `.zshrc` edits count.
    // `env` prints the same in every shell, fish's list `PATH` included.
    command
        .args(["-i", "-l", "-c"])
        .arg(format!(
            "printf '{ENV_MARK}'; /usr/bin/env -0; printf '{ENV_MARK}'"
        ))
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// The variables `login_env_command` printed. None if its output is cut short.
#[cfg(unix)]
pub fn parse_login_env(out: &[u8]) -> Option<Vec<(OsString, OsString)>> {
    use std::os::unix::ffi::OsStrExt;

    let mark = ENV_MARK.as_bytes();
    let find = |bytes: &[u8]| bytes.windows(mark.len()).position(|w| w == mark);
    let block = &out[find(out)? + mark.len()..];
    let block = &block[..find(block)?];
    let owned = |bytes| OsStr::from_bytes(bytes).to_owned();
    Some(
        block
            .split(|&b| b == 0)
            .filter_map(|var| {
                let eq = var.iter().position(|&b| b == b'=').filter(|&eq| eq > 0)?;
                Some((owned(&var[..eq]), owned(&var[eq + 1..])))
            })
            .collect(),
    )
}

#[cfg(windows)]
pub fn git_bash() -> Option<PathBuf> {
    let git = which::which_global("git.exe").ok()?;
    git.ancestors()
        .skip(2)
        .map(|root| root.join("bin/bash.exe"))
        .find(|path| path.is_file())
}

#[cfg(windows)]
pub fn find_pi() -> Option<PathBuf> {
    let agent = std::env::var_os("PI_CODING_AGENT_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".pi/agent")));
    ["pi.exe", "pi.cmd"].into_iter().find_map(|name| {
        which::which_global(name).ok().or_else(|| {
            agent
                .as_ref()
                .map(|dir| dir.join("bin").join(name))
                .filter(|path| path.is_file())
        })
    })
}

pub const PI_UPDATE_ARGS: [&str; 2] = ["update", "--self"];

#[cfg(unix)]
pub fn pi_installer() -> Command {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", include_str!("../../../scripts/pi-install.sh")]);
    command
}

/// Resolve managed directories against the login environment, including any shell overrides.
#[cfg(unix)]
pub fn tool_path(login: &[(OsString, OsString)]) -> Option<OsString> {
    let get = |key: &str| {
        login
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
            .or_else(|| std::env::var_os(key))
    };
    let current = get("PATH");
    augmented_path(
        current.as_deref(),
        get("XDG_BIN_HOME").as_deref(),
        get("XDG_DATA_HOME").as_deref(),
        get("PI_CODING_AGENT_DIR").as_deref(),
        get("HOME").as_deref(),
    )
    .or(current)
}

#[cfg(unix)]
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

/// GUI sessions may not include Pi's installer directories on PATH.
#[cfg(unix)]
pub fn find_pi() -> Option<PathBuf> {
    find_pi_in(std::env::var_os("PATH"))
}

#[cfg(unix)]
pub fn find_pi_in(path: Option<OsString>) -> Option<PathBuf> {
    if let Ok(mut candidates) = which::which_in_global("pi", path)
        && let Some(pi) = candidates.find(|path| {
            // WSL appends the Windows PATH. Skip Windows npm shims, even if they
            // appear before a Linux installation in the engine's search path.
            std::env::var_os("WSL_DISTRO_NAME").is_none()
                || !Command::new("wslpath")
                    .arg("-w")
                    .arg(path)
                    .output()
                    .is_ok_and(|out| out.stdout.get(1..3) == Some(b":\\"))
        })
    {
        return Some(pi);
    }
    let managed = std::env::var_os("PI_CODING_AGENT_DIR").map(|dir| PathBuf::from(dir).join("bin"));
    let home_dirs = std::env::home_dir().into_iter().flat_map(|home| {
        [".pi/agent/bin", ".local/bin", ".bun/bin", ".npm-global/bin"]
            .map(move |dir| home.join(dir))
    });
    managed
        .into_iter()
        .chain(home_dirs)
        .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from))
        .find_map(|dir| which::which(dir.join("pi")).ok())
}

/// Terminal output as plain text: no color codes, and of the lines a progress bar redraws with
/// `\r`, only the last.
pub fn plain(output: &str) -> String {
    anstream::adapter::strip_str(output)
        .to_string()
        .lines()
        .map(|line| {
            line.rsplit('\r')
                .find(|part| !part.is_empty())
                .unwrap_or("")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn plain_strips_ansi_and_progress_redraws() {
        assert_eq!(
            plain("\x1b[32mok\x1b[0m\nstep 1\rstep 2\r\ndone"),
            "ok\nstep 2\ndone"
        );
        assert_eq!(
            plain("\x1b]8;;https://example.com\x1b\\docs\x1b]8;;\x1b\\"),
            "docs"
        );
    }
}

#[cfg(all(test, unix))]
mod path_tests {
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
