//! Renders the demo song to a WAV file: `cargo run --example render_wav -- out.wav [sound.sf2]`
use riffo_audio::engine::{Command, Engine, Shared};
use std::io::Write;
use std::sync::{mpsc::channel, Arc};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = &args[1];
    let sf = match args.get(2) {
        Some(p) => riffo_audio::sound_font_from_file(std::path::Path::new(p)).unwrap(),
        None => riffo_audio::sound_font().unwrap(),
    };
    let rate = 44100u32;
    let (tx, rx) = channel();
    let shared = Arc::new(Shared::default());
    let mut engine = Engine::new(&sf, rate, rx, shared).unwrap();
    tx.send(Command::Load(Arc::new(riffo_core::demo::demo_score()))).unwrap();
    tx.send(Command::Play).unwrap();
    let mut samples: Vec<f32> = Vec::new();
    let mut buf = vec![0.0f32; 1024 * 2];
    for _ in 0..(16 * rate as usize / 1024) {
        engine.render_interleaved(&mut buf, 2);
        samples.extend_from_slice(&buf);
    }
    let peak = samples.iter().fold(0.0f32, |p, s| p.max(s.abs()));
    let gain = if peak > 0.0 { 0.89 / peak } else { 1.0 };
    let data: Vec<u8> = samples.iter().flat_map(|s| (((s * gain).clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut f = std::fs::File::create(out).unwrap();
    let mut header = Vec::new();
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    header.extend_from_slice(b"WAVEfmt ");
    header.extend_from_slice(&16u32.to_le_bytes());
    header.extend_from_slice(&1u16.to_le_bytes());
    header.extend_from_slice(&2u16.to_le_bytes());
    header.extend_from_slice(&rate.to_le_bytes());
    header.extend_from_slice(&(rate * 4).to_le_bytes());
    header.extend_from_slice(&4u16.to_le_bytes());
    header.extend_from_slice(&16u16.to_le_bytes());
    header.extend_from_slice(b"data");
    header.extend_from_slice(&(data.len() as u32).to_le_bytes());
    f.write_all(&header).unwrap();
    f.write_all(&data).unwrap();
    println!("wrote {out}: peak {peak:.3}");
}
