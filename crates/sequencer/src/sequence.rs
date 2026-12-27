use crate::*;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Time {
    Bars(f64),
    Beats(f64),
    Millis(f64),
    Frames(u64),
}
pub fn ms(n: u32) -> Time {
    Time::Millis(n as f64)
}
pub fn beats(n: u32) -> Time {
    Time::Beats(n as f64)
}
impl Time {
    pub(crate) fn count(self, rate: u32) -> Result<u64> {
        match self {
            Self::Millis(n) if n.is_finite() && n >= 0. => {
                let frames = (n * rate as f64 / 1000.).round();
                if frames >= u64::MAX as f64 {
                    return Err(Error::TimeOverflow);
                }
                Ok(frames as u64)
            }
            Self::Frames(n) => Ok(n),
            _ => Err(Error::Invalid("expected milliseconds or frames")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub velocity: f32,
    pub key: Option<char>,
    pub reversed: bool,
    /// 正なら後ろ、負なら前に動かす。元のマスの終端は変えない。
    pub shift: i64,
    pub jitter_ms: f64,
}
impl Default for Hit {
    fn default() -> Self {
        Self {
            velocity: 1.,
            key: None,
            reversed: false,
            shift: 0,
            jitter_ms: 0.,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub hit: Option<Hit>,
    pub advance: Time,
}
impl Step {
    pub fn rest(advance: Time) -> Self {
        Self { hit: None, advance }
    }
    pub fn hit(advance: Time) -> Self {
        Self {
            hit: Some(Hit::default()),
            advance,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct StepContext {
    pub index: u64,
}

/// 次のマスと長さを返す。休符は Some、演奏終了は None。
pub trait Sequence: Send {
    fn next_step(&mut self, step: StepContext) -> Option<Step>;
    /// 番号から再読できる譜面だけがトラックの反復・再入場を許可する。
    fn length(&self) -> Option<u64> {
        None
    }
    fn keys(&self) -> u32 {
        0
    }
}
pub trait IntoSequence {
    fn into_sequence(self) -> Result<Box<dyn Sequence>>;
}
impl<S: Sequence + 'static> IntoSequence for S {
    fn into_sequence(self) -> Result<Box<dyn Sequence>> {
        Ok(Box::new(self))
    }
}
impl IntoSequence for &str {
    fn into_sequence(self) -> Result<Box<dyn Sequence>> {
        Grid::from_text(self)?.into_sequence()
    }
}
impl<const N: usize> IntoSequence for [bool; N] {
    fn into_sequence(self) -> Result<Box<dyn Sequence>> {
        Grid::at(
            N,
            self.into_iter()
                .enumerate()
                .filter_map(|(i, x)| x.then_some(i)),
        )?
        .into_sequence()
    }
}
struct Generated<F>(F);
impl<F: FnMut(StepContext) -> Option<Step> + Send> Sequence for Generated<F> {
    fn next_step(&mut self, ctx: StepContext) -> Option<Step> {
        (self.0)(ctx)
    }
}
pub fn generate<F: FnMut(StepContext) -> Option<Step> + Send>(f: F) -> impl Sequence {
    Generated(f)
}
pub trait SequenceExt: Sequence + Sized {
    fn map_hits(self, f: impl FnMut(Hit) -> Hit + Send) -> impl Sequence {
        MapHits(self, f)
    }
}
impl<T: Sequence> SequenceExt for T {}
struct MapHits<S, F>(S, F);
impl<S: Sequence, F: FnMut(Hit) -> Hit + Send> Sequence for MapHits<S, F> {
    fn next_step(&mut self, ctx: StepContext) -> Option<Step> {
        let mut s = self.0.next_step(ctx)?;
        s.hit = s.hit.map(&mut self.1);
        Some(s)
    }
    fn length(&self) -> Option<u64> {
        self.0.length()
    }
    fn keys(&self) -> u32 {
        self.0.keys()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoopMode {
    Forward,
    PingPong,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Loop {
    Forever,
    Times(u64),
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct LoopPlan {
    pub period: u64,
    pub limit: Option<u64>,
    mode: LoopMode,
}
impl LoopPlan {
    pub fn new(len: u64, count: Loop, mode: LoopMode) -> Result<Self> {
        if len == 0 || count == Loop::Times(0) {
            return Err(Error::Invalid("empty loop"));
        }
        let period = if mode == LoopMode::PingPong && len > 1 {
            (len - 1).checked_mul(2).ok_or(Error::TooManySteps)?
        } else {
            len
        };
        let limit = match count {
            Loop::Forever => None,
            Loop::Times(n) => Some(period.checked_mul(n).ok_or(Error::TooManySteps)?),
        };
        Ok(Self {
            period,
            limit,
            mode,
        })
    }
    pub fn position(self, index: u64) -> Option<u64> {
        if self.limit.is_some_and(|end| index >= end) {
            return None;
        }
        let p = index % self.period;
        Some(if self.mode == LoopMode::PingPong {
            p.min(self.period - p)
        } else {
            p
        })
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Cue {
    Play(char),
    Reverse(char),
    Rest,
}
impl TryFrom<&str> for Cue {
    type Error = ();
    fn try_from(s: &str) -> std::result::Result<Self, ()> {
        match s.as_bytes() {
            b"." => Ok(Self::Rest),
            [c @ b'A'..=b'Z'] => Ok(Self::Play(*c as char)),
            [b'~', c @ b'A'..=b'Z'] => Ok(Self::Reverse(*c as char)),
            _ => Err(()),
        }
    }
}
impl Cue {
    pub(crate) fn hit(self) -> Result<Option<Hit>> {
        let key = match self {
            Self::Rest => return Ok(None),
            Self::Play(k) | Self::Reverse(k) => k,
        };
        if !key.is_ascii_uppercase() {
            return Err(Error::UnknownKey(key));
        }
        Ok(Some(Hit {
            key: Some(key),
            reversed: matches!(self, Self::Reverse(_)),
            ..Hit::default()
        }))
    }
}
pub(crate) fn key_bit(k: char) -> u32 {
    if k.is_ascii_uppercase() {
        1 << (k as u8 - b'A')
    } else {
        0
    }
}

// 反復回数は展開しない。葉は元の番号を保持し、別の範囲の再分割に使う。
#[derive(Clone, Debug)]
struct Cell {
    step: Step,
    origin: Range<usize>,
    edited: bool,
}
#[derive(Clone, Debug)]
enum Score {
    Cells(Vec<Cell>),
    Repeat(Box<Grid>, LoopPlan),
    Pair(Box<Grid>, Box<Grid>),
    Reverse(Box<Grid>),
}
#[derive(Clone, Debug)]
pub struct Grid {
    score: Score,
    len: Option<u64>,
    cycling: bool,
    keys: u32,
    probability: f32,
    jitter: Time,
    strength: f32,
    seed: u64,
    velocity: f32,
}
pub type Pattern = Grid;
impl Grid {
    fn build(score: Score, len: Option<u64>, cycling: bool, keys: u32) -> Self {
        Self {
            score,
            len,
            cycling,
            keys,
            probability: 1.,
            jitter: ms(0),
            strength: 0.,
            seed: 1,
            velocity: 1.,
        }
    }
    /// 休符は None。位置ごとに発音の強さ、方向、補正量を指定できる。
    pub fn from_hits(hits: impl IntoIterator<Item = Option<Hit>>) -> Result<Self> {
        let hits = hits.into_iter().collect::<Vec<_>>();
        for h in hits.iter().flatten() {
            unit_value(h.velocity)?;
            if !h.jitter_ms.is_finite() || h.key.is_some_and(|k| !k.is_ascii_uppercase()) {
                return Err(Error::Invalid("invalid hit"));
            }
        }
        Self::hits(hits)
    }
    pub(crate) fn hits(hits: Vec<Option<Hit>>) -> Result<Self> {
        let n = hits.len();
        if n == 0 {
            return Err(Error::Invalid("empty grid"));
        }
        let cells = hits
            .into_iter()
            .enumerate()
            .map(|(i, hit)| Cell {
                step: Step {
                    hit,
                    advance: Time::Bars(1. / n as f64),
                },
                origin: i..i + 1,
                edited: false,
            })
            .collect();
        Self::cells(cells, true)
    }
    fn cells(cells: Vec<Cell>, cycling: bool) -> Result<Self> {
        if cells.is_empty() {
            return Err(Error::Invalid("empty grid"));
        }
        let n = cells.len() as u64;
        let keys = cells
            .iter()
            .filter_map(|c| c.step.hit?.key)
            .fold(0, |m, k| m | key_bit(k));
        Ok(Self::build(Score::Cells(cells), Some(n), cycling, keys))
    }
    pub fn at(n: usize, positions: impl IntoIterator<Item = usize>) -> Result<Self> {
        if n == 0 {
            return Err(Error::Invalid("empty grid"));
        }
        let mut slots = Vec::new();
        slots.try_reserve_exact(n).map_err(|_| Error::Capacity)?;
        slots.resize(n, None);
        for i in positions {
            let slot = slots.get_mut(i).ok_or(Error::InvalidStep(i))?;
            if slot.is_some() {
                return Err(Error::Invalid("duplicate step"));
            }
            *slot = Some(Hit::default());
        }
        Self::hits(slots)
    }
    pub fn parse(n: usize, text: &str) -> Result<Self> {
        let grid = Self::from_text(text)?;
        if grid.len != Some(n as u64) {
            return Err(Error::Invalid("grid length mismatch"));
        }
        Ok(grid)
    }
    pub fn from_text(text: &str) -> Result<Self> {
        let mut slots = Vec::new();
        for c in text.chars().filter(|x| !x.is_whitespace()) {
            slots.push(match c {
                '.' => None,
                'x' => Some(Hit::default()),
                'X' => Some(Hit {
                    velocity: 1.,
                    ..Hit::default()
                }),
                _ => return Err(Error::InvalidStep(slots.len())),
            });
        }
        Self::hits(slots)
    }
    pub fn repeat(self, times: u64) -> Result<Self> {
        self.looped(Loop::Times(times), LoopMode::Forward)
    }
    pub fn loop_forever(self) -> Result<Self> {
        self.looped(Loop::Forever, LoopMode::Forward)
    }
    pub fn looped(self, count: Loop, mode: LoopMode) -> Result<Self> {
        let plan = LoopPlan::new(self.finite()?, count, mode)?;
        let keys = self.keys;
        Ok(Self::build(
            Score::Repeat(Box::new(self), plan),
            plan.limit,
            false,
            keys,
        ))
    }
    fn finite(&self) -> Result<u64> {
        self.len.ok_or(Error::Invalid("infinite sequence"))
    }
    pub fn then(self, next: Self) -> Result<Self> {
        let n = self.finite()?;
        let len = next
            .len
            .map(|k| k.checked_add(n).ok_or(Error::TooManySteps))
            .transpose()?;
        let keys = self.keys | next.keys;
        Ok(Self::build(
            Score::Pair(Box::new(self), Box::new(next)),
            len,
            false,
            keys,
        ))
    }
    pub fn reverse(self) -> Result<Self> {
        let len = self.finite()?;
        let keys = self.keys;
        let cycling = self.cycling;
        Ok(Self::build(
            Score::Reverse(Box::new(self)),
            Some(len),
            cycling,
            keys,
        ))
    }
    fn plain(&self) -> Result<&[Cell]> {
        if let Score::Cells(c) = &self.score {
            Ok(c)
        } else {
            Err(Error::Invalid("edit before repeat or reverse"))
        }
    }
    pub fn slice_steps(mut self, range: Range<usize>) -> Result<Self> {
        let cells = self
            .plain()?
            .get(range)
            .filter(|s| !s.is_empty())
            .ok_or(Error::Invalid("bad slice"))?
            .to_vec();
        let clipped = Self::cells(cells, false)?;
        self.score = clipped.score;
        self.keys = clipped.keys;
        self.len = clipped.len;
        self.cycling = false;
        Ok(self)
    }
    /// 元の区間全体を子の 1 周で置き換える。別の区間の番号は変わらない。
    pub fn subdivide_range(mut self, range: Range<usize>, child: Self) -> Result<Self> {
        let child = child.plain_child()?;
        let Score::Cells(ref mut cells) = self.score else {
            return Err(Error::Invalid("edit before repeat"));
        };
        if range.is_empty() {
            return Err(Error::Invalid("empty range"));
        }
        let a = cells.partition_point(|s| s.origin.end <= range.start);
        let b = cells.partition_point(|s| s.origin.start < range.end);
        let src = cells
            .get(a..b)
            .filter(|s| !s.is_empty())
            .ok_or(Error::Invalid("bad range"))?;
        if src[0].origin.start != range.start
            || src[src.len() - 1].origin.end != range.end
            || src.iter().any(|s| s.edited)
        {
            return Err(Error::Invalid("overlapping or invalid range"));
        }
        let Time::Bars(unit) = src[0].step.advance else {
            return Err(Error::Invalid("not a grid"));
        };
        let advance = Time::Bars(unit * src.len() as f64 / child.len() as f64);
        cells.splice(
            a..b,
            child.iter().map(|s| Cell {
                step: Step { advance, ..s.step },
                origin: range.clone(),
                edited: true,
            }),
        );
        self.len = Some(cells.len() as u64);
        self.keys = cells
            .iter()
            .filter_map(|s| s.step.hit?.key)
            .fold(0, |m, k| m | key_bit(k));
        Ok(self)
    }
    fn plain_child(&self) -> Result<&[Cell]> {
        let c = self.plain()?;
        if c.iter()
            .any(|x| x.edited || !matches!(x.step.advance, Time::Bars(_)))
            || self.probability != 1.
            || self.jitter != ms(0) && self.jitter != Time::Frames(0)
            || self.strength != 0.
            || self.velocity != 1.
        {
            return Err(Error::Invalid("use a plain child grid"));
        }
        Ok(c)
    }
    pub fn subdivide(mut self, child: Self) -> Result<Self> {
        let ranges: Vec<_> = self
            .plain()?
            .iter()
            .filter(|s| s.step.hit.is_some())
            .map(|s| s.origin.clone())
            .collect();
        for r in ranges.into_iter().rev() {
            self = self.subdivide_range(r, child.clone())?;
        }
        Ok(self)
    }
    pub fn probability(mut self, p: f32) -> Result<Self> {
        unit_value(p)?;
        self.probability = p;
        Ok(self)
    }
    pub fn humanize(mut self, time: Time, strength: f32) -> Result<Self> {
        unit_value(strength)?;
        time.count(1000)?;
        self.jitter = time;
        self.strength = strength;
        Ok(self)
    }
    pub fn velocity(mut self, v: f32) -> Result<Self> {
        unit_value(v)?;
        self.velocity = v;
        Ok(self)
    }
    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }
    fn read(&self, i: u64, serial: u64) -> Option<Step> {
        let mut step = match &self.score {
            Score::Cells(c) => c.get(i as usize)?.step,
            Score::Repeat(inner, plan) => inner.read(plan.position(i)?, serial)?,
            Score::Pair(a, b) => {
                let len = a.len?;
                if i < len {
                    a.read(i, serial)?
                } else {
                    b.read(i - len, serial)?
                }
            }
            Score::Reverse(inner) => {
                inner.read(self.len?.checked_sub(i)?.checked_sub(1)?, serial)?
            }
        };
        if let Some(mut h) = step.hit {
            if self.probability < 1. && noise(self.seed, serial) >= self.probability {
                step.hit = None;
            } else {
                let dv = if self.strength == 0. {
                    0.
                } else {
                    (noise(self.seed ^ 1, serial) * 2. - 1.) * self.strength
                };
                h.velocity = (h.velocity * self.velocity + dv).clamp(0., 1.);
                let random = || noise(self.seed ^ 2, serial) as f64 * 2. - 1.;
                match self.jitter {
                    Time::Millis(n) if n > 0. => h.jitter_ms += random() * n,
                    Time::Frames(n) if n > 0 => {
                        h.shift = h.shift.saturating_add((random() * n as f64).round() as i64)
                    }
                    _ => {}
                }
                step.hit = Some(h);
            }
        }
        Some(step)
    }
}
impl Sequence for Grid {
    fn length(&self) -> Option<u64> {
        self.len
    }
    fn keys(&self) -> u32 {
        self.keys
    }
    fn next_step(&mut self, step: StepContext) -> Option<Step> {
        let i = if self.cycling {
            step.index % self.len?
        } else {
            step.index
        };
        self.read(i, step.index)
    }
}
pub(crate) fn unit_value(v: f32) -> Result<()> {
    if (0.0..=1.0).contains(&v) {
        Ok(())
    } else {
        Err(Error::Invalid("expected 0..=1"))
    }
}
pub(crate) fn noise(seed: u64, i: u64) -> f32 {
    let mut x = seed.wrapping_add(i.wrapping_add(1).wrapping_mul(0x9e3779b97f4a7c15));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 31;
    (x >> 40) as f32 / 16777216.
}
/// 絶対位置を指定する単発の譜面。同じ単位の時刻を昇順に並べる。
pub struct Timeline;
impl Timeline {
    pub fn at(times: impl IntoIterator<Item = Time>) -> Result<Grid> {
        let mut cells: Vec<Cell> = Vec::new();
        let mut prev = None;
        for t in times {
            let duration = match (prev, t) {
                (None, Time::Frames(0) | Time::Millis(0.)) => None,
                (None, Time::Frames(_)) => Some(t),
                (None, Time::Millis(n)) if n.is_finite() && n > 0. => Some(t),
                (Some(Time::Frames(a)), Time::Frames(b)) if b > a => Some(Time::Frames(b - a)),
                (Some(Time::Millis(a)), Time::Millis(b)) if b.is_finite() && b > a => {
                    Some(Time::Millis(b - a))
                }
                _ => return Err(Error::Invalid("expected increasing milliseconds or frames")),
            };
            if let Some(duration) = duration {
                if let Some(c) = cells.last_mut() {
                    c.step.advance = duration
                } else {
                    cells.push(Cell {
                        step: Step::rest(duration),
                        origin: 0..1,
                        edited: false,
                    })
                }
            }
            let i = cells.len();
            cells.push(Cell {
                step: Step::hit(Time::Frames(1)),
                origin: i..i + 1,
                edited: false,
            });
            prev = Some(t);
        }
        Grid::cells(cells, false)
    }
}
pub struct RandomInterval {
    min: Time,
    max: Time,
    seed: u64,
}
impl RandomInterval {
    pub fn between(min: Time, max: Time) -> Result<Self> {
        match (min, max) {
            (Time::Frames(a), Time::Frames(b)) if a > 0 && a <= b => {}
            (Time::Millis(a), Time::Millis(b)) if a > 0. && a <= b && b.is_finite() => {}
            _ => return Err(Error::Invalid("bad interval")),
        }
        Ok(Self { min, max, seed: 1 })
    }
    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }
}
impl Sequence for RandomInterval {
    fn next_step(&mut self, s: StepContext) -> Option<Step> {
        let fraction = noise(self.seed, s.index) as f64;
        Some(Step::hit(match (self.min, self.max) {
            (Time::Frames(a), Time::Frames(b)) => {
                Time::Frames(a + ((b - a) as f64 * fraction).round() as u64)
            }
            (Time::Millis(a), Time::Millis(b)) => Time::Millis(a + (b - a) * fraction),
            _ => return None,
        }))
    }
}
