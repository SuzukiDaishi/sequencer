//! cargo run --release -p sequencer --example load
//! 32 音を重ね、256 フレームごとに BPM を変更する。機器を開かずに処理時間と確保回数を測る。
//! この実行ファイルだけで標準アロケータの呼び出しを数える。
use sequencer::prelude::*;
use std::{
    alloc::{GlobalAlloc, Layout as Allocation, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    time::{Duration, Instant},
};
struct Counting;
static ALLOC: AtomicUsize = AtomicUsize::new(0);
static FREE: AtomicUsize = AtomicUsize::new(0);
#[global_allocator]
static HEAP: Counting = Counting;
// SAFETY: 引数と戻り値は System にそのまま渡し、カウンタの更新は確保を行わない。
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Allocation) -> *mut u8 {
        ALLOC.fetch_add(1, Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Allocation) {
        FREE.fetch_add(1, Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}
fn main() -> sequencer::Result<()> {
    const N: usize = 256;
    const BLOCKS: usize = 750;
    let mut song = Sequencer::new(48000, 120.)?;
    let note = Sample::mono(vec![0.025; N * 15], 48000)?;
    // 同じ波形を共有。各発音を 15 ブロックごとに入れ替える。
    for _ in 0..32 {
        song.track(
            note.clone(),
            generate(|_| Some(Step::hit(Time::Frames((N * 15) as u64)))),
        )?;
    }
    let (ctl, mut engine) = song.prepare(32)?;
    let mut out = [0.; N];
    let mut times = [Duration::ZERO; BLOCKS];
    ctl.start()?;
    let start = ALLOC.load(Relaxed);
    let freed = FREE.load(Relaxed);
    for (i, elapsed) in times.iter_mut().enumerate() {
        ctl.set_tempo(80. + (i % 80) as f64, Apply::Now)?;
        let t = Instant::now();
        engine.render(&mut out)?;
        *elapsed = t.elapsed();
        assert!(out.iter().all(|v| (*v - 0.8).abs() < 1e-6));
        while ctl.next_event().is_some() {}
    }
    let allocations = ALLOC.load(Relaxed) - start;
    let frees = FREE.load(Relaxed) - freed;
    times.sort_unstable();
    println!("32 音 × {BLOCKS} ブロック、1 ブロック {N} フレーム");
    println!(
        "確保 {allocations} 回、解放 {frees} 回、発音の取りこぼし {} 件",
        engine.dropped_voices()
    );
    println!(
        "中央値 {:?}、99% 点 {:?}、最大 {:?}、音声時間 {:.2} ms",
        times[BLOCKS / 2],
        times[BLOCKS * 99 / 100],
        times[BLOCKS - 1],
        N as f64 / 48.
    );
    let budget = Duration::from_secs_f64(N as f64 / 48_000.);
    let late = times.iter().filter(|&&elapsed| elapsed > budget).count();
    println!("実時間の目安を超えたブロック {late} / {BLOCKS}");
    assert_eq!((allocations, frees, engine.dropped_voices()), (0, 0, 0));
    Ok(())
}
