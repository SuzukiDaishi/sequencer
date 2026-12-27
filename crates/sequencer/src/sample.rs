use crate::*;
use std::{ops::Range, sync::Arc};

/// 共有 PCM。部分区間の指定と clone は波形を複製しない。
#[derive(Clone, Debug)]
pub struct Sample {
    data: Arc<Audio>,
    start: usize,
    end: usize,
}
#[derive(Debug)]
struct Audio {
    pcm: Vec<f32>,
    rate: u32,
    layout: Layout,
}
impl Sample {
    pub fn mono(pcm: Vec<f32>, rate: u32) -> Result<Self> {
        Self::interleaved(pcm, rate, Layout::Mono)
    }
    pub fn stereo(pcm: Vec<f32>, rate: u32) -> Result<Self> {
        Self::interleaved(pcm, rate, Layout::Stereo)
    }
    pub fn interleaved(pcm: Vec<f32>, rate: u32, layout: Layout) -> Result<Self> {
        if rate == 0 {
            return Err(Error::Invalid("zero sample rate"));
        }
        if pcm.is_empty() {
            return Err(Error::Invalid("empty sample"));
        }
        if !pcm.len().is_multiple_of(layout.channels()) {
            return Err(Error::BufferLength);
        }
        if !pcm.iter().all(|v| v.is_finite()) {
            return Err(Error::Invalid("non-finite PCM"));
        }
        let end = pcm.len() / layout.channels();
        Ok(Self {
            data: Arc::new(Audio { pcm, rate, layout }),
            start: 0,
            end,
        })
    }
    pub fn planar(channels: &[&[f32]], rate: u32, layout: Layout) -> Result<Self> {
        if channels.len() != layout.channels()
            || channels.iter().any(|s| s.len() != channels[0].len())
        {
            return Err(Error::BufferLength);
        }
        let mut data = silent(layout.samples_for(channels[0].len())?)?;
        for (i, x) in data.iter_mut().enumerate() {
            *x = channels[i % channels.len()][i / channels.len()]
        }
        Self::interleaved(data, rate, layout)
    }
    pub fn layout(&self) -> &Layout {
        &self.data.layout
    }
    pub fn sample_rate(&self) -> u32 {
        self.data.rate
    }
    pub fn frames(&self) -> usize {
        self.end - self.start
    }
    pub fn pcm(&self) -> &[f32] {
        let n = self.layout().channels();
        &self.data.pcm[self.start * n..self.end * n]
    }
    /// 区間は現在のサンプルを基準とするフレーム番号。終端を含まない。
    pub fn clip(&self, range: Range<usize>) -> Result<Self> {
        if range.is_empty() || range.end > self.frames() {
            return Err(Error::Invalid("bad clip range"));
        }
        Ok(Self {
            data: self.data.clone(),
            start: self.start + range.start,
            end: self.start + range.end,
        })
    }
    pub fn convert(&self, output: Layout, matrix: &Matrix) -> Result<Self> {
        matrix.check(self.layout(), &output)?;
        let mut pcm = silent(output.samples_for(self.frames())?)?;
        for (src, dst) in self
            .pcm()
            .chunks_exact(self.layout().channels())
            .zip(pcm.chunks_exact_mut(output.channels()))
        {
            matrix.add(src, dst);
        }
        Self::interleaved(pcm, self.sample_rate(), output)
    }
    #[cfg(feature = "wav")]
    pub fn from_wav(bytes: &[u8]) -> Result<Self> {
        let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes)).map_err(wav_error)?;
        let s = reader.spec();
        let layout = match s.channels {
            1 => Layout::Mono,
            2 => Layout::Stereo,
            n => Layout::discrete(n as usize)?,
        };
        let pcm = match s.sample_format {
            hound::SampleFormat::Float => reader
                .samples::<f32>()
                .collect::<std::result::Result<Vec<_>, _>>(),
            hound::SampleFormat::Int => {
                if !(1..=32).contains(&s.bits_per_sample) {
                    return Err(Error::Invalid("invalid bit depth"));
                }
                let scale = (1_u32 << (s.bits_per_sample - 1)) as f32;
                reader
                    .samples::<i32>()
                    .map(|x| x.map(|v| v as f32 / scale))
                    .collect()
            }
        }
        .map_err(wav_error)?;
        Self::interleaved(pcm, s.sample_rate, layout)
    }
    /// リニア PCM 16 bit。ここでのみ [-1, 1] に制限する。
    #[cfg(feature = "wav")]
    pub fn wav16(&self) -> Result<Vec<u8>> {
        let mut output = std::io::Cursor::new(Vec::new());
        let channels = u16::try_from(self.layout().channels()).map_err(|_| Error::Capacity)?;
        if channels > u16::MAX / 2
            || self
                .sample_rate()
                .checked_mul(channels as u32 * 2)
                .is_none()
            || self.pcm().len() > (u32::MAX as usize - 128) / 2
        {
            return Err(Error::Capacity);
        }
        let spec = hound::WavSpec {
            channels,
            sample_rate: self.sample_rate(),
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::new(&mut output, spec).map_err(wav_error)?;
        for &x in self.pcm() {
            writer
                .write_sample((x.clamp(-1., 1.) * 32768.).round() as i16)
                .map_err(wav_error)?;
        }
        writer.finalize().map_err(wav_error)?;
        Ok(output.into_inner())
    }
}
#[cfg(feature = "wav")]
fn wav_error(e: hound::Error) -> Error {
    Error::Wav(e.to_string())
}

/// 行が出力、列が入力。行列の要素は線形ゲイン。
#[derive(Clone, Debug)]
pub struct Matrix {
    rows: Vec<Vec<f32>>,
}
impl Matrix {
    pub fn new(rows: Vec<Vec<f32>>) -> Result<Self> {
        if rows.is_empty()
            || rows[0].is_empty()
            || rows
                .iter()
                .any(|r| r.len() != rows[0].len() || !r.iter().all(|x| x.is_finite()))
        {
            return Err(Error::Invalid("invalid mix matrix"));
        }
        Ok(Self { rows })
    }
    pub fn automatic(input: &Layout, output: &Layout) -> Result<Self> {
        let mut rows = Vec::new();
        rows.try_reserve_exact(output.channels())
            .map_err(|_| Error::Capacity)?;
        for _ in 0..output.channels() {
            rows.push(silent(input.channels())?);
        }
        if let Ok(order) = input.permutation_to(output) {
            for (row, &i) in rows.iter_mut().zip(order.indices()) {
                row[i] = 1.;
            }
        } else if *input == Layout::Mono && *output == Layout::Stereo {
            rows[0][0] = 1.;
            rows[1][0] = 1.;
        } else if *input == Layout::Stereo && *output == Layout::Mono {
            rows[0].fill(0.5);
        } else if let (Some(src), Some(dst)) = (input.roles(), output.roles()) {
            for (i, &c) in src.iter().enumerate() {
                let role = if c == Channel::M { Channel::C } else { c };
                let j = dst
                    .iter()
                    .position(|x| *x == role)
                    .ok_or(Error::Invalid("explicit mix matrix needed"))?;
                rows[j][i] = 1.;
            }
        } else {
            return Err(Error::Invalid("explicit mix matrix needed"));
        }
        Ok(Self { rows })
    }
    pub(crate) fn check(&self, src: &Layout, dst: &Layout) -> Result<()> {
        if self.rows.len() != dst.channels() || self.rows[0].len() != src.channels() {
            return Err(Error::BufferLength);
        }
        Ok(())
    }
    pub fn rows(&self) -> &[Vec<f32>] {
        &self.rows
    }
    pub(crate) fn add(&self, src: &[f32], dst: &mut [f32]) {
        for (row, y) in self.rows.iter().zip(dst) {
            *y += row.iter().zip(src).map(|(a, b)| a * b).sum::<f32>();
        }
    }
}
