//! One Sten child per engine. Only the worker task owns the pipes or waits on inference.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;

use super::{CommandMessage, Recording, Status};

const IDLE: Duration = Duration::from_secs(60);

pub(super) async fn serve(
    binary: &Path,
    updates: watch::Sender<Status>,
    requests: mpsc::Receiver<CommandMessage>,
) {
    if let Err(e) = install(binary, &updates).await {
        updates.send_replace(Status::Failed(format!("{e:#}")));
        return;
    }
    updates.send_replace(Status::Ready);
    run(binary, requests).await;
}

fn launch(binary: &Path, mode: &str) -> Result<(Child, Lines<BufReader<ChildStdout>>)> {
    let mut command = Command::new(binary);
    #[cfg(windows)]
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    let mut child = command
        .arg(mode)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Can't run Sten")?;
    let out = child.stdout.take().context("Missing speech output")?;
    Ok((child, BufReader::new(out).lines()))
}

async fn install(binary: &Path, updates: &watch::Sender<Status>) -> Result<()> {
    let (mut child, mut lines) = launch(binary, "install")?;
    let mut installed = false;
    while let Some(line) = lines.next_line().await? {
        let event: Value = serde_json::from_str(&line)?;
        if let Some(percent) = event["progress"].as_u64() {
            updates.send_replace(Status::Downloading(percent.min(100) as u8));
        }
        installed = event["installed"] == true;
    }
    ensure!(
        child.wait().await?.success() && installed,
        "Couldn't install Ribbon. Check your connection and available storage"
    );
    Ok(())
}

async fn run(binary: &Path, mut commands: mpsc::Receiver<CommandMessage>) {
    let mut worker = None;
    loop {
        let command = if worker.is_some() {
            match timeout(IDLE, commands.recv()).await {
                Ok(command) => command,
                Err(_) => {
                    worker = None;
                    continue;
                }
            }
        } else {
            commands.recv().await
        };
        let Some(command) = command else { break };
        if worker.is_none() {
            match timeout(Duration::from_secs(60), Worker::open(binary)).await {
                Ok(Ok(w)) => worker = Some(w),
                _ => {
                    if let CommandMessage::Transcribe { reply, .. } = command {
                        let _ = reply.send(Err(anyhow::anyhow!("Could not load Ribbon")));
                    }
                    continue;
                }
            }
        }
        if let CommandMessage::Transcribe {
            recording,
            rate,
            reply,
        } = command
            && let Some(w) = &mut worker
        {
            let result = timeout(Duration::from_secs(24), w.transcribe(recording, rate))
                .await
                .context("Dictation timed out")
                .and_then(|r| r);
            if result.is_err() {
                worker = None;
            }
            let _ = reply.send(result);
        }
    }
}

struct Worker {
    child: Child,
    lines: Lines<BufReader<ChildStdout>>,
}

impl Worker {
    async fn open(binary: &Path) -> Result<Self> {
        let (child, mut lines) = launch(binary, "serve")?;
        let ready = lines.next_line().await?.context("Speech worker stopped")?;
        ensure!(
            serde_json::from_str::<Value>(&ready)?["ready"] == 1,
            "Unsupported speech protocol"
        );
        Ok(Self { child, lines })
    }

    async fn transcribe(&mut self, recording: Recording, rate: Option<u32>) -> Result<String> {
        let input = self.child.stdin.as_mut().context("Missing speech input")?;
        let terms = recording.terms.await?;
        let header = serde_json::to_vec(&json!({
            "bytes": recording.audio.len(), "sampleRate": rate, "vocabulary": terms.0
        }))?;
        input.write_u32(header.len().try_into()?).await?;
        input.write_all(&header).await?;
        input.write_all(&recording.audio).await?;
        let line = self
            .lines
            .next_line()
            .await?
            .context("Speech worker stopped")?;
        let result: Value = serde_json::from_str(&line)?;
        if let Some(why) = result["error"].as_str() {
            bail!("{why}");
        }
        Ok(result["text"]
            .as_str()
            .context("Missing transcription")?
            .to_owned())
    }
}
