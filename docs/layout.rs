// チャンネルの役割と格納順を試す独立教材。rustc --edition=2021 layout.rs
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
        if input.len() != output.len() || input.len() % n != 0 {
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

fn main() -> Result<(), LayoutError> {
    let source = Layout::ordered([L, C, R, SL, SR, Lfe(1)])?;
    let map = source.permutation_to(&Layout::Surround51Side)?;
    let mut pcm = [0.0; 6];
    map.apply(&[1., 2., 3., 4., 5., 6.], &mut pcm)?;
    assert_eq!(pcm, [1., 3., 2., 6., 4., 5.]);
    println!("5.1  出力ごとの入力番号 {:?}", map.indices());
    for (name, layout) in [
        ("5.2", Layout::Surround52),
        ("5.1.2", Layout::Surround512Front),
        ("7.1.4", Layout::Surround714),
        ("22.2", Layout::Surround222),
    ] {
        println!(
            "{name}  {} ch × 128 = {} samples",
            layout.channels(),
            layout.samples_for(128)?
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_h_round_trip() -> Result<(), LayoutError> {
        let original = Layout::Surround222;
        let mut roles = original.roles().unwrap().to_vec();
        roles.reverse();
        let reversed = Layout::ordered(roles)?;
        let input: [f32; 48] = std::array::from_fn(|i| i as f32);
        let mut intermediate = [0.0; 48];
        let mut output = [0.0; 48];
        original
            .permutation_to(&reversed)?
            .apply(&input, &mut intermediate)?;
        assert_eq!(intermediate[0], 23.0);
        assert_eq!(intermediate[24], 47.0);
        reversed
            .permutation_to(&original)?
            .apply(&intermediate, &mut output)?;
        assert_eq!(input, output);
        Ok(())
    }

    #[test]
    fn matching_width_does_not_imply_matching_roles() -> Result<(), LayoutError> {
        let front = Layout::Surround512Front;
        for target in [Layout::Surround71, Layout::Surround512Middle] {
            assert!(matches!(
                front.permutation_to(&target),
                Err(LayoutError::Missing(_))
            ));
        }
        let mics = Layout::discrete(8)?;
        assert!(matches!(
            front.permutation_to(&mics),
            Err(LayoutError::DifferentKind)
        ));
        assert_eq!(
            mics.permutation_to(&mics)?.indices(),
            &[0, 1, 2, 3, 4, 5, 6, 7]
        );
        assert_eq!(Layout::ordered([]), Err(LayoutError::Empty));
        assert_eq!(Layout::discrete(0), Err(LayoutError::Empty));
        assert_eq!(mics.samples_for(usize::MAX), Err(LayoutError::Capacity));
        Ok(())
    }

    #[test]
    fn custom_order_rejects_broken_frames_before_writing() -> Result<(), LayoutError> {
        let src = Layout::ordered([Custom(42), Lfe(2), Lfe(1)])?;
        let dst = Layout::ordered([Lfe(1), Custom(42), Lfe(2)])?;
        let mapping = src.permutation_to(&dst)?;
        assert_eq!(mapping.indices(), &[2, 0, 1]);
        let mut out = [3.0; 4];
        for n in [3, 4] {
            assert_eq!(
                mapping.apply(&[1.0; 4][..n], &mut out),
                Err(LayoutError::BufferLength)
            );
            assert_eq!(out, [3.0; 4]);
        }
        Ok(())
    }
}
