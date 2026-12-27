//! 短窓と長窓を別々に処理する。全時刻の FFT ビンは保存しない。
use super::{quantile, Bands, Wave};
use realfft::RealFftPlanner;
use std::f64::consts::TAU;

const EDGES: [usize; 7] = [0, 180, 550, 1600, 4200, 8500, 17500];

fn summarize(values: &[Bands], score: &mut [f64], weight: f64) {
    let scale: Bands = std::array::from_fn(|i| {
        quantile(&mut values.iter().map(|v| v[i]).collect::<Vec<_>>(), 0.992).max(0.015)
    });
    for (s, row) in score.iter_mut().zip(values) {
        let mut top = 0.0_f64;
        let mut sum = 0.;
        for i in 0..6 {
            let v = row[i] / scale[i];
            top = top.max(v);
            sum += v;
        }
        *s += weight * (0.45 * top + 0.55 * sum / 6.);
    }
}

/// 1 周目で各帯域の基準振幅を決め、2 周目で対数スペクトルの正の差を計算する。
fn analyze(
    w: Wave,
    hop: usize,
    size: usize,
    lag: usize,
    weights: [f64; 2],
    score: &mut [f64],
) -> Vec<Bands> {
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(size);
    let mut input = fft.make_input_vec();
    let mut output = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let bins = EDGES.map(|freq| (freq * size).div_ceil(w.rate as usize).min(output.len()));
    let mut spectrum = vec![0.; bins[6]];
    let window: Vec<_> = (0..size)
        .map(|i| (0.5 - 0.5 * (i as f64 * TAU / size as f64).cos()) as f32)
        .collect();
    let mut transform = |t: usize, spectrum: &mut [f32]| {
        spectrum.fill(0.);
        let center = t * hop;
        let lo = center.saturating_sub(size / 2);
        let hi = (center + size / 2).min(w.frames());
        let offset = (size / 2).saturating_sub(center);
        for ch in 0..w.width {
            input.fill(0.);
            for (k, i) in (lo..hi).enumerate() {
                input[k + offset] = w.pcm[i * w.width + ch] * window[k + offset];
            }
            fft.process_with_scratch(&mut input, &mut output, &mut scratch)
                .expect("matching FFT buffers");
            for (v, z) in spectrum.iter_mut().zip(&output) {
                *v += z.norm_sqr();
            }
        }
        let scale = 2. / size as f32 / (w.width as f32).sqrt();
        for v in spectrum {
            *v = v.sqrt() * scale;
        }
    };

    let mut energy = vec![[0.; 6]; score.len()];
    for (t, row) in energy.iter_mut().enumerate() {
        transform(t, &mut spectrum);
        for (b, band) in bins.windows(2).enumerate() {
            row[b] = spectrum[band[0]..band[1]]
                .iter()
                .map(|&x| (x as f64).powi(2))
                .sum::<f64>()
                .sqrt();
        }
    }
    let reference: Bands = std::array::from_fn(|i| {
        quantile(&mut energy.iter().map(|v| v[i]).collect::<Vec<_>>(), 0.99).max(0.0001)
    });
    let mut history = vec![vec![0.0_f32; spectrum.len()]; lag];
    let mut flux = vec![[0.; 6]; score.len()];
    let mut rise = vec![[0.; 6]; score.len()];
    for t in 0..score.len() {
        transform(t, &mut spectrum);
        let past = &mut history[t % lag];
        for (b, band) in bins.windows(2).enumerate() {
            let (start, end) = (band[0], band[1]);
            if start == end {
                continue;
            }
            let scale = 22. * ((end - start) as f64).sqrt() / reference[b];
            let mut delta = 0.;
            // 過去の隣接ビンの最大値を使い、わずかな周波数移動を除外する。
            for k in start..end {
                let prev = past[k.saturating_sub(1).max(start)]
                    .max(past[k])
                    .max(past[(k + 1).min(end - 1)]);
                if spectrum[k] > prev {
                    delta += ((1. + spectrum[k] as f64 * scale) / (1. + prev as f64 * scale)).ln();
                }
            }
            flux[t][b] = delta / (end - start) as f64;
            let old = if t < lag { 0. } else { energy[t - lag][b] };
            rise[t][b] = (energy[t][b] - old).max(0.) / reference[b];
        }
        past.copy_from_slice(&spectrum);
    }
    summarize(&flux, score, weights[0]);
    summarize(&rise, score, weights[1]);
    energy
}

pub(super) fn features(w: Wave, hop: usize) -> (Vec<f64>, Vec<Bands>) {
    let mut score = vec![0.; w.frames().div_ceil(hop)];
    // 44.1 / 48 kHz では 512・1536。倍速サンプリングでも窓の時間幅を維持する。
    let short = 512 * ((w.rate as usize + 22050) / 44100).max(1);
    let energy = analyze(w, hop, short, 4, [0.48, 0.20], &mut score);
    analyze(w, hop, short * 3, 9, [0.24, 0.08], &mut score);
    // σ = 1.25 ホップのガウス平滑化（端は最近値）。
    let kernel = (-5..=5)
        .map(|i| (-0.5 * (i as f64 / 1.25).powi(2)).exp())
        .collect::<Vec<_>>();
    let sum = kernel.iter().sum::<f64>();
    let mut smoothed: Vec<f64> = (0..score.len())
        .map(|t| {
            kernel
                .iter()
                .enumerate()
                .map(|(k, weight)| score[(t + k).saturating_sub(5).min(score.len() - 1)] * weight)
                .sum::<f64>()
                / sum
        })
        .collect();
    let scale = quantile(&mut smoothed.clone(), 0.995).max(1e-8);
    for value in &mut smoothed {
        *value /= scale;
    }
    (smoothed, energy)
}
