use crate::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meter {
    top: u16,
    bottom: u16,
}
impl Default for Meter {
    fn default() -> Self {
        Self { top: 4, bottom: 4 }
    }
}
impl Meter {
    pub fn new(top: u16, bottom: u16) -> Result<Self> {
        if top == 0 || bottom == 0 {
            return Err(Error::Invalid("invalid meter"));
        }
        Ok(Self { top, bottom })
    }
    pub fn beats(self) -> f64 {
        4. * self.top as f64 / self.bottom as f64
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tempo {
    Follow,
    Bpm(f64),
}
pub(crate) fn bpm(b: f64) -> Result<f64> {
    if !b.is_finite() || b <= 0. {
        Err(Error::Invalid("invalid tempo"))
    } else {
        Ok(b)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apply {
    Now,
    NextBeat,
    NextBar,
    EveryBars(u32),
}
impl Apply {
    pub(crate) fn check(self) -> Result<()> {
        if matches!(self, Self::EveryBars(0)) {
            Err(Error::Invalid("zero bar interval"))
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Copy)]
pub(crate) struct Rate {
    pub value: f64,
    target: f64,
    remaining: u64,
    slope: f64,
}
impl Rate {
    pub fn new(value: f64) -> Self {
        Self {
            value,
            target: value,
            remaining: 0,
            slope: 0.,
        }
    }
    pub fn ramp(&mut self, bpm: f64, frames: u64) {
        if frames == 0 {
            *self = Self::new(bpm)
        } else {
            self.target = bpm;
            self.remaining = frames;
            self.slope = (bpm - self.value) / frames as f64;
        }
    }
    pub fn advance(&mut self) {
        if self.remaining > 0 {
            self.remaining -= 1;
            self.value += self.slope;
            if self.remaining == 0 {
                *self = Self::new(self.target)
            }
        }
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Acc {
    pub value: f64,
    pub(crate) err: f64,
}
impl Acc {
    pub fn add(&mut self, x: f64) {
        // 加算時に失った端数を次のステップへ渡す。
        let compensated = x - self.err;
        let next = self.value + compensated;
        self.err = (next - self.value) - compensated;
        self.value = next;
    }
}
#[derive(Clone, Copy)]
pub(crate) struct Clock {
    pub beat: Acc,
    pub frame: u64,
    pub rate: u32,
    pub meter: Meter,
    pub tempo: Tempo,
    pub delta: f64,
}
impl Clock {
    pub fn new(rate: u32, meter: Meter) -> Self {
        Self {
            beat: Acc::default(),
            frame: 0,
            rate,
            meter,
            tempo: Tempo::Follow,
            delta: 0.,
        }
    }
    pub fn sync(&mut self, rate: Rate) {
        let value = match self.tempo {
            Tempo::Follow => rate.value + rate.slope * 0.5,
            Tempo::Bpm(n) => n,
        };
        self.delta = value / (60. * self.rate as f64);
    }
    pub fn tick(&mut self) {
        self.frame += 1;
        self.beat.add(self.delta)
    }
    pub fn quantize(&self, apply: Apply) -> f64 {
        let unit = match apply {
            Apply::Now => return self.beat.value,
            Apply::NextBeat => 1.,
            Apply::NextBar => self.meter.beats(),
            Apply::EveryBars(n) => self.meter.beats() * f64::from(n),
        };
        ((self.beat.value - 0.5 * self.delta) / unit).ceil() * unit
    }
    pub fn reached(&self, beat: f64) -> bool {
        beat - self.beat.value < self.delta * 0.5
    }
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum Stamp {
    Beat(Acc),
    Frame(Acc),
}
impl Default for Stamp {
    fn default() -> Self {
        Self::Beat(Acc::default())
    }
}
impl Stamp {
    pub fn offset(self, c: &Clock) -> f64 {
        match self {
            Self::Beat(t) => (t.value - c.beat.value) / c.delta,
            Self::Frame(t) => t.value - c.frame as f64,
        }
    }
    pub fn due(self, c: &Clock, shift: i64) -> bool {
        match self {
            Self::Frame(t) => {
                shifted_frame(t.value.round() as u64, shift).is_ok_and(|at| at <= c.frame)
            }
            Self::Beat(_) => self.offset(c) + (shift as f64) < 0.5,
        }
    }
    pub fn after(self, t: Time, c: &Clock) -> Result<Self> {
        let (musical, d) = match t {
            Time::Millis(n) => (false, n * c.rate as f64 / 1000.),
            Time::Frames(n) => (false, n as f64),
            Time::Bars(n) => (true, n * c.meter.beats()),
            Time::Beats(n) => (true, n),
        };
        if !(d > 0. && d.is_finite()) {
            return Err(Error::Invalid("non-positive step"));
        }
        let mut a = match (self, musical) {
            (Self::Beat(x), true) | (Self::Frame(x), false) => x,
            (Self::Beat(_), false) => Acc {
                value: c.frame as f64 + self.offset(c),
                err: 0.,
            },
            (Self::Frame(_), true) => Acc {
                value: c.beat.value + self.offset(c) * c.delta,
                err: 0.,
            },
        };
        let old = a.value;
        a.add(d);
        if a.value <= old || !a.value.is_finite() {
            return Err(Error::TimeOverflow);
        }
        Ok(if musical {
            Self::Beat(a)
        } else {
            Self::Frame(a)
        })
    }
}
pub(crate) fn shifted_frame(frame: u64, shift: i64) -> Result<u64> {
    if shift < 0 {
        Ok(frame.saturating_sub(shift.unsigned_abs()))
    } else {
        frame.checked_add(shift as u64).ok_or(Error::TimeOverflow)
    }
}
