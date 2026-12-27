//! verify.py が index.html から取り出した Rust をそのまま組み込む。
mod wav {
    include!("source.rs");

    #[kani::proof]
    fn rounding_keeps_every_step_in_its_bar() {
        let (bpm, step): (u8, u8) = kani::any();
        kani::assume((60..=180).contains(&bpm) && step <= 16);
        let (bpm, step) = (usize::from(bpm), usize::from(step));
        kani::cover!(bpm == 60 && step == 16, "slow end");
        kani::cover!(bpm == 180 && step == 0, "fast start");
        let position = frame_at(step, bpm);
        // 4/4 の 16 分音符。実数の理想時刻との誤差は半フレーム以下。ちょうど半分なら上へ。
        let error = (position * bpm) as i64 - (step * 720_000) as i64;
        assert!(2 * error > -(bpm as i64) && 2 * error <= bpm as i64);
        if step < STEPS {
            assert!(position < frame_at(step + 1, bpm));
        } else {
            // WAV の RIFF 長フィールドには、ヘッダーの残りと PCM が収まる。
            assert!(36 + 2 * position <= u32::MAX as usize);
        }
    }

    #[kani::proof]
    fn reversing_twice_preserves_the_slot() {
        let (hit, reverse): (usize, bool) = kani::any();
        kani::assume(hit < STEPS);
        let slot = slot_for(hit, reverse);
        assert!(slot < STEPS);
        if reverse {
            assert_eq!(hit + slot, STEPS - 1);
        } else {
            assert_eq!(hit, slot);
        }
        assert_eq!(slot_for(slot, reverse), hit);
    }

    #[kani::proof]
    fn pcm16_saturates_without_flipping_sign() {
        let x: f64 = kani::any();
        kani::assume(x.is_finite());
        let sample = pcm16(x);
        assert!(sample >= -32767);
        if x >= 1.0 {
            assert_eq!(sample, 32767);
        } else if x <= -1.0 {
            assert_eq!(sample, -32767);
        } else {
            assert!(x < 0.0 || sample >= 0);
            assert!(x > 0.0 || sample <= 0);
        }
    }
}

mod channels {
    include!("channelMath.rs");

    #[kani::proof]
    fn interleaved_lengths_agree() {
        let (src, dst): (usize, usize) = kani::any();
        assert!(!same_frames::<0, 2>(src, dst));
        assert!(!same_frames::<2, 0>(src, dst));
        assert_eq!(
            same_frames::<1, 2>(src, dst),
            src.checked_mul(2) == Some(dst)
        );
        assert_eq!(
            same_frames::<2, 1>(src, dst),
            dst.checked_mul(2) == Some(src)
        );
        // 6 → 2 では比が 3:1 でも片方のチャンネルだけの余りを認めない。
        assert_eq!(
            same_frames::<6, 2>(src, dst),
            dst % 2 == 0 && dst.checked_mul(3) == Some(src)
        );
    }

    #[kani::proof]
    #[kani::unwind(3)]
    fn overflowing_gain_leaves_both_frames_untouched() {
        let input: [f32; 2] = kani::any();
        let mut output = [7.0, 8.0];
        let result = convert(&input, &mut output, &[[2.0]]);
        let [a, b] = input;
        kani::cover!(
            a == 0.0 && b == f32::MAX && result.is_err(),
            "late overflow"
        );
        if a.abs() <= f32::MAX / 2.0 && b.abs() <= f32::MAX / 2.0 {
            assert!(result.is_ok());
            assert_eq!(output, [2.0 * a, 2.0 * b]);
        } else {
            assert!(result.is_err());
            assert_eq!(output, [7.0, 8.0]);
        }
    }

    #[kani::proof]
    #[kani::unwind(5)]
    fn mono_to_stereo_is_atomic() {
        // 2 フレームのうち後ろのエラーでも、先頭を含め書き込み前の値が残る。
        let input: [f32; 2] = kani::any();
        let mut output = [1.0, 2.0, 3.0, 4.0];
        let result = convert(&input, &mut output, &[[1.0], [1.0]]);
        let [a, b] = input;
        if a.is_finite() && b.is_finite() {
            assert!(result.is_ok());
            assert_eq!(output, [a, a, b, b]);
        } else {
            assert!(result.is_err());
            assert_eq!(output, [1.0, 2.0, 3.0, 4.0]);
        }
    }
}

mod interpolation {
    include!("readMono.rs");

    #[kani::proof]
    fn reading_outside_a_clip_never_indexes_it() {
        let pos: f64 = kani::any();
        let length: usize = kani::any();
        kani::assume(length <= 2);
        let clip = [0.0, 1.0];
        let value = read_mono(&clip[..length], pos);
        let inside = pos >= 0.0 && pos < length as f64;
        assert_eq!(value.is_some(), inside);
        if let Some(x) = value {
            assert!(x.is_finite() && (0.0..=1.0).contains(&x));
            if length == 1 || pos >= 1.0 {
                assert_eq!(x, clip[length - 1]);
            }
        }
    }
}
