import { $, clamp, el, btn, slider, bindNumber, num, pressed, press, tell, colors } from "./ui.js";
import { transport } from "./player.js";

const bar = (s = "................") => ({
  notes: [...s].map((c) => ({ x: 0.8, X: 1, o: 0.4, r: -0.8 })[c] || 0),
  parts: [],
});
function track(pad, a, b = a) {
  return {
    pad,
    pattern: { A: bar(a), B: bar(b) },
    gain: 0.86,
    pan: 0,
    speed: 1,
    pitch: 0,
    mode: 0,
    bpm: 0,
    meter: 4,
    chance: 1,
    jitter: 0,
    tail: 0,
    fade: 10,
    ease: 0,
    reverse: false,
    duck: 0,
    choke: false,
    mute: false,
    solo: false,
  };
}
function demo() {
  const rows = [
    track(0, "X...x...X.x.x...", "X..x..x.X...x.x."),
    track(1, "....X.......X...", "....X....o..X..."),
    track(2, "x.o.x.o.x.o.x.o.", "x.oxx.o.x.o.x.ox"),
    track(3, "......x.......x.", "..x.......x....."),
    track(4, "............x...", "....x.......x..."),
    track(5, "...o......x.....", ".......o..x....r"),
    track(6, "...............o", "..........o.xx.."),
    track(7, "..o.............", "......o........."),
  ];
  rows[2].choke = rows[3].choke = true;
  rows[5].pan = -0.35;
  rows[7].pan = 0.45;
  rows[6].pattern.B.parts.push({ from: 14, to: 16, notes: [0.55, 0.7, 1] });
  return rows;
}
function select(parent, title, id, list, value, action) {
  const label = el(parent, "label", "", title + " ");
  const node = el(label, "select");
  node.id = id;
  for (const [v, text] of list) node.add(new Option(text, v));
  node.value = value;
  node.onchange = () => action(+node.value);
  return node;
}
function number(parent, title, id, min, max, value, action) {
  const label = el(parent, "label", "", title + " ");
  const node = el(label, "input");
  Object.assign(node, { type: "number", id, min, max, value });
  bindNumber(node, action);
  return node;
}
export function sequencer(pads, api) {
  let rows = demo(),
    index = 0,
    pattern = "A";
  const area = $("grid"),
    parts = $("parts"),
    basic = $("basic"),
    choices = $("trackChoices");
  const row = () => rows[index],
    current = () => row().pattern[pattern];
  function project() {
    const solo = rows.some((r) => r.solo);
    return {
      bpm: +$("bpm").value,
      bars: +$("length").value,
      swing: $("swing").value / 100,
      master: $("master").value / 100,
      seed: +$("seed").value,
      rows: rows.map(({ pattern: p, mute, solo: active, ...data }) => ({
        ...data,
        gain: mute || (solo && !active) ? 0 : data.gain,
        bars: [...$("order").value].map((k) => p[k]),
      })),
    };
  }
  const player = transport(pads, api, project, paint);
  const change = () => {
    paths = null;
    player.changed();
  };
  $("saveStem").onclick = () => player.save(index);
  function redraw() {
    grid();
    inspector();
    change();
  }
  function choose(i) {
    index = i;
    grid();
    inspector();
  }
  function showPattern(p) {
    pattern = p;
    $("patterns").replaceChildren();
    for (const name of ["A", "B"]) {
      const button = btn($("patterns"), name, () => {
        if (pressed("follow")) press("follow", false);
        showPattern(name);
      });
      button.setAttribute("aria-pressed", name === p);
    }
    $("copy").textContent = p === "A" ? "A → B" : "B → A";
    choose(index);
  }
  function padOptions() {
    const options = document.createDocumentFragment();
    pads.forEach((p, i) => options.append(new Option(p.name, i)));
    $("addPad").replaceChildren(options);
    $("addPad").value = pads.length - 1;
    inspector();
    player.changed(true);
  }
  function add(pad) {
    if (rows.length >= 16) {
      tell("トラックは16本までです", true);
      return false;
    }
    rows.push(track(pad, "x..............."));
    choose(rows.length - 1);
    change();
    tell("先頭のステップに音を置きました");
    return true;
  }
  function erase(pad) {
    if (rows.some((r) => r.pad === pad)) {
      tell("使用中です。トラックの音を変更してから削除してください。", true);
      return false;
    }
    for (const r of rows) if (r.pad > pad) r.pad--;
    pads.splice(pad, 1);
    padOptions();
    grid();
    return true;
  }
  // 1 マスに強さと再生方向を同時に記録する。負の強さは逆向きの発音。
  function cells(parent, notes, i, overrides = []) {
    const group = el(parent, "div", "cells");
    for (let k = 0; k < notes.length; k++) {
      const part = overrides.find((p) => k >= p.from && k < p.to);
      const button = btn(
        group,
        "",
        (event) => {
          if (i !== index) choose(i);
          if (part) {
            parts
              .querySelectorAll(".fragment")
              [overrides.indexOf(part)]?.querySelector("button")
              ?.focus();
            return;
          }
          const v = notes[k];
          notes[k] = event.shiftKey
            ? (Math.sign(v) || 1) * (Math.abs(v) === 1 ? 0.38 : 1)
            : v
              ? 0
              : +$("paint").value;
          grid();
          fillParts();
          change();
        },
        pads[rows[i].pad].name + " ステップ " + (k + 1),
      );
      if (Math.floor(k / 4) % 2 === 1) button.classList.add("alt");
      if (part) {
        button.classList.add("division");
        button.textContent = k === part.from ? "÷" + part.notes.length : "⋯";
        button.title = "下の細分割で編集";
        continue;
      }
      const v = notes[k];
      button.setAttribute("aria-pressed", v !== 0);
      if (v) {
        button.classList.add("note");
        button.style.setProperty("--v", Math.round(Math.abs(v) * 100) + "%");
        button.textContent = v < 0 ? "◀" : v === 1 ? "•" : "";
      }
      button.oncontextmenu = (ev) => {
        ev.preventDefault();
        notes[k] = -(notes[k] || 0.8);
        index = i;
        redraw();
      };
    }
  }
  function grid() {
    area.replaceChildren();
    area.style.minWidth =
      "calc(var(--track-width,320px) + " +
      Math.max(440, Math.max(...rows.map((r) => r.pattern[pattern].notes.length)) * 25) +
      "px)";
    const heading = el(area, "div", "row heading");
    const legend = el(heading, "span", "legend");
    el(legend, "b", "", "TRACK");
    el(legend, "b", "", "M / S");
    el(legend, "b", "", "GAIN");
    const numbers = el(heading, "div", "numbers");
    for (let k = 1; k <= current().notes.length; k++) el(numbers, "span", "", k);
    rows.forEach((r, i) => {
      const lane = el(area, "div", "row lane" + (index === i ? " selected" : ""));
      lane.style.setProperty("--color", colors[r.pad % 8]);
      const name = btn(lane, "", () => choose(i), pads[r.pad].name + " を編集", "track");
      el(name, "span", "dot");
      el(name, "b", "", pads[r.pad].name);
      for (const [prop, key, label] of [
        ["mute", "M", "ミュート"],
        ["solo", "S", "ソロ"],
      ]) {
        const b = btn(
          lane,
          key,
          () => {
            r[prop] = !r[prop];
            grid();
            change();
          },
          label,
          "ms" + (prop === "mute" && r.mute ? " muted" : ""),
        );
        b.setAttribute("aria-pressed", r[prop]);
      }
      const gain = el(lane, "input");
      Object.assign(gain, { type: "range", min: 0, max: 150, value: 100 * r.gain });
      gain.setAttribute("aria-label", pads[r.pad].name + " 音量");
      const update = () => {
        gain.style.setProperty("--fill", gain.value / 1.5 + "%");
        gain.title = gain.value + "%";
      };
      gain.oninput = () => {
        update();
        r.gain = gain.value / 100;
        if (index === i) {
          $("rowGain").value = gain.value;
          $("rowGain").refresh();
        }
        change();
      };
      update();
      const b = r.pattern[pattern];
      cells(lane, b.notes, i, b.parts);
    });
  }
  function fillParts() {
    parts.replaceChildren();
    const b = current(),
      n = b.notes.length;
    const box = el(parts, "div", "tools");
    el(box, "strong", "", "範囲を細分割");
    number(box, "開始", "from", 1, n, Math.max(1, n - 1), () => {});
    number(box, "終了", "to", 1, n, n, () => {});
    number(box, "分割数", "division", 2, 32, 3, () => {});
    btn(box, "適用", () => {
      const from = +$("from").value - 1,
        to = +$("to").value;
      if (from >= to || from < 0 || to > n || b.parts.some((p) => p.from < to && p.to > from))
        return tell("重ならない範囲を指定してください", true);
      b.parts.push({ from, to, notes: Array(+$("division").value).fill(0.8) });
      redraw();
    }).id = "applyPart";
    el(box, "span", "hint", "指定した両端を含みます。小節の長さは変わりません。");
    for (const part of b.parts) {
      const line = el(parts, "div", "fragment");
      el(line, "span", "", part.from + 1 + " – " + part.to + "  /  " + part.notes.length + "分割");
      cells(line, part.notes, index);
      btn(line, "元に戻す", () => {
        b.parts.splice(b.parts.indexOf(part), 1);
        redraw();
      });
    }
  }
  function inspector() {
    const r = row(),
      b = current();
    document.querySelector(".inspector").style.setProperty("--color", colors[r.pad % 8]);
    $("trackTitle").textContent = num(index + 1) + "　" + pads[r.pad].name + "　/　" + pattern;
    $("removeRow").disabled = rows.length === 1;
    basic.replaceChildren();
    choices.replaceChildren();
    $("trackControls").replaceChildren();
    select(
      basic,
      "音",
      "sound",
      pads.map((p, i) => [i, p.name]),
      r.pad,
      (x) => {
        r.pad = x;
        redraw();
      },
    );
    number(basic, "BPM（0 で同期）", "rowTempo", 0, 240, r.bpm, (x) => {
      r.bpm = x ? Math.max(40, x) : 0;
      $("rowTempo").value = r.bpm;
      change();
    });
    select(
      basic,
      "拍子",
      "meter",
      [2, 3, 4, 5, 6, 7, 8].map((x) => [x, x + "/4"]),
      r.meter,
      (x) => {
        r.meter = x;
        change();
      },
    );
    number(basic, "ステップ数", "steps", 1, 64, b.notes.length, (x) => {
      if (x < b.notes.length && b.parts.some((p) => p.to > x)) {
        tell("末尾の細分割を元に戻してください", true);
        $("steps").value = b.notes.length;
        return;
      }
      b.notes = Array.from({ length: x }, (_, k) => b.notes[k] || 0);
      redraw();
    });
    select(
      basic,
      "ループ",
      "mode",
      [
        [0, "先頭へ"],
        [1, "折り返し"],
        [2, "譜面を逆順"],
      ],
      r.mode,
      (x) => {
        r.mode = x;
        change();
      },
    );
    fillParts();
    slider($("trackControls"), "トラック音量", "rowGain", 0, 150, 1, r.gain * 100, " %", (x) => {
      r.gain = x / 100;
      const gain = area.querySelectorAll(".lane input")[index];
      gain.value = x;
      gain.title = x + "%";
      gain.style.setProperty("--fill", x / 1.5 + "%");
      change();
    });
    for (const [prop, label, lo, hi, step, unit, mul = 1] of [
      ["pan", "パン（左 / 右）", -100, 100, 1, "", 100],
      ["speed", "速度", 0.25, 2, 0.01, " ×"],
      ["pitch", "移調", -12, 12, 1, " st"],
      ["chance", "発音確率", 0, 100, 1, " %", 100],
      ["jitter", "ヒューマナイズ", 0, 40, 1, " ms"],
      ["duck", "ダッキング", 0, 100, 1, " %", 100],
      ["fade", "末尾フェード", 1, 250, 1, " ms"],
    ]) {
      const control = slider(
        $("trackControls"),
        label,
        prop,
        lo,
        hi,
        step,
        r[prop] * mul,
        unit,
        (x) => {
          r[prop] = x / mul;
          change();
        },
      );
      if (prop === "duck") control.disabled = index === 0;
    }
    select(
      choices,
      "ステップの終端",
      "tail",
      [
        [0, "余韻を残す"],
        [1, "切る"],
        [2, "フェード"],
      ],
      r.tail,
      (x) => {
        r.tail = x;
        fadeMode();
        change();
      },
    );
    select(
      choices,
      "曲線",
      "ease",
      [
        [0, "スムーズ"],
        [1, "直線"],
        [2, "イーズイン"],
        [3, "イーズアウト"],
      ],
      r.ease,
      (x) => {
        r.ease = x;
        change();
      },
    );
    function fadeMode() {
      $("fade").disabled = $("ease").disabled = r.tail !== 2;
    }
    fadeMode();
    for (const [prop, name] of [
      ["reverse", "波形を逆再生"],
      ["choke", "チョークグループ"],
    ]) {
      const label = el(choices, "label", "check");
      const check = el(label, "input");
      check.type = "checkbox";
      check.checked = r[prop];
      check.onchange = () => {
        r[prop] = check.checked;
        change();
      };
      label.append(name);
    }
  }
  // 親ステップ番号と分割後の長さでカーソルを進める。折り返しでは両端を重複させない。
  function playbackPath(r, order) {
    const steps = [];
    for (const key of order) {
      const { notes, parts } = r.pattern[key];
      for (let i = 0; i < notes.length; ) {
        const part = parts.find((p) => p.from === i);
        const end = part ? part.to : i + 1,
          n = part ? part.notes.length : 1;
        for (let j = 0; j < n; j++)
          steps.push({
            key,
            from: i,
            to: end,
            duration: (end - i) / (n * notes.length),
            sub: part ? j : null,
          });
        i = end;
      }
    }
    if (r.mode === 1) steps.push(...steps.slice(1, -1).reverse());
    if (r.mode === 2) steps.reverse();
    let period = 0;
    for (const step of steps) {
      period += step.duration;
      step.until = period;
    }
    return { steps, period };
  }
  let paths;
  function paint(phase) {
    const pos = phase * +$("length").value;
    $("clock").textContent = [
      Math.floor(pos) + 1,
      (Math.floor(pos * 4) % 4) + 1,
      (Math.floor(pos * 16) % 4) + 1,
    ]
      .map(num)
      .join(".");
    document.querySelectorAll(".cells .now").forEach((n) => n.classList.remove("now"));
    if (phase === null) return;
    paths ??= rows.map((r) => playbackPath(r, $("order").value));
    const positions = rows.map((r, i) => {
      const { steps, period } = paths[i],
        local = (((pos * 4) / r.meter) * (r.bpm || +$("bpm").value)) / +$("bpm").value;
      return steps.find((s) => local % period < s.until) ?? steps[0];
    });
    if (pressed("follow") && pattern !== positions[index].key) showPattern(positions[index].key);
    area.querySelectorAll(".lane").forEach((line, i) => {
      const step = positions[i];
      if (step.key !== pattern) return;
      const children = line.querySelector(".cells").children;
      for (let k = step.from; k < step.to; k++) children[k]?.classList.add("now");
      if (index === i && step.sub !== null) {
        const p = current().parts.findIndex((p) => p.from === step.from);
        parts
          .querySelectorAll(".fragment")
          [p]?.querySelectorAll(".cells button")
          [step.sub]?.classList.add("now");
      }
    });
  }
  slider($("globalControls"), "スウィング", "swing", 0, 45, 1, 0, " %", change);
  slider($("globalControls"), "マスター", "master", 0, 120, 1, 78, " %", change);
  number($("globalControls"), "シード", "seed", 0, 99999, 42, change);
  bindNumber($("bpm"), change);
  $("length").onchange = $("order").onchange = change;
  $("follow").onclick = () => press("follow", !pressed("follow"));
  $("addTrack").onclick = () => add(+$("addPad").value);
  $("removeRow").onclick = () => {
    rows.splice(index, 1);
    index = Math.min(index, rows.length - 1);
    redraw();
  };
  $("copy").onclick = () => {
    for (const r of rows) r.pattern[pattern === "A" ? "B" : "A"] = structuredClone(r.pattern[pattern]);
    change();
    tell("全トラックの譜面をコピーしました");
  };
  $("empty").onclick = () => {
    const b = current();
    b.notes.fill(0);
    b.parts = [];
    redraw();
  };
  $("random").onclick = () => {
    const b = current();
    for (const arr of [b.notes, ...b.parts.map((p) => p.notes)])
      for (let i = 0; i < arr.length; i++) arr[i] = Math.random() < 0.4 ? +$("paint").value : 0;
    redraw();
  };
  $("restore").onclick = () => {
    if (!confirm("現在の譜面を初期パターンに戻しますか？ 登録したサンプルは残ります。")) return;
    player.stop();
    paths = null;
    rows = demo();
    index = 0;
    for (const [id, v] of Object.entries({
      bpm: 120,
      master: 78,
      swing: 0,
      length: 2,
      order: "AB",
      paint: 0.8,
      seed: 42,
    })) {
      $(id).value = v;
      $(id).refresh?.();
    }
    press("follow", true);
    showPattern("A");
  };
  showPattern("A");
  padOptions();
  return { stop: player.stop, padOptions, add, erase, change };
}
