#[cfg(unix)]
use std::path::PathBuf;

/// launchd may not set SHELL. Read the login shell from the user database.
#[cfg(unix)]
pub fn login_shell() -> PathBuf {
    use nix::unistd::{Uid, User};

    User::from_uid(Uid::current())
        .ok()
        .flatten()
        .map(|user| user.shell)
        .filter(|shell| !shell.as_os_str().is_empty())
        .unwrap_or_else(|| "/bin/zsh".into())
}

/// GUI sessions may not include Pi's installer directories on PATH.
#[cfg(unix)]
pub fn find_pi() -> Option<PathBuf> {
    if let Ok(pi) = which::which_global("pi") {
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
