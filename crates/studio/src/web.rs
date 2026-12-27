//! Wasm 側の作業領域。JS は入力ポインタ取得直後に書き込み、
//! 出力は次の呼び出し前にコピーする。Rust 側で任意アドレスを逆参照しない。
use super::*;
use sequencer_dsp::{fade_drum_pad, Edit, Wave};
use std::cell::RefCell;

#[derive(Default)]
struct App {
    input: Vec<f32>,
    out: Vec<f32>,
    bytes: Vec<u8>,
    pads: Vec<Sample>,
}
thread_local! {static APP:RefCell<App>=RefCell::new(App::default());}
fn app<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with_borrow_mut(f)
}

#[no_mangle]
pub extern "C" fn input(n: usize) -> *mut f32 {
    app(|a| {
        a.input.resize(n, 0.);
        a.input.as_mut_ptr()
    })
}
#[no_mangle]
pub extern "C" fn bytes(n: usize) -> *mut u8 {
    app(|a| {
        a.bytes.resize(n, 0);
        a.bytes.as_mut_ptr()
    })
}
#[no_mangle]
pub extern "C" fn output() -> *const f32 {
    app(|a| a.out.as_ptr())
}
#[no_mangle]
pub extern "C" fn result_len() -> usize {
    app(|a| a.out.len())
}
#[no_mangle]
pub extern "C" fn stock(id: usize) {
    app(|a| a.out = if id == 8 { demo_wave() } else { percussion(id) })
}
#[no_mangle]
pub extern "C" fn cut(
    start: usize,
    stop: usize,
    gain: f32,
    rev: u32,
    norm: u32,
    fade_in: usize,
    fade_out: usize,
    speed: f64,
    lead_plus_one: usize,
) -> bool {
    app(|a| {
        // 一括登録で毎回素材全体を走査しない。自動フェードは反転や速度変更の前に行う。
        let Some(src) = a.input.get(start..stop) else {
            return false;
        };
        let mut pad;
        let samples = if let Some(lead) = lead_plus_one.checked_sub(1) {
            pad = src.to_vec();
            if fade_drum_pad(&mut pad, RATE, 1, lead).is_err() {
                return false;
            }
            &pad[..]
        } else {
            src
        };
        let result = Wave::new(samples, RATE, 1).and_then(|w| {
            w.edit(&Edit {
                gain,
                reverse: rev != 0,
                normalize: norm != 0,
                fade_in,
                fade_out,
                speed,
            })
        });
        if let Ok(out) = result {
            a.out = out;
            true
        } else {
            false
        }
    })
}
#[no_mangle]
pub extern "C" fn divide(mode: u32, count: usize, seed: u32) -> bool {
    app(|a| {
        let Ok(w) = Wave::new(&a.input, RATE, 1) else {
            return false;
        };
        let result = match mode {
            0 => w.equal(count),
            1 => w.random(count, seed as u64),
            2 => w.drum_slices(None).map(|s| s.boundaries()),
            3 => {
                let mut v = w.onsets(0.68, 2400);
                v.retain(|&i| i > 0);
                v.insert(0, 0);
                v.push(w.frames());
                Ok(v)
            }
            _ => return false,
        };
        if let Ok(cuts) = result {
            a.out = cuts.into_iter().map(|x| x as f32).collect();
            true
        } else {
            false
        }
    })
}

/// 解析 Worker 用。インターリーブのまま受け、打音ごとに切断点・アタック・
/// 検出ピーク・スコア・弱音フラグを返す。BPM が 0 のときは拍の補助を使わない。
#[no_mangle]
pub extern "C" fn detect(rate: u32, channels: usize, bpm: f64) -> bool {
    app(|a| {
        let Ok(slices) = Wave::new(&a.input, rate, channels)
            .and_then(|w| w.drum_slices((bpm != 0.).then_some(bpm)))
        else {
            return false;
        };
        a.out.clear();
        for hit in slices.hits() {
            a.out.extend_from_slice(&[
                hit.start as f32,
                hit.attack as f32,
                hit.peak as f32,
                hit.score as f32,
                hit.needs_review() as u8 as f32,
            ]);
        }
        true
    })
}

#[no_mangle]
pub extern "C" fn snap(at: usize) -> usize {
    app(|a| {
        let lo = at.saturating_sub(241);
        let hi = at.saturating_add(241).min(a.input.len());
        let Some(region) = a.input.get(lo..hi) else {
            return at;
        };
        Wave::new(region, RATE, 1)
            .and_then(|w| w.zero_crossing(at - lo, 240))
            .map(|i| i + lo)
            .unwrap_or(at)
    })
}
#[no_mangle]
pub extern "C" fn analyze(start: usize, stop: usize) -> bool {
    app(|a| {
        let Ok(w) = Wave::new(&a.input, RATE, 1).and_then(|w| w.slice(start..stop)) else {
            return false;
        };
        let pitch = w.pitch();
        let tempo = w.tempo();
        let from = w.frames() / 3;
        let end = w.loop_end(from, w.frames() * 4 / 5, 2400);
        a.out = vec![
            pitch.map_or(0., |p| p.hz as f32),
            tempo.map_or(0., |p| p.bpm as f32),
            (start + from) as f32,
            end.map_or(0., |x| (x + start) as f32),
        ];
        true
    })
}
#[no_mangle]
pub extern "C" fn clear_pads() {
    app(|a| a.pads.clear())
}
#[no_mangle]
pub extern "C" fn register() -> bool {
    app(|a| {
        if let Ok(sample) = Sample::mono(std::mem::take(&mut a.input), RATE) {
            a.pads.push(sample);
            true
        } else {
            false
        }
    })
}
#[no_mangle]
pub extern "C" fn compose() -> bool {
    app(|a| {
        let Ok(p) = serde_json::from_slice::<Project>(&a.bytes) else {
            return false;
        };
        if let Ok(x) = render(&p, &a.pads) {
            a.out = x;
            true
        } else {
            false
        }
    })
}
#[no_mangle]
pub extern "C" fn encode(channels: u32) -> usize {
    app(|a| {
        let layout = match channels {
            1 => Layout::Mono,
            2 => Layout::Stereo,
            _ => return 0,
        };
        if let Ok(wav) =
            Sample::interleaved(std::mem::take(&mut a.input), RATE, layout).and_then(|s| s.wav16())
        {
            a.bytes = wav;
            a.bytes.len()
        } else {
            0
        }
    })
}
