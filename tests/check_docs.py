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
            await play();
            const second = playing;
            rejectFirst(new Error("cancelled"));
            await first;
            return [!!second && playing === second, $("soundStatus").textContent];
        }""")
        self.assertEqual(result, [True, ""])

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
