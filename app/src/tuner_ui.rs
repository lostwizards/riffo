//! The tuner page: listens to a microphone or audio-interface input, shows
//! the note and how far off it is, and plays reference notes.

use crate::app::{Page, RiffoApp};
use crate::theme::*;
use egui::{pos2, vec2, Align, Align2, Color32, Key, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use riffo_audio::input::{input_devices, InputDevice, Listener, Reading};
use riffo_audio::pitch::{self, Pitch};
use riffo_core::tuning::{self, Tuning, NOTE_NAMES};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// Within this many cents a string counts as in tune.
const IN_TUNE_CENTS: f32 = 3.0;
/// Held in tune this long, a string gets its tick.
const HOLD_FOR: Duration = Duration::from_millis(600);
/// The last note stays on screen this long after the sound stops.
const LINGER: Duration = Duration::from_millis(1200);
const A4: f32 = 440.0;

type Action = Box<dyn FnOnce(&mut RiffoApp)>;

/// The note on screen.
#[derive(Clone, Copy)]
struct Shown {
    /// The note it's compared with: the nearest string's, or the nearest note.
    target: u8,
    /// String index when a tuning is chosen.
    string: Option<usize>,
    cents: f32,
    hz: f32,
}

#[derive(Default)]
pub struct Tuner {
    listener: Option<Listener>,
    pub error: Option<String>,
    devices: Vec<InputDevice>,
    /// Song playback is silenced while tuning.
    pub muted: bool,
    /// The song was playing when the tuner opened (or when mute went on).
    was_playing: bool,
    /// Where `Esc` goes back to.
    back_to: Page,
    /// The selected tuning's id: a preset's, "song", or None for chromatic.
    pub tuning_id: Option<String>,
    shown: Option<Shown>,
    last_heard: Option<Instant>,
    level: f32,
    in_tune_since: Option<(usize, Instant)>,
    tuned: BTreeSet<usize>,
    /// RIFFO_TUNER_HZ: a fake input frequency for screenshots (no microphone).
    fake_hz: Option<f32>,
}

impl RiffoApp {
    pub fn toggle_tuner(&mut self) {
        if self.page == Page::Tuner {
            self.close_tuner();
        } else {
            self.open_tuner();
        }
    }

    pub fn open_tuner(&mut self) {
        // The open song's tuning, else the one picked last time.
        let tuning_id = if song_tuning(self).is_some() { Some("song".into()) } else { self.settings.tuner_tuning.clone() };
        let t = &mut self.tuner;
        t.back_to = self.page;
        t.shown = None;
        t.tuned.clear();
        t.in_tune_since = None;
        t.fake_hz = std::env::var("RIFFO_TUNER_HZ").ok().and_then(|v| v.parse().ok());
        t.tuning_id = tuning_id;
        self.page = Page::Tuner;
        // Like a pedal tuner: the song goes quiet while you tune.
        self.tuner.muted = false;
        self.set_tuner_mute(true);
        if self.tuner.fake_hz.is_none() {
            self.open_input();
        }
    }

    pub fn close_tuner(&mut self) {
        self.set_tuner_mute(false);
        self.tuner.listener = None; // stops listening
        self.player.stop_reference();
        self.page = self.tuner.back_to;
    }

    /// Mute on pauses the song (it picks up there later); off resumes it if it was playing.
    pub fn set_tuner_mute(&mut self, on: bool) {
        if on == self.tuner.muted {
            return;
        }
        self.tuner.muted = on;
        if on {
            self.tuner.was_playing = self.player.state().playing;
            if self.tuner.was_playing {
                self.player.pause();
            }
        } else if self.tuner.was_playing {
            self.tuner.was_playing = false;
            if self.song.is_some() {
                self.player.play();
            }
        }
    }

    /// Listening through an audio interface rather than a microphone.
    /// The fake test signal counts as an interface.
    pub fn tuner_on_interface(&self) -> bool {
        match &self.tuner.listener {
            Some(l) => !l.device.is_microphone(),
            None => self.tuner.fake_hz.is_some() && std::env::var("RIFFO_TUNER_MIC").is_err(),
        }
    }

    fn open_input(&mut self) {
        self.tuner.devices = input_devices();
        self.tuner.listener = None;
        let id = self.settings.tuner_input.clone();
        // A saved device that's gone (interface unplugged): use the default.
        let id = id.filter(|id| self.tuner.devices.iter().any(|d| &d.id == id));
        match Listener::open(id.as_deref(), self.settings.tuner_channel) {
            Ok(l) => {
                let mic = l.device.is_microphone();
                self.tuner.listener = Some(l);
                self.tuner.error = None;
                // Switched to a mic with the song unmuted: it would hear the song.
                if mic {
                    self.set_tuner_mute(true);
                }
            }
            Err(e) => self.tuner.error = Some(e),
        }
    }

    fn choose_input(&mut self, id: Option<String>, channel: usize) {
        self.settings.tuner_input = id;
        self.settings.tuner_channel = channel;
        self.save_settings();
        self.open_input();
    }

    fn choose_tuning(&mut self, id: Option<String>) {
        if id.as_deref() != Some("song") {
            self.settings.tuner_tuning = id.clone();
            self.save_settings();
        }
        self.tuner.tuning_id = id;
        self.tuner.tuned.clear();
        self.tuner.in_tune_since = None;
        self.tuner.shown = None;
    }
}

/// The open song's tuning: the part on screen, else the first part, else any string track.
fn song_tuning(app: &RiffoApp) -> Option<Tuning> {
    let song = app.song.as_ref()?;
    let tracks = &song.score.tracks;
    let mut order = vec![song.session.selected_track];
    order.extend(song.session.parts.iter().map(|p| p.track));
    order.extend(0..tracks.len());
    order.into_iter().filter_map(|t| tracks.get(t)).find_map(tuning::from_track)
}

/// The tunings to pick from: the song's (if a song is open), then the presets.
fn tunings(app: &RiffoApp) -> Vec<Tuning> {
    song_tuning(app).into_iter().chain(tuning::presets()).collect()
}

fn selected(app: &RiffoApp) -> Option<Tuning> {
    let id = app.tuner.tuning_id.as_deref()?;
    tunings(app).into_iter().find(|t| t.id == id)
}

pub fn show(app: &mut RiffoApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    ctx.request_repaint_after(Duration::from_millis(30));
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        app.close_tuner();
        return;
    }
    let tuning = selected(app);
    update_reading(app, tuning.as_ref());
    let mut actions: Vec<Action> = Vec::new();

    egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(32, 18))).show(ui, |ui| {
        header(app, ui, &mut actions);
        ui.add_space(22.0);
        let w = ui.available_width().min(980.0);
        let left = (ui.available_width() - w) / 2.0;
        ui.horizontal(|ui| {
            ui.add_space(left.max(0.0));
            ui.vertical(|ui| {
                ui.set_width(w);
                input_row(app, ui, &mut actions);
                ui.add_space(16.0);
                display(app, ui, tuning.as_ref());
                ui.add_space(18.0);
                tuning_row(app, ui, tuning.as_ref(), &mut actions);
                ui.add_space(12.0);
                strings_row(app, ui, tuning.as_ref(), &mut actions);
            });
        });
    });
    for a in actions {
        a(app);
    }
}

/// Reads the input and updates the note on screen (smoothed, with string ticks).
fn update_reading(app: &mut RiffoApp, tuning: Option<&Tuning>) {
    let t = &mut app.tuner;
    let reading = match (t.fake_hz, &t.listener) {
        (Some(hz), _) => Reading { level: 0.35, pitch: Some(Pitch { hz, clarity: 0.97 }) },
        (None, Some(l)) => l.reading(),
        (None, None) => Reading::default(),
    };
    // The level meter falls back slowly, like a hardware one.
    t.level = reading.level.max(t.level * 0.85);
    let now = Instant::now();
    match reading.pitch {
        Some(p) => {
            let midi = pitch::midi_of(p.hz, A4);
            let (target, string) = match tuning {
                Some(tu) => match tu.nearest_string(midi) {
                    Some(s) => (tu.notes[s], Some(s)),
                    None => (midi.round().clamp(0.0, 127.0) as u8, None),
                },
                None => (midi.round().clamp(0.0, 127.0) as u8, None),
            };
            let cents = (midi - target as f32) * 100.0;
            // Smooth only while it's the same note, so a new string snaps straight in.
            let cents = match t.shown {
                Some(s) if s.target == target && s.string == string => s.cents * 0.6 + cents * 0.4,
                _ => cents,
            };
            t.shown = Some(Shown { target, string, cents, hz: p.hz });
            t.last_heard = Some(now);
            if let Some(s) = string {
                if cents.abs() <= IN_TUNE_CENTS {
                    match t.in_tune_since {
                        Some((k, since)) if k == s => {
                            if now - since >= HOLD_FOR {
                                t.tuned.insert(s);
                            }
                        }
                        _ => t.in_tune_since = Some((s, now)),
                    }
                } else {
                    t.in_tune_since = None;
                }
            }
        }
        None => {
            t.in_tune_since = None;
            if t.last_heard.is_none_or(|h| now - h > LINGER) {
                t.shown = None;
            }
        }
    }
}

fn header(app: &RiffoApp, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        // Same height with or without the mute switch, so nothing jumps.
        ui.set_min_height(44.0);
        let back = match app.tuner.back_to {
            Page::Progress(_) => "← Back to progress",
            _ if app.song.is_some() => "← Back to song",
            _ => "← Home",
        };
        if key(ui, back, false, true).on_hover_text("Esc or T").clicked() {
            actions.push(Box::new(|a| a.close_tuner()));
        }
        ui.label(RichText::new("Tuner").font(sans(24.0)).color(INK));
        // A microphone would hear the song, so it always stays paused there;
        // through an interface you can choose to tune along with it.
        if app.tuner_on_interface() {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let muted = app.tuner.muted;
                let resp = toggle_sized(ui, "MUTE", muted, vec2(80.0, 44.0))
                    .on_hover_text("Silence the song while you tune (it picks up where it was). Reference notes still play.");
                if resp.clicked() {
                    actions.push(Box::new(move |a| a.set_tuner_mute(!muted)));
                }
            });
        }
    });
    let r = ui.available_rect_before_wrap();
    ui.painter().line_segment([pos2(r.left(), r.top() + 6.0), pos2(r.right(), r.top() + 6.0)], Stroke::new(1.0, LINE));
}

/// Input device, channel and level meter.
fn input_row(app: &RiffoApp, ui: &mut Ui, actions: &mut Vec<Action>) {
    let t = &app.tuner;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(RichText::new("INPUT").font(mono(9.5)).color(MID));
        let current = t.listener.as_ref().map(|l| l.device.clone());
        let label = match (&current, t.fake_hz) {
            (_, Some(_)) => "Test signal".to_string(),
            (Some(d), _) => d.name.clone(),
            (None, _) => "None".to_string(),
        };
        egui::ComboBox::from_id_salt("tuner-input").width(300.0).selected_text(RichText::new(label).font(sans(13.0))).show_ui(ui, |ui| {
            for d in &t.devices {
                let is = current.as_ref().is_some_and(|c| c.id == d.id);
                let text = if d.is_default { format!("{} (default)", d.name) } else { d.name.clone() };
                if ui.selectable_label(is, text).clicked() && !is {
                    let id = d.id.clone();
                    actions.push(Box::new(move |a| a.choose_input(Some(id), 0)));
                }
            }
            if t.devices.is_empty() {
                ui.label("No inputs found");
            }
        });
        // Interfaces have several inputs: pick the one the instrument is plugged into.
        if let Some(d) = &current {
            if d.channels > 1 {
                ui.label(RichText::new("CHANNEL").font(mono(9.5)).color(MID));
                let ch = t.listener.as_ref().map(|l| l.channel).unwrap_or(0);
                egui::ComboBox::from_id_salt("tuner-channel").width(70.0).selected_text(RichText::new(format!("IN {}", ch + 1)).font(mono(11.0))).show_ui(ui, |ui| {
                    for c in 0..d.channels as usize {
                        if ui.selectable_label(c == ch, format!("IN {}", c + 1)).clicked() && c != ch {
                            let id = d.id.clone();
                            actions.push(Box::new(move |a| a.choose_input(Some(id), c)));
                        }
                    }
                });
            }
        }
        if key(ui, "↻", false, true).on_hover_text("Look for inputs again (after plugging in an interface)").clicked() {
            actions.push(Box::new(|a| a.open_input()));
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            level_meter(ui, t.level);
            ui.label(RichText::new("LEVEL").font(mono(9.5)).color(MID));
        });
    });
    if let Some(e) = &t.error {
        ui.add_space(6.0);
        ui.label(RichText::new(e).font(sans(13.0)).color(ROUGH));
    }
}

/// Segmented level meter: green, amber near the top, red when clipping.
fn level_meter(ui: &mut Ui, level: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(220.0, 22.0), Sense::hover());
    let p = ui.painter();
    lcd_panel(p, r);
    let segs = 24;
    let inner = r.shrink2(vec2(6.0, 6.0));
    let sw = inner.width() / segs as f32;
    // A dB scale: -60 dBFS at the left, 0 at the right.
    let db = if level > 0.0 { 20.0 * level.log10() } else { -90.0 };
    let lit = (((db + 60.0) / 60.0).clamp(0.0, 1.0) * segs as f32).round() as usize;
    for k in 0..segs {
        let x = inner.left() + k as f32 * sw;
        let seg = Rect::from_min_size(pos2(x + 1.0, inner.top()), vec2(sw - 2.0, inner.height()));
        let color = if k >= segs - 2 { ROUGH } else if k >= segs - 6 { OKAY } else { DONE };
        p.rect_filled(seg, 1.0, if k < lit { color } else { PANEL_2 });
    }
}

/// The big readout: note, needle, cents and frequency.
fn display(app: &RiffoApp, ui: &mut Ui, tuning: Option<&Tuning>) {
    let t = &app.tuner;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 300.0), Sense::hover());
    let p = ui.painter().with_clip_rect(area);
    lcd_panel(&p, area);
    let stale = t.last_heard.is_some_and(|h| h.elapsed() > Duration::from_millis(250));
    let shown = t.shown;
    let in_tune = shown.is_some_and(|s| s.cents.abs() <= IN_TUNE_CENTS) && !stale;
    let fg = |c: Color32| if stale { c.gamma_multiply(0.45) } else { c };

    // Needle scale: -50 to +50 cents across an arc.
    let center = pos2(area.center().x, area.top() + 560.0);
    let radius = 360.0;
    let span = 0.62f32; // radians each side
    let at = |cents: f32, r: f32| {
        let a = (cents.clamp(-50.0, 50.0) / 50.0) * span;
        pos2(center.x + r * a.sin(), center.y - r * a.cos())
    };
    for c in (-50i32..=50).step_by(5) {
        let major = c % 25 == 0;
        let (r0, r1) = if major { (radius - 18.0, radius) } else { (radius - 9.0, radius) };
        let col = if c.abs() as f32 <= IN_TUNE_CENTS { DONE } else if major { MID } else { LCD_DIM };
        p.line_segment([at(c as f32, r0), at(c as f32, r1)], Stroke::new(if major { 2.0 } else { 1.0 }, col));
        if major {
            let label = if c == 0 { "0".to_string() } else { format!("{c:+}") };
            p.text(at(c as f32, radius + 14.0), Align2::CENTER_CENTER, label, mono(9.5), LCD_DIM);
        }
    }
    p.text(at(-37.0, radius + 34.0), Align2::CENTER_CENTER, "♭ FLAT", mono(10.0), LCD_DIM);
    p.text(at(37.0, radius + 34.0), Align2::CENTER_CENTER, "SHARP ♯", mono(10.0), LCD_DIM);

    match shown {
        Some(s) => {
            let needle_col = fg(if in_tune { DONE } else if s.cents.abs() <= 15.0 { OKAY } else { ACCENT });
            p.line_segment([at(s.cents, radius - 90.0), at(s.cents, radius + 4.0)], Stroke::new(3.0, needle_col));
            // Note name, big, with its octave.
            let name = NOTE_NAMES[(s.target % 12) as usize];
            let octave = s.target as i32 / 12 - 1;
            let g = p.layout_no_wrap(name.to_string(), sans(96.0), fg(if in_tune { DONE } else { INK }));
            let gw = g.size().x;
            let top = area.top() + 34.0;
            p.galley(pos2(area.center().x - gw / 2.0, top), g, INK);
            p.text(pos2(area.center().x + gw / 2.0 + 6.0, top + 76.0), Align2::LEFT_BOTTOM, octave.to_string(), mono(20.0), fg(MID));
            if let (Some(si), Some(tu)) = (s.string, tuning) {
                p.text(pos2(area.center().x, top - 12.0), Align2::CENTER_TOP, format!("STRING {} · {}", tu.notes.len() - si, tuning::note_name(tu.notes[si])), mono(10.0), fg(MID));
            }
            // Cents and direction
            let cents_text = if in_tune { "IN TUNE".to_string() } else { format!("{:+.1}¢", s.cents) };
            p.text(pos2(area.left() + 28.0, area.top() + 28.0), Align2::LEFT_TOP, "CENTS", mono(9.0), ACCENT);
            p.text(pos2(area.left() + 28.0, area.top() + 42.0), Align2::LEFT_TOP, cents_text, mono(24.0), needle_col);
            let hint = if in_tune {
                ""
            } else if s.cents < -50.0 {
                "TUNE UP ↑↑"
            } else if s.cents < 0.0 {
                "TUNE UP ↑"
            } else if s.cents > 50.0 {
                "TUNE DOWN ↓↓"
            } else {
                "TUNE DOWN ↓"
            };
            p.text(pos2(area.left() + 28.0, area.top() + 76.0), Align2::LEFT_TOP, hint, mono(11.0), fg(MID));
            // Far from the string: say what note is actually sounding.
            if s.cents.abs() >= 100.0 {
                let heard = pitch::midi_of(s.hz, A4).round().clamp(0.0, 127.0) as u8;
                p.text(pos2(area.left() + 28.0, area.top() + 96.0), Align2::LEFT_TOP, format!("HEARING {}", tuning::note_name(heard)), mono(11.0), fg(OKAY));
            }
            p.text(pos2(area.right() - 28.0, area.top() + 28.0), Align2::RIGHT_TOP, "FREQUENCY", mono(9.0), ACCENT);
            p.text(pos2(area.right() - 28.0, area.top() + 42.0), Align2::RIGHT_TOP, format!("{:.1} Hz", s.hz), mono(24.0), fg(INK));
            p.text(pos2(area.right() - 28.0, area.top() + 76.0), Align2::RIGHT_TOP, format!("TARGET {:.1} Hz", pitch::hz_of(s.target as f32, A4)), mono(11.0), fg(MID));
        }
        None => {
            p.line_segment([at(0.0, radius - 90.0), at(0.0, radius + 4.0)], Stroke::new(3.0, LCD_DIM));
            let msg = if t.error.is_some() {
                "NO INPUT"
            } else if t.level < 0.003 {
                "PLAY A STRING"
            } else {
                "LISTENING…"
            };
            p.text(pos2(area.center().x, area.top() + 80.0), Align2::CENTER_CENTER, msg, mono(22.0), LCD_DIM);
        }
    }
    p.text(pos2(area.left() + 28.0, area.bottom() - 22.0), Align2::LEFT_CENTER, "A4 = 440 Hz", mono(9.0), LCD_DIM);
}

fn tuning_row(app: &RiffoApp, ui: &mut Ui, tuning: Option<&Tuning>, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(RichText::new("TUNING").font(mono(9.5)).color(MID));
        let label = tuning.map(|t| format!("{}  ·  {}", t.name, t.short())).unwrap_or_else(|| "Chromatic (any note)".into());
        egui::ComboBox::from_id_salt("tuner-tuning").width(380.0).selected_text(RichText::new(label).font(sans(13.0))).show_ui(ui, |ui| {
            ui.set_min_width(380.0);
            if ui.selectable_label(tuning.is_none(), "Chromatic (any note)").clicked() {
                actions.push(Box::new(|a| a.choose_tuning(None)));
            }
            let mut last_inst = None;
            for t in tunings(app) {
                if last_inst != Some(t.instrument) && t.id != "song" {
                    ui.separator();
                    last_inst = Some(t.instrument);
                }
                let is = tuning.is_some_and(|s| s.id == t.id);
                if ui.selectable_label(is, format!("{}  ·  {}", t.name, t.short())).clicked() && !is {
                    let id = t.id.clone();
                    actions.push(Box::new(move |a| a.choose_tuning(Some(id))));
                }
            }
        });
        if tuning.is_some() {
            let done = app.tuner.tuned.len();
            let total = tuning.map(|t| t.notes.len()).unwrap_or(0);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let text = if done == total { "ALL STRINGS IN TUNE".to_string() } else { format!("{done} / {total} IN TUNE") };
                ui.label(RichText::new(text).font(mono(10.0)).color(if done == total { DONE } else { MID }));
            });
        }
    });
}

/// One key per string, low to high: lights up when heard, ticks when in tune,
/// plays its open note when clicked.
fn strings_row(app: &RiffoApp, ui: &mut Ui, tuning: Option<&Tuning>, actions: &mut Vec<Action>) {
    let Some(tu) = tuning else {
        ui.label(RichText::new("Pick a tuning to see each string, tick them off as they're in tune, and hear reference notes.").font(sans(13.0)).color(DIM));
        return;
    };
    let t = &app.tuner;
    let active = t.shown.and_then(|s| s.string).filter(|_| t.last_heard.is_some_and(|h| h.elapsed() < Duration::from_millis(400)));
    let gap = 8.0;
    let n = tu.notes.len();
    let w = ((ui.available_width() - gap * (n as f32 - 1.0)) / n as f32).min(140.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (i, &note) in tu.notes.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 74.0), Sense::click());
            let hot = resp.hovered();
            let tuned = t.tuned.contains(&i);
            let is_active = active == Some(i);
            let p = ui.painter();
            p.rect_filled(r, 2.0, if hot { PANEL_2 } else { RAISED });
            let border = if is_active { ACCENT } else if tuned { DONE } else if hot { MID } else { LINE };
            p.rect_stroke(r, 2.0, Stroke::new(if is_active { 2.0 } else { 1.0 }, border), StrokeKind::Inside);
            p.text(pos2(r.left() + 10.0, r.top() + 8.0), Align2::LEFT_TOP, format!("{}", n - i), mono(9.0), MID);
            if tuned {
                p.text(pos2(r.right() - 10.0, r.top() + 8.0), Align2::RIGHT_TOP, "✓", sans(13.0), DONE);
            }
            p.text(pos2(r.center().x, r.center().y + 2.0), Align2::CENTER_CENTER, NOTE_NAMES[(note % 12) as usize], sans(26.0), if tuned { DONE } else { INK });
            p.text(pos2(r.center().x, r.bottom() - 8.0), Align2::CENTER_BOTTOM, if hot { "▶ PLAY".to_string() } else { tuning::note_name(note) }, mono(9.0), if hot { ACCENT } else { MID });
            if hot {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.on_hover_text("Hear this string's open note").clicked() {
                let program = tu.reference_program();
                actions.push(Box::new(move |a| a.player.play_reference(note, program)));
            }
        }
    });
    ui.add_space(6.0);
    ui.label(RichText::new("Click a string to hear its note.").font(sans(12.0)).color(DIM));
}
