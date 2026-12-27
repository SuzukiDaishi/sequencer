//! ドラムループ用のオフライン検出。発音位置と切断位置を区別する。
mod refine;
mod spectrum;

use super::{Result, Wave};
use std::f64::consts::FRAC_PI_2;

type Bands = [f64; 6];

/// 位置は元の PCM のフレーム番号。先頭から音があるときは 0。
#[derive(Clone, Copy, Debug)]
pub struct DrumHit {
    /// 立ち上がりを保護するための余白を含む切断点。
    pub start: usize,
    /// 時間領域の包絡から推定したアタック。
    pub attack: usize,
    /// スペクトル変化のピーク。
    pub peak: usize,
    /// 素材内の相対的な検出強度。確率ではない。
    pub score: f64,
}

impl DrumHit {
    pub fn needs_review(&self) -> bool {
        self.score < 0.18
    }
}

/// 原音は借用のまま保持。先頭の待ち時間も含めた全区間と、打音だけを別々に扱える。
pub struct DrumSlices<'a> {
    wave: Wave<'a>,
    hits: Vec<DrumHit>,
}

impl DrumSlices<'_> {
    pub fn hits(&self) -> &[DrumHit] {
        &self.hits
    }

    /// 先頭 0 と終端 N を含む。無音なら [0, N]。
    pub fn boundaries(&self) -> Vec<usize> {
        std::iter::once(0)
            .chain(self.hits.iter().map(|hit| hit.start).filter(|&i| i > 0))
            .chain(std::iter::once(self.wave.frames()))
            .collect()
    }

    /// 0 始まりで打音を指定。全チャンネルを同じカーブでフェードする。
    pub fn pad(&self, index: usize) -> Result<Vec<f32>> {
        let hit = self.hits.get(index).ok_or("unknown drum hit")?;
        let end = self
            .hits
            .get(index + 1)
            .map_or(self.wave.frames(), |h| h.start);
        let mut out = self.wave.slice(hit.start..end)?.pcm.to_vec();
        fade_drum_pad(
            &mut out,
            self.wave.rate,
            self.wave.width,
            hit.attack - hit.start,
        )?;
        Ok(out)
    }
}

pub(super) fn fade_lengths(n: usize, rate: u32, lead: usize) -> (usize, usize) {
    let cap = n / 4;
    let frames = |ms: u64| ((rate as u64 * ms / 1000) as usize).min(cap);
    let fade_in = (lead / 5 * 4 + lead % 5 * 4 / 5).max(1).min(frames(3));
    (fade_in, frames(4))
}

/// 単発用のサイン二乗フェード。lead は先頭からアタックまでの余白（フレーム）。
/// 余白ゼロでは先頭 1 フレームだけをゼロにする。4 フレーム未満は無加工。
pub fn fade_drum_pad(pcm: &mut [f32], rate: u32, channels: usize, lead: usize) -> Result<()> {
    if channels == 0 || rate == 0 || !pcm.len().is_multiple_of(channels) {
        return Err("invalid pad format");
    }
    let n = pcm.len() / channels;
    let (fi, fo) = fade_lengths(n, rate, lead);
    for (count, reverse) in [(fi, false), (fo, true)] {
        for i in 0..count {
            let frame = if reverse { n - i - 1 } else { i };
            let gain = (FRAC_PI_2 * i as f64 / count as f64).sin().powi(2);
            for v in &mut pcm[frame * channels..(frame + 1) * channels] {
                *v = (*v as f64 * gain) as f32;
            }
        }
    }
    Ok(())
}

fn quantile(x: &mut [f64], q: f64) -> f64 {
    let pos = (x.len() - 1) as f64 * q;
    let (_, value, right) = x.select_nth_unstable_by(pos as usize, f64::total_cmp);
    if pos.fract() == 0. {
        *value
    } else {
        *value + (right.iter().copied().fold(f64::INFINITY, f64::min) - *value) * pos.fract()
    }
}

fn local_contrast(score: &[f64]) -> Vec<f64> {
    let n = score.len();
    (0..n)
        .map(|i| {
            let mut neighborhood: [f64; 81] = std::array::from_fn(|j| {
                // 短い素材でも両端を折り返して中央値を計算する。
                let k = (i as isize + j as isize - 40).rem_euclid(2 * n as isize) as usize;
                score[k.min(2 * n - 1 - k)]
            });
            score[i] - quantile(&mut neighborhood, 0.5)
        })
        .collect()
}

fn peaks(x: &[f64]) -> Vec<usize> {
    let mut candidates = (1..x.len().saturating_sub(1))
        .filter(|&j| x[j] >= 0.052 && x[j] > x[j - 1] && x[j] >= x[j + 1])
        .collect::<Vec<_>>();
    candidates.sort_unstable_by(|&a, &b| x[b].total_cmp(&x[a]));
    let mut taken = vec![false; x.len()];
    candidates.retain(|&j| {
        if taken[j] {
            return false;
        }
        taken[j.saturating_sub(8)..(j + 9).min(x.len())].fill(true);
        // ピークの両側に 0.03 以上の谷があるかを、高いピークに出会うまで調べる。
        let lower = |v: &f64| *v <= x[j] - 0.03;
        x[..j].iter().rev().take_while(|&&v| v <= x[j]).any(lower)
            && x[j + 1..].iter().take_while(|&&v| v <= x[j]).any(lower)
    });
    candidates.sort_unstable();
    candidates
}

fn accept(energy: &[Bands], reference: &Bands, j: usize, v: f64, offset: f64) -> bool {
    if v >= 0.29 {
        return true;
    }
    let mut lift = -90.0_f64;
    let mut gain = 0.0_f64;
    for b in 0..6 {
        let mut history = [0.; 17];
        let before = &energy[j.saturating_sub(23)..(j - 6).max(1)];
        for (out, row) in history.iter_mut().zip(before) {
            *out = row[b];
        }
        let old = quantile(&mut history[..before.len()], 0.8);
        let new = energy[j - 1..(j + 12).min(energy.len())]
            .iter()
            .map(|x| x[b])
            .fold(0., f64::max);
        let increment = (new - old) / reference[b];
        gain = gain.max(increment);
        if increment > 0.022 {
            lift = lift.max(20. * ((new + 0.0001) / (old + 0.0001)).log10());
        }
    }
    (v >= 0.10 && lift >= 8.)
        || (offset < 0.21 && v >= 0.055 && lift > 8.2)
        || (offset < 0.19 && v > 0.10 && lift >= 4.8 && gain > 0.045)
}

impl<'a> Wave<'a> {
    /// 短いドラム素材のマルチバンド解析。8〜192 kHz。BPM は弱い候補の
    /// 採否だけに使い、打音の時刻をグリッドに移さない。拍が不明なら None。
    ///
    /// ```
    /// use sequencer_dsp::Wave;
    /// let pcm = vec![0.; 4800];
    /// let wave = Wave::new(&pcm, 48000, 2)?;
    /// let slices = wave.drum_slices(Some(120.0))?;
    /// for pair in slices.boundaries().windows(2) {
    ///     let raw = wave.slice(pair[0]..pair[1])?;
    ///     assert!(raw.frames() > 0);
    /// }
    /// # Ok::<(), &'static str>(())
    /// ```
    pub fn drum_slices(self, bpm: Option<f64>) -> Result<DrumSlices<'a>> {
        if !(8000..=192000).contains(&self.rate) {
            return Err("unsupported sample rate");
        }
        if bpm.is_some_and(|b| !b.is_finite() || b <= 0.) {
            return Err("invalid BPM");
        }
        let mut hits: Vec<DrumHit> = Vec::new();
        let peak = self.pcm.iter().map(|x| x.abs()).fold(0., f32::max);
        if peak < 1e-7 {
            return Ok(DrumSlices { wave: self, hits });
        }
        if peak > 1e9 {
            return Err("PCM out of range");
        }
        let hop = ((self.rate + 500) / 1000) as usize;
        let (score, energy) = spectrum::features(self, hop);
        let reference: Bands = std::array::from_fn(|b| {
            quantile(&mut energy.iter().map(|v| v[b]).collect::<Vec<_>>(), 0.99).max(0.0001)
        });
        let contrast = local_contrast(&score);
        let first = score.iter().take(18).copied().fold(0., f64::max);
        if first > 0.25 {
            hits.push(DrumHit {
                start: 0,
                attack: 0,
                peak: 0,
                score: first,
            });
        }
        let rate = self.rate as f64;
        for j in peaks(&contrast) {
            let v = contrast[j];
            let pos = j * hop;
            let offset = bpm.map_or(1., |b| {
                let step = pos as f64 / rate * b / 15.;
                (step - step.round()).abs()
            });
            if j < 6 || !accept(&energy, &reference, j, v, offset) {
                continue;
            }
            // 近接した山は最初の打音を優先。非常に強い後続音だけを例外にする。
            if let Some(prev) = hits.last() {
                let gap = pos - prev.peak;
                if (gap as f64) < rate * 0.050 {
                    if prev.peak == 0 || v <= 3.2 * prev.score || gap <= 15 * hop {
                        continue;
                    }
                    hits.pop();
                }
            }
            let (mut start, attack) = refine::refine(self, pos, hop);
            if hits.is_empty() && start < (rate * 0.035) as usize {
                start = 0;
            }
            hits.push(DrumHit {
                start,
                attack,
                peak: pos,
                score: v,
            });
        }
        Ok(DrumSlices { wave: self, hits })
    }
}
