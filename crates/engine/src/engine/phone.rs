use std::time::Duration;

use anyhow::{Context, Result, bail};
#[cfg(target_os = "macos")]
use objc2_core_graphics::{CGEventSource, CGEventSourceStateID, CGEventType};
use piron_relay_client::{Frames, Handler, Notice, NoticeKind};
use serde_json::Value;
use tokio::sync::broadcast;

use super::{Alert, AlertKind, Engine};
use crate::feed::{self, Feed};
use crate::settings::Notify;
use crate::tools::{self, Tool};
use piron_pi::transcript::{self, Part, Window};
use piron_prompt::one_line;

const PHONE_FRAME: Duration = Duration::from_millis(200);
#[cfg(any(target_os = "macos", windows))]
const AWAY_AFTER: Duration = Duration::from_secs(120);
const NOTICE_TIMEOUT: Duration = Duration::from_secs(15);
const BODY_CHARS: usize = 240;

impl Handler for Engine {
    type Alert = Alert;

    async fn call(&self, tool: &str, args: Value) -> Result<Value> {
        let parsed: Tool = tool.parse()?;
        if !parsed.for_phone() {
            bail!("the phone can't call {tool}");
        }
        tools::call(self, parsed, args).await
    }

    async fn watch(self, chat: String, mut frames: Frames) {
        let changes = match self.subscribe_chat(&chat) {
            Ok(changes) => changes,
            Err(e) => {
                frames.send(Err::<(), _>(format!("{e:#}"))).await;
                return;
            }
        };
        let feed = Feed::new(self, chat, false);
        feed::follow(changes, feed, PHONE_FRAME, async move |payload| {
            frames.send(payload).await
        })
        .await;
    }

    fn alerts(&self) -> broadcast::Receiver<Alert> {
        self.alerts()
    }

    async fn notice(&self, alert: Alert) -> Option<Notice> {
        if self.settings().notify == Notify::Away && !away() {
            return None;
        }
        match tokio::time::timeout(NOTICE_TIMEOUT, notice(self, &alert))
            .await
            .context("the chat took too long to read")
            .and_then(|res| res)
        {
            Ok(notice) => notice,
            Err(e) => {
                eprintln!("relay: notification for {}: {e:#}", alert.chat);
                None
            }
        }
    }
}

async fn notice(engine: &Engine, alert: &Alert) -> Result<Option<Notice>> {
    if let AlertKind::Job { id, title, status } = &alert.kind {
        return Ok(Some(Notice {
            kind: NoticeKind::Job,
            job: Some(id.clone()),
            chat: alert.chat.clone(),
            title: title.clone(),
            body: status.clone(),
        }));
    }
    let view = engine.view(&alert.chat, Window::Latest(1)).await?;
    let last = view.page.messages.last();
    let (kind, body) = match alert.kind {
        AlertKind::Job { .. } => unreachable!("job alerts return above"),
        AlertKind::Finished => (
            NoticeKind::Finished,
            last.map(|m| text(m)).unwrap_or_default(),
        ),
        AlertKind::Failed => {
            let error = last.and_then(|m| error(m));
            (
                NoticeKind::Failed,
                error.unwrap_or_else(|| "The run failed.".into()),
            )
        }
        AlertKind::Interrupted => (
            NoticeKind::Interrupted,
            "The run stopped: pi exited.".into(),
        ),
        AlertKind::Input => {
            let Some(question) = view.question else {
                return Ok(None);
            };
            let asked = question.message.filter(|_| question.title.is_empty());
            let asked = asked.unwrap_or(question.title);
            (NoticeKind::Input, format!("Needs your answer: {asked}"))
        }
    };
    let first = view.chat.summary.and_then(|s| s.first_prompt);
    let title = view
        .chat
        .title
        .or(first)
        .unwrap_or_else(|| "Untitled chat".into());
    Ok(Some(Notice {
        kind,
        job: None,
        chat: view.chat.id,
        title: one_line(&title, BODY_CHARS).unwrap_or_default(),
        body: one_line(&body, BODY_CHARS).unwrap_or_default(),
    }))
}

fn text(message: &transcript::Message) -> String {
    let parts = message.parts.iter().filter_map(|part| match part {
        Part::Text { text } => Some(text.as_str()),
        _ => None,
    });
    parts.collect::<Vec<_>>().join("\n")
}

fn error(message: &transcript::Message) -> Option<String> {
    message.parts.iter().find_map(|part| match part {
        Part::Error { error, .. } => Some(error.clone()),
        _ => None,
    })
}

/// Assume away if input idle time is unavailable; prefer an extra notice to a missed one.
#[cfg(target_os = "macos")]
fn away() -> bool {
    let any_input = CGEventType(u32::MAX);
    let idle = CGEventSource::seconds_since_last_event_type(
        CGEventSourceStateID::HIDSystemState,
        any_input,
    );
    Duration::try_from_secs_f64(idle)
        .ok()
        .is_none_or(|idle| idle >= AWAY_AFTER)
}

#[cfg(windows)]
fn away() -> bool {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: input is writable and sized for this API. Both ticks wrap every 49.7 days.
    unsafe {
        GetLastInputInfo(&mut input) == 0
            || Duration::from_millis(GetTickCount().wrapping_sub(input.dwTime).into()) >= AWAY_AFTER
    }
}

/// A Linux engine may run in WSL or on a server, away from the input it would read.
#[cfg(not(any(target_os = "macos", windows)))]
fn away() -> bool {
    true
}
