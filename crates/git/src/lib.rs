pub mod turns;

use std::path::Path;
use std::process::Stdio;

use tokio::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    pub worktree: bool,
    pub branch: Option<String>,
}

pub async fn checkout(cwd: &Path) -> Option<Checkout> {
    let (dirs, branch) = tokio::join!(
        git(
            cwd,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-dir",
                "--git-common-dir"
            ]
        ),
        // Unlike `rev-parse HEAD`, this names a branch with no commits yet.
        git(cwd, &["symbolic-ref", "--quiet", "--short", "HEAD"]),
    );
    let dirs = dirs?;
    let mut dirs = dirs.lines();
    let worktree = dirs.next()? != dirs.next()?;
    Some(Checkout {
        worktree,
        branch: branch.map(|branch| branch.trim().to_owned()),
    })
}

async fn git(cwd: &Path, args: &[&str]) -> Option<String> {
    let out = git_command(cwd).args(args).output().await.ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

/// Git in `cwd`, ignoring any repository the environment names.
fn git_command(cwd: &Path) -> Command {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    cmd.arg("-C")
        .arg(cwd)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    cmd
}

/// Keep only the best matches, even when the checkout has millions of files.
pub async fn search_files(cwd: &Path, query: &str) -> anyhow::Result<Vec<String>> {
    use nucleo_matcher::{
        Config, Matcher, Utf32Str,
        pattern::{Atom, AtomKind, CaseMatching, Normalization},
    };
    use std::cmp::Reverse;
    use std::collections::BTreeSet;
    use tokio::io::{AsyncBufReadExt, BufReader};

    let mut child = git_command(cwd)
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut paths = BufReader::new(child.stdout.take().expect("piped stdout")).split(0);
    let query = Atom::new(
        query,
        CaseMatching::Ignore,
        Normalization::Smart,
        AtomKind::Fuzzy,
        false,
    );
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let mut chars = Vec::new();
    let mut best = BTreeSet::new();
    while let Some(bytes) = paths.next_segment().await? {
        let Ok(path) = String::from_utf8(bytes) else {
            continue;
        };
        if path.contains(char::is_control) {
            continue;
        }
        let Some(score) = query.score(Utf32Str::new(&path, &mut chars), &mut matcher) else {
            continue;
        };
        let entry = (Reverse(score), path.len(), path);
        if best.len() < 40 || best.last().is_some_and(|last| entry < *last) {
            best.insert(entry);
            if best.len() > 40 {
                best.pop_last();
            }
        }
    }
    if !child.wait().await?.success() {
        anyhow::bail!("Couldn't list files in this Git repository");
    }
    Ok(best.into_iter().map(|(_, _, path)| path).collect())
}
