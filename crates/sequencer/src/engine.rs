use crate::*;
use crate::{
    arrangement::{Fader, Music},
    control::{Command, Knob, Link, Message, QUEUE},
    io::Detector,
    sequence::LoopPlan,
    transport::{bpm, Clock, Rate, Stamp},
    voice::{Spec, Voice},
};
use crossbeam_queue::ArrayQueue;
use std::{
    ops::RangeInclusive,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc,
    },
};

struct Pending {
    start: Stamp,
    end: Stamp,
    hit: Hit,
}
struct Track {
    id: TrackId,
    tone: Box<dyn Tone>,
    sequence: Box<dyn Sequence>,
    input: bool,
    clock: Clock,
    loop_plan: Option<LoopPlan>,
    layout: Layout,
    bus: Vec<f32>,
    main: bool,
    matrix: Option<Matrix>,
    detector: Option<Detector>,
    peak: f32,
    next: Stamp,
    index: u64,
    done: bool,
    pending: Vec<Pending>,
    tempo_change: Option<(f64, Tempo)>,
    section: Option<Section>,
    playing: bool,
    scene: Fader,
    retire: Option<u64>,
}
impl Track {
    fn restart(&mut self) {
        self.next = Stamp::default();
        self.index = 0;
        self.done = false;
        self.pending.clear();
        self.clock.frame = 0;
        self.clock.beat = Default::default();
        self.playing = true;
        self.retire = None;
    }
    fn schedule(&mut self, lookahead: u64) -> Result<()> {
        let c = &self.clock;
        let mut generated = 0;
        while !self.done && self.next.offset(c) < lookahead as f64 + 0.5 {
            generated += 1;
            if generated > QUEUE {
                return Err(Error::TooManySteps);
            }
            let index = match self.loop_plan {
                Some(plan) => match plan.position(self.index) {
                    Some(i) => i,
                    None => {
                        self.done = true;
                        break;
                    }
                },
                None => self.index,
            };
            let Some(step) = self.sequence.next_step(StepContext { index }) else {
                self.done = true;
                break;
            };
            let start = self.next;
            self.next = start.after(step.advance, c)?;
            self.index = self.index.checked_add(1).ok_or(Error::TooManySteps)?;
            if let Some(mut hit) = step.hit {
                sequence::unit_value(hit.velocity)?;
                if !hit.jitter_ms.is_finite() {
                    return Err(Error::Invalid("non-finite jitter"));
                }
                hit.shift = hit
                    .shift
                    .checked_add((hit.jitter_ms * c.rate as f64 / 1000.).round() as i64)
                    .ok_or(Error::TimeOverflow)?;
                if hit.shift < 0 && hit.shift.unsigned_abs() > lookahead {
                    return Err(Error::Invalid("lookahead exceeded"));
                }
                if self.pending.len() >= QUEUE {
                    return Err(Error::Capacity);
                }
                self.pending.push(Pending {
                    start,
                    end: self.next,
                    hit,
                });
            }
        }
        Ok(())
    }
    fn trigger(&mut self, hit: Hit, end: Stamp, frame: u64, mix: &mut Mixer) -> Result<()> {
        let mut c = TriggerContext {
            hit,
            end,
            frame,
            track: self.id,
            spec: Spec::new(hit),
            signals: self.playing,
            knobs: &mix.knobs,
            voices: &mut mix.voices,
            link: &mix.link,
            clock: &self.clock,
            layout: &self.layout,
            dropped: &mut mix.dropped,
            error: None,
        };
        self.tone.trigger(&mut c);
        if let Some(e) = c.error {
            return Err(e);
        }
        Ok(())
    }
    fn fire_due(&mut self, frame: u64, mix: &mut Mixer) -> Result<()> {
        // 生成順を保つ。未発音の候補だけが時計の変化に追従する。
        let mut i = 0;
        while i < self.pending.len() {
            let p = &mut self.pending[i];
            // 拍を通過したら、残りの遅延は絶対フレームで保持する。
            // その後テンポを変更してもミリ秒単位のずれは再換算しない。
            if p.hit.shift > 0 && matches!(p.start, Stamp::Beat(_)) && p.start.due(&self.clock, 0) {
                let at = transport::shifted_frame(self.clock.frame, p.hit.shift)?;
                p.start = Stamp::Frame(transport::Acc {
                    value: at as f64,
                    err: 0.,
                });
                p.hit.shift = 0;
            }
            if p.start.due(&self.clock, p.hit.shift) {
                let p = self.pending.remove(i);
                self.trigger(p.hit, p.end, frame, mix)?;
            } else {
                i += 1
            }
        }
        Ok(())
    }
}

pub struct Sequencer {
    song: u64,
    tracks: Vec<Track>,
    rate: u32,
    tempo: f64,
    meter: Meter,
    layout: Layout,
    knobs: Vec<Knob>,
    exposed: Vec<(String, Param)>,
    tempo_map: Vec<(f64, f64)>,
    lookahead: u64,
    sections: usize,
    music: Option<Music>,
    voice_limit: usize,
}
impl Sequencer {
    pub fn new(rate: u32, tempo: f64) -> Result<Self> {
        if rate == 0 {
            return Err(Error::Invalid("zero sample rate"));
        }
        // 同じ添字でも別の曲のトラックやパラメータには書き込ませない。
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let song = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| Error::Capacity)?;
        Ok(Self {
            song,
            tracks: vec![],
            rate,
            tempo: bpm(tempo)?,
            meter: Meter::default(),
            layout: Layout::Mono,
            knobs: vec![Knob::new(1., 0.0..=f32::MAX, None)?],
            exposed: vec![],
            tempo_map: vec![],
            lookahead: rate as u64 / 20,
            sections: 0,
            music: None,
            voice_limit: 128,
        })
    }
    pub fn set_voice_limit(&mut self, n: usize) -> Result<()> {
        if n == 0 {
            return Err(Error::Capacity);
        }
        self.voice_limit = n;
        Ok(())
    }
    pub fn set_lookahead(&mut self, t: Time) -> Result<()> {
        self.lookahead = t.count(self.rate)?;
        Ok(())
    }
    pub fn set_meter(&mut self, m: Meter) -> Result<()> {
        if !self.tracks.is_empty() {
            return Err(Error::Invalid("set song meter before adding tracks"));
        }
        self.meter = m;
        Ok(())
    }
    pub fn set_output_layout(&mut self, l: Layout) -> Result<()> {
        self.layout = l;
        Ok(())
    }
    pub fn master_gain(&self) -> Param {
        Param(0, self.song)
    }
    pub fn param(&mut self, v: f32, range: RangeInclusive<f32>) -> Result<Param> {
        let id = Param(self.knobs.len(), self.song);
        self.knobs.push(Knob::new(v, range, None)?);
        Ok(id)
    }
    pub fn set(&mut self, p: Param, v: f32) -> Result<()> {
        let knob = self
            .knobs
            .get_mut(p.0)
            .filter(|_| p.1 == self.song)
            .ok_or(Error::UnknownParam)?;
        knob.change(v, Smooth::Step, 0, self.rate)
    }
    pub fn automate(&mut self, p: Param, curve: Curve) -> Result<()> {
        let k = self
            .knobs
            .get_mut(p.0)
            .filter(|_| p.1 == self.song)
            .ok_or(Error::UnknownParam)?;
        if curve.points.iter().any(|(_, v)| !k.bounds.contains(v)) {
            return Err(Error::Invalid("automation out of bounds"));
        }
        k.curve = Some(curve);
        k.manual = false;
        Ok(())
    }
    pub fn expose(&mut self, name: &str, p: Param) -> Result<()> {
        if name.is_empty()
            || p.1 != self.song
            || p.0 >= self.knobs.len()
            || self.exposed.iter().any(|(n, _)| n == name)
        {
            return Err(Error::UnknownParam);
        }
        self.exposed.push((name.into(), p));
        Ok(())
    }
    pub fn parameters(&self) -> &[(String, Param)] {
        &self.exposed
    }
    pub fn state<T: Copy>(&self, v: T) -> (StateSender<T>, State<T>) {
        State::pair(v)
    }
    pub fn track(
        &mut self,
        tone: impl Tone + 'static,
        sequence: impl IntoSequence,
    ) -> Result<TrackId> {
        let sequence = sequence.into_sequence()?;
        let index = self.tracks.len();
        let id = TrackId {
            index,
            gain: Param(self.knobs.len(), self.song),
            speed: Param(self.knobs.len() + 1, self.song),
        };
        self.knobs.push(Knob::new(1., 0.0..=f32::MAX, Some(index))?);
        self.knobs
            .push(Knob::new(1., f32::MIN_POSITIVE..=f32::MAX, Some(index))?);
        self.tracks.push(Track {
            id,
            tone: Box::new(tone),
            sequence,
            input: false,
            clock: Clock::new(self.rate, self.meter),
            loop_plan: None,
            layout: self.layout.clone(),
            bus: vec![],
            main: true,
            matrix: None,
            detector: None,
            peak: 0.,
            next: Stamp::default(),
            index: 0,
            done: false,
            pending: Vec::with_capacity(QUEUE),
            tempo_change: None,
            section: None,
            playing: true,
            scene: Fader::constant(1.),
            retire: None,
        });
        Ok(id)
    }
    pub fn input_track(&mut self, _name: &str) -> Result<TrackId> {
        let id = self.track(tone_fn(|_| {}), generate(|_| None))?;
        self.tracks[id.index].input = true;
        Ok(id)
    }
    pub fn triggered_track(&mut self, tone: impl Tone + 'static) -> Result<TrackId> {
        self.track(tone, generate(|_| None))
    }
    fn get(&mut self, id: TrackId) -> Result<&mut Track> {
        self.tracks
            .get_mut(id.index)
            .filter(|t| t.id == id)
            .ok_or(Error::UnknownTrack)
    }
    pub fn set_main_output(&mut self, id: TrackId, on: bool) -> Result<()> {
        self.get(id)?.main = on;
        Ok(())
    }
    pub fn set_track_layout(&mut self, id: TrackId, l: Layout) -> Result<()> {
        self.get(id)?.layout = l;
        Ok(())
    }
    pub fn set_main_matrix(&mut self, id: TrackId, m: Matrix) -> Result<()> {
        self.get(id)?.matrix = Some(m);
        Ok(())
    }
    pub fn set_track_meter(&mut self, id: TrackId, m: Meter) -> Result<()> {
        self.get(id)?.clock.meter = m;
        Ok(())
    }
    pub fn set_track_tempo(&mut self, id: TrackId, t: Tempo) -> Result<()> {
        if let Tempo::Bpm(v) = t {
            bpm(v)?;
        }
        self.get(id)?.clock.tempo = t;
        Ok(())
    }
    pub fn set_track_loop(&mut self, id: TrackId, count: Loop) -> Result<()> {
        self.set_track_loop_with(id, count, LoopMode::Forward)
    }
    pub fn set_track_loop_with(&mut self, id: TrackId, count: Loop, mode: LoopMode) -> Result<()> {
        let t = self.get(id)?;
        let n = t
            .sequence
            .length()
            .ok_or(Error::Invalid("track needs a finite repeatable score"))?;
        t.loop_plan = Some(LoopPlan::new(n, count, mode)?);
        Ok(())
    }
    pub fn tempo_at(&mut self, beat: Time, v: f64) -> Result<()> {
        let Time::Beats(pos) = beat else {
            return Err(Error::Invalid("expected beats"));
        };
        if !pos.is_finite() || pos < 0. {
            return Err(Error::Invalid("invalid beat"));
        }
        let v = bpm(v)?;
        let i = self.tempo_map.partition_point(|p| p.0 < pos);
        if self.tempo_map.get(i).is_some_and(|p| p.0 == pos) {
            self.tempo_map[i].1 = v
        } else {
            self.tempo_map.insert(i, (pos, v))
        }
        Ok(())
    }
    pub fn duck(&mut self, target: TrackId, key: TrackId, settings: Duck) -> Result<()> {
        if key == target {
            return Err(Error::Invalid("self ducking"));
        }
        self.get(key)?;
        let d = Detector::new(key.index, settings, self.rate)?;
        self.get(target)?.detector = Some(d);
        Ok(())
    }
    pub fn section(&mut self, tracks: impl IntoIterator<Item = TrackId>) -> Result<Section> {
        let tracks = tracks.into_iter().collect::<Vec<_>>();
        if tracks.is_empty() {
            return Err(Error::Invalid("empty section"));
        }
        for (i, &id) in tracks.iter().enumerate() {
            let t = self.get(id)?;
            if tracks[..i].contains(&id) || t.section.is_some() || t.sequence.length().is_none() {
                return Err(Error::Invalid("section needs distinct repeatable tracks"));
            }
        }
        let s = Section(self.sections, self.song);
        self.sections += 1;
        for id in tracks {
            self.tracks[id.index].section = Some(s)
        }
        Ok(s)
    }
    pub fn arrange<T: Copy + Eq + Send + 'static>(
        &mut self,
        state: State<T>,
        plan: Arrangement<T>,
    ) -> Result<MusicStatus<T>> {
        if self.music.is_some() {
            return Err(Error::Invalid("one arrangement per song"));
        }
        for (_, m) in &plan.scenes {
            if m.section.1 != self.song || m.section.0 >= self.sections {
                return Err(Error::Invalid("missing section"));
            }
            for &(id, level) in &m.levels {
                if self.get(id)?.section != Some(m.section) || !level.is_finite() || level < 0. {
                    return Err(Error::Invalid("invalid section level"));
                }
            }
        }
        let (music, status) = Music::new(state, plan, self.rate)?;
        self.music = Some(music);
        Ok(status)
    }
    pub fn frames_for_bars(&self, bars: u32) -> Result<usize> {
        let end = bars as f64 * self.meter.beats();
        let (mut pos, mut tempo, mut sum) = (0., self.tempo, 0.);
        for &(at, b) in &self.tempo_map {
            if at >= end {
                break;
            }
            sum += (at - pos) / tempo;
            pos = at;
            tempo = b;
        }
        let n = ((sum + (end - pos) / tempo) * 60. * self.rate as f64).round();
        if !n.is_finite() || n >= usize::MAX as f64 {
            return Err(Error::TimeOverflow);
        }
        Ok(n as usize)
    }
    pub fn render_bars(self, bars: u32) -> Result<Vec<f32>> {
        self.render_bars_to(bars, Tracks::only([]).with_mix())?
            .mix
            .ok_or(Error::BufferLength)
    }
    pub fn render_bars_to(self, bars: u32, targets: Tracks<'_>) -> Result<Rendered> {
        let frames = self.frames_for_bars(bars)?;
        self.render_frames_to(frames, targets)
    }
    pub fn render_frames_to(self, frames: usize, targets: Tracks<'_>) -> Result<Rendered> {
        let mut mix = if targets.main {
            Some(silent(self.layout.samples_for(frames)?)?)
        } else {
            None
        };
        let mut stems = Vec::new();
        for id in targets.ids {
            let t = self.tracks.get(id.index).ok_or(Error::UnknownTrack)?;
            stems.push((id, silent(t.layout.samples_for(frames)?)?))
        }
        let n = self.voice_limit;
        let (control, mut engine) = self.prepare(n)?;
        control.start()?;
        let io = BlockIo::new(stems.iter_mut().map(|(id, x)| (*id, x.as_mut_slice())));
        engine.render_to(&mut BlockIo {
            main: mix.as_deref_mut(),
            inputs: targets.inputs,
            changes: targets.changes,
            ..io
        })?;
        Ok(Rendered { mix, stems })
    }
    /// ここで全バッファを確保する。再生は control.start() の後に始まる。
    pub fn prepare(mut self, voices: usize) -> Result<(Control, Engine)> {
        if voices == 0 {
            return Err(Error::Capacity);
        }
        let mut pool = Vec::new();
        pool.try_reserve_exact(voices)
            .map_err(|_| Error::Capacity)?;
        if self.layout.channels() > 4096 {
            return Err(Error::Capacity);
        }
        for t in &mut self.tracks {
            if t.layout.channels() > 4096 {
                return Err(Error::Capacity);
            }
            t.tone.validate(t.sequence.keys(), &t.layout)?;
            t.bus = silent(t.layout.channels())?;
            if t.main {
                if let Some(m) = &t.matrix {
                    m.check(&t.layout, &self.layout)?
                } else {
                    t.matrix = Some(Matrix::automatic(&t.layout, &self.layout)?)
                }
            }
            if let (Some(section), Some(music)) = (t.section, &self.music) {
                let current = music.current();
                t.playing = current.section == section;
                t.scene = Fader::constant(if t.playing { current.level(t.id) } else { 0. })
            }
        }
        let link = Arc::new(Link {
            song: self.song,
            commands: ArrayQueue::new(QUEUE),
            room: AtomicUsize::new(QUEUE),
            events: ArrayQueue::new(QUEUE),
            stop: Default::default(),
            active: (0..self.tracks.len())
                .map(|_| AtomicUsize::new(0))
                .collect(),
            dropped: Default::default(),
            position: Default::default(),
            rate: self.rate,
            bounds: self.knobs.iter().map(|k| k.bounds.clone()).collect(),
        });
        let engine = Engine {
            clock: Clock::new(self.rate, self.meter),
            tempo: Rate::new(self.tempo),
            tempo_map: self.tempo_map,
            map_index: 0,
            tempo_change: None,
            mixer: Mixer {
                voices: pool,
                link: link.clone(),
                knobs: self.knobs,
                dropped: 0,
            },
            tracks: self.tracks,
            output: self.layout,
            messages: Vec::with_capacity(QUEUE),
            playing: false,
            lookahead: self.lookahead,
            music: self.music,
        };
        Ok((Control(link), engine))
    }
}

struct Mixer {
    voices: Vec<Voice>,
    knobs: Vec<Knob>,
    link: Arc<Link>,
    dropped: u64,
}
pub struct Engine {
    clock: Clock,
    tempo: Rate,
    tempo_map: Vec<(f64, f64)>,
    map_index: usize,
    tempo_change: Option<(f64, f64, u64)>,
    mixer: Mixer,
    tracks: Vec<Track>,
    output: Layout,
    messages: Vec<Message>,
    playing: bool,
    lookahead: u64,
    music: Option<Music>,
}

impl Engine {
    pub fn output_layout(&self) -> &Layout {
        &self.output
    }
    pub fn position(&self) -> u64 {
        self.clock.frame
    }
    pub fn beat(&self) -> f64 {
        self.clock.beat.value
    }
    pub fn dropped_voices(&self) -> u64 {
        self.mixer.dropped
    }
    pub fn active_tag(&self, tag: u32) -> usize {
        self.mixer.voices.iter().filter(|v| v.tag() == tag).count()
    }
    pub fn render(&mut self, out: &mut [f32]) -> Result<()> {
        self.render_to(&mut BlockIo::mix(out))
    }
    fn check_io(&self, io: &BlockIo<'_>) -> Result<usize> {
        let mut n = None;
        let mut check = |size: usize, width: usize| -> Result<()> {
            if !size.is_multiple_of(width)
                || n.replace(size / width)
                    .is_some_and(|old| old != size / width)
            {
                return Err(Error::BufferLength);
            }
            Ok(())
        };
        if let Some(out) = &io.main {
            check(out.len(), self.output.channels())?
        }
        for (i, (id, out)) in io.stems.iter().enumerate() {
            let t = self
                .tracks
                .get(id.index)
                .filter(|t| t.id == *id)
                .ok_or(Error::UnknownTrack)?;
            if io.stems[..i].iter().any(|s| s.0 == *id) {
                return Err(Error::Invalid("duplicate stem"));
            }
            check(out.len(), t.bus.len())?;
        }
        for (i, (id, input)) in io.inputs.iter().enumerate() {
            let t = self
                .tracks
                .get(id.index)
                .filter(|t| t.id == *id && t.input)
                .ok_or(Error::UnknownTrack)?;
            if io.inputs[..i].iter().any(|s| s.0 == *id) || input.iter().any(|x| !x.is_finite()) {
                return Err(Error::Invalid("invalid input"));
            }
            check(input.len(), t.bus.len())?;
        }
        let n = n.ok_or(Error::BufferLength)?;
        self.clock
            .frame
            .checked_add(n as u64)
            .ok_or(Error::TimeOverflow)?;
        let mut prev = 0;
        for &c in io.changes {
            if c.offset < prev || c.offset >= n as u64 {
                return Err(Error::Invalid("change offset"));
            }
            prev = c.offset;
            self.mixer.link.check(c)?;
        }
        Ok(n)
    }
    pub fn render_to(&mut self, io: &mut BlockIo<'_>) -> Result<()> {
        let n = self.check_io(io)?;
        if n == 0 {
            return Ok(());
        }
        let link = &self.mixer.link;
        if link.stop.swap(false, Ordering::AcqRel) {
            self.playing = false;
            for v in self.mixer.voices.drain(..) {
                v.finish(link, self.clock.frame)
            }
            let mut returned = self.messages.len();
            self.messages.clear();
            while link.commands.pop().is_some() {
                returned += 1;
            }
            link.room.fetch_add(returned, Ordering::Release);
        }
        for _ in 0..QUEUE {
            let Some(msg) = link.commands.pop() else {
                break;
            };
            let i = self.messages.partition_point(|m| m.at <= msg.at);
            self.messages.insert(i, msg);
        }
        let mut changes = io.changes.iter().peekable();
        for i in 0..n {
            self.clock.sync(self.tempo);
            let frame = self.clock.frame;
            for t in &mut self.tracks {
                t.clock.sync(self.tempo)
            }
            for k in &mut self.mixer.knobs {
                let beat = k
                    .owner
                    .map_or(self.clock.beat.value, |j| self.tracks[j].clock.beat.value);
                k.update(frame, beat)
            }
            let due = self.messages.partition_point(|m| m.at <= frame);
            let mut triggers = 0;
            for i in 0..due {
                match self.messages[i].cmd {
                    Command::Start => self.playing = true,
                    Command::Set(c) => self.mixer.knobs[c.param.0].change(
                        c.value,
                        c.smooth,
                        frame,
                        self.clock.rate,
                    )?,
                    Command::Follow(p) => {
                        let k = &mut self.mixer.knobs[p.0];
                        k.manual = false;
                        k.update(
                            frame,
                            k.owner
                                .map_or(self.clock.beat.value, |j| self.tracks[j].clock.beat.value),
                        );
                    }
                    Command::Tempo(t, Some(id), when, _) => {
                        let tr = &mut self.tracks[id.index];
                        tr.tempo_change = Some((tr.clock.quantize(when), t));
                    }
                    Command::Tempo(Tempo::Bpm(b), None, when, length) => {
                        self.tempo_change =
                            Some((self.clock.quantize(when), b, length.count(self.clock.rate)?))
                    }
                    Command::Tempo(Tempo::Follow, None, _, _) => {
                        return Err(Error::Invalid("master tempo"))
                    }
                    Command::Fire(_, _) => triggers += 1,
                }
            }
            while changes.peek().is_some_and(|c| c.offset == i as u64) {
                let c = changes.next().unwrap();
                self.mixer.knobs[c.param.0].change(c.value, c.smooth, frame, self.clock.rate)?
            }
            if self.playing {
                self.update_clock();
                self.update_scene();
                if triggers > 0 {
                    for m in &self.messages[..due] {
                        if let Command::Fire(id, hit) = m.cmd {
                            let t = &mut self.tracks[id.index];
                            if t.playing {
                                t.trigger(
                                    hit,
                                    Stamp::Frame(transport::Acc {
                                        value: f64::MAX,
                                        ..Default::default()
                                    }),
                                    frame,
                                    &mut self.mixer,
                                )?;
                            }
                        }
                    }
                }
            }
            if due > 0 {
                self.messages.drain(..due);
                self.mixer.link.room.fetch_add(due, Ordering::Release);
            }
            let width = self.output.channels();
            let main = io
                .main
                .as_deref_mut()
                .map(|v| &mut v[i * width..(i + 1) * width]);
            if !self.playing {
                if let Some(dst) = main {
                    dst.fill(0.)
                }
                for (id, buf) in &mut io.stems {
                    let w = self.tracks[id.index].bus.len();
                    buf[i * w..(i + 1) * w].fill(0.)
                }
                continue;
            }
            for t in &mut self.tracks {
                t.bus.fill(0.);
                if t.playing || t.retire.is_some_and(|n| frame < n) {
                    if let Err(err) = t.schedule(self.lookahead) {
                        t.done = true;
                        t.pending.clear();
                        return Err(err);
                    }
                    t.fire_due(frame, &mut self.mixer)?;
                }
            }
            for (id, input) in &io.inputs {
                let bus = &mut self.tracks[id.index].bus;
                let w = bus.len();
                bus.copy_from_slice(&input[i * w..(i + 1) * w]);
            }
            self.mix_frame(main)?;
            for (id, buf) in &mut io.stems {
                let bus = &self.tracks[id.index].bus;
                let w = bus.len();
                buf[i * w..(i + 1) * w].copy_from_slice(bus);
            }
            self.clock.tick();
            self.tempo.advance();
            for t in &mut self.tracks {
                if t.playing || t.retire.is_some() {
                    t.clock.tick()
                }
            }
        }
        self.mixer
            .link
            .position
            .store(self.clock.frame, Ordering::Release);
        Ok(())
    }
    fn update_clock(&mut self) {
        while let Some(&(beat, b)) = self.tempo_map.get(self.map_index) {
            if !self.clock.reached(beat) {
                break;
            }
            self.tempo = Rate::new(b);
            self.map_index += 1;
        }
        if let Some((beat, b, frames)) = self.tempo_change {
            if self.clock.reached(beat) {
                self.tempo.ramp(b, frames);
                self.tempo_change = None
            }
        }
        self.clock.sync(self.tempo);
        for t in &mut self.tracks {
            if let Some((beat, tempo)) = t.tempo_change {
                if t.clock.reached(beat) {
                    t.clock.tempo = tempo;
                    t.tempo_change = None
                }
            }
            t.clock.sync(self.tempo);
        }
    }
    fn update_scene(&mut self) {
        let Some(music) = &mut self.music else { return };
        let frame = self.clock.frame;
        for t in &mut self.tracks {
            if t.retire.is_some_and(|stop| frame >= stop) {
                t.retire = None;
                t.pending.clear();
                self.mixer.voices.retain(|v| {
                    if v.id == t.id {
                        v.finish(&self.mixer.link, frame);
                        false
                    } else {
                        true
                    }
                });
            }
        }
        if let Some((i, fade, ease)) = music.update(&self.clock) {
            let m = &music.mixes[i];
            for t in &mut self.tracks {
                let Some(section) = t.section else { continue };
                if section == m.section {
                    if !t.playing {
                        t.restart();
                        t.scene = Fader::constant(0.);
                    }
                    t.scene.set(frame, fade, ease, m.level(t.id));
                } else if t.playing {
                    t.playing = false;
                    t.retire = Some(arrangement::fade_end(frame, fade));
                    t.scene.set(frame, fade, ease, 0.);
                }
            }
            self.mixer.link.notify(Notification {
                track: None,
                kind: EventKind::Transition,
                frame,
                name: "transition",
                tag: i as u32,
            });
        }
    }
    fn mix_frame(&mut self, main: Option<&mut [f32]>) -> Result<()> {
        let frame = self.clock.frame;
        let mut index = 0;
        let mixer = &mut self.mixer;
        while index < mixer.voices.len() {
            let v = &mut mixer.voices[index];
            let t = &mut self.tracks[v.id.index];
            let silent = !t.playing && t.retire.is_none_or(|n| n <= frame);
            let silent = silent || v.choked(frame);
            if silent || !v.mix(&mut t.bus, &t.layout, &t.clock, frame, &mixer.knobs)? {
                v.finish(&mixer.link, if silent { frame } else { frame + 1 });
                mixer.voices.remove(index);
            } else {
                index += 1
            }
        }
        for t in &mut self.tracks {
            let gain = mixer.knobs[t.id.gain.0].value * t.scene.gain(frame);
            t.peak = 0.;
            for x in &mut t.bus {
                *x *= gain;
                if !x.is_finite() {
                    return Err(Error::Invalid("track overflow"));
                }
                t.peak = t.peak.max(x.abs());
            }
        }
        // 全キーを減衰前に読み取る。トラックの登録順やメイン参加に依存しない。
        for i in 0..self.tracks.len() {
            if let Some(key) = self.tracks[i].detector.as_ref().map(|d| d.key) {
                let peak = self.tracks[key].peak;
                let t = &mut self.tracks[i];
                let factor = t.detector.as_mut().unwrap().gain(peak);
                for v in &mut t.bus {
                    *v *= factor
                }
            }
        }
        if let Some(out) = main {
            out.fill(0.);
            for t in &self.tracks {
                if t.main {
                    t.matrix.as_ref().unwrap().add(&t.bus, out)
                }
            }
            for v in out {
                *v *= mixer.knobs[0].value;
                if !v.is_finite() {
                    return Err(Error::Invalid("mix overflow"));
                }
            }
        }
        Ok(())
    }
}
