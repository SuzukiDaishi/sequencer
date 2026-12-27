//! ブラウザとネイティブで同じ曲を生成する。JS は画面・ファイル選択・再生機器を担当する。
//! ビルド方法は scripts/build-studio.sh、利用例は examples/ を参照。
use sequencer::prelude::*;
use serde::Deserialize;
use std::f64::consts::TAU;
#[cfg(target_arch = "wasm32")]
mod web;
pub const RATE: u32 = 48000;

/// 著作権のある録音を使わず、正弦波と決定的な雑音から試聴用の打音を作る。
pub fn percussion(id: usize) -> Vec<f32> {
    let durations = [360, 260, 100, 440, 270, 160, 350, 280];
    let kind = id % durations.len();
    let mut seed = 31u32;
    let frames = durations[kind] * 48;
    (0..frames)
        .map(|i| {
            let t = i as f64 / RATE as f64;
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = 2. * seed as f64 / u32::MAX as f64 - 1.;
            let sine = |f: f64| (TAU * f * t).sin();
            let metallic = (sine(6214.) + sine(9731.) + sine(7503.)) / 3.;
            let v = match kind {
                0 => {
                    0.87 * (TAU * (48. * t + 2.7 * (1. - (-56. * t).exp()))).sin()
                        * (-11. * t).exp()
                        + noise * 0.14 * (-340. * t).exp()
                }
                1 => 0.44 * sine(193.) * (-24. * t).exp() + 0.48 * noise * (-17. * t).exp(),
                2 => (0.33 * noise + 0.35 * metallic) * (-66. * t).exp(),
                3 => (0.26 * noise + 0.21 * metallic) * (-11. * t).exp(),
                4 => {
                    0.5 * noise
                        * (if t < 0.036 {
                            (-190. * (t % 0.012)).exp()
                        } else {
                            (-19. * (t - 0.036)).exp()
                        })
                }
                5 => (0.44 * sine(510.) + 0.22 * sine(1370.) + 0.25 * noise) * (-42. * t).exp(),
                6 => {
                    0.8 * (TAU * (97. * t + 1.6 * (1. - (-30. * t).exp()))).sin() * (-12. * t).exp()
                }
                _ => 0.36 * (sine(554.) + sine(831.)) * (-17. * t).exp(),
            };
            (v * ((frames - i - 1) as f64 / 144.).min(1.)) as f32
        })
        .collect()
}
/// 読み込み前でも等分割・アタック検出を比較できる 2 秒の素材。
pub fn demo_wave() -> Vec<f32> {
    let mut v = vec![0.; 96000];
    for (i, id) in [0, 2, 1, 2, 6, 5, 4, 7].into_iter().enumerate() {
        for (y, x) in v[i * 12000..].iter_mut().zip(percussion(id)) {
            *y += x;
        }
    }
    v
}
#[derive(Deserialize)]
pub struct Part {
    pub from: usize,
    pub to: usize,
    pub notes: Vec<f32>,
}
#[derive(Deserialize)]
pub struct Bar {
    pub notes: Vec<f32>,
    pub parts: Vec<Part>,
}
#[derive(Deserialize)]
pub struct Row {
    pub pad: usize,
    pub bars: Vec<Bar>,
    pub gain: f32,
    pub pan: f32,
    pub speed: f32,
    pub pitch: f32,
    pub mode: u8,
    pub bpm: f64,
    pub meter: u16,
    pub chance: f32,
    pub jitter: u32,
    pub tail: u8,
    pub fade: u32,
    pub ease: u8,
    pub reverse: bool,
    pub duck: f32,
    pub choke: bool,
}
#[derive(Deserialize)]
pub struct Project {
    pub bpm: f64,
    pub bars: u32,
    pub swing: f32,
    pub master: f32,
    pub seed: u64,
    pub rows: Vec<Row>,
    /// Some のときは指定トラックのマスター前モノラルのみを出力。
    #[serde(default)]
    pub stem: Option<usize>,
}
fn grid(notes: &[f32], swing: f32, bpm: f64, meter: u16) -> sequencer::Result<Grid> {
    if notes.is_empty() || notes.len() > 128 {
        return Err(Error::Invalid("bad grid"));
    }
    let delay =
        (RATE as f64 * 60. / bpm * meter as f64 / notes.len() as f64 * swing as f64).round() as i64;
    Grid::from_hits(notes.iter().enumerate().map(|(i, &v)| {
        (v != 0.).then_some(Hit {
            velocity: v.abs(),
            reversed: v < 0.,
            shift: if i % 2 == 1 { delay } else { 0 },
            ..Hit::default()
        })
    }))
}
impl Row {
    fn score(&self, project: &Project, id: usize) -> sequencer::Result<Grid> {
        let bpm = if self.bpm == 0. {
            project.bpm
        } else {
            self.bpm
        };
        let mut phrase: Option<Grid> = None;
        for bar in &self.bars {
            let mut g = grid(&bar.notes, project.swing, bpm, self.meter)?;
            for part in &bar.parts {
                g =
                    g.subdivide_range(part.from..part.to, grid(&part.notes, 0., bpm, self.meter)?)?;
            }
            phrase = Some(match phrase {
                None => g,
                Some(prev) => prev.then(g)?,
            });
        }
        let mut score = phrase.ok_or(Error::Invalid("empty phrase"))?;
        if self.mode == 2 {
            score = score.reverse()?
        }
        Ok(score
            .looped(
                Loop::Forever,
                if self.mode == 1 {
                    LoopMode::PingPong
                } else {
                    LoopMode::Forward
                },
            )?
            .probability(self.chance)?
            .humanize(ms(self.jitter), self.jitter as f32 / 100.)?
            .seed(project.seed.wrapping_add(id as u64)))
    }
}
/// 実際に出力に使う処理。各素材はモノラル、メインは左右 2 ch。
pub fn render(project: &Project, pads: &[Sample]) -> sequencer::Result<Vec<f32>> {
    if !(40.0..=240.).contains(&project.bpm)
        || !(1..=8).contains(&project.bars)
        || project.rows.len() > 16
        || !(0.0..=0.45).contains(&project.swing)
        || project.stem.is_some_and(|n| n >= project.rows.len())
    {
        return Err(Error::Invalid("project size"));
    }
    let mut song = Sequencer::new(RATE, project.bpm)?;
    song.set_output_layout(Layout::Stereo)?;
    song.set(song.master_gain(), project.master)?;
    let hats = ChokeGroup::new();
    let mut key = None;
    let mut stem = None;
    for (i, r) in project.rows.iter().enumerate() {
        if r.bars.len() > 8
            || !(1..=8).contains(&r.meter)
            || r.bpm != 0. && !(40.0..=240.).contains(&r.bpm)
            || !(-1.0..=1.).contains(&r.pan)
            || r.jitter > 50
            || !(0.0..=1.).contains(&r.duck)
            || r.mode > 2
            || r.ease > 3
            || r.tail > 2
        {
            return Err(Error::Invalid("invalid track setting"));
        }
        let sample = pads
            .get(r.pad)
            .ok_or(Error::Invalid("missing pad"))?
            .clone();
        let ease = match r.ease {
            1 => Ease::Linear,
            2 => Ease::EaseIn,
            3 => Ease::EaseOut,
            _ => Ease::SmoothStep,
        };
        let tail = match r.tail {
            1 => Tail::Cut,
            2 => Tail::Fade(ms(r.fade), ease),
            _ => Tail::Natural,
        };
        let mut tone = sample
            .tail(tail)
            .speed(r.speed)?
            .transpose(r.pitch)?
            .boxed();
        if r.reverse {
            tone = tone.reverse().boxed()
        }
        if r.choke {
            tone = tone.choke(&hats).boxed()
        }
        let track = song.track(tone, r.score(project, i)?)?;
        if project.stem == Some(i) {
            stem = Some(track);
        }
        song.set_track_layout(track, Layout::Mono)?;
        song.set_track_meter(track, Meter::new(r.meter, 4)?)?;
        if r.bpm > 0. {
            song.set_track_tempo(track, Tempo::Bpm(r.bpm))?
        }
        song.set(track.gain(), r.gain)?;
        let angle = (r.pan + 1.) * std::f32::consts::FRAC_PI_4;
        song.set_main_matrix(
            track,
            Matrix::new(vec![vec![angle.cos()], vec![angle.sin()]])?,
        )?;
        if let Some(k) = key {
            if r.duck > 0. {
                song.duck(
                    track,
                    k,
                    Duck {
                        amount: r.duck,
                        ..Duck::default()
                    },
                )?;
            }
        } else {
            key = Some(track)
        }
    }
    if let Some(track) = stem {
        let mut result = song.render_bars_to(project.bars, Tracks::only([track]))?;
        return Ok(result.stems.remove(0).1);
    }
    song.render_bars(project.bars)
}
