use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;
use tokio::sync::mpsc;

use crate::client::Client;

mod speech;

pub use speech::{Listening, authorize};

pub enum Frame {
    Samples(Vec<u8>),
    Finish(u32),
    Failed(String),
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
                Frame::Failed(why) => return Err(why),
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
