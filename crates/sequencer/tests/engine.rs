use sequencer::prelude::*;
use sequencer::{EventKind, Result};
fn song() -> Sequencer {
    Sequencer::new(48000, 120.).unwrap()
}
fn audio(data: Vec<f32>) -> Sample {
    Sample::mono(data, 48000).unwrap()
}
fn impulse() -> Sample {
    audio(vec![1.])
}
fn pulses(x: &[f32]) -> Vec<usize> {
    x.iter()
        .enumerate()
        .filter_map(|(i, &v)| (v != 0.).then_some(i))
        .collect()
}

#[test]
fn rejects_invalid_sources_and_grids() {
    assert!(Sample::mono(vec![], 1).is_err());
    assert!(Sample::mono(vec![1.], 0).is_err());
    assert!(Sample::stereo(vec![0.], 1).is_err());
    assert!(Sample::mono(vec![f32::NAN], 1).is_err());
    assert!(Grid::at(0, []).is_err());
    assert!(Grid::at(4, [4]).is_err());
    assert!(Grid::at(8, [1, 1]).is_err());
    assert!(Grid::parse(3, "xx").is_err());
    assert!(Grid::from_text("x?x").is_err());
    assert!(impulse().clip(1..1).is_err());
}
#[test]
fn kit_and_subdivisions() -> Result<()> {
    let mut s = song();
    let kit = Kit::new([
        ('A', impulse()),
        ('B', audio(vec![0., 1.])),
        ('D', audio(vec![0.5])),
    ])?;
    let fill = kit.pattern("~B . A D D . D")?;
    let grid = kit
        .pattern("A B . D")?
        .subdivide_range(1..2, fill)?
        .repeat(2)?;
    s.track(kit, grid)?;
    let x = s.render_bars(3)?;
    let expected = [0, 24000, 30857, 34286, 37714, 44571, 72000];
    assert_eq!(
        pulses(&x),
        expected
            .into_iter()
            .chain(expected.map(|i| i + 96000))
            .collect::<Vec<_>>()
    );
    let mut s = song();
    let other = Kit::new([('B', impulse())])?;
    s.track(Kit::new([('A', impulse())])?, other.pattern("~B")?)?;
    assert!(s.prepare(1).is_err());
    Ok(())
}
#[test]
fn tails_speed_and_channels() -> Result<()> {
    let mut s = song();
    s.set_output_layout(Layout::Stereo)?;
    s.track(
        Sample::stereo(vec![1., 2., 3., 4., 5., 6.], 48000)?
            .clip(1..3)?
            .reverse(),
        "x",
    )?;
    assert_eq!(&s.render_bars(1)?[..6], &[5., 6., 3., 4., 0., 0.]);
    let mut s = song();
    let a = s.track(
        audio(vec![1.; 8640]).tail(Tail::Fade(ms(8), Ease::SmoothStep)),
        Grid::at(16, [0])?,
    )?;
    let b = s.track(audio(vec![1.; 48000]).speed(2.)?, "x")?;
    let c = s.track(Sample::mono(vec![1.; 44100], 44100)?, "x")?;
    let out = s.render_bars_to(1, Tracks::only([a, b, c]))?;
    let x = out.stem(a).unwrap();
    assert_eq!((x[5616], x[5999], x[6000]), (1., 0., 0.));
    assert!(x[5800] > 0. && x[5800] < 1.);
    assert_eq!(pulses(out.stem(b).unwrap()).len(), 24000);
    assert_eq!(pulses(out.stem(c).unwrap()).len(), 48000);
    Ok(())
}
#[test]
fn independent_clocks_and_delayed_end() -> Result<()> {
    let mut s = song();
    let a = s.track(impulse(), "xxxx")?;
    let b = s.track(impulse(), "xxx")?;
    s.set_track_tempo(b, Tempo::Bpm(90.))?;
    s.set_track_meter(b, Meter::new(3, 4)?)?;
    let c = s.track(
        impulse(),
        generate(|s| (s.index == 0).then(|| Step::hit(ms(1))))
            .map_hits(|h| Hit { shift: 512, ..h }),
    )?;
    let out = s.render_bars_to(2, Tracks::only([a, b, c]))?;
    assert_eq!(
        pulses(out.stem(a).unwrap()),
        (0..8).map(|i| i * 24000).collect::<Vec<_>>()
    );
    assert_eq!(
        pulses(out.stem(b).unwrap()),
        (0..6).map(|i| i * 32000).collect::<Vec<_>>()
    );
    assert_eq!(pulses(out.stem(c).unwrap()), vec![512]);
    Ok(())
}
fn seeded() -> Result<Sequencer> {
    let mut s = song();
    let a = Grid::parse(4, "x.xx")?.looped(Loop::Times(2), LoopMode::PingPong)?;
    let b = Grid::at(4, [1, 2])?.subdivide_range(1..3, Grid::from_text("xx.x.")?)?;
    let rhythm = a.then(b)?.humanize(ms(5), 0.4)?.probability(0.85)?.seed(89);
    let t = s.track(
        RandomTone::new([audio(vec![0.1]), impulse()])?.seed(4),
        rhythm,
    )?;
    s.set_track_loop_with(t, Loop::Forever, LoopMode::PingPong)?;
    let mut calls = 0;
    s.track(
        tone_fn(move |ctx| {
            calls += 1;
            if calls % 2 == 1 {
                ctx.emit("beat")
            }
        }),
        "xxxx",
    )?;
    s.tempo_at(beats(2), 140.)?;
    Ok(s)
}
#[test]
fn same_seed_same_events_and_pcm() -> Result<()> {
    let all = seeded()?.render_bars(5)?;
    assert!(pulses(&all).len() > 6);
    let (ctl, mut engine) = seeded()?.prepare(8)?;
    let mut split = vec![0.; all.len()];
    ctl.start()?;
    let mut i = 0;
    for n in [128, 0, 1, 512, 256, 700, 73].into_iter().cycle() {
        let end = (i + n).min(all.len());
        engine.render(&mut split[i..end])?;
        i = end;
        if i == all.len() {
            break;
        }
    }
    assert_eq!(engine.position() as usize, all.len());
    assert!(split == all);
    let events = std::iter::from_fn(|| ctl.next_event()).collect::<Vec<_>>();
    assert_eq!(events.iter().filter(|e| e.name() == "beat").count(), 10);
    assert_eq!(
        events
            .iter()
            .filter(|e| e.kind == EventKind::Start)
            .map(|e| e.frame as usize)
            .collect::<Vec<_>>(),
        pulses(&all)
    );
    Ok(())
}

#[test]
fn tempo_change_keeps_consumed_hits_and_fixed_tracks() -> Result<()> {
    let mut s = song();
    let a = s.track(
        impulse(),
        Grid::at(4, [0])?.map_hits(|h| Hit { shift: -240, ..h }),
    )?;
    let b = s.track(impulse(), "xxx")?;
    s.set_track_meter(b, Meter::new(3, 4)?)?;
    s.set_track_tempo(b, Tempo::Bpm(90.))?;
    let (ctl, mut e) = s.prepare(8)?;
    ctl.start()?;
    ctl.tempo_at_frame(95900, 60.)?;
    let mut x = vec![0.; 100000];
    let mut y = x.clone();
    e.render_to(&mut BlockIo::new([
        (a, x.as_mut_slice()),
        (b, y.as_mut_slice()),
    ]))?;
    assert_eq!(pulses(&x), vec![0, 95760]);
    assert_eq!(pulses(&y), vec![0, 32000, 64000, 96000]);
    let (ctl, mut e) = song().prepare(2)?;
    ctl.start()?;
    ctl.ramp_tempo(140., ms(2000))?;
    e.render(&mut vec![0.; 96000])?;
    assert!((e.beat() - 13. / 3.).abs() < 1e-8);
    Ok(())
}
#[test]
fn stereo_stem_external_key_and_master() -> Result<()> {
    let mut s = song();
    let key = s.input_track("mic")?;
    s.set_main_output(key, false)?;
    let t = s.track(audio(vec![1.; 256]).gain(0.5)?, "x")?;
    s.set_track_layout(t, Layout::Stereo)?;
    s.set(t.gain(), 0.8)?;
    s.set_output_layout(Layout::Surround51Side)?;
    s.set(s.master_gain(), 0.75)?;
    s.duck(
        t,
        key,
        Duck {
            attack: ms(0),
            amount: 0.5,
            ..Duck::default()
        },
    )?;
    let master = s.master_gain();
    let (ctl, mut e) = s.prepare(8)?;
    ctl.start()?;
    let mut x = [9.; 768];
    let mut y = [9.; 256];
    let mut mic = [0.; 128];
    mic[10] = 1.;
    assert!(e
        .render_to(
            &mut BlockIo::new([(t, y.as_mut_slice())])
                .with_input(key, &mic)
                .with_mix(&mut x[..767])
        )
        .is_err());
    assert_eq!(e.position(), 0);
    assert_eq!(x, [9.; 768]);
    assert_eq!(y, [9.; 256]);
    e.render_to(
        &mut BlockIo::new([(t, y.as_mut_slice())])
            .with_input(key, &mic)
            .with_mix(&mut x),
    )?;
    assert_eq!(&x[..6], &[0.3, 0.3, 0., 0., 0., 0.]);
    assert_eq!(y[0], 0.4);
    assert_eq!(y[20], 0.2);
    assert_eq!(x[60], 0.15);
    ctl.set(master, 0., Smooth::Step)?;
    e.render_to(&mut BlockIo::new([(t, y.as_mut_slice())]).with_mix(&mut x))?;
    assert_eq!(x, [0.; 768]);
    assert!(y[0] > 0.2);
    Ok(())
}
#[test]
fn live_ramp_and_choke() -> Result<()> {
    let mut s = song();
    let level = s.param(1., 0.0..=1.0)?;
    let t = s.track(audio(vec![1.; 48000]).gain(level)?.tag(33), "x")?;
    let (ctl, mut e) = s.prepare(4)?;
    ctl.start()?;
    ctl.set_at(24000, level, 0., Smooth::linear(ms(10)))?;
    let mut x = vec![0.; 24500];
    e.render(&mut x)?;
    assert_eq!((x[24000], x[24240], x[24480]), (1., 0.5, 0.));
    assert_eq!(ctl.active(t), 1);
    assert_eq!(e.active_tag(33), 1);
    ctl.stop();
    e.render(&mut x)?;
    assert_eq!(ctl.active(t), 0);
    assert!(pulses(&x).is_empty());
    let mut s = song();
    let group = ChokeGroup::new().release(Time::Frames(2));
    s.track(
        audio(vec![1.; 10]).choke(&group),
        generate(|s| (s.index < 2).then(|| Step::hit(Time::Frames(4)))),
    )?;
    let x = s
        .render_frames_to(8, Tracks::only([]).with_mix())?
        .mix
        .unwrap();
    assert_eq!(x, [1., 1., 1., 1., 2., 1., 1., 1.]);
    Ok(())
}
#[test]
fn section_state_and_crossfade() -> Result<()> {
    let mut s = song();
    let bed = s.track(audio(vec![1.; 96000]), "x")?;
    let perc = s.track(audio(vec![1.; 96000]), "x")?;
    let fight = s.track(audio(vec![1.; 96000]), "x")?;
    let field = s.section([bed, perc])?;
    let battle = s.section([fight])?;
    let (scene, state) = s.state(0);
    let plan = Arrangement::new([
        (0, field.mix().gain(perc, 0.)),
        (1, field.mix()),
        (2, battle.mix()),
    ])
    .vertical(Apply::NextBeat, ms(250), Ease::SmoothStep)
    .horizontal(Apply::NextBar, ms(250), Ease::SmoothStep);
    let status = s.arrange(state, plan)?;
    scene.set_at(36000, 1)?;
    scene.set_at(72000, 2)?;
    scene.set_at(100000, 0)?;
    let r = s.render_bars_to(3, Tracks::only([bed, perc, fight]))?;
    let p = r.stem(perc).unwrap();
    let f = r.stem(fight).unwrap();
    assert_eq!([p[48000], p[54000], p[60000]], [0., 0.5, 1.]);
    assert_eq!([p[96000], p[102000], p[108000]], [1., 0.5, 0.]);
    assert_eq!([f[96000], f[102000], f[108000]], [0., 0.5, 1.]);
    assert_eq!(r.stem(bed).unwrap()[204000], 1.);
    assert_eq!(status.current(), 0);
    Ok(())
}
#[test]
fn hidden_events_and_voice_limit() -> Result<()> {
    let mut s = song();
    let t = s.triggered_track(impulse().layer(Event::new("ui")))?;
    let (ctl, mut e) = s.prepare(32)?;
    ctl.start()?;
    for _ in 0..33 {
        ctl.trigger(t, 512, Hit::default())?;
    }
    let mut x = [0.; 512];
    e.render(&mut x)?;
    assert!(pulses(&x).is_empty());
    e.render(&mut x)?;
    assert_eq!(x[0], 32.);
    assert_eq!(e.dropped_voices(), 1);
    assert_eq!(
        std::iter::from_fn(|| ctl.next_event())
            .filter(|n| n.name == "ui")
            .count(),
        33
    );
    Ok(())
}

#[test]
fn timeline_preserves_units_and_positive_delays() -> Result<()> {
    let mut s = song();
    let a = s.track(
        impulse(),
        Timeline::at([Time::Frames(1), Time::Frames(17), Time::Frames(512)])?,
    )?;
    let b = s.track(impulse(), Timeline::at([Time::Millis(0.5), ms(2)])?)?;
    let c = s.track(
        impulse(),
        Grid::at(4, [1])?.map_hits(|h| Hit { shift: 480, ..h }),
    )?;
    assert!(Timeline::at([ms(1), Time::Frames(48)]).is_err());
    assert!(Timeline::at([ms(2), ms(2)]).is_err());
    let mut random = RandomInterval::between(Time::Frames(13), Time::Frames(13))?;
    assert_eq!(
        random.next_step(StepContext { index: 5 }).unwrap().advance,
        Time::Frames(13)
    );
    let (ctl, mut engine) = s.prepare(32)?;
    ctl.start()?;
    ctl.tempo_at_frame(24100, 60.)?;
    let (mut x, mut y, mut z) = (vec![0.; 25000], vec![0.; 25000], vec![0.; 25000]);
    engine.render_to(&mut BlockIo::new([
        (a, &mut x[..]),
        (b, &mut y[..]),
        (c, &mut z[..]),
    ]))?;
    assert_eq!(pulses(&x), [1, 17, 512]);
    assert_eq!(pulses(&y), [24, 96]);
    assert_eq!(pulses(&z), [24480]);
    Ok(())
}

#[test]
fn uneven_fill_preserves_next_beat_and_rejects_overlap() -> Result<()> {
    let g = Grid::at(16, [8])?.subdivide_range(4..8, Grid::from_text("xxxxxxx")?)?;
    assert!(g
        .clone()
        .subdivide_range(7..10, Grid::from_text("x")?)
        .is_err());
    assert!(g
        .clone()
        .subdivide_range(8..9, Grid::from_text("x")?)
        .is_ok());
    let mut s = song();
    s.track(impulse(), g)?;
    let pcm = s.render_bars(2)?;
    let times = pulses(&pcm);
    assert_eq!(
        &times[..8],
        &[24000, 27429, 30857, 34286, 37714, 41143, 44571, 48000]
    );
    assert_eq!(
        &times[8..],
        times[..8].iter().map(|x| x + 96000).collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn scene_cancellation_and_tempo_requantization() -> Result<()> {
    for (when, expected) in [(47999, None), (48000, None), (48001, Some(48000))] {
        let mut s = song();
        let a = s.track(impulse(), "x")?;
        let section = s.section([a])?;
        let (send, state) = s.state(0);
        s.arrange(
            state,
            Arrangement::new([(0, section.mix()), (1, section.mix().gain(a, 0.))]),
        )?;
        send.set_at(when, 0)?;
        send.set_at(36001, 1)?;
        let (c, mut engine) = s.prepare(4)?;
        c.start()?;
        engine.render(&mut vec![0.; 50000])?;
        assert_eq!(
            std::iter::from_fn(|| c.next_event())
                .find(|e| e.kind == EventKind::Transition)
                .map(|v| v.frame),
            expected
        );
    }
    let mut s = song();
    let a = s.track(impulse(), "x")?;
    let b = s.track(impulse(), "x")?;
    let a = s.section([a])?;
    let b = s.section([b])?;
    let (send, state) = s.state(false);
    s.arrange(state, Arrangement::new([(false, a.mix()), (true, b.mix())]))?;
    send.set_at(72000, true)?;
    let (c, mut e) = s.prepare(4)?;
    c.start()?;
    c.tempo_at_frame(72000, 60.)?;
    assert!(c.set_tempo(120., Apply::EveryBars(0)).is_err());
    e.render(&mut vec![0.; 135000])?;
    assert_eq!(
        std::iter::from_fn(|| c.next_event())
            .find(|e| e.kind == EventKind::Transition)
            .unwrap()
            .frame,
        120000
    );
    Ok(())
}

#[test]
fn preflight_state_queue_and_stop() -> Result<()> {
    let mut s = song();
    let (send, state) = s.state(false);
    let t = s.track(
        Switch::new(state, impulse()).when(true, audio(vec![0.5])),
        "x",
    )?;
    send.set_at(0, true)?;
    for _ in 1..1024 {
        send.set_at(48000, false)?;
    }
    assert_eq!(send.set_at(0, false), Err(Error::QueueFull));
    let (ctl, mut e) = s.prepare(4)?;
    ctl.start()?;
    e.render(&mut [])?;
    assert_eq!(e.position(), 0);
    let mut buf = [0.; 1];
    e.render(&mut buf)?;
    assert_eq!(buf, [0.5]);
    send.set(false)?;
    assert_eq!(send.set(false), Err(Error::QueueFull));
    for _ in 0..1024 {
        ctl.set_at(9999, t.gain(), 0., Smooth::Step)?;
    }
    assert_eq!(ctl.start(), Err(Error::QueueFull));
    ctl.stop();
    e.render(&mut buf)?;
    assert_eq!(buf, [0.]);
    assert_eq!(ctl.position(), 1);
    Ok(())
}

#[test]
fn surround_roles_and_stereo_planar() -> Result<()> {
    use Channel::*;
    let input = Layout::ordered([L, C, R, SL, SR, Lfe(1)])?;
    let src = Sample::interleaved(vec![1., 2., 3., 4., 5., 6.], 48000, input.clone())?;
    let mut s = song();
    s.set_output_layout(Layout::Surround51Side)?;
    let t = s.track(src, "x")?;
    s.set_track_layout(t, input)?;
    let mut x = [0.; 6];
    let (c, mut e) = s.prepare(4)?;
    c.start()?;
    e.render(&mut x)?;
    assert_eq!(x, [1., 3., 2., 6., 4., 5.]);
    for (layout, width) in [
        (Layout::Surround52, 7),
        (Layout::Surround512Front, 8),
        (Layout::Surround714, 12),
        (Layout::Surround222, 24),
        (Layout::discrete(32)?, 32),
    ] {
        let mut s = song();
        s.set_output_layout(layout.clone())?;
        let original = (1..=width).map(|n| n as f32).collect::<Vec<_>>();
        s.track(Sample::interleaved(original.clone(), 48000, layout)?, "x")?;
        let x = s
            .render_frames_to(128, Tracks::only([]).with_mix())?
            .mix
            .unwrap();
        assert_eq!(x.len(), width * 128);
        assert_eq!(&x[..width], original);
    }
    let sample = Sample::planar(&[&[1., 2.], &[-1., -2.]], 48000, Layout::Stereo)?;
    assert_eq!(sample.pcm(), [1., -1., 2., -2.]);
    Ok(())
}

#[cfg(feature = "wav")]
#[test]
fn stereo_wav_round_trip() -> Result<()> {
    let x = Sample::stereo(vec![0.1, -0.9, 0.8, -0.2], 44100)?;
    let bytes = x.wav16()?;
    let y = Sample::from_wav(&bytes)?;
    assert_eq!(y.layout(), &Layout::Stereo);
    assert_eq!(y.sample_rate(), 44100);
    assert!(y
        .pcm()
        .iter()
        .zip(x.pcm())
        .all(|(a, b)| (a - b).abs() < 0.00005));
    assert!(Sample::from_wav(&bytes[..18]).is_err());
    Ok(())
}

#[test]
fn commands_cannot_cross_song_boundaries() -> Result<()> {
    let mut one = song();
    let mut two = song();
    let foreign = one.track(impulse(), "x")?;
    let local = two.track(impulse(), "x")?;
    assert_eq!(foreign.index(), local.index());
    assert_ne!(foreign, local);
    assert_eq!(two.set(one.master_gain(), 0.), Err(Error::UnknownParam));
    assert_eq!(
        two.set_track_loop(foreign, Loop::Forever),
        Err(Error::UnknownTrack)
    );
    let (ctl, mut engine) = two.prepare(1)?;
    assert_eq!(
        ctl.set(foreign.gain(), 0., Smooth::Step),
        Err(Error::UnknownParam)
    );
    assert_eq!(
        ctl.trigger(foreign, 0, Hit::default()),
        Err(Error::UnknownTrack)
    );
    let mut out = [0.; 1];
    ctl.start()?;
    engine.render(&mut out)?;
    assert_eq!(out, [1.]);
    Ok(())
}
