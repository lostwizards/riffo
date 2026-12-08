//! Reading score files the user imports from disk.

use std::fmt;
use std::path::Path;

pub const SUPPORTED_EXTENSIONS: &[&str] = &["gp3", "gp4", "gp5", "gpx", "gp", "musicxml", "xml", "mxl", "pdf"];
pub const MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;

#[derive(Debug)]
pub enum ScoreFileError {
    UnsupportedType(String),
    TooLarge(u64),
    Io(std::io::Error),
}

impl fmt::Display for ScoreFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScoreFileError::UnsupportedType(ext) => write!(f, "This file type ({ext}) isn't supported."),
            ScoreFileError::TooLarge(_) => write!(f, "This file is too large to be a tab."),
            ScoreFileError::Io(e) => write!(f, "The file couldn't be read: {e}"),
        }
    }
}

impl std::error::Error for ScoreFileError {}

pub fn is_supported(path: &Path) -> bool {
    extension(path).is_some_and(|ext| SUPPORTED_EXTENSIONS.contains(&ext.as_str()))
}

fn extension(path: &Path) -> Option<String> {
    path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase())
}

/// Reads a score file after checking its type and size.
pub fn read(path: impl AsRef<Path>) -> Result<Vec<u8>, ScoreFileError> {
    let path = path.as_ref();
    if !is_supported(path) {
        return Err(ScoreFileError::UnsupportedType(extension(path).unwrap_or_else(|| "none".into())));
    }
    let size = std::fs::metadata(path).map_err(ScoreFileError::Io)?.len();
    if size > MAX_FILE_BYTES {
        return Err(ScoreFileError::TooLarge(size));
    }
    std::fs::read(path).map_err(ScoreFileError::Io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_guitar_pro_musicxml_and_pdf_case_insensitively() {
        for name in ["a.gp", "a.GP5", "a.gpx", "a.gp3", "a.musicxml", "a.mxl", "a.pdf", "a.PDF"] {
            assert!(is_supported(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn rejects_other_files() {
        for name in ["a.txt", "a", "a.gp6", "a.docx"] {
            assert!(!is_supported(Path::new(name)), "{name}");
        }
        assert!(matches!(read("song.txt"), Err(ScoreFileError::UnsupportedType(_))));
    }

    #[test]
    fn reads_a_real_file() {
        let dir = std::env::temp_dir().join(format!("riffo-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("song.gp");
        std::fs::write(&file, b"PK\x03\x04demo").unwrap();
        assert_eq!(read(&file).unwrap(), b"PK\x03\x04demo");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
