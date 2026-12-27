// 対応表は準備時に作り、再生中は借りた PCM をフレーム単位で並べ替える。
use std::borrow::Cow;
use Channel::*;

/// 左右は聴く人を基準にする。Custom の ID は接続元・接続先で合意する。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Channel {
    M,
    L,
    R,
    C,
    SL,
    SR,
    BL,
    BR,
    BC,
    FL,
    FR,
    FLC,
    FRC,
    TFL,
    TFR,
    TFC,
    TML,
    TMR,
    TC,
    TSL,
    TSR,
    TBL,
    TBR,
    TBC,
    BFL,
    BFR,
    BFC,
    Lfe(u16),
    Custom(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout(Order);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Order {
    Named(Cow<'static, [Channel]>),
    Discrete(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutError {
    Empty,
    InvalidLfe,
    Duplicate(Channel),
    DifferentCount,
    DifferentKind,
    Missing(Channel),
    Capacity,
    BufferLength,
}

// 設計資料の Layout::Stereo などを保つ。定数と同じ並びを渡せば等値になる。
#[allow(non_upper_case_globals)]
impl Layout {
    const fn preset(roles: &'static [Channel]) -> Self {
        Self(Order::Named(Cow::Borrowed(roles)))
    }

    pub const Mono: Self = Self::preset(&[M]);
    pub const Stereo: Self = Self::preset(&[L, R]);
    pub const Stereo21: Self = Self::preset(&[L, R, Lfe(1)]);
    pub const Quad: Self = Self::preset(&[L, R, BL, BR]);
    pub const Surround50: Self = Self::preset(&[L, R, C, SL, SR]);
    pub const Surround51Side: Self = Self::preset(&[L, R, C, Lfe(1), SL, SR]);
    pub const Surround51Back: Self = Self::preset(&[L, R, C, Lfe(1), BL, BR]);
    pub const Surround52: Self = Self::preset(&[L, R, C, Lfe(1), Lfe(2), SL, SR]);
    pub const Surround512Front: Self = Self::preset(&[L, R, C, Lfe(1), SL, SR, TFL, TFR]);
    pub const Surround512Middle: Self = Self::preset(&[L, R, C, Lfe(1), SL, SR, TML, TMR]);
    pub const Surround514: Self = Self::preset(&[L, R, C, Lfe(1), SL, SR, TFL, TFR, TBL, TBR]);
    pub const Surround71: Self = Self::preset(&[L, R, C, Lfe(1), BL, BR, SL, SR]);
    pub const Surround712: Self = Self::preset(&[L, R, C, Lfe(1), BL, BR, SL, SR, TML, TMR]);
    pub const Surround714: Self =
        Self::preset(&[L, R, C, Lfe(1), BL, BR, SL, SR, TFL, TFR, TBL, TBR]);
    pub const Surround716: Self = Self::preset(&[
        L,
        R,
        C,
        Lfe(1),
        BL,
        BR,
        SL,
        SR,
        TFL,
        TFR,
        TML,
        TMR,
        TBL,
        TBR,
    ]);
    // ITU-R BS.2051-3 System H の表 10 に沿う順序。FL/FR は通常の L/R と別の位置。
    pub const Surround222: Self = Self::preset(&[
        FL,
        FR,
        C,
        Lfe(1),
        BL,
        BR,
        FLC,
        FRC,
        BC,
        Lfe(2),
        SL,
        SR,
        TFL,
        TFR,
        TFC,
        TC,
        TBL,
        TBR,
        TSL,
        TSR,
        TBC,
        BFC,
        BFL,
        BFR,
    ]);

    pub fn ordered(channels: impl Into<Vec<Channel>>) -> Result<Self, LayoutError> {
        let roles = channels.into();
        if roles.is_empty() {
            return Err(LayoutError::Empty);
        }
        for (i, &role) in roles.iter().enumerate() {
            if role == Lfe(0) {
                return Err(LayoutError::InvalidLfe);
            }
            if roles[..i].contains(&role) {
                return Err(LayoutError::Duplicate(role));
            }
        }
        Ok(Self(Order::Named(Cow::Owned(roles))))
    }

    pub fn discrete(count: usize) -> Result<Self, LayoutError> {
        if count == 0 {
            return Err(LayoutError::Empty);
        }
        Ok(Self(Order::Discrete(count)))
    }

    pub fn channels(&self) -> usize {
        match &self.0 {
            Order::Named(roles) => roles.len(),
            Order::Discrete(n) => *n,
        }
    }

    pub fn roles(&self) -> Option<&[Channel]> {
        match &self.0 {
            Order::Named(roles) => Some(roles),
            Order::Discrete(_) => None,
        }
    }

    pub fn samples_for(&self, frames: usize) -> Result<usize, LayoutError> {
        frames
            .checked_mul(self.channels())
            .ok_or(LayoutError::Capacity)
    }

    /// 同じ役割の集合に限る。欠落・追加・加算があるときは別途ミックス方針が必要。
    pub fn permutation_to(&self, output: &Self) -> Result<Permutation, LayoutError> {
        let n = self.channels();
        if n != output.channels() {
            return Err(LayoutError::DifferentCount);
        }
        let mut src = Vec::new();
        src.try_reserve_exact(n)
            .map_err(|_| LayoutError::Capacity)?;
        match (self.roles(), output.roles()) {
            (Some(input), Some(out)) => {
                for &role in out {
                    let index = input.iter().position(|&ch| ch == role);
                    src.push(index.ok_or(LayoutError::Missing(role))?);
                }
            }
            (None, None) => src.extend(0..n),
            _ => return Err(LayoutError::DifferentKind),
        }
        Ok(Permutation { src })
    }
}

#[derive(Debug)]
pub struct Permutation {
    // 出力番号 → 入力番号。構築時に 1 対 1 の対応を検査済み。
    src: Vec<usize>,
}

impl Permutation {
    pub fn indices(&self) -> &[usize] {
        &self.src
    }

    pub fn apply(&self, input: &[f32], output: &mut [f32]) -> Result<(), LayoutError> {
        let n = self.src.len();
        if input.len() != output.len() || !input.len().is_multiple_of(n) {
            return Err(LayoutError::BufferLength);
        }
        for (src, dst) in input.chunks_exact(n).zip(output.chunks_exact_mut(n)) {
            for (value, &index) in dst.iter_mut().zip(&self.src) {
                *value = src[index];
            }
        }
        Ok(())
    }
}
