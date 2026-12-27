//! 読み込み済みのインターリーブ PCM をオフラインで解析・加工する。
//! 返す位置と範囲はすべて元の波形上のフレーム単位（終端を含まない）。
#![forbid(unsafe_code)]
mod drum;
pub use drum::{fade_drum_pad, DrumHit, DrumSlices};
use std::ops::Range;
pub type Result<T> = std::result::Result<T, &'static str>;
#[derive(Debug, Clone, Copy)]
pub struct Pitch {
    pub hz: f64,
    pub confidence: f64,
}
impl Pitch {
    pub fn midi(self) -> f64 {
        69. + 12. * (self.hz / 440.).log2()
    }
}
#[derive(Debug, Clone)]
pub struct TempoEstimate {
    pub bpm: f64,
    pub beats: Vec<usize>,
    pub confidence: f64,
}
#[derive(Debug, Clone)]
pub struct Edit {
    pub gain: f32,
    pub reverse: bool,
    pub normalize: bool,
    pub fade_in: usize,
    pub fade_out: usize,
    pub speed: f64,
}
impl Default for Edit {
    fn default() -> Self {
        Self {
            gain: 1.,
            reverse: false,
            normalize: false,
            fade_in: 0,
            fade_out: 0,
            speed: 1.,
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Wave<'a> {
    pcm: &'a [f32],
    rate: u32,
    width: usize,
}
impl<'a> Wave<'a> {
    pub fn new(pcm: &'a [f32], rate: u32, channels: usize) -> Result<Self> {
        if rate == 0
            || channels == 0
            || pcm.is_empty()
            || !pcm.len().is_multiple_of(channels)
            || pcm.iter().any(|x| !x.is_finite())
        {
            return Err("invalid audio");
        }
        Ok(Self {
            pcm,
            rate,
            width: channels,
        })
    }
    pub fn frames(self) -> usize {
        self.pcm.len() / self.width
    }
    pub fn slice(self, r: Range<usize>) -> Result<Self> {
        if r.is_empty() || r.end > self.frames() {
            return Err("bad interval");
        }
        Ok(Self {
            pcm: &self.pcm[r.start * self.width..r.end * self.width],
            ..self
        })
    }
    pub fn pcm(self) -> &'a [f32] {
        self.pcm
    }
    fn frame(self, i: usize) -> &'a [f32] {
        &self.pcm[i * self.width..(i + 1) * self.width]
    }
    /// 余りを捨てずに等分する。先頭 0 と終端 N を含む。
    pub fn equal(self, k: usize) -> Result<Vec<usize>> {
        if k == 0 || k > self.frames() {
            return Err("invalid division");
        }
        Ok((0..=k).map(|i| boundary(self.frames(), i, k)).collect())
    }
    /// 各区画に境界を置き、短すぎる破片や重複を避ける。
    pub fn random(self, k: usize, mut seed: u64) -> Result<Vec<usize>> {
        let mut out = self.equal(k)?;
        for i in 1..k {
            let low = (out[i - 1] + out[i]) / 2 + 1;
            let high = (out[i] + out[i + 1]) / 2;
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            out[i] = low + ((seed >> 32) as usize % (high + 1 - low));
        }
        Ok(out)
    }
    /// 全チャンネル共通の境界を選ぶ。交差がないときは元の位置を返す。
    pub fn zero_crossing(self, at: usize, radius: usize) -> Result<usize> {
        if at > self.frames() {
            return Err("bad position");
        }
        if at == 0 || at == self.frames() {
            return Ok(at);
        }
        let mut best = (f64::INFINITY, at);
        for i in at.saturating_sub(radius).max(1)..=at.saturating_add(radius).min(self.frames() - 1)
        {
            let (prev, next) = (self.frame(i - 1), self.frame(i));
            if !prev
                .iter()
                .zip(next)
                .any(|(&a, &b)| (a <= 0. && b >= 0.) || (a >= 0. && b <= 0.))
            {
                continue;
            }
            let cost = prev
                .iter()
                .chain(next)
                .map(|&x| f64::from(x).abs())
                .sum::<f64>()
                / self.width as f64
                + 0.001 * i.abs_diff(at) as f64 / radius.max(1) as f64;
            if cost < best.0 {
                best = (cost, i)
            }
        }
        Ok(best.1)
    }
    /// 5 ms ごとの RMS の正の変化を適応しきい値と比較する。
    pub fn onsets(self, sensitivity: f64, min_gap: usize) -> Vec<usize> {
        let hop = (self.rate as usize / 200).max(1);
        let level = self
            .pcm
            .chunks(hop.saturating_mul(self.width))
            .map(|s| (s.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / s.len() as f64).sqrt())
            .collect::<Vec<_>>();
        let peak = level.iter().copied().fold(0., f64::max);
        if peak < 1e-7 {
            return Vec::new();
        }
        let floor = peak * (0.01 + 0.22 * (1. - sensitivity.clamp(0., 1.)));
        let mut attacks = Vec::new();
        let mut baseline = 0.;
        for (i, &value) in level.iter().enumerate() {
            let rise = value - if i == 0 { 0. } else { level[i - 1] };
            if rise > floor + baseline * 0.8
                && attacks.last().is_none_or(|&last| i * hop - last >= min_gap)
            {
                attacks.push(i * hop);
            }
            baseline = 0.9 * baseline + 0.1 * value;
        }
        attacks
    }
    /// 隣接オンセットの間隔と倍・半テンポを採点。無音や少数の発音なら None。
    pub fn tempo(self) -> Option<TempoEstimate> {
        let hits = self.onsets(0.72, (self.rate as usize / 12).max(1));
        if hits.len() < 4 {
            return None;
        }
        let rate = f64::from(self.rate);
        let gaps: Vec<f64> = hits.windows(2).map(|w| (w[1] - w[0]) as f64).collect();
        let mut best = (0., 0.);
        for bpm in 50..=210 {
            let period = 60. * rate / bpm as f64;
            let score = gaps
                .iter()
                .map(|gap| {
                    // 8 分音符が続く場合は半拍も許す。直接その拍を打つ候補を優先。
                    let cycles = if gap / period < 0.75 {
                        0.5
                    } else {
                        (gap / period).round().clamp(1., 4.)
                    };
                    let err = (gap - period * cycles).abs() / period;
                    (1. - err / 0.08).max(0.) / if cycles < 1. { 1.5 } else { cycles }
                })
                .sum::<f64>()
                / gaps.len() as f64;
            if score > best.0 {
                best = (score, period)
            }
        }
        if best.0 < 0.18 {
            return None;
        }
        let mut sum = 0.;
        let mut count = 0.;
        for gap in gaps {
            let k = if gap / best.1 < 0.75 {
                0.5
            } else {
                (gap / best.1).round()
            };
            if k >= 0.5 && (gap - k * best.1).abs() < best.1 * 0.08 {
                sum += gap;
                count += k
            }
        }
        if count == 0. {
            return None;
        }
        let period = sum / count;
        let beats = (0..)
            .map(|i: usize| hits[0] + (i as f64 * period).round() as usize)
            .take_while(|&i| i < self.frames())
            .collect();
        Some(TempoEstimate {
            bpm: 60. * rate / period,
            beats,
            confidence: best.0,
        })
    }
    /// 単音の YIN。複数窓から信頼度の高い候補を取り、放物線補間で周期を求める。
    pub fn pitch(self) -> Option<Pitch> {
        let stride = (self.rate as usize / 12000).max(1);
        let rate = f64::from(self.rate) / stride as f64;
        let max = ((rate / 45.) as usize).min(self.frames() / stride / 3);
        let min = ((rate / 1600.) as usize).max(2);
        if max <= min + 1 {
            return None;
        }
        let n = (3 * max).min(self.frames() / stride);
        let mut best = None;
        for part in 0..5 {
            let start = (self.frames() - n * stride) / 6 * (part + 1);
            let channel = (0..self.width).max_by(|&a, &b| {
                let energy = |ch: usize| {
                    (0..n)
                        .step_by(8)
                        .map(|i| f64::from(self.frame(start + i * stride)[ch]).powi(2))
                        .sum::<f64>()
                };
                energy(a).total_cmp(&energy(b))
            })?;
            let x: Vec<f64> = (0..n)
                .map(|i| {
                    (0..stride)
                        .map(|k| f64::from(self.frame(start + i * stride + k)[channel]))
                        .sum::<f64>()
                        / stride as f64
                })
                .collect();
            let mut diff = vec![1.; max + 1];
            let mut sum = 0.;
            for lag in 1..=max {
                let d = (0..n - max)
                    .map(|i| (x[i] - x[i + lag]).powi(2))
                    .sum::<f64>();
                sum += d;
                if sum > 1e-10 {
                    diff[lag] = d * lag as f64 / sum
                }
            }
            if let Some(i) = (min..max)
                .find(|&i| diff[i] < 0.15 && diff[i] <= diff[i - 1] && diff[i] < diff[i + 1])
            {
                let correction =
                    0.5 * (diff[i - 1] - diff[i + 1]) / (diff[i - 1] - 2. * diff[i] + diff[i + 1]);
                let p = Pitch {
                    hz: rate / (i as f64 + correction),
                    confidence: 1. - diff[i],
                };
                if best.is_none_or(|prev: Pitch| prev.confidence < p.confidence) {
                    best = Some(p)
                }
            }
        }
        best
    }
    /// 指定したループ開始に対し、終了候補の前後の波形差が最小となる位置を探す。
    pub fn loop_end(self, start: usize, near: usize, radius: usize) -> Option<usize> {
        let window = (self.rate as usize / 500).max(2);
        if start < window || start.checked_add(window)? > self.frames() {
            return None;
        }
        let a = start - window;
        let b = start + window;
        let lo = near.saturating_sub(radius).max(b);
        let hi = near
            .saturating_add(radius)
            .min(self.frames().checked_sub(window)?);
        if lo > hi {
            return None;
        }
        let mut best = (f64::INFINITY, near);
        for end in lo..=hi {
            let error = (a..b)
                .flat_map(|i| self.frame(i).iter().zip(self.frame(end + (i - a) - window)))
                .map(|(&x, &y)| (f64::from(x) - f64::from(y)).powi(2))
                .sum::<f64>();
            if error < best.0 {
                best = (error, end)
            }
        }
        Some(best.1)
    }
    pub fn edit(self, settings: &Edit) -> Result<Vec<f32>> {
        let e = settings;
        if !e.speed.is_finite() || e.speed <= 0. || !e.gain.is_finite() || e.gain < 0. {
            return Err("invalid edit");
        }
        let peak = if e.normalize {
            self.pcm.iter().map(|v| v.abs()).fold(0., f32::max)
        } else {
            1.
        };
        let gain = e.gain as f64 / if peak == 0. { 1. } else { peak as f64 };
        let n = (self.frames() as f64 / e.speed).ceil().max(1.) as usize;
        let mut out = Vec::new();
        out.try_reserve_exact(n.checked_mul(self.width).ok_or("overflow")?)
            .map_err(|_| "capacity")?;
        for i in 0..n {
            let pos = i as f64 * e.speed;
            let a = (pos as usize).min(self.frames() - 1);
            let b = (a + 1).min(self.frames() - 1);
            let index = |i| if e.reverse { self.frames() - 1 - i } else { i };
            let ramp = |i: usize, len: usize| {
                if len < 2 {
                    1.
                } else {
                    (i as f64 / (len.min(n) - 1).max(1) as f64).min(1.)
                }
            };
            let g = gain * ramp(i, e.fade_in) * ramp(n - i - 1, e.fade_out);
            for (&x, &y) in self.frame(index(a)).iter().zip(self.frame(index(b))) {
                let v =
                    ((f64::from(x) * (1. - pos.fract()) + f64::from(y) * pos.fract()) * g) as f32;
                if !v.is_finite() {
                    return Err("gain overflow");
                }
                out.push(v)
            }
        }
        Ok(out)
    }
}
fn boundary(frames: usize, i: usize, count: usize) -> usize {
    (i as u128 * frames as u128 / count as u128) as usize
}

#[cfg(kani)]
mod proofs {
    use super::*;
    #[kani::proof]
    fn drum_fades_leave_the_middle_intact() {
        // 32 bit フレーム数の単発区間。ループを含まない実際の長さ計算を検証する。
        let (frames, rate, lead): (u32, u32, u32) = kani::any();
        kani::assume(frames > 0 && lead < frames && (8000..=192000).contains(&rate));
        let n = frames as usize;
        let (start, end) = drum::fade_lengths(n, rate, lead as usize);
        assert!(start <= n / 4 && end <= n / 4);
        assert!(start <= (lead as usize).max(1));
        assert!(start + end < n);
        kani::cover!(
            frames == 4410 && rate == 44100 && lead == 200 && start == 132 && end == 176,
            "stereo pad timing"
        );
    }

    #[kani::proof]
    #[kani::solver(kissat)]
    fn cuts_cover_the_source() {
        // 1〜4096 フレーム、最大 32 分割。任意の隣接境界を検査。
        let (n, k, i): (usize, usize, usize) = kani::any();
        kani::assume(n > 0 && n <= 4096 && k > 0 && k <= 32 && k <= n && i < k);
        let a = boundary(n, i, k);
        let b = boundary(n, i + 1, k);
        assert!(a < b && b <= n);
        assert_eq!(a == 0, i == 0);
        assert_eq!(b == n, i + 1 == k);
        kani::cover!(k == 7 && n == 4096 && b == 4096, "last uneven slice");
    }
}
