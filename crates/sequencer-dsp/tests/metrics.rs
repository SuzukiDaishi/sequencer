use sequencer_dsp::{Edit, Wave};
#[test]
fn known_pitch_clicks_and_silence() {
    let sine: Vec<_> = (0..96000)
        .map(|i| (i as f64 * 440. * std::f64::consts::TAU / 48000.).sin() as f32)
        .collect();
    let w = Wave::new(&sine, 48000, 1).unwrap();
    let p = w.pitch().unwrap();
    let cents = 1200. * (p.hz / 440.).log2();
    println!("A4 = {:.3} Hz ({cents:.3} cents)", p.hz);
    assert!(cents.abs() < 10.);
    let end = w.loop_end(12000, 71000, 600).unwrap();
    assert!((sine[12000] - sine[end]).abs() < 0.025);
    for shift in [0, 4800] {
        let mut x = vec![0.; 384000 + shift];
        for i in 0..16 {
            x[i * 24000 + shift] = 1.
        }
        let w = Wave::new(&x, 48000, 1).unwrap();
        let t = w.tempo().unwrap();
        println!("{:.2} BPM offset {}", t.bpm, t.beats[0]);
        assert!((t.bpm - 120.).abs() <= 1.);
        assert_eq!(
            t.beats,
            (0..16).map(|i| i * 24000 + shift).collect::<Vec<_>>()
        );
    }
    let silent = Wave::new(&[0.; 4800], 48000, 1).unwrap();
    assert!(silent.tempo().is_none() && silent.pitch().is_none());
}
#[test]
fn slices_and_stereo_edits() {
    let w = Wave::new(&[1., 2., 3., 4., -1., -2., 0., 0.], 48000, 2).unwrap();
    assert_eq!(w.equal(3).unwrap(), [0, 1, 2, 4]);
    assert_eq!(w.zero_crossing(1, 1).unwrap(), 2);
    assert_eq!(
        w.slice(0..3)
            .unwrap()
            .edit(&Edit {
                reverse: true,
                speed: 2.,
                ..Edit::default()
            })
            .unwrap(),
        [-1., -2., 1., 2.]
    );
    for k in 1..=4 {
        assert!(w.random(k, 39).unwrap().windows(2).all(|s| s[0] < s[1]))
    }
}
