mod group;
pub use group::Group;
#[cfg(unix)]
pub use group::kill_group;
#[cfg(windows)]
pub mod windows;

#[cfg(unix)]
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
#[cfg(unix)]
use std::process::{Command, Stdio};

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

/// GUI sessions may not include Pi's installer directories on PATH.
#[cfg(unix)]
pub fn find_pi() -> Option<PathBuf> {
    if let Ok(mut candidates) = which::which_all_global("pi")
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
