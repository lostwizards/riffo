//! Riffo importers. Everything ends up as a `riffo_core::Score`.

pub mod gp345;
pub mod gp_export;
pub mod gpif;
pub mod gpx;
pub mod link;
pub mod musicxml;
pub mod pdf;
pub mod text_tab;

use riffo_core::score::Score;
use std::io::Read;
use std::path::Path;

#[derive(Debug)]
pub enum FormatError {
    /// The bytes are not this format at all.
    NotThisFormat,
    Truncated,
    Invalid(&'static str),
    Io(std::io::Error),
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FormatError::NotThisFormat => write!(f, "This file isn't a tab riff.o can read."),
            FormatError::Truncated => write!(f, "This file is incomplete or damaged."),
            FormatError::Invalid(what) => write!(f, "This file is damaged ({what})."),
            FormatError::Io(e) => write!(f, "The file couldn't be read: {e}"),
        }
    }
}
impl std::error::Error for FormatError {}

/// Reads a tab file, whatever its Guitar Pro version.
pub fn read_file(path: &Path) -> Result<Score, FormatError> {
    let bytes = riffo_core::score_file::read(path).map_err(|e| match e {
        riffo_core::score_file::ScoreFileError::Io(io) => FormatError::Io(io),
        _ => FormatError::NotThisFormat,
    })?;
    let mut score = read_bytes(&bytes)?;
    if score.title.trim().is_empty() {
        score.title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
    }
    Ok(score)
}

/// Detects the format from the content (not the file name).
pub fn read_bytes(bytes: &[u8]) -> Result<Score, FormatError> {
    if bytes.len() > 1 && bytes[1..].starts_with(b"FICHIER GUITAR PRO") {
        return gp345::read(bytes);
    }
    if bytes.starts_with(b"BCFZ") || bytes.starts_with(b"BCFS") {
        return gpif::read(&gpx::extract_gpif(bytes)?);
    }
    if bytes.starts_with(b"%PDF") {
        return pdf::read(bytes);
    }
    if bytes.starts_with(b"PK") {
        // A Guitar Pro 7/8 file, or a compressed MusicXML (.mxl).
        return match gpif_from_zip(bytes) {
            Ok(xml) => gpif::read(&xml),
            Err(e) => match musicxml::from_mxl(bytes) {
                Ok(xml) => musicxml::read(&xml),
                Err(_) => Err(e),
            },
        };
    }
    if musicxml::looks_like(bytes) {
        let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes));
        return musicxml::read(&text);
    }
    Err(FormatError::NotThisFormat)
}

fn gpif_from_zip(bytes: &[u8]) -> Result<String, FormatError> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| FormatError::NotThisFormat)?;
    let mut entry = zip.by_name("Content/score.gpif").map_err(|_| FormatError::Invalid("no score in archive"))?;
    if entry.size() > 64 * 1024 * 1024 {
        return Err(FormatError::Invalid("score too large"));
    }
    let mut xml = String::new();
    entry.read_to_string(&mut xml).map_err(FormatError::Io)?;
    Ok(xml)
}

/// Guitar Pro names of directions: a sign a jump leads to, or a jump.
pub(crate) fn direction_named(name: &str) -> Option<Result<riffo_core::score::Target, riffo_core::score::Jump>> {
    use riffo_core::score::{Jump, JumpFrom as F, JumpUntil as U, Target};
    let back = |from, until| Some(Err(Jump::Back { from, until }));
    match name {
        "Coda" => Some(Ok(Target::Coda)),
        "DoubleCoda" => Some(Ok(Target::DoubleCoda)),
        "Segno" => Some(Ok(Target::Segno)),
        "SegnoSegno" => Some(Ok(Target::SegnoSegno)),
        "Fine" => Some(Ok(Target::Fine)),
        "DaCapo" => back(F::Start, U::End),
        "DaCapoAlCoda" => back(F::Start, U::Coda),
        "DaCapoAlDoubleCoda" => back(F::Start, U::DoubleCoda),
        "DaCapoAlFine" => back(F::Start, U::Fine),
        "DaSegno" => back(F::Segno, U::End),
        "DaSegnoAlCoda" => back(F::Segno, U::Coda),
        "DaSegnoAlDoubleCoda" => back(F::Segno, U::DoubleCoda),
        "DaSegnoAlFine" => back(F::Segno, U::Fine),
        "DaSegnoSegno" => back(F::SegnoSegno, U::End),
        "DaSegnoSegnoAlCoda" => back(F::SegnoSegno, U::Coda),
        "DaSegnoSegnoAlDoubleCoda" => back(F::SegnoSegno, U::DoubleCoda),
        "DaSegnoSegnoAlFine" => back(F::SegnoSegno, U::Fine),
        "DaCoda" => Some(Err(Jump::ToCoda)),
        "DaDoubleCoda" => Some(Err(Jump::ToDoubleCoda)),
        _ => None,
    }
}

/// Puts a direction on a master bar.
pub(crate) fn add_direction(mb: &mut riffo_core::score::MasterBar, name: &str) {
    match direction_named(name) {
        Some(Ok(t)) if !mb.targets.contains(&t) => mb.targets.push(t),
        Some(Err(j)) => mb.jump = Some(j),
        _ => {}
    }
}

/// Guitar Pro stores a loudness on every note (forte unless changed). Keeps only
/// the changes, so unmarked songs stay at the normal level.
pub(crate) fn compact_dynamics(score: &mut riffo_core::score::Score) {
    use riffo_core::score::Dynamic;
    for track in &mut score.tracks {
        let voices = track.bars.iter().map(|b| b.voices.len()).max().unwrap_or(0);
        for v in 0..voices {
            let mut now = Dynamic::F;
            for bar in &mut track.bars {
                let Some(voice) = bar.voices.get_mut(v) else { continue };
                for beat in &mut voice.beats {
                    match beat.dynamic {
                        Some(d) if d == now => beat.dynamic = None,
                        Some(d) => now = d,
                        None => {}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use riffo_core::score::*;

    #[test]
    fn guitar_pro_direction_names() {
        let mut mb = MasterBar::default();
        add_direction(&mut mb, "Segno");
        add_direction(&mut mb, "DaCapoAlFine");
        assert_eq!(mb.targets, vec![Target::Segno]);
        assert_eq!(mb.jump, Some(Jump::Back { from: JumpFrom::Start, until: JumpUntil::Fine }));
        add_direction(&mut mb, "DaCoda");
        assert_eq!(mb.jump, Some(Jump::ToCoda));
    }
}
