// Rust が生成したインターリーブのステレオを、ブラウザが要求したフレーム数だけ渡す。
class LoopPlayer extends AudioWorkletProcessor {
  constructor() {
    super();
    this.position = 0;
    this.report = 0;
    this.port.onmessage = ({ data }) => {
      if (!data) {
        this.done = true;
        return;
      }
      const phase = this.pcm ? this.position / this.pcm.length : 0;
      this.pcm = data;
      this.position = 2 * Math.floor(phase * (data.length / 2));
    };
  }
  process(_, outputs) {
    if (this.done) return false;
    const [left, right] = outputs[0];
    if (!left || !this.pcm) return true;
    for (let i = 0; i < left.length; i++) {
      left[i] = this.pcm[this.position++];
      right[i] = this.pcm[this.position++];
      if (this.position >= this.pcm.length) this.position = 0;
    }
    this.report += left.length;
    if (this.report >= 800) {
      this.port.postMessage(this.position / this.pcm.length);
      this.report = 0;
    }
    return true;
  }
}
registerProcessor("loop-player", LoopPlayer);
