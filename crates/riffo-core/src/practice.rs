//! Gamification: XP and levels, daily streaks, section mastery, song rank and
//! badges. Rewards only real practice: playing time, loops long enough to be
//! actual practice, and bars marked learned at a higher tempo.
//!
//! Pure logic, no clock: the app passes in the local day number and hour, so
//! everything here is testable. All of it is stored in one `progress.json`.

use crate::instrument::Instrument;
use crate::library::{write_json, Part, Result};
use crate::score::Score;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// A day counts towards the streak after this much practice.
pub const DAY_MIN_SECS: u32 = 5 * 60;
pub const MAX_LEVEL: u32 = 50;
/// Rest-day tokens you can hold at once (one is earned per 7-day run).
pub const MAX_REST_TOKENS: u32 = 3;
/// Loops shorter than this (in playback seconds) earn nothing, so looping one
/// beat doesn't farm XP.
pub const LOOP_MIN_SECS: f64 = 8.0;
/// Tempo at or below which a loop counts as slow practice.
pub const SLOW_TEMPO: u16 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Badge {
    FirstRiff,
    SlowHands,
    FullSpeed,
    Overdrive,
    SectionMaster,
    SRank,
    WeekOne,
    MonthOne,
    Marathon,
    LowEnd,
    FourStrings,
    Multi,
    Collector,
    NightShift,
}

impl Badge {
    pub const ALL: [Badge; 14] = [
        Badge::FirstRiff,
        Badge::SlowHands,
        Badge::FullSpeed,
        Badge::Overdrive,
        Badge::SectionMaster,
        Badge::SRank,
        Badge::WeekOne,
        Badge::MonthOne,
        Badge::Marathon,
        Badge::LowEnd,
        Badge::FourStrings,
        Badge::Multi,
        Badge::Collector,
        Badge::NightShift,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Badge::FirstRiff => "FIRST RIFF",
            Badge::SlowHands => "SLOW HANDS",
            Badge::FullSpeed => "FULL SPEED",
            Badge::Overdrive => "OVERDRIVE",
            Badge::SectionMaster => "SECTION MASTER",
            Badge::SRank => "S-RANK",
            Badge::WeekOne => "WEEK ONE",
            Badge::MonthOne => "MONTH ONE",
            Badge::Marathon => "MARATHON",
            Badge::LowEnd => "LOW END",
            Badge::FourStrings => "FOUR STRINGS",
            Badge::Multi => "MULTI",
            Badge::Collector => "COLLECTOR",
            Badge::NightShift => "NIGHT SHIFT",
        }
    }

    /// How to unlock it, shown on the badges screen.
    pub fn hint(self) -> &'static str {
        match self {
            Badge::FirstRiff => "Finish your first practice session",
            Badge::SlowHands => "20 loops at 60% tempo or slower",
            Badge::FullSpeed => "Learn a section, played at 100%",
            Badge::Overdrive => "Learn a section, played at 120%",
            Badge::SectionMaster => "Master 10 sections",
            Badge::SRank => "Get a song to rank S",
            Badge::WeekOne => "7-day streak",
            Badge::MonthOne => "30-day streak",
            Badge::Marathon => "Practise 60 minutes in one day",
            Badge::LowEnd => "Master a section on bass",
            Badge::FourStrings => "Master a section on ukulele",
            Badge::Multi => "Master sections on two instruments",
            Badge::Collector => "25 songs in the library",
            Badge::NightShift => "Practise after midnight",
        }
    }
}

/// Song rank for one part, D (just started) to S (mastered and played through).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Rank {
    D,
    C,
    B,
    A,
    S,
}

impl Rank {
    pub fn letter(self) -> &'static str {
        match self {
            Rank::D => "D",
            Rank::C => "C",
            Rank::B => "B",
            Rank::A => "A",
            Rank::S => "S",
        }
    }
}

/// How far a section is: its best clean tempo fills the meter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Meter {
    /// Nothing marked yet.
    None,
    /// Some bars marked, or all of them below 50 %.
    Started,
    Half,
    ThreeQuarters,
    Ninety,
    Mastered,
}

impl Meter {
    pub fn from_tempo(tempo: u16) -> Meter {
        match tempo {
            100.. => Meter::Mastered,
            90..=99 => Meter::Ninety,
            75..=89 => Meter::ThreeQuarters,
            50..=74 => Meter::Half,
            _ => Meter::Started,
        }
    }

    /// How full the meter is, 0.0–1.0.
    pub fn fill(self) -> f32 {
        match self {
            Meter::None | Meter::Started => 0.0,
            Meter::Half => 0.5,
            Meter::ThreeQuarters => 0.75,
            Meter::Ninety => 0.9,
            Meter::Mastered => 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SectionMastery {
    pub name: String,
    pub start: usize,
    pub end: usize,
    /// Lowest tempo among the section's learned bars; 0 unless every bar is learned.
    pub tempo: u16,
    pub meter: Meter,
}

/// Mastery of every practice section in `list` (see
/// `SessionState::practice_sections`) that has notes on `track`.
pub fn sections(list: Vec<(String, usize, usize)>, score: &Score, track: usize, part: &Part) -> Vec<SectionMastery> {
    let playing = score.playing_bars(track);
    list.into_iter()
        .filter_map(|(name, start, end)| {
            let bars: Vec<usize> = (start..=end).filter(|&b| playing.get(b).copied().unwrap_or(false)).collect();
            if bars.is_empty() {
                return None;
            }
            let tempos: Vec<Option<u16>> = bars.iter().map(|&b| part.done.iter().find(|d| b >= d.start && b <= d.end).map(|d| d.tempo_pct)).collect();
            let (tempo, meter) = if tempos.iter().all(Option::is_some) {
                let t = tempos.iter().flatten().copied().min().unwrap_or(0);
                (t, Meter::from_tempo(t))
            } else if tempos.iter().any(Option::is_some) {
                (0, Meter::Started)
            } else {
                (0, Meter::None)
            };
            Some(SectionMastery { name, start, end, tempo, meter })
        })
        .collect()
}

/// S: every section mastered and a full run-through at 100 %. A: every section
/// at 90 % or better. B: 60 % of the sections learned at 50 % tempo or more.
/// C: 25 % of them. D: anything less. Only played tempos count, so marking
/// bars without playing them never raises the rank.
pub fn rank(part: &Part, sections: &[SectionMastery]) -> Rank {
    if sections.is_empty() {
        return Rank::D;
    }
    let share = |m: Meter| sections.iter().filter(|s| s.meter >= m).count() as f32 / sections.len() as f32;
    if share(Meter::Mastered) >= 1.0 && part.full_runs > 0 {
        Rank::S
    } else if share(Meter::Ninety) >= 1.0 {
        Rank::A
    } else if share(Meter::Half) >= 0.6 {
        Rank::B
    } else if share(Meter::Half) >= 0.25 {
        Rank::C
    } else {
        Rank::D
    }
}

/// Total XP needed to reach `level` (level 1 needs none).
pub fn xp_for_level(level: u32) -> u64 {
    let n = level.clamp(1, MAX_LEVEL) as u64 - 1;
    40 * n + 6 * n * n
}

pub fn level_for_xp(xp: u64) -> u32 {
    (1..=MAX_LEVEL).rev().find(|&l| xp >= xp_for_level(l)).unwrap_or(1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Streak {
    /// Days in a row (today included once it counts).
    pub days: u32,
    pub best: u32,
    /// Rest-day tokens in hand.
    pub tokens: u32,
    /// Today already has enough practice to count.
    pub today_done: bool,
}

/// Something the player did. Days are local day numbers (any numbering where
/// consecutive days differ by one), hours are local 0–23.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Seconds of actual playback (count-in excluded).
    Practice { secs: u32, day: i32, hour: u32 },
    /// A loop finished; `secs` is how long it played.
    Loop { tempo: u16, secs: f64 },
    /// Bars marked learned at `tempo`. `key` identifies song, track and bars.
    Learned { key: String, tempo: u16 },
    /// A section's every bar is learned at 100 % or more.
    SectionMastered { key: String, tempo: u16, instrument: Instrument },
    /// The speed trainer stepped up a level.
    TrainerStep,
    /// The whole song played from the first bar to the end without stopping.
    RunThrough { tempo: u16 },
    /// A part's rank after a change.
    Rank(Rank),
    /// Songs in the library.
    Library { songs: usize },
    /// A song was closed after `secs` of playback.
    SessionEnd { secs: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unlock {
    Level(u32),
    Badge(Badge),
}

/// Everything the gamification remembers, across all songs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub xp: u64,
    /// Practice seconds not yet turned into XP (1 XP per full minute).
    pub xp_secs: u32,
    /// Practice seconds per local day.
    pub days: BTreeMap<i32, u32>,
    /// Unlocked badges and when (seconds since 1970). Badges this version
    /// doesn't know (renamed or removed) are skipped when loading.
    #[serde(deserialize_with = "known_badges")]
    pub badges: BTreeMap<Badge, u64>,
    pub slow_loops: u32,
    pub loops: u32,
    pub sessions: u32,
    pub run_throughs: u32,
    /// Best tempo each marked bar range was learned at, so re-marking only
    /// pays when the tempo improves.
    pub learned: BTreeMap<String, u16>,
    /// Sections mastered (song/track/bars), and on which instruments.
    pub mastered: BTreeSet<String>,
    pub mastered_on: BTreeSet<String>,
}

/// Reads the badge map, keeping only badge names this version knows.
fn known_badges<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<BTreeMap<Badge, u64>, D::Error> {
    use serde::de::IntoDeserializer;
    let raw = BTreeMap::<String, u64>::deserialize(d)?;
    Ok(raw
        .into_iter()
        .filter_map(|(name, at)| {
            let de: serde::de::value::StrDeserializer<serde::de::value::Error> = name.as_str().into_deserializer();
            Badge::deserialize(de).ok().map(|b| (b, at))
        })
        .collect())
}

impl Progress {
    /// Loads progress safely; see [`crate::progress_file::open`].
    pub fn open(path: &Path) -> crate::progress_file::Loaded {
        crate::progress_file::open(path)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_json(path, self)
    }

    pub fn level(&self) -> u32 {
        level_for_xp(self.xp)
    }

    /// (XP into the current level, XP the level spans); (0, 0) at the top level.
    pub fn level_progress(&self) -> (u64, u64) {
        let l = self.level();
        if l >= MAX_LEVEL {
            return (0, 0);
        }
        let base = xp_for_level(l);
        (self.xp - base, xp_for_level(l + 1) - base)
    }

    pub fn day_secs(&self, day: i32) -> u32 {
        self.days.get(&day).copied().unwrap_or(0)
    }

    pub fn has(&self, badge: Badge) -> bool {
        self.badges.contains_key(&badge)
    }

    /// The streak as of `today`. Walks the history: a counted day extends the
    /// streak, every 7 counted days earn a rest token, and a missed day spends
    /// a token instead of resetting. Today never breaks the streak (it isn't over).
    pub fn streak(&self, today: i32) -> Streak {
        let Some(&first) = self.days.keys().next() else {
            return Streak { days: 0, best: 0, tokens: 0, today_done: false };
        };
        let (mut days, mut best, mut tokens, mut run) = (0u32, 0u32, 0u32, 0u32);
        for d in first.min(today)..=today {
            if self.day_secs(d) >= DAY_MIN_SECS {
                days += 1;
                run += 1;
                if run == 7 {
                    tokens = (tokens + 1).min(MAX_REST_TOKENS);
                    run = 0;
                }
            } else if d == today {
            } else if days > 0 && tokens > 0 {
                tokens -= 1;
            } else {
                days = 0;
                run = 0;
                tokens = 0;
            }
            best = best.max(days);
        }
        Streak { days, best, tokens, today_done: self.day_secs(today) >= DAY_MIN_SECS }
    }

    /// Applies an event and returns what it unlocked (level-ups and badges).
    pub fn record(&mut self, event: Event, now: u64) -> Vec<Unlock> {
        let level_before = self.level();
        let mut out = Vec::new();
        match event {
            Event::Practice { secs, day, hour } => {
                if secs == 0 {
                    return out;
                }
                *self.days.entry(day).or_default() += secs;
                self.xp_secs += secs;
                self.xp += (self.xp_secs / 60) as u64;
                self.xp_secs %= 60;
                if self.day_secs(day) >= 3600 {
                    self.unlock(Badge::Marathon, now, &mut out);
                }
                if hour < 5 {
                    self.unlock(Badge::NightShift, now, &mut out);
                }
                let streak = self.streak(day).days;
                if streak >= 7 {
                    self.unlock(Badge::WeekOne, now, &mut out);
                }
                if streak >= 30 {
                    self.unlock(Badge::MonthOne, now, &mut out);
                }
            }
            Event::Loop { tempo, secs } => {
                if secs < LOOP_MIN_SECS {
                    return out;
                }
                self.loops += 1;
                self.xp += if tempo >= 100 { 3 } else { 2 };
                if tempo <= SLOW_TEMPO {
                    self.slow_loops += 1;
                    if self.slow_loops >= 20 {
                        self.unlock(Badge::SlowHands, now, &mut out);
                    }
                }
            }
            Event::Learned { key, tempo } => {
                let best = self.learned.entry(key).or_insert(0);
                if tempo > *best {
                    *best = tempo;
                    self.xp += if tempo >= 100 { 15 } else { 10 };
                }
            }
            Event::SectionMastered { key, tempo, instrument } => {
                if self.mastered.insert(key) {
                    self.xp += 20;
                }
                self.unlock(Badge::FullSpeed, now, &mut out);
                if tempo >= 120 {
                    self.unlock(Badge::Overdrive, now, &mut out);
                }
                if self.mastered.len() >= 10 {
                    self.unlock(Badge::SectionMaster, now, &mut out);
                }
                match instrument {
                    Instrument::Bass => self.unlock(Badge::LowEnd, now, &mut out),
                    Instrument::Ukulele => self.unlock(Badge::FourStrings, now, &mut out),
                    _ => {}
                }
                self.mastered_on.insert(instrument.short_label().to_string());
                if self.mastered_on.len() >= 2 {
                    self.unlock(Badge::Multi, now, &mut out);
                }
            }
            Event::TrainerStep => self.xp += 3,
            Event::RunThrough { tempo } => {
                self.run_throughs += 1;
                self.xp += if tempo >= 100 { 25 } else { 10 };
            }
            Event::Rank(rank) => {
                if rank == Rank::S {
                    self.unlock(Badge::SRank, now, &mut out);
                }
            }
            Event::Library { songs } => {
                if songs >= 25 {
                    self.unlock(Badge::Collector, now, &mut out);
                }
            }
            Event::SessionEnd { secs } => {
                if secs >= 60 {
                    self.sessions += 1;
                    self.unlock(Badge::FirstRiff, now, &mut out);
                }
            }
        }
        let level_after = self.level();
        if level_after > level_before {
            out.insert(0, Unlock::Level(level_after));
        }
        out
    }

    fn unlock(&mut self, badge: Badge, now: u64, out: &mut Vec<Unlock>) {
        if let std::collections::btree_map::Entry::Vacant(e) = self.badges.entry(badge) {
            e.insert(now);
            out.push(Unlock::Badge(badge));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::demo_score;

    fn practice(p: &mut Progress, day: i32, mins: u32) -> Vec<Unlock> {
        p.record(Event::Practice { secs: mins * 60, day, hour: 18 }, 0)
    }

    #[test]
    fn levels_follow_a_gentle_curve() {
        assert_eq!(xp_for_level(1), 0);
        assert_eq!(level_for_xp(0), 1);
        assert_eq!(level_for_xp(xp_for_level(2)), 2);
        assert_eq!(level_for_xp(xp_for_level(2) - 1), 1);
        assert_eq!(level_for_xp(u64::MAX / 2), MAX_LEVEL);
        assert!((2..MAX_LEVEL).all(|l| xp_for_level(l + 1) - xp_for_level(l) > xp_for_level(l) - xp_for_level(l - 1)));
    }

    #[test]
    fn xp_comes_from_minutes_and_level_up_is_reported() {
        let mut p = Progress::default();
        // 90 s → 1 XP, 30 s carried over.
        p.record(Event::Practice { secs: 90, day: 1, hour: 12 }, 0);
        assert_eq!((p.xp, p.xp_secs), (1, 30));
        p.record(Event::Practice { secs: 30, day: 1, hour: 12 }, 0);
        assert_eq!((p.xp, p.xp_secs), (2, 0));
        let unlocks = practice(&mut p, 1, 50);
        assert_eq!(p.level(), 2);
        assert_eq!(unlocks.first(), Some(&Unlock::Level(2)));
    }

    #[test]
    fn short_loops_earn_nothing_and_slow_loops_unlock_slow_hands() {
        let mut p = Progress::default();
        p.record(Event::Loop { tempo: 50, secs: 2.0 }, 0);
        assert_eq!((p.xp, p.loops), (0, 0));
        for _ in 0..19 {
            p.record(Event::Loop { tempo: 60, secs: 10.0 }, 0);
        }
        assert!(!p.has(Badge::SlowHands));
        let u = p.record(Event::Loop { tempo: 55, secs: 10.0 }, 0);
        assert!(u.contains(&Unlock::Badge(Badge::SlowHands)));
        assert_eq!(p.xp, 40);
        p.record(Event::Loop { tempo: 100, secs: 10.0 }, 0);
        assert_eq!(p.xp, 43);
    }

    #[test]
    fn relearning_pays_only_when_faster() {
        let mut p = Progress::default();
        let k = || "song/0/2-5".to_string();
        p.record(Event::Learned { key: k(), tempo: 80 }, 0);
        p.record(Event::Learned { key: k(), tempo: 80 }, 0);
        p.record(Event::Learned { key: k(), tempo: 70 }, 0);
        assert_eq!(p.xp, 10);
        p.record(Event::Learned { key: k(), tempo: 100 }, 0);
        assert_eq!(p.xp, 25);
    }

    #[test]
    fn mastery_badges() {
        let mut p = Progress::default();
        let m = |p: &mut Progress, i: usize, tempo, instrument| p.record(Event::SectionMastered { key: format!("s/{i}"), tempo, instrument }, 0);
        let u = m(&mut p, 0, 100, Instrument::Guitar);
        assert_eq!(u, vec![Unlock::Badge(Badge::FullSpeed)]);
        m(&mut p, 0, 100, Instrument::Guitar);
        assert_eq!(p.xp, 20, "the same section only pays once");
        let u = m(&mut p, 1, 120, Instrument::Bass);
        assert!(u.contains(&Unlock::Badge(Badge::Overdrive)) && u.contains(&Unlock::Badge(Badge::LowEnd)) && u.contains(&Unlock::Badge(Badge::Multi)));
        for i in 2..9 {
            m(&mut p, i, 100, Instrument::Guitar);
        }
        assert!(!p.has(Badge::SectionMaster));
        m(&mut p, 9, 100, Instrument::Ukulele);
        assert!(p.has(Badge::SectionMaster) && p.has(Badge::FourStrings));
    }

    #[test]
    fn streak_with_rest_tokens() {
        let mut p = Progress::default();
        assert_eq!(p.streak(10).days, 0);
        // Days 1–7 counted: a 7-day streak and one token.
        for d in 1..=7 {
            practice(&mut p, d, 6);
        }
        assert!(p.has(Badge::WeekOne));
        let s = p.streak(7);
        assert_eq!((s.days, s.tokens, s.today_done), (7, 1, true));
        // Day 8 not practised yet: today doesn't break it.
        assert_eq!(p.streak(8).days, 7);
        // Day 8 missed, day 9 practised: the token covers day 8.
        practice(&mut p, 9, 6);
        let s = p.streak(9);
        assert_eq!((s.days, s.tokens), (8, 0));
        // Two minutes don't count as a day; then days 10 and 11 missed, no tokens: reset.
        practice(&mut p, 10, 2);
        assert_eq!(p.streak(12).days, 0);
        assert_eq!(p.streak(12).best, 8);
    }

    #[test]
    fn day_and_time_badges() {
        let mut p = Progress::default();
        let u = p.record(Event::Practice { secs: 60, day: 3, hour: 1 }, 0);
        assert!(u.contains(&Unlock::Badge(Badge::NightShift)));
        practice(&mut p, 3, 58);
        assert!(!p.has(Badge::Marathon));
        practice(&mut p, 3, 1);
        assert!(p.has(Badge::Marathon));
        p.record(Event::SessionEnd { secs: 30 }, 0);
        assert!(!p.has(Badge::FirstRiff));
        p.record(Event::SessionEnd { secs: 300 }, 0);
        assert!(p.has(Badge::FirstRiff));
        p.record(Event::Library { songs: 25 }, 0);
        p.record(Event::Rank(Rank::S), 0);
        assert!(p.has(Badge::Collector) && p.has(Badge::SRank));
    }

    #[test]
    fn section_meters_and_rank() {
        let score = demo_score();
        let track = 0;
        let playing = score.playing_bars(track);
        let n = score.master_bars.len();
        let mut part = Part::new(track);
        let secs = sections(score.practice_sections(), &score, track, &part);
        assert!(!secs.is_empty());
        assert!(secs.iter().all(|s| s.meter == Meter::None));
        assert_eq!(rank(&part, &secs), Rank::D);

        // Marked without being played (tempo 0): progress, but no rank.
        part.mark_done(0, n - 1, 0);
        part.update_progress(&playing);
        assert_eq!(part.progress_pct, 100);
        let secs = sections(score.practice_sections(), &score, track, &part);
        assert!(secs.iter().all(|s| s.meter == Meter::Started));
        assert_eq!(rank(&part, &secs), Rank::D);

        // Everything at 80 %: B (all sections learned, below 90).
        part.mark_done(0, n - 1, 80);
        let secs = sections(score.practice_sections(), &score, track, &part);
        assert!(secs.iter().all(|s| s.meter == Meter::ThreeQuarters && s.tempo == 80));
        assert_eq!(rank(&part, &secs), Rank::B);

        // Everything at 100 %: A until a run-through, then S.
        part.mark_done(0, n - 1, 100);
        let secs = sections(score.practice_sections(), &score, track, &part);
        assert_eq!(rank(&part, &secs), Rank::A);
        part.full_runs = 1;
        assert_eq!(rank(&part, &secs), Rank::S);

        // A section with one bar unlearned is only started.
        let first = secs[0].clone();
        let mut part2 = Part::new(track);
        part2.mark_done(first.start, first.start, 100);
        if first.end > first.start {
            assert_eq!(sections(score.practice_sections(), &score, track, &part2)[0].meter, Meter::Started);
        }
    }

    #[test]
    fn saves_and_loads() {
        let path = std::env::temp_dir().join(format!("riffo-progress-{}.json", std::process::id()));
        let mut p = Progress::default();
        practice(&mut p, 5, 10);
        p.record(Event::SessionEnd { secs: 600 }, 42);
        p.save(&path).unwrap();
        assert_eq!(serde_json::from_slice::<Progress>(&std::fs::read(&path).unwrap()).unwrap(), p);
        std::fs::remove_file(&path).unwrap();
    }
}
