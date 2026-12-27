//! PCM サンプルと譜面を組み合わせる、機器に依存しないシーケンサー。
//!
//! ```
//! use sequencer::prelude::*;
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut song = Sequencer::new(48_000, 120.0)?;
//! song.track(Sample::mono(vec![0.5], 48_000)?, "x.x.")?;
//! let pcm = song.render_bars(1)?;
//! assert_eq!((pcm.len(), pcm[48_000]), (96_000, 0.5));
//! # Ok(()) }
//! ```
#![forbid(unsafe_code)]
mod arrangement;
mod control;
mod engine;
mod io;
mod layout;
#[cfg(kani)]
mod proofs;
mod sample;
mod sequence;
mod tone;
mod transport;
mod voice;

pub use arrangement::*;
pub use control::*;
pub use engine::*;
pub use io::*;
pub use layout::*;
pub use sample::*;
pub use sequence::*;
pub use tone::*;
pub use transport::{Apply, Meter, Tempo};
pub use voice::TriggerContext;
/// 登録順に取り出すラウンドロビン。
pub type RoundRobin<T> = Cycle<T>;

pub mod prelude {
    pub use super::{
        beats, generate, ms, tone_fn, Apply, Arrangement, BlockIo, Change, Channel, ChokeGroup,
        Control, Cue, Curve, Cycle, Duck, Ease, Engine, Error, Event, Grid, Hit, Kit, Layout, Loop,
        LoopMode, Matrix, Meter, Param, Pattern, Ramp, RandomInterval, RandomTone, RoundRobin,
        Sample, Sequence, SequenceExt, Sequencer, Smooth, Step, StepContext, Switch, Tail, Tempo,
        Time, Timeline, Tone, ToneExt, TrackId, Tracks, TriggerContext,
    };
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Invalid(&'static str),
    Layout(LayoutError),
    UnknownKey(char),
    InvalidStep(usize),
    TooManySteps,
    TimeOverflow,
    Capacity,
    BufferLength,
    QueueFull,
    UnknownTrack,
    UnknownParam,
    #[cfg(feature = "wav")]
    Wav(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(msg) => f.write_str(msg),
            _ => write!(f, "{self:?}"),
        }
    }
}
impl std::error::Error for Error {}
impl From<LayoutError> for Error {
    fn from(e: LayoutError) -> Self {
        Self::Layout(e)
    }
}
impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for LayoutError {}
pub type Result<T, E = Error> = std::result::Result<T, E>;
pub(crate) fn silent(n: usize) -> Result<Vec<f32>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| Error::Capacity)?;
    v.resize(n, 0.);
    Ok(v)
}
