use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use tinyasr::{Files, Models, Transcription};
use tokio::sync::{mpsc, watch};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use super::{CommandMessage, Status};

const RATE: usize = tinyasr::SAMPLE_RATE as usize;
const BASE: &str = "https://raw.githubusercontent.com/dkaraush/tinyasr/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/models";
const ASR: Asset = Asset {
    name: "en-ru-uk.tzf.gz",
    size: 33_400_935,
    hash: "UhXU5skLnBGfEmeGLYODO6W26pwoxd9Ovv5CZeJvL1M=",
};
const VAD: Asset = Asset {
    name: "silero_vad.onnx.gz",
    size: 1_936_861,
    hash: "T0/QlPfQWoUtA3xcGQyR/SwLhwR/T3iNpjrXMi5/vBM=",
};

struct Asset {
    name: &'static str,
    size: usize,
    hash: &'static str,
}

impl Asset {
    fn verified(&self, bytes: &[u8]) -> bool {
        bytes.len() == self.size && STANDARD.encode(Sha256::digest(bytes)) == self.hash
    }

    fn cached(&self, dir: &Path) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        std::fs::File::open(dir.join(self.name))?
            .take(self.size as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(self.verified(&bytes), "Invalid TinyASR model");
        Ok(bytes)
    }

    fn unpack(&self, dir: &Path) -> Result<Vec<u8>> {
        let bytes = self.cached(dir)?;
        let mut data = Vec::new();
        GzDecoder::new(bytes.as_slice()).read_to_end(&mut data)?;
        Ok(data)
    }
}

async fn install(dir: &Path, updates: &watch::Sender<Status>) -> Result<()> {
    let mut done = 0;
    for asset in [&ASR, &VAD] {
        let folder = dir.to_owned();
        if !spawn_blocking(move || asset.cached(&folder).is_ok()).await? {
            #[expect(
                deprecated,
                reason = "Use the workspace ring provider with reqwest rustls-no-provider"
            )]
            let _ = rustls::crypto::ring::default_provider().install_default();
            let mut response = reqwest::Client::builder()
                .timeout(Duration::from_secs(300))
                .build()?
                .get(format!("{BASE}/{}", asset.name))
                .send()
                .await?
                .error_for_status()?;
            let mut bytes = Vec::with_capacity(asset.size);
            while let Some(chunk) = response.chunk().await? {
                ensure!(
                    bytes.len() + chunk.len() <= asset.size,
                    "Unexpected download size"
                );
                bytes.extend_from_slice(&chunk);
                updates.send_replace(Status::Downloading(
                    ((done + bytes.len()) * 100 / (ASR.size + VAD.size)) as u8,
                ));
            }
            let folder = dir.to_owned();
            spawn_blocking(move || -> Result<()> {
                ensure!(asset.verified(&bytes), "Invalid TinyASR download");
                std::fs::create_dir_all(&folder)?;
                let mut file = tempfile::NamedTempFile::new_in(&folder)?;
                file.write_all(&bytes)?;
                file.persist(folder.join(asset.name))?;
                Ok(())
            })
            .await??;
        }
        done += asset.size;
    }
    Ok(())
}

pub(super) async fn serve(
    dir: &Path,
    updates: watch::Sender<Status>,
    mut commands: mpsc::Receiver<CommandMessage>,
) {
    if let Err(e) = install(dir, &updates).await {
        updates.send_replace(Status::Failed(format!("Couldn't install TinyASR: {e}")));
        return;
    }
    updates.send_replace(Status::Ready);
    let mut models = None;
    loop {
        let command = if models.is_some() {
            match timeout(Duration::from_secs(60), commands.recv()).await {
                Ok(command) => command,
                Err(_) => {
                    models = None;
                    continue;
                }
            }
        } else {
            commands.recv().await
        };
        let Some(command) = command else { return };
        if models.is_none() {
            let folder = dir.to_owned();
            let loaded = spawn_blocking(move || -> Result<Models> {
                Models::load(Files {
                    asr: &ASR.unpack(&folder)?,
                    vad: &VAD.unpack(&folder)?,
                })
                .map_err(|e| anyhow!(e))
            })
            .await;
            match loaded {
                Ok(Ok(m)) => models = Some(m),
                _ => {
                    updates.send_replace(Status::Failed("Couldn't load TinyASR".into()));
                    return;
                }
            }
        }
        if let CommandMessage::Transcribe {
            recording,
            rate,
            reply,
        } = command
        {
            let terms = recording.terms.await.unwrap_or_default();
            let loaded = models.take().unwrap();
            if let Ok(m) = spawn_blocking(move || {
                let result = transcribe(&loaded, &recording.audio, rate as usize, &terms.0);
                let _ = reply.send(result);
                loaded
            })
            .await
            {
                models = Some(m);
            }
        }
    }
}

fn transcribe(models: &Models, audio: &[u8], rate: usize, terms: &[String]) -> Result<String> {
    ensure!(
        (8000..=192000).contains(&rate)
            && audio.len().is_multiple_of(2)
            && audio.len() <= rate * 2 * 300,
        "Invalid recording"
    );
    let samples = audio
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&p| f32::from(i16::from_le_bytes(p)) / 32768.)
        .collect();
    let pcm = resample(samples, rate)?;
    let mut file =
        Transcription::new(models, "en", tinyasr::DEFAULT_BEAM).map_err(|e| anyhow!(e))?;
    file.set_context_phrases(
        &terms.iter().map(String::as_str).collect::<Vec<_>>(),
        tinyasr::DEFAULT_CONTEXT_SCORE,
    );
    let mut text = String::new();
    for chunk in pcm.chunks(5 * RATE).chain([&[][..]]) {
        if chunk.is_empty() {
            file.finish();
        } else {
            file.push(chunk);
        }
        for word in file.by_ref().flatten() {
            if !text.is_empty() && !word.join {
                text.push(' ');
            }
            text.push_str(&word.text);
        }
    }
    Ok(text)
}

fn resample(mut samples: Vec<f32>, rate: usize) -> Result<Vec<f32>> {
    if rate == RATE {
        return Ok(samples);
    }
    let mut resampler = speexdsp_resampler::State::new(1, rate, RATE, 5)
        .map_err(|e| anyhow!("Invalid sample rate: {e:?}"))?;
    resampler.skip_zeros();
    let mut output = vec![0.; (samples.len() * RATE).div_ceil(rate)];
    samples.resize(samples.len() + resampler.get_input_latency(), 0.);
    let (_, written) = resampler
        .process_float(0, &samples, &mut output)
        .map_err(|e| anyhow!("Resampling failed: {e:?}"))?;
    output.truncate(written);
    Ok(output)
}
