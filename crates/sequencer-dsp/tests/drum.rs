use sequencer_dsp::{fade_drum_pad, Wave};

#[test]
fn multiband_keeps_the_whole_recording_and_opposite_phase_attacks() {
    // 逆相の左右を先に平均すると無音になる。冒頭に待ち時間を置く。
    let gap = 3840;
    let mut pcm = vec![0.; 2 * gap * 71];
    for i in 1..=70 {
        pcm[i * gap * 2] = 1.;
        pcm[i * gap * 2 + 1] = -1.;
    }
    let wave = Wave::new(&pcm, 48000, 2).unwrap();
    let slices = wave.drum_slices(None).unwrap();
    assert_eq!(slices.hits().len(), 70);
    let cuts = slices.boundaries();
    assert_eq!(cuts.len(), 72);
    let mut original = Vec::new();
    for pair in cuts.windows(2) {
        original.extend_from_slice(wave.slice(pair[0]..pair[1]).unwrap().pcm());
    }
    assert_eq!(original, pcm);
    for (i, hit) in slices.hits().iter().enumerate() {
        let expected = (i + 1) * gap;
        assert!(hit.peak.abs_diff(expected) < 240);
        assert!(hit.start < expected && hit.start <= hit.attack && hit.attack < cuts[i + 2]);
        let pad = slices.pad(i).unwrap();
        let at = (expected - hit.start) * 2;
        assert_eq!(&pad[at..at + 2], &[1., -1.]);
        assert_eq!(pad.len(), 2 * (cuts[i + 2] - cuts[i + 1]));
    }
    assert!(slices.pad(70).is_err());
}

#[test]
fn handles_silence_tiny_clips_and_invalid_hints() {
    let silent = Wave::new(&[0.; 16], 44100, 2).unwrap();
    let slices = silent.drum_slices(Some(120.)).unwrap();
    assert!(slices.hits().is_empty());
    assert_eq!(slices.boundaries(), [0, 8]);
    for bpm in [0., -2., f64::NAN, f64::INFINITY] {
        assert!(silent.drum_slices(Some(bpm)).is_err());
    }
    for rate in [8000, 44100, 48000, 96000, 192000] {
        let tiny = Wave::new(&[1.], rate, 1)
            .unwrap()
            .drum_slices(None)
            .unwrap();
        assert_eq!(tiny.boundaries(), [0, 1]);
    }
    assert!(Wave::new(&[1.], 1, 1).unwrap().drum_slices(None).is_err());
}

#[test]
fn fade_is_shared_by_all_channels_and_preserves_the_attack() {
    let mut x = [1., -1., 0.5].repeat(4410);
    fade_drum_pad(&mut x, 44100, 3, 100).unwrap();
    assert_eq!(&x[..3], &[0.; 3]);
    assert_eq!(&x[x.len() - 3..], &[0.; 3]);
    assert_eq!(&x[40 * 3..41 * 3], &[0.5, -0.5, 0.25]);
    assert_eq!(
        &x[80 * 3..x.len() - 176 * 3],
        [1., -1., 0.5].repeat(4410 - 80 - 176)
    );
    assert!(fade_drum_pad(&mut x, 44100, 0, 0).is_err());
    assert!(fade_drum_pad(&mut x[1..], 44100, 3, 0).is_err());
}
