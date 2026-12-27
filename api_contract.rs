//! 第 7 章の API を試すための独立した教材。音声の代わりに発音記録を出力する。
//! rustc --edition=2021 api_contract.rs -o demo && ./demo
//! rustc --edition=2021 --test api_contract.rs -o checks && ./checks
//! 時刻は 48 kHz・整数ミリ秒限定。Vec を使うオフライン検証用で、実時間処理用ではない。

#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    velocity: f32,
}

#[derive(Clone, Copy)]
struct Sample(&'static str);

#[derive(Debug, PartialEq)]
struct Play {
    frame: u64,
    name: &'static str,
    level: f32,
    reversed: bool,
}

struct TriggerContext<'a> {
    frame: u64,
    hit: Hit,
    gain: f32,
    reversed: bool,
    log: &'a mut Vec<Play>,
}

impl TriggerContext<'_> {
    fn play(&mut self, sample: &Sample) {
        self.log.push(Play {
            frame: self.frame,
            name: sample.0,
            level: self.hit.velocity * self.gain,
            reversed: self.reversed,
        });
    }

    // 親を変更せず、出力だけを共有した子のコンテキストを作る。
    fn with_gain(&mut self, gain: f32, f: impl FnOnce(&mut TriggerContext<'_>)) {
        f(&mut TriggerContext {
            gain: self.gain * gain,
            log: &mut *self.log,
            ..*self
        });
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
            self.trigger(&mut TriggerContext {
                reversed: !ctx.reversed,
                log: &mut *ctx.log,
                ..*ctx
            });
        })
    }

    fn layer(mut self, mut other: impl Tone) -> impl Tone {
        tone_fn(move |ctx| {
            self.trigger(ctx);
            other.trigger(ctx);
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

#[derive(Clone, Copy)]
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
            hit: Some(Hit { velocity: 1.0 }),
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

// 一度だけ生成した候補を、確定時刻の順に Tone へ渡す。
// shift はテスト用の時刻補正。earliest は最大の前倒し幅（フレーム単位）。
fn trace(
    mut tone: impl Tone,
    mut rhythm: impl Sequence,
    end: u64,
    block: u64,
    earliest: u64,
    mut shift: impl FnMut(u64) -> u64,
) -> Result<Vec<Play>, &'static str> {
    let mut log = Vec::new();
    let mut pending = Vec::new();
    let (mut start, mut next, mut index) = (0u64, 0u64, 0);
    let mut finished = false;
    if block == 0 {
        return Err("empty block");
    }
    while start < end {
        let stop = start.saturating_add(block).min(end);
        while !finished && next < stop.saturating_add(earliest) {
            let Some(step) = rhythm.next_step(StepContext { index }) else {
                finished = true;
                break;
            };
            let frames = u64::from(step.advance.0) * 48;
            if frames == 0 {
                return Err("zero advance");
            }
            if let Some(hit) = step.hit {
                let frame = shift(next);
                if frame < next.saturating_sub(earliest) {
                    return Err("lookahead exceeded");
                }
                pending.push((frame, hit));
            }
            next = next.checked_add(frames).ok_or("time overflow")?;
            index += 1;
        }
        pending.sort_by_key(|&(frame, _)| frame);
        let count = pending.partition_point(|&(frame, _)| frame < stop);
        for (frame, hit) in pending.drain(..count) {
            assert!(frame >= start);
            tone.trigger(&mut TriggerContext {
                frame,
                hit,
                gain: 1.0,
                reversed: false,
                log: &mut log,
            });
        }
        start = stop;
    }
    Ok(log)
}

fn main() -> Result<(), &'static str> {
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

    for play in trace(tone, rhythm, 57_600, 128, 0, |t| t)? {
        println!("{} ms: {} ({})", play.frame / 48, play.name, play.level);
    }

    // 異種の Tone を初期化時にまとめる。加工は左の枝だけに適用。
    let [a, b] = [Sample("a").reverse().boxed(), Sample("b").boxed()];
    let pair = a.layer(b);
    let once = generate(|_| Some(Step::hit(ms(100)))).map_hits(|mut hit| {
        hit.velocity *= 0.8;
        hit
    });
    println!("{:?}", trace(pair, once, 4800, 256, 0, |t| t)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_modifiers() {
        let pair = Sample("a").gain(0.5).unwrap().reverse().layer(Sample("b"));
        let tone = pair.gain(0.8).unwrap().reverse();
        let rhythm = generate(|_| Some(Step::hit(ms(100))));
        let log = trace(tone, rhythm, 4800, 128, 0, |t| t).unwrap();
        assert_eq!(
            log,
            [
                Play {
                    frame: 0,
                    name: "a",
                    level: 0.4,
                    reversed: false
                },
                Play {
                    frame: 0,
                    name: "b",
                    level: 0.8,
                    reversed: true
                },
            ]
        );
    }

    #[test]
    fn early_hit_is_independent_of_block_size() {
        for block in [128, 256, 512, 1024, 96000] {
            let s = generate(|step| match step.index {
                0 => Some(Step::rest(ms(125))),
                1 => Some(Step::hit(ms(125))),
                _ => None,
            });
            let log = trace(Sample("a"), s, 6000, block, 240, |t| t - 240).unwrap();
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
        let log = trace(tone, rhythm, 96_000, 128, 0, |t| t).unwrap();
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
                hit: Some(Hit {
                    velocity: if step.index == 0 { 0.8 } else { 0.2 },
                }),
                advance: ms(5),
            })
        });
        let log = trace(Sample("a"), rhythm, 600, 128, 0, |_| 240).unwrap();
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
                240 => 480,
                480 => 240,
                _ => t,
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
            trace(Sample("a"), s, 100, 64, 0, |t| t),
            Err("zero advance")
        );
    }
}
