use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;
use tokio::sync::mpsc;

use crate::client::Client;

#[cfg(target_os = "macos")]
mod speech;

#[cfg(target_os = "macos")]
pub use speech::{Listening, authorize};

pub const AVAILABLE: bool = cfg!(target_os = "macos");
pub const COMING_SOON: &str = "Dictation is coming soon to Windows and Linux.";

type Allowed = Result<(), String>;

#[cfg_attr(
    not(target_os = "macos"),
    expect(dead_code, reason = "only macOS captures audio")
)]
pub enum Frame {
    Samples(Vec<u8>),
    Finish(u32),
    Overrun,
}

/// The audio tap never waits for the engine. Only explicit Stop commits a transcript.
pub async fn upload(
    client: Client,
    session: String,
    mut frames: mpsc::Receiver<Frame>,
) -> Result<String, String> {
    let result = async {
        let mut audio = Vec::new();
        let mut sequence = 0;
        while let Some(frame) = frames.recv().await {
            let rate = match frame {
                Frame::Samples(bytes) => {
                    audio.extend_from_slice(&bytes);
                    if audio.len() < 64 * 1024 {
                        continue;
                    }
                    None
                }
                Frame::Finish(rate) => Some(rate),
                Frame::Overrun => return Err("Couldn't keep up with microphone input".into()),
            };
            if !audio.is_empty() {
                client.call("dictation_audio", json!({
                    "session": session, "sequence": sequence, "data": STANDARD.encode(&audio)
                })).await?;
                audio.clear();
                sequence += 1;
            }
            if let Some(rate) = rate {
                let result = client
                    .call(
                        "finish_dictation",
                        json!({
                            "session": session, "sequence": sequence, "sampleRate": rate
                        }),
                    )
                    .await?;
                return result["text"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "No transcript received".into());
            }
        }
        Err("Recording cancelled".into())
    }
    .await;
    if result.is_err() {
        let _ = client
            .call("cancel_dictation", json!({"session": session}))
            .await;
    }
    result
}

pub fn join(before: &str, after: &str) -> String {
    match (before.trim_end(), after.trim_start()) {
        ("", after) => after.to_owned(),
        (before, "") => before.to_owned(),
        (before, after) => format!("{before} {after}"),
    }
}

#[cfg(not(target_os = "macos"))]
pub enum Listening {}

#[cfg(not(target_os = "macos"))]
impl Listening {
    pub fn start(
        _frames: mpsc::Sender<Frame>,
        _level: impl Fn(f32) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Err(COMING_SOON.to_owned())
    }
    pub fn stop(self) {
        match self {}
    }
}

#[cfg(not(target_os = "macos"))]
pub fn authorize(done: impl FnOnce(Allowed) + Send + 'static) {
    done(Err(COMING_SOON.to_owned()));
}
