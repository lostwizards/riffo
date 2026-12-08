//! Works out which instrument a track is for (guitar, bass, ukulele…)
//! from its tuning, string count and MIDI program.

use serde::{Deserialize, Serialize};

/// What the UI knows about a track. `tuning` is MIDI note numbers,
/// highest string first (the order alphaTab uses).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackInput {
    #[serde(default)]
    pub tuning: Vec<u8>,
    #[serde(default)]
    pub program: u8,
    #[serde(default)]
    pub is_percussion: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Instrument {
    Guitar,
    Bass,
    Ukulele,
    Drums,
    Other,
}

impl Instrument {
    /// Short label shown on the track strip.
    pub fn short_label(self) -> &'static str {
        match self {
            Instrument::Guitar => "GTR",
            Instrument::Bass => "BASS",
            Instrument::Ukulele => "UKE",
            Instrument::Drums => "DRM",
            Instrument::Other => "AUX",
        }
    }
}

const GM_BASS: std::ops::RangeInclusive<u8> = 32..=39;
const GM_GUITAR: std::ops::RangeInclusive<u8> = 24..=31;
/// Anything at or below G1 on a 4–6 string instrument is a bass.
const BASS_LOWEST_MAX: u8 = 31;
/// Ukulele strings (standard and low-G) are all at or above G3.
const UKE_LOWEST_MIN: u8 = 55;

// The 4–6 bass arm has a guard, so its overlap with 6..=8 is intended.
#[allow(overlapping_range_endpoints)]
pub fn classify(track: &TrackInput) -> Instrument {
    if track.is_percussion {
        return Instrument::Drums;
    }
    if GM_BASS.contains(&track.program) {
        return Instrument::Bass;
    }

    let strings = track.tuning.len();
    let Some(&lowest) = track.tuning.iter().min() else {
        return if GM_GUITAR.contains(&track.program) {
            Instrument::Guitar
        } else {
            Instrument::Other
        };
    };

    match strings {
        4..=6 if lowest <= BASS_LOWEST_MAX => Instrument::Bass,
        4 if lowest >= UKE_LOWEST_MIN => Instrument::Ukulele,
        6..=8 => Instrument::Guitar,
        _ => Instrument::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(tuning: &[u8], program: u8) -> TrackInput {
        TrackInput { tuning: tuning.to_vec(), program, is_percussion: false }
    }

    #[test]
    fn standard_guitar() {
        assert_eq!(classify(&t(&[64, 59, 55, 50, 45, 40], 27)), Instrument::Guitar);
    }

    #[test]
    fn drop_d_and_seven_and_eight_string_guitars() {
        assert_eq!(classify(&t(&[64, 59, 55, 50, 45, 38], 30)), Instrument::Guitar);
        assert_eq!(classify(&t(&[64, 59, 55, 50, 45, 40, 35], 30)), Instrument::Guitar);
        assert_eq!(classify(&t(&[64, 59, 55, 50, 45, 40, 35, 30], 30)), Instrument::Guitar);
    }

    #[test]
    fn four_five_six_string_bass() {
        assert_eq!(classify(&t(&[43, 38, 33, 28], 0)), Instrument::Bass);
        assert_eq!(classify(&t(&[43, 38, 33, 28, 23], 0)), Instrument::Bass);
        assert_eq!(classify(&t(&[48, 43, 38, 33, 28, 23], 0)), Instrument::Bass);
    }

    #[test]
    fn bass_by_program_even_without_tuning() {
        assert_eq!(classify(&t(&[], 33)), Instrument::Bass);
    }

    #[test]
    fn ukulele_standard_and_low_g() {
        assert_eq!(classify(&t(&[69, 64, 60, 67], 24)), Instrument::Ukulele);
        assert_eq!(classify(&t(&[69, 64, 60, 55], 24)), Instrument::Ukulele);
    }

    #[test]
    fn drums_and_unknown() {
        let drums = TrackInput { tuning: vec![], program: 0, is_percussion: true };
        assert_eq!(classify(&drums), Instrument::Drums);
        // 5-string banjo-like tuning is neither guitar, bass nor uke.
        assert_eq!(classify(&t(&[62, 59, 55, 50, 67], 105)), Instrument::Other);
    }

    #[test]
    fn deserializes_from_ui_json() {
        let input: TrackInput =
            serde_json::from_str(r#"{"tuning":[43,38,33,28],"program":33,"isPercussion":false}"#).unwrap();
        assert_eq!(classify(&input), Instrument::Bass);
    }
}
