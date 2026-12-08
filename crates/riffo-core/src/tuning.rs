//! Tunings for the tuner: presets for guitar, bass and ukulele, the open
//! song's own, and the note maths shared by the tuner page.

use crate::instrument::{classify, Instrument, TrackInput};
use crate::score::Track;

pub const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// A set of open strings.
#[derive(Debug, Clone, PartialEq)]
pub struct Tuning {
    /// Stable id, saved in the settings ("guitar-standard", "song" …).
    pub id: String,
    pub name: String,
    pub instrument: Instrument,
    /// MIDI note per string, lowest string first (as a tuner shows them).
    pub notes: Vec<u8>,
}

impl Tuning {
    fn preset(id: &str, name: &str, instrument: Instrument, notes: &[u8]) -> Tuning {
        Tuning { id: id.into(), name: name.into(), instrument, notes: notes.to_vec() }
    }

    /// The string whose open note is closest to `midi` (a real note number).
    pub fn nearest_string(&self, midi: f32) -> Option<usize> {
        self.notes
            .iter()
            .enumerate()
            .min_by(|a, b| (*a.1 as f32 - midi).abs().total_cmp(&(*b.1 as f32 - midi).abs()))
            .map(|(i, _)| i)
    }

    /// Short note names, low string first: "E A D G B E".
    pub fn short(&self) -> String {
        self.notes.iter().map(|&n| NOTE_NAMES[(n % 12) as usize]).collect::<Vec<_>>().join(" ")
    }

    /// General MIDI program for the reference notes.
    pub fn reference_program(&self) -> u8 {
        match self.instrument {
            Instrument::Bass => 33,    // Electric Bass (finger)
            Instrument::Ukulele => 24, // Nylon guitar: the closest GM has to a uke
            _ => 25,                   // Steel-string acoustic guitar
        }
    }
}

/// The built-in tunings, guitar first.
pub fn presets() -> Vec<Tuning> {
    use Instrument::*;
    vec![
        Tuning::preset("guitar-standard", "Standard", Guitar, &[40, 45, 50, 55, 59, 64]),
        Tuning::preset("guitar-half-down", "Half step down", Guitar, &[39, 44, 49, 54, 58, 63]),
        Tuning::preset("guitar-drop-d", "Drop D", Guitar, &[38, 45, 50, 55, 59, 64]),
        Tuning::preset("guitar-drop-c", "Drop C", Guitar, &[36, 43, 48, 53, 57, 62]),
        Tuning::preset("guitar-dadgad", "DADGAD", Guitar, &[38, 45, 50, 55, 57, 62]),
        Tuning::preset("guitar-open-g", "Open G", Guitar, &[38, 43, 50, 55, 59, 62]),
        Tuning::preset("guitar-open-d", "Open D", Guitar, &[38, 45, 50, 54, 57, 62]),
        Tuning::preset("guitar-7-standard", "7-string standard", Guitar, &[35, 40, 45, 50, 55, 59, 64]),
        Tuning::preset("bass-4-standard", "Bass 4-string", Bass, &[28, 33, 38, 43]),
        Tuning::preset("bass-4-drop-d", "Bass drop D", Bass, &[26, 33, 38, 43]),
        Tuning::preset("bass-5-standard", "Bass 5-string", Bass, &[23, 28, 33, 38, 43]),
        Tuning::preset("ukulele-high-g", "Ukulele (high G)", Ukulele, &[67, 60, 64, 69]),
        Tuning::preset("ukulele-low-g", "Ukulele (low G)", Ukulele, &[55, 60, 64, 69]),
    ]
}

/// The tuning of a song's track, if it has strings.
pub fn from_track(track: &Track) -> Option<Tuning> {
    if track.percussion || track.tuning.is_empty() {
        return None;
    }
    let instrument = classify(&TrackInput { tuning: track.tuning.clone(), program: track.program, is_percussion: false });
    // Tracks list the highest string first; the tuner shows the lowest first.
    let notes: Vec<u8> = track.tuning.iter().rev().copied().collect();
    let name = match presets().into_iter().find(|p| p.notes == notes) {
        Some(p) => format!("From the song: {}", p.name),
        None => "From the song".to_string(),
    };
    Some(Tuning { id: "song".into(), name, instrument, notes })
}

/// "E2", "C#4" …
pub fn note_name(midi: u8) -> String {
    format!("{}{}", NOTE_NAMES[(midi % 12) as usize], midi as i32 / 12 - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_low_to_high_except_reentrant_uke() {
        for p in presets() {
            let rising = p.notes.windows(2).all(|w| w[0] < w[1]);
            assert!(rising || p.id == "ukulele-high-g", "{} isn't low to high", p.id);
        }
        let ids: std::collections::BTreeSet<String> = presets().into_iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), presets().len(), "ids are unique");
    }

    #[test]
    fn names_and_nearest_string() {
        assert_eq!(note_name(40), "E2");
        assert_eq!(note_name(61), "C#4");
        let std = &presets()[0];
        assert_eq!(std.short(), "E A D G B E");
        assert_eq!(std.nearest_string(40.3), Some(0));
        assert_eq!(std.nearest_string(44.0), Some(1)); // G#2: closer to A2 than E2
        assert_eq!(std.nearest_string(63.8), Some(5));
        // Re-entrant uke: G4 is the first string even though it's high.
        let uke = presets().into_iter().find(|p| p.id == "ukulele-high-g").unwrap();
        assert_eq!(uke.nearest_string(67.1), Some(0));
        assert_eq!(uke.nearest_string(69.0), Some(3));
    }

    #[test]
    fn song_tuning_is_read_low_to_high() {
        let track = Track { tuning: vec![64, 59, 55, 50, 45, 38], program: 29, ..Default::default() };
        let t = from_track(&track).unwrap();
        assert_eq!(t.notes, vec![38, 45, 50, 55, 59, 64]);
        assert_eq!(t.name, "From the song: Drop D");
        assert_eq!(t.instrument, Instrument::Guitar);
        let drums = Track { percussion: true, ..Default::default() };
        assert!(from_track(&drums).is_none());
    }
}
