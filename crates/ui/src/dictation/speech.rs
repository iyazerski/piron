use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_avf_audio::{AVAudioEngine, AVAudioPCMBuffer, AVAudioTime};
use objc2_foundation::NSError;
use objc2_speech::{
    SFSpeechAudioBufferRecognitionRequest, SFSpeechRecognitionResult, SFSpeechRecognitionTask,
    SFSpeechRecognizer, SFSpeechRecognizerAuthorizationStatus,
};
use rune::privacy::{self, Permission, PermissionStatus};
use unicode_segmentation::UnicodeSegmentation;

use super::{Allowed, Heard, join};

/// The recognizer's error for a session that ended before any speech.
const NO_SPEECH: isize = 1110;
const SETTINGS: &str = "Allow Piron in System Settings ▸ Privacy & Security";

/// A running session; dropping it stops listening and drops what's unheard.
pub struct Listening {
    engine: Retained<AVAudioEngine>,
    request: Retained<SFSpeechAudioBufferRecognitionRequest>,
    task: Retained<SFSpeechRecognitionTask>,
}

pub fn authorize(done: impl FnOnce(Allowed) + Send + 'static) {
    // SAFETY: the status is a plain class property.
    match unsafe { SFSpeechRecognizer::authorizationStatus() } {
        SFSpeechRecognizerAuthorizationStatus::Authorized => microphone(done),
        SFSpeechRecognizerAuthorizationStatus::NotDetermined => {
            // The block can be copied. Consume the callback only once.
            let done = Mutex::new(Some(done));
            let asked = RcBlock::new(move |status: SFSpeechRecognizerAuthorizationStatus| {
                let Some(done) = done
                    .lock()
                    .expect("the dictation callback lock is poisoned")
                    .take()
                else {
                    return;
                };
                if status == SFSpeechRecognizerAuthorizationStatus::Authorized {
                    microphone(done);
                } else {
                    done(Err(format!("Speech recognition is off. {SETTINGS}.")));
                }
            });
            // SAFETY: the binary's Info.plist explains the request, which
            // macOS requires; the block is copied and may run on any queue.
            unsafe { SFSpeechRecognizer::requestAuthorization(&asked) };
        }
        _ => done(Err(format!("Speech recognition is off. {SETTINGS}."))),
    }
}

fn microphone(done: impl FnOnce(Allowed) + Send + 'static) {
    privacy::request(Permission::Microphone, move |status| {
        done(match status {
            PermissionStatus::Granted => Ok(()),
            PermissionStatus::Unsupported => Err("No audio input on this Mac".into()),
            _ => Err(format!("The microphone is off. {SETTINGS}.")),
        });
    });
}

impl Listening {
    /// Require authorization; level callbacks run on the audio thread, transcripts on the main thread.
    pub fn start(heard: impl Fn(Heard) + Send + Sync + 'static) -> Result<Self, String> {
        let heard = Arc::new(heard);
        // SAFETY: plain Speech and AVFAudio calls on the main thread, with
        // valid objects. The recognizer reports on the main queue, its default.
        unsafe {
            let recognizer = SFSpeechRecognizer::new();
            if !recognizer.isAvailable() {
                return Err("Speech recognition isn't available right now".into());
            }
            let request = SFSpeechAudioBufferRecognitionRequest::new();
            request.setShouldReportPartialResults(true);
            request.setAddsPunctuation(true);
            // On the Mac, when it can: private, and with no time limit.
            if recognizer.supportsOnDeviceRecognition() {
                request.setRequiresOnDeviceRecognition(true);
            }
            let engine = AVAudioEngine::new();
            let input = engine.inputNode();
            let hw = input.inputFormatForBus(0);
            let format = input.outputFormatForBus(0);
            if hw.channelCount() == 0
                || hw.sampleRate() <= 0.0
                || format.channelCount() == 0
                || format.sampleRate() <= 0.0
            {
                return Err("No audio input on this Mac".into());
            }
            let feed = request.clone();
            let loud = heard.clone();
            let tap = RcBlock::new(
                move |buffer: NonNull<AVAudioPCMBuffer>, _: NonNull<AVAudioTime>| {
                    let buffer = buffer.as_ref();
                    feed.appendAudioPCMBuffer(buffer);
                    if let Some(level) = level(buffer) {
                        loud(Heard::Level(level));
                    }
                },
            );
            input.installTapOnBus_bufferSize_format_block(
                0,
                1024,
                Some(&format),
                RcBlock::as_ptr(&tap),
            );
            let transcript = RefCell::new(Transcript::default());
            let handler = RcBlock::new(
                move |result: *mut SFSpeechRecognitionResult, error: *mut NSError| {
                    if let Some(result) = result.as_ref() {
                        let current = result.bestTranscription().formattedString().to_string();
                        // Metadata comes with the last result before a pause.
                        let pause = result.speechRecognitionMetadata().is_some();
                        let words = transcript.borrow_mut().take(&current, pause);
                        heard(Heard::Words(words));
                        if result.isFinal() {
                            heard(Heard::Done);
                        }
                    } else if let Some(error) = error.as_ref() {
                        heard(if error.code() == NO_SPEECH {
                            Heard::Done
                        } else {
                            Heard::Failed(error.localizedDescription().to_string())
                        });
                    }
                },
            );
            let task = recognizer.recognitionTaskWithRequest_resultHandler(&request, &handler);
            engine.prepare();
            if let Err(e) = engine.startAndReturnError() {
                input.removeTapOnBus(0);
                task.cancel();
                return Err(e.localizedDescription().to_string());
            }
            Ok(Self {
                engine,
                request,
                task,
            })
        }
    }

    pub fn stop(&self) {
        // SAFETY: valid objects; stopping twice is harmless.
        unsafe {
            self.engine.stop();
            self.engine.inputNode().removeTapOnBus(0);
            self.request.endAudio();
        }
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: a valid task; cancelling a finished one does nothing.
        unsafe { self.task.cancel() };
    }
}

/// How loud `buffer` is, from 0 for silence to 1 for loud speech.
///
/// # Safety
/// `buffer` must be a valid buffer from the tap, alive for the call.
unsafe fn level(buffer: &AVAudioPCMBuffer) -> Option<f32> {
    // SAFETY: `buffer` is valid for the duration of the tap callback.
    let (frames, stride, channels_count) = unsafe {
        (
            buffer.frameLength() as usize,
            buffer.stride(),
            buffer.format().channelCount(),
        )
    };
    if frames == 0 || stride == 0 || channels_count == 0 {
        return None;
    }
    // SAFETY: format has at least one channel, `floatChannelData` is non-null,
    // and channel 0 holds `frames` float samples spaced by `stride` elements.
    let samples = unsafe {
        let channels = NonNull::new(buffer.floatChannelData())?;
        let count = frames.checked_mul(stride)?;
        std::slice::from_raw_parts(channels.read().as_ptr(), count)
    };
    let sum: f32 = samples.iter().step_by(stride).map(|s| s * s).sum();
    let rms = (sum / frames as f32).sqrt();
    // Speech sits between about -50 dBFS (quiet) and -10 dBFS (loud).
    let db = 20.0 * rms.max(1e-6).log10();
    Some(((db + 50.0) / 40.0).clamp(0.0, 1.0))
}

/// Speech restarts after pauses and may repeat the last phrase or entire transcript when stopped.
#[derive(Default)]
struct Transcript {
    said: String,
    said_words: Vec<String>,
    /// The words of the transcription kept at the last pause, until another
    /// starts.
    kept: Option<Vec<String>>,
}

impl Transcript {
    fn take(&mut self, current: &str, pause: bool) -> String {
        let current_words = words(current);
        if self.kept.as_ref() == Some(&current_words) {
            return self.said.clone();
        }
        if !self.said.is_empty() && current_words.starts_with(&self.said_words) {
            return current.to_owned();
        }
        let heard = join(&self.said, current);
        if pause {
            self.said = heard.clone();
            self.said_words.extend_from_slice(&current_words);
            self.kept = Some(current_words);
        } else {
            self.kept = None;
        }
        heard
    }
}

fn words(s: &str) -> Vec<String> {
    s.unicode_words().map(str::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::Transcript;

    #[test]
    fn keeps_each_pause_once() {
        let mut t = Transcript::default();
        let steps = [
            ("Nice", false, "Nice"),
            ("Nice it works", true, "Nice it works"),
            ("Really", false, "Nice it works Really"),
            ("Really well", true, "Nice it works Really well"),
            ("Really well.", false, "Nice it works Really well"),
        ];
        for (current, pause, heard) in steps {
            assert_eq!(t.take(current, pause), heard, "after {current:?}");
        }
        let mut t = Transcript::default();
        t.take("Nice it works", true);
        assert_eq!(
            t.take("Nice, it works really well.", false),
            "Nice, it works really well."
        );
    }
}
