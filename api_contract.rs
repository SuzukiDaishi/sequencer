//! 第 7 章の API を試すための独立した教材。音声の代わりに発音記録を出力する。
//! rustc --edition=2021 api_contract.rs -o demo && ./demo
//! rustc --edition=2021 --test api_contract.rs -o checks && ./checks
//! 時刻は 48 kHz・整数ミリ秒限定。Vec を使うオフライン検証用で、実時間処理用ではない。
//! リポジトリ全体の形式検証は python3 verification/verify.py で実行する。

use std::collections::BTreeMap;

#[cfg(kani)]
#[path = "../verification/contract.rs"]
mod proofs;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    velocity: f32,
    key: Option<char>,
    reversed: bool,
}

impl Hit {
    fn plain(velocity: f32) -> Self {
        Self {
            velocity,
            key: None,
            reversed: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Sample(&'static str);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    Linear,
    SmoothStep,
    EaseIn,
    EaseOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tail {
    Natural,
    Cut,
    Fade(Millis, Ease),
}

#[derive(Debug, PartialEq)]
struct Play {
    frame: u64,
    // 譜面上の終端（含まない）。Natural ならこの境界を越えられる。
    step_end: u64,
    tail: Tail,
    name: &'static str,
    level: f32,
    reversed: bool,
}

struct TriggerContext<'a> {
    frame: u64,
    step_end: u64,
    tail: Tail,
    hit: Hit,
    gain: f32,
    reversed: bool,
    log: &'a mut Vec<Play>,
    error: &'a mut Option<&'static str>,
}

impl TriggerContext<'_> {
    // 兄弟に設定を漏らさない。記録先と検証エラーのみ共有する。
    fn child(&mut self) -> TriggerContext<'_> {
        TriggerContext {
            log: &mut *self.log,
            error: &mut *self.error,
            ..*self
        }
    }

    fn play(&mut self, sample: &Sample) {
        // 遅延で元のマスが終わった場合も、ほかの枝やイベントは止めない。
        if self.tail != Tail::Natural && self.frame >= self.step_end {
            return;
        }
        let level = self.hit.velocity * self.gain;
        if !level.is_finite() || level < 0.0 {
            self.error.get_or_insert("invalid level");
            return;
        }
        self.log.push(Play {
            frame: self.frame,
            step_end: self.step_end,
            tail: self.tail,
            name: sample.0,
            level,
            reversed: self.reversed,
        });
    }

    fn with_gain(&mut self, gain: f32, f: impl FnOnce(&mut TriggerContext<'_>)) {
        let mut child = self.child();
        child.gain *= gain;
        if gain < 0.0 || !child.gain.is_finite() {
            child.error.get_or_insert("invalid gain");
            return;
        }
        f(&mut child);
    }
}

trait Tone {
    fn trigger(&mut self, ctx: &mut TriggerContext<'_>);
}

impl Tone for Sample {
    fn trigger(&mut self, ctx: &mut TriggerContext<'_>) {
        ctx.play(self);
    }
}

struct ToneFn<F>(F);
fn tone_fn<F: FnMut(&mut TriggerContext<'_>)>(f: F) -> ToneFn<F> {
    ToneFn(f)
}

impl<F: FnMut(&mut TriggerContext<'_>)> Tone for ToneFn<F> {
    fn trigger(&mut self, ctx: &mut TriggerContext<'_>) {
        (self.0)(ctx);
    }
}

impl Tone for Box<dyn Tone + Send> {
    fn trigger(&mut self, ctx: &mut TriggerContext<'_>) {
        (**self).trigger(ctx);
    }
}

trait ToneExt: Tone + Sized {
    fn tail(mut self, tail: Tail) -> impl Tone {
        tone_fn(move |ctx| {
            let mut child = ctx.child();
            child.tail = tail;
            self.trigger(&mut child);
        })
    }

    fn gain(mut self, amount: f32) -> Result<impl Tone, &'static str> {
        if !amount.is_finite() || amount < 0.0 {
            return Err("invalid gain");
        }
        Ok(tone_fn(move |ctx| {
            ctx.with_gain(amount, |child| self.trigger(child));
        }))
    }

    fn reverse(mut self) -> impl Tone {
        tone_fn(move |ctx| {
            let mut child = ctx.child();
            child.reversed = !child.reversed;
            self.trigger(&mut child);
        })
    }

    fn layer(mut self, mut other: impl Tone) -> impl Tone {
        tone_fn(move |ctx| {
            self.trigger(&mut ctx.child());
            other.trigger(&mut ctx.child());
        })
    }

    fn boxed(self) -> Box<dyn Tone + Send>
    where
        Self: Send + 'static,
    {
        Box::new(self)
    }
}
impl<T: Tone> ToneExt for T {}

// 譜面は音の名前だけを持つ。素材や選択状態は Kit に一度だけ登録する。
struct Kit<T>(BTreeMap<char, T>);

#[derive(Clone, Copy)]
enum Cue {
    Play(char),
    Reverse(char),
    Rest,
}

impl TryFrom<&str> for Cue {
    type Error = String;

    fn try_from(token: &str) -> Result<Self, String> {
        Self::decode(token.as_bytes()).ok_or_else(|| format!("invalid token {token:?}"))
    }
}

impl Cue {
    fn decode(bytes: &[u8]) -> Option<Self> {
        match bytes {
            b"." => Some(Self::Rest),
            [key @ b'A'..=b'Z'] => Some(Self::Play(*key as char)),
            [b'~', key @ b'A'..=b'Z'] => Some(Self::Reverse(*key as char)),
            _ => None,
        }
    }

    fn hit(self) -> Option<Hit> {
        let (key, reversed) = match self {
            Self::Rest => return None,
            Self::Play(key) => (key, false),
            Self::Reverse(key) => (key, true),
        };
        Some(Hit {
            velocity: 1.0,
            key: Some(key),
            reversed,
        })
    }
}

// 1 周は Forward なら ABCD、PingPong なら ABCDCB。端のマスは共有する。
#[derive(Clone, Copy, Debug, PartialEq)]
enum LoopMode {
    Forward,
    PingPong,
}

#[derive(Clone, Copy)]
enum Loop {
    Times(u64),
    Forever,
}

#[derive(Debug, PartialEq)]
struct LoopPlan {
    mode: LoopMode,
    period: u64,
    limit: Option<u64>,
}

impl LoopPlan {
    fn new(len: u64, count: Loop, mode: LoopMode) -> Result<Self, &'static str> {
        if len == 0 {
            return Err("empty pattern");
        }
        let period = match mode {
            LoopMode::PingPong if len > 1 => (len - 1).checked_mul(2).ok_or("period overflow")?,
            _ => len,
        };
        let limit = match count {
            Loop::Times(0) => return Err("zero repeats"),
            Loop::Times(n) => Some(period.checked_mul(n).ok_or("too many steps")?),
            Loop::Forever => None,
        };
        Ok(Self {
            mode,
            period,
            limit,
        })
    }

    // 1 周内の位置から読み元を求める。方向は波形の reversed には伝えない。
    fn source(&self, phase: u64) -> u64 {
        match self.mode {
            LoopMode::Forward => phase,
            LoopMode::PingPong => phase.min(self.period - phase),
        }
    }

    fn position(&self, index: u64) -> Option<u64> {
        if self.limit.is_some_and(|end| index >= end) {
            return None;
        }
        Some(self.source(index % self.period))
    }
}

#[derive(Debug, PartialEq)]
struct Pattern {
    slots: Vec<Option<Hit>>,
    // 内側から外側へ積む。反復回数分の譜面や音声は複製しない。
    loops: Vec<LoopPlan>,
}

impl Pattern {
    fn step_at(&self, mut index: u64, advance: Millis) -> Option<Step> {
        if self.loops.is_empty() {
            // 単独の譜面は従来どおり先頭から無限に繰り返す。
            index = index.checked_rem(self.slots.len() as u64)?;
        }
        for plan in self.loops.iter().rev() {
            index = plan.position(index)?;
        }
        Some(Step {
            hit: self.slots[index as usize],
            advance,
        })
    }

    fn repeat(self, times: u64) -> Result<Self, &'static str> {
        self.looped(Loop::Times(times), LoopMode::Forward)
    }

    fn looped(mut self, count: Loop, mode: LoopMode) -> Result<Self, &'static str> {
        let len = match self.loops.last() {
            None => self.slots.len() as u64,
            Some(inner) => inner.limit.ok_or("cannot repeat an infinite pattern")?,
        };
        self.loops.push(LoopPlan::new(len, count, mode)?);
        Ok(self)
    }
}

impl<T: Tone> Kit<T> {
    fn new(tones: impl IntoIterator<Item = (char, T)>) -> Result<Self, &'static str> {
        let mut kit = BTreeMap::new();
        for (key, tone) in tones {
            if !key.is_ascii_uppercase() || kit.insert(key, tone).is_some() {
                return Err("invalid or duplicate key");
            }
        }
        Ok(Self(kit))
    }

    fn pattern(&self, text: &str) -> Result<Pattern, String> {
        self.steps(text.split(' ').filter(|s| !s.is_empty()))
    }

    fn steps<C>(&self, cues: impl IntoIterator<Item = C>) -> Result<Pattern, String>
    where
        C: TryInto<Cue>,
        C::Error: std::fmt::Display,
    {
        let mut hits = Vec::new();
        for (i, cue) in cues.into_iter().enumerate() {
            let cue = cue.try_into().map_err(|err| format!("step {i}: {err}"))?;
            let hit = cue.hit();
            if let Some(key) = hit.and_then(|h| h.key) {
                if !self.0.contains_key(&key) {
                    return Err(format!("step {i}: unknown key {key}"));
                }
            }
            hits.push(hit);
        }
        if hits.is_empty() {
            return Err("empty pattern".into());
        }
        Ok(Pattern {
            slots: hits,
            loops: Vec::new(),
        })
    }

    // トラックのループは、内側で指定した反復を含む譜面全体に適用する。
    fn prepare_track(
        self,
        pattern: Pattern,
        advance: Millis,
        count: Loop,
        mode: LoopMode,
    ) -> Result<(Self, impl Sequence), String> {
        self.prepare(pattern.looped(count, mode)?, advance)
    }

    // 譜面を別の Kit でも使えるよう、実際の組み合わせを演奏前に検査する。
    // 教材ではトラックの拍時計の代わりに、1 マスの長さを直接渡す。
    fn prepare(self, pattern: Pattern, advance: Millis) -> Result<(Self, impl Sequence), String> {
        if advance.0 == 0 {
            return Err("zero advance".into());
        }
        if pattern.slots.is_empty() {
            return Err("empty pattern".into());
        }
        for (i, hit) in pattern.slots.iter().enumerate() {
            if let Some(key) = hit.and_then(|hit| hit.key) {
                if !self.0.contains_key(&key) {
                    return Err(format!("step {i}: unknown key {key}"));
                }
            }
        }
        let rhythm = generate(move |step| pattern.step_at(step.index, advance));
        Ok((self, rhythm))
    }
}

impl<T: Tone> Tone for Kit<T> {
    fn trigger(&mut self, ctx: &mut TriggerContext<'_>) {
        if let Some(tone) = ctx.hit.key.and_then(|key| self.0.get_mut(&key)) {
            tone.trigger(ctx);
        } else {
            ctx.error.get_or_insert("missing tone");
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Millis(u32);
fn ms(n: u32) -> Millis {
    Millis(n)
}

struct Step {
    hit: Option<Hit>,
    advance: Millis,
}

impl Step {
    fn hit(advance: Millis) -> Self {
        Self {
            hit: Some(Hit::plain(1.0)),
            advance,
        }
    }

    fn rest(advance: Millis) -> Self {
        Self { hit: None, advance }
    }
}

struct StepContext {
    index: u64,
}

trait Sequence {
    fn next_step(&mut self, step: StepContext) -> Option<Step>;
}

struct Generator<F>(F);
fn generate<F: FnMut(StepContext) -> Option<Step>>(f: F) -> Generator<F> {
    Generator(f)
}

impl<F: FnMut(StepContext) -> Option<Step>> Sequence for Generator<F> {
    fn next_step(&mut self, step: StepContext) -> Option<Step> {
        (self.0)(step)
    }
}

trait SequenceExt: Sequence + Sized {
    fn map_hits(mut self, mut f: impl FnMut(Hit) -> Hit) -> impl Sequence {
        generate(move |ctx| {
            let mut step = self.next_step(ctx)?;
            step.hit = step.hit.map(&mut f);
            Some(step)
        })
    }
}
impl<S: Sequence> SequenceExt for S {}

// 出力は [start, stop)、生成は元の時刻が horizon 未満の候補まで。
fn window(start: u64, block: u64, end: u64, earliest: u64) -> Result<(u64, u64), &'static str> {
    let stop = start.saturating_add(block).min(end);
    let horizon = stop.checked_add(earliest).ok_or("time overflow")?;
    Ok((stop, horizon))
}

fn step_frames(duration: Millis) -> Result<u64, &'static str> {
    let frames = u64::from(duration.0) * 48;
    if frames == 0 {
        return Err("zero advance");
    }
    Ok(frames)
}

fn advance(next: u64, index: u64, frames: u64) -> Result<(u64, u64), &'static str> {
    let next = next.checked_add(frames).ok_or("time overflow")?;
    let index = index.checked_add(1).ok_or("too many steps")?;
    Ok((next, index))
}

fn scheduled_frame(
    next: u64,
    delta: i64,
    earliest: u64,
    end: u64,
) -> Result<Option<u64>, &'static str> {
    let frame = if delta < 0 {
        let early = delta.unsigned_abs();
        if early > earliest {
            return Err("lookahead exceeded");
        }
        next.saturating_sub(early)
    } else {
        next.checked_add(delta as u64).ok_or("time overflow")?
    };
    Ok((frame < end).then_some(frame))
}

impl Step {
    // 休符と不正な強さでは、状態を持つ補正関数を消費しない。
    fn schedule(
        self,
        next: u64,
        earliest: u64,
        end: u64,
        shift: &mut impl FnMut(u64) -> i64,
    ) -> Result<Option<(u64, Hit)>, &'static str> {
        let Some(hit) = self.hit else { return Ok(None) };
        if !(0.0..=1.0).contains(&hit.velocity) {
            return Err("invalid velocity");
        }
        Ok(scheduled_frame(next, shift(next), earliest, end)?.map(|frame| (frame, hit)))
    }
}

fn ready_count<T>(pending: &mut [(u64, T)], stop: u64, finished: bool) -> usize {
    pending.sort_by_key(|&(frame, _)| frame);
    // None 以降は新たな候補が来ない。区間内の予約だけを時刻順に出し切る。
    if finished {
        pending.len()
    } else {
        pending.partition_point(|&(frame, _)| frame < stop)
    }
}

// 一度だけ生成した候補を、確定時刻の順に Tone へ渡す。
// shift は符号付きの補正量を返す。earliest は最大の前倒し幅（フレーム単位）。
fn trace(
    mut tone: impl Tone,
    mut rhythm: impl Sequence,
    end: u64,
    block: u64,
    earliest: u64,
    mut shift: impl FnMut(u64) -> i64,
) -> Result<Vec<Play>, &'static str> {
    let mut log = Vec::new();
    let mut pending = Vec::new();
    let (mut start, mut next, mut index) = (0u64, 0u64, 0);
    if block == 0 {
        return Err("empty block");
    }
    while start < end {
        let (stop, horizon) = window(start, block, end, earliest)?;
        let mut finished = false;
        while next < horizon {
            let Some(step) = rhythm.next_step(StepContext { index }) else {
                finished = true;
                break;
            };
            let frames = step_frames(step.advance)?;
            let (step_end, next_index) = advance(next, index, frames)?;
            if let Some((frame, hit)) = step.schedule(next, earliest, end, &mut shift)? {
                pending.push((frame, (hit, step_end)));
            }
            (next, index) = (step_end, next_index);
        }
        let count = ready_count(&mut pending, stop, finished);
        for (frame, (hit, step_end)) in pending.drain(..count) {
            debug_assert!(frame >= start);
            let mut error = None;
            tone.trigger(&mut TriggerContext {
                frame,
                step_end,
                tail: Tail::Natural,
                hit,
                gain: 1.0,
                reversed: hit.reversed,
                log: &mut log,
                error: &mut error,
            });
            if let Some(message) = error {
                return Err(message);
            }
        }
        if finished {
            break;
        }
        start = stop;
    }
    Ok(log)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let soft = Sample("soft");
    let hard = Sample("hard");
    let mut count = 0;
    let tone = tone_fn(move |ctx| {
        count = (count + 1) % 3;
        ctx.play(if count == 0 { &hard } else { &soft });
    })
    .gain(0.5)?;

    let rhythm = generate(|step| match step.index % 4 {
        1 => Some(Step::rest(ms(300))),
        _ => Some(Step::hit(ms(300))),
    });

    for play in trace(tone, rhythm, 57_600, 128, 0, |_| 0)? {
        println!("{} ms: {} ({})", play.frame / 48, play.name, play.level);
    }

    // 異種の Tone を初期化時にまとめ、各音に別の終わり方を指定する。
    let [a, b] = [Sample("a").reverse().boxed(), Sample("b").boxed()];
    let pair = a
        .tail(Tail::Fade(ms(8), Ease::SmoothStep))
        .layer(b.tail(Tail::Natural))
        .layer(Sample("c").tail(Tail::Cut));
    let once = generate(|s| (s.index == 0).then(|| Step::hit(ms(100)))).map_hits(|mut hit| {
        hit.velocity *= 0.8;
        hit
    });
    println!("{:?}", trace(pair, once, 4800, 256, 0, |_| 0)?);

    // 先頭に戻る場合と折り返す場合で、同じ 8 マスを比較する。
    for mode in [LoopMode::Forward, LoopMode::PingPong] {
        let kit = Kit::new([
            ('A', Sample("A")),
            ('B', Sample("B")),
            ('C', Sample("C")),
            ('D', Sample("D")),
        ])?;
        let pattern = kit.pattern("A B C D")?;
        let (kit, rhythm) = kit.prepare_track(pattern, ms(500), Loop::Forever, mode)?;
        let notes = trace(kit, rhythm, 192_000, 128, 0, |_| 0)?;
        let order: Vec<_> = notes.iter().map(|note| note.name).collect();
        println!("{mode:?}: {}", order.join(" → "));
    }

    // 120 BPM・4/4 の 1 小節。3 拍目には新しい音を鳴らさない。
    let kit = Kit::new([('A', Sample("A")), ('B', Sample("B")), ('D', Sample("D"))])?;
    let pattern = kit.pattern("A ~B . D")?;
    let (kit, rhythm) = kit.prepare(pattern.repeat(1)?, ms(500))?;
    for play in trace(kit, rhythm, 96_000, 128, 0, |_| 0)? {
        let direction = if play.reversed { "逆" } else { "" };
        println!("{} ms: {direction}{}", play.frame / 48, play.name);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit() -> Kit<Sample> {
        Kit::new([('A', Sample("A")), ('B', Sample("B")), ('D', Sample("D"))]).unwrap()
    }

    #[test]
    fn every_four_slot_combination_matches_the_typed_pattern() {
        use Cue::{Play, Rest, Reverse};
        let tokens = ["A", "~A", "B", "~B", "D", "~D", "."];
        let cues = [
            Play('A'),
            Reverse('A'),
            Play('B'),
            Reverse('B'),
            Play('D'),
            Reverse('D'),
            Rest,
        ];
        let bank = kit();
        for mut n in 0..tokens.len().pow(4) {
            let choices: [usize; 4] = std::array::from_fn(|_| {
                let index = n % tokens.len();
                n /= tokens.len();
                index
            });
            let text = choices.map(|i| tokens[i]).join(" ");
            let typed = bank.steps(choices.map(|i| cues[i])).unwrap();
            assert_eq!(bank.pattern(&text).unwrap(), typed, "{text}");
        }
    }

    #[test]
    fn named_steps_follow_slots_across_loops() {
        use Cue::{Play, Rest, Reverse};
        for block in [127, 128, 512, 96_000, 192_000] {
            let kit = kit();
            let pattern = kit.pattern("A ~B . D").unwrap();
            let typed = kit
                .steps([Play('A'), Reverse('B'), Rest, Play('D')])
                .unwrap();
            assert_eq!(pattern, typed);
            let (kit, rhythm) = kit.prepare(pattern, ms(500)).unwrap();
            let log = trace(kit, rhythm, 192_000, block, 0, |_| 0).unwrap();
            assert_eq!(
                log.iter()
                    .map(|p| (p.frame, p.name, p.reversed))
                    .collect::<Vec<_>>(),
                [
                    (0, "A", false),
                    (24_000, "B", true),
                    (72_000, "D", false),
                    (96_000, "A", false),
                    (120_000, "B", true),
                    (168_000, "D", false)
                ]
            );
        }
    }

    #[test]
    fn track_turns_around_the_complete_sequence_without_flipping_samples() {
        for block in [1, 47, 128, 1024] {
            let bank = kit();
            let phrase = bank.pattern("A ~B .").unwrap().repeat(2).unwrap();
            let (bank, rhythm) = bank
                .prepare_track(phrase, ms(1), Loop::Times(2), LoopMode::PingPong)
                .unwrap();
            // A ~B . A ~B . | ~B A . ~B の後に A へ戻る。
            let log = trace(bank, rhythm, 1200, block, 24, |_| -24).unwrap();
            let expected: Vec<_> = [0, 1, 3, 4, 6, 7, 9, 10, 11, 13, 14, 16, 17, 19u64]
                .into_iter()
                .map(|i| {
                    let reverse = matches!(i % 10, 1 | 4 | 6 | 9);
                    (
                        (i * 48).saturating_sub(24),
                        if reverse { "B" } else { "A" },
                        reverse,
                    )
                })
                .collect();
            assert_eq!(
                log.iter()
                    .map(|p| (p.frame, p.name, p.reversed))
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[test]
    fn short_and_open_loops_keep_their_boundaries() {
        for (text, expected) in [("A", "AAAAAA"), ("A B", "ABABAB"), ("A B D", "ABDBAB")] {
            let bank = kit();
            let open = bank
                .pattern(text)
                .unwrap()
                .looped(Loop::Forever, LoopMode::PingPong)
                .unwrap();
            let (bank, rhythm) = bank.prepare(open, ms(1)).unwrap();
            let log = trace(bank, rhythm, 6 * 48, 71, 0, |_| 0).unwrap();
            assert_eq!(log.iter().map(|p| p.name).collect::<String>(), expected);
        }
        let open = kit()
            .pattern("A")
            .unwrap()
            .looped(Loop::Forever, LoopMode::Forward)
            .unwrap();
        assert!(kit()
            .prepare_track(open, ms(1), Loop::Forever, LoopMode::PingPong)
            .is_err());
        let long = kit().pattern("A").unwrap().repeat(u64::MAX).unwrap();
        assert!(long.looped(Loop::Times(1), LoopMode::PingPong).is_err());
    }

    #[test]
    fn direction_belongs_to_the_hit_even_after_reordering() {
        let kit = kit();
        let pattern = kit.pattern("B ~B . D").unwrap();
        let (kit, rhythm) = kit.prepare(pattern, ms(5)).unwrap();
        let rhythm = rhythm.map_hits(|mut hit| {
            hit.velocity = 0.4;
            hit
        });
        // 先頭の B を休符の位置まで遅らせる。全体の反転と ~B は打ち消し合う。
        let log = trace(kit.reverse(), rhythm, 960, 127, 0, |t| {
            if t == 0 {
                480
            } else {
                0
            }
        })
        .unwrap();
        assert_eq!(
            log.iter()
                .map(|p| (p.frame, p.name, p.reversed))
                .collect::<Vec<_>>(),
            [(240, "B", false), (480, "B", true), (720, "D", true)]
        );
        assert!(log.iter().all(|p| p.level == 0.4));
    }

    #[test]
    fn layered_cue_shares_state_but_not_direction() {
        let mut calls = Vec::new();
        let alternating = tone_fn(|ctx| {
            calls.push(ctx.frame);
            ctx.play(if calls.len() % 2 == 1 {
                &Sample("first")
            } else {
                &Sample("second")
            });
        });
        let kit = Kit::new([('B', alternating.layer(Sample("extra").reverse()))]).unwrap();
        let pattern = kit.pattern("~B . B").unwrap().repeat(1).unwrap();
        let (kit, rhythm) = kit.prepare(pattern, ms(5)).unwrap();
        let log = trace(kit, rhythm, 960, 127, 0, |_| 0).unwrap();
        assert_eq!(calls, [0, 480]);
        assert_eq!(
            log.iter().map(|p| (p.name, p.reversed)).collect::<Vec<_>>(),
            [
                ("first", true),
                ("extra", false),
                ("second", false),
                ("extra", true)
            ]
        );
    }

    #[test]
    fn validate_cues_before_playback() {
        assert!(Kit::new([('A', Sample("1")), ('A', Sample("2"))]).is_err());
        let kit = kit();
        for bad in ["", "   ", "A ~", "A ~.", "~~B", "A B\tD", "C", "A ~C"] {
            assert!(kit.pattern(bad).is_err(), "{bad:?}");
        }
        assert_eq!(kit.pattern("Z ~.").unwrap_err(), "step 0: unknown key Z");
        assert_eq!(
            kit.pattern(" A   ~. Z").unwrap_err(),
            "step 1: invalid token \"~.\""
        );
        let silent = kit.pattern(" .  . ").unwrap();
        let (kit, rhythm) = kit.prepare(silent, ms(1)).unwrap();
        assert!(trace(kit, rhythm, 960, 128, 0, |_| 0).unwrap().is_empty());
    }

    #[test]
    fn validate_the_destination_kit_before_any_triggers() {
        let pattern = kit().pattern("A . ~B").unwrap();
        let mut calls = 0;
        let other = Kit::new([('A', tone_fn(|_| calls += 1))]).unwrap();
        assert_eq!(
            other.prepare(pattern, ms(500)).err().as_deref(),
            Some("step 2: unknown key B")
        );
        assert_eq!(calls, 0);

        let pattern = kit().pattern("A . ~B").unwrap();
        let other = Kit::new([('B', Sample("new B")), ('A', Sample("new A"))]).unwrap();
        let (other, steps) = other.prepare(pattern, ms(1)).unwrap();
        let log = trace(other, steps, 144, 32, 0, |_| 0).unwrap();
        assert_eq!(
            (log[0].name, log[1].name, log[1].reversed),
            ("new A", "new B", true)
        );
    }

    #[test]
    fn finite_pattern_never_borrows_the_next_cycle() {
        for block in [1, 127, 256, 192_000] {
            let pattern = kit().pattern("A ~B . D").unwrap().repeat(2).unwrap();
            let (bank, rhythm) = kit().prepare(pattern, ms(500)).unwrap();
            let log = trace(bank, rhythm, 192_000, block, 240, |_| -240).unwrap();
            assert_eq!(
                log.iter().map(|p| p.frame).collect::<Vec<_>>(),
                [0, 23_760, 71_760, 95_760, 119_760, 167_760]
            );
        }
        assert!(kit().pattern("A").unwrap().repeat(0).is_err());
        assert!(kit().pattern("A .").unwrap().repeat(u64::MAX).is_err());
        assert!(kit().prepare(kit().pattern("A").unwrap(), ms(0)).is_err());
    }

    #[test]
    fn finishing_does_not_compute_another_horizon() {
        let empty = generate(|_| None);
        let log = trace(Sample("a"), empty, u64::MAX, u64::MAX / 2, 2, |_| 0).unwrap();
        assert!(log.is_empty());
    }

    #[test]
    fn scoped_modifiers() {
        let pair = Sample("a").gain(0.5).unwrap().reverse().layer(Sample("b"));
        let tone = pair.gain(0.8).unwrap().reverse();
        let rhythm = generate(|_| Some(Step::hit(ms(100))));
        let log = trace(tone, rhythm, 4800, 128, 0, |_| 0).unwrap();
        assert_eq!(
            log,
            [
                Play {
                    frame: 0,
                    step_end: 4800,
                    tail: Tail::Natural,
                    name: "a",
                    level: 0.4,
                    reversed: false
                },
                Play {
                    frame: 0,
                    step_end: 4800,
                    tail: Tail::Natural,
                    name: "b",
                    level: 0.8,
                    reversed: true
                },
            ]
        );
    }

    #[test]
    fn shifted_hits_keep_their_own_deadlines() {
        for block in [1, 128, 10_000] {
            let rhythm = generate(|s| match s.index {
                0 => Some(Step::hit(ms(10))),
                1 => Some(Step::hit(ms(20))),
                _ => None,
            });
            let pair = Sample("free")
                .tail(Tail::Natural)
                .layer(Sample("short"))
                .tail(Tail::Fade(ms(8), Ease::Linear));
            // 2 音目を前倒し。1 音目はちょうど元の Step 終端まで遅らせる。
            let log = trace(pair, rhythm, 2_000, block, 120, |t| {
                if t == 0 {
                    480
                } else {
                    -120
                }
            })
            .unwrap();
            assert_eq!(log.len(), 3);
            assert_eq!(
                (log[0].frame, log[0].step_end, log[0].tail),
                (360, 1440, Tail::Natural)
            );
            assert_eq!(
                (log[1].frame, log[1].step_end, log[1].tail),
                (360, 1440, Tail::Fade(ms(8), Ease::Linear))
            );
            assert_eq!(
                (log[2].frame, log[2].step_end, log[2].tail),
                (480, 480, Tail::Natural)
            );
        }
    }

    #[test]
    fn early_hit_is_independent_of_block_size() {
        for block in [128, 256, 512, 1024, 96000] {
            let s = generate(|step| match step.index {
                0 => Some(Step::rest(ms(125))),
                1 => Some(Step::hit(ms(125))),
                _ => None,
            });
            let log = trace(Sample("a"), s, 6000, block, 240, |_| -240).unwrap();
            assert_eq!(log.len(), 1);
            assert_eq!(log[0].frame, 5760);
        }
    }

    #[test]
    fn rest_advances_sequence_only() {
        let mut count = 0;
        let tone = tone_fn(move |ctx| {
            count = (count + 1) % 3;
            ctx.play(&Sample(if count == 0 { "hard" } else { "soft" }));
        });
        let mut mapped = 0;
        let rhythm = generate(|step| match step.index {
            1 => Some(Step::rest(ms(300))),
            0 | 2 | 3 => Some(Step::hit(ms(300))),
            _ => None,
        })
        .map_hits(|mut hit| {
            mapped += 1;
            hit.velocity *= 0.5;
            hit
        });
        let log = trace(tone, rhythm, 96_000, 128, 0, |_| 0).unwrap();
        assert_eq!(mapped, 3);
        assert_eq!(
            log.iter().map(|p| (p.frame, p.name)).collect::<Vec<_>>(),
            [(0, "soft"), (28_800, "soft"), (43_200, "hard")]
        );
        assert!(log.iter().all(|play| play.level == 0.5));
    }

    #[test]
    fn equal_times_keep_generation_order() {
        let rhythm = generate(|step| {
            (step.index < 2).then(|| Step {
                hit: Some(Hit::plain(if step.index == 0 { 0.8 } else { 0.2 })),
                advance: ms(5),
            })
        });
        let log = trace(Sample("a"), rhythm, 600, 128, 0, |t| 240 - t as i64).unwrap();
        assert_eq!(
            log.iter().map(|p| (p.frame, p.level)).collect::<Vec<_>>(),
            [(240, 0.8), (240, 0.2)]
        );
    }

    #[test]
    fn order_before_trigger() {
        for block in [128, 256, 512, 1024] {
            let mut n = 0;
            let tone = tone_fn(move |ctx| {
                n += 1;
                ctx.play(&Sample(if n == 3 { "hard" } else { "soft" }));
            });
            let s = generate(|step| (step.index < 3).then(|| Step::hit(ms(5))));
            let log = trace(tone, s, 720, block, 240, |t| match t {
                240 => 240,
                480 => -240,
                _ => 0,
            })
            .unwrap();
            assert_eq!(
                log.iter().map(|p| (p.frame, p.name)).collect::<Vec<_>>(),
                [(0, "soft"), (240, "soft"), (480, "hard")]
            );
        }
    }

    #[test]
    fn zero_advance_is_an_error() {
        let s = generate(|_| Some(Step::rest(ms(0))));
        assert_eq!(
            trace(Sample("a"), s, 100, 64, 0, |_| 0),
            Err("zero advance")
        );
    }

    #[test]
    fn layer_isolates_custom_tones() {
        let left = tone_fn(|ctx| {
            ctx.gain = 0.25;
            ctx.reversed = true;
            ctx.play(&Sample("left"));
        });
        let rhythm = generate(|_| Some(Step::hit(ms(1))));
        let log = trace(left.layer(Sample("right")), rhythm, 48, 48, 0, |_| 0).unwrap();
        assert_eq!((log[0].level, log[0].reversed), (0.25, true));
        assert_eq!((log[1].level, log[1].reversed), (1.0, false));
    }

    #[test]
    fn invalid_velocity_and_gain_are_rejected() {
        for velocity in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
            let rhythm = generate(|_| Some(Step::hit(ms(1)))).map_hits(|_| Hit::plain(velocity));
            assert_eq!(
                trace(Sample("a"), rhythm, 48, 48, 0, |_| 0),
                Err("invalid velocity")
            );
        }
        let tone = Sample("a").gain(f32::MAX).unwrap().gain(2.0).unwrap();
        let rhythm = generate(|_| Some(Step::hit(ms(1))));
        assert_eq!(trace(tone, rhythm, 48, 48, 0, |_| 0), Err("invalid gain"));
    }

    #[test]
    fn early_hits_clamp_to_zero_and_end_is_exclusive() {
        // 0, 240, 480, 720 を 240 フレーム前倒し。補正後 480 は対象外。
        for block in [1, 127, 240, 480, 1000] {
            let rhythm = generate(|_| Some(Step::hit(ms(5))));
            let log = trace(Sample("a"), rhythm, 480, block, 240, |_| -240).unwrap();
            assert_eq!(log.iter().map(|p| p.frame).collect::<Vec<_>>(), [0, 0, 240]);
        }
    }

    #[test]
    fn delayed_hits_survive_sequence_end() {
        let mut finished = false;
        let rhythm = generate(|s| {
            assert!(!finished, "None を返した列の再呼び出し");
            finished = s.index == 2;
            (!finished).then(|| Step::hit(ms(1)))
        });
        let log = trace(Sample("a"), rhythm, 288, 48, 0, |_| 240).unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].frame, 240);
    }

    #[test]
    fn invalid_block_or_lookahead_is_an_error() {
        let run = |block, early, shift| {
            let rhythm = generate(|_| Some(Step::hit(ms(1))));
            trace(Sample("a"), rhythm, 48, block, early, |_| shift)
        };
        assert_eq!(run(0, 0, 0), Err("empty block"));
        assert_eq!(run(48, 239, -240), Err("lookahead exceeded"));
        assert_eq!(run(48, 240, i64::MIN), Err("lookahead exceeded"));
        assert_eq!(run(48, u64::MAX, 0), Err("time overflow"));
    }
}
