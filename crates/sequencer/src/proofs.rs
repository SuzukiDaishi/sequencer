//! 本体の関数を直接検証する。指定のない整数は型の全域。
use crate::{
    arrangement::Reservation, sequence::LoopPlan, transport::shifted_frame, voice::source_index, *,
};

#[kani::proof]
fn shifted_frame_keeps_boundaries() {
    let (t, shift): (u64, i64) = kani::any();
    let exact = i128::from(t) + i128::from(shift);
    let result = shifted_frame(t, shift);
    assert_eq!(
        result.as_ref().ok().copied(),
        u64::try_from(exact.max(0)).ok()
    );
    kani::cover!(shift == i64::MIN && result == Ok(0), "clamp before zero");
}
#[kani::proof]
fn delayed_hit_belongs_to_exactly_one_block() {
    let (t, d, b, end): (u64, i64, u64, u64) = kani::any();
    kani::assume(b > 0 && b < end);
    if let Ok(at) = shifted_frame(t, d) {
        let left = at < b;
        let right = at >= b && at < end;
        assert_eq!(left || right, at < end);
        assert!(!(left && right));
        kani::cover!(at == b && right, "first frame of right block");
    }
}
#[kani::proof]
fn reverse_twice_preserves_every_frame() {
    let (n, i): (usize, usize) = kani::any();
    let r = source_index(i, n, true);
    assert_eq!(r.is_some(), i < n);
    if let Some(j) = r {
        assert!(j < n);
        assert_eq!(source_index(j, n, true), Some(i));
        kani::cover!(n == 1 && i == 0, "one-frame clip");
    }
}
#[kani::proof]
fn layout_widths_cannot_wrap() {
    let frames: usize = kani::any();
    fn check(layout: Layout, n: u128, frames: usize) {
        let expected = u128::try_from(frames).unwrap() * n;
        assert_eq!(
            layout.samples_for(frames).ok(),
            usize::try_from(expected).ok()
        );
    }
    check(Layout::Surround51Side, 6, frames);
    check(Layout::Surround52, 7, frames);
    check(Layout::Surround512Front, 8, frames);
    check(Layout::Surround714, 12, frames);
    check(Layout::Surround222, 24, frames);
}
#[kani::proof]
fn ping_pong_turns_once() {
    let (n, i): (u64, u64) = kani::any();
    let p = LoopPlan::new(n, Loop::Forever, LoopMode::PingPong);
    if let Ok(p) = p {
        kani::assume(i < p.period);
        let k = p.position(i).unwrap();
        assert!(k < n);
        assert_eq!(k == 0, i == 0);
        assert_eq!(k == n - 1, i == n - 1);
        let j = p
            .position(if i + 1 == p.period { 0 } else { i + 1 })
            .unwrap();
        assert_eq!(j.abs_diff(k), u64::from(n > 1));
        kani::cover!(n > 2 && k == n - 1 && j == n - 2, "turn without duplicate");
    } else {
        assert!(n == 0 || (n - 1) > u64::MAX / 2)
    }
}
#[kani::proof]
#[kani::solver(kissat)]
fn repeat_length_is_checked() {
    let (n, times): (u64, u64) = kani::any();
    let p = LoopPlan::new(n, Loop::Times(times), LoopMode::Forward);
    let product = (n as u128) * (times as u128);
    assert_eq!(
        p.ok().and_then(|l| l.limit),
        u64::try_from(product).ok().filter(|v| *v > 0)
    );
}
#[kani::proof]
fn rest_does_not_consume_an_accent() {
    let (i, rest): (u64, bool) = kani::any();
    let mut calls = 0;
    let step = generate(|s| {
        assert_eq!(s.index, i);
        Some(if rest {
            Step::rest(ms(10))
        } else {
            Step::hit(ms(10))
        })
    })
    .map_hits(|h| {
        calls += 1;
        h
    })
    .next_step(StepContext { index: i })
    .unwrap();
    assert_eq!(step.hit.is_none(), rest);
    assert_eq!(calls, if rest { 0 } else { 1 });
}
#[kani::proof]
fn latest_state_wins_and_commits_once() {
    let (a, b, ready): (usize, usize, bool) = kani::any();
    let mut r = Reservation::default();
    r.request(a, 2.);
    r.request(b, 4.);
    let expected = if b == 0 {
        None
    } else if a == b {
        Some((b, 2.))
    } else {
        Some((b, 4.))
    };
    assert_eq!(r.pending, expected);
    let first = r.commit(ready);
    assert_eq!(first, (ready && b != 0).then_some(b));
    assert!(r.commit(ready).is_none());
    kani::cover!(a != 0 && b == 0 && ready, "cancel exactly at boundary");
    kani::cover!(
        a == b && a != 0 && first.is_some(),
        "re-send does not defer"
    );
}

// 任意の横遷移 1 回。日時が表現できないときも過去へ巻き戻らない。
#[kani::proof]
fn horizontal_fade_deadline() {
    let (at, duration): (u64, u64) = kani::any();
    let end = arrangement::fade_end(at, duration);
    assert!(end >= at);
    assert_eq!(
        end as u128,
        (at as u128 + duration as u128).min(u64::MAX as u128)
    );
    kani::cover!(duration == 0 && at == end, "instant transition");
    kani::cover!(
        at < u64::MAX && duration > u64::MAX - at && end == u64::MAX,
        "saturating fade"
    );
}

#[kani::proof]
fn cancelled_state_never_reappears() {
    let (a, b, c): (usize, usize, usize) = kani::any();
    let mut r = Reservation {
        current: a,
        pending: None,
    };
    r.request(b, 1.);
    assert!(r.commit(false).is_none());
    r.request(a, 2.);
    assert!(r.commit(true).is_none());
    r.request(c, 3.);
    assert_eq!(r.commit(true), (a != c).then_some(c));
    assert_eq!(r.current, c);
    assert!(r.commit(true).is_none());
    kani::cover!(a != b && b != c && a != c, "replacement after cancellation");
}
