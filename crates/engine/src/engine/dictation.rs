use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;

use super::Engine;
use piron_pi::transcript::{Page, Part, Role, Window};

const CHAT_TERMS: usize = 16;
const MAX_TERMS: usize = 64;
const MAX_MANIFEST: u64 = 256 * 1024;

impl Engine {
    pub async fn polish(
        &self,
        heard: &str,
        chat: Option<&str>,
        project: Option<PathBuf>,
    ) -> Result<String> {
        // A busy transcript or a project on a slow volume shouldn't hold up cleanup.
        let terms =
            tokio::time::timeout(Duration::from_millis(500), self.vocabulary(chat, project))
                .await
                .unwrap_or_default();
        let model = self.settings().sidecar_model;
        self.0
            .titler
            .polish(heard, &terms.0, model.as_deref())
            .await
    }

    async fn vocabulary(&self, chat: Option<&str>, project: Option<PathBuf>) -> Vocabulary {
        let mut terms = Vocabulary::default();
        let project = if let Some(id) = chat {
            if let Ok(view) = self.view(id, Window::Latest(6)).await {
                terms.chat(&view.page);
                Some(view.chat.cwd)
            } else {
                self.chat(id).map(|chat| chat.cwd)
            }
        } else {
            project
        };
        let Some(path) = project.filter(|p| self.config().is_project(p)) else {
            return terms;
        };
        tokio::task::spawn_blocking(move || {
            terms.project(&path);
            terms
        })
        .await
        .unwrap_or_default()
    }
}

#[derive(Default)]
struct Vocabulary(Vec<String>);

impl Vocabulary {
    fn add(&mut self, term: &str) {
        if self.0.len() < MAX_TERMS
            && (2..=40).contains(&term.len())
            && term.starts_with(char::is_alphabetic)
            && term
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
            && !self.0.iter().any(|old| old.eq_ignore_ascii_case(term))
        {
            self.0.push(term.to_owned());
        }
    }

    fn chat(&mut self, page: &Page) {
        for message in page
            .messages
            .iter()
            .rev()
            .filter(|m| m.role != Role::System)
        {
            for part in message.parts.iter().rev() {
                if self.0.len() >= CHAT_TERMS {
                    return;
                }
                if let Part::Text { text } = part {
                    self.conversation(text);
                }
            }
        }
    }

    fn conversation(&mut self, text: &str) {
        let mut words = text.split_whitespace().rev().take(500).peekable();
        while let Some(word) = words.next() {
            if self.0.len() >= CHAT_TERMS {
                break;
            }
            if word.contains("://") || word.contains(['@', '=']) {
                continue;
            }
            let word = word.trim_matches(['.', ',', ':', ';', '!', '?', '(', ')', '"', '*']);
            let term = word.trim_matches('`').trim_end_matches(['(', ')']);
            let name = term.rsplit(['/', '\\']).next().unwrap_or_default();
            if name.len() > 32 || name.chars().filter(char::is_ascii_digit).count() > 3 {
                continue;
            }
            // A capital inside a sentence is more likely to be a name than the first word.
            let mid_sentence = words
                .peek()
                .is_some_and(|w| !w.ends_with(['.', '!', '?', ':']));
            if word.starts_with('`')
                || name.contains(['_', '.'])
                || name.chars().skip(1).any(char::is_uppercase)
                || (mid_sentence && name.starts_with(char::is_uppercase))
            {
                self.add(name);
            }
        }
    }

    fn project(&mut self, path: &Path) {
        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            self.add(name);
        }
        for file in ["Cargo.toml", "package.json", "pyproject.toml"] {
            let Some(data) = manifest(&path.join(file)) else {
                continue;
            };
            for key in ["/package/name", "/name", "/project/name"] {
                if let Some(name) = data.pointer(key).and_then(Value::as_str) {
                    self.add(name);
                }
            }
            for key in [
                "/dependencies",
                "/workspace/dependencies",
                "/devDependencies",
            ] {
                if let Some(deps) = data.pointer(key).and_then(Value::as_object) {
                    for name in deps.keys() {
                        self.add(name.rsplit('/').next().unwrap_or_default());
                    }
                }
            }
            if let Some(deps) = data
                .pointer("/project/dependencies")
                .and_then(Value::as_array)
            {
                for dep in deps.iter().filter_map(Value::as_str) {
                    let end =
                        dep.find(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.'));
                    self.add(&dep[..end.unwrap_or(dep.len())]);
                }
            }
        }
    }
}

fn manifest(path: &Path) -> Option<Value> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_MANIFEST {
        return None;
    }
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(MAX_MANIFEST)
        .read_to_string(&mut text)
        .ok()?;
    if path.extension()? == "json" {
        serde_json::from_str(&text).ok()
    } else {
        toml::from_str(&text).ok()
    }
}
