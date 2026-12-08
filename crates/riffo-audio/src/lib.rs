//! Riffo playback. `Player` is the handle the UI holds; the work happens in an
//! `Engine` that lives inside the audio callback.

pub mod engine;
pub mod input;
pub mod pitch;
pub mod sequence;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use engine::{Command, Engine, Shared};
use riffo_core::library::TrackMix;
use riffo_core::score::Score;
use rustysynth::SoundFont;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;

/// General MIDI SoundFont, embedded so playback works offline:
/// GeneralUser GS v2.0.3 by S. Christian Collins (see assets/soundfont/LICENSE-GeneralUser-GS.txt).
static SOUND_FONT: &[u8] = include_bytes!("../../../assets/soundfont/GeneralUser-GS.sf2");

pub fn sound_font() -> Result<Arc<SoundFont>, String> {
    let mut reader = std::io::Cursor::new(SOUND_FONT);
    SoundFont::new(&mut reader).map(Arc::new).map_err(|e| format!("{e:?}"))
}

/// Loads a SoundFont (.sf2) from disk.
pub fn sound_font_from_file(path: &std::path::Path) -> Result<Arc<SoundFont>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut reader = std::io::BufReader::new(file);
    SoundFont::new(&mut reader).map(Arc::new).map_err(|_| "This isn't a SoundFont (.sf2) file riff.o can use.".to_string())
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlayState {
    pub playing: bool,
    pub counting_in: bool,
    pub count_in_beat: u32,
    pub bar: usize,
    pub tick_in_bar: u32,
    pub loops: u32,
    pub finished: u32,
}

pub struct Player {
    tx: Sender<Command>,
    shared: Arc<Shared>,
    _stream: Option<cpal::Stream>,
    /// Why there's no sound, if the audio device couldn't be opened.
    pub error: Option<String>,
    /// Counts jumps (seeks), so the UI can tell an uninterrupted run-through.
    seeks: std::sync::atomic::AtomicU32,
}

impl Player {
    /// Opens the default audio output. If that fails the player still works
    /// silently (position, loops) and `error` says why.
    pub fn new() -> Player {
        Player::with_sound_font(None)
    }

    /// Opens the audio output with a custom sound set (or the built-in one).
    pub fn with_sound_font(custom: Option<Arc<SoundFont>>) -> Player {
        let (tx, rx) = channel();
        let shared = Arc::new(Shared::default());
        match open_stream(rx, shared.clone(), custom) {
            Ok(stream) => Player { tx, shared, _stream: Some(stream), error: None, seeks: Default::default() },
            Err(e) => Player { tx, shared, _stream: None, error: Some(e), seeks: Default::default() },
        }
    }

    fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }

    pub fn load(&self, score: Arc<Score>) {
        self.send(Command::Load(score));
    }
    pub fn play(&self) {
        self.send(Command::Play);
    }
    pub fn pause(&self) {
        self.send(Command::Pause);
    }
    pub fn stop(&self) {
        self.send(Command::Stop);
    }
    /// How many times playback was moved by hand since the player was made.
    pub fn seeks(&self) -> u32 {
        self.seeks.load(Ordering::Relaxed)
    }

    pub fn seek_bar(&self, bar: usize) {
        self.seeks.fetch_add(1, Ordering::Relaxed);
        self.send(Command::SeekBar(bar));
    }
    pub fn set_tempo_pct(&self, pct: u16) {
        self.send(Command::Tempo(pct));
    }
    pub fn set_metronome(&self, on: bool) {
        self.send(Command::Metronome(on));
    }
    pub fn set_count_in(&self, on: bool) {
        self.send(Command::CountIn(on));
    }
    pub fn set_loop(&self, range: Option<(usize, usize)>, looping: bool) {
        self.send(Command::Loop { range, looping });
    }
    pub fn set_mix(&self, mix: Vec<TrackMix>) {
        self.send(Command::Mix(mix));
    }
    pub fn set_volume(&self, v: f32) {
        self.send(Command::Volume(v));
    }
    pub fn set_sound_font(&self, sf: Arc<SoundFont>) {
        self.send(Command::SoundFont(sf));
    }
    /// Plays a reference note for the tuner (MIDI key, General MIDI program),
    /// whether or not the song is playing.
    pub fn play_reference(&self, key: u8, program: u8) {
        self.send(Command::Reference { key, program });
    }
    pub fn stop_reference(&self) {
        self.send(Command::ReferenceOff);
    }
    /// How many notes each track has started so far (for activity lights).
    pub fn hits(&self, track: usize) -> u32 {
        self.shared.hits.get(track).map(|h| h.load(Ordering::Relaxed)).unwrap_or(0)
    }

    pub fn state(&self) -> PlayState {
        let s = &self.shared;
        PlayState {
            playing: s.playing.load(Ordering::Relaxed),
            counting_in: s.counting_in.load(Ordering::Relaxed),
            count_in_beat: s.count_in_beat.load(Ordering::Relaxed),
            bar: s.bar.load(Ordering::Relaxed) as usize,
            tick_in_bar: s.tick_in_bar.load(Ordering::Relaxed),
            loops: s.loops.load(Ordering::Relaxed),
            finished: s.finished.load(Ordering::Relaxed),
        }
    }
}

impl Default for Player {
    fn default() -> Self {
        Player::new()
    }
}

fn open_stream(rx: std::sync::mpsc::Receiver<Command>, shared: Arc<Shared>, custom: Option<Arc<SoundFont>>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("No audio output device found.")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels as usize;
    let sf = match custom {
        Some(sf) => sf,
        None => sound_font()?,
    };
    let mut engine = Engine::new(&sf, config.sample_rate, rx, shared)?;
    let on_error = |e: cpal::Error| eprintln!("audio stream: {e}");

    let stream = match sample_format {
        cpal::SampleFormat::F32 => device.build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| engine.render_interleaved(data, channels),
            on_error,
            None,
        ),
        cpal::SampleFormat::I16 => {
            let mut scratch: Vec<f32> = Vec::new();
            device.build_output_stream(
                config,
                move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                    scratch.resize(data.len(), 0.0);
                    engine.render_interleaved(&mut scratch, channels);
                    for (d, s) in data.iter_mut().zip(&scratch) {
                        *d = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    }
                },
                on_error,
                None,
            )
        }
        other => return Err(format!("Unsupported audio format {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}
