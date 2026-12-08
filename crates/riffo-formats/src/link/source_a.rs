//! Source A. The song page itself is behind a bot check, but
//! the site's own JSON is open:
//! - `GET /api/meta/{songId}` → title, artist, revision, `image` hash, tracks
//! - `GET <cdn>/{songId}/{revisionId}/{image}/{partId}.json` → one track's notes
//!   (gzip-encoded; durations are exact fractions of a whole note)

use super::{client, finish, get_text, ImportStep, LinkError};
use riffo_core::score::*;
use serde_json::Value;

const META_URL: &str = "https://www.songsterr.com/api/meta/";
pub(super) const CDN_HOSTS: [&str; 2] = ["https://dqsljvtekg760.cloudfront.net", "https://d3d3l6a6rcgkaf.cloudfront.net"];
const DRUM_INSTRUMENT: i64 = 1024;
const WHOLE: f64 = (TICKS_PER_QUARTER * 4) as f64;

pub(super) fn import(song_id: u64, progress: &dyn Fn(ImportStep)) -> Result<Score, LinkError> {
    let http = client()?;
    let meta_text = get_text(&http, &format!("{META_URL}{song_id}"))?;
    let meta: Value = serde_json::from_str(&meta_text).map_err(|e| LinkError::Unreadable(e.to_string()))?;

    let revision = meta["revisionId"].as_u64().ok_or(LinkError::NoPlayableTab)?;
    let image = meta["image"].as_str().ok_or(LinkError::NoPlayableTab)?.to_string();
    let tracks_meta = meta["tracks"].as_array().cloned().unwrap_or_default();

    // Vocal melody lines and empty parts aren't useful for practising an instrument.
    let wanted: Vec<(usize, &Value)> = tracks_meta
        .iter()
        .enumerate()
        .filter(|(_, t)| !t["isVocalTrack"].as_bool().unwrap_or(false) && !t["isEmpty"].as_bool().unwrap_or(false))
        .collect();
    if wanted.is_empty() {
        return Err(LinkError::NoPlayableTab);
    }

    let mut parts = Vec::new();
    for (k, (part_id, track_meta)) in wanted.iter().enumerate() {
        progress(ImportStep::Tracks { done: k, total: wanted.len() });
        let json = fetch_part(&http, song_id, revision, &image, *part_id)?;
        parts.push(((*track_meta).clone(), json));
    }
    progress(ImportStep::Building);

    let mut score = convert(&meta, &parts)?;
    if score.title.is_empty() {
        score.title = "Untitled".into();
    }
    Ok(finish(score))
}

fn fetch_part(http: &reqwest::blocking::Client, song: u64, rev: u64, image: &str, part: usize) -> Result<Value, LinkError> {
    let mut last_err = LinkError::NoPlayableTab;
    for host in CDN_HOSTS {
        let url = format!("{host}/{song}/{rev}/{image}/{part}.json");
        match get_text(http, &url) {
            Ok(text) => return serde_json::from_str(&text).map_err(|e| LinkError::Unreadable(e.to_string())),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// Builds a score from the song metadata and each track's note data.
pub(super) fn convert(meta: &Value, parts: &[(Value, Value)]) -> Result<Score, LinkError> {
    let mut score = Score {
        title: meta["title"].as_str().unwrap_or("").to_string(),
        artist: meta["artist"].as_str().unwrap_or("").to_string(),
        tempo: 120.0,
        ..Default::default()
    };

    // Master bars come from the longest part (all parts share the bar structure).
    let longest = parts.iter().map(|(_, p)| p["measures"].as_array().map_or(0, |m| m.len())).max().unwrap_or(0);
    let Some((_, first)) = parts.iter().find(|(_, p)| p["measures"].as_array().map_or(0, |m| m.len()) == longest) else {
        return Err(LinkError::NoPlayableTab);
    };
    // Tempo and pick-up info may sit on any part; use the first that has them.
    let with_tempo = parts.iter().map(|(_, p)| p).find(|p| p["automations"]["tempo"].is_array()).unwrap_or(first);
    let measures = first["measures"].as_array().cloned().unwrap_or_default();
    let mut sig = (4u8, 4u8);
    for m in &measures {
        if let Some(s) = m["signature"].as_array() {
            sig = (
                s.first().and_then(Value::as_u64).unwrap_or(4) as u8,
                s.get(1).and_then(Value::as_u64).unwrap_or(4) as u8,
            );
        }
        let mut mb = MasterBar { numerator: sig.0.max(1), denominator: sig.1.max(1), ..Default::default() };
        mb.section = m["marker"]["text"].as_str().or(m["marker"].as_str()).map(str::to_string).filter(|s| !s.is_empty());
        mb.repeat_start = m["repeatStart"].as_bool().unwrap_or(false);
        if let Some(count) = m["repeat"].as_u64().or(m["repeatCount"].as_u64()) {
            mb.repeat_count = count.min(32) as u8;
        }
        match &m["alternateEnding"] {
            Value::Number(n) => {
                if let Some(n) = n.as_u64().filter(|n| (1..=8).contains(n)) {
                    mb.alternate_endings = 1 << (n - 1);
                }
            }
            Value::Array(list) => {
                for n in list.iter().filter_map(Value::as_u64).filter(|n| (1..=8).contains(n)) {
                    mb.alternate_endings |= 1 << (n - 1);
                }
            }
            _ => {}
        }
        score.master_bars.push(mb);
    }
    if parts.iter().any(|(_, p)| p["anacrusis"].as_bool().unwrap_or(false)) {
        if let Some(mb) = score.master_bars.first_mut() {
            mb.pickup = true;
        }
    }
    if let Some(tempos) = with_tempo["automations"]["tempo"].as_array() {
        for t in tempos {
            let bar = t["measure"].as_u64().unwrap_or(0) as usize;
            let Some(bpm) = t["bpm"].as_f64() else { continue };
            // "type" is the beat unit the bpm refers to (4 = quarter).
            let unit = t["type"].as_f64().unwrap_or(4.0).max(1.0);
            let quarter_bpm = (bpm * 4.0 / unit) as f32;
            if bar == 0 {
                score.tempo = quarter_bpm;
            } else if let Some(mb) = score.master_bars.get_mut(bar) {
                mb.tempo = Some(quarter_bpm);
            }
        }
    }

    for (track_meta, part) in parts {
        score.tracks.push(convert_track(track_meta, part, score.master_bars.len()));
    }
    Ok(score)
}

fn convert_track(meta: &Value, part: &Value, bar_count: usize) -> Track {
    let instrument = meta["instrumentId"].as_i64().or(part["instrumentId"].as_i64()).unwrap_or(25);
    let percussion = instrument == DRUM_INSTRUMENT || meta["isDrums"].as_bool().unwrap_or(false);
    let tuning: Vec<u8> = meta["tuning"]
        .as_array()
        .or(part["tuning"].as_array())
        .map(|t| t.iter().filter_map(Value::as_u64).map(|v| v.min(127) as u8).collect())
        .unwrap_or_default();
    let name = part["name"].as_str().or(meta["name"].as_str()).unwrap_or("Track").to_string();

    let mut track = Track {
        name: short_name(&name),
        tuning: if percussion { Vec::new() } else { tuning },
        program: if percussion { 0 } else { instrument.clamp(0, 127) as u8 },
        percussion,
        ..Default::default()
    };

    for m in part["measures"].as_array().into_iter().flatten().take(bar_count) {
        let mut bar = Bar::default();
        for v in m["voices"].as_array().into_iter().flatten() {
            let mut voice = Voice::default();
            for b in v["beats"].as_array().into_iter().flatten() {
                voice.beats.push(convert_beat(b, percussion));
            }
            bar.voices.push(voice);
        }
        track.bars.push(bar);
    }
    track
}

/// Track names look like "Player | Instrument model | Part"; keep the useful end.
fn short_name(name: &str) -> String {
    let parts: Vec<&str> = name.split('|').map(str::trim).filter(|s| !s.is_empty()).collect();
    match parts.as_slice() {
        [] => "Track".into(),
        [only] => only.to_string(),
        [first, .., last] => format!("{last} ({first})"),
    }
}

fn convert_beat(b: &Value, percussion: bool) -> Beat {
    let mut beat = Beat::default();
    let ticks = b["duration"]
        .as_array()
        .and_then(|d| Some(d.first()?.as_f64()? / d.get(1)?.as_f64()?.max(1.0)))
        .map(|f| (f * WHOLE).round() as u32);
    let value = b["type"].as_u64().map(|t| t.clamp(1, 128) as u8);
    let dots = b["dots"].as_u64().unwrap_or(0).min(3) as u8;
    let tuplet = b["tuplet"].as_u64().map(|n| n as u8).and_then(|n| {
        let m = match n {
            3 => 2,
            5..=7 => 4,
            9..=13 => 8,
            2 => 3,
            _ => return None,
        };
        Some((n, m))
    });
    beat.duration = match (value, ticks) {
        (Some(v), Some(t)) => {
            let d = Duration { value: v, dots, tuplet };
            if d.ticks() == t {
                d
            } else {
                Duration::from_ticks(t).unwrap_or(d)
            }
        }
        (Some(v), None) => Duration { value: v, dots, tuplet },
        (None, Some(t)) => Duration::from_ticks(t).unwrap_or_default(),
        (None, None) => Duration::default(),
    };
    beat.grace = b["graceNote"].is_string();
    beat.text = b["text"]["text"].as_str().or(b["text"].as_str()).map(str::to_string);

    let palm_mute = b["palmMute"].as_bool().unwrap_or(false);
    let let_ring = b["letRing"].as_bool().unwrap_or(false);
    if b["rest"].as_bool().unwrap_or(false) {
        return beat;
    }
    for n in b["notes"].as_array().into_iter().flatten() {
        if n["rest"].as_bool().unwrap_or(false) {
            continue;
        }
        let Some(fret) = n["fret"].as_f64() else { continue };
        let mut note = Note::default();
        if percussion {
            note.fret = fret.clamp(0.0, 127.0) as u8;
            note.string = 0;
        } else {
            let Some(s) = n["string"].as_f64() else { continue };
            if s < 0.0 {
                continue;
            }
            note.string = s as u8 + 1; // 0 = highest string
            note.fret = fret.clamp(0.0, 99.0) as u8;
        }
        note.tie = n["tie"].as_bool().unwrap_or(false);
        note.dead = n["dead"].as_bool().unwrap_or(false);
        note.ghost = n["ghost"].as_bool().unwrap_or(false);
        note.hammer = n["hp"].as_bool().unwrap_or(false);
        note.staccato = n["staccato"].as_bool().unwrap_or(false);
        note.accent = n["accentuated"].as_u64().unwrap_or(0) > 0;
        note.vibrato = n["leftHandVibrato"].is_string() || n["vibrato"].as_bool().unwrap_or(false);
        note.palm_mute = palm_mute;
        note.let_ring = let_ring;
        note.slide = match n["slide"].as_str() {
            Some("shift") => Slide::Shift,
            Some("legato") => Slide::Legato,
            Some("below") => Slide::InBelow,
            Some("above") => Slide::InAbove,
            Some("downwards") => Slide::OutDown,
            Some("upwards") => Slide::OutUp,
            _ => Slide::None,
        };
        if let Some(tone) = n["bend"]["tone"].as_f64() {
            note.bend = (tone / 50.0) as f32; // 100 = a full step
        }
        note.harmonic = match n["harmonic"].as_str() {
            Some("natural") => Harmonic::Natural,
            Some("artificial") => Harmonic::Artificial,
            Some("pinch") => Harmonic::Pinch,
            Some("tap") => Harmonic::Tapped,
            Some("semi") => Harmonic::Semi,
            _ => Harmonic::None,
        };
        beat.notes.push(note);
    }
    beat
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn converts_meta_and_parts() {
        let meta = json!({
            "title": "Test Song", "artist": "Band", "revisionId": 1, "image": "x",
            "tracks": [{"instrumentId": 30, "name": "A | B | Lead Guitar", "tuning": [64,59,55,50,45,40]},
                       {"instrumentId": 1024, "name": "Drums"}]
        });
        let guitar = json!({
            "name": "A | B | Lead Guitar", "anacrusis": true,
            "automations": {"tempo": [{"measure": 0, "bpm": 123, "type": 4}, {"measure": 1, "bpm": 90, "type": 4}]},
            "measures": [
                {"signature": [4,4], "marker": {"text": "Intro"},
                 "voices": [{"beats": [{"rest": true, "type": 8, "duration": [1,8], "notes": [{"rest": true}]}]}]},
                {"voices": [{"beats": [
                    {"type": 2, "duration": [1,2], "palmMute": true,
                     "notes": [{"fret": 2, "string": 3, "tie": true}, {"fret": 0, "string": 5, "hp": true}]},
                    {"type": 8, "duration": [1,12], "tuplet": 3, "notes": [{"fret": 5, "string": 1, "slide": "legato",
                        "bend": {"tone": 100, "points": []}}]},
                    {"type": 8, "duration": [1,12], "tuplet": 3, "notes": [{"fret": 7, "string": 1}]},
                    {"type": 8, "duration": [1,12], "tuplet": 3, "notes": [{"fret": 5, "string": 1}]},
                    {"type": 4, "duration": [1,4], "notes": [{"fret": 0, "string": 0}]}
                ]}]}
            ]
        });
        let drums = json!({"measures": [
            {"voices": [{"beats": [{"type": 8, "duration": [1,8], "notes": [{"fret": 36, "string": -0.5}]}]}]},
            {"voices": [{"beats": [{"type": 1, "duration": [1,1], "notes": [{"fret": 42, "string": -0.5}]}]}]}
        ]});
        let score = convert(&meta, &[(meta["tracks"][0].clone(), guitar), (meta["tracks"][1].clone(), drums)]).unwrap();
        let score = finish(score);

        assert_eq!(score.title, "Test Song");
        assert_eq!(score.tempo, 123.0);
        assert_eq!(score.master_bars.len(), 2);
        assert!(score.master_bars[0].pickup);
        assert_eq!(score.master_bars[0].section.as_deref(), Some("Intro"));
        assert_eq!(score.master_bars[1].tempo, Some(90.0));
        assert_eq!(score.bar_ticks(0), 480);

        let g = &score.tracks[0];
        assert_eq!(g.name, "Lead Guitar (A)");
        assert_eq!(g.program, 30);
        let beats = &g.bars[1].voices[0].beats;
        assert_eq!(beats[0].duration, Duration::new(2));
        assert_eq!(beats[0].notes[0].string, 4);
        assert!(beats[0].notes[0].palm_mute);
        // A tie with nothing before it becomes a normal note.
        assert!(!beats[0].notes[0].tie);
        assert!(beats[0].notes[1].hammer);
        assert_eq!(beats[1].duration.tuplet, Some((3, 2)));
        assert_eq!(beats[1].notes[0].slide, Slide::Legato);
        assert_eq!(beats[1].notes[0].bend, 2.0);
        let bar_len: u32 = beats.iter().map(Beat::ticks).sum();
        assert_eq!(bar_len, 3840);

        let d = &score.tracks[1];
        assert!(d.percussion);
        assert_eq!(d.bars[0].voices[0].beats[0].notes[0].fret, 36);
    }
}
