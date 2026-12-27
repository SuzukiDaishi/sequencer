use crate::*;
/// 入出力はすべてインターリーブ。指定した出力だけに書く。
pub struct BlockIo<'a> {
    pub(crate) main: Option<&'a mut [f32]>,
    pub(crate) stems: Vec<(TrackId, &'a mut [f32])>,
    pub(crate) inputs: Vec<(TrackId, &'a [f32])>,
    pub(crate) changes: &'a [Change],
}
impl<'a> BlockIo<'a> {
    pub fn new(stems: impl IntoIterator<Item = (TrackId, &'a mut [f32])>) -> Self {
        Self {
            main: None,
            stems: stems.into_iter().collect(),
            inputs: Vec::new(),
            changes: &[],
        }
    }
    pub fn mix(out: &'a mut [f32]) -> Self {
        Self::new([]).with_mix(out)
    }
    pub fn with_mix(mut self, out: &'a mut [f32]) -> Self {
        self.main = Some(out);
        self
    }
    pub fn with_input(mut self, id: TrackId, data: &'a [f32]) -> Self {
        self.inputs.push((id, data));
        self
    }
    pub fn with_changes(mut self, changes: &'a [Change]) -> Self {
        self.changes = changes;
        self
    }
}
pub struct Tracks<'a> {
    pub(crate) ids: Vec<TrackId>,
    pub(crate) main: bool,
    pub(crate) inputs: Vec<(TrackId, &'a [f32])>,
    pub(crate) changes: &'a [Change],
}
impl<'a> Tracks<'a> {
    pub fn only(ids: impl IntoIterator<Item = TrackId>) -> Self {
        Self {
            ids: ids.into_iter().collect(),
            main: false,
            inputs: Vec::new(),
            changes: &[],
        }
    }
    pub fn with_mix(mut self) -> Self {
        self.main = true;
        self
    }
    pub fn with_input(mut self, id: TrackId, data: &'a [f32]) -> Self {
        self.inputs.push((id, data));
        self
    }
    pub fn with_changes(mut self, changes: &'a [Change]) -> Self {
        self.changes = changes;
        self
    }
}
pub struct Rendered {
    pub mix: Option<Vec<f32>>,
    pub stems: Vec<(TrackId, Vec<f32>)>,
}
impl Rendered {
    pub fn stem(&self, id: TrackId) -> Option<&[f32]> {
        self.stems
            .iter()
            .find(|s| s.0 == id)
            .map(|s| s.1.as_slice())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Duck {
    pub threshold: f32,
    pub amount: f32,
    pub key_gain: f32,
    pub attack: Time,
    pub release: Time,
}
impl Default for Duck {
    fn default() -> Self {
        Self {
            threshold: 0.25,
            amount: 0.65,
            key_gain: 1.,
            attack: ms(4),
            release: ms(120),
        }
    }
}
pub(crate) struct Detector {
    pub key: usize,
    settings: Duck,
    rise: f32,
    fall: f32,
    level: f32,
}
impl Detector {
    pub fn new(key: usize, d: Duck, rate: u32) -> Result<Self> {
        crate::sequence::unit_value(d.amount)?;
        if d.threshold < 0.
            || !d.threshold.is_finite()
            || !d.key_gain.is_finite()
            || d.key_gain < 0.
        {
            return Err(Error::Invalid("invalid detector"));
        }
        let coeff = |t: Time| -> Result<f32> {
            let n = t.count(rate)?;
            Ok(if n == 0 {
                1.
            } else {
                -(-1. / n as f32).exp_m1()
            })
        };
        Ok(Self {
            key,
            settings: d,
            rise: coeff(d.attack)?,
            fall: coeff(d.release)?,
            level: 1.,
        })
    }
    pub fn gain(&mut self, peak: f32) -> f32 {
        let target = if peak * self.settings.key_gain > self.settings.threshold {
            1. - self.settings.amount
        } else {
            1.
        };
        self.level += (target - self.level)
            * if target < self.level {
                self.rise
            } else {
                self.fall
            };
        self.level
    }
}
