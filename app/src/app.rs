//! App state: which screen is shown, the open song, imports in progress.

use crate::theme;
use riffo_audio::sequence::{prepare, Prepared};
use riffo_audio::Player;
use riffo_core::instrument::{classify, Instrument, TrackInput};
use riffo_core::history::{self, Rating, Stint};
use riffo_core::library::{BarRange, Library, NamedRange, SessionState, SongKind, SongMeta, TrackMix};
use riffo_core::practice::{self, Event, Progress, Rank, Unlock};
use riffo_core::score::Track;
use riffo_core::score::Score;
use riffo_formats::link::{import_link, ImportStep, LinkImport};
use riffo_render::TabLayout;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

pub enum Import {
    Idle,
    Running { step: Arc<Mutex<String>>, rx: Receiver<Result<LinkImport, String>>, url: String },
    /// Waiting for the user to download a file in their browser.
    WaitingDownload { url: String, title: String, extensions: Vec<String>, since: SystemTime, dir: Option<PathBuf>, last_poll: Instant },
}

pub struct Song {
    /// Library id; `None` for the built-in demo (nothing is saved).
    pub id: Option<String>,
    pub score: Arc<Score>,
    pub prepared: Prepared,
    pub instruments: Vec<Instrument>,
    pub session: SessionState,
    pub layout: Option<TabLayout>,
    pub drag_anchor: Option<usize>,
    pub dragging: Option<(usize, usize)>,
    pub follow_system: Option<usize>,
    pub dirty: bool,
    pub last_save: Instant,
    pub last_finished: u32,
    /// Showing the "which part are you learning?" picker.
    pub picking: bool,
    /// Seconds practised in this sitting (all parts).
    pub session_secs: f64,
    pub last_tick: Option<Instant>,
    pub last_loops: u32,
    pub loops_this_session: u32,
    pub trainer_loops: u32,
    /// Per track: last seen note counter and when its light was switched on.
    pub leds: Vec<(u32, f64)>,
    pub suggested_part: usize,
    /// `session_secs` when the last loop ended (to time the next one).
    pub loop_mark: f64,
    /// A run-through in progress: started on bar 1 without a loop; holds the
    /// lowest tempo used so far. Cleared by pausing, seeking or looping.
    pub run: Option<u16>,
    pub last_playing: bool,
    pub runs_seen: u32,
    /// `player.seeks()` when the run-through started.
    pub run_seeks: u32,
    /// The bar being played through: (bar, lowest tempo so far, `player.seeks()`
    /// when it started). None when it wasn't entered from its start.
    pub bar_entry: Option<(usize, u16, u32)>,
    pub seen_bar: usize,
    /// The stint being practised, logged to history.jsonl when it ends.
    pub stint: Option<Stint>,
    /// A section being renamed in the sections list: (index, text so far).
    pub editing_section: Option<(usize, String)>,
}

impl Song {
    /// Library id, or "demo" for the built-in demo.
    pub fn key(&self) -> String {
        self.id.clone().unwrap_or_else(|| "demo".into())
    }

    /// Practice sections of the song as the user sees them.
    pub fn sections(&self) -> Vec<(String, usize, usize)> {
        self.session.practice_sections(&self.score)
    }

    /// The stint waiting for a rating: paused after at least one loop on a part.
    pub fn rateable(&self, playing: bool) -> Option<&Stint> {
        self.stint.as_ref().filter(|s| !playing && s.can_rate() && self.session.is_part(s.track))
    }
}

/// Which full page is shown over the home screen or the player.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Main,
    Progress(ProgressTab),
    Tuner,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ProgressTab {
    #[default]
    Overview,
    Songs,
    Badges,
}

/// What a library card shows besides the title: the instruments of the
/// parts being learned and how much of them is marked learned.
#[derive(Clone, Default)]
pub struct SongCard {
    pub instruments: Vec<Instrument>,
    /// Average of the parts' progress, 0–100; None when no part is picked yet.
    pub progress: Option<u8>,
    /// Best rank among the parts.
    pub rank: Option<Rank>,
}

/// Which way of adding a song the "Add song" window shows.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum AddMode {
    #[default]
    Link,
    File,
}

pub struct RiffoApp {
    pub library: Option<Library>,
    pub songs: Vec<SongMeta>,
    /// One per entry of `songs`, same order.
    pub cards: Vec<SongCard>,
    pub player: Player,
    pub song: Option<Song>,
    pub link: String,
    pub import: Import,
    pub message: Option<(String, Instant)>,
    pub confirm_delete: Option<String>,
    pub shot: Option<crate::Screenshot>,
    pub frame: u64,
    /// Name of the custom sound set, if one is loaded.
    pub sound_set: Option<String>,
    /// (songs, parts, seconds practised) across the library.
    pub totals: (usize, usize, u64),
    /// Left panel lists every track instead of just the one on screen.
    pub show_all_tracks: bool,
    /// Side bars hidden (the sheet takes their width).
    pub left_collapsed: bool,
    pub right_collapsed: bool,
    /// The "Add song" window is open, and on which tab.
    pub add_open: bool,
    pub add_mode: AddMode,
    /// Home lists archived songs instead of the ones being learned.
    pub show_archived: bool,
    /// Home's search box: filters songs by title and artist.
    pub search: String,
    /// Library id of the song being updated from its link, while that import runs.
    pub reimport: Option<String>,
    /// First launch: ask what the user plays.
    pub ask_profile: bool,
    /// XP, streak and badges across all songs.
    pub progress: Progress,
    pub progress_dirty: bool,
    pub progress_saved: Instant,
    /// Saving is off: progress.json exists but couldn't be read, and saving
    /// would overwrite it.
    pub progress_locked: bool,
    /// A save failed and the user was told; cleared when one works again.
    pub progress_save_failed: bool,
    /// Level-ups and badges waiting to be shown, and the one on screen.
    pub unlocks: VecDeque<Unlock>,
    pub unlock_shown: Option<(Unlock, Instant)>,
    pub page: Page,
    /// The progress page's own state (selected song, section, caches).
    pub progress_view: crate::progress_ui::ProgressView,
    /// The practice log, read when first needed and kept up to date.
    pub history: Option<Vec<history::Entry>>,
    pub tuner: crate::tuner_ui::Tuner,
    pub settings: riffo_core::settings::Settings,
    /// The first-launch tour, while it runs.
    pub tour: Option<crate::tour::Tour>,
    /// Where the player drew each area the tour points at (last frame).
    pub areas: std::collections::HashMap<crate::tour::Area, egui::Rect>,
}

impl RiffoApp {
    pub fn new(cc: &eframe::CreationContext<'_>, shot: Option<crate::Screenshot>) -> Self {
        theme::apply(&cc.egui_ctx);
        // RIFFO_LIBRARY points the library somewhere else (used for testing).
        let library = match std::env::var("RIFFO_LIBRARY") {
            Ok(dir) => Library::open(dir).ok(),
            Err(_) => Library::default_location().ok(),
        };
        let songs = library.as_ref().map(|l| l.list()).unwrap_or_default();
        let custom = library.as_ref().map(sound_set_path).filter(|p| p.exists());
        let sound_font = custom.as_deref().and_then(|p| riffo_audio::sound_font_from_file(p).ok());
        let sound_set = sound_font.as_ref().and(custom.as_ref()).map(|_| read_sound_set_name(library.as_ref().unwrap()));
        let player = Player::with_sound_font(sound_font);
        let loaded = library.as_ref().map(|l| Progress::open(&l.progress_path()));
        let progress_problem = loaded.as_ref().and_then(|l| l.problem.clone());
        let progress = loaded.map(|l| l.progress).unwrap_or_default();
        let mut app = RiffoApp {
            library,
            songs,
            cards: Vec::new(),
            player,
            song: None,
            link: String::new(),
            import: Import::Idle,
            message: None,
            confirm_delete: None,
            shot,
            frame: 0,
            sound_set,
            totals: (0, 0, 0),
            show_all_tracks: false,
            left_collapsed: false,
            right_collapsed: false,
            add_open: false,
            add_mode: AddMode::Link,
            show_archived: false,
            search: String::new(),
            reimport: None,
            ask_profile: false,
            progress,
            progress_dirty: false,
            progress_saved: Instant::now(),
            progress_locked: progress_problem.as_ref().is_some_and(|p| p.blocks_saving()),
            progress_save_failed: false,
            unlocks: VecDeque::new(),
            unlock_shown: None,
            page: Page::Main,
            progress_view: Default::default(),
            history: None,
            tuner: Default::default(),
            settings: Default::default(),
            tour: None,
            areas: Default::default(),
        };
        if let Some(lib) = &app.library {
            app.settings = riffo_core::settings::Settings::load(&lib.settings_path());
        }
        app.refresh_library();
        // Ask once; screenshots only when they ask for it.
        let open_hook = app.shot.as_ref().map(|s| s.open.as_str());
        app.ask_profile = app.library.is_some() && app.settings.plays.is_none() && matches!(open_hook, None | Some("profile"));
        let mut notes = Vec::new();
        if let Some(problem) = &progress_problem {
            eprintln!("riffo: progress: {problem:?}");
            notes.push(problem.message());
        }
        if let Some(err) = app.player.error.clone() {
            notes.push(format!("No sound: {err}"));
        }
        if !notes.is_empty() {
            app.toast(notes.join("\n"));
        }
        if app.shot.is_some() {
            app.search = std::env::var("RIFFO_SEARCH").unwrap_or_default();
        }
        let open = app.shot.as_ref().map(|s| s.open.clone()).unwrap_or_default();
        match open.as_str() {
            "" | "home" | "profile" => {}
            "add" => app.add_open = true,
            "archived" => app.show_archived = true,
            "badges" => app.page = Page::Progress(ProgressTab::Badges),
            "progress" => app.page = Page::Progress(ProgressTab::Overview),
            "progress-songs" => app.page = Page::Progress(ProgressTab::Songs),
            "tuner" => app.open_tuner(),
            "demo" => app.open_demo(),
            link if link.starts_with("http") => {
                app.link = link.to_string();
                app.start_link_import();
            }
            path => app.import_file(Path::new(path)),
        }
        // Dev hook: `RIFFO_OPEN=demo riffo` starts on the demo song (no screenshot).
        if app.shot.is_none() && std::env::var("RIFFO_OPEN").as_deref() == Ok("demo") {
            app.ask_profile = false;
            app.open_demo();
        }
        // RIFFO_TOUR=<step> starts the tour at that step (screenshots).
        if let Some(step) = std::env::var("RIFFO_TOUR").ok().and_then(|s| s.parse::<usize>().ok()) {
            app.ask_profile = false;
            app.start_tour();
            if step > 0 {
                if let Some(part) = app.song.as_ref().filter(|s| s.picking).map(|s| s.suggested_part) {
                    app.choose_part(part);
                }
            }
            if let Some(t) = &mut app.tour {
                t.step = step.max(t.step).min(8);
            }
        }
        app
    }

    /// Remembers what the user plays (from the first-launch question or the
    /// home screen), and points the tuner at that instrument's standard tuning.
    pub fn set_plays(&mut self, inst: Instrument) {
        let before = self.settings.plays;
        self.settings.plays = Some(inst);
        let standard = match inst {
            Instrument::Bass => Some("bass-4-standard"),
            Instrument::Ukulele => Some("ukulele-high-g"),
            Instrument::Guitar => Some("guitar-standard"),
            _ => None,
        };
        let tuner_default = |i: Option<Instrument>| match i {
            Some(Instrument::Bass) => Some("bass-4-standard"),
            Some(Instrument::Ukulele) => Some("ukulele-high-g"),
            Some(Instrument::Guitar) => Some("guitar-standard"),
            _ => None,
        };
        // Only move the tuner if it was still on the old instrument's default.
        if self.settings.tuner_tuning.is_none() || self.settings.tuner_tuning.as_deref() == tuner_default(before) {
            self.settings.tuner_tuning = standard.map(str::to_string);
        }
        self.ask_profile = false;
        self.save_settings();
    }

    pub fn save_settings(&mut self) {
        if let Some(lib) = &self.library {
            if let Err(e) = self.settings.save(&lib.settings_path()) {
                eprintln!("riffo: settings: {e}");
            }
        }
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), Instant::now()));
    }

    pub fn refresh_library(&mut self) {
        self.songs = self.library.as_ref().map(|l| l.list()).unwrap_or_default();
        let (mut parts, mut secs) = (0, 0);
        self.cards.clear();
        if let Some(lib) = &self.library {
            for s in &self.songs {
                let session = lib.load_session(&s.id);
                parts += session.parts.len();
                secs += session.parts.iter().map(|p| p.practiced_secs).sum::<u64>();
                let mut card = SongCard::default();
                if !session.parts.is_empty() {
                    if let Ok(score) = lib.load_score(&s.id) {
                        card.instruments = session
                            .parts
                            .iter()
                            .filter_map(|p| score.tracks.get(p.track))
                            .map(|t| classify(&TrackInput { tuning: t.tuning.clone(), program: t.program, is_percussion: t.percussion }))
                            .collect();
                        card.rank = session
                            .parts
                            .iter()
                            .filter(|p| p.track < score.tracks.len())
                            .map(|p| practice::rank(p, &practice::sections(session.practice_sections(&score), &score, p.track, p)))
                            .max();
                    }
                    let total: u32 = session.parts.iter().map(|p| p.progress_pct as u32).sum();
                    card.progress = Some((total / session.parts.len() as u32) as u8);
                }
                self.cards.push(card);
            }
        }
        self.totals = (self.songs.len(), parts, secs);
        let songs = self.songs.len();
        self.award(Event::Library { songs });
    }

    // ---------- gamification ----------

    /// Records a practice event and queues whatever it unlocked.
    pub fn award(&mut self, event: Event) {
        // Rank and library size only matter when they unlock something.
        let check_only = matches!(event, Event::Rank(_) | Event::Library { .. });
        let unlocks = self.progress.record(event, riffo_core::library::now_secs());
        self.progress_dirty |= !check_only || !unlocks.is_empty();
        self.unlocks.extend(unlocks);
    }

    /// Writes progress.json at most every few seconds (or now, if `force`).
    pub fn save_progress(&mut self, force: bool) {
        if self.progress_locked
            || !self.progress_dirty
            || (!force && self.progress_saved.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        let Some(lib) = &self.library else { return };
        self.progress_saved = Instant::now();
        match self.progress.save(&lib.progress_path()) {
            Ok(()) => {
                self.progress_dirty = false;
                self.progress_save_failed = false;
            }
            // Stays dirty, so it's tried again in a few seconds. Tell the user once.
            Err(e) => {
                if !self.progress_save_failed {
                    self.progress_save_failed = true;
                    self.toast(format!("Couldn't save your progress: {e}. Riffo will keep trying."));
                }
            }
        }
    }

    /// Current streak, as of today.
    pub fn streak(&self) -> practice::Streak {
        self.progress.streak(local_day_hour().0)
    }

    // ---------- opening songs ----------

    fn open(&mut self, id: Option<String>, score: Score, session: SessionState) {
        self.close_song();
        self.add_open = false;
        let score = Arc::new(score);
        let prepared = prepare(&score);
        let instruments = score
            .tracks
            .iter()
            .map(|t| classify(&TrackInput { tuning: t.tuning.clone(), program: t.program, is_percussion: t.percussion }))
            .collect::<Vec<_>>();
        let mut session = session;
        session.mix.resize(score.tracks.len(), TrackMix::default());
        session.parts.retain(|p| p.track < score.tracks.len());
        if session.default_part.is_some_and(|d| d >= score.tracks.len()) {
            session.default_part = session.parts.first().map(|p| p.track);
        }
        let pitched: Vec<usize> = (0..score.tracks.len()).filter(|&i| !score.tracks[i].percussion).collect();
        // Tracks for the instrument the user plays, if they told us.
        let plays = self.settings.plays.filter(|i| matches!(i, Instrument::Guitar | Instrument::Bass | Instrument::Ukulele));
        let mine: Vec<usize> = (0..score.tracks.len()).filter(|&i| Some(instruments[i]) == plays).collect();
        let suggested_part = if mine.is_empty() { busiest_track(&score) } else { busiest_of(&score, &mine) };
        // A song with a single instrument, or a single track of yours, doesn't need the picker.
        if session.parts.is_empty() && pitched.len() == 1 {
            session.add_part(pitched[0]);
        } else if session.parts.is_empty() && mine.len() == 1 {
            session.add_part(mine[0]);
        }
        if let Some(d) = session.default_part {
            session.selected_track = d;
        }
        if session.selected_track >= score.tracks.len() {
            session.selected_track = 0;
        }
        let picking = session.parts.is_empty();
        if session.tempo_pct == 0 {
            session.tempo_pct = 100;
        }
        if let Some(r) = session.range {
            if r.end >= score.master_bars.len() {
                session.range = None;
            }
        }
        self.player.load(score.clone());
        self.player.set_tempo_pct(session.tempo_pct);
        self.player.set_metronome(session.metronome);
        self.player.set_count_in(session.count_in);
        self.player.set_mix(session.effective_mix());
        self.player.set_loop(session.range.map(|r| (r.start, r.end)), session.looping);
        if session.position_bar > 0 && session.position_bar < score.master_bars.len() {
            self.player.seek_bar(session.position_bar);
        }
        if let (Some(lib), Some(id)) = (&self.library, &id) {
            let _ = lib.touch(id);
        }
        let finished = self.player.state().finished;
        let loops = self.player.state().loops;
        let leds = (0..score.tracks.len()).map(|i| (self.player.hits(i), -10.0)).collect();
        self.song = Some(Song {
            id,
            score,
            prepared,
            instruments,
            session,
            layout: None,
            drag_anchor: None,
            dragging: None,
            follow_system: None,
            dirty: false,
            last_save: Instant::now(),
            last_finished: finished,
            picking,
            session_secs: 0.0,
            last_tick: None,
            last_loops: loops,
            loops_this_session: 0,
            trainer_loops: 0,
            leds,
            suggested_part,
            loop_mark: 0.0,
            run: None,
            last_playing: false,
            runs_seen: finished,
            run_seeks: 0,
            bar_entry: None,
            seen_bar: usize::MAX,
            stint: None,
            editing_section: None,
        });
        self.refresh_library();
    }

    pub fn open_demo(&mut self) {
        let score = riffo_core::demo::demo_score();
        let session = SessionState { mix: vec![TrackMix::default(); score.tracks.len()], ..Default::default() };
        self.open(None, score, session);
    }

    pub fn open_from_library(&mut self, id: &str) {
        let Some(lib) = &self.library else { return };
        match lib.load_score(id) {
            Ok(score) => {
                let session = lib.load_session(id);
                self.open(Some(id.to_string()), score, session);
            }
            Err(e) => self.toast(e.to_string()),
        }
    }

    pub fn delete_song(&mut self, id: &str) {
        if let Some(lib) = &self.library {
            if let Err(e) = lib.delete(id) {
                self.toast(e.to_string());
            }
        }
        self.refresh_library();
    }

    pub fn set_archived(&mut self, id: &str, archived: bool) {
        if let Some(lib) = &self.library {
            if let Err(e) = lib.set_archived(id, archived) {
                self.toast(e.to_string());
            }
        }
        self.refresh_library();
    }

    /// Saves the practice state and returns to the home screen.
    pub fn close_song(&mut self) {
        self.end_stint(None);
        if let Some(song) = &self.song {
            let secs = song.session_secs as u32;
            self.award(Event::SessionEnd { secs });
        }
        self.save_session(true);
        self.player.stop();
        self.song = None;
        self.refresh_library();
    }

    pub fn save_session(&mut self, force: bool) {
        let bar = self.player.state().bar;
        let Some(song) = &mut self.song else { return };
        if !force && (!song.dirty || song.last_save.elapsed() < Duration::from_secs(3)) {
            return;
        }
        song.session.position_bar = bar;
        if let (Some(lib), Some(id)) = (&self.library, &song.id) {
            let _ = lib.save_session(id, &song.session);
        }
        song.dirty = false;
        song.last_save = Instant::now();
    }

    // ---------- importing ----------

    pub fn choose_file(&mut self) {
        let picked = rfd::FileDialog::new()
            .add_filter("Tabs", riffo_core::score_file::SUPPORTED_EXTENSIONS)
            .pick_file();
        if let Some(path) = picked {
            self.import_file(&path);
        }
    }

    pub fn import_file(&mut self, path: &Path) {
        self.import_file_as(path, SongKind::File, None);
    }

    fn import_file_as(&mut self, path: &Path, kind: SongKind, origin: Option<String>) {
        match riffo_formats::read_file(path) {
            Ok(score) => self.store_and_open(score, kind, origin, Some(path)),
            Err(e) => {
                self.reimport = None;
                self.toast(e.to_string());
            }
        }
    }

    /// The link a library song was imported from, if any.
    pub fn song_link(&self, id: &str) -> Option<String> {
        self.songs.iter().find(|s| s.id == id && s.kind == SongKind::Link).and_then(|s| s.origin.clone())
    }

    /// Downloads a song again from its link and swaps it in, keeping progress.
    /// Goes home so the import window can show how it's going.
    pub fn start_reimport(&mut self, id: &str) {
        let Some(url) = self.song_link(id) else {
            self.toast("This song wasn't imported from a link.");
            return;
        };
        self.close_song();
        self.page = Page::Main;
        self.link = url;
        self.reimport = Some(id.to_string());
        self.add_mode = AddMode::Link;
        self.start_link_import();
        if matches!(self.import, Import::Idle) {
            self.reimport = None;
        }
    }

    fn store_and_open(&mut self, score: Score, kind: SongKind, origin: Option<String>, original: Option<&Path>) {
        if score.tracks.is_empty() || score.master_bars.is_empty() {
            self.reimport = None;
            self.toast("This tab is empty.");
            return;
        }
        if let Some(id) = self.reimport.take() {
            self.finish_reimport(&id, score);
            return;
        }
        let Some(lib) = &self.library else {
            // No writable library: still let the user play it.
            let session = SessionState::default();
            self.open(None, score, session);
            return;
        };
        match lib.add(&score, kind, origin, original) {
            Ok(meta) => {
                let session = lib.load_session(&meta.id);
                self.open(Some(meta.id), score, session);
            }
            Err(e) => self.toast(e.to_string()),
        }
    }

    fn finish_reimport(&mut self, id: &str, score: Score) {
        let Some(lib) = &self.library else { return };
        match lib.replace_score(id, &score) {
            Ok(r) => {
                let mut note = String::from("Updated from the link. Your progress is kept.");
                if r.bars.0 != r.bars.1 {
                    note.push_str(&format!("\nThe song now has {} bars (was {}).", r.bars.1, r.bars.0));
                }
                if !r.lost_parts.is_empty() {
                    note.push_str(&format!("\nNot in the new version, progress dropped: {}.", r.lost_parts.join(", ")));
                }
                self.add_open = false;
                self.refresh_library();
                self.open_from_library(id);
                self.toast(note);
            }
            Err(e) => self.toast(format!("Couldn't update the song: {e}")),
        }
    }

    /// Saves the open song as a Guitar Pro 7/8 file the user picks.
    pub fn export_gp(&mut self) {
        let Some(song) = &self.song else { return };
        let score = song.score.clone();
        let base = match (score.artist.trim(), score.title.trim()) {
            ("", t) => t.to_string(),
            (a, t) => format!("{a} - {t}"),
        };
        let name: String = base.chars().map(|c| if r#"/\:*?"<>|"#.contains(c) { '-' } else { c }).collect();
        let name = if name.trim().is_empty() { "Song".to_string() } else { name };
        let path = match std::env::var("RIFFO_EXPORT") {
            Ok(p) if self.shot.is_some() => Some(PathBuf::from(p)),
            _ => rfd::FileDialog::new().add_filter("Guitar Pro 7/8", &["gp"]).set_file_name(format!("{name}.gp")).save_file(),
        };
        let Some(mut path) = path else { return };
        if path.extension().is_none() {
            path.set_extension("gp");
        }
        let result = riffo_formats::gp_export::write(&score).and_then(|bytes| std::fs::write(&path, bytes));
        match result {
            Ok(()) => {
                let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                self.toast(format!("Saved {file}"));
            }
            Err(e) => self.toast(format!("Couldn't save the file: {e}")),
        }
    }

    pub fn start_link_import(&mut self) {
        let url = self.link.trim().to_string();
        if url.is_empty() {
            return;
        }
        if !riffo_formats::link::is_supported_link(&url) {
            self.toast("That link isn't one riff.o can import.");
            return;
        }
        let step = Arc::new(Mutex::new("READING LINK".to_string()));
        let (tx, rx) = channel();
        let step2 = step.clone();
        let url2 = url.clone();
        std::thread::spawn(move || {
            let progress = |s: ImportStep| {
                let text = match s {
                    ImportStep::Reading => "READING LINK".to_string(),
                    ImportStep::Tracks { done, total } => format!("DOWNLOADING TRACK {} / {}", done + 1, total),
                    ImportStep::Building => "BUILDING SONG".to_string(),
                };
                if let Ok(mut g) = step2.lock() {
                    *g = text;
                }
            };
            let result = import_link(&url2, &progress).map_err(|e| e.to_string());
            let _ = tx.send(result);
        });
        self.import = Import::Running { step, rx, url };
    }

    /// Called every frame: finishes background imports and watches Downloads.
    pub fn poll_import(&mut self) {
        let mut next: Option<Import> = None;
        let mut done: Option<(Score, String)> = None;
        let mut downloaded: Option<(PathBuf, String)> = None;
        match &mut self.import {
            Import::Idle => {}
            Import::Running { rx, url, .. } => {
                if let Ok(result) = rx.try_recv() {
                    match result {
                        Ok(LinkImport::Song(score)) => {
                            done = Some((score, url.clone()));
                            next = Some(Import::Idle);
                        }
                        Ok(LinkImport::BrowserDownload { page_url, title, extensions }) => {
                            let _ = open::that(&page_url);
                            let dir = directories::UserDirs::new().and_then(|d| d.download_dir().map(Path::to_path_buf));
                            next = Some(Import::WaitingDownload {
                                url: page_url,
                                title,
                                extensions,
                                since: SystemTime::now(),
                                dir,
                                last_poll: Instant::now(),
                            });
                        }
                        Err(e) => {
                            self.message = Some((e, Instant::now()));
                            next = Some(Import::Idle);
                        }
                    }
                }
            }
            Import::WaitingDownload { url, extensions, since, dir, last_poll, .. } => {
                if last_poll.elapsed() > Duration::from_millis(800) {
                    *last_poll = Instant::now();
                    if let Some(dir) = dir {
                        if let Some(path) = newest_download(dir, extensions, *since) {
                            downloaded = Some((path, url.clone()));
                            next = Some(Import::Idle);
                        }
                    }
                }
            }
        }
        if let Some(n) = next {
            self.import = n;
        }
        let finished = done.is_some() || downloaded.is_some();
        if let Some((score, url)) = done {
            self.link.clear();
            self.store_and_open(score, SongKind::Link, Some(url), None);
        }
        if let Some((path, url)) = downloaded {
            self.link.clear();
            self.import_file_as(&path, SongKind::Link, Some(url));
        }
        // Cancelled or failed: nothing to update any more.
        if !finished && matches!(self.import, Import::Idle) {
            self.reimport = None;
        }
    }

    // ---------- player helpers ----------

    pub fn set_range(&mut self, range: Option<(usize, usize)>) {
        let Some(song) = &mut self.song else { return };
        song.session.range = range.map(|(a, b)| BarRange { start: a.min(b), end: a.max(b) });
        song.loop_mark = song.session_secs;
        let r = song.session.range.map(|r| (r.start, r.end));
        self.player.set_loop(r, song.session.looping);
        if let Some((a, _)) = r {
            let st = self.player.state();
            if !st.playing || st.bar < a || st.bar > r.unwrap().1 {
                self.player.seek_bar(a);
            }
        }
        song.dirty = true;
    }

    pub fn toggle_loop(&mut self) {
        let Some(song) = &mut self.song else { return };
        song.session.looping = !song.session.looping;
        self.player.set_loop(song.session.range.map(|r| (r.start, r.end)), song.session.looping);
        song.dirty = true;
    }

    pub fn set_tempo(&mut self, pct: i32) {
        let Some(song) = &mut self.song else { return };
        let pct = pct.clamp(25, 150) as u16;
        song.session.tempo_pct = pct;
        self.player.set_tempo_pct(pct);
        song.dirty = true;
    }

    pub fn toggle_metronome(&mut self) {
        let Some(song) = &mut self.song else { return };
        song.session.metronome = !song.session.metronome;
        self.player.set_metronome(song.session.metronome);
        song.dirty = true;
    }

    pub fn toggle_count_in(&mut self) {
        let Some(song) = &mut self.song else { return };
        song.session.count_in = !song.session.count_in;
        self.player.set_count_in(song.session.count_in);
        song.dirty = true;
    }

    pub fn play_pause(&mut self) {
        if self.player.state().playing {
            self.player.pause();
        } else {
            self.player.play();
        }
    }

    pub fn update_mix(&mut self) {
        let Some(song) = &mut self.song else { return };
        self.player.set_mix(song.session.effective_mix());
        song.dirty = true;
    }

    // ---------- parts ----------

    /// First pick: the song becomes a single-instrument project for `track`.
    pub fn choose_part(&mut self, track: usize) {
        let Some(song) = &mut self.song else { return };
        song.session.add_part(track);
        song.session.default_part = Some(track);
        song.session.selected_track = track;
        song.picking = false;
        song.layout = None;
        self.update_mix();
        self.save_session(true);
    }

    /// Makes the song multi-instrument by learning another track too.
    pub fn add_part(&mut self, track: usize) {
        let Some(song) = &mut self.song else { return };
        song.session.add_part(track);
        self.update_mix();
        self.save_session(true);
    }

    pub fn remove_part(&mut self, track: usize) {
        let Some(song) = &mut self.song else { return };
        if song.session.parts.len() > 1 {
            song.session.remove_part(track);
            self.update_mix();
            self.save_session(true);
        }
    }

    pub fn make_default(&mut self, track: usize) {
        let Some(song) = &mut self.song else { return };
        if song.session.is_part(track) {
            song.session.default_part = Some(track);
            song.dirty = true;
        }
    }

    pub fn view_track(&mut self, track: usize) {
        let Some(song) = &mut self.song else { return };
        song.session.selected_track = track;
        song.layout = None;
        song.dirty = true;
    }

    /// Shows or hides the green tint on learned bars (sheet and song map).
    pub fn toggle_done_highlight(&mut self) {
        let Some(song) = &mut self.song else { return };
        song.session.hide_done = !song.session.hide_done;
        song.dirty = true;
    }

    pub fn toggle_play_along(&mut self) {
        let Some(song) = &mut self.song else { return };
        song.session.play_along = !song.session.play_along;
        self.update_mix();
    }

    /// Focus: hide both side bars, or bring them both back.
    pub fn toggle_focus(&mut self) {
        let hide = !(self.left_collapsed && self.right_collapsed);
        self.left_collapsed = hide;
        self.right_collapsed = hide;
    }

    // ---------- learning ----------

    /// Marks `start..=end` as learned on the part on screen, or un-marks it if it already is.
    pub fn toggle_done(&mut self, start: usize, end: usize) {
        let Some(song) = &mut self.song else { return };
        let track = song.session.selected_track;
        let playing = song.score.playing_bars(track);
        let Some(part) = song.session.part_mut(track) else { return };
        // The tempo these bars were actually played at, not the slider's.
        let tempo = part.played_tempo(start, end, &playing);
        // Already marked but since played faster: update instead of unmarking.
        let upgrade = part.marked_tempo(start, end).is_some_and(|t| tempo > t);
        if part.is_range_done(start, end) && !upgrade {
            part.unmark(start, end);
            part.update_progress(&playing);
            self.save_session(true);
            return;
        }
        self.mark_learned(track, start, end, tempo);
        let pct = self.song.as_ref().and_then(|s| s.session.part(track)).map(|p| p.progress_pct).unwrap_or(0);
        if pct == 100 {
            self.toast("Every section learned. Song complete!");
        } else if tempo == 0 {
            self.toast("Marked. Play these bars through to record a tempo and earn mastery.");
        }
    }

    /// Records bars `start..=end` of `track` as learned at `tempo` (replacing
    /// what was recorded for them) and awards XP, mastery and rank.
    fn mark_learned(&mut self, track: usize, start: usize, end: usize, tempo: u16) {
        let Some(song) = &mut self.song else { return };
        let playing = song.score.playing_bars(track);
        let instrument = song.instruments.get(track).copied().unwrap_or(riffo_core::instrument::Instrument::Other);
        let song_key = song.key();
        let list = song.sections();
        let Some(part) = song.session.part_mut(track) else { return };
        part.mark_done(start, end, tempo);
        part.update_progress(&playing);
        let mut events = Vec::new();
        if tempo > 0 {
            let part = part.clone();
            events.push(Event::Learned { key: format!("{song_key}/{track}/{start}-{end}"), tempo });
            let sections = practice::sections(list, &song.score, track, &part);
            for s in sections.iter().filter(|s| s.meter == practice::Meter::Mastered && s.start <= end && s.end >= start) {
                events.push(Event::SectionMastered { key: format!("{song_key}/{track}/{}-{}", s.start, s.end), tempo: s.tempo, instrument });
            }
            events.push(Event::Rank(practice::rank(&part, &sections)));
        }
        for e in events {
            self.award(e);
        }
        self.save_session(true);
    }

    // ---------- practice log and self-rating ----------

    /// Ends the stint in progress and logs it. A clean rating marks its bars
    /// learned at the tempo of its last loop.
    pub fn end_stint(&mut self, rating: Option<Rating>) {
        let Some(song) = &mut self.song else { return };
        let Some(stint) = song.stint.take() else { return };
        let instrument = song.instruments.get(stint.track).map(|i| i.short_label()).unwrap_or("");
        let Some(entry) = stint.finish(&song.key(), &song.score.title, instrument, rating) else { return };
        if let Some(lib) = &self.library {
            if song.id.is_some() {
                if let Err(e) = history::append(&lib.history_path(), &entry) {
                    eprintln!("riffo: practice log: {e}");
                }
            }
        }
        if let Some(h) = &mut self.history {
            h.push(entry.clone());
        }
        if rating != Some(Rating::Clean) {
            return;
        }
        let tempo = entry.rated_tempo();
        let Some(part) = song.session.part(entry.track) else { return };
        let bars = if entry.start == entry.end { format!("Bar {}", entry.start + 1) } else { format!("Bars {}–{}", entry.start + 1, entry.end + 1) };
        match part.marked_tempo(entry.start, entry.end) {
            Some(t) if t >= tempo => self.toast(format!("Clean at {tempo}%. {bars} are already learned at {t}%.")),
            _ => {
                self.mark_learned(entry.track, entry.start, entry.end, tempo);
                self.toast(format!("Clean at {tempo}%: {bars} marked learned."));
            }
        }
    }

    /// The player's verdict on the loops just played.
    pub fn rate(&mut self, rating: Rating) {
        let playing = self.player.state().playing;
        if self.song.as_ref().and_then(|s| s.rateable(playing)).is_none() {
            return;
        }
        self.end_stint(Some(rating));
        if rating != Rating::Clean {
            self.toast(format!("Logged as {}.", rating.label().to_lowercase()));
        }
    }

    /// The practice log, read from disk the first time.
    pub fn history(&mut self) -> &[history::Entry] {
        if self.history.is_none() {
            self.history = Some(self.library.as_ref().map(|l| history::read(&l.history_path())).unwrap_or_default());
        }
        self.history.as_deref().unwrap_or(&[])
    }

    // ---------- sections ----------

    /// Changes the song's practice sections; `edit` gets them sorted, as shown.
    fn edit_sections(&mut self, edit: impl FnOnce(&mut Vec<NamedRange>)) {
        let Some(song) = &mut self.song else { return };
        let mut list: Vec<NamedRange> = song.sections().into_iter().map(|(name, start, end)| NamedRange { name, start, end }).collect();
        edit(&mut list);
        list.sort_by_key(|s| (s.start, s.end));
        song.session.sections = Some(list);
        song.editing_section = None;
        song.dirty = true;
        self.save_session(true);
    }

    pub fn rename_section(&mut self, index: usize, name: String) {
        let name = name.trim().to_string();
        if name.is_empty() {
            if let Some(s) = &mut self.song {
                s.editing_section = None;
            }
            return;
        }
        self.edit_sections(|list| {
            if let Some(s) = list.get_mut(index) {
                s.name = name;
            }
        });
    }

    /// Adds the A–B selection as a new section and starts naming it.
    pub fn add_section_from_range(&mut self) {
        let Some(r) = self.song.as_ref().and_then(|s| s.session.range) else { return };
        let name = if r.start == r.end { format!("Bar {}", r.start + 1) } else { format!("Bars {}–{}", r.start + 1, r.end + 1) };
        let n2 = name.clone();
        self.edit_sections(|list| list.push(NamedRange { name: n2, start: r.start, end: r.end }));
        if let Some(song) = &mut self.song {
            let index = song.sections().iter().position(|s| s.1 == r.start && s.2 == r.end && s.0 == name);
            song.editing_section = index.map(|i| (i, name));
        }
    }

    pub fn delete_section(&mut self, index: usize) {
        self.edit_sections(|list| {
            if index < list.len() {
                list.remove(index);
            }
        });
    }

    /// Back to the song's own sections (its markers, or 8-bar chunks).
    pub fn reset_sections(&mut self) {
        let Some(song) = &mut self.song else { return };
        song.session.sections = None;
        song.editing_section = None;
        song.dirty = true;
        self.save_session(true);
    }

    // ---------- speed trainer ----------

    pub fn toggle_trainer(&mut self) {
        let Some(song) = &mut self.song else { return };
        let t = &mut song.session.trainer;
        t.on = !t.on;
        song.trainer_loops = 0;
        if t.on {
            let from = t.from_pct as i32;
            if !song.session.looping {
                song.session.looping = true;
                self.player.set_loop(song.session.range.map(|r| (r.start, r.end)), true);
            }
            self.set_tempo(from);
        }
        if let Some(song) = &mut self.song {
            song.dirty = true;
        }
    }

    pub fn adjust_trainer(&mut self, field: usize, delta: i32) {
        let Some(song) = &mut self.song else { return };
        let t = &mut song.session.trainer;
        match field {
            0 => t.from_pct = (t.from_pct as i32 + delta * 5).clamp(25, 150) as u16,
            1 => t.step_pct = (t.step_pct as i32 + delta).clamp(1, 20) as u16,
            2 => t.every_loops = (t.every_loops as i32 + delta).clamp(1, 16) as u16,
            _ => t.to_pct = (t.to_pct as i32 + delta * 5).clamp(25, 150) as u16,
        }
        if t.to_pct < t.from_pct {
            t.to_pct = t.from_pct;
        }
        song.dirty = true;
    }

    /// Per-frame bookkeeping: practice time, finished loops, trainer, lights.
    pub fn tick_practice(&mut self, now_secs: f64) {
        // Practice log: moving to other bars or another track ends the stint.
        if let Some(song) = &self.song {
            let (range, whole) = stint_key(song);
            if song.stint.as_ref().is_some_and(|s| !s.is_on(song.session.selected_track, range, whole)) {
                self.end_stint(None);
            }
        }
        let state = self.player.state();
        let Some(song) = &mut self.song else { return };
        let now = Instant::now();
        let dt = song.last_tick.map(|t| (now - t).as_secs_f64()).unwrap_or(0.0).min(0.5);
        song.last_tick = Some(now);
        let viewing = song.session.selected_track;
        let mut events = Vec::new();
        if state.playing && !state.counting_in {
            song.session_secs += dt;
            // Whole seconds only, carried in session_secs' fractional part.
            let before = (song.session_secs - dt).floor();
            let after = song.session_secs.floor();
            if after > before {
                let secs = (after - before) as u32;
                let (day, hour) = local_day_hour();
                events.push(Event::Practice { secs, day, hour });
                if let Some(part) = song.session.part_mut(viewing) {
                    part.practiced_secs += secs as u64;
                    song.dirty = true;
                }
            }
        }
        let tempo = song.session.tempo_pct;

        if state.playing && !state.counting_in {
            let (range, whole) = stint_key(song);
            let stint = song.stint.get_or_insert_with(|| {
                Stint::new(riffo_core::library::now_secs(), local_day_hour().0, viewing, range, whole, tempo)
            });
            stint.played(dt, tempo);
        }

        // Run-through: the whole song from bar 1, no bar range, no pause, no jumps.
        let seeks = self.player.seeks();

        // Bars played through: credited to the part on screen at the slowest
        // tempo used while playing them. A pause or a jump mid-bar voids it.
        let mut played: Vec<(usize, u16)> = Vec::new();
        let rolling = state.playing && !state.counting_in;
        let ended = state.finished != song.runs_seen;
        let looped = state.loops != song.last_loops;
        let valid = |e: &Option<(usize, u16, u32)>| e.filter(|&(_, _, k)| k == seeks);
        if ended || looped || (rolling && state.bar != song.seen_bar) {
            if let Some((bar, t, _)) = valid(&song.bar_entry) {
                played.push((bar, t));
            }
            song.bar_entry = rolling.then_some((state.bar, tempo, seeks));
        } else if rolling {
            match &mut song.bar_entry {
                Some((bar, t, k)) if *bar == state.bar && *k == seeks => *t = (*t).min(tempo),
                _ => {
                    // Started (or jumped) here: counts only from the bar's very start.
                    let len = song.prepared.bar_len.get(state.bar).copied().unwrap_or(1);
                    song.bar_entry = (state.tick_in_bar <= len / 8).then_some((state.bar, tempo, seeks));
                }
            }
        } else {
            song.bar_entry = None;
        }
        song.seen_bar = state.bar;
        if !played.is_empty() {
            if let Some(part) = song.session.part_mut(viewing) {
                for (bar, t) in played {
                    part.record_bar(bar, t);
                }
                song.dirty = true;
            }
        }
        if state.playing && !song.last_playing {
            let whole_song = song.session.range.is_none() && !song.session.looping;
            song.run = (state.bar == 0 && whole_song).then_some(tempo);
            song.run_seeks = seeks;
        } else if !state.playing && state.finished == song.runs_seen {
            song.run = None;
        }
        if song.session.looping || song.session.range.is_some() || seeks != song.run_seeks {
            song.run = None;
        }
        if let Some(r) = &mut song.run {
            *r = (*r).min(tempo);
        }
        song.last_playing = state.playing;
        if state.finished != song.runs_seen {
            song.runs_seen = state.finished;
            if let Some(run_tempo) = song.run.take() {
                events.push(Event::RunThrough { tempo: run_tempo });
                if let Some(part) = song.session.part_mut(viewing) {
                    if run_tempo >= 100 {
                        part.full_runs += 1;
                    }
                    let part = part.clone();
                    let sections = practice::sections(song.session.practice_sections(&song.score), &song.score, viewing, &part);
                    events.push(Event::Rank(practice::rank(&part, &sections)));
                }
                song.dirty = true;
            }
        }
        let mut new_tempo = None;
        if state.loops != song.last_loops {
            let finished = state.loops.wrapping_sub(song.last_loops);
            song.last_loops = state.loops;
            song.loops_this_session += finished;
            let loop_secs = (song.session_secs - song.loop_mark) / finished.max(1) as f64;
            song.loop_mark = song.session_secs;
            for _ in 0..finished.min(16) {
                events.push(Event::Loop { tempo, secs: loop_secs });
            }
            if let Some(part) = song.session.part_mut(viewing) {
                part.loops += finished;
                part.best_loop_tempo = part.best_loop_tempo.max(tempo);
            }
            if let Some(stint) = &mut song.stint {
                stint.looped(finished, tempo);
            }
            let t = song.session.trainer;
            if t.on {
                song.trainer_loops += finished;
                if song.trainer_loops >= t.every_loops as u32 && tempo < t.to_pct {
                    song.trainer_loops = 0;
                    new_tempo = Some((tempo + t.step_pct).min(t.to_pct));
                    events.push(Event::TrainerStep);
                }
            }
            song.dirty = true;
        }
        for (i, led) in song.leds.iter_mut().enumerate() {
            let hits = self.player.hits(i);
            if hits != led.0 {
                led.0 = hits;
                led.1 = now_secs;
            }
        }
        for e in events {
            self.award(e);
        }
        if let Some(tempo) = new_tempo {
            self.set_tempo(tempo as i32);
            if let Some(song) = &self.song {
                if tempo >= song.session.trainer.to_pct {
                    self.toast(format!("Target tempo reached: {tempo}%"));
                }
            }
        }
    }

    // ---------- sound set ----------

    pub fn choose_sound_set(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("SoundFont", &["sf2"]).pick_file() else { return };
        match riffo_audio::sound_font_from_file(&path) {
            Ok(sf) => {
                self.player.set_sound_font(sf);
                let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Custom").to_string();
                if let Some(lib) = &self.library {
                    let dest = sound_set_path(lib);
                    if let Some(dir) = dest.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let _ = std::fs::copy(&path, &dest);
                    let _ = std::fs::write(dest.with_extension("name"), &name);
                }
                self.toast(format!("Sound set: {name}"));
                self.sound_set = Some(name);
            }
            Err(e) => self.toast(e),
        }
    }

    pub fn reset_sound_set(&mut self) {
        if let Some(lib) = &self.library {
            let p = sound_set_path(lib);
            let _ = std::fs::remove_file(&p);
            let _ = std::fs::remove_file(p.with_extension("name"));
        }
        if let Ok(sf) = riffo_audio::sound_font() {
            self.player.set_sound_font(sf);
        }
        self.sound_set = None;
        self.toast("Sound set: built-in");
    }
}

/// The bars a stint is about: the A–B selection, or the whole song.
fn stint_key(song: &Song) -> ((usize, usize), bool) {
    match song.session.range {
        Some(r) => ((r.start, r.end), false),
        None => ((0, song.score.master_bars.len().saturating_sub(1)), true),
    }
}

/// Today's local day number and the local hour, for streaks and badges.
pub fn local_day_hour() -> (i32, u32) {
    use chrono::{Datelike, Timelike};
    let now = chrono::Local::now();
    (now.date_naive().num_days_from_ce(), now.hour())
}

/// Where a custom sound set is kept (next to the library).
fn sound_set_path(lib: &Library) -> PathBuf {
    lib.root().parent().unwrap_or(lib.root()).join("sounds").join("custom.sf2")
}

fn read_sound_set_name(lib: &Library) -> String {
    std::fs::read_to_string(sound_set_path(lib).with_extension("name")).unwrap_or_else(|_| "Custom".into())
}

pub fn note_count(track: &Track) -> usize {
    track.bars.iter().flat_map(|b| &b.voices).flat_map(|v| &v.beats).map(|b| b.notes.len()).sum()
}

/// The pitched track with the most notes: suggested in the part picker.
/// The track among `tracks` with the most notes.
fn busiest_of(score: &Score, tracks: &[usize]) -> usize {
    tracks
        .iter()
        .copied()
        .max_by_key(|&i| {
            let notes: usize = score.tracks[i].bars.iter().flat_map(|b| &b.voices).flat_map(|v| &v.beats).map(|b| b.notes.len()).sum();
            (notes, std::cmp::Reverse(i))
        })
        .unwrap_or(0)
}

fn busiest_track(score: &Score) -> usize {
    score
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.percussion)
        .max_by_key(|(i, t)| {
            let notes: usize = t.bars.iter().flat_map(|b| &b.voices).flat_map(|v| &v.beats).map(|b| b.notes.len()).sum();
            (notes, std::cmp::Reverse(*i))
        })
        .map(|(i, _)| i)
        .unwrap_or(0)
}

/// The newest finished download with one of `extensions` that appeared after `since`.
fn newest_download(dir: &Path, extensions: &[String], since: SystemTime) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
        if !extensions.contains(&ext) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let modified = meta.modified().ok()?;
        let created = meta.created().unwrap_or(modified);
        let newest = modified.max(created);
        // Ignore files still being written (changed in the last second).
        let settled = SystemTime::now().duration_since(modified).map(|d| d > Duration::from_millis(900)).unwrap_or(false);
        if newest + Duration::from_secs(2) >= since && settled && meta.len() > 0
            && best.as_ref().is_none_or(|(t, _)| newest > *t) {
                best = Some((newest, path));
            }
    }
    best.map(|(_, p)| p)
}

impl eframe::App for RiffoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let started = Instant::now();
        self.frame += 1;
        let ctx = ui.ctx().clone();
        self.poll_import();

        // Files dropped on the window
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if let Some(path) = dropped.first() {
            self.import_file(path);
        }

        // The window has no title bar (main.rs): this strip holds the traffic
        // lights on macOS and lets the window be dragged and double-click zoomed.
        egui::Panel::top("titlebar")
            .exact_size(28.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(if self.song.is_some() { theme::PANEL } else { theme::BG }))
            .show(ui, |ui| {
                let resp = ui.interact(ui.max_rect(), ui.scope_id().with("drag"), egui::Sense::click_and_drag());
                if resp.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if resp.double_clicked() {
                    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
                }
            });

        if self.song.is_some() {
            self.tick_practice(ctx.input(|i| i.time));
            if self.player.state().playing {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        // T opens and closes the tuner from anywhere (unless typing).
        if ctx.input(|i| i.key_pressed(egui::Key::T) && i.modifiers.is_none()) && !ctx.egui_wants_keyboard_input() {
            self.toggle_tuner();
        }
        match self.page {
            Page::Tuner => crate::tuner_ui::show(self, ui),
            Page::Progress(tab) => crate::progress_ui::show(self, ui, tab),
            Page::Main if self.song.is_some() => crate::player_ui::show(self, ui),
            Page::Main => crate::home::show(self, ui),
        }
        // Leaving the demo (← Home) ends the tour.
        if self.tour.is_some() && self.song.is_none() {
            self.end_tour(false);
        }

        if let Some((text, at)) = &self.message {
            // Longer messages stay up longer (about 15 characters a second).
            let secs = (text.chars().count() as u64 / 15).max(6);
            if at.elapsed() > Duration::from_secs(secs) {
                self.message = None;
            } else {
                let text = text.clone();
                egui::Area::new(egui::Id::unique("riffo-toast"))
                    .order(egui::Order::Tooltip).anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -100.0))
                    .show(&ctx, |ui| {
                        egui::Frame::new()
                            .fill(theme::RAISED)
                            .stroke(egui::Stroke::new(1.0, theme::ACCENT))
                            .corner_radius(2)
                            .inner_margin(egui::Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(text).font(theme::mono(11.0)).color(theme::INK));
                            });
                    });
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }

        crate::badges::unlock_toast(self, &ctx);

        if !matches!(self.import, Import::Idle) {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.save_session(false);
        self.save_progress(false);
        crate::handle_screenshot(self, &ctx);
        // RIFFO_PROFILE prints how long building each frame took.
        if std::env::var_os("RIFFO_PROFILE").is_some() && self.frame.is_multiple_of(30) {
            eprintln!("frame {} ui {:.2} ms", self.frame, started.elapsed().as_secs_f64() * 1000.0);
        }
    }

    fn on_exit(&mut self) {
        self.end_stint(None);
        if let Some(song) = &self.song {
            let secs = song.session_secs as u32;
            self.award(Event::SessionEnd { secs });
        }
        self.save_session(true);
        self.save_progress(true);
    }
}
