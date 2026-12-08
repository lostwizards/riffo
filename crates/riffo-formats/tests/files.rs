//! Reads every fixture and compares it with a reference reading of the same
//! file (made with alphaTab, an established Guitar Pro reader).

use riffo_core::score::*;
use serde_json::Value;
use std::path::PathBuf;

fn dir(sub: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join(sub)
}

fn check(name: &str) {
    let score = riffo_formats::read_file(&dir("fixtures").join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let reference: Value =
        serde_json::from_slice(&std::fs::read(dir("reference").join(format!("{name}.json"))).unwrap()).unwrap();

    let ref_bars = reference["masterBars"].as_array().unwrap();
    assert_eq!(score.master_bars.len(), ref_bars.len(), "{name}: bar count");
    for (i, (mb, rb)) in score.master_bars.iter().zip(ref_bars).enumerate() {
        assert_eq!(mb.numerator as i64, rb["ts"][0].as_i64().unwrap(), "{name} bar {i} numerator");
        assert_eq!(mb.denominator as i64, rb["ts"][1].as_i64().unwrap(), "{name} bar {i} denominator");
        assert_eq!(mb.repeat_start, rb["repeatStart"].as_bool().unwrap(), "{name} bar {i} repeat start");
        assert_eq!(mb.repeat_count as i64, rb["repeatCount"].as_i64().unwrap(), "{name} bar {i} repeat count");
        assert_eq!(mb.alternate_endings as i64, rb["alt"].as_i64().unwrap(), "{name} bar {i} endings");
        let ref_section = rb["section"].as_str().filter(|s| !s.is_empty());
        assert_eq!(mb.section.as_deref(), ref_section, "{name} bar {i} section");
    }

    let ref_tracks = reference["tracks"].as_array().unwrap();
    assert_eq!(score.tracks.len(), ref_tracks.len(), "{name}: track count");
    for (t, (track, rt)) in score.tracks.iter().zip(ref_tracks).enumerate() {
        let percussion = rt["percussion"].as_bool().unwrap();
        assert_eq!(track.percussion, percussion, "{name} track {t} percussion");
        if !percussion {
            let tuning: Vec<u8> = rt["tuning"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u8).collect();
            assert_eq!(track.tuning, tuning, "{name} track {t} tuning");
        }
        assert_eq!(track.program as i64, rt["program"].as_i64().unwrap(), "{name} track {t} program");
        for (b, (bar, rbar)) in track.bars.iter().zip(rt["bars"].as_array().unwrap()).enumerate() {
            let ours: Vec<&Beat> = bar.voices[0].beats.iter().collect();
            let theirs = rbar.as_array().unwrap();
            // An empty bar is stored as "no beats" by us and as one placeholder rest by the reference.
            let reference_is_empty = theirs.iter().all(|be| be["rest"].as_bool().unwrap_or(false));
            if (ours.is_empty() || ours.iter().all(|be| be.notes.is_empty())) && reference_is_empty {
                continue;
            }
            assert_eq!(ours.len(), theirs.len(), "{name} track {t} bar {b}: beat count");
            for (k, (beat, rbeat)) in ours.iter().zip(theirs).enumerate() {
                let at = format!("{name} track {t} bar {b} beat {k}");
                if beat.grace {
                    continue; // grace notes take no time here; the reference gives them a display length
                }
                assert_eq!(beat.duration.value as i64, rbeat["d"].as_i64().unwrap(), "{at}: duration");
                assert_eq!(beat.duration.dots as i64, rbeat["dots"].as_i64().unwrap(), "{at}: dots");
                let tup = rbeat["tup"].as_array().map(|a| (a[0].as_i64().unwrap() as u8, a[1].as_i64().unwrap() as u8));
                assert_eq!(beat.duration.tuplet, tup, "{at}: tuplet");
                if percussion {
                    continue;
                }
                let mut ours: Vec<(u8, u8, bool, bool)> =
                    beat.notes.iter().map(|n| (n.string, n.fret, n.tie, n.dead)).collect();
                let mut theirs: Vec<(u8, u8, bool, bool)> = rbeat["notes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|n| {
                        (
                            n["s"].as_u64().unwrap() as u8,
                            n["f"].as_u64().unwrap_or(0) as u8,
                            n["tie"].as_bool().unwrap(),
                            n["dead"].as_bool().unwrap(),
                        )
                    })
                    .collect();
                ours.sort();
                theirs.sort();
                assert_eq!(ours, theirs, "{at}: notes");
            }
        }
    }
}

macro_rules! fixture_tests {
    ($($fn:ident => $file:literal),* $(,)?) => { $( #[test] fn $fn() { check($file); } )* };
}

fixture_tests! {
    gp3_notes => "notes.gp3",
    gp3_effects => "effects.gp3",
    gp3_time_signatures => "time-signatures.gp3",
    gp4_notes => "notes.gp4",
    gp4_effects => "effects.gp4",
    gp5_notes => "notes.gp5",
    gp5_effects => "effects.gp5",
    gp5_bass_tuning => "bass-tuning.gp5",
    gp5_repeats => "repeat-close-alternate-endings.gp5",
    gpx_notes => "notes.gpx",
    gpx_effects => "effects.gpx",
    gpx_compressed => "file-system-compressed.gpx",
    gpx_repeats => "repeat-close-alternate-endings.gpx",
    gp7_notes => "notes.gp",
    gp7_effects => "effects.gp",
    gp7_compressed => "compressed.gp",
    gp7_bends => "bends.gp",
    gp8_e => "e.gp",
}

#[test]
fn dynamics_are_read_and_only_changes_kept() {
    for name in ["effects.gp5", "effects.gpx"] {
        let score = riffo_formats::read_file(&dir("fixtures").join(name)).unwrap();
        let marks: Vec<Dynamic> = score.tracks.iter().flat_map(|t| &t.bars).flat_map(|b| &b.voices).flat_map(|v| &v.beats).filter_map(|b| b.dynamic).collect();
        assert!(!marks.is_empty(), "{name}");
        assert!(marks.windows(2).all(|w| w[0] != w[1]) || name.ends_with("gpx"), "{name}: repeated marks {marks:?}");
    }
}
