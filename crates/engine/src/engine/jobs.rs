//! Engine-owned commands. Only a bounded output tail and recent results stay in memory.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};
use tokio::sync::{oneshot, watch};
use tokio::time::Instant;

use super::{AlertKind, Engine, State, cwd_of, known};
use crate::runtime::Runtime;
use piron_process::Group;

const MAX_RUNNING: usize = 8;
const MAX_RETAINED: usize = 32;
const MAX_LOG_BYTES: usize = 32 * 1024;
const MAX_TIMEOUT: u64 = 24 * 60 * 60;
pub(super) const CUSTOM_TYPE: &str = "piron-job-result";

#[derive(Debug, Serialize)]
pub(super) struct Continuation {
    id: String,
    title: String,
    status: String,
    next: String,
}

#[derive(Debug)]
pub(super) struct Jobs(Mutex<Registry>);

#[derive(Debug)]
struct Registry {
    jobs: VecDeque<Job>,
    runtime: Runtime,
    stopping: bool,
}

impl Registry {
    fn job_mut(&mut self, chat: &str, id: &str) -> Result<&mut Job> {
        self.jobs
            .iter_mut()
            .find(|job| job.chat == chat && job.info.id == id)
            .context("no retained job with that ID in this chat")
    }
}

#[derive(Debug)]
struct Job {
    chat: String,
    stops: u64,
    info: Info,
    output: VecDeque<u8>,
    truncated: bool,
    on_success: Actions,
    on_failure: Actions,
    cancel: Option<oneshot::Sender<()>>,
    settled: watch::Receiver<bool>,
}

impl Job {
    fn request_cancel(&mut self) -> bool {
        self.cancel
            .take()
            .is_some_and(|cancel| cancel.send(()).is_ok())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Info {
    id: String,
    title: String,
    #[serde(flatten)]
    outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    hook: Option<Outcome>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
enum Outcome {
    Running,
    Succeeded,
    Failed { code: Option<i32> },
    TimedOut,
    Cancelled,
}

impl Outcome {
    fn description(self) -> String {
        match self {
            Self::Running => "Still running".into(),
            Self::Succeeded => "Succeeded".into(),
            Self::Failed { code: Some(code) } => format!("Failed (exit code {code})"),
            Self::Failed { code: None } => "Failed".into(),
            Self::TimedOut => "Timed out".into(),
            Self::Cancelled => "Cancelled".into(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    Start {
        title: String,
        command: String,
        timeout_seconds: u64,
        #[serde(default)]
        on_success: Actions,
        #[serde(default)]
        on_failure: Actions,
    },
    Update {
        id: String,
        #[serde(default)]
        on_success: Actions,
        #[serde(default)]
        on_failure: Actions,
    },
    List,
    Status {
        id: String,
    },
    Cancel {
        id: String,
    },
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Actions {
    command: Option<String>,
    notify_user: Option<bool>,
    resume_chat: Option<String>,
}

impl Actions {
    fn has_delivery(&self) -> bool {
        self.notify_user.is_some() || self.resume_chat.is_some()
    }

    fn update(&mut self, patch: Self) {
        self.notify_user = patch.notify_user.or(self.notify_user);
        if patch.resume_chat.is_some() {
            self.resume_chat = patch.resume_chat;
        }
    }

    fn validate(&self) -> Result<()> {
        if self
            .command
            .as_ref()
            .is_some_and(|command| command.trim().is_empty() || command.len() > 64 * 1024)
        {
            bail!("a job hook must be nonempty and at most 64 KiB");
        }
        if self
            .resume_chat
            .as_ref()
            .is_some_and(|text| text.trim().is_empty() || text.len() > 2048)
        {
            bail!("provide a nonempty continuation of at most 2 KiB");
        }
        Ok(())
    }
}

impl Jobs {
    pub(super) fn open(state_dir: &Path) -> Result<Self> {
        let runtime = Runtime::recover_jobs(&state_dir.join("jobs-runtime.json"))?;
        Ok(Self(Mutex::new(Registry {
            jobs: VecDeque::new(),
            runtime,
            stopping: false,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.0.lock().expect("jobs lock poisoned")
    }

    pub(super) fn cancel_chat(&self, chat: &str) {
        let mut registry = self.lock();
        for job in registry.jobs.iter_mut().filter(|job| job.chat == chat) {
            job.request_cancel();
        }
    }

    pub(super) async fn shutdown(&self) {
        let pending = {
            let mut registry = self.lock();
            registry.stopping = true;
            registry
                .jobs
                .iter_mut()
                .filter_map(|job| {
                    job.request_cancel();
                    matches!(job.info.outcome, Outcome::Running).then(|| job.settled.clone())
                })
                .collect::<Vec<_>>()
        };
        for mut settled in pending {
            let _ = settled.wait_for(|done| *done).await;
        }
    }

    fn output(&self, id: &str, bytes: &[u8]) {
        let mut registry = self.lock();
        let Some(job) = registry.jobs.iter_mut().find(|job| job.info.id == id) else {
            return;
        };
        let excess = (job.output.len() + bytes.len()).saturating_sub(MAX_LOG_BYTES);
        job.truncated |= excess != 0;
        let drop_old = excess.min(job.output.len());
        job.output.drain(..drop_old);
        job.output.extend(&bytes[excess - drop_old..]);
    }

    fn finish(
        &self,
        id: &str,
        pid: u32,
        outcome: Outcome,
        hook: Option<Outcome>,
    ) -> Option<Actions> {
        let mut registry = self.lock();
        if let Err(error) = registry.runtime.remove(id, pid) {
            eprintln!("job {id}: recording completion: {error:#}");
        }
        let stopping = registry.stopping;
        let job = registry.jobs.iter_mut().find(|job| job.info.id == id)?;
        let cancelled = job.cancel.take().is_none();
        (job.info.outcome, job.info.hook) = match (cancelled, hook) {
            (true, None) => (Outcome::Cancelled, None),
            (true, Some(_)) => (outcome, Some(Outcome::Cancelled)),
            (false, hook) => (outcome, hook),
        };
        // Claim the latest delivery settings under the same lock that closes updates.
        let success = std::mem::take(&mut job.on_success);
        let failure = std::mem::take(&mut job.on_failure);
        if stopping || cancelled {
            return None;
        }
        match (outcome, hook) {
            (Outcome::Cancelled, _) | (_, Some(Outcome::Cancelled)) => None,
            (Outcome::Succeeded, None | Some(Outcome::Succeeded)) => Some(success),
            _ => Some(failure),
        }
    }
}

// Starting a job and changing its delivery settings require the same chat ownership.
fn job_generation(state: &State, chat: &str) -> Result<u64> {
    known(state, chat)?;
    if state.stopping {
        bail!("the engine is shutting down");
    }
    let chat = state.chats.get(chat);
    if chat.is_some_and(|chat| chat.elsewhere) {
        bail!("this chat is open in another pi");
    }
    Ok(chat.map_or(0, |chat| chat.stops))
}

impl Engine {
    pub(crate) fn background_job(&self, chat: &str, request: Request) -> Result<Value> {
        let mut registry = self.0.jobs.lock();
        match request {
            Request::List => {
                let listed: Vec<_> = registry
                    .jobs
                    .iter()
                    .rev()
                    .filter(|job| job.chat == chat)
                    .map(|job| &job.info)
                    .collect();
                Ok(serde_json::to_value(listed)?)
            }
            Request::Status { id } => {
                let job = registry.job_mut(chat, &id)?;
                Ok(serde_json::json!({
                    "job": job.info,
                    "output": String::from_utf8_lossy(job.output.make_contiguous()),
                    "truncated": job.truncated,
                }))
            }
            Request::Update {
                id,
                on_success,
                on_failure,
            } => {
                let job = registry.job_mut(chat, &id)?;
                if job.cancel.is_none() {
                    bail!("job already finished or cancelling; check its status instead");
                }
                if on_success.command.is_some() || on_failure.command.is_some() {
                    bail!("hook commands can only be set when starting a job");
                }
                if !on_success.has_delivery() && !on_failure.has_delivery() {
                    bail!("set notify_user or resume_chat under on_success or on_failure");
                }
                on_success.validate()?;
                on_failure.validate()?;
                let stops = job_generation(&self.state(), chat)?;
                if stops != job.stops
                    && (on_success.resume_chat.is_some() || on_failure.resume_chat.is_some())
                {
                    bail!("this chat was stopped after the job started; use notify_user instead");
                }
                job.on_success.update(on_success);
                job.on_failure.update(on_failure);
                Ok(serde_json::json!({"job": job.info, "updated": true}))
            }
            Request::Cancel { id } => {
                let job = registry.job_mut(chat, &id)?;
                let requested = job.request_cancel();
                Ok(serde_json::json!({"job": job.info, "cancelRequested": requested}))
            }
            Request::Start {
                title,
                command,
                timeout_seconds,
                mut on_success,
                mut on_failure,
            } => {
                let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
                if title.is_empty()
                    || title.chars().count() > 120
                    || command.trim().is_empty()
                    || command.len() > 64 * 1024
                {
                    bail!("provide a short title and a nonempty command of at most 64 KiB");
                }
                if !(1..=MAX_TIMEOUT).contains(&timeout_seconds) {
                    bail!("a job timeout must be between one second and 24 hours");
                }
                on_success.validate()?;
                on_failure.validate()?;
                if registry.stopping {
                    bail!("the engine is shutting down");
                }
                if registry
                    .jobs
                    .iter()
                    .filter(|job| matches!(job.info.outcome, Outcome::Running))
                    .count()
                    >= MAX_RUNNING
                {
                    bail!("too many background jobs are running");
                }
                let (cwd, stops) = {
                    let state = self.state();
                    let stops = job_generation(&state, chat)?;
                    let cwd = cwd_of(&state, chat).context("the chat has no project folder")?;
                    (cwd, stops)
                };
                let info = Info {
                    id: uuid::Uuid::new_v4().to_string(),
                    title,
                    outcome: Outcome::Running,
                    hook: None,
                };
                let (mut child, group) = spawn(&mut registry.runtime, &info.id, &cwd, &command)?;
                let pid = group.pid;
                let deadline = Instant::now() + Duration::from_secs(timeout_seconds);
                if registry.jobs.len() >= MAX_RETAINED
                    && let Some(oldest) = registry
                        .jobs
                        .iter()
                        .position(|job| !matches!(job.info.outcome, Outcome::Running))
                {
                    registry.jobs.remove(oldest);
                }
                let (cancel, mut cancelled) = oneshot::channel();
                let (settled, done) = watch::channel(false);
                let reply = serde_json::to_value(&info)?;

                // Only delivery settings can change once the task starts.
                let success_hook = on_success.command.take();
                let failure_hook = on_failure.command.take();
                registry.jobs.push_back(Job {
                    chat: chat.to_owned(),
                    stops,
                    info: info.clone(),
                    output: VecDeque::new(),
                    truncated: false,
                    on_success,
                    on_failure,
                    cancel: Some(cancel),
                    settled: done,
                });
                let (engine, chat, task) = (self.clone(), chat.to_owned(), info);
                tokio::spawn(async move {
                    let jobs = &engine.0.jobs;
                    let outcome =
                        run(jobs, &task.id, &mut child, group, &mut cancelled, deadline).await;
                    let command = match outcome {
                        Outcome::Succeeded => success_hook.as_deref(),
                        Outcome::Failed { .. } => failure_hook.as_deref(),
                        _ => None,
                    };
                    let mut last_pid = pid;
                    let hook = if let Some(command) = command {
                        let started = {
                            let mut registry = jobs.lock();
                            if registry
                                .jobs
                                .iter()
                                .any(|job| job.info.id == task.id && job.cancel.is_none())
                            {
                                Err(Outcome::Cancelled)
                            } else if Instant::now() >= deadline {
                                Err(Outcome::TimedOut)
                            } else {
                                spawn(&mut registry.runtime, &task.id, &cwd, command)
                                    .map_err(|error| jobs_error(&task.id, "starting hook", &error))
                            }
                        };
                        Some(match started {
                            Ok((mut child, group)) => {
                                last_pid = group.pid;
                                run(jobs, &task.id, &mut child, group, &mut cancelled, deadline)
                                    .await
                            }
                            Err(outcome) => outcome,
                        })
                    } else {
                        None
                    };
                    let delivery = jobs.finish(&task.id, last_pid, outcome, hook);
                    settled.send_replace(true);
                    let Some(actions) = delivery else {
                        return;
                    };
                    let status = match hook {
                        Some(hook) => format!(
                            "Command: {}. Hook: {}",
                            outcome.description(),
                            hook.description()
                        ),
                        None => outcome.description(),
                    };
                    let resume = actions.resume_chat.map(|next| Continuation {
                        id: task.id.clone(),
                        title: task.title.clone(),
                        status: status.clone(),
                        next,
                    });
                    if actions.notify_user == Some(true) {
                        engine.alert(
                            &chat,
                            AlertKind::Job {
                                id: task.id,
                                title: task.title,
                                status,
                            },
                        );
                    }
                    if let Some(message) = resume {
                        engine.resume_job(&chat, stops, message);
                    }
                });
                Ok(reply)
            }
        }
    }
}

fn spawn(runtime: &mut Runtime, id: &str, cwd: &Path, command: &str) -> Result<(Child, Group)> {
    // Keep even short commands alive until their PID is recorded. If the engine
    // dies before releasing the gate, read sees EOF and the job never runs.
    let script = format!("IFS= read -r || exit 1\nexec </dev/null 2>&1\n{command}");
    #[cfg(unix)]
    let bash = "bash";
    #[cfg(windows)]
    let bash = piron_process::git_bash().context("Install Git for Windows to run jobs")?;
    let (mut child, group) = Group::spawn(
        Command::new(bash)
            .args(["-o", "pipefail", "-c", &script])
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()),
    )
    .context("starting the background command")?;
    let pid = group.pid;
    let gate = child.stdin.take().expect("job start gate is piped");
    let started = runtime
        .add(id, pid)
        .context("recording the background command")
        .and_then(|()| {
            // One byte in an empty pipe cannot block.
            #[cfg(unix)]
            let handle = gate.into_owned_fd();
            #[cfg(windows)]
            let handle = gate.into_owned_handle();
            handle
                .and_then(|fd| File::from(fd).write_all(b"\n"))
                .context("releasing the background command")
        });
    if let Err(error) = started {
        group.kill();
        let _ = runtime.remove(id, pid);
        return Err(error);
    }
    Ok((child, group))
}

fn jobs_error(id: &str, action: &str, error: &anyhow::Error) -> Outcome {
    eprintln!("job {id}: {action}: {error:#}");
    Outcome::Failed { code: None }
}

async fn run(
    jobs: &Jobs,
    id: &str,
    child: &mut Child,
    group: Group,
    cancelled: &mut oneshot::Receiver<()>,
    deadline: Instant,
) -> Outcome {
    let mut output = child.stdout.take().expect("job output is piped");
    let drain = async {
        let mut chunk = [0; 8192];
        while let Ok(n @ 1..) = output.read(&mut chunk).await {
            jobs.output(id, &chunk[..n]);
        }
    };
    let mut drain = std::pin::pin!(drain);
    let mut reading = true;
    let outcome = loop {
        tokio::select! {
            biased;
            _ = &mut *cancelled => break Outcome::Cancelled,
            _ = tokio::time::sleep_until(deadline) => break Outcome::TimedOut,
            () = &mut drain, if reading => reading = false,
            exited = child.wait() => {
                // The leader has been reaped. Do not signal its old process group after this.
                if reading {
                    let _ = tokio::time::timeout_at(deadline.min(Instant::now() + Duration::from_secs(1)), &mut drain).await;
                }
                return match exited {
                    Ok(status) if status.success() => Outcome::Succeeded,
                    Ok(status) => Outcome::Failed { code: status.code() },
                    Err(error) => jobs_error(id, "waiting for process", &error.into()),
                };
            }
        }
    };
    group.kill();
    let _ = child.wait().await;
    outcome
}
