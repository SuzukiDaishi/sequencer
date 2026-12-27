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
  const seq = sequencer(pads, api);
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
    $("padCount").textContent = pads.length + " / 64";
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
      el(button, "b", "", name);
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
      ctx.fillStyle = "#ffffff42";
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
    return cuts.findIndex((v, i) => i > 0 && i < cuts.length - 1 && Math.abs(xAt(v - frame)) <= 7);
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
    cuts[drag] = clamp(snap(frame), cuts[drag - 1] + 1, cuts[drag + 1] - 1);
    choose(index);
  };
  wave.onlostpointercapture = wave.onpointercancel = () => {
    drag = -1;
  };
  wave.ondblclick = (e) => {
    const at = snap(point(e));
    if (cuts.length > 64) return tell("分割は64区間までです", true);
    if (cuts.includes(at)) return;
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
    const i = Math.min(index + 1, cuts.length - 2);
    cuts.splice(i, 1);
    choose(i - 1);
  };
  $("all").onclick = () => choose(-1);
  $("method").onchange = () => ($("count").disabled = $("method").value === "2");
  function divide(mode, n) {
    if (!w.divide(mode, n, Math.floor(Math.random() * 4294967296)))
      return tell("素材よりも分割数が多すぎます", true);
    cuts = Array.from(output());
    if ($("snap").checked)
      for (let i = 1; i < cuts.length - 1; i++)
        cuts[i] = clamp(w.snap(cuts[i]), cuts[i - 1] + 1, cuts[i + 1] - 1);
    choose(0);
  }
  $("divide").onclick = () => {
    $("count").value = clamp(Math.round(+$("count").value), 1, 64);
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
  for (const cfg of edits) slider($("editSliders"), cfg[1], cfg[0], ...cfg.slice(2), silence);
  for (const key of ["reverse", "normalize", "repeat"])
    $(key).onclick = () => {
      silence();
      press(key, !pressed(key));
    };
  function reset() {
    silence();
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
    if (
      !w.cut(
        a,
        b,
        $("gain").value / 100,
        +pressed("reverse"),
        +pressed("normalize"),
        $("fadeIn").value * 48,
        $("fadeOut").value * 48,
        +$("rate").value,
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
  function save(samples, channels, name) {
    try {
      download(api.wav(samples, channels), name + ".wav");
    } finally {
      input(data);
    }
  }
  $("saveSample").onclick = () => save(processed(), 1, $("name").value || "sample");
  function register(all) {
    const count = all ? cuts.length - 1 : 1;
    if (pads.length + count > 64) return tell("サンプルは64個まで登録できます", true);
    const size =
      pads.reduce((n, p) => n + p.samples.length, 0) +
      (all ? data.length : last - first) / +$("rate").value;
    if (size > rate * 240) return tell("登録できる長さは合計4分までです", true);
    const name = $("name").value.trim() || "Sample";
    if (all)
      for (let i = 0; i < count; i++)
        pads.push({
          name: name.replace(/ \d\d$/, "") + " " + num(i + 1),
          samples: processed(cuts[i], cuts[i + 1]),
        });
    else pads.push({ name, samples: processed() });
    bank();
    seq.padOptions();
    tell(count + " 個を登録しました。＋ でトラックに追加できます。");
    $("pads").lastElementChild.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }
  $("register").onclick = () => register(false);
  $("bulk").onclick = () => register(true);
  function use(samples, name, precut) {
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
      use(mono, file.name, false);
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
