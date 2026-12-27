use crate::transport::bpm;
use crate::*;
use crossbeam_queue::ArrayQueue;
use std::{
    ops::RangeInclusive,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc,
    },
};

pub(crate) const QUEUE: usize = 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Param(pub(crate) usize, pub(crate) u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TrackId {
    pub(crate) index: usize,
    pub(crate) gain: Param,
    pub(crate) speed: Param,
}
impl TrackId {
    pub fn gain(self) -> Param {
        self.gain
    }
    pub fn speed(self) -> Param {
        self.speed
    }
    pub fn index(self) -> usize {
        self.index
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Smooth {
    Step,
    Linear(Time),
    Exp(Time),
}
impl Smooth {
    pub fn linear(t: Time) -> Self {
        Self::Linear(t)
    }
    pub fn exp(t: Time) -> Self {
        Self::Exp(t)
    }
    pub(crate) fn length(self, rate: u32) -> Result<u64> {
        match self {
            Self::Step => Ok(0),
            Self::Linear(t) | Self::Exp(t) => t.count(rate),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Change {
    pub offset: u64,
    pub param: Param,
    pub value: f32,
    pub smooth: Smooth,
}
impl Change {
    pub fn at(offset: u64, param: Param, value: f32, smooth: Smooth) -> Self {
        Self {
            offset,
            param,
            value,
            smooth,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Curve {
    pub(crate) points: Vec<(f64, f32)>,
}
impl Curve {
    pub fn linear(points: impl IntoIterator<Item = (Time, f32)>) -> Result<Self> {
        let mut out = Vec::new();
        for (t, v) in points {
            let Time::Beats(b) = t else {
                return Err(Error::Invalid("curve uses beats"));
            };
            if !v.is_finite()
                || !b.is_finite()
                || b < 0.
                || out.last().is_some_and(|&(p, _)| p >= b)
            {
                return Err(Error::Invalid("bad curve"));
            }
            out.push((b, v));
        }
        if out.is_empty() {
            return Err(Error::Invalid("empty curve"));
        }
        Ok(Self { points: out })
    }
    pub(crate) fn at(&self, b: f64) -> f32 {
        let n = self.points.partition_point(|&(x, _)| x <= b);
        if n == 0 {
            return self.points[0].1;
        }
        let (x, v) = self.points[n - 1];
        if let Some(&(y, w)) = self.points.get(n) {
            v + (w - v) * ((b - x) / (y - x)) as f32
        } else {
            v
        }
    }
}
pub(crate) struct Knob {
    pub value: f32,
    pub bounds: RangeInclusive<f32>,
    pub curve: Option<Curve>,
    pub owner: Option<usize>,
    pub manual: bool,
    start: f32,
    target: f32,
    at: u64,
    len: u64,
    exp: bool,
}
impl Knob {
    pub fn new(v: f32, bounds: RangeInclusive<f32>, owner: Option<usize>) -> Result<Self> {
        if !v.is_finite()
            || !bounds.contains(&v)
            || !bounds.start().is_finite()
            || !bounds.end().is_finite()
        {
            return Err(Error::Invalid("invalid parameter"));
        }
        Ok(Self {
            value: v,
            start: v,
            target: v,
            bounds,
            curve: None,
            owner,
            manual: false,
            at: 0,
            len: 0,
            exp: false,
        })
    }
    pub fn change(&mut self, v: f32, smooth: Smooth, frame: u64, rate: u32) -> Result<()> {
        if !v.is_finite() || !self.bounds.contains(&v) {
            return Err(Error::Invalid("parameter out of bounds"));
        }
        self.len = smooth.length(rate)?;
        self.manual = true;
        self.start = self.value;
        self.target = v;
        self.at = frame;
        self.exp = matches!(smooth, Smooth::Exp(_));
        if self.len == 0 {
            self.value = v
        }
        Ok(())
    }
    pub fn update(&mut self, frame: u64, beat: f64) {
        if !self.manual {
            if let Some(curve) = &self.curve {
                self.value = curve.at(beat);
            }
        } else if self.len != 0 {
            let x = frame.saturating_sub(self.at) as f64 / self.len as f64;
            let t = if self.exp { 1. - (-x).exp() } else { x.min(1.) };
            self.value = ((1. - t) * self.start as f64 + t * self.target as f64) as f32;
            if t == 1. {
                self.len = 0
            }
        }
    }
}
#[derive(Clone, Copy)]
pub(crate) enum Command {
    Start,
    Set(Change),
    Follow(Param),
    Tempo(Tempo, Option<TrackId>, Apply, Time),
    Fire(TrackId, Hit),
}
#[derive(Clone, Copy)]
pub(crate) struct Message {
    pub at: u64,
    pub cmd: Command,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Start,
    End,
    Signal,
    Transition,
}
#[derive(Clone, Copy, Debug)]
pub struct Notification {
    pub track: Option<TrackId>,
    pub kind: EventKind,
    pub frame: u64,
    pub name: &'static str,
    pub tag: u32,
}
impl Notification {
    pub fn name(&self) -> &'static str {
        self.name
    }
    pub fn frame(&self) -> u64 {
        self.frame
    }
}
pub(crate) struct Link {
    pub song: u64,
    pub commands: ArrayQueue<Message>,
    pub events: ArrayQueue<Notification>,
    pub stop: AtomicBool,
    pub dropped: AtomicU64,
    pub active: Vec<AtomicUsize>,
    pub position: AtomicU64,
    pub bounds: Vec<RangeInclusive<f32>>,
    pub rate: u32,
    pub room: AtomicUsize,
}
impl Link {
    pub fn notify(&self, e: Notification) {
        if self.events.push(e).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
    pub fn check(&self, c: Change) -> Result<()> {
        if c.param.1 != self.song {
            return Err(Error::UnknownParam);
        }
        if !self
            .bounds
            .get(c.param.0)
            .ok_or(Error::UnknownParam)?
            .contains(&c.value)
        {
            return Err(Error::Invalid("parameter out of bounds"));
        }
        c.smooth.length(self.rate)?;
        Ok(())
    }
}
/// ホスト側から操作する非ブロッキングの送信口。
pub struct Control(pub(crate) Arc<Link>);
impl Control {
    fn send(&self, at: u64, cmd: Command) -> Result<()> {
        self.0
            .room
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |v| v.checked_sub(1))
            .map_err(|_| Error::QueueFull)?;
        if self.0.commands.push(Message { at, cmd }).is_err() {
            self.0.room.fetch_add(1, Ordering::Release);
            return Err(Error::QueueFull);
        }
        Ok(())
    }
    pub fn start(&self) -> Result<()> {
        self.send(0, Command::Start)
    }
    pub fn stop(&self) {
        self.0.stop.store(true, Ordering::Release)
    }
    pub fn set(&self, p: Param, v: f32, s: Smooth) -> Result<()> {
        self.set_at(0, p, v, s)
    }
    pub fn set_at(&self, at: u64, p: Param, v: f32, s: Smooth) -> Result<()> {
        let change = Change::at(at, p, v, s);
        self.0.check(change)?;
        self.send(at, Command::Set(change))
    }
    pub fn follow(&self, p: Param) -> Result<()> {
        if p.1 != self.0.song || p.0 >= self.0.bounds.len() {
            return Err(Error::UnknownParam);
        }
        self.send(0, Command::Follow(p))
    }
    pub fn set_tempo(&self, b: f64, when: Apply) -> Result<()> {
        when.check()?;
        self.send(0, Command::Tempo(Tempo::Bpm(bpm(b)?), None, when, ms(0)))
    }
    pub fn tempo_at_frame(&self, frame: u64, b: f64) -> Result<()> {
        self.send(
            frame,
            Command::Tempo(Tempo::Bpm(bpm(b)?), None, Apply::Now, ms(0)),
        )
    }
    pub fn ramp_tempo(&self, b: f64, length: Time) -> Result<()> {
        length.count(self.0.rate)?;
        self.send(
            0,
            Command::Tempo(Tempo::Bpm(bpm(b)?), None, Apply::Now, length),
        )
    }
    pub fn set_track_tempo(&self, id: TrackId, t: Tempo, when: Apply) -> Result<()> {
        when.check()?;
        if id.gain.1 != self.0.song || id.index >= self.0.active.len() {
            return Err(Error::UnknownTrack);
        }
        if let Tempo::Bpm(v) = t {
            bpm(v)?;
        }
        self.send(0, Command::Tempo(t, Some(id), when, ms(0)))
    }
    pub fn trigger(&self, id: TrackId, at: u64, hit: Hit) -> Result<()> {
        if id.gain.1 != self.0.song || id.index >= self.0.active.len() {
            return Err(Error::UnknownTrack);
        }
        crate::sequence::unit_value(hit.velocity)?;
        self.send(at, Command::Fire(id, hit))
    }
    pub fn position(&self) -> u64 {
        self.0.position.load(Ordering::Acquire)
    }
    pub fn next_event(&self) -> Option<Notification> {
        self.0.events.pop()
    }
    pub fn lost_events(&self) -> u64 {
        self.0.dropped.load(Ordering::Relaxed)
    }
    pub fn active(&self, track: TrackId) -> usize {
        if track.gain.1 != self.0.song {
            return 0;
        }
        self.0
            .active
            .get(track.index)
            .map_or(0, |n| n.load(Ordering::Acquire))
    }
}

struct StateQueue<T> {
    room: AtomicUsize,
    incoming: ArrayQueue<(u64, T)>,
}
pub struct StateSender<T>(Arc<StateQueue<T>>);
pub struct State<T> {
    pub(crate) current: T,
    queue: Arc<StateQueue<T>>,
    pending: Vec<(u64, T)>,
}
impl<T: Copy> State<T> {
    pub(crate) fn pair(value: T) -> (StateSender<T>, Self) {
        let queue = Arc::new(StateQueue {
            room: AtomicUsize::new(QUEUE),
            incoming: ArrayQueue::new(QUEUE),
        });
        (
            StateSender(queue.clone()),
            Self {
                current: value,
                queue,
                pending: Vec::with_capacity(QUEUE),
            },
        )
    }
    pub(crate) fn pop_due(&mut self, frame: u64) -> Option<T> {
        while self.pending.len() < QUEUE {
            let Some(e) = self.queue.incoming.pop() else {
                break;
            };
            let i = self.pending.partition_point(|x| x.0 <= e.0);
            self.pending.insert(i, e);
        }
        if self.pending.first().is_some_and(|e| e.0 <= frame) {
            self.queue.room.fetch_add(1, Ordering::Release);
            Some(self.pending.remove(0).1)
        } else {
            None
        }
    }
}
impl<T: Copy> StateSender<T> {
    pub fn set(&self, value: T) -> Result<()> {
        self.set_at(0, value)
    }
    pub fn set_at(&self, frame: u64, value: T) -> Result<()> {
        // 受信済みの未来の予約も上限に含め、満杯時に新しい操作が埋もれるのを防ぐ。
        self.0
            .room
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |v| v.checked_sub(1))
            .map_err(|_| Error::QueueFull)?;
        self.0.incoming.push((frame, value)).map_err(|_| {
            self.0.room.fetch_add(1, Ordering::Release);
            Error::QueueFull
        })
    }
}
