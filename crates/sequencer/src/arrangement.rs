use crate::transport::Clock;
use crate::*;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section(pub(crate) usize, pub(crate) u64);
impl Section {
    pub fn mix(self) -> Mix {
        Mix {
            section: self,
            levels: Vec::new(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Mix {
    pub(crate) section: Section,
    pub(crate) levels: Vec<(TrackId, f32)>,
}
impl Mix {
    pub fn gain(mut self, id: TrackId, v: f32) -> Self {
        self.levels.push((id, v));
        self
    }
    pub(crate) fn level(&self, id: TrackId) -> f32 {
        self.levels
            .iter()
            .rev()
            .find(|(x, _)| *x == id)
            .map_or(1., |x| x.1)
    }
}
#[derive(Clone, Copy)]
pub(crate) struct Transition {
    pub apply: Apply,
    pub fade: Time,
    pub ease: Ease,
}
pub struct Arrangement<T> {
    pub(crate) scenes: Vec<(T, Mix)>,
    vertical: Transition,
    horizontal: Transition,
}
impl<T> Arrangement<T> {
    pub fn new(scenes: impl IntoIterator<Item = (T, Mix)>) -> Self {
        let vertical = Transition {
            apply: Apply::NextBeat,
            fade: ms(250),
            ease: Ease::SmoothStep,
        };
        Self {
            scenes: scenes.into_iter().collect(),
            vertical,
            horizontal: Transition {
                apply: Apply::NextBar,
                ..vertical
            },
        }
    }
    pub fn vertical(mut self, apply: Apply, fade: Time, ease: Ease) -> Self {
        self.vertical = Transition { apply, fade, ease };
        self
    }
    pub fn horizontal(mut self, apply: Apply, fade: Time, ease: Ease) -> Self {
        self.horizontal = Transition { apply, fade, ease };
        self
    }
}
pub struct MusicStatus<T> {
    values: Vec<T>,
    active: Arc<AtomicUsize>,
}
impl<T: Copy> MusicStatus<T> {
    pub fn current(&self) -> T {
        self.values[self.active.load(Ordering::Acquire)]
    }
}
#[derive(Default)]
pub(crate) struct Reservation {
    pub current: usize,
    pub pending: Option<(usize, f64)>,
}
impl Reservation {
    pub fn request(&mut self, scene: usize, beat: f64) {
        if scene == self.current {
            self.pending = None
        } else if self.pending.map(|p| p.0) != Some(scene) {
            self.pending = Some((scene, beat))
        }
    }
    pub fn commit(&mut self, ready: bool) -> Option<usize> {
        if !ready {
            return None;
        }
        self.current = self.pending.take()?.0;
        Some(self.current)
    }
}
/// 加算で巻き戻らず、即時なら同じフレームに終了する。
pub(crate) fn fade_end(frame: u64, length: u64) -> u64 {
    frame.saturating_add(length)
}
pub(crate) struct Music {
    pub mixes: Vec<Mix>,
    reserve: Reservation,
    active: Arc<AtomicUsize>,
    receive: Box<dyn FnMut(u64) -> Option<Option<usize>> + Send>,
    vertical: Transition,
    horizontal: Transition,
    busy_until: u64,
}
impl Music {
    pub fn new<T: Eq + Copy + Send + 'static>(
        mut state: State<T>,
        plan: Arrangement<T>,
        rate: u32,
    ) -> Result<(Self, MusicStatus<T>)> {
        plan.vertical.apply.check()?;
        plan.horizontal.apply.check()?;
        plan.vertical.fade.count(rate)?;
        plan.horizontal.fade.count(rate)?;
        let (values, mixes): (Vec<_>, Vec<_>) = plan.scenes.into_iter().unzip();
        if values
            .iter()
            .enumerate()
            .any(|(i, v)| values[..i].contains(v))
        {
            return Err(Error::Invalid("duplicate scene"));
        }
        let current = values
            .iter()
            .position(|v| *v == state.current)
            .ok_or(Error::Invalid("missing scene"))?;
        let active = Arc::new(AtomicUsize::new(current));
        let status = MusicStatus {
            values: values.clone(),
            active: active.clone(),
        };
        let receive = Box::new(move |frame| {
            state
                .pop_due(frame)
                .map(|v| values.iter().position(|&x| x == v))
        });
        Ok((
            Self {
                mixes,
                reserve: Reservation {
                    current,
                    pending: None,
                },
                active,
                receive,
                vertical: plan.vertical,
                horizontal: plan.horizontal,
                busy_until: 0,
            },
            status,
        ))
    }
    pub fn current(&self) -> &Mix {
        &self.mixes[self.reserve.current]
    }
    fn rule(&self, i: usize) -> Transition {
        if self.mixes[i].section == self.current().section {
            self.vertical
        } else {
            self.horizontal
        }
    }
    pub fn update(&mut self, c: &Clock) -> Option<(usize, u64, Ease)> {
        for _ in 0..crate::control::QUEUE {
            let Some(v) = (self.receive)(c.frame) else {
                break;
            };
            if let Some(i) = v {
                self.reserve.request(i, c.quantize(self.rule(i).apply))
            }
        }
        let (i, at) = self.reserve.pending?;
        let rule = self.rule(i);
        if c.frame < self.busy_until {
            if c.reached(at) {
                self.reserve.pending = Some((i, f64::INFINITY))
            }
            return None;
        }
        let target = if at.is_infinite() {
            let next = c.quantize(rule.apply);
            self.reserve.pending = Some((i, next));
            next
        } else {
            at
        };
        let switching_section = self.mixes[i].section != self.current().section;
        let next = self.reserve.commit(c.reached(target))?;
        let frames = rule.fade.count(c.rate).ok()?;
        // 縦遷移中の変更は現在の倍率から再開する。横遷移の間だけ第 3 セクションを待たせる。
        if switching_section {
            self.busy_until = fade_end(c.frame, frames);
        }
        self.active.store(next, Ordering::Release);
        Some((next, frames, rule.ease))
    }
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fader {
    from: f32,
    to: f32,
    at: u64,
    duration: u64,
    ease: Ease,
}
impl Fader {
    pub fn constant(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            at: 0,
            duration: 0,
            ease: Ease::SmoothStep,
        }
    }
    pub fn set(&mut self, frame: u64, duration: u64, ease: Ease, to: f32) {
        *self = Self {
            from: self.gain(frame),
            to,
            at: frame,
            duration,
            ease,
        }
    }
    pub fn gain(&self, frame: u64) -> f32 {
        let n = frame.saturating_sub(self.at);
        if n >= self.duration {
            self.to
        } else {
            self.from + (self.to - self.from) * self.ease.apply(n as f32 / self.duration as f32)
        }
    }
}
