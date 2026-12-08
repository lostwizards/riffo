//! The practice log: one line per stint of practice in `history.jsonl`.
//!
//! A stint is time spent on one bar range (or the whole song) of one part,
//! from when playback starts until you move on to other bars, another part or
//! another song, or rate it. Lines are only ever appended, so a crash can at
//! worst lose the line being written; reading skips lines it can't parse.

use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// How a stint went, as the player rated it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rating {
    Rough,
    Ok,
    Clean,
}

impl Rating {
    pub const ALL: [Rating; 3] = [Rating::Rough, Rating::Ok, Rating::Clean];

    pub fn label(self) -> &'static str {
        match self {
            Rating::Rough => "ROUGH",
            Rating::Ok => "OK",
            Rating::Clean => "CLEAN",
        }
    }
}

/// One stint of practice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// When it started (seconds since 1970).
    pub at: u64,
    /// Local day number, the same numbering as `Progress::days`.
    pub day: i32,
    /// Library id of the song ("demo" for the built-in demo).
    pub song: String,
    pub title: String,
    pub track: usize,
    /// Instrument short label (GTR, BASS, UKE …).
    #[serde(default)]
    pub instrument: String,
    /// Bars practised, 0-based and inclusive.
    pub start: usize,
    pub end: usize,
    /// Played as the whole song, not a selected range.
    #[serde(default)]
    pub whole_song: bool,
    pub tempo_min: u16,
    pub tempo_max: u16,
    /// Tempo of the last loop played through (the one a rating is about).
    #[serde(default)]
    pub tempo_last: u16,
    pub loops: u32,
    pub secs: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<Rating>,
}

impl Entry {
    /// The tempo a rating refers to: the last loop's, or the top tempo used.
    pub fn rated_tempo(&self) -> u16 {
        if self.tempo_last > 0 {
            self.tempo_last
        } else {
            self.tempo_max
        }
    }

    pub fn overlaps(&self, start: usize, end: usize) -> bool {
        self.start <= end && self.end >= start
    }
}

/// Shortest stint worth logging, in seconds of playback.
pub const MIN_STINT_SECS: f64 = 10.0;

/// A stint in progress: what's being practised and how it's going.
#[derive(Debug, Clone, PartialEq)]
pub struct Stint {
    pub at: u64,
    pub day: i32,
    pub track: usize,
    pub start: usize,
    pub end: usize,
    pub whole_song: bool,
    pub tempo_min: u16,
    pub tempo_max: u16,
    pub tempo_last: u16,
    pub loops: u32,
    pub secs: f64,
}

impl Stint {
    pub fn new(at: u64, day: i32, track: usize, range: (usize, usize), whole_song: bool, tempo: u16) -> Stint {
        Stint { at, day, track, start: range.0, end: range.1, whole_song, tempo_min: tempo, tempo_max: tempo, tempo_last: 0, loops: 0, secs: 0.0 }
    }

    /// Is this stint about these bars of this part?
    pub fn is_on(&self, track: usize, range: (usize, usize), whole_song: bool) -> bool {
        self.track == track && (self.start, self.end) == range && self.whole_song == whole_song
    }

    /// Playback time at `tempo`.
    pub fn played(&mut self, secs: f64, tempo: u16) {
        self.secs += secs;
        self.tempo_min = self.tempo_min.min(tempo);
        self.tempo_max = self.tempo_max.max(tempo);
    }

    /// Loops played through at `tempo`.
    pub fn looped(&mut self, n: u32, tempo: u16) {
        self.loops += n;
        self.tempo_last = tempo;
    }

    /// Worth asking how it went: at least one loop played through.
    pub fn can_rate(&self) -> bool {
        !self.whole_song && self.loops > 0
    }

    /// The log entry for this stint, or None if it was too short to keep
    /// (a rated stint is always kept).
    pub fn finish(&self, song: &str, title: &str, instrument: &str, rating: Option<Rating>) -> Option<Entry> {
        if rating.is_none() && self.secs < MIN_STINT_SECS {
            return None;
        }
        Some(Entry {
            at: self.at,
            day: self.day,
            song: song.to_string(),
            title: title.to_string(),
            track: self.track,
            instrument: instrument.to_string(),
            start: self.start,
            end: self.end,
            whole_song: self.whole_song,
            tempo_min: self.tempo_min,
            tempo_max: self.tempo_max,
            tempo_last: self.tempo_last,
            loops: self.loops,
            secs: self.secs.round() as u32,
            rating,
        })
    }
}

/// Adds one entry at the end of the log, creating it if needed.
pub fn append(path: &Path, entry: &Entry) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(entry).map_err(std::io::Error::other)?;
    line.push(b'\n');
    let mut f = std::fs::OpenOptions::new().create(true).read(true).append(true).open(path)?;
    // A line cut off by a crash would swallow this one: start on a fresh line.
    let len = f.metadata()?.len();
    if len > 0 {
        let mut last = [0u8];
        f.seek(SeekFrom::Start(len - 1))?;
        f.read_exact(&mut last)?;
        if last[0] != b'\n' {
            line.insert(0, b'\n');
        }
    }
    f.write_all(&line)
}

/// Every entry in the log, oldest first. Lines that can't be read are skipped.
pub fn read(path: &Path) -> Vec<Entry> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines().filter(|l| !l.trim().is_empty()).filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// Best clean-rated tempo per day for bars `start..=end` of a part: points of
/// (day, best tempo so far), one per day a clean rating raised it.
pub fn best_clean_over_time(entries: &[Entry], song: &str, track: usize, start: usize, end: usize) -> Vec<(i32, u16)> {
    let mut best = 0;
    let mut out: Vec<(i32, u16)> = Vec::new();
    for e in entries.iter().filter(|e| e.song == song && e.track == track && e.rating == Some(Rating::Clean)) {
        // Only a stint that covered all of these bars says they're clean.
        if e.start > start || e.end < end {
            continue;
        }
        let t = e.rated_tempo();
        if t > best {
            best = t;
            match out.last_mut() {
                Some(last) if last.0 == e.day => last.1 = t,
                _ => out.push((e.day, t)),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(day: i32, start: usize, end: usize, tempo: u16, rating: Option<Rating>) -> Entry {
        Entry {
            at: day as u64 * 86_400,
            day,
            song: "s1".into(),
            title: "Song".into(),
            track: 0,
            instrument: "GTR".into(),
            start,
            end,
            whole_song: false,
            tempo_min: tempo,
            tempo_max: tempo,
            tempo_last: tempo,
            loops: 3,
            secs: 60,
            rating,
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("riffo-history-{}-{name}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn appends_and_reads_back() {
        let path = temp("rw");
        assert!(read(&path).is_empty());
        let a = entry(1, 0, 3, 70, None);
        let b = entry(2, 4, 7, 90, Some(Rating::Clean));
        append(&path, &a).unwrap();
        append(&path, &b).unwrap();
        assert_eq!(read(&path), vec![a, b]);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_cut_off_line_costs_only_itself() {
        let path = temp("cut");
        let a = entry(1, 0, 3, 70, None);
        append(&path, &a).unwrap();
        // A crash mid-write leaves half a line with no newline.
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"{\"at\": 5, \"da").unwrap();
        drop(f);
        let c = entry(3, 0, 3, 80, Some(Rating::Ok));
        append(&path, &c).unwrap();
        assert_eq!(read(&path), vec![a, c]);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn rating_names_on_disk() {
        let line = serde_json::to_string(&entry(1, 0, 0, 50, Some(Rating::Rough))).unwrap();
        assert!(line.contains("\"rating\":\"rough\""), "{line}");
        let unrated = serde_json::to_string(&entry(1, 0, 0, 50, None)).unwrap();
        assert!(!unrated.contains("rating"));
    }

    #[test]
    fn stints_track_tempo_and_loops() {
        let mut s = Stint::new(100, 7, 1, (4, 7), false, 60);
        assert!(!s.can_rate());
        s.played(5.0, 60);
        s.played(6.0, 70);
        s.looped(2, 70);
        assert!(s.can_rate());
        assert!(s.is_on(1, (4, 7), false));
        assert!(!s.is_on(1, (4, 8), false));
        let e = s.finish("id", "T", "GTR", Some(Rating::Clean)).unwrap();
        assert_eq!((e.tempo_min, e.tempo_max, e.tempo_last, e.loops, e.secs), (60, 70, 70, 2, 11));
        assert_eq!(e.rated_tempo(), 70);

        // Too short to log unless rated.
        let short = Stint::new(0, 0, 0, (0, 0), true, 100);
        assert!(short.finish("id", "T", "GTR", None).is_none());
        assert!(short.finish("id", "T", "GTR", Some(Rating::Ok)).is_some());
        assert!(!short.can_rate(), "whole-song playing isn't rated");
    }

    #[test]
    fn best_clean_tempo_rises_over_days() {
        let log = vec![
            entry(1, 0, 7, 60, Some(Rating::Clean)),
            entry(1, 0, 7, 70, Some(Rating::Clean)), // same day: replaces 60
            entry(2, 0, 7, 90, Some(Rating::Rough)), // not clean
            entry(3, 0, 3, 95, Some(Rating::Clean)), // doesn't cover bars 4–7
            entry(4, 0, 7, 65, Some(Rating::Clean)), // slower than the best
            entry(5, 0, 9, 85, Some(Rating::Clean)), // covers 0–7 and more
        ];
        assert_eq!(best_clean_over_time(&log, "s1", 0, 0, 7), vec![(1, 70), (5, 85)]);
        assert_eq!(best_clean_over_time(&log, "s1", 0, 0, 3), vec![(1, 70), (3, 95)]);
        assert!(best_clean_over_time(&log, "other", 0, 0, 7).is_empty());
    }
}
