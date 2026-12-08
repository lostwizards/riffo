//! Turns a `Score` into per-bar note events the audio thread can play.
//! Pure data, no audio: unit-testable.

use riffo_core::score::*;

pub const DRUM_CHANNEL: u8 = 9;
/// Delay between strings when a chord is strummed (~7 ms at 120 bpm).
const STRUM_TICKS: u32 = 14;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EvKind {
    /// Strike `key`; it is released `dur` ticks later.
    On { key: u8, vel: u8, dur: u32 },
    /// Pitch bend in semitones (0 = none), within ±`BEND_RANGE`.
    Bend { semitones: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ev {
    /// Tick offset from the start of the bar.
    pub at: u32,
    pub track: u16,
    /// Played on the track's effect channel: notes that bend, slide or ring
    /// into the next one. Pitch bends move a whole channel, so they get their
    /// own to leave the rest of the chord alone.
    pub fx: bool,
    pub kind: EvKind,
}

/// Pitch-bend range set on every channel, in semitones (slides span up to an octave).
pub const BEND_RANGE: f32 = 12.0;

#[derive(Debug, Clone)]
pub struct Prepared {
    /// Events per bar, sorted by `at`.
    pub bars: Vec<Vec<Ev>>,
    pub bar_len: Vec<u32>,
    /// Tempo at the start of each bar (quarter BPM).
    pub bar_tempo: Vec<f32>,
    /// Tempo changes inside each bar, `(tick, bpm)` from tick 0 on: gradual
    /// rit./accel., tempo marks on a beat, fermatas (held at half speed).
    pub tempo_steps: Vec<Vec<(u32, f32)>>,
    pub bar_sig: Vec<(u8, u8)>,
    /// Bars in playing order (repeats unfolded).
    pub order: Vec<usize>,
    pub channels: Vec<u8>,
    /// Effect channel per track (the main channel when none is free).
    pub fx_channels: Vec<u8>,
    pub programs: Vec<u8>,
}

/// MIDI channel for every track: drums on 9, others share 0–15 without 9.
pub fn channels_for(score: &Score) -> Vec<u8> {
    let mut next = 0u8;
    score
        .tracks
        .iter()
        .map(|t| {
            if t.percussion {
                DRUM_CHANNEL
            } else {
                let ch = next;
                next = (next + 1) % 15;
                if ch >= DRUM_CHANNEL {
                    ch + 1
                } else {
                    ch
                }
            }
        })
        .collect()
}

/// A second channel per pitched track for bends and slides, while channels last.
pub fn fx_channels_for(score: &Score, channels: &[u8]) -> Vec<u8> {
    let mut free: Vec<u8> = (0..16u8).filter(|c| *c != DRUM_CHANNEL && !channels.contains(c)).collect();
    free.reverse();
    score
        .tracks
        .iter()
        .zip(channels)
        .map(|(t, &main)| if t.percussion { main } else { free.pop().unwrap_or(main) })
        .collect()
}

/// Sounding pitch of a natural harmonic at a given fret, above the open string.
fn natural_harmonic_offset(fret: u8) -> Option<u8> {
    match fret {
        12 => Some(12),
        7 | 19 => Some(19),
        5 | 24 => Some(24),
        4 | 9 | 16 => Some(28),
        3 => Some(31),
        _ => None,
    }
}

fn has_pitch_fx(n: &Note) -> bool {
    n.bend != 0.0 || n.vibrato || n.slide != Slide::None || n.hammer
}

/// The note last played on a string, for ties, legato and slides.
#[derive(Clone, Copy)]
struct StringVoice {
    /// Where its note-on is: bar and index in that bar's events.
    bar: usize,
    idx: usize,
    /// Key the synth is actually holding, and the bend now applied to it.
    base: u8,
    semi: f32,
    /// When this note (not the voice) started and how long it lasts.
    start_bar: usize,
    start: u32,
    len: u32,
    fx: bool,
    hammer: bool,
    slide: Slide,
}

/// Gliding pitch bend from `a` to `b` semitones between ticks `t0` and `t1` of a bar.
fn ramp(evs: &mut Vec<Ev>, track: u16, t0: u32, t1: u32, a: f32, b: f32) {
    let steps = ((t1.saturating_sub(t0)) / 20).clamp(1, 12);
    for i in 1..=steps {
        let f = i as f32 / steps as f32;
        evs.push(Ev { at: t0 + (t1 - t0) * i / steps, track, fx: true, kind: EvKind::Bend { semitones: a + (b - a) * f } });
    }
}

pub fn prepare(score: &Score) -> Prepared {
    let n = score.master_bars.len();
    let bar_len: Vec<u32> = (0..n).map(|i| score.bar_ticks(i)).collect();
    let mut bars: Vec<Vec<Ev>> = vec![Vec::new(); n];
    let (bar_tempo, tempo_steps) = tempo_map(score, &bar_len);

    for (ti, track) in score.tracks.iter().enumerate() {
        let tr = ti as u16;
        let voices = track.bars.iter().map(|b| b.voices.len()).max().unwrap_or(0);
        for v in 0..voices {
            let loudness = beat_velocities(track, v, n);
            let mut last: [Option<StringVoice>; 16] = [None; 16];
            for (bi, bar) in track.bars.iter().enumerate().take(n) {
                let Some(voice) = bar.voices.get(v) else {
                    last = [None; 16];
                    continue;
                };
                let mut t = 0u32;
                for (k, beat) in voice.beats.iter().enumerate() {
                    let base_vel = loudness[bi].get(k).copied().unwrap_or(NORMAL_VELOCITY);
                    let len = beat.ticks();
                    if len == 0 {
                        // Grace note: a quick note just before the beat.
                        if beat.grace && !track.percussion {
                            for note in &beat.notes {
                                let at = t.saturating_sub(60);
                                bars[bi].push(Ev { at, track: tr, fx: false, kind: EvKind::On { key: track.pitch(note), vel: (base_vel - 12).clamp(1, 127) as u8, dur: 60 } });
                            }
                        }
                        continue;
                    }
                    if t >= bar_len[bi] {
                        break; // overfull bar: ignore the excess
                    }
                    let mut struck = [false; 16];
                    // Strum: chords roll from the lowest string up instead of hitting as a block.
                    let chord = beat.notes.iter().filter(|n| !n.tie).count() >= 2 && !track.percussion;
                    let mut order: Vec<&Note> = beat.notes.iter().collect();
                    if chord {
                        order.sort_by_key(|a| std::cmp::Reverse(a.string));
                    }
                    let strum_step = if chord { (len / 4 / order.len().max(1) as u32).min(STRUM_TICKS) } else { 0 };
                    // Only one note of a beat can bend on its own channel.
                    let fx_ok = !track.percussion && beat.notes.iter().filter(|n| has_pitch_fx(n)).count() == 1;
                    let mut strum_index = 0u32;
                    for note in order {
                        let s = (note.string as usize).min(15);
                        let prev = last[s];
                        if note.tie && !track.percussion {
                            if let Some(p) = prev {
                                if let EvKind::On { dur, .. } = &mut bars[p.bar][p.idx].kind {
                                    *dur += len;
                                }
                                last[s] = Some(StringVoice { start_bar: bi, start: t, len, hammer: note.hammer, slide: note.slide, ..p });
                                struck[s] = true;
                                continue;
                            }
                        }
                        let mut key = track.pitch(note);
                        if !track.percussion {
                            let open = track.pitch(&Note { fret: 0, ..note.clone() });
                            key = match note.harmonic {
                                Harmonic::Natural => natural_harmonic_offset(note.fret).map(|o| (open as u16 + o as u16).min(127) as u8).unwrap_or(key),
                                Harmonic::Artificial | Harmonic::Tapped => key.saturating_add(12).min(127),
                                Harmonic::Pinch => key.saturating_add(19).min(127),
                                _ => key,
                            };
                        }

                        // Hammer-on, pull-off or legato slide from the previous note on
                        // this string: the same sound carries on, its pitch moves.
                        if let Some(p) = prev.filter(|p| p.fx && (p.hammer || p.slide == Slide::Legato) && !track.percussion) {
                            let semi = key as f32 - p.base as f32;
                            if semi.abs() <= BEND_RANGE {
                                if let EvKind::On { dur, .. } = &mut bars[p.bar][p.idx].kind {
                                    *dur += len;
                                }
                                if p.slide == Slide::Legato {
                                    let end = p.start + p.len;
                                    let r = (p.len / 3).clamp(40, 240);
                                    ramp(&mut bars[p.start_bar], tr, end.saturating_sub(r), end.saturating_sub(1), p.semi, semi);
                                }
                                bars[bi].push(Ev { at: t, track: tr, fx: true, kind: EvKind::Bend { semitones: semi } });
                                let me = StringVoice { semi, start_bar: bi, start: t, len, hammer: note.hammer, slide: note.slide, ..p };
                                pitch_effects(&mut bars[bi], tr, note, t, len, semi, bar_tempo[bi]);
                                last[s] = Some(me);
                                struck[s] = true;
                                continue;
                            }
                        }
                        // Shift slide into this note: glide the previous one up to it, then pick again.
                        if let Some(p) = prev.filter(|p| p.fx && p.slide == Slide::Shift) {
                            let target = p.semi + (key as f32 - (p.base as f32 + p.semi));
                            if target.abs() <= BEND_RANGE {
                                let end = p.start + p.len;
                                let r = (p.len / 3).clamp(40, 240);
                                ramp(&mut bars[p.start_bar], tr, end.saturating_sub(r), end.saturating_sub(1), p.semi, target);
                            }
                        }

                        let offset = strum_index * strum_step;
                        strum_index += 1;
                        let at = t + offset;
                        // Small, repeatable velocity variation so repeated notes don't sound robotic.
                        let jitter = ((bi as i32 * 31 + t as i32 / 7 + note.string as i32 * 17) % 9) - 4;
                        let mut vel: i32 = base_vel + jitter;
                        let mut dur = len - offset;
                        if note.accent {
                            vel = (base_vel + 26).min(124);
                        }
                        if note.ghost {
                            vel = base_vel * 3 / 5;
                        }
                        if prev.is_some_and(|p| p.hammer || p.slide == Slide::Legato) {
                            vel = vel * 2 / 3; // legato without its own channel: a softer pick
                        }
                        if note.harmonic == Harmonic::Pinch {
                            vel = vel.max(110);
                        }
                        if note.palm_mute {
                            vel = vel.min(88);
                            dur = (len / 2).max(60);
                        }
                        if note.staccato {
                            dur = (len / 2).max(60);
                        }
                        if note.dead {
                            vel = 70;
                            dur = 60;
                        }
                        if note.let_ring {
                            dur = len * 2;
                        }
                        let vel = vel.clamp(1, 127) as u8;
                        let fx = fx_ok && has_pitch_fx(note);
                        if fx {
                            // Every bending note starts from a known pitch.
                            let start = match note.slide {
                                Slide::InBelow => -3.0,
                                Slide::InAbove => 3.0,
                                _ => 0.0,
                            };
                            bars[bi].push(Ev { at, track: tr, fx: true, kind: EvKind::Bend { semitones: start } });
                            if start != 0.0 {
                                ramp(&mut bars[bi], tr, at, at + (len / 3).clamp(30, 160), start, 0.0);
                            }
                        }
                        if beat.tremolo_picking && len >= 240 {
                            let mut k = 0;
                            while k + 120 <= len - offset {
                                bars[bi].push(Ev { at: at + k, track: tr, fx, kind: EvKind::On { key, vel: if k == 0 { vel } else { vel.saturating_sub(8) }, dur: 110 } });
                                k += 120;
                            }
                        } else {
                            bars[bi].push(Ev { at, track: tr, fx, kind: EvKind::On { key, vel, dur } });
                        }
                        let idx = bars[bi].len() - 1;
                        if fx {
                            pitch_effects(&mut bars[bi], tr, note, at, len - offset, 0.0, bar_tempo[bi]);
                        }
                        last[s] = Some(StringVoice {
                            bar: bi,
                            idx,
                            base: key,
                            semi: 0.0,
                            start_bar: bi,
                            start: t,
                            len,
                            fx,
                            hammer: note.hammer,
                            slide: note.slide,
                        });
                        struck[s] = true;
                    }
                    for (s, l) in last.iter_mut().enumerate() {
                        if !struck[s] {
                            *l = None;
                        }
                    }
                    t += len;
                }
            }
        }
    }
    // Swing: notes written straight are played with a triplet feel.
    for (evs, mb) in bars.iter_mut().zip(&score.master_bars) {
        let feel = mb.triplet_feel;
        if feel.is_none() {
            continue;
        }
        for e in evs.iter_mut() {
            let start = feel.swing(e.at);
            if let EvKind::On { dur, .. } = &mut e.kind {
                *dur = feel.swing(e.at + *dur).saturating_sub(start).max(1);
            }
            e.at = start;
        }
    }
    for (evs, &len) in bars.iter_mut().zip(&bar_len) {
        // The player leaves a bar at its last tick: nothing may sit past it.
        for e in evs.iter_mut() {
            e.at = e.at.min(len.saturating_sub(1));
        }
        evs.sort_by_key(|e| e.at); // stable: a note's starting bend stays before it
    }

    let channels = channels_for(score);
    Prepared {
        bars,
        bar_len,
        bar_tempo,
        tempo_steps,
        bar_sig: score.master_bars.iter().map(|m| (m.numerator.max(1), m.denominator.max(1))).collect(),
        order: score.play_order(),
        fx_channels: fx_channels_for(score, &channels),
        channels,
        programs: score.tracks.iter().map(|t| t.program).collect(),
    }
}

/// Velocity of an ordinary note with no loudness marking.
const NORMAL_VELOCITY: i32 = 92;

/// Loudness of every beat of one voice of a track, `[bar][beat]`: dynamics
/// (pp, mf, ff…) hold until the next one; hairpins glide from the level they start
/// at to the next marking after them (or two levels up / down when there's none).
fn beat_velocities(track: &Track, voice: usize, n: usize) -> Vec<Vec<i32>> {
    let mut flat: Vec<(usize, &Beat)> = Vec::new();
    let mut out: Vec<Vec<i32>> = vec![Vec::new(); n];
    for (bi, bar) in track.bars.iter().enumerate().take(n) {
        if let Some(v) = bar.voices.get(voice) {
            flat.extend(v.beats.iter().map(|b| (bi, b)));
        }
    }
    let mut level = NORMAL_VELOCITY;
    let mut vels: Vec<i32> = Vec::with_capacity(flat.len());
    for (_, b) in &flat {
        if let Some(d) = b.dynamic {
            level = d.velocity() as i32;
        }
        vels.push(level);
    }
    let mut i = 0;
    while i < flat.len() {
        let Some(h) = flat[i].1.hairpin else {
            i += 1;
            continue;
        };
        let start = i;
        while i < flat.len() && flat[i].1.hairpin == Some(h) {
            i += 1;
        }
        let from = vels[start];
        let marked = flat.get(i).and_then(|(_, b)| b.dynamic).map(|d| d.velocity() as i32);
        let to = marked.unwrap_or(match h {
            Hairpin::Crescendo => from + 24,
            Hairpin::Decrescendo => from - 24,
        });
        let len = (i - start) as i32;
        for (k, v) in vels[start..i].iter_mut().enumerate() {
            *v = from + (to - from) * k as i32 / len;
        }
        if marked.is_none() {
            // Without a closing marking the new level carries on.
            let mut j = i;
            while j < flat.len() && flat[j].1.dynamic.is_none() {
                vels[j] = to;
                j += 1;
            }
        }
    }
    for ((bi, _), v) in flat.iter().zip(vels) {
        out[*bi].push(v.clamp(1, 127));
    }
    out
}

/// Tempo at the start of each bar and the changes inside it.
fn tempo_map(score: &Score, bar_len: &[u32]) -> (Vec<f32>, Vec<Vec<(u32, f32)>>) {
    let n = bar_len.len();
    let mut beat_tempo: Vec<Vec<(u32, f32)>> = vec![Vec::new(); n];
    let mut holds: Vec<Vec<(u32, u32)>> = vec![Vec::new(); n];
    for track in &score.tracks {
        for (bi, bar) in track.bars.iter().enumerate().take(n) {
            for voice in &bar.voices {
                let mut t = 0u32;
                for beat in &voice.beats {
                    if let Some(x) = beat.tempo {
                        beat_tempo[bi].push((t, x));
                    }
                    if beat.fermata && beat.ticks() > 0 {
                        holds[bi].push((t, t + beat.ticks()));
                    }
                    t += beat.ticks();
                }
            }
        }
    }
    let mut now = score.tempo;
    let mut starts = Vec::with_capacity(n);
    let mut steps = Vec::with_capacity(n);
    for (i, mb) in score.master_bars.iter().enumerate().take(n) {
        let len = bar_len[i].max(1);
        let mut bt = std::mem::take(&mut beat_tempo[i]);
        bt.sort_by_key(|x| x.0);
        bt.dedup_by_key(|x| x.0);
        if let Some(t) = mb.tempo {
            now = t;
        }
        if let Some(&(0, t)) = bt.first() {
            now = t;
        }
        let start = now.max(10.0);
        starts.push(start);
        let mut points: Vec<u32> = vec![0];
        if mb.glide_to.is_some() {
            points.extend((1..).map(|k| k * 120).take_while(|&t| t < len));
        }
        points.extend(bt.iter().map(|x| x.0));
        for &(a, b) in &holds[i] {
            points.extend([a, b]);
        }
        points.retain(|&t| t < len);
        points.sort_unstable();
        points.dedup();
        let base = |t: u32| -> f32 {
            if let Some(&(_, x)) = bt.iter().rev().find(|x| x.0 > 0 && x.0 <= t) {
                x
            } else if let Some(g) = mb.glide_to {
                start + (g - start) * ((t + 60).min(len) as f32 / len as f32)
            } else {
                start
            }
        };
        let held = |t: u32| holds[i].iter().any(|&(a, b)| t >= a && t < b);
        steps.push(points.iter().map(|&t| (t, (base(t) * if held(t) { 0.5 } else { 1.0 }).max(5.0))).collect::<Vec<_>>());
        now = match (mb.glide_to, bt.iter().rev().find(|x| x.0 > 0)) {
            (_, Some(&(_, x))) => x,
            (Some(g), None) => g,
            (None, None) => start,
        };
    }
    (starts, steps)
}

/// Bends, vibrato and slides out of a note sounding from `at` for `len` ticks, `base` semitones off its key.
fn pitch_effects(evs: &mut Vec<Ev>, tr: u16, note: &Note, at: u32, len: u32, base: f32, tempo: f32) {
    let mut top = base;
    if note.bend != 0.0 {
        // Pick, then push the string up over the first part of the note and hold.
        top = base + note.bend.clamp(-BEND_RANGE, BEND_RANGE);
        ramp(evs, tr, at + len / 8, at + len * 2 / 5, base, top);
    }
    if note.vibrato {
        // ~5.5 wobbles a second, a quarter of a semitone wide.
        let cycle = ((tempo / 60.0 * TICKS_PER_QUARTER as f32 / 5.5) as u32).max(40);
        let mut k = len / 5;
        let mut i = 0u32;
        while k < len.saturating_sub(cycle / 8) {
            let phase = (i % 8) as f32 / 8.0 * std::f32::consts::TAU;
            evs.push(Ev { at: at + k, track: tr, fx: true, kind: EvKind::Bend { semitones: top + 0.25 * phase.sin() } });
            k += cycle / 8;
            i += 1;
        }
    }
    match note.slide {
        Slide::OutDown => ramp(evs, tr, at + len * 2 / 3, at + len.saturating_sub(1), top, top - 7.0),
        Slide::OutUp => ramp(evs, tr, at + len * 2 / 3, at + len.saturating_sub(1), top, top + 7.0),
        _ => {}
    }
}

impl Prepared {
    /// Tempo (quarter BPM, 100 %) at `tick` of `bar`.
    pub fn tempo_at(&self, bar: usize, tick: u32) -> f32 {
        let start = self.bar_tempo.get(bar).copied().unwrap_or(120.0);
        self.tempo_steps.get(bar).and_then(|st| st.iter().rev().find(|s| s.0 <= tick)).map(|s| s.1).unwrap_or(start)
    }

    /// Seconds from the start of `bar` to its `tick` (100 % tempo).
    fn seconds_in_bar(&self, bar: usize, tick: u32) -> f64 {
        let start = self.bar_tempo.get(bar).copied().unwrap_or(120.0);
        let steps: &[(u32, f32)] = self.tempo_steps.get(bar).map(|v| v.as_slice()).unwrap_or(&[]);
        let mut secs = 0.0;
        let mut at = 0u32;
        let mut bpm = start;
        for &(t, b) in steps.iter().filter(|s| s.0 < tick) {
            secs += (t - at) as f64 / TICKS_PER_QUARTER as f64 * 60.0 / bpm as f64;
            at = t;
            bpm = b;
        }
        secs + tick.saturating_sub(at) as f64 / TICKS_PER_QUARTER as f64 * 60.0 / bpm as f64
    }

    /// Seconds from the start of the song to the start of `bar` (straight through, 100 % tempo).
    pub fn seconds_to_bar(&self, bar: usize) -> f64 {
        (0..bar.min(self.bar_len.len())).map(|i| self.seconds_in_bar(i, self.bar_len[i])).sum()
    }

    pub fn total_seconds(&self) -> f64 {
        self.seconds_to_bar(self.bar_len.len())
    }

    pub fn seconds_at(&self, bar: usize, tick: u32) -> f64 {
        self.seconds_to_bar(bar) + self.seconds_in_bar(bar, tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use riffo_core::demo::demo_score;

    #[test]
    fn demo_has_events_in_every_bar() {
        let p = prepare(&demo_score());
        assert_eq!(p.bars.len(), 14);
        assert!(p.bars.iter().all(|b| !b.is_empty()));
        // The verse (bars 3-6) repeats once.
        let mut order: Vec<usize> = (0..6).collect();
        order.extend(2..14);
        assert_eq!(p.order, order);
        assert_eq!(p.channels, vec![0, 1, 9]);
        // 14 written bars of 4/4 at 112 bpm, plus the held last chord (fermata).
        let bars = 14.0 * 240.0 / 112.0;
        assert!(p.total_seconds() > bars && p.total_seconds() < bars + 3.0, "{}", p.total_seconds());
    }

    #[test]
    fn ties_extend_instead_of_restriking() {
        let mut s = demo_score();
        let guitar = &mut s.tracks[0];
        // Bar 12 (index 11): four 8ths and a half note; tie the half to the 8th before it.
        let beats = &mut guitar.bars[11].voices[0].beats;
        for (i, beat) in beats.iter_mut().enumerate() {
            beat.notes = vec![Note::new(4, i as u8)];
        }
        beats[4].notes = vec![Note { tie: true, ..Note::new(4, 3) }];
        let p = prepare(&s);
        let ons: Vec<&Ev> = p.bars[11].iter().filter(|e| e.track == 0 && matches!(e.kind, EvKind::On { .. })).collect();
        assert_eq!(ons.len(), 4);
        let EvKind::On { dur, .. } = ons[3].kind else { panic!() };
        assert_eq!(dur, 480 + 1920);
    }

    #[test]
    fn chords_are_strummed_low_to_high() {
        let p = prepare(&demo_score());
        // Bar 3 starts with an E5 power chord on strings 6, 5, 4.
        let first: Vec<&Ev> = p.bars[2].iter().filter(|e| e.track == 0 && e.at < 100).collect();
        assert_eq!(first.len(), 3);
        let keys: Vec<u8> = first.iter().map(|e| match e.kind { EvKind::On { key, .. } => key, _ => 0 }).collect();
        assert_eq!(keys, vec![40, 47, 52]);
        assert!(first[0].at < first[1].at && first[1].at < first[2].at);
    }

    /// One 4/4 bar of guitar with the given beats.
    fn one_bar(beats: Vec<Beat>) -> Score {
        let mut s = Score {
            title: "t".into(),
            tempo: 120.0,
            master_bars: vec![MasterBar::default()],
            tracks: vec![Track { name: "g".into(), tuning: vec![64, 59, 55, 50, 45, 40], program: 25, bars: vec![Bar { voices: vec![Voice { beats }] }], ..Default::default() }],
            ..Default::default()
        };
        s.normalize();
        s
    }

    fn quarter(notes: Vec<Note>) -> Beat {
        Beat { notes, ..Default::default() }
    }

    fn ons(p: &Prepared) -> Vec<(u32, u8, u32, bool)> {
        p.bars[0].iter().filter_map(|e| match e.kind { EvKind::On { key, dur, .. } => Some((e.at, key, dur, e.fx)), _ => None }).collect()
    }

    fn bends(p: &Prepared) -> Vec<(u32, f32)> {
        p.bars[0].iter().filter_map(|e| match e.kind { EvKind::Bend { semitones } => Some((e.at, semitones)), _ => None }).collect()
    }

    #[test]
    fn a_fermata_holds_its_beat_twice_as_long() {
        let plain = prepare(&one_bar((0..4).map(|f| quarter(vec![Note::new(1, f)])).collect()));
        assert!((plain.total_seconds() - 2.0).abs() < 1e-6);
        let mut beats: Vec<Beat> = (0..4).map(|f| quarter(vec![Note::new(1, f)])).collect();
        beats[3].fermata = true;
        let p = prepare(&one_bar(beats));
        assert!((p.total_seconds() - 2.5).abs() < 1e-6, "{}", p.total_seconds());
        assert_eq!(p.tempo_at(0, 2880), 60.0);
        assert_eq!(p.tempo_at(0, 100), 120.0);
    }

    #[test]
    fn a_ritardando_slows_down_through_the_bar() {
        let mut s = one_bar((0..4).map(|f| quarter(vec![Note::new(1, f)])).collect());
        s.master_bars[0].glide_to = Some(60.0);
        let p = prepare(&s);
        assert!(p.tempo_at(0, 0) > 115.0 && p.tempo_at(0, 3800) < 65.0);
        let secs = p.total_seconds();
        assert!(secs > 2.0 && secs < 4.0, "{secs}");
        // The next bar carries on at the slower tempo.
        s.master_bars.push(MasterBar::default());
        s.tracks[0].bars.push(Bar::default());
        assert_eq!(prepare(&s).bar_tempo[1], 60.0);
    }

    #[test]
    fn dynamics_and_hairpins_set_the_loudness() {
        let mut beats: Vec<Beat> = (0..4).map(|f| quarter(vec![Note::new(1, f)])).collect();
        beats[0].dynamic = Some(Dynamic::P);
        beats[1].hairpin = Some(Hairpin::Crescendo);
        beats[2].hairpin = Some(Hairpin::Crescendo);
        beats[3].dynamic = Some(Dynamic::FF);
        let p = prepare(&one_bar(beats));
        let vels: Vec<u8> = p.bars[0].iter().filter_map(|e| match e.kind { EvKind::On { vel, .. } => Some(vel), _ => None }).collect();
        assert!(vels[0] < 66, "{vels:?}");
        assert!(vels[1] < vels[2] && vels[2] < vels[3], "{vels:?}");
        assert!(vels[3] > 104, "{vels:?}");
    }

    #[test]
    fn hammer_on_carries_the_note_without_picking_again() {
        let s = one_bar(vec![quarter(vec![Note { hammer: true, ..Note::new(3, 5) }]), quarter(vec![Note::new(3, 7)]), quarter(vec![]), quarter(vec![])]);
        let p = prepare(&s);
        // One pick only, held for both notes, on the effect channel.
        assert_eq!(ons(&p), vec![(0, 60, 1920, true)]);
        // The pitch steps up two semitones exactly on beat 2.
        assert!(bends(&p).contains(&(960, 2.0)));
    }

    #[test]
    fn bend_rises_smoothly_and_only_moves_the_bent_note() {
        let s = one_bar(vec![quarter(vec![Note { bend: 2.0, ..Note::new(2, 8) }, Note::new(1, 7)]), quarter(vec![Note::new(2, 8)]), quarter(vec![]), quarter(vec![])]);
        let p = prepare(&s);
        let on = ons(&p);
        assert!(on.iter().any(|o| o.1 == 67 && o.3), "bent note on the effect channel");
        assert!(on.iter().any(|o| o.1 == 71 && !o.3), "the other string stays on the main channel");
        let b: Vec<f32> = bends(&p).iter().filter(|(at, _)| *at < 960).map(|x| x.1).collect();
        assert_eq!(b.first(), Some(&0.0));
        assert!(b.len() > 3 && b.windows(2).all(|w| w[1] >= w[0]) && *b.last().unwrap() == 2.0, "{b:?}");
        // The next note on that string starts unbent: it isn't an effect note, and the effect channel is reset.
        assert!(on.iter().any(|o| o.0 == 960 && o.1 == 67 && !o.3));
    }

    #[test]
    fn shift_slide_glides_then_picks_the_target() {
        let s = one_bar(vec![quarter(vec![Note { slide: Slide::Shift, ..Note::new(3, 5) }]), quarter(vec![Note::new(3, 9)]), quarter(vec![]), quarter(vec![])]);
        let p = prepare(&s);
        assert_eq!(ons(&p).len(), 2);
        let glide: Vec<(u32, f32)> = bends(&p).into_iter().filter(|(at, _)| *at > 0 && *at < 960).collect();
        assert!(glide.len() >= 2 && glide.last().unwrap().1 == 4.0, "{glide:?}");
    }

    #[test]
    fn slide_in_vibrato_and_tremolo() {
        let s = one_bar(vec![
            quarter(vec![Note { slide: Slide::InBelow, ..Note::new(1, 5) }]),
            quarter(vec![Note { vibrato: true, ..Note::new(1, 5) }]),
            Beat { notes: vec![Note::new(1, 0)], tremolo_picking: true, duration: Duration::new(2), ..Default::default() },
        ]);
        let p = prepare(&s);
        let b = bends(&p);
        assert_eq!(b[0], (0, -3.0));
        assert!(b.iter().filter(|(at, _)| *at > 960 && *at < 1920).any(|x| x.1 > 0.1) && b.iter().any(|x| x.1 < -0.1 && x.0 > 960));
        assert_eq!(ons(&p).iter().filter(|o| o.0 >= 1920).count(), 16, "a half note picked in 32nds");
    }

    #[test]
    fn swing_plays_offbeat_eighths_late() {
        let eighth = |fret| Beat { notes: vec![Note::new(1, fret)], duration: Duration::new(8), ..Default::default() };
        let mut s = one_bar((0..8).map(eighth).collect());
        s.master_bars[0].triplet_feel = TripletFeel::Eighth;
        let p = prepare(&s);
        let o = ons(&p);
        assert_eq!(o.iter().map(|x| x.0).collect::<Vec<_>>(), vec![0, 640, 960, 1600, 1920, 2560, 2880, 3520]);
        assert_eq!((o[0].2, o[1].2), (640, 320), "long-short");
    }

    #[test]
    fn nothing_is_scheduled_past_the_end_of_a_bar() {
        let s = one_bar(vec![quarter(vec![]), quarter(vec![]), quarter(vec![]), quarter(vec![Note { bend: 1.0, slide: Slide::OutDown, ..Note::new(2, 5) }])]);
        let p = prepare(&s);
        assert!(p.bars[0].iter().all(|e| e.at < 3840));
    }

    #[test]
    fn drums_go_to_channel_nine() {
        let mut s = demo_score();
        assert_eq!(channels_for(&s), vec![0, 1, 9]);
        s.tracks.insert(2, Track { name: "Keys".into(), tuning: vec![64], program: 0, ..Default::default() });
        s.normalize();
        assert_eq!(channels_for(&s), vec![0, 1, 2, 9]);
    }
}
