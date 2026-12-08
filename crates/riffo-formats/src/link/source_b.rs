//! Source B. Each tab page embeds its data as JSON in the
//! `data-content` attribute of the `.js-store` element.
//! - type "Pro": a Guitar Pro file that only a signed-in browser can download.
//! - text types ("Tabs", "Bass Tabs", "Ukulele Chords", "Chords"): the tab is
//!   plain text in `tab_view.wiki_tab.content`.
//! - anything else (official, Power Tab, drums, video): not importable.

use super::{client, finish, get_text, ImportStep, LinkError, LinkImport};
use crate::text_tab::{self, InstrumentHint};
use serde_json::Value;

pub(super) fn import(url: &str, progress: &dyn Fn(ImportStep)) -> Result<LinkImport, LinkError> {
    let http = client()?;
    let html = get_text(&http, url)?;
    let store = read_store(&html)?;
    progress(ImportStep::Building);
    from_store(url, &store)
}

pub(super) fn read_store(html: &str) -> Result<Value, LinkError> {
    let marker = "class=\"js-store\"";
    let at = html.find(marker).ok_or(LinkError::Unsupported)?;
    let rest = &html[at..];
    let start = rest.find("data-content=\"").ok_or(LinkError::Unsupported)? + "data-content=\"".len();
    let end = rest[start..].find('"').ok_or(LinkError::Unsupported)?;
    let raw = &rest[start..start + end];
    let json = html_escape::decode_html_entities(raw);
    serde_json::from_str(&json).map_err(|e| LinkError::Unreadable(e.to_string()))
}

pub(super) fn from_store(url: &str, store: &Value) -> Result<LinkImport, LinkError> {
    let data = &store["store"]["page"]["data"];
    let tab = &data["tab"];
    let kind = tab["type"].as_str().unwrap_or("");
    let song = tab["song_name"].as_str().unwrap_or("").trim().to_string();
    let artist = tab["artist_name"].as_str().unwrap_or("").trim().to_string();
    let view = &data["tab_view"];

    match kind {
        "Pro" => {
            let ext = view["meta"]["fileExtension"].as_str().map(|e| e.trim_start_matches('.').to_ascii_lowercase());
            let extensions = match ext {
                Some(e) if !e.is_empty() => vec![e],
                _ => ["gp3", "gp4", "gp5", "gpx", "gp"].iter().map(|s| s.to_string()).collect(),
            };
            let title = if artist.is_empty() { song } else { format!("{artist} – {song}") };
            Ok(LinkImport::BrowserDownload { page_url: url.to_string(), title, extensions })
        }
        "Tabs" | "Bass Tabs" | "Ukulele Chords" | "Ukulele" | "Chords" => {
            let content = view["wiki_tab"]["content"].as_str().ok_or(LinkError::NoPlayableTab)?;
            let hint = if kind.contains("Bass") {
                InstrumentHint::Bass
            } else if kind.contains("Ukulele") {
                InstrumentHint::Ukulele
            } else {
                InstrumentHint::Guitar
            };
            let tuning = view["meta"]["tuning"]["value"].as_str().map(str::to_string);
            let mut score = text_tab::parse(content, hint, tuning.as_deref()).ok_or(LinkError::NoPlayableTab)?;
            score.title = song;
            score.artist = artist;
            Ok(LinkImport::Song(finish(score)))
        }
        _ => Err(LinkError::Unsupported),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(store: &Value) -> String {
        let json = serde_json::to_string(store).unwrap().replace('&', "&amp;").replace('"', "&quot;");
        format!("<html><div class=\"js-store\" data-content=\"{json}\"></div></html>")
    }

    #[test]
    fn reads_text_tab_page() {
        let store = serde_json::json!({"store": {"page": {"data": {
            "tab": {"type": "Tabs", "song_name": "Song", "artist_name": "Band"},
            "tab_view": {"meta": [], "wiki_tab": {"content":
                "intro\n[tab]e|-----|\nB|-----|\nG|-----|\nD|-----|\nA|--7--|\nE|--5--|[/tab]"}}
        }}}});
        let parsed = read_store(&page(&store)).unwrap();
        let LinkImport::Song(score) = from_store("https://x", &parsed).unwrap() else { panic!() };
        assert_eq!(score.title, "Song");
        assert_eq!(score.tracks[0].tuning.len(), 6);
        assert!(score.approximate_rhythm);
    }

    #[test]
    fn guitar_pro_page_asks_for_browser_download() {
        let store = serde_json::json!({"store": {"page": {"data": {
            "tab": {"type": "Pro", "song_name": "Song", "artist_name": "Band"},
            "tab_view": {"meta": {"fileExtension": ".gp5"}}
        }}}});
        match from_store("https://x/y", &store).unwrap() {
            LinkImport::BrowserDownload { extensions, title, .. } => {
                assert_eq!(extensions, vec!["gp5"]);
                assert_eq!(title, "Band – Song");
            }
            _ => panic!(),
        }
    }

    #[test]
    fn other_types_are_unsupported() {
        let store = serde_json::json!({"store": {"page": {"data": {"tab": {"type": "Power"}}}}});
        assert!(matches!(from_store("https://x", &store), Err(LinkError::Unsupported)));
    }
}
