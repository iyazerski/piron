use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use tokio::sync::mpsc;

use super::Frame;

pub struct Listening {
    stream: Stream,
    frames: mpsc::Sender<Frame>,
    lost: Arc<AtomicBool>,
    rate: u32,
}

pub fn authorize(done: impl FnOnce(Result<(), String>) + Send + 'static) {
    #[cfg(target_os = "macos")]
    {
        use rune::privacy::{self, Permission, PermissionStatus};
        privacy::request(Permission::Microphone, move |status| {
            done(match status {
                PermissionStatus::Granted => Ok(()),
                PermissionStatus::Unsupported => Err("No audio input on this Mac".into()),
                _ => {
                    Err("Allow Piron in System Settings → Privacy & Security → Microphone.".into())
                }
            });
        });
    }
    // WASAPI and ALSA check access when opening the input stream.
    #[cfg(not(target_os = "macos"))]
    done(Ok(()));
}

impl Listening {
    pub fn start(
        frames: mpsc::Sender<Frame>,
        level: impl Fn(f32) + Send + 'static,
    ) -> Result<Self, String> {
        let device = cpal::default_host()
            .default_input_device()
            .ok_or("No microphone found")?;
        let input = device.default_input_config().map_err(mic_error)?;
        let open = match input.sample_format() {
            SampleFormat::F32 => Self::open::<f32>,
            SampleFormat::F64 => Self::open::<f64>,
            SampleFormat::I16 => Self::open::<i16>,
            SampleFormat::I24 => Self::open::<cpal::I24>,
            SampleFormat::I32 => Self::open::<i32>,
            SampleFormat::U16 => Self::open::<u16>,
            SampleFormat::U8 => Self::open::<u8>,
            other => return Err(format!("Unsupported microphone format: {other}")),
        };
        open(&device, input.config(), frames, level)
    }

    fn open<T: SizedSample>(
        device: &Device,
        config: StreamConfig,
        frames: mpsc::Sender<Frame>,
        level: impl Fn(f32) + Send + 'static,
    ) -> Result<Self, String>
    where
        f32: FromSample<T>,
    {
        let lost = Arc::new(AtomicBool::new(false));
        let failed = lost.clone();
        let send = frames.clone();
        let errors = frames.clone();
        let channels = usize::from(config.channels);
        let stream = device
            .build_input_stream(
                config,
                move |data: &[T], _| {
                    if data.is_empty() || failed.load(Ordering::Relaxed) {
                        return;
                    }
                    // Sten accepts mono signed 16-bit PCM at the device's sample rate.
                    let count = data.len() / channels;
                    let mut bytes = Vec::with_capacity(count * 2);
                    let mut power = 0.0;
                    for frame in data.chunks_exact(channels) {
                        let sample = frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>()
                            / channels as f32;
                        power += sample * sample;
                        bytes.extend_from_slice(&((sample * 32768.0) as i16).to_le_bytes());
                    }
                    if send.try_send(Frame::Samples(bytes)).is_err() {
                        failed.store(true, Ordering::Relaxed);
                    }
                    let db = 10.0 * (power / count as f32).max(1e-12).log10();
                    level(((db + 50.0) / 40.0).clamp(0.0, 1.0));
                },
                move |error| {
                    let _ = errors.try_send(Frame::Failed(mic_error(error)));
                },
                None,
            )
            .map_err(mic_error)?;
        stream.play().map_err(mic_error)?;
        Ok(Self {
            stream,
            frames,
            lost,
            rate: config.sample_rate,
        })
    }

    pub fn stop(self) {
        drop(self.stream);
        let _ = self.frames.try_send(if self.lost.load(Ordering::Relaxed) {
            Frame::Failed("Couldn't keep up with microphone input".into())
        } else {
            Frame::Finish(self.rate)
        });
    }
}

fn mic_error(error: cpal::Error) -> String {
    // WASAPI reports access denied as a generic backend error.
    if cfg!(windows)
        && matches!(
            error.kind(),
            cpal::ErrorKind::BackendError | cpal::ErrorKind::PermissionDenied
        )
    {
        return format!(
            "Microphone: {error}. Check microphone access for desktop apps in Windows Settings."
        );
    }
    format!("Microphone: {error}")
}
