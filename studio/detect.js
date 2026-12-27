// 解析専用のインスタンス。編集中の波形や再生 Worker のメモリーと分離する。
import { load, rate } from "./bridge.js";

self.onmessage = async ({ data: { channels, sampleRate, bpm } }) => {
  try {
    const { w, output } = await load();
    const width = channels.length;
    const length = channels[0].length * width;
    const ptr = w.input(length);
    const input = new Float32Array(w.memory.buffer, ptr, length);
    channels.forEach((pcm, ch) => {
      for (let i = 0; i < pcm.length; i++) input[i * width + ch] = pcm[i];
    });
    if (!w.detect(sampleRate, width, bpm)) throw Error("打音を解析できませんでした");
    const data = output();
    const frame = (n) => Math.round((n * rate) / sampleRate);
    const hits = [];
    for (let i = 0; i < data.length; i += 5) {
      hits.push({
        start: frame(data[i]),
        attack: frame(data[i + 1]),
        peak: frame(data[i + 2]),
        score: data[i + 3],
        weak: !!data[i + 4],
      });
    }
    self.postMessage({ hits });
  } catch (e) {
    self.postMessage({ error: e.message });
  }
};
