//! Home: your songs as cards, an "Add song" window (link or file), and archived songs.

use crate::app::{AddMode, Import, RiffoApp, SongCard};
use crate::theme::*;
use egui::{pos2, vec2, Align, Align2, Margin, Rect, RichText, Sense, Stroke, StrokeKind};

pub fn show(app: &mut RiffoApp, ui: &mut egui::Ui) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(32, 26)))
        .show(ui, |ui| {
            header(app, ui);
            ui.add_space(22.0);
            library(app, ui);
        });
    // An import in progress keeps the window up so its progress stays visible.
    if !matches!(app.import, Import::Idle) {
        app.add_open = true;
        app.add_mode = AddMode::Link;
    }
    if app.add_open {
        add_window(app, ui.ctx());
    } else if app.ask_profile {
        profile_window(app, ui.ctx());
    }
}

const PLAYS: [(riffo_core::instrument::Instrument, &str); 3] = [
    (riffo_core::instrument::Instrument::Guitar, "Guitar"),
    (riffo_core::instrument::Instrument::Bass, "Bass"),
    (riffo_core::instrument::Instrument::Ukulele, "Ukulele"),
];

/// First launch: "What do you play?"
fn profile_window(app: &mut RiffoApp, ctx: &egui::Context) {
    use riffo_core::instrument::Instrument;
    let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(28)).corner_radius(2.0);
    let mut picked: Option<Instrument> = None;
    egui::Modal::new(egui::Id::unique("profile")).frame(frame).show(ctx, |ui| {
        ui.set_width(520.0);
        ui.label(RichText::new("WELCOME TO RIFF.O").font(mono(10.0)).color(ACCENT));
        ui.add_space(6.0);
        ui.label(RichText::new("What do you play?").font(sans(22.0)).color(INK));
        ui.add_space(4.0);
        ui.label(RichText::new("New songs open on your instrument's part, and the tuner starts in its tuning.").font(sans(13.5)).color(MID));
        ui.add_space(20.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let w = (ui.available_width() - 24.0) / 3.0;
            for (inst, label) in PLAYS {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 120.0), Sense::click());
                let p = ui.painter();
                let hot = resp.hovered();
                p.rect_filled(rect, 2.0, if hot { PANEL_2 } else { BG });
                p.rect_stroke(rect, 2.0, Stroke::new(if hot { 1.5 } else { 1.0 }, if hot { ACCENT } else { LINE }), StrokeKind::Inside);
                let icon = Rect::from_center_size(rect.center() - vec2(0.0, 14.0), vec2(40.0, 40.0));
                instrument_icon(p, icon, inst, if hot { INK } else { MID });
                p.text(pos2(rect.center().x, rect.bottom() - 24.0), Align2::CENTER_CENTER, label, sans(15.0), INK);
                if hot {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    picked = Some(inst);
                }
            }
        });
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("You can change this at the bottom of the home screen.").font(sans(12.5)).color(DIM));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if key(ui, "A bit of everything", false, true).clicked() {
                    picked = Some(Instrument::Other);
                }
            });
        });
    });
    if let Some(inst) = picked {
        app.set_plays(inst);
        // First launch: show the player on the demo song.
        if !app.settings.tour_done {
            app.start_tour();
        }
    }
}

fn header(app: &mut RiffoApp, ui: &mut egui::Ui) {
    let full = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(full, 58.0), Sense::hover());
    let p = ui.painter().clone();
    let g = p.layout_no_wrap("riff.o".into(), egui::FontId::new(36.0, egui::FontFamily::Proportional), INK);
    let (w, h) = (g.size().x, g.size().y);
    p.galley(rect.left_top() + vec2(0.0, 6.0), g, INK);
    repeat_icon(&p, pos2(rect.left() + w + 18.0, rect.top() + 6.0 + h * 0.55), 22.0, ACCENT);
    // Version, next to the logo.
    let version = p.text(pos2(rect.left() + w + 40.0, rect.top() + 6.0 + h * 0.55), Align2::LEFT_CENTER, concat!("v", env!("CARGO_PKG_VERSION")), mono(10.0), DIM);
    // Replay the first-launch tour.
    let tour = Rect::from_min_size(pos2(version.right() + 14.0, version.center().y - 10.0), vec2(118.0, 20.0));
    let resp = ui.interact(tour, ui.scope_id().with("tour"), Sense::click()).on_hover_text("A quick walk through the player, on the demo song");
    p.text(tour.left_center(), Align2::LEFT_CENTER, "· TAKE THE TOUR", mono(10.0), if resp.hovered() { ACCENT } else { DIM });
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        app.start_tour();
    }

    p.line_segment([pos2(rect.left(), rect.bottom()), pos2(rect.right(), rect.bottom())], Stroke::new(1.0, LINE));

    // Status LCD on the far right: level and XP, streak, total practice time.
    // Opens the badges screen.
    let lcd = Rect::from_min_size(pos2(rect.right() - 430.0, rect.top()), vec2(430.0, 48.0));
    crate::badges::level_lcd(app, ui, lcd);

    // The one way in: "+ Add song", left of the LCD.
    let btn = Rect::from_min_size(pos2(lcd.left() - 16.0 - 150.0, lcd.top()), vec2(150.0, 48.0));
    let resp = ui.interact(btn, ui.scope_id().with("add-song"), Sense::click());
    let hot = resp.hovered();
    p.rect_filled(btn, 2.0, if hot { ACCENT } else { INK });
    p.text(btn.center(), Align2::CENTER_CENTER, "+ ADD SONG", mono(12.0), BG);
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        app.add_open = true;
    }

    // Tuner, left of "+ Add song".
    let tb = Rect::from_min_size(pos2(btn.left() - 12.0 - 110.0, lcd.top()), vec2(110.0, 48.0));
    let resp = ui.interact(tb, ui.scope_id().with("tuner"), Sense::click()).on_hover_text("Tune your instrument  [T]");
    let hot = resp.hovered();
    p.rect_filled(tb, 2.0, if hot { PANEL_2 } else { RAISED });
    p.rect_stroke(tb, 2.0, Stroke::new(1.0, if hot { MID } else { LINE }), egui::StrokeKind::Inside);
    p.text(tb.center(), Align2::CENTER_CENTER, "TUNER", mono(12.0), INK);
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        app.open_tuner();
    }
}

/// The "Add song" window: pick Link or File, then do it.
fn add_window(app: &mut RiffoApp, ctx: &egui::Context) {
    let busy = !matches!(app.import, Import::Idle);
    let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(24)).corner_radius(2.0);
    let resp = egui::Modal::new(egui::Id::unique("add-song")).frame(frame).show(ctx, |ui| {
        ui.set_width(560.0);
        ui.horizontal(|ui| {
            let title = match app.reimport.as_ref().and_then(|id| app.songs.iter().find(|s| &s.id == id)) {
                Some(s) => format!("Updating \u{201c}{}\u{201d}", s.title),
                None => "Add a song".into(),
            };
            ui.label(RichText::new(title).font(sans(20.0)).color(INK));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if key(ui, "Close", false, !busy).clicked() {
                    app.add_open = false;
                }
            });
        });
        ui.add_space(16.0);

        // Link | File
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let w = (ui.available_width() - 10.0) / 2.0;
            for (mode, title, sub) in [(AddMode::Link, "Paste a link", "FROM A TAB WEBSITE"), (AddMode::File, "Import a file", "GUITAR PRO, MUSICXML, PDF")] {
                if choice_tile(ui, w, title, sub, app.add_mode == mode, !busy).clicked() {
                    app.add_mode = mode;
                }
            }
        });
        ui.add_space(20.0);
        match app.add_mode {
            AddMode::Link => link_body(app, ui),
            AddMode::File => file_body(app, ui),
        }
        ui.add_space(18.0);
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().line_segment([line.left_center(), line.right_center()], Stroke::new(1.0, LINE));
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
            ui.label(RichText::new("Just looking around?").font(sans(13.0)).color(MID));
            if !busy && key(ui, "Open the demo", false, true).clicked() {
                app.open_demo();
            }
        });
    });
    if resp.should_close() && !busy {
        app.add_open = false;
    }
}

/// One of the two big choices in the "Add song" window.
fn choice_tile(ui: &mut egui::Ui, w: f32, title: &str, sub: &str, selected: bool, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 64.0), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let hot = enabled && resp.hovered();
    p.rect_filled(rect, 2.0, if selected { PANEL_2 } else if hot { RAISED } else { BG });
    p.rect_stroke(rect, 2.0, Stroke::new(if selected { 1.5 } else { 1.0 }, if selected { ACCENT } else if hot { MID } else { LINE }), StrokeKind::Inside);
    p.text(rect.left_top() + vec2(14.0, 13.0), Align2::LEFT_TOP, title, sans(15.0), if selected || hot { INK } else { MID });
    p.text(rect.left_top() + vec2(14.0, 38.0), Align2::LEFT_TOP, sub, mono(9.0), if selected { ACCENT } else { DIM });
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn link_body(app: &mut RiffoApp, ui: &mut egui::Ui) {
    let busy = !matches!(app.import, Import::Idle);
    ui.horizontal(|ui| {
        let edit = egui::TextEdit::singleline(&mut app.link)
            .hint_text(RichText::new("https://").color(MID))
            .font(mono(12.0))
            .margin(Margin::symmetric(10, 9))
            .desired_width(ui.available_width() - 100.0);
        let resp = ui.add_enabled(!busy, edit);
        if !busy && !resp.has_focus() && app.link.is_empty() {
            resp.request_focus();
        }
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let clicked = key(ui, "Import", true, !busy && !app.link.trim().is_empty()).clicked();
        if (enter || clicked) && !busy {
            app.start_link_import();
        }
    });
    ui.add_space(12.0);
    match &app.import {
        Import::Idle => {
            ui.label(RichText::new("Works offline once imported.").font(sans(13.0)).color(DIM));
        }
        Import::Running { step, .. } => {
            let text = step.lock().map(|s| s.clone()).unwrap_or_default();
            ui.horizontal(|ui| {
                busy_dot(ui);
                ui.label(RichText::new(text).font(mono(11.0)));
            });
        }
        Import::WaitingDownload { title, url, .. } => {
            let (title, url) = (title.clone(), url.clone());
            ui.label(RichText::new(title.to_string()).font(sans(13.5)).strong());
            ui.label(RichText::new("Click Download on the page we opened in your browser.").font(sans(13.5)).color(MID));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                busy_dot(ui);
                ui.label(RichText::new("WAITING FOR THE DOWNLOAD").font(mono(10.5)));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if key(ui, "Open page again", false, true).clicked() {
                    let _ = open::that(&url);
                }
                if key(ui, "Choose file", false, true).clicked() {
                    app.import = Import::Idle;
                    app.add_mode = AddMode::File;
                    app.choose_file();
                }
                if key(ui, "Cancel", false, true).clicked() {
                    app.import = Import::Idle;
                }
            });
        }
    }
}

fn busy_dot(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    let t = ui.input(|i| i.time);
    let on = (t * 2.0) as i64 % 2 == 0;
    ui.painter().circle_filled(rect.center(), 4.0, if on { ACCENT } else { ACCENT_DARK });
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
}

fn file_body(app: &mut RiffoApp, ui: &mut egui::Ui) {
    let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    ui.horizontal(|ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 150.0, 100.0), Sense::click());
        let p = ui.painter();
        let border = if hovering { ACCENT } else if resp.hovered() { MID } else { DIM };
        p.rect_filled(rect, 2.0, if hovering || resp.hovered() { PANEL_2 } else { BG });
        dashed_rect(p, rect, border);
        let c = rect.center() - vec2(0.0, 9.0);
        p.line_segment([c - vec2(7.0, 0.0), c + vec2(7.0, 0.0)], Stroke::new(2.0, INK));
        p.line_segment([c - vec2(0.0, 7.0), c + vec2(0.0, 7.0)], Stroke::new(2.0, INK));
        p.text(rect.center() + vec2(0.0, 16.0), Align2::CENTER_CENTER, "DROP FILE HERE", mono(10.5), INK);
        if resp.clicked() {
            app.choose_file();
        }
        ui.add_space(14.0);
        ui.vertical(|ui| {
            ui.add_space(33.0);
            if key(ui, "Choose file", true, true).clicked() {
                app.choose_file();
            }
        });
    });
    ui.add_space(14.0);
    let exts: Vec<String> = riffo_core::score_file::SUPPORTED_EXTENSIONS.iter().map(|e| format!(".{e}")).collect();
    ui.label(RichText::new(exts.join("  ")).font(mono(10.0)).color(MID));
}

fn dashed_rect(p: &egui::Painter, r: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.0, color);
    let dash = |a: egui::Pos2, b: egui::Pos2| {
        let len = (b - a).length();
        let dir = (b - a) / len;
        let mut s = 0.0;
        while s < len {
            let e = (s + 4.0).min(len);
            p.line_segment([a + dir * s, a + dir * e], stroke);
            s += 8.0;
        }
    };
    dash(r.left_top(), r.right_top());
    dash(r.right_top(), r.right_bottom());
    dash(r.right_bottom(), r.left_bottom());
    dash(r.left_bottom(), r.left_top());
}

fn library(app: &mut RiffoApp, ui: &mut egui::Ui) {
    let archived_count = app.songs.iter().filter(|s| s.archived).count();
    let learning_count = app.songs.len() - archived_count;

    // Learning | Archived, then search and sort on the right.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 24.0;
        for (archived, label, n) in [(false, "Learning", learning_count), (true, "Archived", archived_count)] {
            if view_tab(ui, label, n, app.show_archived == archived).clicked() {
                app.show_archived = archived;
                app.confirm_delete = None;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            sort_picker(app, ui);
            search_box(app, ui);
        });
    });
    ui.add_space(16.0);

    let showing = showing(app);
    let mut open: Option<String> = None;
    let mut action: Option<(String, CardAction)> = None;
    let footer_h = 40.0;
    egui::ScrollArea::vertical().auto_shrink(false).max_height(ui.available_height() - footer_h).show(ui, |ui| {
        if showing.is_empty() {
            if app.search.trim().is_empty() {
                empty_state(app, ui);
            } else {
                no_match(app, ui);
            }
            return;
        }
        let gap = 12.0;
        let w = ui.available_width();
        let cols = ((w + gap) / (CARD_MIN_W + gap)).floor().max(1.0);
        let card_w = ((w - gap * (cols - 1.0)) / cols).floor();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for &i in &showing {
                let s = &app.songs[i];
                let subtitle = if s.artist.trim().is_empty() { String::new() } else { s.artist.to_uppercase() };
                let confirming = app.confirm_delete.as_deref() == Some(&s.id);
                let info = app.cards.get(i).cloned().unwrap_or_default();
                match card(ui, card_w, &s.title, &subtitle, &info, s.approximate_rhythm, s.archived, confirming) {
                    Some(CardAction::Open) => open = Some(s.id.clone()),
                    Some(a) => action = Some((s.id.clone(), a)),
                    None => {}
                }
            }
        });
    });
    if let Some(id) = open {
        app.open_from_library(&id);
    }
    match action {
        Some((id, CardAction::Archive)) => app.set_archived(&id, true),
        Some((id, CardAction::Restore)) => app.set_archived(&id, false),
        Some((id, CardAction::Remove)) => {
            if app.confirm_delete.as_deref() == Some(&id) {
                app.confirm_delete = None;
                app.delete_song(&id);
            } else {
                app.confirm_delete = Some(id);
            }
        }
        _ => {}
    }
    sound_line(app, ui);
}

/// Songs on the current tab that match the search, in the chosen order.
fn showing(app: &RiffoApp) -> Vec<usize> {
    use riffo_core::settings::HomeSort;
    let words: Vec<String> = fold(&app.search).split_whitespace().map(str::to_string).collect();
    let mut list: Vec<usize> = (0..app.songs.len())
        .filter(|&i| app.songs[i].archived == app.show_archived)
        .filter(|&i| {
            let s = &app.songs[i];
            let hay = fold(&format!("{} {}", s.title, s.artist));
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    let songs = &app.songs;
    let progress = |i: usize| app.cards.get(i).and_then(|c| c.progress);
    match app.settings.home_sort {
        HomeSort::Recent => {} // the library lists them that way
        HomeSort::Added => list.sort_by_key(|&i| std::cmp::Reverse(songs[i].added_at)),
        HomeSort::Title => list.sort_by_cached_key(|&i| fold(&songs[i].title)),
        HomeSort::Artist => list.sort_by_cached_key(|&i| {
            // Songs without an artist go last.
            let a = fold(&songs[i].artist);
            (a.trim().is_empty(), a, fold(&songs[i].title))
        }),
        // Songs with no part picked yet count as 0 %, after the ones in progress.
        HomeSort::Progress => list.sort_by_key(|&i| (progress(i).is_none(), progress(i).unwrap_or(0))),
    }
    list
}

/// Lowercase without accents or a leading "the ", for matching and sorting.
pub fn fold(text: &str) -> String {
    let lower: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            'ý' | 'ÿ' => 'y',
            '’' | '‘' => '\'',
            c => c,
        })
        .collect();
    let trimmed = lower.trim();
    trimmed.strip_prefix("the ").unwrap_or(trimmed).to_string()
}

fn search_box(app: &mut RiffoApp, ui: &mut egui::Ui) {
    let id = egui::Id::unique("home-search");
    // Cmd/Ctrl+F jumps to the box.
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let edit = egui::TextEdit::singleline(&mut app.search)
        .id(id)
        .hint_text(RichText::new("Search title or artist").color(DIM))
        .font(sans(13.0))
        .margin(Margin::symmetric(10, 6))
        .desired_width(240.0);
    let resp = ui.add(edit).on_hover_text("Ctrl/Cmd + F");
    if resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.search.clear();
        resp.surrender_focus();
    }
    if !app.search.is_empty() && key(ui, "×", false, true).on_hover_text("Clear the search").clicked() {
        app.search.clear();
    }
}

fn sort_picker(app: &mut RiffoApp, ui: &mut egui::Ui) {
    use riffo_core::settings::HomeSort;
    let mut sort = app.settings.home_sort;
    egui::ComboBox::from_id_salt("home-sort")
        .selected_text(RichText::new(sort.label()).font(sans(13.0)))
        .width(160.0)
        .show_ui(ui, |ui| {
            for s in HomeSort::ALL {
                ui.selectable_value(&mut sort, s, s.label());
            }
        });
    ui.label(RichText::new("SORT").font(mono(9.5)).color(DIM));
    if sort != app.settings.home_sort {
        app.settings.home_sort = sort;
        app.save_settings();
    }
}

fn no_match(app: &mut RiffoApp, ui: &mut egui::Ui) {
    ui.add_space(30.0);
    let other = app.songs.iter().any(|s| s.archived != app.show_archived && {
        let hay = fold(&format!("{} {}", s.title, s.artist));
        fold(&app.search).split_whitespace().all(|w| hay.contains(w))
    });
    ui.label(RichText::new(format!("No songs match \u{201c}{}\u{201d}.", app.search.trim())).font(sans(16.0)).color(INK));
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if other {
            let label = if app.show_archived { "Look in Learning" } else { "Look in Archived" };
            if key(ui, label, true, true).clicked() {
                app.show_archived = !app.show_archived;
            }
        }
        if key(ui, "Clear search", false, true).clicked() {
            app.search.clear();
        }
    });
}

/// "Learning 3" style switch above the cards.
fn view_tab(ui: &mut egui::Ui, label: &str, count: usize, selected: bool) -> egui::Response {
    let font = sans(17.0);
    let g = ui.painter().layout_no_wrap(label.to_string(), font, INK);
    let n = ui.painter().layout_no_wrap(format!("{count}"), mono(10.0), MID);
    let size = vec2(g.size().x + 8.0 + n.size().x, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let hot = resp.hovered();
    let color = if selected || hot { INK } else { MID };
    p.galley(pos2(rect.left(), rect.top()), g, color);
    p.galley(pos2(rect.right() - n.size().x, rect.top() + 6.0), n, if selected { ACCENT } else { DIM });
    if selected {
        p.line_segment([pos2(rect.left(), rect.bottom()), pos2(rect.right(), rect.bottom())], Stroke::new(2.0, ACCENT));
    }
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn empty_state(app: &mut RiffoApp, ui: &mut egui::Ui) {
    ui.add_space(30.0);
    if app.show_archived {
        ui.label(RichText::new("Nothing archived.").font(sans(16.0)).color(INK));
        ui.label(RichText::new("Archive a song when you've learned it or want to pause it. It stays here with its progress.").font(sans(13.5)).color(MID));
    } else {
        ui.label(RichText::new("No songs yet.").font(sans(16.0)).color(INK));
        ui.label(RichText::new("Add one from a link or a file. It works offline once imported.").font(sans(13.5)).color(MID));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if key(ui, "+ Add song", true, true).clicked() {
                app.add_open = true;
            }
            if key(ui, "Open the demo", false, true).clicked() {
                app.open_demo();
            }
        });
    }
}

const CARD_MIN_W: f32 = 230.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardAction {
    Open,
    Archive,
    Restore,
    Remove,
}

/// One song card: instruments you're learning, title, artist, progress.
/// On hover it offers Archive (or Restore) and Remove; Remove asks once more.
#[allow(clippy::too_many_arguments)]
fn card(ui: &mut egui::Ui, w: f32, title: &str, subtitle: &str, info: &SongCard, approx: bool, archived: bool, confirming: bool) -> Option<CardAction> {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 138.0), Sense::click());
    let p = ui.painter().clone();
    let hot = resp.hovered();
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    p.rect_filled(rect, 2.0, PANEL);
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, if hot { MID } else { LINE }), StrokeKind::Inside);
    let inner = rect.shrink(14.0);
    let ink = if archived { MID } else { INK };

    // Instruments of the parts you're learning.
    if info.instruments.is_empty() {
        p.text(pos2(inner.left(), inner.top() + 12.0), Align2::LEFT_CENTER, "NO PART YET", mono(9.0), DIM);
    } else {
        let mut x = inner.left();
        for inst in &info.instruments {
            instrument_icon(&p, Rect::from_min_size(pos2(x, inner.top()), vec2(24.0, 24.0)), *inst, ink);
            let g = p.layout_no_wrap(inst.short_label().into(), mono(9.5), MID);
            let gw = g.size().x;
            p.galley(pos2(x + 30.0, inner.top() + 12.0 - g.size().y / 2.0), g, MID);
            x += 30.0 + gw + 16.0;
        }
    }

    // Hover actions, top right.
    let mut action = None;
    if ui.rect_contains_pointer(rect) || confirming {
        let mut right = inner.right();
        let items = [(CardAction::Remove, if confirming { "SURE?" } else { "REMOVE" }, 62.0), (if archived { CardAction::Restore } else { CardAction::Archive }, if archived { "RESTORE" } else { "ARCHIVE" }, 70.0)];
        for (a, label, bw) in items {
            let r = Rect::from_min_size(pos2(right - bw, inner.top()), vec2(bw, 22.0));
            right -= bw + 6.0;
            let b = ui.interact(r, ui.scope_id().with(("card-btn", title, label, rect.left() as i32, rect.top() as i32)), Sense::click());
            let danger = a == CardAction::Remove && confirming;
            let (fill, fg) = if danger { (ACCENT, BG) } else if b.hovered() { (RAISED, INK) } else { (PANEL_2, MID) };
            p.rect_filled(r, 2.0, fill);
            p.rect_stroke(r, 2.0, Stroke::new(1.0, if danger { ACCENT } else { LINE }), StrokeKind::Inside);
            p.text(r.center(), Align2::CENTER_CENTER, label, mono(9.0), fg);
            if b.clicked() {
                action = Some(a);
            }
        }
    }

    // Title (up to two lines) and artist.
    let mut job = egui::text::LayoutJob::simple(title.to_string(), sans(15.0), INK, inner.width());
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('\u{2026}');
    let g = p.layout_job(job);
    let title_top = inner.top() + 34.0;
    let title_h = g.size().y;
    p.galley(pos2(inner.left(), title_top), g, ink);
    let mut sub = subtitle.to_string();
    if approx {
        sub = if sub.is_empty() { "APPROX. RHYTHM".into() } else { format!("{sub} \u{b7} APPROX. RHYTHM") };
    }
    if !sub.is_empty() {
        let mut job = egui::text::LayoutJob::simple_singleline(sub, mono(9.5), MID);
        job.wrap.max_width = inner.width();
        job.wrap.max_rows = 1;
        job.wrap.overflow_character = Some('\u{2026}');
        p.galley(pos2(inner.left(), title_top + title_h + 3.0), p.layout_job(job), MID);
    }

    // Progress: bar plus percentage.
    let pct_text = info.progress.map(|v| format!("{v}%")).unwrap_or_else(|| "\u{2014}".into());
    let pct_g = p.layout_no_wrap(pct_text, mono(11.0), if info.progress.is_some() { INK } else { DIM });
    let bar_y = inner.bottom() - 3.0;
    let mut bar_left = inner.left();
    if let Some(rank) = info.rank {
        let tag = Rect::from_center_size(pos2(inner.left() + 9.0, bar_y), vec2(18.0, 18.0));
        crate::badges::rank_tag(&p, tag, rank, archived);
        bar_left = tag.right() + 10.0;
    }
    let bar = Rect::from_min_max(pos2(bar_left, bar_y - 2.0), pos2(inner.right() - pct_g.size().x - 10.0, bar_y + 2.0));
    p.rect_filled(bar, 1.0, RAISED);
    if let Some(v) = info.progress {
        let fill = Rect::from_min_size(bar.min, vec2(bar.width() * v as f32 / 100.0, bar.height()));
        p.rect_filled(fill, 1.0, if archived { MID } else { ACCENT });
    }
    p.galley(pos2(inner.right() - pct_g.size().x, bar_y - pct_g.size().y / 2.0), pct_g, INK);

    if action.is_none() && resp.clicked() {
        action = Some(CardAction::Open);
    }
    action
}

/// The sound set and what you play, as a quiet line under the cards.
fn sound_line(app: &mut RiffoApp, ui: &mut egui::Ui) {
    use riffo_core::instrument::Instrument;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(RichText::new("I PLAY").font(mono(9.5)).color(DIM));
        let label = |i: Option<Instrument>| PLAYS.iter().find(|p| Some(p.0) == i).map(|p| p.1).unwrap_or("A bit of everything");
        let mut plays = app.settings.plays;
        egui::ComboBox::from_id_salt("i-play")
            .selected_text(RichText::new(label(plays)).font(sans(13.0)))
            .width(150.0)
            .show_ui(ui, |ui| {
                for (inst, name) in PLAYS {
                    ui.selectable_value(&mut plays, Some(inst), name);
                }
                ui.selectable_value(&mut plays, Some(Instrument::Other), "A bit of everything");
            });
        if plays != app.settings.plays {
            if let Some(i) = plays {
                app.set_plays(i);
            }
        }
        ui.add_space(14.0);
        ui.label(RichText::new("SOUND SET").font(mono(9.5)).color(DIM));
        let name = app.sound_set.clone().unwrap_or_else(|| "GeneralUser GS (built-in)".into());
        ui.label(RichText::new(name).font(sans(13.0)).color(MID));
        if key(ui, "Load .sf2", false, true).clicked() {
            app.choose_sound_set();
        }
        if app.sound_set.is_some() && key(ui, "Built-in", false, true).clicked() {
            app.reset_sound_set();
        }
    });
}
