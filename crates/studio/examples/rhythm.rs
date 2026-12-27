//! cargo run --release -p studio --example rhythm -- rhythm.wav
//! 追加の素材は不要。デモと同じ Rust 製の打音を切り出して 2 小節を作る。
use sequencer::prelude::*;
use sequencer_dsp::{Edit, Wave};
use studio::{demo_wave, percussion, RATE};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "rhythm.wav".into());

    // 1. 2 秒のモノラル PCM を借りる。インデックスは秒数でなくフレーム数。
    let pcm = demo_wave();
    let source = Wave::new(&pcm, RATE, 1)?;
    let boundaries = source.equal(8)?;
    let extract = |i: usize| -> Result<Sample, Box<dyn std::error::Error>> {
        let segment = source.slice(boundaries[i]..boundaries[i + 1])?;
        // 末尾 5 ms を滑らかに落とす。元の PCM は変更しない。
        let edited = segment.edit(&Edit {
            fade_out: (RATE / 200) as usize,
            ..Edit::default()
        })?;
        Ok(Sample::mono(edited, RATE)?)
    };

    // 2. 文字と音を対応させる。~ はその一音の逆再生、. は休符。
    let kit = Kit::new([('A', extract(0)?), ('B', extract(2)?), ('D', extract(4)?)])?;
    let first = kit.pattern("A ~B . D")?;
    // 2 小節目は最後の 1 拍だけ 3 連にする。小節全体の長さは変わらない。
    let fill = first.clone().subdivide_range(3..4, kit.pattern("D D B")?)?;
    let mut song = Sequencer::new(RATE, 120.0)?;
    let drums = song.track(kit, first.then(fill)?)?;

    // 3. 別のトラックを重ねる。折り返しと個別テンポをこの列だけに適用。
    let hat = Sample::mono(percussion(2), RATE)?.gain(0.55)?;
    let hats = song.track(hat, "x.x.xxx.")?;
    song.set_track_loop_with(hats, Loop::Forever, LoopMode::PingPong)?;
    song.set_track_tempo(hats, Tempo::Bpm(135.0))?;
    song.set(song.master_gain(), 0.75)?;

    // 4. ミックスとドラム単独の波形を同じ時間軸で受け取る。
    let rendered = song.render_bars_to(2, Tracks::only([drums]).with_mix())?;
    let stem = rendered.stem(drums).ok_or("ドラムの出力がありません")?;
    println!("ドラムは {} フレーム、{} Hz", stem.len(), RATE);
    let mix = Sample::mono(rendered.mix.ok_or("ミックスがありません")?, RATE)?;
    std::fs::write(&path, mix.wav16()?)?;
    println!("保存しました  {path}");
    Ok(())
}
