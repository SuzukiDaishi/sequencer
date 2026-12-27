// 伸長によって memory.buffer が変わるので、ビューは領域確保の後に作る。
export const rate = 48000;
export async function load() {
  const response = await fetch(new URL("studio.wasm", import.meta.url));
  if (!response.ok) throw Error("studio.wasm の取得に失敗しました");
  const { instance } = await WebAssembly.instantiate(await response.arrayBuffer(), {});
  const w = instance.exports;
  function input(samples) {
    const p = w.input(samples.length);
    new Float32Array(w.memory.buffer, p, samples.length).set(samples);
  }
  function output() {
    return new Float32Array(w.memory.buffer, w.output(), w.result_len()).slice();
  }
  function compose(project) {
    const bytes = new TextEncoder().encode(JSON.stringify(project));
    const p = w.bytes(bytes.length);
    new Uint8Array(w.memory.buffer, p, bytes.length).set(bytes);
    if (!w.compose()) throw Error("譜面を生成できません。トラックや分割数を確認してください。");
    return output();
  }
  function wav(samples, channels) {
    input(samples);
    const n = w.encode(channels);
    if (!n) throw Error("WAV 変換に失敗しました");
    const p = w.bytes(n);
    return new Blob([new Uint8Array(w.memory.buffer, p, n)], { type: "audio/wav" });
  }
  return { w, input, output, compose, wav };
}
