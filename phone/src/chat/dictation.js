import { call } from "../data/transport.js";

// Send AAC fragments in order while recording. A fragment is not a standalone audio file.
export function record(mac, target, show) {
  let recorder, stream, session, limit;
  const control = {
    cancelled: false,
    stop() {
      if (recorder?.state === "recording") recorder.stop();
      stream?.getTracks().forEach(track => track.stop());
    },
    abort() { this.cancelled = true; this.stop(); },
  };

  async function run() {
    let sequence = 0;
    async function send(bytes) {
      for (let offset = 0; offset < bytes.length; offset += 256 * 1024) {
        if (control.cancelled) return;
        const data = bytes.subarray(offset, offset + 256 * 1024).toBase64();
        await call(mac, "dictation_audio", { session, sequence, data });
        sequence++;
      }
    }

    // Ask before prompting for microphone permission. A linked phone cannot enable dictation.
    session = await call(mac, "start_dictation", target);
    if (control.cancelled) return;
    if (!window.MediaRecorder || !navigator.mediaDevices?.getUserMedia) {
      throw new Error("This browser doesn't support microphone recording.");
    }
    const mp4 = ["audio/mp4;codecs=mp4a.40.2", "audio/mp4"].find(type => window.MediaRecorder.isTypeSupported(type));
    stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1 } });
    if (control.cancelled) return;
    const options = { audioBitsPerSecond: 24000 };
    if (mp4) options.mimeType = mp4;
    recorder = new window.MediaRecorder(stream, options);
    const fallback = [];
    let pending = Promise.resolve(), failure, size = 0;
    await new Promise((resolve, reject) => {
      recorder.ondataavailable = ({ data }) => {
        if (!data.size || control.cancelled || failure) return;
        size += data.size;
        if (size > 10 * 1024 * 1024) {
          failure = new Error("Recording too large.");
          control.stop();
        } else if (mp4) {
          pending = pending.then(async () => {
            if (!failure && !control.cancelled) await send(new Uint8Array(await data.arrayBuffer()));
          }).catch(e => { failure = e; control.stop(); });
        } else {
          fallback.push(data);
        }
      };
      recorder.onstop = resolve;
      recorder.onerror = e => reject(e.error || new Error("Recording failed."));
      recorder.start(2000);
      limit = setTimeout(() => control.stop(), 299000);
      show("recording");
    });
    if (control.cancelled) return;
    show("transcribing");
    await pending;
    if (failure) throw failure;

    // WebM-only browsers decode locally to one 16 kHz PCM channel. Recognition still runs on the Mac.
    let sampleRate;
    if (!mp4) {
      sampleRate = 16000;
      const decoder = new window.OfflineAudioContext(1, 1, sampleRate);
      const buffer = await decoder.decodeAudioData(await new Blob(fallback).arrayBuffer());
      const samples = buffer.getChannelData(0);
      const pcm = Int16Array.from(samples, s => Math.max(-32768, Math.min(32767, s * 32768)));
      await send(new Uint8Array(pcm.buffer));
    }
    if (control.cancelled) return;
    const result = await call(mac, "finish_dictation", { session, sequence, sampleRate });
    session = null;
    return result.text;
  }

  control.result = run().finally(() => {
    clearTimeout(limit);
    control.stop();
    if (session) call(mac, "cancel_dictation", { session }).catch(() => {});
  });
  return control;
}
