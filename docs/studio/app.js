import { load, rate } from "./bridge.js";
import { $, btn, slider, el, clamp, num, icon, colors, press, pressed, download, tell } from "./ui.js";
import { audition, silence } from "./player.js";
import { sequencer } from "./sequencer.js";

function boot(api) {
  const { w, input, output } = api;
  function stock(id) {
    w.stock(id);
    return output();
  }
  const pads = ["Kick", "Snare", "Closed Hat", "Open Hat", "Clap", "Rim", "Tom", "Bell"].map(
    (name, i) => ({ name, samples: stock(i) }),
  );
  const seq = sequencer(pads, { ...api, wav: encode });
  function tab(wave) {
    silence();
    seq.stop();
    press("waveTab", wave);
    press("seqTab", !wave);
    $("seqPage").hidden = wave;
    $("wavePage").hidden = !wave;
    if (wave) draw();
    window.scrollTo(0, 0);
  }
  $("waveTab").onclick = () => tab(true);
  $("seqTab").onclick = () => tab(false);
  window.addEventListener("keydown", (e) => {
    if (e.code === "Space" && !e.repeat && !e.target.matches("input,select,button:focus-visible,a")) {
      e.preventDefault();
      $(pressed("seqTab") ? "play" : "listen").click();
    }
  });
  // Canvas の 1 列に含まれる最大・最小値を描く。間引きでアタックを落とさない。
  function canvas(node) {
    const dpr = window.devicePixelRatio || 1,
      width = node.clientWidth,
      height = node.clientHeight;
    node.width = width * dpr;
    node.height = height * dpr;
    const ctx = node.getContext("2d");
    ctx.scale(dpr, dpr);
    return { ctx, width, height };
  }
  function peaks(ctx, samples, width, y, amp, color, selected) {
    const scale = samples.length / width;
    for (let x = 0; x < width; x++) {
      const a = Math.floor(x * scale),
        end = Math.min(samples.length, Math.ceil((x + 1) * scale));
      let lo = 0,
        hi = 0;
      for (let j = a; j < end; j++) {
        lo = Math.min(lo, samples[j]);
        hi = Math.max(hi, samples[j]);
      }
      ctx.fillStyle = selected && a >= selected[0] && a < selected[1] ? "#68f0c6" : color;
      ctx.fillRect(x, y - hi * amp, 1, Math.max(1, (hi - lo) * amp));
    }
  }
  const mini = new ResizeObserver((entries) => {
    for (const { target: node } of entries) {
      if (!node.clientWidth) continue;
      const { ctx, width, height } = canvas(node);
      peaks(ctx, node.pcm, width, height / 2, height * 0.9, node.color);
    }
  });
  function bank() {
    mini.disconnect();
    $("pads").replaceChildren();
    $("padCount").textContent = pads.length + " 音";
    pads.forEach(({ name, samples }, i) => {
      const pad = el($("pads"), "div", "pad");
      pad.style.setProperty("--color", colors[i % 8]);
      const button = btn(
        pad,
        "",
        () => {
          if (pad.classList.contains("active")) return silence();
          audition(samples);
          pad.classList.add("active");
        },
        name + " を試聴",
        "sound",
      );
      const label = el(button, "b");
      const suffix = name.match(/ (\d{2,})$/);
      el(label, "span", "padName", suffix ? name.slice(0, suffix.index) : name);
      if (suffix) el(label, "span", "padNumber", suffix[1]);
      const c = el(button, "canvas");
      c.pcm = samples;
      c.color = colors[i % 8];
      mini.observe(c);
      btn(
        pad,
        "",
        () => {
          if (seq.add(i)) tab(false);
        },
        name + " をトラックに追加",
        "plus",
      ).innerHTML = "<i>" + icon("plus") + "</i>";
      if (i >= 8)
        btn(
          pad,
          "",
          () => {
            if (seq.erase(i)) bank();
          },
          name + " を削除",
          "delete",
        ).innerHTML = "<i>" + icon("bin") + "</i>";
    });
  }
  let data,
    sourceFile,
    detector,
    hits,
    cuts,
    index,
    first,
    last,
    drag = -1,
    filename;
  const wave = $("wave");
  const sec = (i) => (i / rate).toFixed(4),
    xAt = (x) => (x * wave.clientWidth) / data.length;
  function draw() {
    if (!wave.clientWidth || !data) return;
    const { width, height, ctx } = canvas(wave);
    const top = 28,
      mid = top + (height - top) / 2;
    ctx.fillStyle = "#101117";
    ctx.fillRect(0, 0, width, top);
    ctx.fillStyle = "#1a3433";
    ctx.fillRect(xAt(first), top, xAt(last - first), height - top);
    ctx.font = "11px monospace";
    const n = Math.max(2, Math.floor(width / 90));
    for (let i = 0; i < n * 5; i++) {
      const x = Math.floor((i * width) / (n * 5));
      ctx.fillStyle = i % 5 ? "#ffffff1a" : "#ffffff26";
      ctx.fillRect(x, i % 5 ? top - 4 : top - 8, 1, i % 5 ? 4 : height);
      if (i % 5 === 0) {
        ctx.fillStyle = "#9096ae";
        ctx.fillText((((data.length / rate) * i) / (5 * n)).toFixed(2) + "s", x + 6, 17);
      }
    }
    for (let i = 1; i < 4; i++) {
      ctx.fillStyle = "#ffffff0a";
      ctx.fillRect(0, top + (i * (height - top)) / 4, width, 1);
    }
    peaks(ctx, data, width, mid, (height - top) * 0.46, "#a99bfa", [first, last]);
    for (let i = 0; i < cuts.length - 1; i++) {
      const x = xAt(cuts[i]);
      ctx.fillStyle = hits?.get(cuts[i])?.weak ? "#ffc781" : "#ffffff42";
      ctx.fillRect(x, top, 1, height - top);
      if (xAt(cuts[i + 1] - cuts[i]) > 30) {
        ctx.fillStyle = i === index ? "#7ee8c6" : "#999db2";
        ctx.fillText(num(i + 1), x + 8, height - 10);
      }
    }
    for (const [p, dir] of [
      [first, 1],
      [last, -1],
    ]) {
      const x = xAt(p);
      ctx.fillStyle = "#6be9c1";
      ctx.fillRect(x - (dir < 0 ? 2 : 0), top, 2, height - top);
      ctx.beginPath();
      ctx.moveTo(x, top);
      ctx.lineTo(x + dir * 11, top);
      ctx.lineTo(x, top + 14);
      ctx.fill();
    }
  }
  new ResizeObserver(draw).observe(wave);
  function sync() {
    $("analysis").hidden = true;
    $("start").value = sec(first);
    $("end").value = sec(last);
    $("selection").textContent =
      (index < 0 ? "全体" : num(index + 1) + " / " + num(cuts.length - 1)) +
      "　" +
      ((last - first) / rate).toFixed(3) +
      " s";
    $("join").disabled = index < 0 || cuts.length <= 2;
    $("prevSlice").disabled = index <= 0;
    $("nextSlice").disabled = index >= cuts.length - 2;
    $("drumResults").hidden = !hits;
    $("fadeChoice").hidden = !hits?.size;
    $("fadeIn").disabled = $("fadeOut").disabled = !!hits?.size && $("autoFade").checked;
    if (hits) {
      const weak = Array.from(hits.values()).filter((hit) => hit.weak).length;
      $("nextWeak").disabled = !weak;
      $("hitCount").textContent = hits.size + " 打音　弱い候補 " + weak +
        (hasLead() ? "　冒頭の待ち時間は一括登録から除外" : "");
      if (index >= 0 && hits.get(cuts[index])?.weak) $("selection").textContent += "　弱い候補";
    }
    $("meta").textContent =
      (data.length / rate).toFixed(3) + " s  ·  48 kHz  ·  MONO  ·  " + (cuts.length - 1) + " slices";
    draw();
  }
  function choose(i) {
    silence();
    index = i;
    first = i < 0 ? 0 : cuts[i];
    last = i < 0 ? data.length : cuts[i + 1];
    $("name").value =
      (filename.replace(/\.[^.]*$/, "").slice(0, 26) || "Sample") + (i < 0 ? "" : " " + num(i + 1));
    sync();
  }
  function point(event) {
    const rect = wave.getBoundingClientRect();
    return clamp(Math.round(((event.clientX - rect.left) / rect.width) * data.length), 0, data.length);
  }
  function nearby(frame) {
    // 密集していても区間の中央をクリックすれば選択できるようにする。
    return cuts.findIndex((v, i) => {
      if (i === 0 || i === cuts.length - 1) return false;
      const gap = Math.min(v - cuts[i - 1], cuts[i + 1] - v);
      return Math.abs(xAt(v - frame)) <= Math.min(7, xAt(gap) / 4);
    });
  }
  function snap(n) {
    return $("snap").checked ? w.snap(n) : n;
  }
  wave.onpointerdown = (e) => {
    drag = nearby(point(e));
    if (drag !== -1) {
      if (index !== drag && index !== drag - 1) choose(drag);
      wave.setPointerCapture(e.pointerId);
    } else choose(Math.max(0, cuts.findIndex((v) => v > Math.min(point(e), data.length - 1)) - 1));
  };
  wave.onpointermove = (e) => {
    const frame = point(e);
    if (drag < 0) {
      wave.style.cursor = nearby(frame) >= 0 ? "ew-resize" : "crosshair";
      return;
    }
    cancelDetect();
    const old = cuts[drag];
    cuts[drag] = clamp(snap(frame), cuts[drag - 1] + 1, cuts[drag + 1] - 1);
    if (hits?.has(old)) {
      hits.set(cuts[drag], hits.get(old));
      if (old !== cuts[drag]) hits.delete(old);
    }
    choose(index);
  };
  wave.onlostpointercapture = wave.onpointercancel = () => {
    drag = -1;
  };
  wave.ondblclick = (e) => {
    const at = snap(point(e));
    if (cuts.includes(at)) return;
    cancelDetect();
    const i = cuts.findIndex((v) => v > at);
    cuts.splice(i, 0, at);
    choose(i);
  };
  $("start").onchange = $("end").onchange = (e) => {
    silence();
    if (e.target.value === "") return sync();
    const n = snap(Math.round(+e.target.value * rate));
    if (e.target === $("start")) first = clamp(n, 0, last - 1);
    else last = clamp(n, first + 1, data.length);
    sync();
  };
  $("join").onclick = () => {
    cancelDetect();
    const i = Math.min(index + 1, cuts.length - 2);
    const hit = hits?.get(cuts[i]);
    if (hit && i === 1 && hasLead()) hits.set(0, hit);
    hits?.delete(cuts[i]);
    cuts.splice(i, 1);
    choose(i - 1);
  };
  $("all").onclick = () => choose(-1);
  $("prevSlice").onclick = () => choose(index - 1);
  $("nextSlice").onclick = () => choose(index + 1);
  $("nextWeak").onclick = () => {
    for (let j = 1; j < cuts.length; j++) {
      const i = (index + j) % (cuts.length - 1);
      if (hits?.get(cuts[i])?.weak) return choose(i);
    }
  };
  function hasLead() {
    return hits?.size && !hits.has(0) && hits.has(cuts[1]);
  }
  function cancelDetect() {
    if (!detector) return;
    detector?.terminate();
    detector = null;
    $("divide").disabled = false;
    $("cancelDetect").hidden = true;
  }
  $("sliceBpm").oninput = cancelDetect;
  $("cancelDetect").onclick = () => {
    cancelDetect();
    tell("解析を中止しました");
  };
  $("method").onchange = () => {
    cancelDetect();
    const method = +$("method").value;
    $("count").disabled = method >= 2;
    $("count").hidden = method === 2;
    $("tempoHint").hidden = $("drumHint").hidden = method !== 2;
  };
  async function detect() {
    const bpm = +$("sliceBpm").value;
    if (!$("sliceBpm").checkValidity()) return $("sliceBpm").reportValidity();
    const worker = new Worker(new URL("./detect.js", import.meta.url), { type: "module" });
    detector = worker;
    $("divide").disabled = true;
    $("cancelDetect").hidden = false;
    tell("打音を解析しています…");
    function failed(error) {
      if (worker !== detector) return;
      cancelDetect();
      tell(error, true);
    }
    worker.onerror = () => failed("打音を解析できませんでした");
    worker.onmessage = ({ data: result }) => {
      if (worker !== detector) return;
      if (result.error) return failed(result.error);
      cancelDetect();
      hits = new Map(result.hits.map((hit) => [hit.start, hit]));
      cuts = [0, ...Array.from(hits.keys()).filter((n) => n > 0), data.length];
      choose(hasLead() ? 1 : 0);
      tell(hits.size ? hits.size + " 個の打音を検出しました" : "打音が見つかりませんでした");
    };
    try {
      // 編集用のモノラルとは別に、元ファイルから全チャンネルを解析する。
      let channels, sampleRate;
      if (sourceFile) {
        const ctx = new OfflineAudioContext(1, 1, 44100);
        const audio = await ctx.decodeAudioData(await sourceFile.arrayBuffer());
        if (worker !== detector) return;
        sampleRate = audio.sampleRate;
        channels = Array.from({ length: audio.numberOfChannels }, (_, i) => audio.getChannelData(i).slice());
      } else {
        sampleRate = rate;
        channels = [data.slice()];
      }
      worker.postMessage({ channels, sampleRate, bpm }, channels.map((c) => c.buffer));
    } catch {
      failed("解析用の波形を取得できませんでした");
    }
  }
  function divide(mode, n) {
    if (mode === 2) return detect();
    if (!w.divide(mode, n, Math.floor(Math.random() * 4294967296)))
      return tell("素材よりも分割数が多すぎます", true);
    hits = null;
    cuts = Array.from(output());
    if ($("snap").checked)
      for (let i = 1; i < cuts.length - 1; i++)
        cuts[i] = clamp(w.snap(cuts[i]), cuts[i - 1] + 1, cuts[i + 1] - 1);
    choose(0);
  }
  $("divide").onclick = () => {
    if (!$("count").disabled && (!$("count").value || !$("count").checkValidity()))
      return tell("分割数は素材のフレーム数以下の正の整数にしてください", true);
    divide(+$("method").value, +$("count").value);
  };
  $("analyze").onclick = () => {
    const box = $("analysis");
    box.replaceChildren();
    box.hidden = false;
    w.analyze(0, data.length);
    const bpm = output()[1];
    w.analyze(first, last);
    const [hz, , a, b] = output();
    el(
      box,
      "span",
      "",
      "推定 BPM " + (bpm ? bpm.toFixed(1) : "—") + "　選択音 " + (hz ? hz.toFixed(1) + " Hz" : "—"),
    );
    if (bpm >= 40 && bpm <= 240)
      btn(box, "BPM を適用", () => {
        $("bpm").value = Math.round(bpm);
        seq.change();
        tell("シーケンサーに適用しました");
      });
    if (b > a)
      btn(box, "ループ候補を選択", () => {
        first = a;
        last = b;
        press("repeat", true);
        silence();
        sync();
      });
  };
  const edits = [
    ["gain", "音量", 0, 200, 1, 100, " %"],
    ["rate", "再生速度", 0.25, 2, 0.01, 1, " ×"],
    ["fadeIn", "フェードイン", 0, 250, 1, 2, " ms"],
    ["fadeOut", "フェードアウト", 0, 250, 1, 8, " ms"],
  ];
  $("autoFade").onchange = () => {
    silence();
    sync();
  };
  for (const cfg of edits) slider($("editSliders"), cfg[1], cfg[0], ...cfg.slice(2), silence);
  for (const key of ["reverse", "normalize", "repeat"])
    $(key).onclick = () => {
      silence();
      press(key, !pressed(key));
    };
  function reset() {
    silence();
    $("autoFade").checked = true;
    for (const [k, , , , , v] of edits) {
      $(k).value = v;
      $(k).refresh();
    }
    press("reverse", false);
    press("normalize", false);
  }
  $("resetEdit").onclick = () => {
    reset();
    choose(index);
  };
  function processed(a = first, b = last) {
    const auto = hits?.size && $("autoFade").checked;
    const lead = Math.max(0, (hits?.get(a)?.attack ?? a) - a);
    if (
      !w.cut(
        a,
        b,
        $("gain").value / 100,
        +pressed("reverse"),
        +pressed("normalize"),
        auto ? 0 : $("fadeIn").value * 48,
        auto ? 0 : $("fadeOut").value * 48,
        +$("rate").value,
        auto ? lead + 1 : 0,
      )
    )
      throw Error("選択範囲を確認してください");
    return output();
  }
  $("listen").onclick = () => {
    if ($("listen").classList.contains("running")) return silence();
    audition(processed(), pressed("repeat"), (phase) => {
      $("cursor").hidden = false;
      $("cursor").style.left =
        xAt(first + (last - first) * (pressed("reverse") ? 1 - phase : phase)) + "px";
    });
  };
  // WAV エンコードも同じ Wasm の入力領域を使う。曲やステムの保存後も編集を続けられるように戻す。
  function encode(samples, channels) {
    try {
      return api.wav(samples, channels);
    } finally {
      input(data);
    }
  }
  $("saveSample").onclick = () => download(encode(processed(), 1), ($("name").value || "sample") + ".wav");
  function register(all) {
    const from = all && hasLead() ? 1 : 0;
    const count = all ? cuts.length - 1 - from : 1;
    const speed = +$("rate").value;
    let size = pads.reduce((n, p) => n + p.samples.length, 0);
    if (all) {
      for (let i = from; i < cuts.length - 1; i++)
        size += Math.ceil((cuts[i + 1] - cuts[i]) / speed);
    } else size += Math.ceil((last - first) / speed);
    if (size > rate * 240) return tell("登録できる長さは合計4分までです", true);
    const name = $("name").value.trim() || "Sample";
    if (all)
      for (let i = 0; i < count; i++)
        pads.push({
          name: name.replace(/ \d{2,}$/, "") + " " + num(i + 1),
          samples: processed(cuts[from + i], cuts[from + i + 1]),
        });
    else pads.push({ name, samples: processed() });
    bank();
    seq.padOptions();
    tell(count + " 個を登録しました。＋ でトラックに追加できます。");
    $("pads").lastElementChild.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }
  $("register").onclick = () => register(false);
  $("bulk").onclick = () => register(true);
  function use(samples, name, precut, file = null) {
    cancelDetect();
    drag = -1;
    sourceFile = file;
    hits = null;
    $("count").max = samples.length;
    const hint = name.match(/(?:^|[_ -])([6-9]\d|1\d\d|2[0-3]\d|240)(?:bpm)?(?=[_ .-]|$)/i);
    $("sliceBpm").value = precut ? 120 : (hint?.[1] ?? "");
    filename = name;
    $("filename").textContent = filename;
    data = samples;
    input(data);
    reset();
    cuts = [0, data.length];
    if (precut) divide(0, 8);
    else choose(0);
  }
  let fileId = 0;
  async function open(file) {
    if (!file) return;
    cancelDetect();
    const id = ++fileId;
    if (file.size > 48 * 1024 * 1024) return tell("48 MB 以下の音声を選んでください", true);
    try {
      silence();
      tell("音声を読み込んでいます…");
      const decode = new OfflineAudioContext(1, 1, rate);
      const sound = await decode.decodeAudioData(await file.arrayBuffer());
      if (id !== fileId) return;
      if (sound.duration > 120) return tell("2分以内の音声を選んでください", true);
      const mono = new Float32Array(sound.length);
      for (let ch = 0; ch < sound.numberOfChannels; ch++) {
        const pcm = sound.getChannelData(ch);
        for (let i = 0; i < mono.length; i++) mono[i] += pcm[i] / sound.numberOfChannels;
      }
      use(mono, file.name, false, file);
      tell("読み込みました。分割方法を選んでください。");
    } catch {
      tell("音声を開けませんでした。PCM WAV などをお試しください。", true);
    }
  }
  $("open").onclick = () => $("file").click();
  $("file").onchange = (e) => {
    open(e.target.files[0]);
    e.target.value = "";
  };
  $("drop").ondragover = (e) => {
    e.preventDefault();
    $("drop").classList.add("over");
  };
  $("drop").ondragleave = () => $("drop").classList.remove("over");
  $("drop").ondrop = (e) => {
    e.preventDefault();
    $("drop").classList.remove("over");
    open(e.dataTransfer.files[0]);
  };
  function demo() {
    fileId++;
    use(stock(8), "Studio Break.wav", true);
  }
  $("demo").onclick = demo;
  bank();
  demo();
  $("status").textContent = "Rust / Wasm　準備完了";
  $("status").className = "ready";
  document.querySelector("main").inert = false;
}
load()
  .then(boot)
  .catch((e) => {
    console.error(e);
    $("status").textContent = "読み込みに失敗しました。HTTP サーバーから開いてください。";
    tell("Wasm を読み込めませんでした。ページを再読み込みしてください。", true);
  });
