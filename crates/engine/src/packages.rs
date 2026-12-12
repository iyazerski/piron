use std::path::Path;

use anyhow::{Result, anyhow, bail};
use serde_json::Value;

use crate::agent_tools::{CommandFailed, ToolContext, pi_command, run};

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

pub async fn install(ctx: &ToolContext, source: &str) -> Result<()> {
    run(pi_command(ctx).args(["install", source]))
        .await
        .map(drop)
        .map_err(|e| failure(e, &format!("Couldn't install {source}")))
}

pub async fn remove(ctx: &ToolContext, source: &str) -> Result<()> {
    if source.starts_with('-') {
        bail!("{source} isn't a package.");
    }
    run(pi_command(ctx).args(["remove", source]))
        .await
        .map(drop)
        .map_err(|e| failure(e, &format!("Couldn't remove {source}")))
}

/// pi's own reason, which is its last line, such as `Error: Path does not exist: …`.
fn failure(e: anyhow::Error, what: &str) -> anyhow::Error {
    let reason = e
        .downcast_ref::<CommandFailed>()
        .and_then(|failed| failed.log.lines().rev().find(|l| !l.trim().is_empty()))
        .map(|line| line.trim().trim_start_matches("Error: "));
    match reason {
        Some(reason) => anyhow!("{what}: {reason}"),
        None => anyhow!("{what}: {e:#}"),
    }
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
