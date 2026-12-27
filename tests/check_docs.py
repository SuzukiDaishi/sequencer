"""設計資料のデモと、資料から取り出せる Rust コードの回帰テスト。"""

import itertools
import math
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import unittest
import wave

from playwright.sync_api import sync_playwright

DOCS = Path(__file__).resolve().parents[1] / "docs"


def compile_and_run(folder, source, *flags):
    subprocess.run(
        ["rustc", "--edition=2021", "-Dwarnings", source, *flags, "-o", "check"],
        cwd=folder, check=True,
    )
    subprocess.run([folder / "check"], cwd=folder, check=True)


class GuideTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        pw = sync_playwright().start()
        cls.addClassCleanup(pw.stop)
        cls.browser = pw.chromium.launch(executable_path=shutil.which("chromium"))
        cls.addClassCleanup(cls.browser.close)

    def setUp(self):
        self.page = self.browser.new_page()
        self.addCleanup(self.page.close)
        self.errors = []
        self.page.on("pageerror", lambda error: self.errors.append(str(error)))
        self.page.set_content((DOCS / "index.html").read_text(encoding="utf-8"))

    def tearDown(self):
        self.assertEqual(self.errors, [])

    def test_named_steps(self):
        page = self.page
        self.assertEqual(page.locator("#cueReadout").text_content(), "A → 逆B → 休 → D")
        self.assertIn('kit.pattern("A ~B . D")', page.locator("#cueCode").text_content())
        self.assertIn("Cue::Play('A'), Cue::Reverse('B'), Cue::Rest, Cue::Play('D')",
                      page.locator("#cueArray").text_content())
        self.assertTrue(page.locator("#cueSteps button").nth(2).is_disabled())
        # 波形を先頭から全サンプル照合。休符も 24,000 フレームを使う。
        page.evaluate("""() => {
            const pcm = mixCues();
            if (pcm.length !== 96000) throw Error("bar length");
            const sources = [drum(0), drum(1).reverse(), [], drum(2)];
            for (let i = 0; i < pcm.length; i++) {
                const sample = sources[Math.floor(i / 24000)][i % 24000] ?? 0;
                if (pcm[i] !== Math.fround(sample * .55)) throw Error("sample " + i);
            }
        }""")
        page.locator("#cueFlip").click()
        self.assertIn('"D . ~B A"', page.locator("#cueCode").text_content())
        page.locator("#cueSteps select").nth(1).select_option("B")
        self.assertIn('"D B ~B A"', page.locator("#cueCode").text_content())
        self.assertTrue(page.evaluate("""() => {
            const pcm = mixCues();
            return drum(1).every((x, i) => pcm[24000 + i] === Math.fround(x * .55)
                && pcm[48000 + cueSamples.B.length - 1 - i] === pcm[24000 + i]);
        }"""))
        page.locator("#cueSteps button").nth(2).click()
        self.assertIn('"D B B A"', page.locator("#cueCode").text_content())
        page.locator("#cueReset").click()
        self.assertEqual(page.locator("#cueReadout").text_content(), "A → 逆B → 休 → D")

    def test_cue_loops(self):
        page = self.page
        page.evaluate("window.originalCues = mixCues()")
        for mode, cycle in [("forward", [0, 1, 2, 3]), ("pingpong", [0, 1, 2, 3, 2, 1])]:
            page.locator("#cueLoop").select_option(mode)
            self.assertEqual(page.evaluate("cueOrder"), cycle * 2)
            self.assertEqual(page.locator("#cueDuration").text_content(),
                             f"1 周 {len(cycle)} マス · 試聴 {len(cycle)} 秒")
            page.evaluate("""order => {
                const pcm = mixCues();
                if (pcm.length !== order.length * cueLength) throw Error("duration");
                for (let i = 0; i < pcm.length; i++) {
                    const slot = order[Math.floor(i / cueLength)];
                    const src = slot * cueLength + i % cueLength;
                    if (pcm[i] !== window.originalCues[src]) throw Error("sample " + i);
                }
            }""", cycle * 2)
        page.locator("#cueReset").click()
        self.assertEqual(page.evaluate("cueOrder"), [0, 1, 2, 3])

    def test_cue_tail_and_silence(self):
        # 長い音を逆再生したとき、次の休符に入っても末尾まで再生する。
        self.page.evaluate("""() => {
            const long = new Float64Array(cueLength + 2);
            long[0] = 1;
            long[1] = 0.5;
            cueSamples.B = long;
            const pcm = mixCues();
            const rest = 2 * cueLength;
            if (pcm[rest] !== Math.fround(.275) || pcm[rest + 1] !== Math.fround(.55)
                || pcm[rest + 2] !== 0) throw Error("tail lost");
        }""")
        for slot in self.page.locator("#cueSteps select").all():
            slot.select_option(".")
        self.assertTrue(self.page.evaluate("mixCues().every(x => x === 0)"))
        self.assertIn('kit.pattern(". . . .")', self.page.locator("#cueCode").text_content())

    def test_generated_cues_compile(self):
        # 公開 API 案の song.track より前を、実際の教材と合わせてコンパイルする。
        cases = []
        modes = {"once": "", "forward": ".repeat(2)?",
                 "pingpong": ".looped(Loop::Times(2), LoopMode::PingPong)?"}
        for tokens, mode in itertools.product(["A ~B . D", ". . . .", "~B ~B ~B ~B", "D A B D"], modes):
            self.page.locator("#cueLoop").select_option(mode)
            self.page.evaluate("s => { cues = s.split(' '); drawCues(); }", tokens)
            for code_id in ["cueCode", "cueArray"]:
                code = self.page.locator("#" + code_id).text_content()
                body = code.removesuffix("song.track(kit, pattern)?;")
                cases.append(body + f'assert_eq!(pattern, kit.pattern("{tokens}")?{modes[mode]});')
        with tempfile.TemporaryDirectory() as tmp:
            source = (DOCS / "api_contract.rs").read_text(encoding="utf-8")
            path = Path(tmp) / "examples.rs"
            path.write_text(source + """
                #[test]
                fn exported() -> Result<(), Box<dyn std::error::Error>> {
                    let (a, b, d) = (Sample("A"), Sample("B"), Sample("D"));
            """ + "\n".join(cases) + "\nOk(())\n}", encoding="utf-8")
            compile_and_run(path.parent, path, "--test")

    def test_subdivide_range(self):
        # 1 フレームの信号で試聴位置を照合し、編集後の Rust 例も同じ位置で鳴らす。
        page = self.page
        page.evaluate("cueSamples.D = [1]")
        self.assertEqual(page.evaluate("mixSplit(true).length"), 96_000)
        self.assertEqual(page.evaluate("splitScore(true).filter(s => s.token === 'D').map(s => s.offset)"),
                         list(range(0, 96_000, 12_000)))
        snippets = []
        for start, end, count, rests in [(4, 8, 8, []), (4, 8, 7, [1, 5]), (15, 16, 3, [0]),
                                         (0, 1, 16, []), (0, 16, 5, list(range(5)))]:
            page.select_option("#splitStart", str(start))
            page.select_option("#splitEnd", str(end))
            page.select_option("#splitCount", str(count))
            for i in rests:
                page.locator("#splitEdit button").nth(i).click()
            expected = [i * 6_000 for i in range(0, start, 2)]
            expected += [start * 6_000 + (i * (end-start) * 6_000 + count//2) // count
                         for i in range(count) if i not in rests]
            expected += [i * 6_000 for i in range(end, 16) if i % 2 == 0]
            self.assertEqual(page.evaluate("""() => {
                const x = mixSplit();
                if (x.length !== 96000) throw Error("bar length");
                return x.reduce((positions, v, i) => {
                    if (v) positions.push(i);
                    return positions;
                }, []);
            }"""), expected)
            code = page.locator("#splitCode").text_content()
            self.assertIn(f"subdivide_range({start}..{end}, fill)", code)
            snippets.append(code)
            snippets.append(f'assert_eq!(hits.iter().map(|h| h.frame).collect::<Vec<_>>(), vec!{expected});')
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "ranges.rs"
            source = (DOCS / "api_contract.rs").read_text(encoding="utf-8")
            path.write_text(source + """
                #[test]
                fn exported_ranges() -> Result<(), Box<dyn std::error::Error>> {
            """ + "\n".join(snippets) + "\nOk(())\n}", encoding="utf-8")
            compile_and_run(path.parent, path, "--test")
        page.locator("#splitReset").click()
        self.assertIn("4..8", page.locator("#splitResult").text_content())
        self.assertEqual(page.locator("#splitEdit [aria-pressed=true]").count(), 8)

    def test_cancel_while_waiting_for_audio(self):
        self.page.evaluate("""async () => {
            for (const cancel of ["toggle", "edit", "loop", "leave"]) {
                let ready, attempted = false;
                audioContext = {
                    resume: () => new Promise(resolve => ready = resolve),
                    createBuffer: () => { attempted = true; }
                };
                const request = play("cues");
                if ($("cuePlay").textContent !== "キャンセル") throw Error("missing action");
                if (cancel === "toggle") $("cuePlay").click();
                if (cancel === "edit") $("cueFlip").click();
                if (cancel === "loop") $("cueLoop").dispatchEvent(new Event("change"));
                if (cancel === "leave") window.dispatchEvent(new Event("pagehide"));
                ready();
                await request;
                if (preview || playing || attempted || $("cueStatus").textContent ||
                    $("cuePlay").textContent !== "▶ 試聴") throw Error(cancel);
            }
        }""")

    def test_playback_race(self):
        # 先の resume が失敗しても、後から開始した音は止めない。
        result = self.page.evaluate("""async () => {
            let rejectFirst;
            audioContext = {
                currentTime: 0,
                resume: () => new Promise((_, fail) => rejectFirst = fail),
                createBuffer: () => ({copyToChannel() {}}),
                createBufferSource: () => ({connect() {}, start() {}, stop() {}, disconnect() {}})
            };
            const first = play();
            stop();
            audioContext.resume = async () => {};
            await play("cues");
            const second = playing;
            rejectFirst(new Error("cancelled"));
            await first;
            return [!!second && playing === second, preview, $("soundStatus").textContent];
        }""")
        self.assertEqual(result, [True, "cues", ""])

    def test_failed_start(self):
        result = self.page.evaluate("""async () => {
            let disconnected = false;
            audioContext = {
                currentTime: 0, resume: async () => {},
                createBuffer: () => ({copyToChannel() {}}),
                createBufferSource: () => ({
                    connect() {},
                    start() { throw new Error("failed"); },
                    stop() { throw new Error("stopping before start"); },
                    disconnect() { disconnected = true; }
                })
            };
            await play();
            return [!playing, disconnected, $("soundStatus").textContent];
        }""")
        self.assertEqual(result[:2], [True, True])
        self.assertIn("音声を開始できません", result[2])

    def settings(self, figure, expression):
        # 図の全選択肢を切り替え、実際に change ハンドラで再描画する。
        controls = self.page.locator(f"#{figure} select")
        options = controls.evaluate_all("all => all.map(s => Array.from(s.options, o => o.value))")
        for values in itertools.product(*options):
            result = controls.evaluate_all("""(all, values) => {
                all.forEach((s, i) => s.value = values[i]);
                all[0].dispatchEvent(new Event("change"));
                return """ + expression + ";}", values)
            yield values, result

    def test_track_clocks(self):
        for (song, hat, meter, division), result in self.settings(
            "trackClock",
            """[$("hatLane").children.length, $("hatLane").querySelectorAll(".bar-mark").length,
                $("trackTempoCode").textContent]""",
        ):
            with self.subTest(song=song, hat=hat, meter=meter, division=division):
                beats = 16 * int(song if hat == "follow" else hat) / int(song)
                self.assertEqual(result[0], math.ceil(beats * int(division)))
                self.assertEqual(result[1], math.ceil(beats / int(meter)))
                self.assertIn(" ".join(["x" * int(division)] * int(meter)), result[2])
                self.assertEqual("set_track_tempo" in result[2], hat != "follow")

    def test_nested_loops(self):
        for (inner, repeat, bpm, outer, count), result in self.settings(
            "loopFigure",
            """[$("loopHats").textContent, $("loopHats").querySelectorAll(".loop-start").length,
                $("loopCode").textContent, loopScore().cycle.map(e => e.name + e.slot),
                Array.from($("loopPulses").children, el => el.classList.contains("hit-on")),
                $("loopResult").textContent]""",
        ):
            with self.subTest(inner=inner, repeat=repeat, outer=outer, count=count, bpm=bpm):
                a = ["A0", "A1", "A2", "A3"]
                if inner == "pingpong":
                    a += ["A2", "A1"]
                phrase = a * int(repeat) + ["B0", "B1", "B2", "B3"]
                cycle = phrase if outer == "forward" else phrase + phrase[-2:0:-1]
                visible = math.ceil(16 * int(bpm) / 60)
                cycles = visible if count == "forever" else int(count)
                expected = (cycle * cycles)[:visible]
                self.assertEqual(result[3], cycle)
                self.assertEqual(result[4], [step in {"A0", "A2", "B0", "B2", "B3"} for step in expected])
                self.assertIn(f"1 周 {len(cycle)} マス", result[5])
                if inner == outer == "forward":
                    self.assertEqual(result[0], "".join(step[0] for step in expected[::4]))
                self.assertEqual(result[1], math.ceil(len(expected) / len(cycle)))
                rule = (f"repeat({repeat})" if inner == "forward" else
                        f"looped(Loop::Times({repeat}), LoopMode::PingPong)")
                self.assertIn(f"a.{rule}?.then(b)", result[2])
                times = "Loop::Forever" if count == "forever" else f"Loop::Times({count})"
                call = (f"set_track_loop(hats, {times})" if outer == "forward" else
                        f"set_track_loop_with(hats, {times}, LoopMode::PingPong)")
                self.assertIn(call, result[2])

    def test_loop_audio(self):
        # 1 サンプルの試験信号で、異なる時計の発音位置と周回の終端を検査する。
        page = self.page
        page.evaluate("() => { cueSamples.A = [1]; cueSamples.D = [1]; }")
        for name in ["phraseMode", "trackMode"]:
            page.locator("#" + name).select_option("pingpong")
        page.locator("#phraseCount").select_option("1")
        page.locator("#trackCount").select_option("1")
        page.locator("#loopTempo").select_option("100")
        page.evaluate("""() => {
            const pcm = mixLoops(loopScore());
            if (pcm.length !== rate * 16) throw Error("output duration");
            const hits = [0, 2, 4, 6, 8, 9, 10, 12, 14, 16];
            for (let i = 0; i < pcm.length; i++) {
                const kick = i % 24000 === 0 ? Math.fround(.55) : 0;
                const hat = hits.includes(i / 28800) ? .75 : 0;
                if (pcm[i] !== Math.fround(kick + hat)) throw Error("sample " + i);
            }
        }""")
        page.locator("#resetLoops").click()
        self.assertEqual(page.locator("#loopHats").text_content(), "AABAAB")

    def test_channel_routes(self):
        layouts = self.page.evaluate("""Object.fromEntries(Object.entries(layoutDefs)
            .map(([key, [, roles]]) => [key, roles.split(" ")]))""")
        five = {"Surround51Side", "Surround51Back", "Alternate51"}
        for (src, dst), (gains, code, counts) in self.settings(
            "channelFigure",
            """[Object.fromEntries(Array.from($("probeChannels").children, button => {
                button.click();
                const speakers = $("speakerField").querySelectorAll(".sent");
                return [button.textContent, Object.fromEntries(Array.from(speakers,
                    el => [el.firstChild.textContent, Number(el.lastChild.textContent)]))];
            })), $("routeCode").textContent, $("channelCounts").textContent]""",
        ):
            if "Custom" in (src, dst):
                continue  # 手入力は test_custom_channels で編集する
            with self.subTest(src=src, dst=dst):
                inputs, outputs = layouts[src], layouts[dst]
                self.assertEqual(list(gains), inputs)
                self.assertIn(f"ステム {128 * len(inputs)} 個 → メイン {128 * len(outputs)} 個", counts)
                if set(inputs) <= set(outputs):
                    self.assertNotIn("set_main_matrix", code)
                    self.assertEqual(gains, {ch: {ch: 1} for ch in inputs})
                    continue
                if src == "Mono" and (dst == "Stereo" or "C" in outputs):
                    self.assertEqual(gains["M"], {"L": 1, "R": 1} if dst == "Stereo" else {"C": 1})
                    continue
                downmix = src in five | {"Surround71"} and dst in five | {"Mono", "Stereo"}
                self.assertEqual("set_main_matrix" in code, downmix)
                if not downmix and (src, dst) != ("Stereo", "Mono"):
                    self.assertIn("行列が必要", code)
                    self.assertFalse(any(gains.values()))
                    continue
                for ch in inputs:
                    if dst in ("Mono", "Stereo"):
                        surround = 0.5 if src == "Surround71" else math.sqrt(0.5)
                        left = {"L": 1, "C": math.sqrt(0.5), "BL": surround, "SL": surround}
                        right = {"R": 1, "C": math.sqrt(0.5), "BR": surround, "SR": surround}
                        l, r = left.get(ch, 0), right.get(ch, 0)
                        expected = {"M": (l + r) / 2} if dst == "Mono" else {"L": l, "R": r}
                        expected = {k: round(v, 3) for k, v in expected.items() if v}
                    elif ch in ("BL", "BR", "SL", "SR"):
                        target = ("B" if dst == "Surround51Back" else "S") + ch[1]
                        expected = {target: 0.707 if src == "Surround71" else 1}
                    else:
                        expected = {ch: 1}
                    self.assertEqual(gains[ch], expected, ch)
        self.page.locator("#resetChannels").click()
        self.assertEqual(self.page.locator("#routeResult").text_content(), "C → L × 0.707、R × 0.707")

    def test_custom_channels(self):
        page = self.page
        page.locator("#alternate51").click()
        self.assertIn("[0, 2, 1, 5, 3, 4]", page.locator("#routeDetails").text_content())
        page.locator("#compareEight").click()
        self.assertIn("TFL, TFR", page.locator("#routeDetails").text_content())
        page.locator("#show222").click()
        self.assertEqual(page.locator("#speakerField .sent").get_attribute("data-index"), "9")
        self.assertIn("3072", page.locator("#channelCounts").text_content())
        page.locator("#mainOrder").fill("X42 LFE2 R LFE1 L")
        page.locator("#stemOrder").fill("L R X42 LFE LFE2")
        self.assertIn("[2, 4, 1, 3, 0]", page.locator("#routeDetails").text_content())
        self.assertIn("Custom(42)", page.locator("#routeCode").text_content())
        page.locator("#probeChannels button").nth(4).click()
        self.assertEqual(page.locator("#speakerField .sent").get_attribute("data-index"), "1")
        for invalid in ["", "L L", "LFE LFE1", "LFE0", "LFE65536", "X4294967296", "other"]:
            page.locator("#stemOrder").fill(invalid)
            self.assertTrue(page.locator("#layoutError").text_content())
            self.assertFalse(page.locator("#channelPreview").is_visible())
            self.assertNotIn("song.", page.locator("#routeCode").text_content())
        page.locator("#resetChannels").click()
        self.assertTrue(page.locator("#channelPreview").is_visible())

    def test_layout_contract(self):
        # すべてのプリセットで HTML が示す入力順と Rust の定数を照合する。
        declarations = self.page.evaluate("""Object.entries(layoutDefs).map(([id, [, order]]) => {
            const roles = order.split(" ");
            return [rustLayout(id, roles), rustLayout("Custom", roles)];
        })""")
        cases = [f"assert_eq!({constant}, {explicit});" for constant, explicit in declarations]
        example = self.page.locator("#layoutCode").text_content()
        source = (DOCS / "layout.rs").read_text(encoding="utf-8")
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "layout.rs"
            path.write_text(source + """
                #[test]
                fn catalog() -> Result<(), LayoutError> {
            """ + example + "\n".join(cases) + "\nOk(())\n}", encoding="utf-8")
            compile_and_run(path.parent, path, "--test")

    def test_interleaved_conversion(self):
        source = self.page.locator("#channelMath").text_content()
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "channels.rs"
            path.write_text(source + """
                #[test]
                fn mixed_channels() {
                    let mut stereo = [0.0; 256];
                    let mut surround = [0.0; 768];
                    convert(&[1.0; 128], &mut stereo, &[[1.0], [0.5]]).unwrap();
                    let mut rows = [[0.0; 2]; 6];
                    rows[0][0] = 1.0;
                    rows[1][1] = 1.0;
                    convert(&stereo, &mut surround, &rows).unwrap();
                    assert!(surround.chunks_exact(6).all(|v| v == [1., 0.5, 0., 0., 0., 0.]));
                    let before = surround;
                    assert!(convert(&stereo, &mut surround[..767], &rows).is_err());
                    assert!(convert(&stereo[..254], &mut surround, &rows).is_err());
                    rows[0][0] = f32::NAN;
                    assert!(convert(&stereo, &mut surround, &rows).is_err());
                    assert_eq!(surround, before);
                }

                #[test]
                fn finite_outputs_or_no_writes() {
                    let mut output = [9.0, 9.0];
                    for bad in [f32::NAN, f32::INFINITY, f32::MAX] {
                        assert!(convert(&[0., bad], &mut output, &[[2.]]).is_err());
                        assert_eq!(output, [9., 9.]);
                    }
                    let mut mono = [0.0];
                    convert(&[f32::MAX; 3], &mut mono, &[[1., 1., -1.]]).unwrap();
                    assert_eq!(mono, [f32::MAX]);
                    assert!(convert(&[], &mut mono, &[[]]).is_err());
                }
            """, encoding="utf-8")
            compile_and_run(path.parent, path)
            compile_and_run(path.parent, path, "--test")

    def test_worklet_channels(self):
        # Wasm の代わりにフレーム番号とチャンネル番号を埋め、順序と時計を検査する。
        self.page.evaluate("""() => {
            const Processor = Function("return class {" + $("workletChannels").textContent + "}")();
            for (const k of [1, 2, 6, 7, 8, 12, 16, 24]) {
                const proc = new Processor();
                proc.order = Array.from({length:k}, (_, c) => k - 1 - c);
                proc.pcm = new Float32Array(128 * k);
                let cursor = 0;
                proc.wasm = {render_interleaved(n) {
                    if (n < 1 || n > 128) throw Error("invalid frame count");
                    for (let i = 0; i < n * k; i++) proc.pcm[i] = cursor * k + i;
                    cursor += n;
                }};
                for (const frames of [0, 1, 127, 128, 700]) {
                    const planes = proc.order.map(() => new Float32Array(frames));
                    const start = cursor;
                    proc.process([], [planes]);
                    if (cursor !== start + frames) throw Error("clock");
                    planes.forEach((plane, c) => {
                        if (!plane.every((x, i) => x === (start + i) * k + proc.order[c]))
                            throw Error("channel order");
                    });
                }
                const old = cursor;
                const wrong = Array.from({length:k + 1}, () => new Float32Array([1]));
                proc.process([], [wrong]);
                if (cursor !== old || wrong.some(p => p[0] !== 0)) throw Error("layout mismatch");
            }
        }""")

    def test_interpolation(self):
        code = self.page.locator("#readMono").text_content()
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "mono.rs"
            path.write_text("fn main() {\n" + code + """
                assert_eq!(read_mono(&[], 0.0), None);
                assert_eq!(read_mono(&[1.0], f64::NAN), None);
                assert_eq!(read_mono(&[1.0], 0.75), Some(1.0));
                assert_eq!(read_mono(&[1.0], 1.0), None);
                assert_eq!(read_mono(&[f32::MAX, -f32::MAX], 0.0), Some(f32::MAX));
            }""", encoding="utf-8")
            compile_and_run(path.parent, path)

    def test_tail_modes(self):
        page = self.page
        page.locator("#reversePCM").check()
        page.locator("#trace").evaluate("el => el.open = true")
        held = page.locator("#log tr").nth(1).locator("td").last
        self.assertEqual(held.text_content(), "Kick")
        self.assertIn("55 ms", page.locator("#tailResult").text_content())
        page.locator("[data-tail=Cut]").click()
        self.assertEqual(held.text_content(), "—")
        self.assertTrue(page.evaluate("""() => {
            const cut = mixTail(), kick = drum(0).reverse();
            return cut.every((x, i) => x === (i < 6000 ? Math.fround(kick[i] * .55) : 0));
        }"""))
        page.locator("[data-tail=Fade]").click()
        self.assertIn("117 ms", page.locator("#tailResult").text_content())
        for ease in ("Linear", "SmoothStep", "EaseIn", "EaseOut"):
            page.locator("#tailEase").select_option(ease)
            self.assertIn("Ease::" + ease, page.locator("#tailCode").text_content())
            page.evaluate("""ease => {
                const x = mixTail(), pcm = drum(0).reverse();
                for (let i = 0; i < x.length; i++) {
                    const t = Math.max(0, Math.min(1, (i - 5616) / 383));
                    const gain = {Linear:1-t, SmoothStep:1-t*t*(3-2*t),
                                  EaseIn:1-t*t, EaseOut:(1-t)**2}[ease];
                    if (Math.abs(x[i] - pcm[i]*gain*.55) > 1e-7) throw Error(i);
                }
                if (x[5999] !== 0 || x[6000] !== 0) throw Error("late fade");
            }""", ease)
        page.locator("#tailFade").fill("200")
        self.assertEqual(page.evaluate("voiceWindow(0, 0).fade"), 6000)
        page.locator("#tailFade").fill("0")
        self.assertEqual(page.evaluate("voiceGain(voiceWindow(0, 0), 5999)"), 1)
        page.locator("#tailTrack").select_option("2")
        page.locator("[data-tail=Fade]").click()
        self.assertEqual(page.evaluate("voiceWindow(2, 0).fade"), 0)
        page.locator("#reset").click()
        self.assertEqual(held.text_content(), "Kick")
        self.assertEqual(page.locator("#tailCode").text_content().count("Tail::Natural"), 3)

    def test_tail_export(self):
        # 端数の出る BPM と逆再生。1 本ずつ設定したゲインを WAV の全フレームと比較する。
        page = self.page
        page.locator("#bpm").fill("123")
        page.locator("#reversePCM").check()
        page.locator("#reverseSteps").check()
        page.locator("[data-tail=Fade]").click()
        page.locator("#tailFade").fill("40")
        page.locator("#tailEase").select_option("EaseOut")
        page.locator("#tailTrack").select_option("1")
        page.locator("[data-tail=Cut]").click()
        code = page.locator("#tailCode").text_content()
        self.assertIn("Tail::Fade(ms(40), Ease::EaseOut)", code)
        self.assertIn("snare.tail(Tail::Cut)", code)
        layer = page.locator("#tailLayer").text_content()
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            path = folder / "contract.rs"
            source = (DOCS / "api_contract.rs").read_text(encoding="utf-8")
            path.write_text(source + """
                #[test]
                fn exported_tail() {
                    let (kick, snare, hat) = (Sample("k"), Sample("s"), Sample("h"));
            """ + code + """
                    let steps = generate(|_| Some(Step::hit(ms(125))));
                    let log = trace(kick.layer(snare).layer(hat), steps, 6000, 128, 0, |_| 0).unwrap();
                    assert_eq!(log[0].tail, Tail::Fade(ms(40), Ease::EaseOut));
                    assert_eq!(log[1].tail, Tail::Cut);
                    assert_eq!(log[2].tail, Tail::Natural);
                }

                #[test]
                fn layered_tail() {
                    let (kick, snare, cymbal) = (Sample("k"), Sample("s"), Sample("c"));
            """ + layer + """
                    let steps = generate(|_| Some(Step::hit(ms(125))));
                    let log = trace(pair.layer(dry), steps, 6000, 128, 0, |_| 0).unwrap();
                    assert_eq!(log[0].tail, Tail::Fade(ms(8), Ease::SmoothStep));
                    assert_eq!(log[1].tail, Tail::Natural);
                    assert_eq!(log[2].tail, Tail::Cut);
                    let steps = generate(|_| Some(Step::hit(ms(125))));
                    let short = snare.tail(Tail::Fade(ms(8), Ease::SmoothStep));
                    let pair = short.layer(cymbal).tail(Tail::Cut);
                    let log = trace(pair, steps, 6000, 128, 0, |_| 0).unwrap();
                    assert_eq!(log[0].tail, Tail::Fade(ms(8), Ease::SmoothStep));
                    assert_eq!(log[1].tail, Tail::Cut);
                }
            """, encoding="utf-8")
            compile_and_run(folder, path, "--test")
            path = folder / "render.rs"
            path.write_text(page.locator("#source").text_content(), encoding="utf-8")
            compile_and_run(folder, path)
            with wave.open(str(folder / "bar.wav")) as wav:
                n = wav.getnframes()
                samples = struct.unpack(f"<{n}h", wav.readframes(n))
            played = page.evaluate("Array.from(mixBar(), x => Math.round(x * 32767 / .55))")
            self.assertEqual(len(played), n)
            self.assertLessEqual(max(abs(a - b) for a, b in zip(samples, played)), 1)

    def test_wav(self):
        self.page.locator("#bpm").fill("123")
        self.page.locator("#reverseSteps").check()
        self.page.locator("#reversePCM").check()
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            path = folder / "render.rs"
            path.write_text(self.page.locator("#source").text_content(), encoding="utf-8")
            compile_and_run(folder, path, "--test")
            compile_and_run(folder, path)
            with wave.open(str(folder / "bar.wav")) as wav:
                self.assertEqual(wav.getparams()[:4], (1, 2, 48000, 93659))
                # 反転した譜面の先頭は休符。次のマスでハットが鳴る。
                self.assertFalse(any(wav.readframes(5854)))
                self.assertTrue(any(wav.readframes(2400)))


if __name__ == "__main__":
    unittest.main()
