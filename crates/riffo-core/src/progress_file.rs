//! Loading `progress.json` without ever losing it.
//!
//! XP, streaks and badges take weeks to earn, so a file that can't be read
//! must never be replaced by a blank profile on the next save:
//!
//! - Every clean load copies the file to `progress.json.bak`, so there is
//!   always a copy that is known to load (as of the last start).
//! - A damaged file is moved aside (`progress.damaged-<date>.json`) and the
//!   backup is used instead, if there is one.
//! - A file that loads only in part (a field this version can't read) keeps
//!   everything else, and a copy of the original is kept aside.
//! - A file that exists but can't be read at all (permissions, disk) is left
//!   alone, and nothing is saved over it this session.
//!
//! Each case comes back as a [`Problem`] the app shows to the user.

use crate::library::now_secs;
use crate::practice::Progress;
use serde_json::{Map, Value};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Progress as loaded, and anything the user should be told about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub progress: Progress,
    pub problem: Option<Problem>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// The file exists but couldn't be read. It's left untouched; don't save
    /// this session, or it would be overwritten.
    Unreadable(String),
    /// The file was damaged (moved to `kept`) or missing (`kept` is None);
    /// progress comes from the backup made when Riffo last started.
    Restored { kept: Option<PathBuf> },
    /// The file was damaged and there was no usable backup: progress starts
    /// fresh. The damaged file is kept at `kept`.
    Reset { kept: PathBuf },
    /// Some parts couldn't be read and start fresh; everything else loaded.
    /// The original file is copied to `kept`.
    Partial { fields: Vec<String>, kept: PathBuf },
}

impl Problem {
    /// Saving would overwrite a file that may still hold the user's progress.
    pub fn blocks_saving(&self) -> bool {
        matches!(self, Problem::Unreadable(_))
    }

    /// What to tell the user, in plain words.
    pub fn message(&self) -> String {
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match self {
            Problem::Unreadable(e) => format!(
                "Couldn't read your progress ({e}). It won't be saved this session, so nothing is overwritten. Restart Riffo to try again."
            ),
            Problem::Restored { kept: Some(k) } => format!(
                "Your progress file was damaged, so it was restored from the backup made when Riffo last started. The damaged file is kept as {}.",
                name(k)
            ),
            Problem::Restored { kept: None } => {
                "Your progress file was missing, so it was restored from the backup made when Riffo last started.".to_string()
            }
            Problem::Reset { kept } => format!(
                "Your progress file was damaged and there was no backup, so progress starts fresh. The damaged file is kept as {}.",
                name(kept)
            ),
            Problem::Partial { fields, kept } => format!(
                "Part of your progress couldn't be read ({}) and starts fresh; the rest loaded. The original file is kept as {}.",
                fields.join(", "),
                name(kept)
            ),
        }
    }
}

/// The backup next to `path`: `progress.json.bak`.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}

/// Loads progress from `path`, falling back to its backup. Never deletes or
/// overwrites the user's data; see the module docs.
pub fn open(path: &Path) -> Loaded {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // First launch, or the file vanished (sync tools do that).
            return match read_backup(path) {
                Some(progress) => Loaded { progress, problem: Some(Problem::Restored { kept: None }) },
                None => Loaded { progress: Progress::default(), problem: None },
            };
        }
        Err(e) => return Loaded { progress: Progress::default(), problem: Some(Problem::Unreadable(e.to_string())) },
    };

    match parse(&bytes) {
        Some((progress, dropped)) if dropped.is_empty() => {
            // Known good: refresh the backup. If that fails we still have the file.
            let _ = write_backup(path, &bytes);
            Loaded { progress, problem: None }
        }
        Some((progress, fields)) => {
            // Keep the original before the next save drops the unreadable parts.
            // The old backup stays as it is: it may still hold those parts.
            let kept = aside_path(path);
            if let Err(e) = std::fs::write(&kept, &bytes) {
                return Loaded { progress: Progress::default(), problem: Some(Problem::Unreadable(e.to_string())) };
            }
            Loaded { progress, problem: Some(Problem::Partial { fields, kept }) }
        }
        None => {
            let kept = aside_path(path);
            if let Err(e) = std::fs::rename(path, &kept) {
                return Loaded { progress: Progress::default(), problem: Some(Problem::Unreadable(e.to_string())) };
            }
            match read_backup(path) {
                Some(progress) => Loaded { progress, problem: Some(Problem::Restored { kept: Some(kept) }) },
                None => Loaded { progress: Progress::default(), problem: Some(Problem::Reset { kept }) },
            }
        }
    }
}

/// Parses a progress file field by field: a field that can't be read falls
/// back to its default and is named in the second value. None if the file
/// isn't a JSON object at all.
fn parse(bytes: &[u8]) -> Option<(Progress, Vec<String>)> {
    let Ok(Value::Object(file)) = serde_json::from_slice::<Value>(bytes) else {
        return None;
    };
    if let Ok(p) = serde_json::from_value::<Progress>(Value::Object(file.clone())) {
        return Some((p, Vec::new()));
    }
    let Ok(Value::Object(mut good)) = serde_json::to_value(Progress::default()) else {
        return None;
    };
    let mut dropped = Vec::new();
    for (key, value) in file {
        let mut trial: Map<String, Value> = good.clone();
        trial.insert(key.clone(), value);
        if serde_json::from_value::<Progress>(Value::Object(trial.clone())).is_ok() {
            good = trial;
        } else {
            dropped.push(key);
        }
    }
    let progress = serde_json::from_value(Value::Object(good)).ok()?;
    Some((progress, dropped))
}

fn read_backup(path: &Path) -> Option<Progress> {
    let bytes = std::fs::read(backup_path(path)).ok()?;
    parse(&bytes).map(|(p, _)| p)
}

fn write_backup(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let bak = backup_path(path);
    let mut tmp = bak.clone().into_os_string();
    tmp.push(".tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &bak)
}

/// A free name next to `path` for keeping a file aside:
/// `progress.damaged-2026-12-08.json`, then `…-2.json` and so on.
fn aside_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let (y, m, d) = civil_date((now_secs() / 86_400) as i64);
    let base = format!("{stem}.damaged-{y:04}-{m:02}-{d:02}");
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{base}.json") } else { format!("{base}-{n}.json") };
        let p = path.with_file_name(name);
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// (year, month, day) of a day count since 1970-01-01 (UTC).
fn civil_date(days: i64) -> (i64, u32, u32) {
    // Howard Hinnant's days-to-civil algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::practice::Badge;

    /// A fresh empty folder for one test.
    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("riffo-pf-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample() -> Progress {
        let mut p = Progress { xp: 1234, sessions: 7, ..Progress::default() };
        p.badges.insert(Badge::NightShift, 99);
        p.days.insert(20_000, 600);
        p
    }

    fn files(d: &Path) -> Vec<String> {
        let mut v: Vec<String> =
            std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn first_launch_is_blank_and_quiet() {
        let d = dir("first");
        let l = open(&d.join("progress.json"));
        assert_eq!(l, Loaded { progress: Progress::default(), problem: None });
        assert!(files(&d).is_empty());
    }

    #[test]
    fn clean_load_makes_a_backup() {
        let d = dir("clean");
        let path = d.join("progress.json");
        sample().save(&path).unwrap();
        let l = open(&path);
        assert_eq!(l, Loaded { progress: sample(), problem: None });
        assert_eq!(std::fs::read(&path).unwrap(), std::fs::read(backup_path(&path)).unwrap());
    }

    #[test]
    fn damaged_file_is_kept_and_backup_restored() {
        let d = dir("damaged");
        let path = d.join("progress.json");
        sample().save(&path).unwrap();
        open(&path); // makes the backup
        std::fs::write(&path, b"{\"xp\": 12").unwrap(); // cut off mid-write

        let l = open(&path);
        assert_eq!(l.progress, sample());
        let Some(Problem::Restored { kept: Some(kept) }) = &l.problem else { panic!("{:?}", l.problem) };
        assert_eq!(std::fs::read(kept).unwrap(), b"{\"xp\": 12");
        assert!(!path.exists(), "damaged file moved aside, not left to trip the next start");
        assert!(!l.problem.as_ref().unwrap().blocks_saving());
    }

    #[test]
    fn damaged_file_without_backup_starts_fresh_but_is_kept() {
        let d = dir("nobak");
        let path = d.join("progress.json");
        std::fs::write(&path, b"not json").unwrap();
        let l = open(&path);
        assert_eq!(l.progress, Progress::default());
        let Some(Problem::Reset { kept }) = &l.problem else { panic!("{:?}", l.problem) };
        assert_eq!(std::fs::read(kept).unwrap(), b"not json");
        assert!(kept.file_name().unwrap().to_string_lossy().starts_with("progress.damaged-"));

        // A second damaged file the same day gets its own name.
        std::fs::write(&path, b"[]").unwrap();
        let Some(Problem::Reset { kept: kept2 }) = open(&path).problem else { panic!() };
        assert_ne!(kept, &kept2);
        assert_eq!(std::fs::read(&kept2).unwrap(), b"[]");
    }

    #[test]
    fn missing_file_comes_back_from_backup() {
        let d = dir("missing");
        let path = d.join("progress.json");
        sample().save(&path).unwrap();
        open(&path);
        std::fs::remove_file(&path).unwrap();
        let l = open(&path);
        assert_eq!(l, Loaded { progress: sample(), problem: Some(Problem::Restored { kept: None }) });
    }

    #[test]
    fn unknown_badges_are_skipped_silently() {
        let d = dir("badges");
        let path = d.join("progress.json");
        std::fs::write(&path, br#"{"xp": 50, "badges": {"NIGHT_SHIFT": 3, "OLD_BADGE": 4}}"#).unwrap();
        let l = open(&path);
        assert_eq!(l.problem, None);
        assert_eq!(l.progress.xp, 50);
        assert_eq!(l.progress.badges.into_iter().collect::<Vec<_>>(), vec![(Badge::NightShift, 3)]);
    }

    #[test]
    fn unreadable_field_loses_only_that_field() {
        let d = dir("partial");
        let path = d.join("progress.json");
        let text = br#"{"xp": 900, "sessions": "lots", "loops": 4, "future_field": true}"#;
        std::fs::write(&path, text).unwrap();
        let l = open(&path);
        assert_eq!(l.progress.xp, 900);
        assert_eq!(l.progress.loops, 4);
        assert_eq!(l.progress.sessions, 0);
        let Some(Problem::Partial { fields, kept }) = &l.problem else { panic!("{:?}", l.problem) };
        assert_eq!(fields, &vec!["sessions".to_string()]);
        assert_eq!(std::fs::read(kept).unwrap(), text);
        assert!(!backup_path(&path).exists(), "a partial file never replaces the backup");
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_is_left_alone_and_blocks_saving() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("perm");
        let path = d.join("progress.json");
        sample().save(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&path).is_ok() {
            return; // running as root: permissions don't apply
        }
        let l = open(&path);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(l.problem.as_ref().is_some_and(Problem::blocks_saving), "{:?}", l.problem);
        assert_eq!(serde_json::from_slice::<Progress>(&std::fs::read(&path).unwrap()).unwrap(), sample());
    }

    #[test]
    fn dates() {
        assert_eq!(civil_date(0), (1970, 1, 1));
        assert_eq!(civil_date(11_016), (2000, 2, 29));
        assert_eq!(civil_date(20_795), (2026, 12, 8));
    }
}
