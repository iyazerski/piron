// Flush the last partial block before signaling Stop.
class PcmRecorder extends AudioWorkletProcessor {
  constructor() {
    super();
    this.samples = new Float32Array(2 * sampleRate);
    this.used = 0;
    this.port.onmessage = () => {
      this.port.postMessage(this.samples.slice(0, this.used));
      this.port.postMessage(null);
      this.samples = null;
    };
  }

  process(inputs) {
    if (!this.samples) return false;
    const channel = inputs[0][0];
    if (!channel) return true;
    for (let i = 0; i < channel.length; i++) {
      this.samples[this.used++] = Math.max(-1, Math.min(1, channel[i]));
      if (this.used === this.samples.length) {
        this.port.postMessage(this.samples);
        this.used = 0;
      }
    }
    return true;
  }
}

registerProcessor("pcm-recorder", PcmRecorder);
