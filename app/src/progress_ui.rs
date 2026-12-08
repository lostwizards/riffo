//! The progress page: practice time per day, the practice log, per-song
//! progress (bar timeline, sections, tempo over time) and badges.

use crate::app::{local_day_hour, Page, ProgressTab, RiffoApp};
use crate::theme::*;
use egui::{pos2, vec2, Align, Align2, Color32, Key, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use riffo_core::history::{self, Entry, Rating};
use riffo_core::library::SessionState;
use riffo_core::practice::{self, Meter, DAY_MIN_SECS};
use riffo_core::score::Score;
use std::sync::Arc;

type Action = Box<dyn FnOnce(&mut RiffoApp)>;

/// What the page remembers between frames.
#[derive(Default)]
pub struct ProgressView {
    /// Song shown on the Songs tab (library id).
    pub song: Option<String>,
    pub track: Option<usize>,
    /// Section whose tempo chart is shown; None = the whole part.
    pub section: Option<(usize, usize)>,
    /// The selected song's score and session, read from the library.
    loaded: Option<(String, Arc<Score>, SessionState)>,
}

pub fn show(app: &mut RiffoApp, ui: &mut Ui, tab: ProgressTab) {
    let mut actions: Vec<Action> = Vec::new();
    if ui.input(|i| i.key_pressed(Key::Escape)) && !ui.ctx().egui_wants_keyboard_input() {
        app.page = Page::Main;
        return;
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(32, 18)))
        .show(ui, |ui| {
            header(app, ui, tab, &mut actions);
            ui.add_space(18.0);
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(1400.0));
                match tab {
                    ProgressTab::Overview => overview(app, ui, &mut actions),
                    ProgressTab::Songs => songs(app, ui, &mut actions),
                    ProgressTab::Badges => {
                        crate::badges::stats_strip(app, ui);
                        ui.add_space(18.0);
                        crate::badges::badge_grid(app, ui);
                    }
                }
                ui.add_space(30.0);
            });
        });
    for a in actions {
        a(app);
    }
}

fn header(app: &RiffoApp, ui: &mut Ui, tab: ProgressTab, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let back = if app.song.is_some() { "← Back to song" } else { "← Home" };
        if key(ui, back, false, true).on_hover_text("Esc").clicked() {
            actions.push(Box::new(|a| a.page = Page::Main));
        }
        ui.label(RichText::new("Progress").font(sans(24.0)).color(INK));
        ui.add_space(20.0);
        for (t, label) in [(ProgressTab::Overview, "Overview"), (ProgressTab::Songs, "Songs"), (ProgressTab::Badges, "Badges")] {
            if tab_button(ui, label, tab == t).clicked() {
                actions.push(Box::new(move |a| a.page = Page::Progress(t)));
            }
        }
    });
    let r = ui.available_rect_before_wrap();
    ui.painter().line_segment([pos2(r.left(), r.top() + 6.0), pos2(r.right(), r.top() + 6.0)], Stroke::new(1.0, LINE));
}

fn tab_button(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let g = ui.painter().layout_no_wrap(label.to_string(), sans(17.0), INK);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x, 34.0), Sense::click());
    let hot = resp.hovered();
    let p = ui.painter();
    p.galley(pos2(rect.left(), rect.top() + 4.0), g, if selected || hot { INK } else { MID });
    if selected {
        p.line_segment([pos2(rect.left(), rect.bottom()), pos2(rect.right(), rect.bottom())], Stroke::new(2.0, ACCENT));
    }
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

// ---------- overview ----------

fn overview(app: &mut RiffoApp, ui: &mut Ui, actions: &mut Vec<Action>) {
    crate::badges::stats_strip(app, ui);
    ui.add_space(22.0);
    continue_cards(app, ui, actions);
    ui.add_space(22.0);

    let today = local_day_hour().0;
    let sum = |from: i32| app.progress.days.range(from..=today).map(|(_, s)| *s as u64).sum::<u64>();
    let all: u64 = app.progress.days.values().map(|s| *s as u64).sum();
    let totals = format!("7 DAYS {}  ·  30 DAYS {}  ·  ALL TIME {}", hm(sum(today - 6)), hm(sum(today - 29)), hm(all));
    label_row(ui, "Practice time · last 30 days", &totals);
    ui.add_space(8.0);
    minutes_chart(ui, &app.progress.days, today, 30);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        legend_box(ui, ACCENT, "COUNTS FOR THE STREAK (5 MIN+)");
        ui.add_space(14.0);
        legend_box(ui, MID, "LESS THAN 5 MIN");
    });
    ui.add_space(24.0);

    let entries: Vec<Entry> = app.history().iter().rev().take(25).cloned().collect();
    let count = app.history().len();
    label_row(ui, "Recent practice", &format!("{count} LOGGED"));
    ui.add_space(6.0);
    log_table(ui, &entries, today, actions);
}

/// "Continue where you left off": the songs opened most recently.
fn continue_cards(app: &RiffoApp, ui: &mut Ui, actions: &mut Vec<Action>) {
    let mut recent: Vec<usize> = (0..app.songs.len()).filter(|&i| !app.songs[i].archived).collect();
    recent.sort_by_key(|&i| std::cmp::Reverse(app.songs[i].last_opened_at));
    let open_id = app.song.as_ref().and_then(|s| s.id.clone());
    if let Some(id) = &open_id {
        if let Some(k) = recent.iter().position(|&i| &app.songs[i].id == id) {
            let i = recent.remove(k);
            recent.insert(0, i);
        }
    }
    recent.truncate(3);
    if recent.is_empty() {
        return;
    }
    panel_label(ui, "Continue where you left off");
    ui.add_space(6.0);
    let gap = 12.0;
    let w = ((ui.available_width() - gap * 2.0) / 3.0).floor();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for i in recent {
            let meta = &app.songs[i];
            let card = app.cards.get(i).cloned().unwrap_or_default();
            let (r, resp) = ui.allocate_exact_size(vec2(w, 64.0), Sense::click());
            let hot = resp.hovered();
            let p = ui.painter();
            p.rect_filled(r, 2.0, if hot { PANEL_2 } else { PANEL });
            p.rect_stroke(r, 2.0, Stroke::new(1.0, if hot { MID } else { LINE }), StrokeKind::Inside);
            let is_open = open_id.as_deref() == Some(meta.id.as_str());
            let max = ((w - 110.0) / 8.0) as usize;
            p.text(r.left_top() + vec2(14.0, 12.0), Align2::LEFT_TOP, elide(&meta.title, max), sans(15.0), INK);
            let sub = if is_open { "OPEN NOW".to_string() } else { last_opened(meta.last_opened_at) };
            p.text(r.left_bottom() + vec2(14.0, -12.0), Align2::LEFT_BOTTOM, sub, mono(9.0), if is_open { ACCENT } else { MID });
            if let Some(pct) = card.progress {
                p.text(r.right_center() - vec2(58.0, 0.0), Align2::RIGHT_CENTER, format!("{pct}%"), mono(15.0), if pct == 100 { DONE } else { INK });
            }
            if let Some(rank) = card.rank {
                crate::badges::rank_tag(p, Rect::from_center_size(r.right_center() - vec2(30.0, 0.0), vec2(30.0, 30.0)), rank, false);
            }
            if hot {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                let id = meta.id.clone();
                actions.push(Box::new(move |a| {
                    a.page = Page::Main;
                    if a.song.as_ref().and_then(|s| s.id.as_deref()) != Some(id.as_str()) {
                        a.open_from_library(&id);
                    }
                }));
            }
        }
    });
}

/// Minutes practised per day, as bars, ending today.
fn minutes_chart(ui: &mut Ui, days: &std::collections::BTreeMap<i32, u32>, today: i32, n: i32) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 170.0), Sense::hover());
    let p = ui.painter().clone();
    lcd_panel(&p, area);
    let plot = Rect::from_min_max(area.min + vec2(46.0, 14.0), area.max - vec2(14.0, 26.0));
    let mins: Vec<f32> = (0..n).map(|k| days.get(&(today - n + 1 + k)).copied().unwrap_or(0) as f32 / 60.0).collect();
    let top = nice_max(mins.iter().copied().fold(0.0, f32::max).max(10.0));
    for frac in [0.0, 0.5, 1.0] {
        let y = plot.bottom() - plot.height() * frac;
        p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0, if frac == 0.0 { LCD_DIM } else { PANEL_2 }));
        p.text(pos2(plot.left() - 8.0, y), Align2::RIGHT_CENTER, format!("{}M", (top * frac).round()), mono(8.5), LCD_DIM);
    }
    // The 5-minute line that makes a day count.
    let y5 = plot.bottom() - plot.height() * (DAY_MIN_SECS as f32 / 60.0 / top);
    dashed(&p, pos2(plot.left(), y5), pos2(plot.right(), y5), Color32::from_rgba_unmultiplied(0xFF, 0x4F, 0x00, 70));
    let slot = plot.width() / n as f32;
    let bw = (slot - 3.0).max(2.0);
    for (k, m) in mins.iter().enumerate() {
        let day = today - n + 1 + k as i32;
        let x = plot.left() + k as f32 * slot + (slot - bw) / 2.0;
        let h = (plot.height() * (m / top)).max(if *m > 0.0 { 2.0 } else { 0.0 });
        let bar = Rect::from_min_max(pos2(x, plot.bottom() - h), pos2(x + bw, plot.bottom()));
        let color = if *m * 60.0 >= DAY_MIN_SECS as f32 { ACCENT } else { MID };
        p.rect_filled(bar, 1.0, color);
        if day == today {
            p.rect_stroke(Rect::from_min_max(pos2(x - 1.0, plot.top()), pos2(x + bw + 1.0, plot.bottom())), 1.0, Stroke::new(1.0, LCD_DIM), StrokeKind::Outside);
        }
        let hover = Rect::from_min_max(pos2(x, plot.top()), pos2(x + bw, plot.bottom()));
        ui.interact(hover, ui.scope_id().with(("min-day", day)), Sense::hover()).on_hover_text(format!("{}: {} min", date_text(day), m.round()));
        if (today - day) % 7 == 0 {
            let label = if day == today { "TODAY".to_string() } else { date_text(day) };
            p.text(pos2(x + bw / 2.0, plot.bottom() + 7.0), Align2::CENTER_TOP, label, mono(8.5), LCD_DIM);
        }
    }
}

/// The newest entries of the practice log. Click a row to practise those bars again.
fn log_table(ui: &mut Ui, entries: &[Entry], today: i32, actions: &mut Vec<Action>) {
    if entries.is_empty() {
        ui.label(RichText::new("Nothing logged yet. Every stretch of practice on a song shows up here.").font(sans(13.5)).color(DIM));
        return;
    }
    let w = ui.available_width();
    // Column starts as fractions of the width.
    let cols: [(&str, f32); 8] =
        [("WHEN", 0.0), ("SONG", 0.12), ("PART", 0.40), ("BARS", 0.47), ("TEMPO", 0.60), ("LOOPS", 0.71), ("TIME", 0.79), ("RATING", 0.88)];
    let (head, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    for (label, x) in cols {
        ui.painter().text(pos2(head.left() + 12.0 + x * w, head.center().y), Align2::LEFT_CENTER, label, mono(8.5), MID);
    }
    ui.spacing_mut().item_spacing.y = 2.0;
    for e in entries {
        let (r, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
        let clickable = e.song != "demo";
        let hot = clickable && resp.hovered();
        let p = ui.painter();
        p.rect_filled(r, 2.0, if hot { PANEL_2 } else { PANEL });
        let x = |k: usize| r.left() + 12.0 + cols[k].1 * w;
        let y = r.center().y;
        p.text(pos2(x(0), y), Align2::LEFT_CENTER, when_text(e, today), mono(10.0), MID);
        p.text(pos2(x(1), y), Align2::LEFT_CENTER, elide(&e.title, ((cols[2].1 - cols[1].1) * w / 7.5) as usize), sans(13.0), INK);
        p.text(pos2(x(2), y), Align2::LEFT_CENTER, &e.instrument, mono(10.0), MID);
        let bars = if e.whole_song { "WHOLE SONG".to_string() } else { format!("{:03}–{:03}", e.start + 1, e.end + 1) };
        p.text(pos2(x(3), y), Align2::LEFT_CENTER, bars, mono(10.5), INK);
        let tempo = if e.tempo_min == e.tempo_max { format!("{}%", e.tempo_max) } else { format!("{}–{}%", e.tempo_min, e.tempo_max) };
        p.text(pos2(x(4), y), Align2::LEFT_CENTER, tempo, mono(10.5), INK);
        p.text(pos2(x(5), y), Align2::LEFT_CENTER, if e.loops > 0 { e.loops.to_string() } else { "—".into() }, mono(10.5), INK);
        p.text(pos2(x(6), y), Align2::LEFT_CENTER, ms(e.secs), mono(10.5), INK);
        match e.rating {
            Some(rating) => rating_chip(p, pos2(x(7), y), rating),
            None => {
                p.text(pos2(x(7), y), Align2::LEFT_CENTER, "—", mono(10.5), DIM);
            }
        }
        if hot {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if clickable && resp.on_hover_text("Practise these bars again").clicked() {
            let e = e.clone();
            actions.push(Box::new(move |a| practise_again(a, &e)));
        }
    }
}

/// Opens the song of a log entry on its part, with its bars looping.
fn practise_again(app: &mut RiffoApp, e: &Entry) {
    app.page = Page::Main;
    if app.song.as_ref().and_then(|s| s.id.as_deref()) != Some(e.song.as_str()) {
        app.open_from_library(&e.song);
    }
    let Some(song) = &app.song else { return };
    if song.id.as_deref() != Some(e.song.as_str()) || e.track >= song.score.tracks.len() {
        return;
    }
    let bars = song.score.master_bars.len();
    app.view_track(e.track);
    if e.whole_song {
        app.set_range(None);
    } else if e.end < bars {
        if let Some(s) = &mut app.song {
            s.session.looping = true;
        }
        app.set_range(Some((e.start, e.end)));
    }
}

// ---------- songs ----------

fn songs(app: &mut RiffoApp, ui: &mut Ui, actions: &mut Vec<Action>) {
    // Songs with at least one part being learned.
    let list: Vec<usize> = (0..app.songs.len()).filter(|&i| app.cards.get(i).is_some_and(|c| c.progress.is_some())).collect();
    if list.is_empty() {
        ui.label(RichText::new("No songs with a part to learn yet. Open a song and pick the part you're learning.").font(sans(14.0)).color(DIM));
        return;
    }
    // Default: the open song, else the most recent one.
    let open_id = app.song.as_ref().and_then(|s| s.id.clone());
    let selected = app
        .progress_view
        .song
        .clone()
        .filter(|id| list.iter().any(|&i| &app.songs[i].id == id))
        .or_else(|| open_id.clone().filter(|id| list.iter().any(|&i| &app.songs[i].id == id)))
        .unwrap_or_else(|| list.iter().max_by_key(|&&i| app.songs[i].last_opened_at).map(|&i| app.songs[i].id.clone()).unwrap_or_default());
    if app.progress_view.song.as_deref() != Some(selected.as_str()) {
        app.progress_view.song = Some(selected.clone());
        app.progress_view.track = None;
        app.progress_view.section = None;
    }

    // The song's score and session: live if it's open, else from the library.
    let data: Option<(Arc<Score>, SessionState)> = match &app.song {
        Some(s) if s.id.as_deref() == Some(selected.as_str()) => Some((s.score.clone(), s.session.clone())),
        _ => {
            let stale = app.progress_view.loaded.as_ref().is_none_or(|l| l.0 != selected);
            if stale {
                app.progress_view.loaded = app.library.as_ref().and_then(|lib| {
                    let score = lib.load_score(&selected).ok()?;
                    Some((selected.clone(), Arc::new(score), lib.load_session(&selected)))
                });
            }
            app.progress_view.loaded.as_ref().map(|l| (l.1.clone(), l.2.clone()))
        }
    };
    let history: Vec<Entry> = app.history().iter().filter(|e| e.song == selected).cloned().collect();

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 24.0;
        ui.vertical(|ui| {
            ui.set_width(260.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            for &i in &list {
                let meta = &app.songs[i];
                let card = app.cards.get(i).cloned().unwrap_or_default();
                let is_sel = meta.id == selected;
                let (r, resp) = ui.allocate_exact_size(vec2(260.0, 46.0), Sense::click());
                let hot = resp.hovered();
                let p = ui.painter();
                p.rect_filled(r, 2.0, if is_sel || hot { PANEL_2 } else { PANEL });
                if is_sel {
                    p.rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, ACCENT);
                }
                p.text(r.left_top() + vec2(14.0, 8.0), Align2::LEFT_TOP, elide(&meta.title, 24), sans(13.5), INK);
                let artist = if meta.artist.is_empty() { " ".to_string() } else { meta.artist.to_uppercase() };
                p.text(r.left_bottom() + vec2(14.0, -8.0), Align2::LEFT_BOTTOM, elide(&artist, 28), mono(8.5), MID);
                if let Some(pct) = card.progress {
                    p.text(r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, format!("{pct}%"), mono(11.0), if pct == 100 { DONE } else { INK });
                }
                if hot {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    let id = meta.id.clone();
                    actions.push(Box::new(move |a| {
                        a.progress_view.song = Some(id);
                        a.progress_view.track = None;
                        a.progress_view.section = None;
                    }));
                }
            }
        });
        ui.vertical(|ui| match &data {
            Some((score, session)) => song_detail(app, ui, &selected, score, session, &history, actions),
            None => {
                ui.label(RichText::new("This song couldn't be read from the library.").font(sans(14.0)).color(DIM));
            }
        });
    });
}

fn song_detail(app: &RiffoApp, ui: &mut Ui, id: &str, score: &Score, session: &SessionState, history: &[Entry], actions: &mut Vec<Action>) {
    let view = &app.progress_view;
    let parts: Vec<usize> = session.parts.iter().map(|p| p.track).filter(|&t| t < score.tracks.len()).collect();
    let Some(&first) = parts.first() else { return };
    let track = view.track.filter(|t| parts.contains(t)).or(session.default_part.filter(|t| parts.contains(t))).unwrap_or(first);
    let Some(part) = session.part(track) else { return };
    let list = session.practice_sections(score);
    let sections = practice::sections(list, score, track, part);
    let rank = practice::rank(part, &sections);
    let part_log: Vec<&Entry> = history.iter().filter(|e| e.track == track).collect();

    // Title, parts
    ui.label(RichText::new(&score.title).font(sans(22.0)).color(INK));
    if !score.artist.is_empty() {
        ui.label(RichText::new(score.artist.to_uppercase()).font(mono(10.0)).color(MID));
    }
    ui.add_space(10.0);
    if parts.len() > 1 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for &t in &parts {
                let inst = riffo_core::instrument::classify(&riffo_core::instrument::TrackInput {
                    tuning: score.tracks[t].tuning.clone(),
                    program: score.tracks[t].program,
                    is_percussion: score.tracks[t].percussion,
                });
                let text = format!("{} {}", inst.short_label(), elide(&score.tracks[t].name, 18));
                if key(ui, &text, t == track, true).clicked() {
                    actions.push(Box::new(move |a| {
                        a.progress_view.track = Some(t);
                        a.progress_view.section = None;
                    }));
                }
            }
        });
        ui.add_space(10.0);
    }

    // Stats
    let (lcd, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
    let p = ui.painter().clone();
    lcd_panel(&p, lcd);
    let last = part_log.iter().map(|e| e.day).max();
    let today = local_day_hour().0;
    let cells = [
        ("PROGRESS", format!("{}%", part.progress_pct)),
        ("PRACTICED", hm(part.practiced_secs)),
        ("LOOPS", part.loops.to_string()),
        ("SESSIONS", part_log.len().to_string()),
        ("LAST PRACTICED", last.map(|d| day_ago(d, today)).unwrap_or_else(|| "—".into())),
    ];
    let cw = (lcd.width() - 60.0) / cells.len() as f32;
    for (i, (label, value)) in cells.iter().enumerate() {
        let x = lcd.left() + i as f32 * cw;
        if i > 0 {
            p.line_segment([pos2(x, lcd.top() + 8.0), pos2(x, lcd.bottom() - 8.0)], Stroke::new(1.0, LCD_DIM));
        }
        p.text(pos2(x + 12.0, lcd.top() + 8.0), Align2::LEFT_TOP, *label, mono(8.5), ACCENT);
        p.text(pos2(x + 12.0, lcd.top() + 22.0), Align2::LEFT_TOP, value, mono(17.0), INK);
    }
    crate::badges::rank_tag(&p, Rect::from_center_size(lcd.right_center() - vec2(30.0, 0.0), vec2(36.0, 36.0)), rank, false);
    ui.add_space(20.0);

    // Bar by bar
    label_row(ui, "Bar by bar", "COLOUR = TEMPO LEARNED AT");
    ui.add_space(6.0);
    bar_timeline(ui, score, session, track, part);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        gradient_legend(ui);
        ui.add_space(14.0);
        legend_box(ui, RAISED, "NOT LEARNED YET");
        ui.add_space(14.0);
        legend_box(ui, PANEL_2, "NOTHING TO PLAY");
    });
    ui.add_space(22.0);

    // Sections and the tempo chart
    let selected = view.section.filter(|(a, b)| sections.iter().any(|s| s.start == *a && s.end == *b));
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        ui.vertical(|ui| {
            ui.set_width(320.0);
            panel_label(ui, "Sections");
            ui.spacing_mut().item_spacing.y = 2.0;
            let whole = section_row(ui, "Whole part", None, 0, part_log.len(), selected.is_none());
            if whole.clicked() {
                actions.push(Box::new(|a| a.progress_view.section = None));
            }
            for s in &sections {
                let n = part_log.iter().filter(|e| !e.whole_song && e.overlaps(s.start, s.end)).count();
                let is_sel = selected == Some((s.start, s.end));
                let resp = section_row(ui, &s.name, Some(s.meter), s.tempo, n, is_sel).on_hover_text(format!("Bars {}–{}", s.start + 1, s.end + 1));
                if resp.clicked() {
                    let key = (s.start, s.end);
                    actions.push(Box::new(move |a| a.progress_view.section = Some(key)));
                }
            }
        });
        ui.vertical(|ui| {
            let (a, b, name) = match selected {
                Some((a, b)) => (a, b, sections.iter().find(|s| s.start == a && s.end == b).map(|s| s.name.clone()).unwrap_or_default()),
                None => (0, score.master_bars.len().saturating_sub(1), "Whole part".to_string()),
            };
            panel_label(ui, &format!("Tempo over time · {name}"));
            ui.add_space(6.0);
            // A section's chart shows the loops on it; whole-song plays only on the whole part's.
            let points: Vec<&Entry> = part_log.iter().copied().filter(|e| e.overlaps(a, b) && (selected.is_none() || !e.whole_song)).collect();
            let all: Vec<Entry> = history.to_vec();
            let best = if selected.is_some() { history::best_clean_over_time(&all, id, track, a, b) } else { Vec::new() };
            tempo_chart(ui, &points, &best, today);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for r in Rating::ALL {
                    legend_dot(ui, rating_color(r), r.label());
                    ui.add_space(10.0);
                }
                legend_dot(ui, MID, "NOT RATED");
                if selected.is_some() {
                    ui.add_space(10.0);
                    legend_box(ui, DONE, "BEST CLEAN");
                }
            });
        });
    });
}

/// One cell per bar, coloured by the tempo it was learned at, with the
/// section names above.
fn bar_timeline(ui: &mut Ui, score: &Score, session: &SessionState, track: usize, part: &riffo_core::library::Part) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
    let p = ui.painter().clone();
    let n = score.master_bars.len().max(1);
    let cells = Rect::from_min_max(pos2(area.left(), area.top() + 18.0), area.max);
    let cw = cells.width() / n as f32;
    let playing = score.playing_bars(track);
    let mut last_label_end = f32::MIN;
    for (k, (name, a, b)) in session.marker_sections(score).iter().enumerate() {
        let x0 = cells.left() + *a as f32 * cw;
        let x1 = cells.left() + (*b + 1) as f32 * cw;
        if k % 2 == 0 {
            p.rect_filled(Rect::from_min_max(pos2(x0, cells.top()), pos2(x1, cells.bottom())), 0.0, PANEL);
        }
        p.line_segment([pos2(x0, area.top() + 2.0), pos2(x0, cells.bottom())], Stroke::new(1.0, LINE));
        // Names fit their band (about 6 px a character), or are left out.
        let fits = ((x1 - x0 - 8.0) / 6.0) as usize;
        if x0 > last_label_end + 4.0 && fits >= 3 {
            let g = p.layout_no_wrap(elide(name, fits.min(18)).to_uppercase(), mono(9.5), MID);
            last_label_end = x0 + 4.0 + g.size().x;
            p.galley(pos2(x0 + 4.0, area.top() + 2.0), g, MID);
        }
    }
    for i in 0..n {
        let x = cells.left() + i as f32 * cw;
        let r = Rect::from_min_max(pos2(x + 0.5, cells.top() + 4.0), pos2(x + cw - 0.5, cells.bottom()));
        let plays = playing.get(i).copied().unwrap_or(false);
        let color = match part.done.iter().find(|d| i >= d.start && i <= d.end) {
            Some(d) if d.tempo_pct > 0 => tempo_color(d.tempo_pct),
            Some(_) => MID,
            None if plays => RAISED,
            None => PANEL_2,
        };
        p.rect_filled(r, 0.0, color);
        let tip = match part.done.iter().find(|d| i >= d.start && i <= d.end) {
            Some(d) if d.tempo_pct > 0 => format!("Bar {}: learned at {}%", i + 1, d.tempo_pct),
            Some(_) => format!("Bar {}: marked, not played through", i + 1),
            None if plays => format!("Bar {}: not learned yet", i + 1),
            None => format!("Bar {}: nothing to play", i + 1),
        };
        ui.interact(r, ui.scope_id().with(("tl-bar", i)), Sense::hover()).on_hover_text(tip);
    }
}

fn section_row(ui: &mut Ui, name: &str, meter: Option<Meter>, tempo: u16, sessions: usize, selected: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let hot = resp.hovered();
    let p = ui.painter();
    p.rect_filled(r, 2.0, if selected || hot { PANEL_2 } else { PANEL });
    if selected {
        p.rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, ACCENT);
    }
    let mut x = r.left() + 12.0;
    if let Some(m) = meter {
        crate::badges::meter(p, pos2(x + 6.0, r.center().y), 6.0, m);
        x += 20.0;
    }
    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, elide(name, 22), sans(13.0), INK);
    let right = format!("{}{}", if tempo > 0 { format!("{tempo}%  ·  ") } else { String::new() }, plural(sessions, "SESSION"));
    p.text(r.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, right, mono(9.5), if tempo >= 100 { DONE } else { MID });
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Every logged stint on these bars as a dot (coloured by its rating), and
/// the best clean tempo as a rising line.
fn tempo_chart(ui: &mut Ui, points: &[&Entry], best: &[(i32, u16)], today: i32) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 220.0), Sense::hover());
    let p = ui.painter().clone();
    lcd_panel(&p, area);
    let plot = Rect::from_min_max(area.min + vec2(46.0, 14.0), area.max - vec2(16.0, 26.0));
    if points.is_empty() {
        p.text(area.center(), Align2::CENTER_CENTER, "NO PRACTICE LOGGED HERE YET", mono(10.0), LCD_DIM);
        p.text(area.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, "Loop these bars, then rate how it went.", sans(12.0), LCD_DIM);
        return;
    }
    let first = points.iter().map(|e| e.day).min().unwrap_or(today).min(today - 13);
    let span = (today - first).max(1) as f32;
    let top_tempo = points.iter().map(|e| e.tempo_max).max().unwrap_or(100).max(100);
    let (lo, hi) = (25.0, if top_tempo > 100 { 150.0 } else { 100.0 } + 5.0);
    let to_y = |t: f32| plot.bottom() - plot.height() * ((t - lo) / (hi - lo)).clamp(0.0, 1.0);
    let to_x = |d: i32, frac: f32| plot.left() + plot.width() * (((d - first) as f32 + frac) / (span + 1.0));
    for t in [25.0, 50.0, 75.0, 100.0, 125.0, 150.0].into_iter().filter(|t| *t <= hi) {
        let y = to_y(t);
        p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0, PANEL_2));
        p.text(pos2(plot.left() - 8.0, y), Align2::RIGHT_CENTER, format!("{t}%"), mono(8.5), LCD_DIM);
    }
    dashed(&p, pos2(plot.left(), to_y(100.0)), pos2(plot.right(), to_y(100.0)), Color32::from_rgba_unmultiplied(0xB9, 0xE3, 0xAE, 90));
    for (d, label) in [(first, date_text(first)), (first + (span / 2.0) as i32, date_text(first + (span / 2.0) as i32)), (today, "TODAY".to_string())] {
        p.text(pos2(to_x(d, 0.5), plot.bottom() + 8.0), Align2::CENTER_TOP, label, mono(8.5), LCD_DIM);
    }
    // Best clean tempo: a step line from the first clean day to today.
    if !best.is_empty() {
        let mut pts = Vec::new();
        for (k, (d, t)) in best.iter().enumerate() {
            let y = to_y(*t as f32);
            if k > 0 {
                pts.push(pos2(to_x(*d, 0.5), pts.last().map(|q: &egui::Pos2| q.y).unwrap_or(y)));
            }
            pts.push(pos2(to_x(*d, 0.5), y));
        }
        if let Some(last) = pts.last().copied() {
            pts.push(pos2(to_x(today, 1.0), last.y));
        }
        p.add(egui::Shape::line(pts, Stroke::new(2.0, DONE)));
    }
    // Stints of the same day spread out a little so they don't hide each other.
    let mut per_day: std::collections::BTreeMap<i32, usize> = Default::default();
    for e in points {
        let k = per_day.entry(e.day).or_default();
        let frac = 0.5 + ((*k % 5) as f32 - 2.0) * 0.12;
        *k += 1;
        let c = pos2(to_x(e.day, frac), to_y(e.rated_tempo() as f32));
        match e.rating {
            Some(r) => {
                p.circle_filled(c, 4.5, rating_color(r));
            }
            None => {
                p.circle_stroke(c, 3.5, Stroke::new(1.5, MID));
            }
        }
        let bars = if e.whole_song { "whole song".to_string() } else { format!("bars {}–{}", e.start + 1, e.end + 1) };
        let rating = e.rating.map(|r| r.label().to_lowercase()).unwrap_or_else(|| "not rated".into());
        let tip = format!("{}: {bars} at {}%, {}, {rating}", date_text(e.day), e.rated_tempo(), plural(e.loops as usize, "loop").to_lowercase());
        ui.interact(Rect::from_center_size(c, vec2(12.0, 12.0)), ui.scope_id().with(("pt", e.at, e.start)), Sense::hover()).on_hover_text(tip);
    }
}

// ---------- small pieces ----------

fn label_row(ui: &mut Ui, title: &str, right: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title.to_uppercase()).font(mono(10.0)).color(INK));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(right).font(mono(9.5)).color(MID));
        });
    });
}

fn legend_box(ui: &mut Ui, color: Color32, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().rect_filled(r, 1.0, color);
    ui.painter().rect_stroke(r, 1.0, Stroke::new(1.0, LINE), StrokeKind::Inside);
    ui.label(RichText::new(text).font(mono(8.5)).color(MID));
}

fn legend_dot(ui: &mut Ui, color: Color32, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, color);
    ui.label(RichText::new(text).font(mono(8.5)).color(MID));
}

fn gradient_legend(ui: &mut Ui) {
    ui.label(RichText::new("25%").font(mono(8.5)).color(MID));
    let (r, _) = ui.allocate_exact_size(vec2(90.0, 10.0), Sense::hover());
    let steps = 30;
    for k in 0..steps {
        let t = 25 + (75 * k / (steps - 1)) as u16;
        let x0 = r.left() + r.width() * k as f32 / steps as f32;
        let x1 = r.left() + r.width() * (k + 1) as f32 / steps as f32;
        ui.painter().rect_filled(Rect::from_min_max(pos2(x0, r.top()), pos2(x1, r.bottom())), 0.0, tempo_color(t));
    }
    ui.label(RichText::new("100%").font(mono(8.5)).color(MID));
}

fn rating_chip(p: &egui::Painter, left_center: egui::Pos2, r: Rating) {
    let g = p.layout_no_wrap(r.label().to_string(), mono(9.0), BG);
    let rect = Rect::from_min_size(left_center - vec2(0.0, 9.0), vec2(g.size().x + 14.0, 18.0));
    p.rect_filled(rect, 2.0, rating_color(r));
    p.galley(pos2(rect.left() + 7.0, rect.center().y - g.size().y / 2.0), g, BG);
}

fn dashed(p: &egui::Painter, a: egui::Pos2, b: egui::Pos2, color: Color32) {
    p.extend(egui::Shape::dashed_line(&[a, b], Stroke::new(1.0, color), 4.0, 4.0));
}

/// A round number at or above `v` for a chart's top line.
fn nice_max(v: f32) -> f32 {
    [10.0, 20.0, 30.0, 40.0, 60.0, 90.0, 120.0, 180.0, 240.0, 360.0, 480.0].into_iter().find(|&n| n >= v).unwrap_or(v.ceil())
}

fn date_of(day: i32) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::from_num_days_from_ce_opt(day)
}

fn date_text(day: i32) -> String {
    date_of(day).map(|d| d.format("%d %b").to_string().to_uppercase()).unwrap_or_default()
}

fn when_text(e: &Entry, today: i32) -> String {
    use chrono::TimeZone;
    let time = chrono::Local.timestamp_opt(e.at as i64, 0).single().map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
    match today - e.day {
        0 => format!("TODAY {time}"),
        1 => format!("YDAY {time}"),
        _ => date_text(e.day),
    }
}

fn day_ago(day: i32, today: i32) -> String {
    match today - day {
        0 => "TODAY".into(),
        1 => "YESTERDAY".into(),
        n if n < 7 => format!("{n} DAYS AGO"),
        _ => date_text(day),
    }
}

fn last_opened(at: u64) -> String {
    use chrono::TimeZone;
    let today = local_day_hour().0;
    let day = chrono::Local.timestamp_opt(at as i64, 0).single().map(|t| {
        use chrono::Datelike;
        t.date_naive().num_days_from_ce()
    });
    match day {
        Some(d) if at > 0 => format!("OPENED {}", day_ago(d, today)),
        _ => String::new(),
    }
}

fn hm(secs: u64) -> String {
    format!("{}H{:02}", secs / 3600, (secs % 3600) / 60)
}

fn ms(secs: u32) -> String {
    if secs >= 3600 {
        hm(secs as u64)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "S" })
}

fn elide(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max.saturating_sub(1)).collect::<String>())
    }
}
