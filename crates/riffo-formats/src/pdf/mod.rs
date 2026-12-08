//! Tabs saved as PDF.
//!
//! Two kinds are read:
//! - engraved tabs (Guitar Pro, MuseScore… exports): fret numbers on drawn
//!   staff lines, rhythm from the standard notation above (see `engraved`);
//! - printed text tabs (`e|---0---|`): the text is rebuilt with its columns
//!   and read like a text tab from a link.
//!
//! Scanned PDFs are pictures with no text in them and can't be read.

pub mod engraved;
pub mod page;
pub mod text;
pub mod words;

use crate::text_tab::{self, InstrumentHint};
use crate::FormatError;
use riffo_core::score::Score;

pub fn read(bytes: &[u8]) -> Result<Score, FormatError> {
    let pages = page::read_pages(bytes).map_err(|_| FormatError::Invalid("unreadable PDF"))?;
    if pages.iter().all(|p| p.glyphs.is_empty()) {
        return Err(FormatError::Invalid("this PDF has no text in it, maybe it's a scan"));
    }
    if let Some(score) = engraved::read(&pages) {
        return Ok(score);
    }
    let content: String = pages.iter().map(text::monospace).collect::<Vec<_>>().join("\n");
    let low = content.to_lowercase();
    let hint = if low.contains("bass") {
        InstrumentHint::Bass
    } else if low.contains("ukulele") || low.contains("uke") {
        InstrumentHint::Ukulele
    } else {
        InstrumentHint::Guitar
    };
    let tuning = content.lines().find(|l| l.to_lowercase().contains("tuning")).and_then(|l| l.split_once(':')).map(|(_, t)| t.trim().to_string());
    let mut score = text_tab::parse(&content, hint, tuning.as_deref()).ok_or(FormatError::NotThisFormat)?;
    if let Some(first) = pages.first() {
        let lines = text::lines(first);
        if let Some(l) = lines.iter().filter(|l| l.text.chars().any(char::is_alphabetic) && !l.text.contains('|')).max_by(|a, b| a.size.total_cmp(&b.size)) {
            match l.text.split_once(" - ") {
                Some((t, a)) => {
                    score.title = t.trim().to_string();
                    score.artist = a.trim().to_string();
                }
                None => score.title = l.text.trim().to_string(),
            }
        }
    }
    Ok(score)
}
