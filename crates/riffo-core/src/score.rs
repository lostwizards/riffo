//! Riffo's song model. Every importer (Guitar Pro files, links, text tabs)
//! produces a `Score`; the renderer and the player only ever read a `Score`.
//!
//! Conventions:
//! - Time is measured in ticks, `TICKS_PER_QUARTER` per quarter note.
//! - Strings are numbered from 1 = highest-pitched string (as tabs are drawn).
//! - `Track::tuning[0]` is the MIDI pitch of string 1.
//! - On percussion tracks `Note::fret` holds the General MIDI drum key.

use serde::{Deserialize, Serialize};

pub const TICKS_PER_QUARTER: u32 = 960;

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero(v: &u8) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Score {
    pub title: String,
    #[serde(default)]
    pub artist: String,
    /// Initial tempo in quarter notes per minute.
    pub tempo: f32,
    pub master_bars: Vec<MasterBar>,
    pub tracks: Vec<Track>,
    /// Set when the rhythm was guessed (plain-text tabs).
    #[serde(default, skip_serializing_if = "is_false")]
    pub approximate_rhythm: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MasterBar {
    pub numerator: u8,
    pub denominator: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub repeat_start: bool,
    /// When this bar closes a repeat: how many times the repeated block is played in total.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub repeat_count: u8,
    /// Bit 0 = played on the 1st pass, bit 1 = 2nd pass, …  0 = always played.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub alternate_endings: u8,
    /// Tempo change (quarter BPM) at the start of this bar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo: Option<f32>,
    /// Incomplete bar (pick-up): its length is the length of its longest voice.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pickup: bool,
    /// Swing: written straight, played with a triplet feel.
    #[serde(default, skip_serializing_if = "TripletFeel::is_none")]
    pub triplet_feel: TripletFeel,
    /// Signs in this bar a jump can lead to (segno, coda, fine).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<Target>,
    /// Jump taken at the end of this bar (D.C., D.S., To Coda).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jump: Option<Jump>,
    /// The tempo glides evenly through this bar and reaches this value at its end
    /// (rit., accel., or a gradual tempo change in Guitar Pro).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glide_to: Option<f32>,
}

/// A sign a jump leads to.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Target {
    Segno,
    SegnoSegno,
    Coda,
    DoubleCoda,
    /// Where the music ends after an "al Fine" jump.
    Fine,
}

/// Where a D.C. / D.S. goes back to.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum JumpFrom {
    /// Da Capo: the beginning.
    Start,
    Segno,
    SegnoSegno,
}

/// How far the music is played after jumping back.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum JumpUntil {
    /// To the end.
    End,
    /// To the Fine sign.
    Fine,
    /// To the "To Coda" sign, then on to the Coda.
    Coda,
    DoubleCoda,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Jump {
    /// D.C. / D.S. (al Fine, al Coda…).
    Back { from: JumpFrom, until: JumpUntil },
    /// "To Coda": taken only on the way through after a jump "al Coda".
    ToCoda,
    ToDoubleCoda,
}

/// Loudness marking (ppp … fff).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dynamic {
    PPP,
    PP,
    P,
    MP,
    MF,
    F,
    FF,
    FFF,
}

impl Dynamic {
    pub const ALL: [Dynamic; 8] = [Dynamic::PPP, Dynamic::PP, Dynamic::P, Dynamic::MP, Dynamic::MF, Dynamic::F, Dynamic::FF, Dynamic::FFF];

    /// MIDI velocity of a normal note at this level (unmarked music plays at about 92).
    pub fn velocity(self) -> u8 {
        match self {
            Dynamic::PPP => 36,
            Dynamic::PP => 48,
            Dynamic::P => 60,
            Dynamic::MP => 74,
            Dynamic::MF => 86,
            Dynamic::F => 98,
            Dynamic::FF => 110,
            Dynamic::FFF => 122,
        }
    }

    /// Reads "pp", "mf", "fff"…
    pub fn parse(text: &str) -> Option<Dynamic> {
        Some(match text.trim() {
            "ppp" => Dynamic::PPP,
            "pp" => Dynamic::PP,
            "p" => Dynamic::P,
            "mp" => Dynamic::MP,
            "mf" => Dynamic::MF,
            "f" => Dynamic::F,
            "ff" => Dynamic::FF,
            "fff" => Dynamic::FFF,
            _ => return None,
        })
    }
}

/// Crescendo / decrescendo (a hairpin under the notes).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Hairpin {
    Crescendo,
    Decrescendo,
}

/// How straight-written notes are played ("swing" / "shuffle").
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TripletFeel {
    #[default]
    None,
    /// Pairs of 8ths played as a quarter-note triplet + an 8th triplet (2:1).
    Eighth,
    /// The same with pairs of 16ths.
    Sixteenth,
}

impl TripletFeel {
    pub fn is_none(&self) -> bool {
        *self == TripletFeel::None
    }

    /// Where a straight position (ticks from the bar start) is actually played.
    pub fn swing(self, t: u32) -> u32 {
        let unit = match self {
            TripletFeel::None => return t,
            TripletFeel::Eighth => TICKS_PER_QUARTER,
            TripletFeel::Sixteenth => TICKS_PER_QUARTER / 2,
        };
        let (base, p) = (t / unit * unit, t % unit);
        let half = unit / 2;
        let long = unit * 2 / 3;
        let p = if p < half { p * long / half } else { long + (p - half) * (unit - long) / half };
        base + p
    }
}

impl Default for MasterBar {
    fn default() -> Self {
        MasterBar {
            numerator: 4,
            denominator: 4,
            section: None,
            repeat_start: false,
            repeat_count: 0,
            alternate_endings: 0,
            tempo: None,
            pickup: false,
            triplet_feel: TripletFeel::None,
            targets: Vec::new(),
            jump: None,
            glide_to: None,
        }
    }
}

impl MasterBar {
    /// Nominal length from the time signature.
    pub fn nominal_ticks(&self) -> u32 {
        let den = self.denominator.max(1) as u32;
        self.numerator.max(1) as u32 * TICKS_PER_QUARTER * 4 / den
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Track {
    pub name: String,
    /// MIDI pitch per string, string 1 (highest) first. Empty for percussion.
    pub tuning: Vec<u8>,
    /// General MIDI program (0–127).
    pub program: u8,
    #[serde(default, skip_serializing_if = "is_false")]
    pub percussion: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub capo: u8,
    /// One bar per master bar.
    pub bars: Vec<Bar>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Bar {
    pub voices: Vec<Voice>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Voice {
    pub beats: Vec<Beat>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Beat {
    pub duration: Duration,
    /// Empty = rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Grace beats are drawn small and take no time.
    #[serde(default, skip_serializing_if = "is_false")]
    pub grace: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub tremolo_picking: bool,
    /// Tempo change (quarter BPM) starting at this beat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo: Option<f32>,
    /// Held longer than written (played at half tempo).
    #[serde(default, skip_serializing_if = "is_false")]
    pub fermata: bool,
    /// Loudness from this beat on (in its voice).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic: Option<Dynamic>,
    /// Under a crescendo / decrescendo hairpin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hairpin: Option<Hairpin>,
}

impl Beat {
    pub fn is_rest(&self) -> bool {
        self.notes.is_empty()
    }
    pub fn ticks(&self) -> u32 {
        if self.grace {
            0
        } else {
            self.duration.ticks()
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Duration {
    /// 1 = whole, 2 = half, 4 = quarter … 128.
    pub value: u8,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dots: u8,
    /// `(n, m)`: n notes in the time of m (a triplet is `(3, 2)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuplet: Option<(u8, u8)>,
}

impl Default for Duration {
    fn default() -> Self {
        Duration { value: 4, dots: 0, tuplet: None }
    }
}

impl Duration {
    pub fn new(value: u8) -> Self {
        Duration { value, dots: 0, tuplet: None }
    }
    pub fn dotted(value: u8, dots: u8) -> Self {
        Duration { value, dots, tuplet: None }
    }

    pub fn ticks(&self) -> u32 {
        let base = TICKS_PER_QUARTER * 4 / self.value.max(1) as u32;
        let mut t = base;
        let mut add = base;
        for _ in 0..self.dots.min(3) {
            add /= 2;
            t += add;
        }
        match self.tuplet {
            Some((n, m)) if n > 0 && m > 0 => t * m as u32 / n as u32,
            _ => t,
        }
    }

    /// Picks the plainest duration for a length in ticks (used by importers that
    /// only know the length). Returns `None` if no single note value fits.
    pub fn from_ticks(ticks: u32) -> Option<Duration> {
        for value in [1u8, 2, 4, 8, 16, 32, 64] {
            for dots in 0..=2u8 {
                let d = Duration::dotted(value, dots);
                if d.ticks() == ticks {
                    return Some(d);
                }
            }
        }
        for value in [1u8, 2, 4, 8, 16, 32, 64] {
            for (n, m) in [(3u8, 2u8), (5, 4), (6, 4), (7, 4), (9, 8)] {
                let d = Duration { value, dots: 0, tuplet: Some((n, m)) };
                if d.ticks() == ticks {
                    return Some(d);
                }
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Slide {
    #[default]
    None,
    /// Slide to the next note, the next note is struck again.
    Shift,
    /// Slide to the next note, legato.
    Legato,
    /// Slide out of the note downwards / upwards.
    OutDown,
    OutUp,
    /// Slide into the note from below / above.
    InBelow,
    InAbove,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Harmonic {
    #[default]
    None,
    Natural,
    Artificial,
    Pinch,
    Tapped,
    Semi,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Note {
    pub string: u8,
    pub fret: u8,
    #[serde(default, skip_serializing_if = "is_false")]
    pub tie: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dead: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub ghost: bool,
    /// Hammer-on / pull-off to the next note on this string.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hammer: bool,
    #[serde(default, skip_serializing_if = "is_default_slide")]
    pub slide: Slide,
    /// Highest bend in semitones (0 = no bend).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub bend: f32,
    #[serde(default, skip_serializing_if = "is_default_harmonic")]
    pub harmonic: Harmonic,
    #[serde(default, skip_serializing_if = "is_false")]
    pub palm_mute: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub let_ring: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub vibrato: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub staccato: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub accent: bool,
}

fn is_default_slide(s: &Slide) -> bool {
    *s == Slide::None
}
fn is_default_harmonic(h: &Harmonic) -> bool {
    *h == Harmonic::None
}
fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

impl Note {
    pub fn new(string: u8, fret: u8) -> Self {
        Note { string, fret, ..Default::default() }
    }
}

impl Track {
    pub fn string_count(&self) -> usize {
        self.tuning.len()
    }

    /// Sounding MIDI pitch of a note on this track.
    pub fn pitch(&self, note: &Note) -> u8 {
        if self.percussion {
            return note.fret.min(127);
        }
        let open = self.tuning.get(note.string.saturating_sub(1) as usize).copied().unwrap_or(40);
        (open as u16 + note.fret as u16 + self.capo as u16).min(127) as u8
    }

    /// True when the track has at least one note anywhere.
    pub fn has_notes(&self) -> bool {
        self.bars.iter().any(|b| b.voices.iter().any(|v| v.beats.iter().any(|be| !be.notes.is_empty())))
    }
}

impl Score {
    /// Real length of bar `index` in ticks (pick-up bars use their content length).
    pub fn bar_ticks(&self, index: usize) -> u32 {
        let mb = &self.master_bars[index];
        if !mb.pickup {
            return mb.nominal_ticks();
        }
        let content = self
            .tracks
            .iter()
            .filter_map(|t| t.bars.get(index))
            .flat_map(|b| b.voices.iter())
            .map(|v| v.beats.iter().map(Beat::ticks).sum::<u32>())
            .max()
            .unwrap_or(0);
        if content == 0 {
            mb.nominal_ticks()
        } else {
            content.min(mb.nominal_ticks())
        }
    }

    /// Start tick of every bar when the bars are read straight through (no repeats),
    /// plus the end tick as the last element.
    pub fn bar_starts(&self) -> Vec<u64> {
        let mut starts = Vec::with_capacity(self.master_bars.len() + 1);
        let mut t = 0u64;
        for i in 0..self.master_bars.len() {
            starts.push(t);
            t += self.bar_ticks(i) as u64;
        }
        starts.push(t);
        starts
    }

    /// Order in which bars are played, following repeats, alternate endings and
    /// jumps (D.C., D.S., To Coda, Fine). Each jump is taken once; after jumping back
    /// repeats aren't played again and only the last ending of each repeat is.
    pub fn play_order(&self) -> Vec<usize> {
        let n = self.master_bars.len();
        let bars = &self.master_bars;
        // The last ending of each repeat (endings belong to the repeat their bar is in).
        let mut group = vec![0usize; n];
        let mut g = 0usize;
        for (i, mb) in bars.iter().enumerate() {
            if mb.repeat_start {
                g = i;
            }
            group[i] = g;
        }
        let top = |m: u8| 8 - m.leading_zeros();
        let last_ending = |i: usize| {
            let best = (0..n).filter(|&k| group[k] == group[i]).map(|k| top(bars[k].alternate_endings)).max().unwrap_or(0);
            top(bars[i].alternate_endings) == best
        };
        let find = |t: Target, after: usize| {
            let at = |k: &usize| bars[*k].targets.contains(&t);
            (after..n).find(at).or_else(|| (0..n).find(at))
        };

        let mut order = Vec::with_capacity(n);
        let mut repeat_start = 0usize;
        let mut pass: u8 = 1;
        let mut i = 0usize;
        let mut jumped = false;
        let mut taken: Vec<usize> = Vec::new();
        let mut until: Option<JumpUntil> = None;
        let limit = n * 16 + 16;
        while i < n && order.len() < limit {
            let mb = &bars[i];
            if mb.repeat_start && !jumped {
                repeat_start = i;
                pass = 1;
            }
            jumped = false;
            let skip = if until.is_some() {
                mb.alternate_endings != 0 && !last_ending(i)
            } else {
                mb.alternate_endings != 0 && pass <= 8 && mb.alternate_endings & (1 << (pass - 1)) == 0
            };
            if skip {
                i += 1;
                continue;
            }
            order.push(i);
            if until == Some(JumpUntil::Fine) && mb.targets.contains(&Target::Fine) {
                break;
            }
            if until.is_none() && mb.repeat_count > 1 && pass < mb.repeat_count {
                pass += 1;
                i = repeat_start;
                jumped = true;
                continue;
            }
            if mb.repeat_count > 0 && pass >= mb.repeat_count {
                pass = 1;
                repeat_start = i + 1;
            }
            if let Some(jump) = mb.jump.filter(|_| !taken.contains(&i)) {
                let dest = match jump {
                    Jump::Back { from, until: u } => {
                        let to = match from {
                            JumpFrom::Start => Some(0),
                            JumpFrom::Segno => find(Target::Segno, 0),
                            JumpFrom::SegnoSegno => find(Target::SegnoSegno, 0),
                        };
                        if to.is_some() {
                            until = Some(u);
                        }
                        to
                    }
                    Jump::ToCoda if until == Some(JumpUntil::Coda) => find(Target::Coda, i + 1),
                    Jump::ToDoubleCoda if until == Some(JumpUntil::DoubleCoda) => find(Target::DoubleCoda, i + 1),
                    _ => None,
                };
                if let Some(d) = dest {
                    taken.push(i);
                    i = d;
                    repeat_start = d;
                    pass = 1;
                    jumped = true;
                    continue;
                }
            }
            i += 1;
        }
        order
    }

    /// Tempo in effect at the start of bar `index`.
    pub fn tempo_at_bar(&self, index: usize) -> f32 {
        self.master_bars[..=index.min(self.master_bars.len().saturating_sub(1))]
            .iter()
            .rev()
            .find_map(|mb| mb.tempo)
            .unwrap_or(self.tempo)
    }

    /// Named sections in bar order: `(name, first bar, last bar)`.
    pub fn sections(&self) -> Vec<(String, usize, usize)> {
        let starts: Vec<(usize, String)> = self
            .master_bars
            .iter()
            .enumerate()
            .filter_map(|(i, mb)| mb.section.clone().filter(|s| !s.trim().is_empty()).map(|s| (i, s)))
            .collect();
        starts
            .iter()
            .enumerate()
            .map(|(k, (bar, name))| {
                let end = starts.get(k + 1).map(|(b, _)| b - 1).unwrap_or(self.master_bars.len() - 1);
                (name.trim().to_string(), *bar, end)
            })
            .collect()
    }

    /// Sections to practise: the named ones, or 8-bar chunks when the song has none.
    pub fn practice_sections(&self) -> Vec<(String, usize, usize)> {
        let named = self.sections();
        if !named.is_empty() {
            return named;
        }
        let n = self.master_bars.len();
        (0..n)
            .step_by(8)
            .map(|a| {
                let b = (a + 7).min(n.saturating_sub(1));
                (format!("Bars {}–{}", a + 1, b + 1), a, b)
            })
            .collect()
    }

    /// Which bars have at least one note on `track`.
    pub fn playing_bars(&self, track: usize) -> Vec<bool> {
        self.tracks
            .get(track)
            .map(|t| t.bars.iter().map(|b| b.voices.iter().any(|v| v.beats.iter().any(|be| !be.notes.is_empty()))).collect())
            .unwrap_or_default()
    }

    /// Makes sure every track has one bar per master bar and every bar a voice,
    /// so later code can index freely.
    pub fn normalize(&mut self) {
        let n = self.master_bars.len();
        for track in &mut self.tracks {
            track.bars.resize_with(n, Bar::default);
            for bar in &mut track.bars {
                if bar.voices.is_empty() {
                    bar.voices.push(Voice::default());
                }
            }
        }
        if self.tempo <= 0.0 {
            self.tempo = 120.0;
        }
        self.resolve_ties();
    }

    /// Files store tied notes without a fret; copy it from the note being held.
    fn resolve_ties(&mut self) {
        for track in &mut self.tracks {
            if track.percussion {
                continue;
            }
            let voices = track.bars.iter().map(|b| b.voices.len()).max().unwrap_or(0);
            for v in 0..voices {
                // Frets of the previous (non-grace) beat in this voice, per string.
                let mut previous: [Option<u8>; 16] = [None; 16];
                for bar in &mut track.bars {
                    let Some(voice) = bar.voices.get_mut(v) else {
                        previous = [None; 16];
                        continue;
                    };
                    for beat in &mut voice.beats {
                        if beat.grace {
                            continue;
                        }
                        let mut current: [Option<u8>; 16] = [None; 16];
                        for note in &mut beat.notes {
                            let s = note.string as usize;
                            if s >= 16 {
                                continue;
                            }
                            if note.tie {
                                match previous[s] {
                                    Some(f) => note.fret = f,
                                    None => note.tie = false, // nothing to hold: a normal note
                                }
                            }
                            current[s] = Some(note.fret);
                        }
                        previous = current;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swing_moves_offbeat_eighths_late() {
        let f = TripletFeel::Eighth;
        assert_eq!(f.swing(0), 0);
        assert_eq!(f.swing(480), 640); // the "and" lands on the 3rd triplet
        assert_eq!(f.swing(960), 960);
        assert_eq!(f.swing(960 + 480), 960 + 640);
        assert_eq!(TripletFeel::Sixteenth.swing(240), 320);
        assert_eq!(TripletFeel::None.swing(480), 480);
    }

    #[test]
    fn durations() {
        assert_eq!(Duration::new(4).ticks(), 960);
        assert_eq!(Duration::new(8).ticks(), 480);
        assert_eq!(Duration::dotted(4, 1).ticks(), 1440);
        assert_eq!(Duration::dotted(2, 2).ticks(), 1920 + 960 + 480);
        assert_eq!(Duration { value: 8, dots: 0, tuplet: Some((3, 2)) }.ticks(), 320);
        assert_eq!(Duration::from_ticks(1440), Some(Duration::dotted(4, 1)));
        assert_eq!(Duration::from_ticks(320).unwrap().tuplet, Some((3, 2)));
    }

    fn bars(spec: &[(bool, u8, u8)]) -> Score {
        Score {
            tempo: 120.0,
            master_bars: spec
                .iter()
                .map(|&(start, count, alt)| MasterBar {
                    repeat_start: start,
                    repeat_count: count,
                    alternate_endings: alt,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn play_order_without_repeats() {
        assert_eq!(bars(&[(false, 0, 0); 3]).play_order(), vec![0, 1, 2]);
    }

    #[test]
    fn play_order_simple_repeat() {
        // |: 0 1 :| 2
        let s = bars(&[(true, 0, 0), (false, 2, 0), (false, 0, 0)]);
        assert_eq!(s.play_order(), vec![0, 1, 0, 1, 2]);
    }

    #[test]
    fn play_order_alternate_endings() {
        // |: 0 [1. 1 :| [2. 2 | 3
        let s = bars(&[(true, 0, 0), (false, 2, 0b01), (false, 0, 0b10), (false, 0, 0)]);
        assert_eq!(s.play_order(), vec![0, 1, 0, 2, 3]);
    }

    #[test]
    fn play_order_da_capo_al_fine() {
        // 0 1(Fine) 2 3(D.C. al Fine)
        let mut s = bars(&[(false, 0, 0); 4]);
        s.master_bars[1].targets.push(Target::Fine);
        s.master_bars[3].jump = Some(Jump::Back { from: JumpFrom::Start, until: JumpUntil::Fine });
        assert_eq!(s.play_order(), vec![0, 1, 2, 3, 0, 1]);
    }

    #[test]
    fn play_order_dal_segno_al_coda_skips_repeats() {
        // 0 |: 1(segno) 2(To Coda) :| 3(D.S. al Coda) 4(coda)
        let mut s = bars(&[(false, 0, 0), (true, 0, 0), (false, 2, 0), (false, 0, 0), (false, 0, 0)]);
        s.master_bars[1].targets.push(Target::Segno);
        s.master_bars[2].jump = Some(Jump::ToCoda);
        s.master_bars[3].jump = Some(Jump::Back { from: JumpFrom::Segno, until: JumpUntil::Coda });
        s.master_bars[4].targets.push(Target::Coda);
        assert_eq!(s.play_order(), vec![0, 1, 2, 1, 2, 3, 1, 2, 4]);
    }

    #[test]
    fn play_order_after_a_jump_takes_the_last_ending() {
        // |: 0 [1. 1 :| [2. 2 | 3(D.C.)
        let mut s = bars(&[(true, 0, 0), (false, 2, 0b01), (false, 0, 0b10), (false, 0, 0)]);
        s.master_bars[3].jump = Some(Jump::Back { from: JumpFrom::Start, until: JumpUntil::End });
        assert_eq!(s.play_order(), vec![0, 1, 0, 2, 3, 0, 2, 3]);
    }

    #[test]
    fn play_order_two_repeat_blocks() {
        let s = bars(&[(true, 2, 0), (true, 3, 0)]);
        assert_eq!(s.play_order(), vec![0, 0, 1, 1, 1]);
    }

    #[test]
    fn pickup_bar_uses_content_length() {
        let mut s = bars(&[(false, 0, 0), (false, 0, 0)]);
        s.master_bars[0].pickup = true;
        s.tracks.push(Track {
            bars: vec![
                Bar { voices: vec![Voice { beats: vec![Beat { duration: Duration::new(8), ..Default::default() }] }] },
                Bar::default(),
            ],
            ..Default::default()
        });
        assert_eq!(s.bar_ticks(0), 480);
        assert_eq!(s.bar_starts(), vec![0, 480, 480 + 3840]);
    }

    #[test]
    fn pitch_uses_tuning_and_capo() {
        let t = Track { tuning: vec![64, 59, 55, 50, 45, 40], capo: 2, ..Default::default() };
        assert_eq!(t.pitch(&Note::new(6, 3)), 45);
        assert_eq!(t.pitch(&Note::new(1, 0)), 66);
    }
}
