//! HTML から取り出した Rust と独立教材の layout.rs を直接検証する。
mod wav {
    include!("source.rs");

    #[kani::proof]
    fn tails_bound_only_overhanging_audio() {
        let (source, step, n): (usize, usize, usize) = kani::any();
        let natural = voice_window(source, step, Tail::Natural);
        let cut = voice_window(source, step, Tail::Cut);
        let smooth = voice_window(source, step, Tail::Fade(n, Ease::SmoothStep));
        assert_eq!((natural.frames, natural.fade), (source, 0));
        assert_eq!((cut.frames, cut.fade), (source.min(step), 0));
        assert_eq!(smooth.frames, source.min(step));
        assert_eq!(smooth.fade, if step < source { n.min(step) } else { 0 });
        assert!(smooth.fade <= smooth.frames);
        kani::cover!(step == 1 && n > step && smooth.fade == 1, "one frame fade");
        kani::cover!(source == step && n > 0 && smooth.fade == 0, "exact fit");
    }

    #[kani::proof]
    fn gain_at_voice_boundaries() {
        // 数値補間の内部を除き、全長・全位置でフェード両端と範囲外を検証。
        let (frames, fade, i, curve): (usize, usize, usize, u8) = kani::any();
        kani::assume(fade <= frames);
        let ease = match curve {
            0 => Ease::Linear,
            1 => Ease::SmoothStep,
            2 => Ease::EaseIn,
            _ => Ease::EaseOut,
        };
        let voice = VoiceWindow { frames, fade, ease };
        let first = frames - fade;
        let last = frames.saturating_sub(1);
        kani::assume(i <= first || i >= last);
        let expected = if i >= frames || (fade > 0 && i == last) {
            0.0
        } else {
            1.0
        };
        assert_eq!(voice.gain(i), expected);
        kani::cover!(i == last && frames == 1 && fade == 1, "terminal zero");
    }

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

mod orders {
    include!("../docs/layout.rs");

    #[kani::proof]
    fn samples_match_frames_without_overflow() {
        // 各配置の実際の幅を、全フレーム数で u128 の仕様と比較する。
        let frames: usize = kani::any();
        let check = |layout: Layout, width: u128| {
            let expected = usize::try_from(width * frames as u128).ok();
            assert_eq!(layout.samples_for(frames).ok(), expected);
        };
        check(Layout::Surround51Side, 6);
        check(Layout::Surround52, 7);
        check(Layout::Surround512Front, 8);
        check(Layout::Surround512Middle, 8);
        check(Layout::Surround714, 12);
        check(Layout::Surround222, 24);
        kani::cover!(
            frames == 128 && Layout::Surround222.samples_for(frames) == Ok(3072),
            "22.2 block"
        );
    }

    #[kani::proof]
    #[kani::unwind(8)]
    fn reordered_51_keeps_each_frame() {
        // 準備済みの 5.1 の対応表。6 本の書き込みと 2 フレームに終了判定を加える。
        let map = Permutation {
            src: vec![0, 2, 1, 5, 3, 4],
        };
        let input: [f32; 12] = kani::any();
        let mut output = [0.0; 12];
        map.apply(&input, &mut output).unwrap();
        // NaN や符号付きゼロもビット単位で保存する。
        let i: usize = kani::any();
        kani::assume(i < 12);
        let expected = (i / 6) * 6 + [0, 2, 1, 5, 3, 4][i % 6];
        assert_eq!(output[i].to_bits(), input[expected].to_bits());
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn distinct_low_frequency_channels() {
        // 2 本の役割の検査と検索。LFE 番号は u16 全域。
        let id: u16 = kani::any();
        let src = Layout::ordered([Lfe(1), Lfe(id)]);
        match id {
            0 => assert_eq!(src, Err(LayoutError::InvalidLfe)),
            1 => assert_eq!(src, Err(LayoutError::Duplicate(Lfe(1)))),
            _ => {
                let dst = Layout::ordered([Lfe(2), Lfe(1)]).unwrap();
                let map = src.unwrap().permutation_to(&dst);
                kani::cover!(id == 2 && map.is_ok(), "swap LFE1 and LFE2");
                if id == 2 {
                    let map = map.unwrap();
                    assert_eq!(map.indices()[0], 1);
                    assert_eq!(map.indices()[1], 0);
                } else {
                    assert!(matches!(map, Err(LayoutError::Missing(Lfe(2)))));
                }
            }
        }
    }
}
