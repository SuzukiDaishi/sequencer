use crate::control::Knob;
use crate::sequence::{key_bit, noise};
use crate::voice::TriggerContext;
use crate::*;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tail {
    #[default]
    Natural,
    Cut,
    Fade(Time, Ease),
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Ease {
    #[default]
    Linear,
    SmoothStep,
    EaseIn,
    EaseOut,
}
impl Ease {
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0., 1.);
        match self {
            Self::Linear => t,
            Self::SmoothStep => t * t * (3. - 2. * t),
            Self::EaseIn => t * t,
            Self::EaseOut => 1. - (1. - t) * (1. - t),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    from: f32,
    to: f32,
    duration: Time,
}
impl Ramp {
    pub fn linear(from: f32, to: f32, duration: Time) -> Self {
        Self { from, to, duration }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Value {
    Fixed(f32),
    Live(Param),
    Envelope(Ramp),
}
impl From<f32> for Value {
    fn from(x: f32) -> Self {
        Self::Fixed(x)
    }
}
impl From<Param> for Value {
    fn from(x: Param) -> Self {
        Self::Live(x)
    }
}
impl From<Ramp> for Value {
    fn from(x: Ramp) -> Self {
        Self::Envelope(x)
    }
}
impl Value {
    fn valid(self, positive: bool) -> Result<Self> {
        let ok = |v: f32| v.is_finite() && if positive { v > 0. } else { v >= 0. };
        match self {
            Self::Live(_) => Ok(self),
            Self::Fixed(v) if ok(v) => Ok(self),
            Self::Envelope(r) if ok(r.from) && ok(r.to) => {
                r.duration.count(1000)?;
                Ok(self)
            }
            _ => Err(Error::Invalid("bad tone parameter")),
        }
    }
    pub(crate) fn read(self, knobs: &[Knob], elapsed: u64, rate: u32) -> f32 {
        match self {
            Self::Fixed(v) => v,
            Self::Live(p) => knobs.get(p.0).map_or(f32::NAN, |k| k.value),
            Self::Envelope(r) => {
                let n = r.duration.count(rate).unwrap_or(0);
                if elapsed >= n {
                    r.to
                } else {
                    r.from + (r.to - r.from) * (elapsed as f32 / n as f32)
                }
            }
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct ChokeGroup {
    pub(crate) id: u64,
    pub(crate) release: Time,
}
impl Default for ChokeGroup {
    fn default() -> Self {
        Self::new()
    }
}
impl ChokeGroup {
    pub fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(1);
        Self {
            id: ID.fetch_add(1, Ordering::Relaxed),
            release: ms(4),
        }
    }
    pub fn release(mut self, t: Time) -> Self {
        self.release = t;
        self
    }
}
pub trait Tone: Send {
    fn trigger(&mut self, ctx: &mut TriggerContext<'_>);
    /// 初期化時に判明する不整合を発音前に返す。独自 Tone では省略できる。
    fn validate(&self, _keys: u32, _layout: &Layout) -> Result<()> {
        Ok(())
    }
}
impl Tone for Sample {
    fn trigger(&mut self, ctx: &mut TriggerContext<'_>) {
        ctx.play(self)
    }
    fn validate(&self, _: u32, out: &Layout) -> Result<()> {
        crate::voice::compatible(self.layout(), out)
    }
}
impl<T: Tone + ?Sized> Tone for Box<T> {
    fn trigger(&mut self, ctx: &mut TriggerContext<'_>) {
        (**self).trigger(ctx)
    }
    fn validate(&self, k: u32, l: &Layout) -> Result<()> {
        (**self).validate(k, l)
    }
}
pub struct Event(&'static str);
impl Event {
    pub fn new(label: &'static str) -> Self {
        Self(label)
    }
}
impl Tone for Event {
    fn trigger(&mut self, ctx: &mut TriggerContext<'_>) {
        ctx.emit(self.0)
    }
}
struct ToneFn<F>(F);
pub fn tone_fn(f: impl FnMut(&mut TriggerContext<'_>) + Send) -> impl Tone {
    ToneFn(f)
}
impl<F: FnMut(&mut TriggerContext<'_>) + Send> Tone for ToneFn<F> {
    fn trigger(&mut self, c: &mut TriggerContext<'_>) {
        (self.0)(c)
    }
}
struct Layer<A, B>(A, B);
impl<A: Tone, B: Tone> Tone for Layer<A, B> {
    fn trigger(&mut self, c: &mut TriggerContext<'_>) {
        c.scoped(|x| self.0.trigger(x));
        c.scoped(|x| self.1.trigger(x))
    }
    fn validate(&self, k: u32, l: &Layout) -> Result<()> {
        self.0.validate(k, l)?;
        self.1.validate(k, l)
    }
}
struct Wrapped<T, F>(T, F);
impl<T: Tone, F: FnMut(&mut T, &mut TriggerContext<'_>) + Send> Tone for Wrapped<T, F> {
    fn trigger(&mut self, c: &mut TriggerContext<'_>) {
        c.scoped(|x| (self.1)(&mut self.0, x))
    }
    fn validate(&self, k: u32, l: &Layout) -> Result<()> {
        self.0.validate(k, l)
    }
}
pub trait ToneExt: Tone + Sized {
    fn boxed(self) -> Box<dyn Tone>
    where
        Self: 'static,
    {
        Box::new(self)
    }
    fn wrap(self, f: impl FnMut(&mut Self, &mut TriggerContext<'_>) + Send) -> impl Tone {
        Wrapped(self, f)
    }
    fn layer(self, other: impl Tone) -> impl Tone {
        Layer(self, other)
    }
    fn reverse(self) -> impl Tone {
        self.wrap(|base, ctx| {
            ctx.spec.reverse ^= true;
            base.trigger(ctx)
        })
    }
    fn tail(self, end: Tail) -> impl Tone {
        self.wrap(move |base, ctx| {
            ctx.spec.tail = end;
            base.trigger(ctx)
        })
    }
    fn fade_in(self, t: Time) -> impl Tone {
        self.wrap(move |base, ctx| {
            ctx.spec.attack = t;
            base.trigger(ctx)
        })
    }
    fn fade_out(self, t: Time) -> impl Tone {
        self.wrap(move |base, ctx| {
            ctx.spec.release = t;
            base.trigger(ctx)
        })
    }
    fn choke(self, g: &ChokeGroup) -> impl Tone + use<Self> {
        let group = *g;
        self.wrap(move |base, ctx| {
            ctx.spec.group = Some(group);
            base.trigger(ctx)
        })
    }
    fn tag(self, id: u32) -> impl Tone {
        self.wrap(move |base, ctx| {
            ctx.spec.tag = id;
            base.trigger(ctx)
        })
    }
    fn gain(self, value: impl Into<Value>) -> Result<impl Tone> {
        let v = value.into().valid(false)?;
        Ok(self.wrap(move |base, ctx| ctx.with_value(v, false, |child| base.trigger(child))))
    }
    fn speed(self, value: impl Into<Value>) -> Result<impl Tone> {
        let v = value.into().valid(true)?;
        Ok(self.wrap(move |base, ctx| ctx.with_value(v, true, |child| base.trigger(child))))
    }
    /// 再生速度を利用した移調。素材の再生時間も変わる。
    fn transpose(self, semitones: f32) -> Result<impl Tone> {
        self.speed(2_f32.powf(semitones / 12.))
    }
}
impl<T: Tone> ToneExt for T {}
pub struct Kit<T>(Vec<(char, T)>);
impl<T: Tone> Kit<T> {
    pub fn new(items: impl IntoIterator<Item = (char, T)>) -> Result<Self> {
        let mut entries = Vec::new();
        for (k, v) in items {
            if key_bit(k) == 0 || entries.iter().any(|(x, _)| *x == k) {
                return Err(Error::UnknownKey(k));
            }
            entries.push((k, v))
        }
        if entries.is_empty() {
            return Err(Error::Invalid("empty kit"));
        }
        Ok(Self(entries))
    }
    pub fn pattern(&self, s: &str) -> Result<Pattern> {
        self.steps(s.split_whitespace())
    }
    pub fn steps<C: TryInto<Cue>>(&self, cues: impl IntoIterator<Item = C>) -> Result<Pattern> {
        let mut hits = Vec::new();
        for c in cues {
            let h = c
                .try_into()
                .map_err(|_| Error::InvalidStep(hits.len()))?
                .hit()?;
            if let Some(k) = h.and_then(|v| v.key) {
                if !self.0.iter().any(|(x, _)| *x == k) {
                    return Err(Error::UnknownKey(k));
                }
            }
            hits.push(h);
        }
        Grid::hits(hits)
    }
}
impl<T: Tone> Tone for Kit<T> {
    fn trigger(&mut self, c: &mut TriggerContext<'_>) {
        if let Some((_, v)) = self.0.iter_mut().find(|(k, _)| Some(*k) == c.hit.key) {
            v.trigger(c)
        } else {
            c.fail(Error::Invalid("missing key"))
        }
    }
    fn validate(&self, mut k: u32, l: &Layout) -> Result<()> {
        for (key, t) in &self.0 {
            if k & key_bit(*key) != 0 {
                t.validate(0, l)?
            }
            k &= !key_bit(*key)
        }
        if k == 0 {
            Ok(())
        } else {
            Err(Error::UnknownKey((b'A' + k.trailing_zeros() as u8) as char))
        }
    }
}
pub struct Cycle<T> {
    tones: Vec<T>,
    index: usize,
}
impl<T: Tone> Cycle<T> {
    pub fn new(tones: impl IntoIterator<Item = T>) -> Result<Self> {
        let tones = tones.into_iter().collect::<Vec<_>>();
        if tones.is_empty() {
            return Err(Error::Invalid("empty tones"));
        }
        Ok(Self { tones, index: 0 })
    }
}
impl<T: Tone> Tone for Cycle<T> {
    fn trigger(&mut self, c: &mut TriggerContext<'_>) {
        self.tones[self.index].trigger(c);
        self.index = (self.index + 1) % self.tones.len()
    }
    fn validate(&self, k: u32, l: &Layout) -> Result<()> {
        self.tones.iter().try_for_each(|t| t.validate(k, l))
    }
}
pub struct RandomTone<T> {
    pool: Cycle<T>,
    seed: u64,
    count: u64,
}
impl<T: Tone> RandomTone<T> {
    pub fn new(tones: impl IntoIterator<Item = T>) -> Result<Self> {
        Ok(Self {
            pool: Cycle::new(tones)?,
            seed: 0,
            count: 0,
        })
    }
    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }
}
impl<T: Tone> Tone for RandomTone<T> {
    fn trigger(&mut self, c: &mut TriggerContext<'_>) {
        let i = (noise(self.seed, self.count) as f64 * self.pool.tones.len() as f64) as usize;
        self.count = self.count.wrapping_add(1);
        self.pool.tones[i].trigger(c)
    }
    fn validate(&self, k: u32, l: &Layout) -> Result<()> {
        self.pool.validate(k, l)
    }
}
pub struct Switch<S, T> {
    state: State<S>,
    base: T,
    choices: Vec<(S, T)>,
}
impl<S: Copy + Eq, T: Tone> Switch<S, T> {
    pub fn new(state: State<S>, base: T) -> Self {
        Self {
            state,
            base,
            choices: vec![],
        }
    }
    pub fn when(mut self, s: S, t: T) -> Self {
        self.choices.push((s, t));
        self
    }
}
impl<S: Copy + Eq + Send + Sync, T: Tone> Tone for Switch<S, T> {
    fn trigger(&mut self, c: &mut TriggerContext<'_>) {
        for _ in 0..crate::control::QUEUE {
            let Some(v) = self.state.pop_due(c.frame) else {
                break;
            };
            self.state.current = v
        }
        if let Some((_, t)) = self
            .choices
            .iter_mut()
            .find(|(s, _)| *s == self.state.current)
        {
            t.trigger(c)
        } else {
            self.base.trigger(c)
        }
    }
    fn validate(&self, k: u32, l: &Layout) -> Result<()> {
        self.base.validate(k, l)?;
        self.choices.iter().try_for_each(|(_, t)| t.validate(k, l))
    }
}
