// Dictation on kwant's computer takes 16 kHz mono 16-bit sound, and browsers only record compressed
// files. This averages the microphone down to that rate and posts it in pieces of 0.1 s.
registerProcessor(
  'dictation-pcm',
  class extends AudioWorkletProcessor {
    out = new Int16Array(1600);
    at = 0;
    sum = 0;
    n = 0;
    step = 0;
    process([input]) {
      for (const s of input[0] ?? []) {
        this.sum += s;
        this.n++;
        this.step += 16000 / sampleRate;
        if (this.step < 1) continue;
        const v = Math.max(-1, Math.min(1, this.sum / this.n)) * 32767;
        this.sum = this.n = 0;
        // More than once only for a microphone under 16 kHz
        for (; this.step >= 1; this.step--) {
          this.out[this.at++] = v;
          if (this.at < this.out.length) continue;
          this.port.postMessage(this.out);
          this.out = new Int16Array(1600);
          this.at = 0;
        }
      }
      return true;
    }
  },
);
