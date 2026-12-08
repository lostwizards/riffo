//! App settings kept next to the library in `settings.json`. Anything that
//! can't be read falls back to its default, so a bad file never blocks startup.

use crate::instrument::Instrument;
use crate::library::{read_json, write_json, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Tuner input device id (None = the system's default input).
    pub tuner_input: Option<String>,
    /// Input channel on that device, 0-based.
    pub tuner_channel: usize,
    /// Tuning id: a preset's, "song" for the open song's, None = chromatic.
    pub tuner_tuning: Option<String>,
    /// What the user plays, asked on first launch. Picks the part to learn
    /// in new songs. None = not asked yet.
    pub plays: Option<Instrument>,
    /// How the home screen orders songs.
    pub home_sort: HomeSort,
    /// The first-launch tour was finished or skipped.
    pub tour_done: bool,
}

/// Orders for the song list on the home screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HomeSort {
    /// Last opened first.
    #[default]
    Recent,
    /// Newest import first.
    Added,
    Title,
    Artist,
    /// Least learned first: what needs work.
    Progress,
}

impl HomeSort {
    pub const ALL: [HomeSort; 5] = [HomeSort::Recent, HomeSort::Added, HomeSort::Title, HomeSort::Artist, HomeSort::Progress];

    pub fn label(self) -> &'static str {
        match self {
            HomeSort::Recent => "Recently played",
            HomeSort::Added => "Recently added",
            HomeSort::Title => "Title A–Z",
            HomeSort::Artist => "Artist A–Z",
            HomeSort::Progress => "Least learned",
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Settings {
        read_json(path).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_json(path, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let path = std::env::temp_dir().join(format!("riffo-settings-{}.json", std::process::id()));
        assert_eq!(Settings::load(&path), Settings::default());
        let s = Settings {
            tuner_input: Some("coreaudio:abc".into()),
            tuner_channel: 1,
            tuner_tuning: Some("guitar-drop-d".into()),
            plays: Some(Instrument::Bass),
            home_sort: HomeSort::Artist,
            tour_done: true,
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        // Unknown and missing fields are fine.
        std::fs::write(&path, br#"{"tuner_channel": 2, "something_new": 1}"#).unwrap();
        assert_eq!(Settings::load(&path), Settings { tuner_channel: 2, ..Default::default() });
        std::fs::remove_file(&path).unwrap();
    }
}
