//! The song library on disk. Every imported song gets its own folder:
//!
//! ```text
//! <data dir>/library/<id>/
//!   score.json     the song (Riffo's own format)
//!   song.json      title, artist, how it was imported, dates
//!   session.json   practice state: tempo, loop, track, mixer …
//!   original.<ext> the imported file, unchanged (file imports only)
//! ```
//! After import nothing here needs the network.

use crate::score::Score;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SongKind {
    Link,
    File,
    Demo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongMeta {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub kind: SongKind,
    /// Where it came from. Kept for a possible re-import, never shown in the UI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    pub added_at: u64,
    pub last_opened_at: u64,
    #[serde(default)]
    pub approximate_rhythm: bool,
    /// Put away by the user (learned, or paused); hidden from the main list.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarRange {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrackMix {
    pub mute: bool,
    pub solo: bool,
    pub volume: f32,
    /// Guitar sound chosen by the user (guitar tracks only).
    #[serde(default, skip_serializing_if = "GuitarTone::is_auto")]
    pub tone: GuitarTone,
}

impl Default for TrackMix {
    fn default() -> Self {
        TrackMix { mute: false, solo: false, volume: 1.0, tone: GuitarTone::Auto }
    }
}

/// Which guitar sound a track plays with.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GuitarTone {
    /// The instrument the file asks for.
    #[default]
    Auto,
    Clean,
    Overdrive,
}

impl GuitarTone {
    pub const ALL: [GuitarTone; 3] = [GuitarTone::Auto, GuitarTone::Clean, GuitarTone::Overdrive];

    fn is_auto(&self) -> bool {
        *self == GuitarTone::Auto
    }

    pub fn label(self) -> &'static str {
        match self {
            GuitarTone::Auto => "Auto",
            GuitarTone::Clean => "Clean",
            GuitarTone::Overdrive => "Drive",
        }
    }

    /// General MIDI program to play with, given the file's own.
    pub fn program(self, original: u8) -> u8 {
        match self {
            GuitarTone::Auto => original,
            GuitarTone::Clean => 27,     // Electric Guitar (clean)
            GuitarTone::Overdrive => 29, // Overdriven Guitar
        }
    }
}

/// A track the user is learning. Progress is tracked per part.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Part {
    pub track: usize,
    /// Seconds of playback while this part was on screen.
    #[serde(default)]
    pub practiced_secs: u64,
    /// Highest tempo % at which a full loop was played.
    #[serde(default)]
    pub best_loop_tempo: u16,
    #[serde(default)]
    pub loops: u32,
    /// Bar ranges marked as learned.
    #[serde(default)]
    pub done: Vec<DoneRange>,
    /// Share of the part's playing bars marked as learned, 0–100 (cached for the library list).
    #[serde(default)]
    pub progress_pct: u8,
    /// Times the whole song was played from the first bar to the end without
    /// stopping, at 100 % tempo or more.
    #[serde(default)]
    pub full_runs: u32,
    /// Per bar: the best tempo % at which it was played all the way through
    /// (0 = never). Marking bars learned takes its tempo from this, so
    /// mastery always comes from actual playing.
    #[serde(default)]
    pub bar_tempo: Vec<u16>,
}

/// A stretch of bars the user marked as learned.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct DoneRange {
    pub start: usize,
    pub end: usize,
    /// Tempo % it was played at when marked.
    #[serde(default)]
    pub tempo_pct: u16,
    /// When it was marked (seconds since 1970).
    #[serde(default)]
    pub at: u64,
}

impl Part {
    pub fn new(track: usize) -> Self {
        Part { track, practiced_secs: 0, best_loop_tempo: 0, loops: 0, done: Vec::new(), progress_pct: 0, full_runs: 0, bar_tempo: Vec::new() }
    }

    pub fn is_bar_done(&self, bar: usize) -> bool {
        self.done.iter().any(|d| bar >= d.start && bar <= d.end)
    }

    /// The marked range that exactly matches `start..=end`, if any.
    pub fn done_range(&self, start: usize, end: usize) -> Option<&DoneRange> {
        self.done.iter().find(|d| d.start == start && d.end == end)
    }

    pub fn is_range_done(&self, start: usize, end: usize) -> bool {
        (start..=end).all(|b| self.is_bar_done(b))
    }

    pub fn mark_done(&mut self, start: usize, end: usize, tempo_pct: u16) {
        // Replace whatever was recorded for these bars (splitting ranges that stick out).
        self.unmark(start, end);
        self.done.push(DoneRange { start, end, tempo_pct, at: now_secs() });
        self.done.sort_by_key(|d| d.start);
    }

    /// Un-marks every bar in `start..=end` (splitting ranges that stick out).
    pub fn unmark(&mut self, start: usize, end: usize) {
        let mut kept = Vec::new();
        for d in self.done.drain(..) {
            if d.end < start || d.start > end {
                kept.push(d);
                continue;
            }
            if d.start < start {
                kept.push(DoneRange { end: start - 1, ..d });
            }
            if d.end > end {
                kept.push(DoneRange { start: end + 1, ..d });
            }
        }
        self.done = kept;
    }

    /// The tempo recorded for marked bars `start..=end` (the lowest); None if
    /// any of them isn't marked.
    pub fn marked_tempo(&self, start: usize, end: usize) -> Option<u16> {
        (start..=end).map(|b| self.done.iter().find(|d| b >= d.start && b <= d.end).map(|d| d.tempo_pct)).collect::<Option<Vec<_>>>()?.into_iter().min()
    }

    /// Records that `bar` was played through at `tempo`.
    pub fn record_bar(&mut self, bar: usize, tempo: u16) {
        if self.bar_tempo.len() <= bar {
            self.bar_tempo.resize(bar + 1, 0);
        }
        self.bar_tempo[bar] = self.bar_tempo[bar].max(tempo);
    }

    /// The tempo at which every playing bar of `start..=end` has been played
    /// through (the slowest of them); 0 if any of them never was.
    pub fn played_tempo(&self, start: usize, end: usize, playing_bars: &[bool]) -> u16 {
        let bars: Vec<usize> = (start..=end).filter(|&b| playing_bars.get(b).copied().unwrap_or(false)).collect();
        let bars = if bars.is_empty() { (start..=end).collect() } else { bars };
        bars.iter().map(|&b| self.bar_tempo.get(b).copied().unwrap_or(0)).min().unwrap_or(0)
    }

    /// Updates `progress_pct` from which bars have notes on this track.
    pub fn update_progress(&mut self, playing_bars: &[bool]) {
        let total = playing_bars.iter().filter(|&&p| p).count();
        let done = playing_bars.iter().enumerate().filter(|(i, &p)| p && self.is_bar_done(*i)).count();
        self.progress_pct = (done * 100).checked_div(total).unwrap_or(0) as u8;
    }
}

/// Speed trainer: start slow, speed up every few clean loops.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Trainer {
    pub on: bool,
    pub from_pct: u16,
    pub step_pct: u16,
    pub every_loops: u16,
    pub to_pct: u16,
}

impl Default for Trainer {
    fn default() -> Self {
        Trainer { on: false, from_pct: 60, step_pct: 5, every_loops: 2, to_pct: 100 }
    }
}

/// Everything needed to reopen a song exactly where you left it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SessionState {
    /// Track currently on screen.
    pub selected_track: usize,
    /// Tracks the user is learning; empty until they pick one.
    pub parts: Vec<Part>,
    /// The part the song opens on.
    pub default_part: Option<usize>,
    /// Mutes your parts so you play them yourself over the rest of the band.
    pub play_along: bool,
    pub trainer: Trainer,
    pub tempo_pct: u16,
    pub metronome: bool,
    pub count_in: bool,
    pub looping: bool,
    pub range: Option<BarRange>,
    pub position_bar: usize,
    pub mix: Vec<TrackMix>,
    /// Don't tint learned bars green on the sheet and song map.
    pub hide_done: bool,
    /// Practice sections as the user named them; None uses the song's own
    /// (its markers, or 8-bar chunks).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sections: Option<Vec<NamedRange>>,
}

/// A bar range with a name: a practice section.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NamedRange {
    pub name: String,
    pub start: usize,
    pub end: usize,
}

impl SessionState {
    pub fn part(&self, track: usize) -> Option<&Part> {
        self.parts.iter().find(|p| p.track == track)
    }
    pub fn part_mut(&mut self, track: usize) -> Option<&mut Part> {
        self.parts.iter_mut().find(|p| p.track == track)
    }
    pub fn is_part(&self, track: usize) -> bool {
        self.part(track).is_some()
    }
    /// Starts learning `track`; the first part becomes the default.
    pub fn add_part(&mut self, track: usize) {
        if !self.is_part(track) {
            self.parts.push(Part::new(track));
        }
        if self.default_part.is_none() {
            self.default_part = Some(track);
        }
    }
    pub fn remove_part(&mut self, track: usize) {
        self.parts.retain(|p| p.track != track);
        if self.default_part == Some(track) {
            self.default_part = self.parts.first().map(|p| p.track);
        }
    }
    /// The practice sections: the user's own if they edited them, else the song's.
    pub fn practice_sections(&self, score: &Score) -> Vec<(String, usize, usize)> {
        match &self.sections {
            Some(list) => {
                let n = score.master_bars.len();
                let mut v: Vec<(String, usize, usize)> =
                    list.iter().filter(|s| s.start <= s.end && s.end < n).map(|s| (s.name.clone(), s.start, s.end)).collect();
                v.sort_by_key(|s| (s.1, s.2));
                v
            }
            None => score.practice_sections(),
        }
    }

    /// The section bands to draw on the song map: the user's own, or the song's markers.
    pub fn marker_sections(&self, score: &Score) -> Vec<(String, usize, usize)> {
        if self.sections.is_some() {
            self.practice_sections(score)
        } else {
            score.sections()
        }
    }

    /// Starts editing sections: copies the song's into the user's own list.
    pub fn own_sections(&mut self, score: &Score) -> &mut Vec<NamedRange> {
        if self.sections.is_none() {
            let list = score.practice_sections().into_iter().map(|(name, start, end)| NamedRange { name, start, end }).collect();
            self.sections = Some(list);
        }
        self.sections.as_mut().unwrap()
    }

    /// The name of the section that is exactly, or contains, `start..=end`.
    pub fn section_name(&self, score: &Score, start: usize, end: usize) -> Option<String> {
        let secs = self.practice_sections(score);
        secs.iter()
            .find(|s| s.1 == start && s.2 == end)
            .or_else(|| secs.iter().find(|s| s.1 <= start && s.2 >= end))
            .map(|s| s.0.clone())
    }

    /// Mixer settings with "play along" applied (your parts muted).
    pub fn effective_mix(&self) -> Vec<TrackMix> {
        let mut mix = self.mix.clone();
        if self.play_along {
            for p in &self.parts {
                if let Some(m) = mix.get_mut(p.track) {
                    m.mute = true;
                    m.solo = false;
                }
            }
        }
        mix
    }
}

impl Default for SessionState {
    fn default() -> Self {
        SessionState {
            selected_track: 0,
            parts: Vec::new(),
            default_part: None,
            play_along: false,
            trainer: Trainer::default(),
            tempo_pct: 100,
            metronome: false,
            count_in: false,
            looping: false,
            range: None,
            position_bar: 0,
            mix: Vec::new(),
            hide_done: false,
            sections: None,
        }
    }
}

#[derive(Debug)]
pub enum LibraryError {
    Io(std::io::Error),
    Json(serde_json::Error),
    NotFound(String),
}

impl std::fmt::Display for LibraryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LibraryError::Io(e) => write!(f, "Could not read or write the library: {e}"),
            LibraryError::Json(e) => write!(f, "A library file is damaged: {e}"),
            LibraryError::NotFound(id) => write!(f, "Song {id} is not in the library."),
        }
    }
}
impl std::error::Error for LibraryError {}
impl From<std::io::Error> for LibraryError {
    fn from(e: std::io::Error) -> Self {
        LibraryError::Io(e)
    }
}
impl From<serde_json::Error> for LibraryError {
    fn from(e: serde_json::Error) -> Self {
        LibraryError::Json(e)
    }
}

pub type Result<T> = std::result::Result<T, LibraryError>;

pub struct Library {
    root: PathBuf,
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Library {
    /// The library in the platform's app-data folder
    /// (Mac: ~/Library/Application Support/Riffo, Windows: %APPDATA%\Riffo).
    pub fn default_location() -> Result<Library> {
        let dirs = directories::ProjectDirs::from("app", "Riffo", "Riffo")
            .ok_or_else(|| LibraryError::Io(std::io::Error::other("no home folder")))?;
        Library::open(dirs.data_dir().join("library"))
    }

    pub fn open(root: impl Into<PathBuf>) -> Result<Library> {
        let root = root.into();
        std::fs::create_dir_all(&root)?;
        Ok(Library { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// App settings (see `settings`).
    pub fn settings_path(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    /// The practice log, one line per stint (see `history`).
    pub fn history_path(&self) -> PathBuf {
        self.root.join("history.jsonl")
    }

    /// XP, streak and badges, shared by every song (see `practice::Progress`).
    pub fn progress_path(&self) -> PathBuf {
        self.root.join("progress.json")
    }

    fn folder(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    /// Stores a freshly imported song and returns its metadata.
    pub fn add(
        &self,
        score: &Score,
        kind: SongKind,
        origin: Option<String>,
        original_file: Option<&Path>,
    ) -> Result<SongMeta> {
        let id = self.new_id(&score.title);
        let dir = self.folder(&id);
        std::fs::create_dir_all(&dir)?;
        let now = now_secs();
        let meta = SongMeta {
            id: id.clone(),
            title: if score.title.trim().is_empty() { "Untitled".into() } else { score.title.clone() },
            artist: score.artist.clone(),
            kind,
            origin,
            added_at: now,
            last_opened_at: now,
            approximate_rhythm: score.approximate_rhythm,
            archived: false,
        };
        write_json(&dir.join("score.json"), score)?;
        write_json(&dir.join("song.json"), &meta)?;
        let session = SessionState { mix: vec![TrackMix::default(); score.tracks.len()], ..Default::default() };
        write_json(&dir.join("session.json"), &session)?;
        if let Some(src) = original_file {
            let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("bin").to_ascii_lowercase();
            std::fs::copy(src, dir.join(format!("original.{ext}")))?;
        }
        Ok(meta)
    }

    /// All songs, most recently opened first.
    pub fn list(&self) -> Vec<SongMeta> {
        let mut songs: Vec<SongMeta> = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| read_json::<SongMeta>(&e.path().join("song.json")).ok())
            .collect();
        songs.sort_by_key(|a| std::cmp::Reverse(a.last_opened_at));
        songs
    }

    pub fn load_score(&self, id: &str) -> Result<Score> {
        let path = self.folder(id).join("score.json");
        if !path.exists() {
            return Err(LibraryError::NotFound(id.to_string()));
        }
        let mut score: Score = read_json(&path)?;
        score.normalize();
        Ok(score)
    }

    pub fn load_session(&self, id: &str) -> SessionState {
        read_json(&self.folder(id).join("session.json")).unwrap_or_default()
    }

    pub fn save_session(&self, id: &str, session: &SessionState) -> Result<()> {
        write_json(&self.folder(id).join("session.json"), session)
    }

    pub fn touch(&self, id: &str) -> Result<()> {
        let path = self.folder(id).join("song.json");
        let mut meta: SongMeta = read_json(&path)?;
        meta.last_opened_at = now_secs();
        write_json(&path, &meta)
    }

    /// Archives or restores a song.
    pub fn set_archived(&self, id: &str, archived: bool) -> Result<()> {
        let path = self.folder(id).join("song.json");
        let mut meta: SongMeta = read_json(&path)?;
        meta.archived = archived;
        write_json(&path, &meta)
    }

    /// Swaps in a freshly downloaded version of a song, keeping the user's
    /// progress. Tracks are matched by name and kind, so progress follows a
    /// part even if the tracks moved; bar marks past the new end are dropped.
    /// The old version stays as `score.previous.json`.
    pub fn replace_score(&self, id: &str, new: &Score) -> Result<Reimport> {
        let dir = self.folder(id);
        let old = self.load_score(id)?;
        let session = self.load_session(id);
        let (session, report) = remap_session(&old, new, session);
        std::fs::copy(dir.join("score.json"), dir.join("score.previous.json"))?;
        write_json(&dir.join("score.json"), new)?;
        self.save_session(id, &session)?;
        let path = dir.join("song.json");
        let mut meta: SongMeta = read_json(&path)?;
        meta.approximate_rhythm = new.approximate_rhythm;
        if meta.artist.trim().is_empty() {
            meta.artist = new.artist.clone();
        }
        write_json(&path, &meta)?;
        Ok(report)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let dir = self.folder(id);
        if dir.starts_with(&self.root) && dir != self.root {
            std::fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    fn new_id(&self, title: &str) -> String {
        let slug: String = title
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
            .collect::<String>()
            .split('-')
            .filter(|s| !s.is_empty())
            .take(6)
            .collect::<Vec<_>>()
            .join("-");
        let base = if slug.is_empty() { "song".to_string() } else { slug };
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let mut id = format!("{base}-{:x}", stamp % 0xff_ffff);
        let mut n = 2;
        while self.folder(&id).exists() {
            id = format!("{base}-{:x}-{n}", stamp % 0xff_ffff);
            n += 1;
        }
        id
    }
}

/// What a re-import changed, for telling the user.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reimport {
    /// Parts whose track isn't in the new version (their progress is gone).
    pub lost_parts: Vec<String>,
    /// Bars before and after.
    pub bars: (usize, usize),
    pub tracks: (usize, usize),
}

/// For each old track, the new track it became (if any).
pub fn match_tracks(old: &Score, new: &Score) -> Vec<Option<usize>> {
    let kind = |t: &crate::score::Track| (t.percussion, t.tuning.len());
    let mut taken = vec![false; new.tracks.len()];
    let mut out = vec![None; old.tracks.len()];
    // Best first: same name and kind; then same name; then same place and kind.
    let passes: [&dyn Fn(usize, usize) -> bool; 3] = [
        &|i, j| old.tracks[i].name.trim() == new.tracks[j].name.trim() && kind(&old.tracks[i]) == kind(&new.tracks[j]),
        &|i, j| old.tracks[i].name.trim().eq_ignore_ascii_case(new.tracks[j].name.trim()),
        &|i, j| i == j && kind(&old.tracks[i]) == kind(&new.tracks[j]),
    ];
    for pass in passes {
        for (i, slot) in out.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            if let Some(j) = (0..new.tracks.len()).find(|&j| !taken[j] && pass(i, j)) {
                taken[j] = true;
                *slot = Some(j);
            }
        }
    }
    out
}

/// Moves practice state from `old`'s tracks and bars onto `new`'s.
pub fn remap_session(old: &Score, new: &Score, mut s: SessionState) -> (SessionState, Reimport) {
    let map = match_tracks(old, new);
    let to = |t: usize| map.get(t).copied().flatten();
    let bars = new.master_bars.len();
    let mut report = Reimport { bars: (old.master_bars.len(), bars), tracks: (old.tracks.len(), new.tracks.len()), ..Default::default() };

    let mut parts = Vec::new();
    for mut p in std::mem::take(&mut s.parts) {
        match to(p.track) {
            Some(t) => {
                p.track = t;
                p.done.retain_mut(|r| {
                    r.end = r.end.min(bars.saturating_sub(1));
                    r.start < bars
                });
                p.bar_tempo.truncate(bars);
                parts.push(p);
            }
            None => report.lost_parts.push(old.tracks.get(p.track).map(|t| t.name.clone()).unwrap_or_default()),
        }
    }
    s.parts = parts;
    s.default_part = s.default_part.and_then(to).or_else(|| s.parts.first().map(|p| p.track));
    s.selected_track = to(s.selected_track).or(s.default_part).unwrap_or(0);

    let mut mix = vec![TrackMix::default(); new.tracks.len()];
    for (i, m) in s.mix.iter().enumerate() {
        if let Some(j) = to(i) {
            mix[j] = m.clone();
        }
    }
    s.mix = mix;

    if s.range.is_some_and(|r| r.end >= bars) {
        s.range = None;
        s.looping = false;
    }
    if s.position_bar >= bars {
        s.position_bar = 0;
    }
    if let Some(list) = &mut s.sections {
        list.retain(|r| r.start < bars);
        for r in list.iter_mut() {
            r.end = r.end.min(bars.saturating_sub(1));
        }
    }
    (s, report)
}

pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    // Write to a temp file first so a crash never leaves half a file behind.
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(value)?)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

pub(crate) fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    Ok(serde_json::from_slice(&std::fs::read(path)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::demo_score;

    #[test]
    fn named_sections_replace_the_songs_own() {
        let score = demo_score();
        let mut s = SessionState::default();
        assert_eq!(s.practice_sections(&score), score.practice_sections());
        let n = score.master_bars.len();

        // Editing starts from the song's sections.
        let own = s.own_sections(&score);
        assert_eq!(own.len(), score.practice_sections().len());
        own[0].name = "Intro riff".into();
        own.push(NamedRange { name: "Hard bit".into(), start: 1, end: 2 });
        own.push(NamedRange { name: "Out of range".into(), start: 0, end: n + 5 });
        let secs = s.practice_sections(&score);
        assert_eq!(secs[0].0, "Intro riff");
        assert!(secs.iter().any(|x| x == &("Hard bit".to_string(), 1, 2)));
        assert!(secs.iter().all(|x| x.2 < n), "ranges past the end are dropped");
        assert!(secs.windows(2).all(|w| (w[0].1, w[0].2) <= (w[1].1, w[1].2)), "sorted by bars");

        assert_eq!(s.section_name(&score, 1, 2).as_deref(), Some("Hard bit"));
        // Saved and loaded with the session; absent when never edited.
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<SessionState>(&json).unwrap(), s);
        assert!(!serde_json::to_string(&SessionState::default()).unwrap().contains("sections"));
    }

    #[test]
    fn marking_replaces_overlapping_ranges() {
        let mut p = Part::new(0);
        p.mark_done(0, 7, 60);
        p.mark_done(4, 11, 90);
        assert_eq!(p.marked_tempo(0, 3), Some(60));
        assert_eq!(p.marked_tempo(4, 11), Some(90));
        assert_eq!(p.done.len(), 2);
    }

    #[test]
    fn add_list_load_and_save_session() {
        let dir = std::env::temp_dir().join(format!("riffo-lib-test-{}", std::process::id()));
        let lib = Library::open(&dir).unwrap();
        let score = demo_score();
        let meta = lib.add(&score, SongKind::Link, Some("https://example.com/x".into()), None).unwrap();
        assert_eq!(lib.list().len(), 1);
        assert_eq!(lib.load_score(&meta.id).unwrap(), score);

        let mut session = lib.load_session(&meta.id);
        assert_eq!(session.mix.len(), 3);
        session.tempo_pct = 70;
        session.range = Some(BarRange { start: 2, end: 3 });
        lib.save_session(&meta.id, &session).unwrap();
        assert_eq!(lib.load_session(&meta.id), session);

        // Parts: the first becomes the default; play-along mutes them.
        session.add_part(1);
        session.add_part(0);
        assert_eq!(session.default_part, Some(1));
        session.play_along = true;
        let mix = session.effective_mix();
        assert!(mix[0].mute && mix[1].mute && !mix[2].mute);
        session.remove_part(1);
        assert_eq!(session.default_part, Some(0));

        // Learned sections
        let part = session.part_mut(0).unwrap();
        part.mark_done(2, 3, 85);
        assert!(part.is_bar_done(2) && part.is_bar_done(3) && !part.is_bar_done(4));
        assert_eq!(part.done_range(2, 3).unwrap().tempo_pct, 85);
        part.mark_done(0, 5, 100); // swallows the smaller range
        assert_eq!(part.done.len(), 1);
        part.unmark(2, 3);
        assert_eq!(part.done.iter().map(|d| (d.start, d.end)).collect::<Vec<_>>(), vec![(0, 1), (4, 5)]);
        part.update_progress(&[true, true, true, true, false, true]);
        assert_eq!(part.progress_pct, 60);

        // Played tempo: the slowest playing bar; silent bars don't count.
        let playing = [true, true, false, true];
        assert_eq!(part.played_tempo(0, 3, &playing), 0);
        part.record_bar(0, 80);
        part.record_bar(1, 100);
        part.record_bar(3, 90);
        part.record_bar(1, 70);
        assert_eq!(part.played_tempo(0, 3, &playing), 80);
        assert_eq!(part.played_tempo(1, 1, &playing), 100);
        assert_eq!(part.played_tempo(2, 2, &playing), 0);

        lib.delete(&meta.id).unwrap();
        assert!(lib.list().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reimport_keeps_progress_on_moved_tracks() {
        let old = demo_score();
        assert!(old.tracks.len() >= 2);
        // The new version has the tracks swapped and is 2 bars shorter.
        let mut new = old.clone();
        new.tracks.swap(0, 1);
        let bars = old.master_bars.len() - 2;
        new.master_bars.truncate(bars);
        for t in &mut new.tracks {
            t.bars.truncate(bars);
        }
        let mut s = SessionState { mix: vec![TrackMix::default(); old.tracks.len()], ..Default::default() };
        s.add_part(0);
        s.mix[0].volume = 0.5;
        s.part_mut(0).unwrap().mark_done(0, 1, 90);
        s.part_mut(0).unwrap().mark_done(bars - 1, bars + 1, 80);
        s.range = Some(BarRange { start: 1, end: bars + 1 });
        let (s, report) = remap_session(&old, &new, s);
        assert_eq!(s.parts.len(), 1);
        assert_eq!(s.parts[0].track, 1, "follows the track to its new place");
        assert_eq!(s.default_part, Some(1));
        assert_eq!(s.mix[1].volume, 0.5);
        assert!(s.parts[0].done.iter().all(|r| r.end < bars));
        assert!(s.parts[0].is_bar_done(0) && s.parts[0].is_bar_done(bars - 1));
        assert_eq!(s.range, None, "a loop past the new end is dropped");
        assert!(report.lost_parts.is_empty());
        assert_eq!(report.bars, (bars + 2, bars));

        // A part whose track is gone is reported.
        let mut gone = old.clone();
        gone.tracks.remove(0);
        for t in &mut gone.tracks {
            t.name = format!("{} (new)", t.name);
        }
        let mut s = SessionState::default();
        s.add_part(0);
        let (s, report) = remap_session(&old, &gone, s);
        assert!(s.parts.is_empty());
        assert_eq!(report.lost_parts, vec![old.tracks[0].name.clone()]);
    }

    #[test]
    fn replace_score_keeps_the_old_version() {
        let dir = std::env::temp_dir().join(format!("riffo-reimport-{}", std::process::id()));
        let lib = Library::open(&dir).unwrap();
        let score = demo_score();
        let meta = lib.add(&score, SongKind::Link, Some("https://example.com/x".into()), None).unwrap();
        let mut newer = score.clone();
        newer.tempo = 99.0;
        lib.replace_score(&meta.id, &newer).unwrap();
        assert_eq!(lib.load_score(&meta.id).unwrap().tempo, 99.0);
        assert!(dir.join(&meta.id).join("score.previous.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
