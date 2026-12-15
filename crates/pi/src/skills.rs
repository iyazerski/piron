use std::borrow::Cow;
use std::fmt::Write;
use std::path::PathBuf;

use anyhow::{Context, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: Option<String>,
    pub path: PathBuf,
}

impl Skill {
    pub fn reference(&self) -> String {
        format!("${}", self.name)
    }
}

impl crate::Pi {
    pub async fn expand_skills<'a>(&self, text: &'a str) -> Result<Cow<'a, str>> {
        if !piron_prompt::has_skill_word(text) && piron_prompt::slash_command(text).is_none() {
            return Ok(Cow::Borrowed(text));
        }
        let skills = self.skills().await?;
        let text = text.to_owned();
        let expanded = tokio::task::spawn_blocking(move || expand(&text, &skills)).await??;
        Ok(Cow::Owned(expanded))
    }
}

fn expand(text: &str, skills: &[Skill]) -> Result<String> {
    let normalized;
    let text = if let Some(name) = piron_prompt::slash_command(text)
        && skills.iter().any(|skill| skill.name == name)
    {
        normalized = text.replacen('/', "$", 1);
        &normalized
    } else {
        text
    };
    let mut out = String::new();
    for (piece, mention) in piron_prompt::skill_words(text) {
        let skill = mention
            .then(|| skills.iter().find(|skill| piece[1..] == skill.name))
            .flatten();
        let Some(skill) = skill else {
            out.push_str(piece);
            continue;
        };
        let content = std::fs::read_to_string(&skill.path)
            .with_context(|| format!("reading skill {} at {}", skill.name, skill.path.display()))?;
        let directory = skill
            .path
            .parent()
            .context("a skill has no parent folder")?;
        write!(
            out,
            "<skill name=\"{}\" location=\"{}\">\nReferences are relative to {}.\n\n{}\n</skill>",
            skill.name,
            skill.path.display(),
            directory.display(),
            content.trim(),
        )?;
    }
    Ok(out)
}

pub fn as_typed(text: &str) -> Cow<'_, str> {
    let mut rest = text;
    let mut out = String::new();
    let mut changed = false;
    while let Some(at) = rest.find("<skill name=\"") {
        let (before, candidate) = rest.split_at(at);
        out.push_str(before);
        if let Some((name, end)) = expanded(candidate) {
            out.push('$');
            out.push_str(name);
            rest = &candidate[end..];
            changed = true;
        } else {
            out.push('<');
            rest = &candidate[1..];
        }
    }
    if changed {
        out.push_str(rest);
        Cow::Owned(out)
    } else {
        Cow::Borrowed(text)
    }
}

fn expanded(text: &str) -> Option<(&str, usize)> {
    let (head, body) = text.split_once('\n')?;
    let attributes = head.strip_prefix("<skill name=\"")?.strip_suffix("\">")?;
    let (name, _) = attributes.split_once("\" location=\"")?;
    let closing = "\n</skill>";
    let end = head.len() + 1 + body.find(closing)? + closing.len();
    Some((name, end))
}
