mod worker;

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use uuid::Uuid;

use super::Engine;
use piron_pi::transcript::{Page, Part, Role, Window};

const CHAT_TERMS: usize = 16;
const MAX_TERMS: usize = 64;
const MAX_MANIFEST: u64 = 256 * 1024;

const EXPIRED: &str = "This dictation has ended. Try recording again.";
const DISABLED: &str = "Enable Dictation in Settings → General on your Mac first.";

#[derive(Debug, Default)]
pub(super) struct Dictation(Mutex<Option<Service>>);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Status {
    Disabled,
    Downloading(u8),
    Ready,
    Failed(String),
}

#[derive(Debug)]
struct Service {
    task: JoinHandle<()>,
    status: watch::Receiver<Status>,
    commands: mpsc::Sender<CommandMessage>,
    recordings: HashMap<String, Recording>,
}

impl Drop for Service {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Debug)]
struct Recording {
    sequence: usize,
    audio: Vec<u8>,
    terms: JoinHandle<Vocabulary>,
}

enum CommandMessage {
    Warm,
    Transcribe {
        recording: Recording,
        rate: Option<u32>,
        reply: oneshot::Sender<Result<String>>,
    },
}

impl Engine {
    fn speech(&self) -> MutexGuard<'_, Option<Service>> {
        self.0.dictation.0.lock().expect("dictation lock poisoned")
    }

    pub(super) fn configure_dictation(&self, enabled: bool) {
        *self.speech() = enabled.then(|| {
            let binary = self.config().speech.clone();
            let (updates, status) = watch::channel(Status::Downloading(0));
            let (commands, requests) = mpsc::channel(4);
            let task = tokio::spawn(async move {
                if let Some(binary) = binary {
                    worker::serve(&binary, updates, requests).await;
                } else {
                    updates.send_replace(Status::Failed("Dictation requires a Mac".into()));
                }
            });
            Service {
                task,
                status,
                commands,
                recordings: Default::default(),
            }
        });
    }

    pub(crate) fn dictation_status(&self) -> Status {
        self.speech()
            .as_ref()
            .map_or(Status::Disabled, |s| s.status.borrow().clone())
    }

    pub(crate) fn start_dictation(
        &self,
        chat: Option<String>,
        project: Option<PathBuf>,
    ) -> Result<String> {
        let mut guard = self.speech();
        let service = guard.as_mut().context(DISABLED)?;
        match &*service.status.borrow() {
            Status::Ready => {}
            Status::Downloading(percent) => {
                bail!("Downloading the dictation model ({percent}%). Try again shortly.")
            }
            Status::Failed(why) => {
                bail!("{why}. Turn Dictation off and on in Settings → General to retry.")
            }
            Status::Disabled => bail!(DISABLED),
        }
        ensure!(
            service.recordings.len() < 2,
            "Two dictations are already in progress"
        );
        service
            .commands
            .try_send(CommandMessage::Warm)
            .ok()
            .context("Dictation is busy")?;
        let engine = self.clone();
        let terms = tokio::spawn(async move {
            timeout(
                Duration::from_millis(500),
                engine.vocabulary(chat.as_deref(), project),
            )
            .await
            .unwrap_or_default()
        });
        // An unguessable handle binds chunks to this one recording, never to the current chat.
        let id = Uuid::new_v4().to_string();
        service.recordings.insert(
            id.clone(),
            Recording {
                sequence: 0,
                audio: Vec::new(),
                terms,
            },
        );
        let weak = Arc::downgrade(&self.0);
        let expired = id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(360)).await;
            if let Some(inner) = weak.upgrade() {
                Engine(inner).cancel_dictation(&expired);
            }
        });
        Ok(id)
    }

    pub(crate) fn cancel_dictation(&self, id: &str) {
        if let Some(service) = self.speech().as_mut() {
            service.recordings.remove(id);
        }
    }

    pub(crate) fn dictation_audio(&self, id: &str, sequence: usize, data: String) -> Result<()> {
        ensure!(
            !data.is_empty() && data.len() <= 512 * 1024,
            "Invalid audio chunk size"
        );
        let bytes = STANDARD.decode(data).context("Invalid audio chunk")?;
        let mut guard = self.speech();
        let service = guard.as_mut().context(DISABLED)?;
        let recording = service.recordings.get_mut(id).context(EXPIRED)?;
        ensure!(sequence == recording.sequence, "Out-of-order audio");
        ensure!(
            recording.audio.len() + bytes.len() <= 32 << 20,
            "Recording too large"
        );
        recording.audio.extend_from_slice(&bytes);
        recording.sequence += 1;
        // One queued warm-up is enough. Never crowd out a finish while Core ML loads.
        if service.commands.capacity() == service.commands.max_capacity() {
            let _ = service.commands.try_send(CommandMessage::Warm);
        }
        Ok(())
    }

    pub(crate) async fn finish_dictation(
        &self,
        id: &str,
        sequence: usize,
        rate: Option<u32>,
    ) -> Result<String> {
        let (reply, answer) = oneshot::channel();
        {
            let mut guard = self.speech();
            let service = guard.as_mut().context(DISABLED)?;
            let recording = service.recordings.remove(id).context(EXPIRED)?;
            ensure!(recording.sequence == sequence, "Incomplete recording");
            ensure!(!recording.audio.is_empty(), "No audio recorded");
            service
                .commands
                .try_send(CommandMessage::Transcribe {
                    recording,
                    rate,
                    reply,
                })
                .ok()
                .context("Dictation is busy")?;
        }
        answer.await.context("Dictation stopped")?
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

#[derive(Debug, Default)]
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
