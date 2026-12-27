//! cargo run --release -p studio --example scenes -- scenes.wav
//! 1 本の共通トラックを鳴らしたまま探索、警戒、戦闘を行き来する。
use sequencer::prelude::*;
use studio::{percussion, RATE};

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Scene {
    Explore,
    Alert,
    Battle,
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use Scene::*;
    let mut song = Sequencer::new(RATE, 120.)?;
    let drum = |n| Sample::mono(percussion(n), RATE);
    // セクションに含めない音は、曲の切り替え後も同じ位置から続く。
    song.track(drum(2)?.gain(0.45)?, "x.x.x.xx")?;
    let bell = song.track(drum(7)?, "x..x..x.")?;
    let tom = song.track(drum(6)?, "x...x.xx")?;
    let kick = song.track(drum(0)?, "x..xx.x.")?;
    let snare = song.track(drum(1)?, "..x...xx")?;
    let field = song.section([bell, tom])?;
    let combat = song.section([kick, snare])?;
    let (request, state) = song.state(Explore);
    let plan = Arrangement::new([
        (Explore, field.mix().gain(tom, 0.)),
        (Alert, field.mix()),
        (Battle, combat.mix()),
    ])
    .vertical(Apply::NextBeat, ms(250), Ease::SmoothStep)
    .horizontal(Apply::NextBar, ms(250), Ease::SmoothStep);
    let status = song.arrange(state, plan)?;
    // 要求は曲頭からのフレーム位置。実際の開始は次の拍・小節に揃う。
    request.set_at(36_000, Alert)?;
    request.set_at(158_000, Battle)?;
    request.set_at(350_000, Explore)?;
    let mut pcm = vec![0.; song.frames_for_bars(5)?];
    let (control, mut engine) = song.prepare(32)?;
    control.start()?;
    // コールバックの長さが小節を割り切れなくても最後まで処理できる。
    for block in pcm.chunks_mut(700) {
        engine.render(block)?;
        while let Some(event) = control.next_event() {
            if event.kind == sequencer::EventKind::Transition {
                println!(
                    "{:.3} 秒　{:?}",
                    event.frame as f64 / RATE as f64,
                    status.current()
                );
            }
        }
    }
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "scenes.wav".into());
    std::fs::write(output, Sample::mono(pcm, RATE)?.wav16()?)?;
    Ok(())
}
