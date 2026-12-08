// No console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod badges;
mod home;
mod player_ui;
mod progress_ui;
mod theme;
mod tour;
mod tuner_ui;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Test hook: `RIFFO_SCREENSHOT=out.png [RIFFO_OPEN=demo|<file>|<link>] [RIFFO_PLAY=1] riffo`
/// opens the app, optionally loads a song, saves a screenshot and quits.
pub struct Screenshot {
    pub path: PathBuf,
    pub open: String,
    pub play: bool,
    /// Automatically pick this part when the picker shows.
    pub part: Option<usize>,
    pub after_frames: u64,
    pub requested: bool,
    pub done: Arc<Mutex<bool>>,
}

pub fn handle_screenshot(app: &mut app::RiffoApp, ctx: &egui::Context) {
    let frame = app.frame;
    let Some(shot) = &mut app.shot else { return };
    ctx.request_repaint();
    let part = shot.part;
    let play = shot.play;
    let picking = app.song.as_ref().is_some_and(|s| s.picking);
    if let (Some(p), true) = (part, picking) {
        app.choose_part(p);
        // RIFFO_MARK=a-b marks bars a..=b (1-based) as learned, for screenshots.
        if let Some((a, b)) = std::env::var("RIFFO_MARK").ok().and_then(|m| {
            let (a, b) = m.split_once('-')?;
            Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?))
        }) {
            app.toggle_done(a - 1, b - 1);
        }
        // RIFFO_SELECT=a-b selects bars a..=b (1-based), for screenshots.
        if let Some((a, b)) = std::env::var("RIFFO_SELECT").ok().and_then(|m| {
            let (a, b) = m.split_once('-')?;
            Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?))
        }) {
            app.set_range(Some((a - 1, b - 1)));
        }
        // RIFFO_RATE=1 pretends the selection was just looped, so the
        // "How did it go?" question shows (screenshots).
        if std::env::var_os("RIFFO_RATE").is_some() {
            if let Some(song) = &mut app.song {
                if let Some(r) = song.session.range {
                    let mut st = riffo_core::history::Stint::new(0, 0, song.session.selected_track, (r.start, r.end), false, 80);
                    st.played(40.0, 80);
                    st.looped(3, 80);
                    song.stint = Some(st);
                }
            }
            // RIFFO_RATE=clean also answers it.
            if std::env::var("RIFFO_RATE").as_deref() == Ok("clean") {
                app.rate(riffo_core::history::Rating::Clean);
            }
        }
        // RIFFO_EXPORT=<path> saves the song as a .gp file (testing).
        if std::env::var_os("RIFFO_EXPORT").is_some() {
            app.export_gp();
        }
        // RIFFO_TUNER=1 opens the tuner over the song (screenshots).
        if std::env::var_os("RIFFO_TUNER").is_some() {
            app.open_tuner();
        }
        if std::env::var_os("RIFFO_COLLAPSE").is_some() {
            app.left_collapsed = true;
            app.right_collapsed = true;
        }
        // RIFFO_HIDE_DONE=1 hides the learned-bar highlight (screenshots).
        if std::env::var_os("RIFFO_HIDE_DONE").is_some() {
            app.toggle_done_highlight();
        }
        // RIFFO_TRAINER=1 switches the speed trainer on (screenshots).
        if std::env::var_os("RIFFO_TRAINER").is_some() {
            app.toggle_trainer();
        }
    }
    if play && app.song.as_ref().is_some_and(|s| !s.picking) && !app.player.state().playing && frame.is_multiple_of(10) && frame < 400 {
        app.player.play();
    }
    let Some(shot) = &mut app.shot else { return };
    if !shot.requested && frame >= shot.after_frames {
        shot.requested = true;
        let path = shot.path.clone();
        let done = shot.done.clone();
        ctx.request_screenshot(move |image| {
            let [w, h] = image.size;
            let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                let _ = buf.save(&path);
            }
            *done.lock().unwrap() = true;
        });
    }
    if *shot.done.lock().unwrap() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// The app icon: the riff.o pick in black on signal orange (assets/icon).
fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon/icon.png")).unwrap_or_default()
}

fn main() -> eframe::Result {
    let shot = std::env::var("RIFFO_SCREENSHOT").ok().map(|p| Screenshot {
        path: PathBuf::from(p),
        open: std::env::var("RIFFO_OPEN").unwrap_or_default(),
        play: std::env::var("RIFFO_PLAY").is_ok(),
        part: std::env::var("RIFFO_PART").ok().and_then(|p| p.parse().ok()),
        after_frames: std::env::var("RIFFO_FRAMES").ok().and_then(|f| f.parse().ok()).unwrap_or(40),
        requested: false,
        done: Arc::new(Mutex::new(false)),
    });

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("riff.o")
            // No white title bar: the content runs under a transparent bar and
            // the traffic lights sit on the app's own background (see app.rs).
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_inner_size([1560.0, 960.0])
            .with_min_inner_size([1360.0, 760.0])
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native("riff.o", options, Box::new(move |cc| Ok(Box::new(app::RiffoApp::new(cc, shot)))))
}
