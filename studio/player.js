import { rate } from "./bridge.js";
import { $, running, tell, download } from "./ui.js";
let context, preview, worklet;
export function audio() {
  if (!context) context = new AudioContext({ sampleRate: rate });
  if (context.state !== "running") context.resume();
  return context;
}
export function silence() {
  if (preview) {
    preview.stop();
    preview = null;
  }
  running("listen", false);
  $("cursor").hidden = true;
  document.querySelector(".pad.active")?.classList.remove("active");
}
export function audition(samples, loop = false, onFrame) {
  silence();
  const ctx = audio(),
    src = ctx.createBufferSource();
  const buffer = ctx.createBuffer(1, samples.length, rate);
  buffer.copyToChannel(samples, 0);
  src.buffer = buffer;
  src.loop = loop;
  src.connect(ctx.destination);
  src.onended = () => {
    if (preview === src) silence();
  };
  preview = src;
  const start = ctx.currentTime;
  src.start();
  if (onFrame) {
    running("listen", true);
    function draw() {
      if (src !== preview) return;
      onFrame(((ctx.currentTime - start) / buffer.duration) % 1);
      requestAnimationFrame(draw);
    }
    draw();
  }
}
export function transport(pads, api, project, paint) {
  const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
  let node,
    playing = false,
    version = 0,
    padsChanged = true,
    debounce,
    frameId,
    source;
  const pending = new Map();
  function render(stem) {
    const id = ++version;
    const data = { id, project: { ...project(), stem } };
    if (padsChanged) data.pads = pads.map((p) => p.samples);
    worker.postMessage(data);
    padsChanged = false;
    return new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
  }
  worker.onmessage = ({ data: { id, pcm, error } }) => {
    const reply = pending.get(id);
    pending.delete(id);
    if (error) {
      padsChanged = true;
      reply.reject(Error(error));
    } else reply.resolve(pcm);
  };
  worker.onerror = () => {
    for (const req of pending.values()) req.reject(Error("音声の生成に失敗しました"));
    pending.clear();
  };
  function stop() {
    playing = false;
    clearTimeout(debounce);
    cancelAnimationFrame(frameId);
    if (node) {
      node.port.postMessage(null);
      node.disconnect();
      node = null;
    }
    if (source) {
      source.stop();
      source = null;
    }
    running("play", false);
    paint(null);
  }
  let token = 0;
  async function refresh() {
    const job = ++token;
    try {
      const ctx = audio();
      worklet ??=
        ctx.audioWorklet && ctx.sampleRate === rate
          ? ctx.audioWorklet.addModule("./worklet.js").then(
              () => true,
              () => false,
            )
          : Promise.resolve(false);
      const [pcm, ok] = await Promise.all([render(), worklet]);
      if (job !== token || !playing) return;
      if (ok) {
        if (!node) {
          node = new AudioWorkletNode(ctx, "loop-player", {
            numberOfInputs: 0,
            outputChannelCount: [2],
          });
          const own = node;
          node.port.onmessage = (e) => {
            if (own === node) paint(e.data);
          };
          node.connect(ctx.destination);
        }
        node.port.postMessage(pcm, [pcm.buffer]);
      } else {
        // AudioWorklet 非対応・出力レート固定のブラウザでは Web Audio がリサンプルする。
        const buf = ctx.createBuffer(2, pcm.length / 2, rate);
        for (let ch = 0; ch < 2; ch++) {
          const out = buf.getChannelData(ch);
          for (let i = 0; i < out.length; i++) out[i] = pcm[i * 2 + ch];
        }
        const phase = source ? ((ctx.currentTime - source.epoch) / source.buffer.duration) % 1 : 0;
        if (source) source.stop();
        source = ctx.createBufferSource();
        source.buffer = buf;
        source.loop = true;
        source.connect(ctx.destination);
        source.epoch = ctx.currentTime - phase * buf.duration;
        source.start(0, phase * buf.duration);
        cancelAnimationFrame(frameId);
        function tick() {
          paint(((ctx.currentTime - source.epoch) / buf.duration) % 1);
          frameId = requestAnimationFrame(tick);
        }
        tick();
      }
    } catch (e) {
      if (job === token) {
        stop();
        tell(e.message, true);
      }
    }
  }
  $("play").onclick = () => {
    if (playing) return stop();
    silence();
    playing = true;
    running("play", true);
    refresh();
  };
  async function save(stem) {
    const single = stem !== undefined;
    const button = $(single ? "saveStem" : "saveSong");
    button.disabled = true;
    try {
      download(
        api.wav(await render(stem), single ? 1 : 2),
        single ? "track-" + (stem + 1) + ".wav" : "sequencer.wav",
      );
    } catch (e) {
      tell(e.message, true);
    } finally {
      button.disabled = false;
    }
  }
  $("saveSong").onclick = () => save();
  return {
    save,
    stop,
    changed(updatePads = false) {
      if (updatePads) padsChanged = true;
      if (!playing) return;
      token++;
      clearTimeout(debounce);
      debounce = setTimeout(refresh, 90);
    },
  };
}
