//! docs/api_contract.rs が cfg(kani) のときだけ読み込む。
//! 反例を探す範囲は各引数の型全体。領域を絞る箇所には前提を明記する。
use super::*;

#[kani::proof]
#[kani::solver(kissat)]
fn subdivision_boundaries_keep_the_beat() {
    // 試聴の 120 BPM・16 マス。選択幅と子の数は独立、休符も同じ幅。
    let (width, count, i): (u64, u64, u64) = kani::any();
    kani::assume((1..=16).contains(&width) && (1..=16).contains(&count) && i < count);
    let span = width * 6_000;
    let start = split_boundary(span, count, i).unwrap();
    let end = split_boundary(span, count, i + 1).unwrap();
    assert!(start < end && end <= span);
    assert_eq!(start == 0, i == 0);
    assert_eq!(end == span, i + 1 == count);
    assert!(2 * (end * count).abs_diff(span * (i + 1)) <= count);
    kani::cover!(
        width == 4 && count == 7 && end - start == 3429,
        "non-integral septuplet"
    );
}

#[kani::proof]
#[kani::unwind(4)]
fn subdivisions_are_disjoint_and_use_original_indices() {
    // 先に 1 区間を追加した 16 マスの譜面。2 区間目は usize 全域から選ぶ。
    // 配列から一括で Vec に移し、挿入済みの 1 区間だけを探索・集計する。
    let (a, b, c, d): (usize, usize, usize, usize) = kani::any();
    kani::assume(a < b && b <= 16);
    let pattern = Pattern::new(Vec::from([None; 16]))
        .subdivide_range(a..b, Pattern::new(Vec::from([None; 3])))
        .unwrap();
    let result = pattern.subdivision_index(&(c..d));
    let ok = c < d && d <= 16 && (d <= a || b <= c);
    assert_eq!(result.ok(), ok.then_some(usize::from(c >= b)));
    assert_eq!(pattern.expanded_len(), Ok(16 - (b - a) + 3));
    kani::cover!(b == c && result == Ok(1), "adjacent ranges");
}

#[kani::proof]
#[kani::solver(kissat)]
fn shift_matches_signed_time() {
    let (next, delta, early, end): (u64, i64, u64, u64) = kani::any();
    // 仕様は符号付きの広い型で書く。i64::MIN の絶対値も表せる。
    let time = i128::from(next) + i128::from(delta);
    let actual = scheduled_frame(next, delta, early, end);
    kani::cover!(
        delta == i64::MIN && actual == Ok(Some(0)),
        "largest advance clamps to zero"
    );
    kani::cover!(
        time == i128::from(end) && actual == Ok(None),
        "exclusive end"
    );
    if i128::from(delta) < -i128::from(early) || time > i128::from(u64::MAX) {
        assert!(actual.is_err());
    } else if time.max(0) >= i128::from(end) {
        assert_eq!(actual, Ok(None));
    } else {
        assert_eq!(actual, Ok(Some(time.max(0) as u64)));
    }
}

#[kani::proof]
fn window_advances_without_wrapping() {
    let (start, block, end, early): (u64, u64, u64, u64) = kani::any();
    // trace の外側のループに入る条件。
    kani::assume(start < end && block > 0);
    let width = block.min(end - start);
    let expected = start + width;
    let horizon = u128::from(expected) + u128::from(early);
    match window(start, block, end, early) {
        Ok((stop, until)) => {
            assert!(start < stop && stop <= end);
            assert_eq!(stop, expected);
            assert_eq!(u128::from(until), horizon);
        }
        Err(_) => assert!(horizon > u128::from(u64::MAX)),
    }
}

#[kani::proof]
fn unexamined_hits_cannot_land_in_the_closed_prefix() {
    let (start, block, end, early, next, delta): (u64, u64, u64, u64, u64, i64) = kani::any();
    kani::assume(start < end && block > 0);
    if let Ok((stop, horizon)) = window(start, block, end, early) {
        if let Ok(Some(frame)) = scheduled_frame(next, delta, early, end) {
            // 次の区間では start = stop。すでに出力した範囲には戻らない。
            kani::cover!(next == horizon && frame == stop, "tight lookahead bound");
            if next >= horizon {
                assert!(frame >= stop);
            }
        }
    }
}

#[kani::proof]
#[kani::solver(kissat)]
fn advancing_preserves_clock_invariant() {
    let (next, index, frames): (u64, u64, u64) = kani::any();
    // (0, 0) から始まり、休符も含めて各マスで維持する帰納的不変条件。
    kani::assume(index <= next);
    // 連符の幅には 1 ms (48 フレーム) の倍数でない値も含まれる。
    let expected = u128::from(next) + u128::from(frames);
    let result = advance(next, index, frames);
    if frames == 0 || expected > u128::from(u64::MAX) {
        assert!(result.is_err());
    } else {
        let (after, step) = result.unwrap();
        assert_eq!(u128::from(after), expected);
        assert!(after > next && step == index + 1 && step <= after);
    }
}

#[kani::proof]
fn finite_pattern_stops_before_indexing() {
    let (index, length, limit, bounce): (u64, u64, Option<u64>, bool) = kani::any();
    let mode = if bounce {
        LoopMode::PingPong
    } else {
        LoopMode::Forward
    };
    if let Ok(mut plan) = LoopPlan::new(length, Loop::Forever, mode) {
        // より強い条件として、周期の倍数に限らず任意の終端で検証する。
        plan.limit = limit;
        let slot = plan.position(index);
        assert_eq!(slot.is_some(), limit.map_or(true, |end| index < end));
        if let Some(i) = slot {
            assert!(i < length);
        }
    }
}

#[kani::proof]
#[kani::solver(kissat)]
fn repeating_a_whole_pattern() {
    let (len, times): (u64, u64) = kani::any();
    let result = LoopPlan::new(len, Loop::Times(times), LoopMode::Forward);
    let total = u128::from(len) * u128::from(times);
    if times == 0 || len == 0 {
        assert!(result.is_err());
    } else {
        assert_eq!(result.ok().and_then(|p| p.limit), u64::try_from(total).ok());
    }
}

#[kani::proof]
fn ping_pong_period_never_wraps() {
    let len: u64 = kani::any();
    let result = LoopPlan::new(len, Loop::Forever, LoopMode::PingPong);
    if len == 0 {
        assert!(result.is_err());
    } else {
        let expected = u128::from(len) + u128::from(len.saturating_sub(2));
        assert_eq!(result.ok().map(|p| p.period), u64::try_from(expected).ok());
    }
}

#[kani::proof]
fn ping_pong_visits_both_ends_once() {
    let (len, phase): (u64, u64) = kani::any();
    // 1 周内の全位置を選ぶ。最後の位置の次は次周の先頭。
    if let Ok(plan) = LoopPlan::new(len, Loop::Forever, LoopMode::PingPong) {
        kani::assume(phase < plan.period);
        let i = plan.source(phase);
        let next = plan.source(if phase + 1 == plan.period {
            0
        } else {
            phase + 1
        });
        assert!(i < len);
        assert_eq!(i == 0, phase == 0);
        assert_eq!(i == len - 1, phase == len - 1);
        kani::cover!(len == 1 && next == i, "one slot");
        kani::cover!(
            len > 2 && phase == len - 1 && next == len - 2,
            "turn at last slot"
        );
        if len == 1 {
            assert_eq!(next, 0);
        } else if phase < len - 1 {
            assert_eq!(next, i + 1);
        } else {
            assert_eq!(next + 1, i);
        }
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn repeating_a_finite_pattern() {
    // 内側は A ~B . ~B、外側は A ~B . ~B . ~B の 6 マス。両側の端を重ねない。
    let (times, index): (u64, u64) = kani::any();
    kani::assume(times > 0 && times <= u64::MAX / 6);
    let slots = vec![
        Cue::Play('A').hit(),
        Cue::Reverse('B').hit(),
        Cue::Rest.hit(),
    ];
    let pattern = Pattern::new(slots)
        .looped(Loop::Times(1), LoopMode::PingPong)
        .unwrap()
        .looped(Loop::Times(times), LoopMode::PingPong)
        .unwrap();
    // 展開済みの譜面を使い、ループ計算と読み出しを検証する。
    let slot = |i: usize| Step {
        hit: pattern.slots[i],
        advance: ms(500),
    };
    let steps = [slot(0), slot(1), slot(2)];
    let step = step_at(&steps, &pattern.loops, index);
    if index / 6 >= times {
        assert!(step.is_none());
        return;
    }
    let expected = match index % 6 {
        0 => Some(('A', false)),
        2 | 4 => None,
        _ => Some(('B', true)),
    };
    assert_eq!(
        step.unwrap().hit.map(|h| (h.key.unwrap(), h.reversed)),
        expected
    );
}

#[kani::proof]
fn token_to_hit() {
    // 有効な最長トークンは 2 バイト。空・1・2・3 バイトの全ビット列。
    let bytes: [u8; 3] = kani::any();
    let n: usize = kani::any();
    kani::assume(n <= bytes.len());
    let decoded = Cue::decode(&bytes[..n]).map(Cue::hit);
    if n == 1 && bytes[0] == b'.' {
        assert_eq!(decoded, Some(None));
    } else if (n == 1 || (n == 2 && bytes[0] == b'~')) && bytes[n - 1].is_ascii_uppercase() {
        let hit = decoded.unwrap().unwrap();
        assert_eq!(hit.key, Some(char::from(bytes[n - 1])));
        assert_eq!(hit.reversed, n == 2);
        assert_eq!(hit.velocity, 1.0);
    } else {
        assert!(decoded.is_none());
    }
}

#[kani::proof]
fn map_only_touches_hits() {
    let (rest, reversed, duration, index): (bool, bool, u32, u64) = kani::any();
    let mut calls = 0;
    let result = generate(|s| {
        assert_eq!(s.index, index);
        Some(Step {
            hit: (!rest).then_some(Hit {
                reversed,
                ..Hit::plain(1.0)
            }),
            advance: ms(duration),
        })
    })
    .map_hits(|mut h| {
        calls += 1;
        h.reversed = !h.reversed;
        h
    })
    .next_step(StepContext { index })
    .unwrap();
    assert_eq!(result.advance, ms(duration));
    assert_eq!(calls, if rest { 0 } else { 1 });
    assert_eq!(result.hit.map(|h| h.reversed), (!rest).then_some(!reversed));
}

#[kani::proof]
#[kani::unwind(4)]
fn layer_isolates_direction_and_gain() {
    let (frame, reversed, amount): (u64, bool, f32) = kani::any();
    let left = Sample("left").reverse().gain(amount);
    if !amount.is_finite() || amount < 0.0 {
        assert!(left.is_err());
        return;
    }
    let mut pair = left.unwrap().layer(Sample("right")).reverse();
    let mut log = Vec::with_capacity(2);
    let mut error = None;
    pair.trigger(&mut TriggerContext {
        frame,
        step_end: u64::MAX,
        tail: Tail::Natural,
        reversed,
        hit: Hit::plain(1.0),
        gain: 1.0,
        log: &mut log,
        error: &mut error,
    });
    assert!(error.is_none());
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].frame, frame);
    assert_eq!(log[1].frame, frame);
    assert_eq!(log[0].level, amount);
    assert_eq!(log[1].level, 1.0);
    assert_eq!(log[0].reversed, reversed);
    assert_eq!(log[1].reversed, !reversed);
}

// 2 枝のうち明示した Natural は親の制限を受けない。最大 2 回の記録。
#[kani::proof]
#[kani::unwind(4)]
fn tail_applies_only_to_the_bounded_voice() {
    let (frame, step_end, fade): (u64, u64, bool) = kani::any();
    let limit = if fade {
        Tail::Fade(ms(8), Ease::SmoothStep)
    } else {
        Tail::Cut
    };
    let mut pair = Sample("free")
        .tail(Tail::Natural)
        .layer(Sample("short"))
        .tail(limit);
    let mut log = Vec::with_capacity(2);
    let mut error = None;
    pair.trigger(&mut TriggerContext {
        frame,
        step_end,
        tail: Tail::Natural,
        reversed: false,
        hit: Hit::plain(1.0),
        gain: 1.0,
        log: &mut log,
        error: &mut error,
    });
    assert!(error.is_none());
    assert_eq!(log.len(), 1 + usize::from(frame < step_end));
    assert_eq!(log[0].tail, Tail::Natural);
    kani::cover!(frame == step_end && log.len() == 1, "late bounded voice");
    if frame < step_end {
        assert_eq!(log[1].step_end, step_end);
        assert_eq!(log[1].tail, limit);
    }
}

// 2 音の全時刻と任意のブロック境界で、安定整列と振り分けをまとめて検査する。
#[kani::proof]
#[kani::unwind(4)]
fn two_hits_are_partitioned_in_stable_order() {
    let (a, b, stop, finished): (u64, u64, u64, bool) = kani::any();
    let mut pending = [
        (a, Hit::plain(1.0)),
        (
            b,
            Hit {
                reversed: true,
                ..Hit::plain(1.0)
            },
        ),
    ];
    let count = ready_count(&mut pending, stop, finished);
    kani::cover!(a == b && count == 2 && !finished, "stable tie");
    kani::cover!(
        b < stop && stop == a && count == 1,
        "reordered across boundary"
    );
    assert_eq!(
        count,
        usize::from(finished || a < stop) + usize::from(finished || b < stop)
    );
    assert_eq!(pending[0].0, a.min(b));
    assert_eq!(pending[1].0, a.max(b));
    assert_eq!(pending[0].1.reversed, b < a);
    assert_eq!(pending[1].1.reversed, b >= a);
}

#[kani::proof]
fn only_valid_hits_consume_a_shift() {
    let (rest, velocity, reversed, next): (bool, f32, bool, u64) = kani::any();
    let hit = Hit {
        velocity,
        key: Some('B'),
        reversed,
    };
    let step = Step {
        hit: (!rest).then_some(hit),
        advance: ms(1),
    };
    let mut calls = 0;
    let result = step.schedule(next, 0, u64::MAX, &mut |t| {
        assert_eq!(t, next);
        calls += 1;
        0
    });
    let valid = velocity.is_finite() && velocity >= 0.0 && velocity <= 1.0;
    assert_eq!(calls, u8::from(!rest && valid));
    if rest {
        assert!(result.unwrap().is_none());
    } else if !valid {
        assert!(result.is_err());
    } else {
        assert_eq!(result.unwrap(), (next != u64::MAX).then_some((next, hit)));
    }
}

// 「A → 逆B → 休 → D」を周回数や位置で列挙せず、任意の 1 マスを選ぶ。
#[kani::proof]
#[kani::unwind(5)]
fn named_pattern_preserves_rests_until_the_last_cycle() {
    let (times, index): (u64, u64) = kani::any();
    kani::assume(times > 0 && times <= u64::MAX / 4);
    let slots = vec![
        Cue::Play('A').hit(),
        Cue::Reverse('B').hit(),
        Cue::Rest.hit(),
        Cue::Play('D').hit(),
    ];
    let pattern = Pattern::new(slots).repeat(times).unwrap();
    // 展開済みの譜面を使い、ループ計算と読み出しを検証する。
    let slot = |i: usize| Step {
        hit: pattern.slots[i],
        advance: ms(500),
    };
    let steps = [slot(0), slot(1), slot(2), slot(3)];
    let step = step_at(&steps, &pattern.loops, index);
    if index / 4 >= times {
        assert!(step.is_none());
        return;
    }
    let step = step.unwrap();
    assert_eq!(step.advance, ms(500));
    let expected = match index % 4 {
        0 => Some(('A', false)),
        1 => Some(('B', true)),
        2 => None,
        _ => Some(('D', false)),
    };
    assert_eq!(step.hit.map(|h| (h.key.unwrap(), h.reversed)), expected);
}
