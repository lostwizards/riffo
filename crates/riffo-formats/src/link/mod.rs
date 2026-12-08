//! "Paste your link": turns a song page link into a `Score`.
//!
//! Which site a link belongs to is decided here from its host. The site is
//! never named in the UI: errors are worded generically.

mod source_a;
mod source_b;

use riffo_core::score::Score;
use std::time::Duration as StdDuration;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LinkKind {
    /// Source A: full notation with a player; carries the song id from the link.
    SourceA { song_id: u64 },
    /// Source B: Guitar Pro downloads and plain-text tabs.
    SourceB,
}

/// What a link import produced.
#[derive(Debug)]
pub enum LinkImport {
    /// A complete song, ready to save.
    Song(Score),
    /// The page offers a Guitar Pro file that only a signed-in browser can
    /// download. Open `page_url` in the user's browser and pick up the file
    /// (with one of `extensions`) from the Downloads folder.
    BrowserDownload { page_url: String, title: String, extensions: Vec<String> },
}

#[derive(Debug)]
pub enum LinkError {
    NotALink,
    Unsupported,
    NoPlayableTab,
    Blocked,
    Network(String),
    Unreadable(String),
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinkError::NotALink => write!(f, "That doesn't look like a link to a song page."),
            LinkError::Unsupported => write!(f, "riff.o can't import songs from this page."),
            LinkError::NoPlayableTab => write!(f, "This page has no playable tab."),
            LinkError::Blocked => write!(f, "The page didn't let Riffo read it right now. Try again in a minute."),
            LinkError::Network(e) => write!(f, "Couldn't reach the page. Check your connection. ({e})"),
            LinkError::Unreadable(e) => write!(f, "We couldn't read this link. ({e})"),
        }
    }
}
impl std::error::Error for LinkError {}

/// Progress steps shown while importing.
#[derive(Debug, Clone)]
pub enum ImportStep {
    Reading,
    Tracks { done: usize, total: usize },
    Building,
}

/// The sites (and their file servers) link import may talk to. Anything else,
/// including a redirect elsewhere, is refused.
fn allowed_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let under = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    under("songsterr.com") || under("ultimate-guitar.com") || source_a::CDN_HOSTS.iter().any(|h| h.strip_prefix("https://") == Some(host.as_str()))
}

/// Parses a pasted link the way the network library will (so tricks like
/// `evil.com\.site.com` or `user@host` can't pass the host check), forcing HTTPS.
pub(crate) fn parse_link(url: &str) -> Result<reqwest::Url, LinkError> {
    let mut u = reqwest::Url::parse(url.trim()).map_err(|_| LinkError::NotALink)?;
    match u.scheme() {
        "https" => {}
        "http" => u.set_scheme("https").map_err(|_| LinkError::NotALink)?,
        _ => return Err(LinkError::NotALink),
    }
    if !u.username().is_empty() || u.password().is_some() || u.port().is_some() {
        return Err(LinkError::Unsupported);
    }
    Ok(u)
}

pub(crate) fn detect(url: &str) -> Result<LinkKind, LinkError> {
    let u = parse_link(url)?;
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let host_is = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));

    if host_is("songsterr.com") {
        // Song links end in "-s<id>", e.g. /a/wsa/artist-song-tab-s19
        let last = u.path().trim_end_matches('/');
        let id = last.rsplit("-s").next().and_then(|s| s.split(['/', 't']).next()).and_then(|s| s.parse().ok());
        return match id {
            Some(song_id) => Ok(LinkKind::SourceA { song_id }),
            None => Err(LinkError::Unsupported),
        };
    }
    if host_is("ultimate-guitar.com") {
        return Ok(LinkKind::SourceB);
    }
    Err(LinkError::Unsupported)
}

/// Largest page or file link import will read (after decompression).
const MAX_RESPONSE_BYTES: u64 = 25 * 1024 * 1024;

pub(crate) fn client() -> Result<reqwest::blocking::Client, LinkError> {
    // Follow at most a few redirects, and only to the allowed hosts over HTTPS.
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        let ok = attempt.previous().len() < 5 && attempt.url().scheme() == "https" && attempt.url().host_str().is_some_and(allowed_host);
        if ok {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    reqwest::blocking::Client::builder()
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15")
        .timeout(StdDuration::from_secs(20))
        .https_only(true)
        .redirect(policy)
        .build()
        .map_err(|e| LinkError::Network(e.to_string()))
}

pub(crate) fn get_text(client: &reqwest::blocking::Client, url: &str) -> Result<String, LinkError> {
    let parsed = reqwest::Url::parse(url).map_err(|_| LinkError::NotALink)?;
    if parsed.scheme() != "https" || !parsed.host_str().is_some_and(allowed_host) {
        return Err(LinkError::Unsupported);
    }
    let resp = client.get(parsed).send().map_err(|e| LinkError::Network(e.to_string()))?;
    match resp.status().as_u16() {
        200..=299 => {
            // Read at most MAX_RESPONSE_BYTES, so a huge (or zip-bomb) reply can't fill memory.
            use std::io::Read;
            let mut body = Vec::new();
            resp.take(MAX_RESPONSE_BYTES + 1).read_to_end(&mut body).map_err(|e| LinkError::Network(e.to_string()))?;
            if body.len() as u64 > MAX_RESPONSE_BYTES {
                return Err(LinkError::Unreadable("the page is too large".into()));
            }
            Ok(String::from_utf8_lossy(&body).into_owned())
        }
        300..=399 => Err(LinkError::Unsupported), // a redirect we refused to follow
        403 | 429 => Err(LinkError::Blocked),
        404 | 410 => Err(LinkError::NoPlayableTab),
        code => Err(LinkError::Unreadable(format!("HTTP {code}"))),
    }
}

/// Imports the song behind a link. Blocking: run it on a background thread.
pub fn import_link(url: &str, progress: &dyn Fn(ImportStep)) -> Result<LinkImport, LinkError> {
    progress(ImportStep::Reading);
    match detect(url)? {
        LinkKind::SourceA { song_id } => source_a::import(song_id, progress).map(LinkImport::Song),
        LinkKind::SourceB => source_b::import(parse_link(url)?.as_str(), progress),
    }
}

/// True if the link is one Riffo knows how to import (no network access).
pub fn is_supported_link(url: &str) -> bool {
    detect(url).is_ok()
}

/// Turns a parsed score into a tidy one (shared by both sources).
pub(crate) fn finish(mut score: Score) -> Score {
    score.normalize();
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_links() {
        let a = "https://www.songsterr.com/a/wsa/some-band-some-song-tab-s19".to_string();
        assert_eq!(detect(&a).unwrap(), LinkKind::SourceA { song_id: 19 });
        let a2 = "https://songsterr.com/a/wsa/some-band-some-song-tab-s123456t2".to_string();
        assert_eq!(detect(&a2).unwrap(), LinkKind::SourceA { song_id: 123456 });
        let b = "https://tabs.ultimate-guitar.com/tab/some-band/some-song-tabs-8595".to_string();
        assert_eq!(detect(&b).unwrap(), LinkKind::SourceB);
        assert!(matches!(detect("https://example.com/song"), Err(LinkError::Unsupported)));
        assert!(matches!(detect("hello"), Err(LinkError::NotALink)));
    }

    #[test]
    fn tricky_links_dont_pass_as_supported() {
        for bad in [
            "https://evil.example\\.ultimate-guitar.com/tab/x",
            "https://ultimate-guitar.com@evil.example/tab/x",
            "https://user@tabs.ultimate-guitar.com/tab/x",
            "https://tabs.ultimate-guitar.com:8443/tab/x",
            "https://ultimate-guitar.com.evil.example/tab/x",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(detect(bad).is_err(), "{bad}");
        }
        assert_eq!(parse_link("http://tabs.ultimate-guitar.com/tab/x").unwrap().scheme(), "https");
        assert!(allowed_host("tabs.ultimate-guitar.com"));
        assert!(!allowed_host("ultimate-guitar.com.evil.example"));
    }
}
