use std::io::ErrorKind;
#[cfg(unix)]
use std::os::unix::fs::symlink;
#[cfg(windows)]
use std::os::windows::fs::symlink_file as symlink;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Serialize;

/// pi's `loadContextFileFromDir` takes the first of these that is a file.
const NAMES: [&str; 5] = [
    "AGENTS.override.md",
    "AGENTS.md",
    "AGENTS.MD",
    "CLAUDE.md",
    "CLAUDE.MD",
];

const OTHERS: [(&str, &str); 3] = [
    ("Shared", ".agents/AGENTS.md"),
    ("Codex", ".codex/AGENTS.md"),
    ("Claude Code", ".claude/CLAUDE.md"),
];

/// Paths start with `~` for the home folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Instructions {
    pub path: String,
    pub target: Option<String>,
    pub content: Option<String>,
    pub others: Vec<Other>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Other {
    pub agent: &'static str,
    pub path: String,
}

fn find(agent_dir: &Path) -> Option<PathBuf> {
    NAMES
        .iter()
        .map(|name| agent_dir.join(name))
        .find(|path| path.is_file())
}

fn others(home: &Path) -> impl Iterator<Item = (&'static str, PathBuf)> {
    OTHERS
        .iter()
        .map(|&(agent, path)| (agent, home.join(path)))
        .filter(|(_, path)| path.is_file())
}

fn read_content(path: &Path) -> Result<String> {
    let mut content =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    if content.starts_with('\u{feff}') {
        content.remove(0);
    }
    Ok(content)
}

pub fn read(agent_dir: &Path, home: &Path) -> Result<Instructions> {
    let shown = |path: &Path| match path.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    };
    let Some(path) = find(agent_dir) else {
        return Ok(Instructions {
            path: shown(&agent_dir.join("AGENTS.md")),
            target: None,
            content: None,
            others: others(home)
                .map(|(agent, path)| Other {
                    agent,
                    path: shown(&path),
                })
                .collect(),
        });
    };
    let content = read_content(&path)?;
    let target = if path.symlink_metadata()?.is_symlink() {
        Some(shown(&std::fs::canonicalize(&path)?))
    } else {
        None
    };
    Ok(Instructions {
        path: shown(&path),
        target,
        content: Some(content),
        others: Vec::new(),
    })
}

/// Saves into the file a link points to, so the link and other agents reading it stay intact.
/// `expected` is the content the user started from, so edits made elsewhere aren't overwritten.
pub fn save(
    agent_dir: &Path,
    home: &Path,
    content: &str,
    expected: Option<&str>,
) -> Result<Instructions> {
    let current = find(agent_dir).map(std::fs::canonicalize).transpose()?;
    let previous = current.as_deref().map(read_content).transpose()?;
    if previous.as_deref() != expected {
        bail!("The instructions changed outside Piron. Discard your edits to load them.");
    }
    let file = match current {
        Some(path) => path,
        None => {
            let path = agent_dir.join("AGENTS.md");
            // find follows links, but the atomic rename would replace a dangling one.
            match path.symlink_metadata() {
                Ok(_) => bail!("{} already exists, but pi can't read it.", path.display()),
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            std::fs::create_dir_all(agent_dir)?;
            path
        }
    };
    piron_json_file::save_bytes(&file, content.as_bytes())?;
    read(agent_dir, home)
}

pub fn link(agent_dir: &Path, home: &Path, agent: &str) -> Result<Instructions> {
    if let Some(path) = find(agent_dir) {
        bail!("pi already has instructions at {}.", path.display());
    }
    let Some((_, other)) = others(home).find(|(name, _)| *name == agent) else {
        bail!("{agent} has no instructions to use.");
    };
    std::fs::create_dir_all(agent_dir)?;
    let path = agent_dir.join("AGENTS.md");
    match symlink(&other, &path) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            bail!("{} already exists, but pi can't read it.", path.display())
        }
        result => result.with_context(|| format!("linking {}", path.display()))?,
    }
    read(agent_dir, home)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_another_agents_file_and_saves_through_the_link() {
        let home = tempfile::tempdir().unwrap();
        let home = &std::fs::canonicalize(home.path()).unwrap();
        let agent = home.join(".pi/agent");
        let shared = home.join(".agents/AGENTS.md");
        std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
        std::fs::write(&shared, "Be brief.\n").unwrap();

        let none = read(&agent, home).unwrap();
        assert_eq!(none.content, None);
        assert_eq!(none.path, "~/.pi/agent/AGENTS.md");
        assert_eq!(
            none.others,
            [Other {
                agent: "Shared",
                path: "~/.agents/AGENTS.md".into()
            }]
        );
        assert!(link(&agent, home, "Codex").is_err());

        let linked = link(&agent, home, "Shared").unwrap();
        assert_eq!(linked.content.as_deref(), Some("Be brief.\n"));
        assert_eq!(linked.target.as_deref(), Some("~/.agents/AGENTS.md"));
        assert!(linked.others.is_empty());

        assert!(save(&agent, home, "Stale.\n", Some("Old.\n")).is_err());
        let saved = save(&agent, home, "Be terse.\n", Some("Be brief.\n")).unwrap();
        assert_eq!(saved.content.as_deref(), Some("Be terse.\n"));
        assert_eq!(std::fs::read_to_string(&shared).unwrap(), "Be terse.\n");
        assert!(
            agent
                .join("AGENTS.md")
                .symlink_metadata()
                .unwrap()
                .is_symlink()
        );
    }

    #[test]
    fn saving_does_not_replace_a_dangling_link() {
        let home = tempfile::tempdir().unwrap();
        let agent = home.path().join(".pi/agent");
        std::fs::create_dir_all(&agent).unwrap();
        let path = agent.join("AGENTS.md");
        let target = home.path().join(".agents/AGENTS.md");
        symlink(&target, &path).unwrap();

        assert!(save(&agent, home.path(), "New.", None).is_err());
        assert_eq!(std::fs::read_link(path).unwrap(), target);
    }

    #[test]
    fn saving_creates_pis_file_and_prefers_its_override() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let agent = home.join(".pi/agent");

        let created = save(&agent, home, "Use uv.\n", None).unwrap();
        assert_eq!(created.path, "~/.pi/agent/AGENTS.md");
        assert_eq!(created.content.as_deref(), Some("Use uv.\n"));

        std::fs::write(agent.join("AGENTS.override.md"), "\u{feff}Override.\n").unwrap();
        let read = read(&agent, home).unwrap();
        assert_eq!(read.path, "~/.pi/agent/AGENTS.override.md");
        assert_eq!(read.content.as_deref(), Some("Override.\n"));
        let saved = save(&agent, home, "New.", read.content.as_deref()).unwrap();
        assert_eq!(saved.content.as_deref(), Some("New."));
        assert_eq!(
            std::fs::read_to_string(agent.join("AGENTS.md")).unwrap(),
            "Use uv.\n"
        );
    }
}
