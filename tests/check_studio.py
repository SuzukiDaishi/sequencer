"""GitHub Pages と同じ docs/ を配信し、実際の Wasm と Web Audio を経由する。"""
from array import array
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from io import BytesIO
import math
from pathlib import Path
import shutil
import tempfile
from threading import Thread
import unittest
import wave

from playwright.sync_api import sync_playwright

DOCS = Path(__file__).resolve().parents[1] / 'docs'


class QuietHandler(SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


class StudioTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        server = ThreadingHTTPServer(('127.0.0.1', 0), partial(QuietHandler, directory=DOCS))
        Thread(target=server.serve_forever, daemon=True).start()
        cls.addClassCleanup(server.server_close)
        cls.addClassCleanup(server.shutdown)
        cls.url = f'http://127.0.0.1:{server.server_port}/studio/'
        pw = sync_playwright().start()
        cls.addClassCleanup(pw.stop)
        cls.browser = pw.chromium.launch(executable_path=shutil.which('chromium'),
                                         args=['--mute-audio'])
        cls.addClassCleanup(cls.browser.close)

    def setUp(self):
        page = self.page = self.browser.new_page()
        self.addCleanup(page.close)
        page.set_default_timeout(12000)
        self.errors = []
        page.on('pageerror', lambda e: self.errors.append(str(e)))
        page.on('response', lambda r: self.errors.append(r.url) if not r.ok else None)
        page.goto(self.url)
        page.wait_for_selector('#status.ready')

    def tearDown(self):
        self.assertEqual(self.errors, [])

    def export(self, button, channels, frames):
        with self.page.expect_download() as download:
            self.page.click(button)
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'out.wav'
            download.value.save_as(path)
            with wave.open(str(path)) as stream:
                self.assertEqual((stream.getframerate(), stream.getsampwidth(),
                                  stream.getnchannels(), stream.getnframes()),
                                 (48000, 2, channels, frames))
                return array('h', stream.readframes(frames))

    def number(self, id, n):
        self.page.fill(id, str(n))
        self.page.locator(id).press('Tab')

    def test_real_upload_split_edit_register_and_route(self):
        p = self.page
        # 24 kHz ステレオの入力を使い、ブラウザでのリサンプルも通す。
        buf = BytesIO()
        with wave.open(buf, 'wb') as f:
            f.setparams((2, 2, 24000, 0, 'NONE', ''))
            f.writeframes(array('h', (int(scale * math.sin(i * math.tau * 440 / 24000))
                                       for i in range(24000) for scale in (15000, 5000))).tobytes())
        p.set_input_files('#file', {'name': 'test.wav', 'mimeType': 'audio/wav', 'buffer': buf.getvalue()})
        p.wait_for_function("document.getElementById('filename').textContent === 'test.wav'")
        self.number('#count', 2)
        p.click('#divide')
        p.click('#analyze')
        self.assertRegex(p.inner_text('#analysis'), r'44[01]\.\d Hz')
        p.click('#reverse')
        p.click('#normalize')
        p.locator('#rate').evaluate("e=>{e.value=2;e.dispatchEvent(new Event('input'))}")
        x = self.export('#saveSample', 1, 12000)
        self.assertGreater(max(x), 30000)
        self.assertEqual((x[0], x[-1]), (0, 0))
        self.assertLess(x[6001], 0)
        p.fill('#name', 'A4 逆')
        p.click('#register')
        self.assertEqual(p.locator('.pad').count(), 9)
        p.locator('.plus').last.click()
        self.assertIn('A4 逆', p.inner_text('#trackTitle'))
        self.assertEqual(p.locator('.lane').count(), 9)
        p.locator('.lane').last.locator('.ms').last.click()
        p.select_option('#length', '1')
        mix = self.export('#saveSong', 2, 96000)
        self.assertGreater(max(mix), 5000)
        self.assertFalse(any(mix[24000:]))
        p.locator('#master').evaluate("e=>{e.value=0;e.dispatchEvent(new Event('input'))}")
        self.assertFalse(any(self.export('#saveSong', 2, 96000)))
        self.assertGreater(max(self.export('#saveStem', 1, 96000)), 15000)

    def test_manual_slice_bulk_and_audition(self):
        p = self.page
        p.click('#repeat')
        p.click('#listen')
        p.wait_for_selector('#cursor:visible')
        p.click('#listen')
        self.assertTrue(p.is_hidden('#cursor'))
        rect = p.locator('#wave').bounding_box()
        p.mouse.dblclick(rect['x'] + rect['width'] / 16, rect['y'] + 80)
        self.assertIn('9 slices', p.inner_text('#meta'))
        p.click('#join')
        self.assertIn('8 slices', p.inner_text('#meta'))
        p.select_option('#method', '1')
        p.check('#snap')
        self.number('#count', 3)
        p.click('#divide')
        p.click('#bulk')
        self.assertEqual(p.locator('.pad').count(), 11)
        p.select_option('#method', '2')
        p.click('#divide')
        self.assertTrue(p.is_disabled('#count'))
        p.click('#all')
        self.assertIn('2.000 s', p.inner_text('#selection'))
        p.click('#analyze')
        self.assertIn('120.0', p.inner_text('#analysis'))

    def test_dense_divisions_and_last_pad(self):
        p = self.page
        self.number('#count', 128)
        for method in ('1', '0'):
            p.select_option('#method', method)
            p.click('#divide')
            self.assertIn('128 slices', p.inner_text('#meta'))
        rect = p.locator('#wave').bounding_box()
        p.mouse.dblclick(rect['x'] + rect['width'] * 110.5 / 128, rect['y'] + 80)
        self.assertIn('129 slices', p.inner_text('#meta'))
        p.click('#join')
        self.assertIn('128 slices', p.inner_text('#meta'))
        p.click('#bulk')
        self.assertEqual(p.locator('.pad').count(), 136)
        p.locator('.plus').last.click()
        self.assertIn('Studio Break 128', p.inner_text('#trackTitle'))
        p.select_option('#length', '1')
        self.export('#saveStem', 1, 96000)
        p.click('#waveTab')
        p.click('#all')
        self.assertGreater(max(self.export('#saveSample', 1, 96000)), 0)

    def test_multiband_worker_keeps_anti_phase_hits_and_skips_lead(self):
        p = self.page
        # 最初の69打はモノラル化すると消える。最後の1打は書き出しでも確認する。
        gap = 3528
        pcm = array('h', [0]) * (71 * gap * 2)
        for i in range(1, 71):
            pcm[i * gap * 2] = 24000
            pcm[i * gap * 2 + 1] = -24000 if i < 70 else 24000
        buf = BytesIO()
        with wave.open(buf, 'wb') as f:
            f.setparams((2, 2, 44100, 0, 'NONE', ''))
            f.writeframes(pcm.tobytes())
        p.set_input_files('#file', {'name': 'hits_125.wav', 'mimeType': 'audio/wav',
                                    'buffer': buf.getvalue()})
        p.wait_for_function("document.getElementById('filename').textContent === 'hits_125.wav'")
        p.select_option('#method', '2')
        self.assertEqual(p.input_value('#sliceBpm'), '125')
        p.click('#divide')
        p.wait_for_selector('#drumResults:visible')
        self.assertIn('70 打音', p.inner_text('#hitCount'))
        self.assertIn('71 slices', p.inner_text('#meta'))
        self.assertIn('02 / 71', p.inner_text('#selection'))
        self.assertTrue(p.is_disabled('#fadeIn'))
        p.uncheck('#autoFade')
        self.assertTrue(p.is_enabled('#fadeIn'))
        p.check('#autoFade')
        p.click('#nextSlice')
        self.assertIn('03 / 71', p.inner_text('#selection'))
        p.click('#bulk')
        self.assertEqual(p.locator('.pad').count(), 78)
        p.locator('.plus').last.click()
        p.select_option('#length', '1')
        self.assertGreater(max(self.export('#saveStem', 1, 96000)), 5000)

    def test_simple_detector_has_no_cutoff(self):
        p = self.page
        cuts = p.evaluate("""async () => {
            const { load } = await import('./bridge.js');
            const { w, input, output } = await load();
            const pcm = new Float32Array(4800 * 80);
            for(let i = 0; i < pcm.length; i += 4800) pcm[i] = 1;
            input(pcm);
            if (!w.divide(3, 0, 0)) throw Error('division');
            return Array.from(output());
        }""")
        self.assertEqual(cuts, list(range(0, 4800 * 80 + 1, 4800)))

    def test_piano_roll_and_worklet(self):
        p = self.page
        p.click('#seqTab')
        p.locator('.lane').first.locator('.cells button').nth(1).click(button='right')
        self.assertIn('◀', p.inner_text('#grid'))
        self.number('#from', 5)
        self.number('#to', 8)
        self.number('#division', 7)
        p.click('#applyPart')
        self.assertEqual(p.locator('.fragment .cells button').count(), 7)
        p.locator('.fragment .cells button').first.click()
        p.select_option('#mode', '1')
        p.select_option('#tail', '2')
        p.select_option('#ease', '3')
        self.number('#rowTempo', 90)
        p.select_option('#meter', '3')
        self.number('#bpm', 180)
        p.click('#copy')
        p.click('#play')
        p.wait_for_function("document.getElementById('clock').innerText !== '01.01.01'")
        p.wait_for_selector('.cells .now')
        p.locator('.lane').nth(2).locator('.ms').first.click()
        p.click('#play')
        p.wait_for_timeout(200)
        self.assertEqual(p.inner_text('#clock'), '01.01.01')
        self.assertIn('再生', p.inner_text('#play'))
        x = self.export('#saveSong', 2, 128000)
        self.assertNotEqual(x[::2], x[1::2])
        self.assertGreater(max(x), 1000)
        self.assertEqual(x, self.export('#saveSong', 2, 128000))

    def test_mobile(self):
        p = self.page
        p.set_viewport_size({'width': 375, 'height': 812})
        for button in ['#seqTab', '#waveTab']:
            p.click(button)
            self.assertLessEqual(p.evaluate('document.body.scrollWidth'), 375)


if __name__ == '__main__':
    unittest.main()
