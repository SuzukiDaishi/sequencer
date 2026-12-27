//! 打音の周辺だけを再解析する。フィルタは位置決め専用で、元の PCM は加工しない。
use super::{quantile, Wave};
use std::f64::consts::{PI, SQRT_2};

type Levels = [f64; 4];

/// 2 次 Butterworth 原型の双一次変換。低域・高域は 2 次、帯域通過は 4 次。
struct Filter {
    b: [f64; 5],
    a: [f64; 5],
    state: [f64; 5],
}

impl Filter {
    fn new(rate: u32, low: f64, high: f64) -> Self {
        let warp = |f: f64| (PI * f / rate as f64).tan();
        let (l, h) = (warp(low), warp(high));
        // H = v² / (u² + √2 uv + v²)。以下は z^-1 の昇べき順。
        let (u, v) = if low == 0. {
            ([1., -1., 0.], [h, h, 0.])
        } else if high == 0. {
            ([l, l, 0.], [1., -1., 0.])
        } else {
            (
                [1. + l * h, 2. * (l * h - 1.), 1. + l * h],
                [h - l, 0., l - h],
            )
        };
        let mut a = [0.; 5];
        let mut b = [0.; 5];
        for i in 0..3 {
            for j in 0..3 {
                b[i + j] += v[i] * v[j];
                a[i + j] += u[i] * u[j] + SQRT_2 * u[i] * v[j] + v[i] * v[j];
            }
        }
        let factor = a[0];
        Self {
            b: b.map(|x| x / factor),
            a: a.map(|x| x / factor),
            state: [0.; 5],
        }
    }

    fn tick(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.state[0];
        for i in 1..5 {
            self.state[i - 1] = self.b[i] * x - self.a[i] * y + self.state[i];
        }
        y
    }
}

fn envelopes(w: Wave, start: usize, stop: usize) -> Vec<Levels> {
    let mut power = vec![[0.; 4]; stop - start];
    for ch in 0..w.width {
        let mut hi = Filter::new(w.rate, 3800., 0.);
        let mut mid = Filter::new(w.rate, 320., 3600.);
        let mut lo = Filter::new(w.rate, 0., 320.);
        for (i, row) in power.iter_mut().enumerate() {
            let x = w.frame(start + i)[ch] as f64;
            for (p, v) in row.iter_mut().zip([x, hi.tick(x), mid.tick(x), lo.tick(x)]) {
                *p += v * v;
            }
        }
    }
    let widths = [13, 17, 26, 40].map(|n| (n * w.rate as usize).div_ceil(44100));
    let mut total = [0.; 4];
    let mut env = Vec::with_capacity(power.len());
    for (i, row) in power.iter().enumerate() {
        env.push(std::array::from_fn(|k| {
            total[k] += row[k];
            if i >= widths[k] {
                total[k] -= power[i - widths[k]][k];
            }
            (total[k].max(0.) / (w.width * widths[k]) as f64).sqrt()
        }));
    }
    env
}

fn levels(env: &[Levels], q: f64) -> Levels {
    std::array::from_fn(|k| quantile(&mut env.iter().map(|x| x[k]).collect::<Vec<_>>(), q))
}

pub(super) fn refine(w: Wave, peak: usize, h: usize) -> (usize, usize) {
    if peak < 24 * h {
        return (0, 0);
    }
    // フィルタの立ち上がりを捨ててから、約 22 ms 前の背景音と比較する。
    let start = peak.saturating_sub(42 * h);
    let end = (peak + 6 * h).min(w.frames());
    let env = envelopes(w, start, end);
    let p = peak - start;
    let base = levels(&env[p - 22 * h..p - 7 * h], 0.85);
    let region = &env[p - 6 * h..];
    let top = levels(region, 0.97);
    let held = (9 * w.rate as usize).div_ceil(44100);
    let threshold: Levels =
        std::array::from_fn(|i| (base[i] * 1.6).max(base[i] + 0.05 * (top[i] - base[i])));
    let first = region.windows(held).position(|window| {
        (0..4).any(|i| {
            top[i] > (base[i] * 2.15).max(0.00032) && window.iter().all(|x| x[i] > threshold[i])
        })
    });
    let delay = (12 * w.rate as usize).div_ceil(44100);
    let attack = first
        .map_or(p - 2 * h, |i| {
            p - 6 * h + (i + held - 1).saturating_sub(delay)
        })
        .min(p + h)
        .min(env.len() - 1);
    let hot = levels(&env[attack - 3 * h..attack], 0.65)[0];
    let guard = ((19. + hot * 570.).clamp(19., 85.) * w.rate as f64 / 44100.) as usize;
    let span = (2. * h as f64 + 1450. * (hot - 0.025).max(0.) * w.rate as f64 / 44100.)
        .min(6. * h as f64) as usize;
    let last = attack - guard;
    let first = last - span;
    let median = levels(&env[first..=last], 0.5)[0];
    let cost = |j: usize| {
        let edge = w
            .frame(start + j - 1)
            .iter()
            .chain(w.frame(start + j))
            .map(|v| v.abs() as f64)
            .fold(0., f64::max);
        let distance = (last - j) as f64 / span as f64;
        edge + 0.18 * env[j][0] + (0.0006 + 0.1 * median) * distance * distance
    };
    let best = (first..=last)
        .min_by(|&a, &b| cost(a).total_cmp(&cost(b)))
        .unwrap();
    (start + best, start + attack)
}
