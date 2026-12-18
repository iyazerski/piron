use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_avf_audio::{AVAudioEngine, AVAudioPCMBuffer, AVAudioTime};
use rune::privacy::{self, Permission, PermissionStatus};
use tokio::sync::mpsc;

use super::{Allowed, Frame};

pub struct Listening {
    engine: Retained<AVAudioEngine>,
    frames: mpsc::Sender<Frame>,
    lost: Arc<AtomicBool>,
    rate: u32,
}

pub fn authorize(done: impl FnOnce(Allowed) + Send + 'static) {
    privacy::request(Permission::Microphone, move |status| {
        done(match status {
            PermissionStatus::Granted => Ok(()),
            PermissionStatus::Unsupported => Err("No audio input on this Mac".into()),
            _ => Err("Allow Piron in System Settings → Privacy & Security → Microphone.".into()),
        });
    });
}

impl Listening {
    pub fn start(
        frames: mpsc::Sender<Frame>,
        level: impl Fn(f32) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let lost = Arc::new(AtomicBool::new(false));
        // SAFETY: valid AVFAudio objects on the main thread. The tap only borrows
        // channel zero for this callback, at the stride and length AVFAudio supplies.
        unsafe {
            let engine = AVAudioEngine::new();
            let input = engine.inputNode();
            let format = input.outputFormatForBus(0);
            let rate = format.sampleRate() as u32;
            if input.inputFormatForBus(0).channelCount() == 0
                || format.channelCount() == 0
                || rate == 0
            {
                return Err("No audio input on this Mac".into());
            }
            let send = frames.clone();
            let failed = lost.clone();
            let tap = RcBlock::new(
                move |buffer: NonNull<AVAudioPCMBuffer>, _: NonNull<AVAudioTime>| {
                    let buffer = buffer.as_ref();
                    let count = buffer.frameLength() as usize;
                    if count == 0 || failed.load(Ordering::Relaxed) {
                        return;
                    }
                    let Some(channels) = NonNull::new(buffer.floatChannelData()) else {
                        failed.store(true, Ordering::Relaxed);
                        return;
                    };
                    let samples = channels.read().as_ptr();
                    let stride = buffer.stride();
                    let mut bytes = Vec::with_capacity(count * 2);
                    let mut power = 0.0;
                    for i in 0..count {
                        let sample = *samples.add(i * stride);
                        power += sample * sample;
                        bytes.extend_from_slice(&((sample * 32768.0) as i16).to_le_bytes());
                    }
                    if send.try_send(Frame::Samples(bytes)).is_err() {
                        failed.store(true, Ordering::Relaxed);
                    }
                    let db = 10.0 * (power / count as f32).max(1e-12).log10();
                    level(((db + 50.0) / 40.0).clamp(0.0, 1.0));
                },
            );
            input.installTapOnBus_bufferSize_format_block(
                0,
                1024,
                Some(&format),
                RcBlock::as_ptr(&tap),
            );
            engine.prepare();
            if let Err(e) = engine.startAndReturnError() {
                input.removeTapOnBus(0);
                return Err(e.localizedDescription().to_string());
            }
            Ok(Self {
                engine,
                frames,
                lost,
                rate,
            })
        }
    }

    pub fn stop(self) {
        let frames = self.frames.clone();
        let lost = self.lost.clone();
        let rate = self.rate;
        drop(self);
        let _ = frames.try_send(if lost.load(Ordering::Relaxed) {
            Frame::Overrun
        } else {
            Frame::Finish(rate)
        });
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        // SAFETY: only a started engine with an installed tap gets here.
        unsafe {
            self.engine.stop();
            self.engine.inputNode().removeTapOnBus(0);
        }
    }
}
