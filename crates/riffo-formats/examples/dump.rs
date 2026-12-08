//! Prints one bar of one track: `cargo run --example dump -- <file> <track> <bar>`
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let score = riffo_formats::read_file(std::path::Path::new(&a[1])).unwrap();
    let (t, b): (usize, usize) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    for (v, voice) in score.tracks[t].bars[b].voices.iter().enumerate() {
        for beat in &voice.beats {
            println!("v{v} {:?} grace={} notes={:?}", beat.duration, beat.grace, beat.notes.iter().map(|n| (n.string, n.fret)).collect::<Vec<_>>());
        }
    }
}
