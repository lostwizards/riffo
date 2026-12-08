//! The part that runs on the audio thread: advances time sample by sample,
//! fires note events into the synthesizer and publishes the position.

use crate::sequence::{prepare, EvKind, Prepared, BEND_RANGE, DRUM_CHANNEL};
use riffo_core::library::TrackMix;
use riffo_core::score::{Score, TICKS_PER_QUARTER};
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

/// Samples rendered between scheduling decisions (~1.5 ms at 44.1 kHz).
const BLOCK: usize = 64;
const CLICK_STRONG: i32 = 76; // hi wood block
const CLICK_WEAK: i32 = 77; // low wood block

pub enum Command {
    Load(Arc<Score>),
    Play,
    Pause,
    Stop,
    SeekBar(usize),
    Tempo(u16),
    Metronome(bool),
    CountIn(bool),
    Loop { range: Option<(usize, usize)>, looping: bool },
    Mix(Vec<TrackMix>),
    Volume(f32),
    SoundFont(Arc<SoundFont>),
    /// The tuner's reference note: MIDI key, General MIDI program. Plays on
    /// its own synthesizer, so it sounds whatever the song is doing.
    Reference { key: u8, program: u8 },
    ReferenceOff,
}

/// How long a reference note rings, in seconds.
const REFERENCE_SECS: f64 = 3.0;

pub const MAX_TRACKS: usize = 64;
const MASTER_VOLUME: f32 = 0.8;

/// Position and status, written by the audio thread, read by the UI.
pub struct Shared {
    pub playing: AtomicBool,
    pub counting_in: AtomicBool,
    /// Index of the bar being played (score order, not play order).
    pub bar: AtomicU64,
    pub tick_in_bar: AtomicU32,
    /// Increments every time the loop jumps back to its start.
    pub loops: AtomicU32,
    /// Increments every time playback reaches the end on its own.
    pub finished: AtomicU32,
    pub count_in_beat: AtomicU32,
    /// Note-on counter per track, for activity lights.
    pub hits: Vec<AtomicU32>,
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            playing: AtomicBool::new(false),
            counting_in: AtomicBool::new(false),
            bar: AtomicU64::new(0),
            tick_in_bar: AtomicU32::new(0),
            loops: AtomicU32::new(0),
            finished: AtomicU32::new(0),
            count_in_beat: AtomicU32::new(0),
            hits: (0..MAX_TRACKS).map(|_| AtomicU32::new(0)).collect(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Stopped,
    CountIn { tick: f64, len: u32, next_click: u32 },
    Playing,
}

struct Pending {
    at: f64, // timeline position in ticks
    channel: i32,
    key: i32,
}

pub struct Engine {
    synth: Synthesizer,
    sample_rate: f64,
    rx: Receiver<Command>,
    shared: Arc<Shared>,
    seq: Option<Prepared>,
    state: State,
    tempo_pct: f64,
    metronome: bool,
    count_in: bool,
    range: Option<(usize, usize)>,
    looping: bool,
    mix: Vec<TrackMix>,
    /// Program each track's channels are set to now (the file's, or the chosen tone).
    programs_now: Vec<u8>,
    /// Position: index into the current order, and tick inside that bar.
    oi: usize,
    tick: f64,
    next_ev: usize,
    next_click: u32,
    /// Ticks played since start (for scheduling note-offs across bar changes).
    timeline: f64,
    pending: Vec<Pending>,
    left: Vec<f32>,
    right: Vec<f32>,
    /// The tuner's reference notes, and the note sounding with samples left.
    reference: Synthesizer,
    reference_on: Option<(i32, u64)>,
    ref_left: Vec<f32>,
    ref_right: Vec<f32>,
    /// What reached the synthesizer: (timeline, on?, channel, key). Tests only.
    #[cfg(test)]
    log: Vec<(f64, bool, i32, i32)>,
}

impl Engine {
    pub fn new(sound_font: &Arc<SoundFont>, sample_rate: u32, rx: Receiver<Command>, shared: Arc<Shared>) -> Result<Engine, String> {
        let mut settings = SynthesizerSettings::new(sample_rate as i32);
        settings.block_size = BLOCK;
        settings.maximum_polyphony = 96;
        let mut synth = Synthesizer::new(sound_font, &settings).map_err(|e| format!("{e:?}"))?;
        // The built-in set is mixed quietly; lift it to a comfortable level.
        synth.set_master_volume(MASTER_VOLUME);
        let mut reference = Synthesizer::new(sound_font, &settings).map_err(|e| format!("{e:?}"))?;
        reference.set_master_volume(MASTER_VOLUME);
        Ok(Engine {
            synth,
            sample_rate: sample_rate as f64,
            rx,
            shared,
            seq: None,
            state: State::Stopped,
            tempo_pct: 100.0,
            metronome: false,
            count_in: false,
            range: None,
            looping: false,
            mix: Vec::new(),
            programs_now: Vec::new(),
            oi: 0,
            tick: 0.0,
            next_ev: 0,
            next_click: 0,
            timeline: 0.0,
            pending: Vec::new(),
            left: vec![0.0; BLOCK],
            right: vec![0.0; BLOCK],
            reference,
            reference_on: None,
            ref_left: vec![0.0; BLOCK],
            ref_right: vec![0.0; BLOCK],
            #[cfg(test)]
            log: Vec::new(),
        })
    }

    fn order(&self) -> Vec<usize> {
        let Some(seq) = &self.seq else { return Vec::new() };
        match self.range {
            Some((a, b)) => (a..=b.min(seq.bar_len.len().saturating_sub(1))).collect(),
            None => seq.order.clone(),
        }
    }

    fn current_bar(&self) -> Option<usize> {
        self.order().get(self.oi).copied()
    }

    fn all_off(&mut self) {
        self.synth.note_off_all(false);
        for ch in 0..16 {
            self.synth.process_midi_message(ch, 0xE0, 0, 64); // centre pitch bend
        }
        self.pending.clear();
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Load(score) => {
                self.all_off();
                let seq = prepare(&score);
                Self::setup_channels(&mut self.synth, &seq);
                self.programs_now = seq.programs.clone();
                self.mix = vec![TrackMix::default(); seq.channels.len()];
                self.seq = Some(seq);
                self.state = State::Stopped;
                self.range = None;
                self.oi = 0;
                self.reset_bar_cursor(0.0);
                self.publish();
            }
            Command::Play => {
                if self.seq.is_none() || self.state != State::Stopped {
                    return;
                }
                if self.oi >= self.order().len() {
                    self.oi = 0;
                    self.reset_bar_cursor(0.0);
                }
                self.state = if self.count_in {
                    let bar = self.current_bar().unwrap_or(0);
                    let (num, den) = self.seq.as_ref().map(|s| s.bar_sig[bar]).unwrap_or((4, 4));
                    State::CountIn { tick: 0.0, len: num as u32 * TICKS_PER_QUARTER * 4 / den as u32, next_click: 0 }
                } else {
                    State::Playing
                };
            }
            Command::Pause => {
                self.state = State::Stopped;
                self.all_off();
            }
            Command::Stop => {
                self.state = State::Stopped;
                self.all_off();
                self.oi = 0;
                self.reset_bar_cursor(0.0);
            }
            Command::SeekBar(bar) => {
                self.all_off();
                let order = self.order();
                self.oi = order.iter().position(|&b| b == bar).or_else(|| order.iter().position(|&b| b >= bar)).unwrap_or(0);
                self.reset_bar_cursor(0.0);
                if let State::CountIn { .. } = self.state {
                    self.state = State::Playing;
                }
            }
            Command::Tempo(pct) => self.tempo_pct = pct.clamp(10, 300) as f64,
            Command::Metronome(on) => self.metronome = on,
            Command::CountIn(on) => self.count_in = on,
            Command::Loop { range, looping } => {
                let bar = self.current_bar();
                self.range = range;
                self.looping = looping;
                let order = self.order();
                // Keep the position if it's inside the new range, otherwise jump to its start.
                match bar.and_then(|b| order.iter().position(|&x| x == b)) {
                    Some(i) => self.oi = i,
                    None => {
                        self.all_off();
                        self.oi = 0;
                        self.reset_bar_cursor(0.0);
                    }
                }
            }
            Command::Mix(mix) => {
                self.mix = mix;
                self.apply_tones();
            }
            Command::Volume(v) => self.synth.set_master_volume(v.clamp(0.0, 2.0)),
            Command::SoundFont(sf) => {
                let mut settings = SynthesizerSettings::new(self.sample_rate as i32);
                settings.block_size = BLOCK;
                settings.maximum_polyphony = 96;
                if let Ok(synth) = Synthesizer::new(&sf, &settings) {
                    let volume = self.synth.get_master_volume();
                    self.synth = synth;
                    self.synth.set_master_volume(volume);
                    self.pending.clear();
                    if let Some(seq) = &self.seq {
                        Self::setup_channels(&mut self.synth, seq);
                        self.programs_now = seq.programs.clone();
                    }
                    self.apply_tones();
                }
                if let Ok(r) = Synthesizer::new(&sf, &settings) {
                    self.reference = r;
                    self.reference.set_master_volume(MASTER_VOLUME);
                    self.reference_on = None;
                }
            }
            Command::Reference { key, program } => {
                if let Some((old, _)) = self.reference_on.take() {
                    self.reference.note_off(0, old);
                }
                self.reference.process_midi_message(0, 0xC0, program as i32, 0);
                self.reference.note_on(0, key as i32, 100);
                self.reference_on = Some((key as i32, (REFERENCE_SECS * self.sample_rate) as u64));
            }
            Command::ReferenceOff => {
                if let Some((old, _)) = self.reference_on.take() {
                    self.reference.note_off(0, old);
                }
            }
        }
        self.publish();
    }

    /// Puts the cursor at `tick` in the current bar, skipping what comes before it (seeking).
    /// Instruments on every track channel (and its effect channel), and a
    /// pitch-bend range wide enough for slides.
    fn setup_channels(synth: &mut Synthesizer, seq: &Prepared) {
        for ((&ch, &fx), &program) in seq.channels.iter().zip(&seq.fx_channels).zip(&seq.programs) {
            for c in [ch, fx] {
                if c == DRUM_CHANNEL {
                    continue;
                }
                synth.process_midi_message(c as i32, 0xC0, program as i32, 0);
                // RPN 0 (pitch-bend range) = BEND_RANGE semitones.
                synth.process_midi_message(c as i32, 0xB0, 0x65, 0);
                synth.process_midi_message(c as i32, 0xB0, 0x64, 0);
                synth.process_midi_message(c as i32, 0xB0, 0x06, BEND_RANGE as i32);
                synth.process_midi_message(c as i32, 0xB0, 0x26, 0);
                synth.process_midi_message(c as i32, 0xB0, 0x65, 127);
                synth.process_midi_message(c as i32, 0xB0, 0x64, 127);
            }
        }
    }

    /// Switches tracks to the guitar sound picked in the mixer.
    fn apply_tones(&mut self) {
        let Some(seq) = &self.seq else { return };
        for t in 0..seq.programs.len() {
            let program = self.mix.get(t).map(|m| m.tone.program(seq.programs[t])).unwrap_or(seq.programs[t]);
            if self.programs_now.get(t) == Some(&program) {
                continue;
            }
            for c in [seq.channels[t], seq.fx_channels[t]] {
                if c != DRUM_CHANNEL {
                    self.synth.process_midi_message(c as i32, 0xC0, program as i32, 0);
                }
            }
            if let Some(p) = self.programs_now.get_mut(t) {
                *p = program;
            }
        }
    }

    fn reset_bar_cursor(&mut self, tick: f64) {
        self.tick = tick;
        let Some(bar) = self.current_bar() else { return };
        let Some(seq) = &self.seq else { return };
        self.next_ev = seq.bars[bar].partition_point(|e| (e.at as f64) < tick);
        let unit = TICKS_PER_QUARTER * 4 / seq.bar_sig[bar].1 as u32;
        self.next_click = (tick / unit as f64).ceil() as u32;
    }

    /// Moves into the next bar while playing. `carry` is how far playback has
    /// already gone into it; everything from the bar's start is still due
    /// (skipping events before `carry` dropped every downbeat).
    fn enter_bar(&mut self, carry: f64) {
        self.tick = carry;
        self.next_ev = 0;
        self.next_click = 0;
    }

    fn publish(&self) {
        let s = &self.shared;
        s.playing.store(self.state != State::Stopped, Ordering::Relaxed);
        s.counting_in.store(matches!(self.state, State::CountIn { .. }), Ordering::Relaxed);
        if let Some(bar) = self.current_bar() {
            s.bar.store(bar as u64, Ordering::Relaxed);
        }
        s.tick_in_bar.store(self.tick as u32, Ordering::Relaxed);
    }

    fn audible(&self, track: usize) -> bool {
        let any_solo = self.mix.iter().any(|m| m.solo);
        match self.mix.get(track) {
            Some(m) if any_solo => m.solo,
            Some(m) => !m.mute,
            None => !any_solo,
        }
    }

    fn click(&mut self, strong: bool) {
        let (key, vel) = if strong { (CLICK_STRONG, 127) } else { (CLICK_WEAK, 100) };
        self.synth.note_on(DRUM_CHANNEL as i32, key, vel);
        self.pending.push(Pending { at: self.timeline + 120.0, channel: DRUM_CHANNEL as i32, key });
    }

    fn ticks_per_sample(&self, bar: usize) -> f64 {
        // The count-in clicks at the tempo the music starts with.
        let tick = if self.state == State::Playing { self.tick as u32 } else { 0 };
        let bpm = self.seq.as_ref().map(|s| s.tempo_at(bar, tick) as f64).unwrap_or(120.0) * self.tempo_pct / 100.0;
        bpm / 60.0 * TICKS_PER_QUARTER as f64 / self.sample_rate
    }

    /// Fires everything due at the current position.
    fn fire_due(&mut self) {
        // Note-offs
        let now = self.timeline;
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i].at <= now {
                let p = self.pending.swap_remove(i);
                self.synth.note_off(p.channel, p.key);
                #[cfg(test)]
                self.log.push((now, false, p.channel, p.key));
            } else {
                i += 1;
            }
        }

        match self.state {
            State::Stopped => {}
            State::CountIn { tick, len, next_click } => {
                let bar = self.current_bar().unwrap_or(0);
                let (num, den) = self.seq.as_ref().map(|s| s.bar_sig[bar]).unwrap_or((4, 4));
                let unit = TICKS_PER_QUARTER * 4 / den as u32;
                if next_click < num as u32 && tick >= (next_click * unit) as f64 {
                    self.click(next_click == 0);
                    self.shared.count_in_beat.store(next_click + 1, Ordering::Relaxed);
                    self.state = State::CountIn { tick, len, next_click: next_click + 1 };
                }
                if tick >= len as f64 {
                    self.state = State::Playing;
                    self.shared.count_in_beat.store(0, Ordering::Relaxed);
                    self.fire_due();
                }
            }
            State::Playing => {
                let Some(bar) = self.current_bar() else { return };
                // Metronome
                if self.metronome {
                    let (num, den) = self.seq.as_ref().unwrap().bar_sig[bar];
                    let unit = TICKS_PER_QUARTER * 4 / den as u32;
                    while self.next_click < num as u32 && (self.next_click * unit) as f64 <= self.tick {
                        let strong = self.next_click == 0;
                        self.next_click += 1;
                        self.click(strong);
                    }
                }
                // Notes
                loop {
                    let ev = {
                        let seq = self.seq.as_ref().unwrap();
                        match seq.bars[bar].get(self.next_ev) {
                            Some(e) if (e.at as f64) <= self.tick => *e,
                            _ => break,
                        }
                    };
                    self.next_ev += 1;
                    let track = ev.track as usize;
                    let seq = self.seq.as_ref().unwrap();
                    let channel = if ev.fx { seq.fx_channels[track] } else { seq.channels[track] } as i32;
                    match ev.kind {
                        EvKind::On { key, vel, dur } => {
                            if !self.audible(track) {
                                continue;
                            }
                            let gain = self.mix.get(track).map(|m| m.volume).unwrap_or(1.0);
                            let vel = ((vel as f32) * gain).round().clamp(1.0, 127.0) as i32;
                            // Re-striking a key ends the previous note now; its own pending
                            // release would otherwise land just after this note-on and cut it.
                            let before = self.pending.len();
                            self.pending.retain(|p| !(p.channel == channel && p.key == key as i32));
                            if self.pending.len() != before {
                                self.synth.note_off(channel, key as i32);
                            }
                            self.synth.note_on(channel, key as i32, vel);
                            #[cfg(test)]
                            self.log.push((self.timeline, true, channel, key as i32));
                            if let Some(h) = self.shared.hits.get(track) {
                                h.fetch_add(1, Ordering::Relaxed);
                            }
                            // Time the release from when the note was due, not from this block
                            // (which may start a little later).
                            let late = (self.tick - ev.at as f64).max(0.0);
                            self.pending.push(Pending { at: self.timeline - late + dur as f64, channel, key: key as i32 });
                        }
                        EvKind::Bend { semitones } => {
                            let v = (8192.0 + semitones as f64 / BEND_RANGE as f64 * 8191.0).clamp(0.0, 16383.0) as i32;
                            self.synth.process_midi_message(channel, 0xE0, v & 0x7f, v >> 7);
                        }
                    }
                }
            }
        }
    }

    /// Moves time forward by `ticks`, handling bar changes, loops and the end.
    fn advance(&mut self, ticks: f64) {
        self.timeline += ticks;
        match &mut self.state {
            State::Stopped => {}
            State::CountIn { tick, .. } => *tick += ticks,
            State::Playing => {
                self.tick += ticks;
                while let Some(bar) = self.current_bar() {
                    let len = self.seq.as_ref().unwrap().bar_len[bar] as f64;
                    if self.tick < len {
                        break;
                    }
                    let carry = self.tick - len;
                    self.oi += 1;
                    if self.oi >= self.order().len() {
                        if self.looping {
                            self.oi = 0;
                            self.shared.loops.fetch_add(1, Ordering::Relaxed);
                            self.all_off();
                        } else {
                            // Reached the end: stop and rewind to the start of the song/range.
                            self.state = State::Stopped;
                            self.all_off();
                            self.oi = 0;
                            self.reset_bar_cursor(0.0);
                            self.shared.finished.fetch_add(1, Ordering::Relaxed);
                            break;
                        }
                    }
                    self.enter_bar(carry);
                }
            }
        }
    }

    /// Fills interleaved output frames. Called from the audio callback.
    pub fn render_interleaved(&mut self, out: &mut [f32], channels: usize) {
        while let Ok(cmd) = self.rx.try_recv() {
            self.handle(cmd);
        }
        let frames = out.len() / channels.max(1);
        let mut done = 0;
        while done < frames {
            let n = BLOCK.min(frames - done);
            self.fire_due();
            self.synth.render(&mut self.left[..n], &mut self.right[..n]);
            // The reference note rings for a while, then fades out by itself.
            self.reference.render(&mut self.ref_left[..n], &mut self.ref_right[..n]);
            for i in 0..n {
                self.left[i] += self.ref_left[i];
                self.right[i] += self.ref_right[i];
            }
            if let Some((key, left)) = &mut self.reference_on {
                *left = left.saturating_sub(n as u64);
                if *left == 0 {
                    let key = *key;
                    self.reference.note_off(0, key);
                    self.reference_on = None;
                }
            }
            for i in 0..n {
                let frame = &mut out[(done + i) * channels..(done + i + 1) * channels];
                match channels {
                    1 => frame[0] = (self.left[i] + self.right[i]) * 0.5,
                    _ => {
                        frame[0] = self.left[i];
                        frame[1] = self.right[i];
                        for s in frame.iter_mut().skip(2) {
                            *s = 0.0;
                        }
                    }
                }
            }
            let bar = self.current_bar().unwrap_or(0);
            let tps = self.ticks_per_sample(bar);
            self.advance(tps * n as f64);
            done += n;
        }
        self.publish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use riffo_core::demo::demo_score;
    use std::sync::mpsc::channel;

    fn engine() -> (Engine, std::sync::mpsc::Sender<Command>, Arc<Shared>) {
        let sf = crate::sound_font().unwrap();
        let (tx, rx) = channel();
        let shared = Arc::new(Shared::default());
        let e = Engine::new(&sf, 44100, rx, shared.clone()).unwrap();
        (e, tx, shared)
    }

    fn run_seconds(e: &mut Engine, secs: f64) -> f32 {
        let mut buf = vec![0.0f32; 1024 * 2];
        let mut peak = 0.0f32;
        let blocks = (secs * 44100.0 / 1024.0).ceil() as usize;
        for _ in 0..blocks {
            e.render_interleaved(&mut buf, 2);
            peak = buf.iter().fold(peak, |p, s| p.max(s.abs()));
        }
        peak
    }

    #[test]
    fn reference_note_sounds_without_a_song() {
        let (mut e, tx, _) = engine();
        assert!(run_seconds(&mut e, 0.2) < 1e-4, "silent at first");
        tx.send(Command::Reference { key: 40, program: 25 }).unwrap();
        assert!(run_seconds(&mut e, 0.5) > 0.01, "reference note should sound");
        tx.send(Command::ReferenceOff).unwrap();
        run_seconds(&mut e, 2.0);
        assert!(run_seconds(&mut e, 0.2) < 1e-3, "and stop when told");
    }

    #[test]
    fn plays_the_demo_and_stops_at_the_end() {
        let (mut e, tx, shared) = engine();
        tx.send(Command::Load(Arc::new(demo_score()))).unwrap();
        tx.send(Command::Play).unwrap();
        let peak = run_seconds(&mut e, 2.6); // 112 bpm: a bar lasts 2.14 s
        assert!(peak > 0.01, "should produce sound, peak {peak}");
        assert_eq!(shared.bar.load(Ordering::Relaxed), 1);
        run_seconds(&mut e, 40.0); // 18 bars with the repeat and a held last chord: about 40 s
        assert!(!shared.playing.load(Ordering::Relaxed));
        assert_eq!(shared.finished.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn loops_a_range_at_half_speed() {
        let (mut e, tx, shared) = engine();
        tx.send(Command::Load(Arc::new(demo_score()))).unwrap();
        tx.send(Command::Loop { range: Some((2, 3)), looping: true }).unwrap();
        tx.send(Command::Tempo(50)).unwrap();
        tx.send(Command::Play).unwrap();
        run_seconds(&mut e, 0.1);
        assert_eq!(shared.bar.load(Ordering::Relaxed), 2);
        // Two bars at half speed = 8.6 s per loop.
        run_seconds(&mut e, 10.5);
        assert_eq!(shared.loops.load(Ordering::Relaxed), 1);
        assert_eq!(shared.bar.load(Ordering::Relaxed), 2);
        assert!(shared.playing.load(Ordering::Relaxed));
    }

    #[test]
    fn count_in_delays_the_start_by_one_bar() {
        let (mut e, tx, shared) = engine();
        tx.send(Command::Load(Arc::new(demo_score()))).unwrap();
        tx.send(Command::CountIn(true)).unwrap();
        tx.send(Command::Play).unwrap();
        run_seconds(&mut e, 1.0);
        assert!(shared.counting_in.load(Ordering::Relaxed));
        assert_eq!(shared.tick_in_bar.load(Ordering::Relaxed), 0);
        run_seconds(&mut e, 2.0);
        assert!(!shared.counting_in.load(Ordering::Relaxed));
        assert!(shared.tick_in_bar.load(Ordering::Relaxed) > 0);
    }

    fn ons(e: &Engine) -> usize {
        e.log.iter().filter(|l| l.1).count()
    }

    /// One track, one bar of 4/4 per entry, each bar four quarter notes of the given fret on string 1.
    fn repeated_notes(bars: usize) -> Score {
        use riffo_core::score::*;
        let beat = |fret| Beat { notes: vec![Note::new(1, fret)], ..Default::default() };
        let bar = Bar { voices: vec![Voice { beats: vec![beat(0), beat(0), beat(0), beat(0)] }] };
        let mut s = Score {
            title: "t".into(),
            tempo: 97.0, // an awkward tempo so blocks never line up with beats
            master_bars: vec![MasterBar::default(); bars],
            tracks: vec![Track { name: "g".into(), tuning: vec![64, 59, 55, 50, 45, 40], program: 25, bars: vec![bar; bars], ..Default::default() }],
            ..Default::default()
        };
        s.normalize();
        s
    }

    #[test]
    fn every_note_is_played_including_downbeats() {
        let (mut e, tx, _) = engine();
        let score = demo_score();
        // Counted in playing order: the verse repeats.
        let p = prepare(&score);
        let expected: usize = p.order.iter().flat_map(|&b| &p.bars[b]).filter(|ev| matches!(ev.kind, EvKind::On { .. })).count();
        tx.send(Command::Load(Arc::new(score))).unwrap();
        tx.send(Command::Play).unwrap();
        run_seconds(&mut e, 42.0);
        assert_eq!(ons(&e), expected);

        let (mut e, tx, _) = engine();
        tx.send(Command::Load(Arc::new(repeated_notes(8)))).unwrap();
        tx.send(Command::Play).unwrap();
        run_seconds(&mut e, 21.0);
        assert_eq!(ons(&e), 32);
    }

    #[test]
    fn a_repeated_note_is_not_cut_off_by_the_previous_ones_release() {
        let (mut e, tx, _) = engine();
        tx.send(Command::Load(Arc::new(repeated_notes(8)))).unwrap();
        tx.send(Command::Play).unwrap();
        run_seconds(&mut e, 21.0);
        // After each note-on, the key must stay down for (almost) a quarter note.
        for (i, on) in e.log.iter().enumerate().filter(|(_, l)| l.1) {
            let off = e.log[i + 1..].iter().find(|l| !l.1 && l.3 == on.3).map(|l| l.0).unwrap_or(f64::MAX);
            assert!(off - on.0 > 900.0, "note at {:.0} released after {:.0} ticks", on.0, off - on.0);
        }
    }

    #[test]
    fn tone_switches_the_guitar_sound_and_back() {
        use riffo_core::library::GuitarTone;
        let (mut e, tx, _) = engine();
        tx.send(Command::Load(Arc::new(demo_score()))).unwrap();
        run_seconds(&mut e, 0.01);
        let original = e.programs_now[0];
        tx.send(Command::Mix(vec![TrackMix { tone: GuitarTone::Overdrive, ..Default::default() }; 3])).unwrap();
        run_seconds(&mut e, 0.01);
        assert_eq!(e.programs_now[0], 29);
        tx.send(Command::Mix(vec![TrackMix { tone: GuitarTone::Clean, ..Default::default() }; 3])).unwrap();
        run_seconds(&mut e, 0.01);
        assert_eq!(e.programs_now[0], 27);
        tx.send(Command::Mix(vec![TrackMix::default(); 3])).unwrap();
        run_seconds(&mut e, 0.01);
        assert_eq!(e.programs_now[0], original);
    }

    #[test]
    fn muted_tracks_are_silent() {
        let (mut e, tx, _) = engine();
        tx.send(Command::Load(Arc::new(demo_score()))).unwrap();
        tx.send(Command::Mix(vec![TrackMix { mute: true, ..Default::default() }; 3])).unwrap();
        tx.send(Command::Play).unwrap();
        let peak = run_seconds(&mut e, 2.0);
        assert!(peak < 1e-4, "muted playback should be silent, peak {peak}");
    }
}
