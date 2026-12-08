//! Live check of link import: `cargo run --example import_link -- <url>`
use riffo_formats::link::{import_link, ImportStep, LinkImport};

fn main() {
    let url = std::env::args().nth(1).expect("url");
    let progress = |s: ImportStep| eprintln!("  .. {s:?}");
    match import_link(&url, &progress) {
        Ok(LinkImport::Song(score)) => {
            println!("SONG {} – {} | {} bpm | {} bars | approx={}", score.artist, score.title, score.tempo, score.master_bars.len(), score.approximate_rhythm);
            println!("  sections: {:?}", score.sections().iter().map(|s| &s.0).collect::<Vec<_>>());
            for t in &score.tracks {
                let notes: usize = t.bars.iter().flat_map(|b| &b.voices).flat_map(|v| &v.beats).map(|b| b.notes.len()).sum();
                println!("  track {:<40} tuning={:?} program={} drums={} notes={}", t.name, t.tuning, t.program, t.percussion, notes);
            }
            let order = score.play_order();
            println!("  play order: {} bars", order.len());
        }
        Ok(LinkImport::BrowserDownload { title, extensions, .. }) => println!("BROWSER DOWNLOAD {title} {extensions:?}"),
        Err(e) => println!("ERROR {e}"),
    }
}
