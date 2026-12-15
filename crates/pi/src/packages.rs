use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde_json::Value;

use tokio::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub pi: PathBuf,
    pub agent_dir: PathBuf,
}

impl Installation {
    fn command(&self, action: &str, source: &str) -> Result<Command> {
        // pi's package commands don't accept -- to end option parsing.
        if source.starts_with('-') {
            bail!("{source} isn't a package.");
        }
        let mut cmd = Command::new(&self.pi);
        cmd.env("PI_CODING_AGENT_DIR", &self.agent_dir)
            .args([action, source]);
        Ok(cmd)
    }

    pub fn install(&self, source: &str) -> Result<Command> {
        self.command("install", source)
    }

    pub fn update(&self, source: &str) -> Result<Command> {
        self.command("update", source)
    }

    pub fn remove(&self, source: &str) -> Result<Command> {
        // Pi can save a path inside the agent directory without a leading ./.
        let local = self.agent_dir.join(source);
        if source.starts_with('.')
            || (!source.contains(':') && !source.starts_with('-') && local.exists())
        {
            self.command("remove", &local.to_string_lossy())
        } else {
            self.command("remove", source)
        }
    }
}

pub fn source(input: &str, home: &Path) -> Result<String> {
    let input = input.trim().trim_start_matches("$ ");
    // pi installs a whole repository, so the skills command's options, such as `--skill`, go.
    let input = match ["npx skills add ", "bunx skills add "]
        .iter()
        .find_map(|command| input.strip_prefix(command))
    {
        Some(rest) => rest.split_whitespace().next().unwrap_or_default(),
        None => input.strip_prefix("pi install ").unwrap_or(input).trim(),
    };
    if input.is_empty() {
        bail!("Enter a package to install.");
    }
    if input.contains(char::is_whitespace) || input.starts_with('-') {
        bail!("Enter one package, like npm:pi-subagents.");
    }
    if input.starts_with("./") || input.starts_with("../") {
        bail!("Enter the folder's full path.");
    }
    if let Some(rest) = input.strip_prefix("~/") {
        return Ok(home.join(rest).display().to_string());
    }
    let name_part = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    match input.split_once('/') {
        None if name_part(input) => Ok(format!("npm:{input}")),
        Some((scope, name))
            if scope.strip_prefix('@').is_some_and(name_part) && name_part(name) =>
        {
            Ok(format!("npm:{input}"))
        }
        Some((owner, repo)) if name_part(owner) && name_part(repo) => {
            Ok(format!("git:github.com/{input}"))
        }
        _ => Ok(input.to_owned()),
    }
}

pub fn configured(agent_dir: &Path) -> Vec<String> {
    let Ok(Some(settings)) = piron_json_file::load::<Value>(&agent_dir.join("settings.json"))
    else {
        return Vec::new();
    };
    settings["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.as_str().or_else(|| entry["source"].as_str()))
        .map(str::to_owned)
        .collect()
}

pub fn unlisted_install(before: &[String], after: &[String], list: &Value) -> bool {
    // pi replaces a package it already has, maybe under another spelling, so only a longer
    // list holds a new one.
    let added: Vec<&String> = if after.len() > before.len() {
        after.iter().filter(|s| !before.contains(s)).collect()
    } else {
        Vec::new()
    };
    let listed = |group: &str| {
        list.as_array().is_some_and(|list| {
            list.iter()
                .any(|r| r["package"] == true && r["group"] == group)
        })
    };

    !added.is_empty() && !added.iter().any(|s| listed(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_take_what_pi_dev_and_github_show() {
        let home = Path::new("/Users/me");
        let source = |input| super::source(input, home).map_err(|e| e.to_string());
        assert_eq!(
            source("$ pi install npm:pi-subagents").unwrap(),
            "npm:pi-subagents"
        );
        assert_eq!(source("pi-subagents").unwrap(), "npm:pi-subagents");
        assert_eq!(
            source("npx skills add https://github.com/vercel-labs/agent-skills --skill react")
                .unwrap(),
            "https://github.com/vercel-labs/agent-skills"
        );
        assert_eq!(source("@scope/pi-tools").unwrap(), "npm:@scope/pi-tools");
        assert_eq!(
            source("anthropics/skills").unwrap(),
            "git:github.com/anthropics/skills"
        );
        assert_eq!(
            source(" https://github.com/anthropics/skills ").unwrap(),
            "https://github.com/anthropics/skills"
        );
        assert_eq!(
            source("git:github.com/user/repo@v1").unwrap(),
            "git:github.com/user/repo@v1"
        );
        assert_eq!(source("~/code/tools").unwrap(), "/Users/me/code/tools");
        assert_eq!(source("/opt/tools").unwrap(), "/opt/tools");
        assert!(source("./tools").is_err());
        assert!(source("--local").is_err());
        assert!(source("npm:a npm:b").is_err());
        assert!(source("  ").is_err());
    }
}
