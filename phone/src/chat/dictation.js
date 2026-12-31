export function record(show) {
  let stop, worker, pending = Promise.resolve();
  const ready = Promise.withResolvers();
  const result = Promise.withResolvers();
  const control = {
    cancelled: false,
    stop() { stop?.(); stop = null; },
    abort() { this.cancelled = true; this.stop(); result.resolve(); },
  };

  async function capture() {
    // Avoid call processing and lossy MediaRecorder codecs. TinyASR expects 16 kHz mono PCM.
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
          let pcm = samples;
          if (context.sampleRate !== 16000) {
            const offline = new OfflineAudioContext(1, Math.ceil(samples.length * 16000 / context.sampleRate), 16000);
            const source = offline.createBufferSource();
            source.buffer = offline.createBuffer(1, samples.length, context.sampleRate);
            source.buffer.copyToChannel(samples, 0);
            source.connect(offline.destination);
            source.start();
            pcm = (await offline.startRendering()).getChannelData(0).slice();
          }
          worker.postMessage({ type: "audio", samples: pcm }, [pcm.buffer]);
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
      await pending;
    } finally {
      stop = null;
      clearTimeout(limit);
      stream.getTracks().forEach(track => track.stop());
      context?.close();
    }
  }

  async function run() {
    if (!window.AudioWorkletNode || !navigator.mediaDevices?.getUserMedia) {
      throw new Error("This browser doesn't support microphone recording.");
    }
    worker = new window.Worker("/chat/asr.js");
    worker.onerror = () => result.reject(new Error("Couldn't start TinyASR."));
    worker.onmessage = ({ data }) => {
      if (control.cancelled) return;
      switch (data.type) {
        case "confirm":
          if (!window.confirm("Download TinyASR (~36 MB) to transcribe English on this phone? Audio stays on this device.")) {
            return control.abort();
          }
          show("Downloading TinyASR…");
          worker.postMessage({ type: "prepare", download: true });
          break;
        case "ready": ready.resolve(); break;
        case "result": result.resolve(data.text); break;
        case "error": result.reject(new Error(data.message)); break;
      }
    };
    worker.postMessage({ type: "prepare" });
    await ready.promise;
    if (control.cancelled) return;
    await capture();
    if (control.cancelled) return;
    show("Transcribing…");
    worker.postMessage({ type: "finish" });
  }

  show("Preparing TinyASR…");
  run().catch(result.reject);
  control.result = result.promise.finally(() => {
    worker?.terminate();
    stop?.();
  });
  return control;
}
