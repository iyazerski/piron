use std::num::NonZeroU32;
use std::path::Path;
use std::process::Stdio;

use anyhow::{Context, Result, bail};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const STDERR_TAIL: usize = 5;

pub async fn generate(
    program: &Path,
    extensions: &Path,
    model: Option<&str>,
    context_window_limit: Option<NonZeroU32>,
    instructions: &str,
    input: &str,
) -> Result<String> {
    let mut command = Command::new(program);
    if let Some(model) = model {
        command.args(["--model", model]);
    }
    command
        .arg("--extension")
        .arg(extensions.join("context-window.js"))
        .env(
            crate::EXTENSION_CONFIG,
            serde_json::json!({"contextWindowLimit": context_window_limit}).to_string(),
        );
    // Load no tools or user extensions: the sidecar must not act on the supplied text.
    command
        .args(["--thinking", "low"])
        .args([
            "--no-session",
            "--no-tools",
            "--no-extensions",
            "--no-skills",
            "--no-prompt-templates",
            "--no-themes",
            "--no-context-files",
            "--no-mcp",
            "--no-approve",
            "--offline",
            "--system-prompt",
            instructions,
            "-p",
        ])
        // Outside any project, so no project settings apply.
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (mut child, _group) = piron_process::Group::spawn(&mut command)
        .with_context(|| format!("running {}", program.display()))?;
    let mut stdin = child.stdin.take().context("pi has no stdin")?;
    // Own stdin so pi gets EOF as soon as the write finishes.
    let write = async move { stdin.write_all(input.as_bytes()).await };
    let (written, run) = tokio::join!(write, child.wait_with_output());
    let run = run?;
    if !run.status.success() {
        let stderr = String::from_utf8_lossy(&run.stderr);
        let mut lines: Vec<_> = stderr.lines().rev().take(STDERR_TAIL).collect();
        lines.reverse();
        let tail = lines.join("\n");
        bail!("the model's pi exited with {}:\n{tail}", run.status);
    }
    written?;
    Ok(String::from_utf8_lossy(&run.stdout).into_owned())
}
