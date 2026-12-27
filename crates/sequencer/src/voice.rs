use crate::*;
use crate::{
    control::{Knob, Link},
    transport::{Acc, Clock, Stamp},
};
use std::sync::atomic::Ordering;

pub(crate) fn compatible(src: &Layout, dest: &Layout) -> Result<()> {
    if src == dest
        || (*src == Layout::Stereo && *dest == Layout::Mono)
        || (*src == Layout::Mono && *dest == Layout::Stereo)
    {
        return Ok(());
    }
    if let (Some(a), Some(b)) = (src.roles(), dest.roles()) {
        if a.iter()
            .all(|x| b.contains(if *x == Channel::M { &Channel::C } else { x }))
        {
            return Ok(());
        }
    }
    Err(Error::Invalid("convert sample to track layout first"))
}
#[derive(Clone, Copy)]
pub(crate) struct Spec {
    pub reverse: bool,
    pub tail: Tail,
    pub attack: Time,
    pub release: Time,
    pub tag: u32,
    pub group: Option<ChokeGroup>,
    gain: f32,
    speed: f32,
    mods: [Option<(Value, bool)>; 4],
}
impl Spec {
    pub fn new(hit: Hit) -> Self {
        Self {
            reverse: hit.reversed,
            tail: Tail::Natural,
            attack: ms(0),
            release: ms(0),
            tag: 0,
            group: None,
            gain: hit.velocity,
            speed: 1.,
            mods: [None; 4],
        }
    }
}
pub struct TriggerContext<'a> {
    pub hit: Hit,
    pub(crate) frame: u64,
    pub(crate) track: TrackId,
    pub(crate) spec: Spec,
    pub(crate) signals: bool,
    pub(crate) end: Stamp,
    pub(crate) knobs: &'a [Knob],
    pub(crate) voices: &'a mut Vec<Voice>,
    pub(crate) link: &'a Link,
    pub(crate) clock: &'a Clock,
    pub(crate) layout: &'a Layout,
    pub(crate) dropped: &'a mut u64,
    pub(crate) error: Option<Error>,
}
impl TriggerContext<'_> {
    pub fn track(&self) -> TrackId {
        self.track
    }
    pub fn frame(&self) -> u64 {
        self.frame
    }
    pub fn value(&self, param: Param) -> f32 {
        self.knobs
            .get(param.0)
            .filter(|_| param.1 == self.link.song)
            .map_or(0., |k| k.value)
    }
    pub fn with_gain(&mut self, gain: f32, f: impl FnOnce(&mut Self)) {
        self.with_value(Value::Fixed(gain), false, f)
    }
    pub(crate) fn scoped(&mut self, f: impl FnOnce(&mut Self)) {
        let saved = (self.spec, self.hit, self.track, self.frame);
        f(self);
        (self.spec, self.hit, self.track, self.frame) = saved;
    }
    pub(crate) fn fail(&mut self, e: Error) {
        self.error.get_or_insert(e);
    }
    pub(crate) fn with_value(&mut self, v: Value, speed: bool, f: impl FnOnce(&mut Self)) {
        self.scoped(|c| {
            if matches!(v,Value::Live(p) if p.1!=c.link.song) {
                c.fail(Error::UnknownParam);
                return;
            }
            if let Value::Fixed(x) = v {
                let dst = if speed {
                    &mut c.spec.speed
                } else {
                    &mut c.spec.gain
                };
                *dst *= x;
                if !dst.is_finite() || *dst < 0. {
                    c.fail(Error::Invalid("invalid multiplier"));
                    return;
                }
            } else if let Some(slot) = c.spec.mods.iter_mut().find(|m| m.is_none()) {
                *slot = Some((v, speed))
            } else {
                c.fail(Error::Capacity);
                return;
            }
            f(c)
        })
    }
    pub fn emit(&self, name: &'static str) {
        if !self.signals {
            return;
        }
        self.link.notify(Notification {
            frame: self.frame,
            track: Some(self.track),
            name,
            kind: EventKind::Signal,
            tag: self.spec.tag,
        });
    }
    pub fn play(&mut self, sample: &Sample) {
        if self.error.is_some() {
            return;
        }
        if self.spec.tail != Tail::Natural && self.end.due(self.clock, 0) {
            return;
        }
        if let Err(e) = compatible(sample.layout(), self.layout) {
            self.fail(e);
            return;
        }
        if self.voices.len() == self.voices.capacity() {
            *self.dropped = self.dropped.saturating_add(1);
            return;
        }
        match Voice::start(self, sample) {
            Ok(v) => {
                if let Some(g) = self.spec.group {
                    for prev in &mut *self.voices {
                        if prev.spec.group.is_some_and(|p| p.id == g.id) && prev.choke.is_none() {
                            prev.choke =
                                Some((self.frame, g.release.count(self.clock.rate).unwrap_or(0)));
                        }
                    }
                }
                self.link.active[self.track.index()].fetch_add(1, Ordering::Release);
                self.link.notify(v.event(self.frame, EventKind::Start));
                self.voices.push(v);
            }
            Err(e) => self.fail(e),
        }
    }
}
pub(crate) struct Voice {
    pub id: TrackId,
    sample: Sample,
    cursor: Acc,
    base: f64,
    age: u64,
    end: Stamp,
    spec: Spec,
    attack: u64,
    release: u64,
    tail_len: u64,
    ease: Ease,
    choke: Option<(u64, u64)>,
}
pub(crate) fn envelope(left: u64, fade: u64, ease: Ease) -> f32 {
    if left == 0 {
        return 0.;
    }
    if fade == 0 || left > fade {
        return 1.;
    }
    if fade == 1 {
        return 0.;
    }
    1. - ease.apply((fade - left) as f32 / (fade - 1) as f32)
}
pub(crate) fn source_index(i: usize, n: usize, reverse: bool) -> Option<usize> {
    if i >= n {
        None
    } else if reverse {
        Some(n - 1 - i)
    } else {
        Some(i)
    }
}
impl Voice {
    pub(crate) fn choked(&self, frame: u64) -> bool {
        self.choke
            .is_some_and(|(at, fade)| frame.saturating_sub(at) >= fade)
    }
    pub fn tag(&self) -> u32 {
        self.spec.tag
    }
    fn start(c: &TriggerContext<'_>, s: &Sample) -> Result<Self> {
        let rate = c.clock.rate;
        let (tail_len, ease) = match c.spec.tail {
            Tail::Fade(t, e) => (t.count(rate)?, e),
            _ => (0, Ease::Linear),
        };
        Ok(Self {
            id: c.track,
            sample: s.clone(),
            cursor: Acc::default(),
            base: s.sample_rate() as f64 / rate as f64,
            age: 0,
            end: c.end,
            spec: c.spec,
            attack: c.spec.attack.count(rate)?,
            release: c.spec.release.count(rate)?,
            tail_len,
            ease,
            choke: None,
        })
    }
    fn event(&self, frame: u64, kind: EventKind) -> Notification {
        Notification {
            track: Some(self.id),
            frame,
            kind,
            tag: self.spec.tag,
            name: if kind == EventKind::Start {
                "start"
            } else {
                "end"
            },
        }
    }
    pub fn finish(&self, link: &Link, frame: u64) {
        link.active[self.id.index()].fetch_sub(1, Ordering::Release);
        link.notify(self.event(frame, EventKind::End))
    }
    /// true は次フレームでも継続。境界は発音後もテンポに追従する。
    pub fn mix(
        &mut self,
        out: &mut [f32],
        layout: &Layout,
        clock: &Clock,
        frame: u64,
        knobs: &[Knob],
    ) -> Result<bool> {
        let mut gain = self.spec.gain;
        let mut speed = self.spec.speed * knobs[self.id.speed().0].value;
        for &(v, as_speed) in self.spec.mods.iter().flatten() {
            let x = v.read(knobs, self.age, clock.rate);
            if as_speed {
                speed *= x
            } else {
                gain *= x
            }
        }
        if !gain.is_finite() || gain < 0. || !speed.is_finite() || speed <= 0. {
            return Err(Error::Invalid("invalid voice parameters"));
        }
        let stride = self.base * speed as f64;
        let n = self.sample.frames();
        let mut left = ((n as f64 - self.cursor.value) / stride - 1e-9).ceil() as u64;
        if left == 0 {
            return Ok(false);
        }
        if self.release > 0 {
            gain *= envelope(
                left,
                self.release.min(left.saturating_add(self.age)),
                Ease::Linear,
            );
        }
        if self.spec.tail != Tail::Natural {
            let limit = self.end.offset(clock).round() as u64;
            if limit < left {
                left = limit;
                gain *= envelope(
                    left,
                    self.tail_len.min(left.saturating_add(self.age)),
                    self.ease,
                );
            }
        }
        if let Some((at, fade)) = self.choke {
            let rest = fade.saturating_sub(frame.saturating_sub(at));
            gain *= envelope(rest, fade, Ease::Linear);
            left = left.min(rest);
        }
        if left == 0 {
            return Ok(false);
        }
        if self.age < self.attack {
            gain *= self.age as f32 / self.attack as f32
        }
        let pcm = self.sample.pcm();
        let src = self.sample.layout();
        let width = src.channels();
        let pos = self.cursor.value;
        let i = pos as usize;
        let a = source_index(i, n, self.spec.reverse).ok_or(Error::BufferLength)? * width;
        let b = source_index((i + 1).min(n - 1), n, self.spec.reverse)
            .ok_or(Error::BufferLength)?
            * width;
        let frac = pos.fract();
        let read = |ch| {
            ((pcm[a + ch] as f64 * (1. - frac) + pcm[b + ch] as f64 * frac) * gain as f64) as f32
        };
        if src == layout {
            for (ch, x) in out.iter_mut().enumerate() {
                *x += read(ch)
            }
        } else if *src == Layout::Stereo && *layout == Layout::Mono {
            out[0] += read(0) * 0.5 + read(1) * 0.5;
        } else if *src == Layout::Mono && *layout == Layout::Stereo {
            let x = read(0);
            out[0] += x;
            out[1] += x;
        } else if let (Some(src), Some(dst)) = (src.roles(), layout.roles()) {
            for (ch, role) in src.iter().enumerate() {
                let role = if *role == Channel::M {
                    &Channel::C
                } else {
                    role
                };
                if let Some(j) = dst.iter().position(|r| r == role) {
                    out[j] += read(ch)
                }
            }
        }
        self.age += 1;
        self.cursor.add(stride);
        Ok(left > 1 && self.cursor.value < n as f64)
    }
}
