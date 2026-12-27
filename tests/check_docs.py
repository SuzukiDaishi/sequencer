"""設計資料のデモと、資料から取り出せる Rust コードの回帰テスト。"""

import itertools
import math
from pathlib import Path
import shutil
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
        for tokens in ["A ~B . D", ". . . .", "~B ~B ~B ~B", "D A B D"]:
            self.page.evaluate("s => { cues = s.split(' '); drawCues(); }", tokens)
            for code_id in ["cueCode", "cueArray"]:
                code = self.page.locator("#" + code_id).text_content()
                body = code.removesuffix("song.track(kit, pattern)?;")
                cases.append(body + f'assert_eq!(pattern, kit.pattern("{tokens}")?);')
        with tempfile.TemporaryDirectory() as tmp:
            source = (DOCS / "api_contract.rs").read_text(encoding="utf-8")
            path = Path(tmp) / "examples.rs"
            path.write_text(source + """
                #[test]
                fn exported() -> Result<(), Box<dyn std::error::Error>> {
                    let (a, b, d) = (Sample("A"), Sample("B"), Sample("D"));
            """ + "\n".join(cases) + "\nOk(())\n}", encoding="utf-8")
            compile_and_run(path.parent, path, "--test")

    def test_cancel_while_waiting_for_audio(self):
        self.page.evaluate("""async () => {
            for (const cancel of ["toggle", "edit", "leave"]) {
                let ready, attempted = false;
                audioContext = {
                    resume: () => new Promise(resolve => ready = resolve),
                    createBuffer: () => { attempted = true; }
                };
                const request = play("cues");
                if ($("cuePlay").textContent !== "キャンセル") throw Error("missing action");
                if (cancel === "toggle") $("cuePlay").click();
                if (cancel === "edit") $("cueFlip").click();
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
        for (repeat, count, bpm), result in self.settings(
            "loopFigure",
            """[$("loopHats").textContent, $("loopHats").querySelectorAll(".loop-start").length,
                $("loopCode").textContent]""",
        ):
            with self.subTest(repeat=repeat, count=count, bpm=bpm):
                phrase = "A" * int(repeat) + "B"
                visible = math.ceil(16 * int(bpm) / 240)
                cycles = visible if count == "forever" else int(count)
                expected = (phrase * cycles)[:visible]
                self.assertEqual(result[0], expected)
                self.assertEqual(result[1], math.ceil(len(expected) / len(phrase)))
                mode = "Loop::Forever" if count == "forever" else f"Loop::Times({count})"
                self.assertIn(mode, result[2])

    def test_channel_routes(self):
        layouts = {
            "Mono": ["M"],
            "Stereo": ["L", "R"],
            "Surround51Side": "L R C LFE SL SR".split(),
            "Surround51Back": "L R C LFE BL BR".split(),
            "Surround71": "L R C LFE BL BR SL SR".split(),
        }
        for (src, dst), (gains, code, counts) in self.settings(
            "channelFigure",
            """[Object.fromEntries(Array.from($("probeChannels").children, button => {
                button.click();
                const speakers = $("speakerField").querySelectorAll(".sent");
                return [button.textContent, Object.fromEntries(Array.from(speakers,
                    el => [el.firstChild.textContent, Number(el.lastChild.textContent)]))];
            })), $("routeCode").textContent, $("channelCounts").textContent]""",
        ):
            with self.subTest(src=src, dst=dst):
                inputs, outputs = layouts[src], layouts[dst]
                self.assertEqual(list(gains), inputs)
                self.assertIn(f"ステム {128 * len(inputs)} 個 → メイン {128 * len(outputs)} 個", counts)
                explicit = len(inputs) > 2 and not set(inputs).issubset(outputs)
                self.assertEqual("set_main_matrix" in code, explicit)
                if src == "Mono":
                    expected = {"Mono": {"M": 1}, "Stereo": {"L": 1, "R": 1}}.get(dst, {"C": 1})
                    self.assertEqual(gains["M"], expected)
                    continue
                for ch in inputs:
                    if dst in ("Mono", "Stereo"):
                        surround = 0.5 if len(inputs) == 8 else math.sqrt(0.5)
                        left = {"L": 1, "C": math.sqrt(0.5), "BL": surround, "SL": surround}
                        right = {"R": 1, "C": math.sqrt(0.5), "BR": surround, "SR": surround}
                        l, r = left.get(ch, 0), right.get(ch, 0)
                        expected = {"M": (l + r) / 2} if dst == "Mono" else {"L": l, "R": r}
                        expected = {k: round(v, 3) for k, v in expected.items() if v}
                    elif len(outputs) == 6 and ch in ("BL", "BR", "SL", "SR"):
                        target = outputs[4 if ch.endswith("L") else 5]
                        expected = {target: 0.707 if len(inputs) == 8 else 1}
                    else:
                        expected = {ch: 1}
                    self.assertEqual(gains[ch], expected, ch)
        self.page.locator("#resetChannels").click()
        self.assertEqual(self.page.locator("#routeResult").text_content(), "C → L × 0.707、R × 0.707")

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
            for (const k of [1, 2, 6, 8]) {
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
