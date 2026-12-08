//! "Open Road": a short original rock song (guitar, bass, drums) written for
//! riff.o, built in code so the app always has something to play. It is the
//! project's own work and is released with it, so it is safe to ship and to
//! use in tests.
//!
//! One page: Intro (2 bars), Verse (4 bars, played twice), Chorus (4),
//! Solo (2), Outro (2). E minor, 112 bpm.

use crate::score::*;

/// Compact beat notation: `(duration value, dots, notes as (string, fret))`.
type B = (u8, u8, &'static [(u8, u8)]);

/// Drum beat: `(duration value, MIDI drum keys)`.
type D = (u8, &'static [u8]);

fn beats(spec: &[B], palm_mute: bool) -> Vec<Beat> {
    spec.iter()
        .map(|&(value, dots, notes)| Beat {
            duration: Duration::dotted(value, dots),
            notes: notes.iter().map(|&(s, f)| Note { palm_mute, ..Note::new(s, f) }).collect(),
            ..Default::default()
        })
        .collect()
}

fn bar(spec: &[B]) -> Bar {
    Bar { voices: vec![Voice { beats: beats(spec, false) }] }
}

fn pm_bar(spec: &[B]) -> Bar {
    Bar { voices: vec![Voice { beats: beats(spec, true) }] }
}

fn ringing(spec: &[B]) -> Bar {
    let mut b = bar(spec);
    for beat in &mut b.voices[0].beats {
        for n in &mut beat.notes {
            n.let_ring = true;
        }
    }
    b
}

fn drums(spec: &[D]) -> Bar {
    let beats = spec
        .iter()
        .map(|&(value, keys)| Beat {
            duration: Duration::new(value),
            notes: keys.iter().map(|&k| Note::new(0, k)).collect(),
            ..Default::default()
        })
        .collect();
    Bar { voices: vec![Voice { beats }] }
}

// General MIDI drum keys.
const KICK: u8 = 36;
const SNARE: u8 = 38;
const HAT: u8 = 42;
const CRASH: u8 = 49;
const RIDE: u8 = 51;
const TOM_HI: u8 = 48;
const TOM_MID: u8 = 45;
const TOM_FLOOR: u8 = 41;

pub fn demo_score() -> Score {
    // Power chords, low string first: (string, fret).
    const E5: &[(u8, u8)] = &[(6, 0), (5, 2), (4, 2)];
    const G5: &[(u8, u8)] = &[(6, 3), (5, 5), (4, 5)];
    const C5: &[(u8, u8)] = &[(5, 3), (4, 5), (3, 5)];
    const D5: &[(u8, u8)] = &[(5, 5), (4, 7), (3, 7)];

    // ----- guitar -----
    let intro_a: &[B] = &[
        (8, 0, &[(6, 0)]), (8, 0, &[(6, 0)]), (8, 0, &[(5, 2)]), (8, 0, &[(6, 0)]),
        (8, 0, &[(6, 0)]), (8, 0, &[(5, 3)]), (8, 0, &[(5, 2)]), (8, 0, &[(5, 0)]),
    ];
    let intro_b: &[B] = &[
        (8, 0, &[(6, 0)]), (8, 0, &[(6, 0)]), (8, 0, &[(5, 2)]), (8, 0, &[(6, 0)]),
        (8, 0, &[(6, 0)]), (8, 0, &[(5, 3)]), (8, 0, &[(5, 5)]), (8, 0, &[(4, 2)]),
    ];
    let chug = |c: &'static [(u8, u8)]| -> [B; 4] { [(8, 0, c), (8, 0, c), (8, 0, c), (8, 0, c)] };
    let verse_bar = |a: &'static [(u8, u8)], b: &'static [(u8, u8)]| {
        let mut spec: Vec<B> = chug(a).to_vec();
        spec.extend_from_slice(&chug(b));
        pm_bar(&spec)
    };

    // Solo: E minor pentatonic around the 12th fret.
    let mut solo_1 = beats(
        &[(4, 0, &[(2, 15)]), (8, 0, &[(2, 12)]), (8, 0, &[(3, 14)]), (8, 0, &[(3, 12)]), (8, 0, &[(4, 14)]), (4, 0, &[(4, 12)])],
        false,
    );
    solo_1[0].notes[0].bend = 2.0;
    let mut solo_2 = beats(&[(8, 0, &[(4, 12)]), (8, 0, &[(4, 14)]), (8, 0, &[(5, 14)]), (8, 0, &[(5, 12)]), (2, 0, &[(6, 12)])], false);
    solo_2[0].notes[0].hammer = true;
    solo_2[2].notes[0].slide = Slide::Shift;
    solo_2[4].notes[0].vibrato = true;

    let mut last = ringing(&[(1, 0, E5)]);
    last.voices[0].beats[0].fermata = true;

    let guitar = Track {
        name: "Guitar".into(),
        tuning: vec![64, 59, 55, 50, 45, 40],
        program: 29, // overdriven guitar
        bars: vec![
            // Intro
            pm_bar(intro_a),
            pm_bar(intro_b),
            // Verse
            verse_bar(E5, E5),
            verse_bar(C5, D5),
            verse_bar(E5, E5),
            verse_bar(C5, D5),
            // Chorus
            ringing(&[(2, 0, G5), (2, 0, D5)]),
            ringing(&[(2, 0, E5), (2, 0, C5)]),
            ringing(&[(2, 0, G5), (2, 0, D5)]),
            bar(&[(4, 0, C5), (4, 0, D5), (2, 0, E5)]),
            // Solo
            Bar { voices: vec![Voice { beats: solo_1 }] },
            Bar { voices: vec![Voice { beats: solo_2 }] },
            // Outro
            pm_bar(intro_a),
            last,
        ],
        ..Default::default()
    };

    // ----- bass (E A D G, high string first in the tuning) -----
    const BE: &[(u8, u8)] = &[(4, 0)];
    const BG: &[(u8, u8)] = &[(4, 3)];
    const BA: &[(u8, u8)] = &[(3, 0)];
    const BB: &[(u8, u8)] = &[(3, 2)];
    const BC: &[(u8, u8)] = &[(3, 3)];
    const BD: &[(u8, u8)] = &[(3, 5)];
    let eighths = |a: &'static [(u8, u8)], b: &'static [(u8, u8)]| {
        bar(&[(8, 0, a), (8, 0, a), (8, 0, a), (8, 0, a), (8, 0, b), (8, 0, b), (8, 0, b), (8, 0, b)])
    };
    let bass_intro: &[B] = &[(8, 0, BE), (8, 0, BE), (8, 0, BB), (8, 0, BE), (8, 0, BE), (8, 0, BC), (8, 0, BB), (8, 0, BA)];
    let bass = Track {
        name: "Bass".into(),
        tuning: vec![43, 38, 33, 28],
        program: 33,
        bars: vec![
            bar(bass_intro),
            bar(&[(8, 0, BE), (8, 0, BE), (8, 0, BB), (8, 0, BE), (8, 0, BE), (8, 0, BC), (8, 0, BD), (8, 0, BE)]),
            eighths(BE, BE),
            eighths(BC, BD),
            eighths(BE, BE),
            eighths(BC, BD),
            bar(&[(4, 0, BG), (4, 0, BG), (4, 0, BD), (4, 0, BD)]),
            bar(&[(4, 0, BE), (4, 0, BE), (4, 0, BC), (4, 0, BC)]),
            bar(&[(4, 0, BG), (4, 0, BG), (4, 0, BD), (4, 0, BD)]),
            bar(&[(4, 0, BC), (4, 0, BD), (2, 0, BE)]),
            eighths(BE, BE),
            eighths(BC, BD),
            bar(bass_intro),
            bar(&[(1, 0, BE)]),
        ],
        ..Default::default()
    };

    // ----- drums -----
    let beat = |first: &'static [u8], hat: u8| -> Vec<D> {
        let (h, kh, sh): (&'static [u8], &'static [u8], &'static [u8]) = if hat == RIDE {
            (&[RIDE], &[KICK, RIDE], &[SNARE, RIDE])
        } else {
            (&[HAT], &[KICK, HAT], &[SNARE, HAT])
        };
        vec![(8, first), (8, h), (8, sh), (8, h), (8, kh), (8, kh), (8, sh), (8, h)]
    };
    let rock = |hat: u8| drums(&beat(if hat == RIDE { &[KICK, RIDE] } else { &[KICK, HAT] }, hat));
    let crash = |hat: u8| drums(&beat(&[KICK, CRASH], hat));
    let fill = drums(&[
        (8, &[SNARE]),
        (8, &[SNARE]),
        (8, &[TOM_HI]),
        (8, &[TOM_HI]),
        (8, &[TOM_MID]),
        (8, &[TOM_MID]),
        (8, &[TOM_FLOOR]),
        (8, &[KICK, TOM_FLOOR]),
    ]);
    let drum_track = Track {
        name: "Drums".into(),
        program: 0,
        percussion: true,
        bars: vec![
            crash(HAT),
            rock(HAT),
            crash(HAT),
            rock(HAT),
            rock(HAT),
            rock(HAT),
            crash(RIDE),
            rock(RIDE),
            rock(RIDE),
            fill,
            crash(HAT),
            rock(HAT),
            crash(HAT),
            drums(&[(1, &[KICK, CRASH])]),
        ],
        ..Default::default()
    };

    let mut master_bars = vec![MasterBar::default(); 14];
    master_bars[0].section = Some("Intro".into());
    master_bars[2].section = Some("Verse".into());
    master_bars[2].repeat_start = true;
    master_bars[5].repeat_count = 2;
    master_bars[6].section = Some("Chorus".into());
    master_bars[10].section = Some("Solo".into());
    master_bars[12].section = Some("Outro".into());

    let mut score = Score {
        title: "Open Road".into(),
        artist: "riff.o".into(),
        tempo: 112.0,
        master_bars,
        tracks: vec![guitar, bass, drum_track],
        approximate_rhythm: false,
    };
    score.normalize();
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bar_is_full() {
        let s = demo_score();
        assert_eq!(s.tracks.len(), 3);
        for track in &s.tracks {
            assert_eq!(track.bars.len(), s.master_bars.len(), "{}", track.name);
            for (i, bar) in track.bars.iter().enumerate() {
                let len: u32 = bar.voices[0].beats.iter().map(Beat::ticks).sum();
                assert_eq!(len, s.bar_ticks(i), "{} bar {}", track.name, i + 1);
            }
        }
        assert_eq!(s.sections().len(), 5);
        // The verse plays twice.
        assert_eq!(s.play_order().len(), s.master_bars.len() + 4);
    }

    #[test]
    fn notes_fit_their_instruments() {
        let s = demo_score();
        for track in s.tracks.iter().filter(|t| !t.percussion) {
            for n in track.bars.iter().flat_map(|b| &b.voices).flat_map(|v| &v.beats).flat_map(|b| &b.notes) {
                assert!((1..=track.tuning.len() as u8).contains(&n.string), "{}: string {}", track.name, n.string);
                assert!(n.fret <= 24);
            }
        }
    }
}
