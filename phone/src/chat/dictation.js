import { call } from "../data/transport.js";

export function record(mac, target, show) {
  let stop, session, sequence = 0, pending = Promise.resolve();
  const control = {
    cancelled: false,
    stop() { stop?.(); stop = null; },
    abort() { this.cancelled = true; this.stop(); },
  };

  async function capture() {
    if (!window.AudioWorkletNode || !navigator.mediaDevices?.getUserMedia) {
      throw new Error("This browser doesn't support microphone recording.");
    }

    // Avoid call processing and lossy MediaRecorder codecs. Sten uses 16 kHz mono PCM.
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: { channelCount: 1, echoCancellation: false, noiseSuppression: false, autoGainControl: false },
    });
    let context, limit;
    try {
      if (control.cancelled) return;
      context = new window.AudioContext({ sampleRate: 16000 });
      let source;
      try {
        source = context.createMediaStreamSource(stream);
      } catch (e) {
        // Before Firefox 148, the graph must run at the microphone's native rate.
        if (e.name !== "NotSupportedError") throw e;
        await context.close();
        context = new window.AudioContext();
        source = context.createMediaStreamSource(stream);
      }

      const stopped = Promise.withResolvers();
      stop = stopped.resolve;
      const ready = Promise.all([context.resume(), context.audioWorklet.addModule("/chat/pcm.js")]);
      await Promise.race([ready, stopped.promise]);
      if (control.cancelled) return;
      const recorder = new window.AudioWorkletNode(context, "pcm-recorder", {
        channelCount: 1, channelCountMode: "explicit", numberOfOutputs: 0,
      });

      recorder.port.onmessage = ({ data: samples }) => {
        if (!samples) return stopped.resolve();
        if (!samples.length || control.cancelled) return;
        pending = pending.then(async () => {
          if (control.cancelled) return;
          const data = new Uint8Array(samples.buffer).toBase64();
          await call(mac, "dictation_audio", { session, sequence, data });
          sequence++;
        });
        pending.catch(stopped.reject);
      };
      recorder.onprocessorerror = () => stopped.reject(new Error("Recording failed."));
      stop = () => {
        if (control.cancelled) return stopped.resolve();
        clearTimeout(limit);
        recorder.port.postMessage("stop");
        limit = setTimeout(() => stopped.reject(new Error("Recording interrupted.")), 2000);
      };
      stream.getAudioTracks()[0].onended = control.stop;
      source.connect(recorder);
      limit = setTimeout(control.stop, 299000);
      show("recording");
      await stopped.promise;
      return context.sampleRate;
    } finally {
      stop = null;
      clearTimeout(limit);
      stream.getTracks().forEach(track => track.stop());
      context?.close();
    }
  }

  async function run() {
    // Ask before prompting for microphone permission. A linked phone cannot enable dictation.
    session = await call(mac, "start_dictation", target);
    if (control.cancelled) return;
    const sampleRate = await capture();
    if (control.cancelled) return;
    show("transcribing");
    await pending;
    if (control.cancelled) return;
    const result = await call(mac, "finish_dictation", { session, sequence, sampleRate });
    session = null;
    return result.text;
  }

  control.result = run().finally(() => {
    if (session) call(mac, "cancel_dictation", { session }).catch(() => {});
  });
  return control;
}
