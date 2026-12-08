//! Listening for the tuner: any input device (built-in microphone or an audio
//! interface), one of its input channels, analysed on a worker thread.

use crate::pitch::{self, Pitch};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Samples analysed at once (about 85 ms at 48 kHz: two periods of low B).
const WINDOW: usize = 4096;
/// How often a new reading is made.
const EVERY: Duration = Duration::from_millis(40);

/// An input device as shown in the picker.
#[derive(Debug, Clone, PartialEq)]
pub struct InputDevice {
    /// Stable id, saved in the settings.
    pub id: String,
    pub name: String,
    pub channels: u16,
    pub is_default: bool,
}

impl InputDevice {
    /// A microphone (built in, webcam, headset, phone) rather than an audio
    /// interface or amp/pedal with USB audio. A mic hears the speakers too.
    pub fn is_microphone(&self) -> bool {
        looks_like_microphone(&self.name)
    }
}

/// Guesses from the name, since the system doesn't say what's plugged in.
/// Unknown devices count as interfaces: they get the extra mute switch.
pub fn looks_like_microphone(name: &str) -> bool {
    let n = name.to_lowercase();
    const INTERFACES: &[&str] = &[
        "focusrite", "scarlett", "clarett", "presonus", "audiobox", "steinberg", "ur22", "ur12", "motu", "audient",
        "evo ", "universal audio", "apollo", "volt", "behringer", "umc", "uphoria", "rme", "babyface", "fireface",
        "ssl ", "zoom", "line 6", "helix", "pod ", "pod go", "boss", "katana", "fractal", "axe-fx", "kemper",
        "quad cortex", "neural", "tascam", "roland", "rubix", "m-audio", "m-track", "native instruments",
        "komplete", "arturia", "minifuse", "irig", "positive grid", "spark", "ik multimedia", "digitech",
        "mooer", "nux", "headrush", "apogee", "antelope", "yamaha", "mackie", "esi ", "ua ",
        "audio codec", "guitar", "instrument", "line in", "line-in", "hi-z", "inst ",
    ];
    if INTERFACES.iter().any(|k| n.contains(k)) {
        return false;
    }
    const MICS: &[&str] = &[
        "microphone", "built-in", "builtin", "internal", "webcam", "camera", "cam ", "airpods", "headset",
        "headphones", "hands-free", "handsfree", "bluetooth", "iphone", "ipad", "array", "realtek", "teams",
    ];
    MICS.iter().any(|k| n.contains(k)) || n.split(|c: char| !c.is_alphanumeric()).any(|w| w == "mic")
}

/// Every device that can record, the system default first.
pub fn input_devices() -> Vec<InputDevice> {
    let host = cpal::default_host();
    let default_id = host.default_input_device().and_then(|d| d.id().ok()).map(|i| i.to_string());
    let Ok(devices) = host.input_devices() else { return Vec::new() };
    let mut out: Vec<InputDevice> = devices
        .filter_map(|d| {
            let id = d.id().ok()?.to_string();
            let name = d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| d.to_string());
            let channels = d.default_input_config().map(|c| c.channels()).unwrap_or(1);
            Some(InputDevice { is_default: Some(&id) == default_id.as_ref(), id, name, channels })
        })
        .collect();
    out.sort_by_key(|d| !d.is_default);
    out
}

/// What the tuner hears right now.
#[derive(Debug, Clone, Copy, Default)]
pub struct Reading {
    /// Peak level of the last window, 0–1 (1 = clipping).
    pub level: f32,
    pub pitch: Option<Pitch>,
}

/// An open input. Dropping it stops listening.
pub struct Listener {
    _stream: cpal::Stream,
    stop: Arc<AtomicBool>,
    reading: Arc<Mutex<Reading>>,
    pub device: InputDevice,
    pub channel: usize,
    pub sample_rate: u32,
}

impl Listener {
    /// Opens `device_id` (or the default input) and listens to `channel` (0-based).
    pub fn open(device_id: Option<&str>, channel: usize) -> Result<Listener, String> {
        let host = cpal::default_host();
        let device = match device_id {
            Some(id) => host
                .input_devices()
                .map_err(|e| e.to_string())?
                .find(|d| d.id().ok().map(|i| i.to_string()).as_deref() == Some(id))
                .or_else(|| host.default_input_device()),
            None => host.default_input_device(),
        }
        .ok_or("No microphone or audio input found.")?;
        let supported = device.default_input_config().map_err(|e| e.to_string())?;
        let sample_format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let channels = config.channels as usize;
        let channel = channel.min(channels.saturating_sub(1));
        let sample_rate = config.sample_rate;
        let info = InputDevice {
            id: device.id().map(|i| i.to_string()).unwrap_or_default(),
            name: device.description().map(|x| x.name().to_string()).unwrap_or_else(|_| device.to_string()),
            channels: channels as u16,
            is_default: false,
        };

        // The audio callback only copies samples; the worker does the maths.
        let buffer: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::with_capacity(WINDOW * 2)));
        let push = {
            let buffer = buffer.clone();
            move |frames: &mut dyn Iterator<Item = f32>| {
                if let Ok(mut b) = buffer.try_lock() {
                    b.extend(frames);
                    let extra = b.len().saturating_sub(WINDOW * 2);
                    b.drain(..extra);
                }
            }
        };
        let on_error = |e: cpal::Error| eprintln!("audio input: {e}");
        let stream = match sample_format {
            cpal::SampleFormat::F32 => {
                device.build_input_stream(config, move |data: &[f32], _: &cpal::InputCallbackInfo| push(&mut data.iter().skip(channel).step_by(channels).copied()), on_error, None)
            }
            cpal::SampleFormat::I16 => {
                device.build_input_stream(
                    config,
                    move |data: &[i16], _: &cpal::InputCallbackInfo| push(&mut data.iter().skip(channel).step_by(channels).map(|s| *s as f32 / 32768.0)),
                    on_error,
                    None,
                )
            }
            cpal::SampleFormat::I32 => {
                device.build_input_stream(
                    config,
                    move |data: &[i32], _: &cpal::InputCallbackInfo| push(&mut data.iter().skip(channel).step_by(channels).map(|s| *s as f32 / 2_147_483_648.0)),
                    on_error,
                    None,
                )
            }
            other => return Err(format!("Unsupported input format {other:?}")),
        }
        .map_err(|e| permission_hint(&e.to_string()))?;
        stream.play().map_err(|e| permission_hint(&e.to_string()))?;

        let stop = Arc::new(AtomicBool::new(false));
        let reading = Arc::new(Mutex::new(Reading::default()));
        {
            let (stop, reading, buffer) = (stop.clone(), reading.clone(), buffer.clone());
            std::thread::Builder::new()
                .name("riffo-tuner".into())
                .spawn(move || {
                    let mut window = vec![0.0f32; WINDOW];
                    while !stop.load(Ordering::Relaxed) {
                        let started = Instant::now();
                        let have = {
                            let b = buffer.lock().unwrap_or_else(|e| e.into_inner());
                            let n = b.len().min(WINDOW);
                            for (dst, src) in window[WINDOW - n..].iter_mut().zip(b.range(b.len() - n..)) {
                                *dst = *src;
                            }
                            n
                        };
                        let r = if have < WINDOW {
                            Reading::default()
                        } else {
                            let level = window.iter().fold(0.0f32, |m, s| m.max(s.abs())).min(1.0);
                            // Below about -54 dBFS there's nothing worth reading.
                            let pitch = if level > 0.002 { pitch::detect(&window, sample_rate as f32) } else { None };
                            Reading { level, pitch }
                        };
                        if let Ok(mut g) = reading.lock() {
                            *g = r;
                        }
                        std::thread::sleep(EVERY.saturating_sub(started.elapsed()));
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(Listener { _stream: stream, stop, reading, device: info, channel, sample_rate })
    }

    pub fn reading(&self) -> Reading {
        self.reading.lock().map(|r| *r).unwrap_or_default()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Explains the usual reason an input won't open.
fn permission_hint(e: &str) -> String {
    let lower = e.to_lowercase();
    if lower.contains("permission") || lower.contains("denied") || lower.contains("not permitted") {
        if cfg!(target_os = "macos") {
            return "Riffo isn't allowed to use the microphone. Turn it on in System Settings → Privacy & Security → Microphone.".into();
        }
        if cfg!(target_os = "windows") {
            return "Riffo isn't allowed to use the microphone. Turn it on in Settings → Privacy & security → Microphone.".into();
        }
    }
    format!("Couldn't open the input: {e}")
}

#[cfg(test)]
mod tests {
    use super::looks_like_microphone as mic;

    #[test]
    fn tells_mics_from_interfaces() {
        for name in ["MacBook Pro Microphone", "Built-in Microphone", "AirPods Pro", "Microphone Array (Realtek(R) Audio)", "iPhone Microphone", "C922 Pro Stream Webcam", "Yeti Mic"] {
            assert!(mic(name), "{name} is a mic");
        }
        for name in ["Scarlett 2i2 USB", "Microphone (Scarlett Solo USB)", "Line 6 HX Stomp", "BOSS KATANA", "UMC204HD 192k", "USB Audio CODEC", "Analogue 1 + 2 (Focusrite USB Audio)", "Some Unknown Box"] {
            assert!(!mic(name), "{name} is an interface");
        }
    }
}
