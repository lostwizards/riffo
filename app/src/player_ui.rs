//! The player: top bar, song map, parts rail, white tab sheet, practice panel
//! and transport.

use crate::app::{note_count, RiffoApp};
use crate::tour::Area;
use crate::theme::*;
use egui::{pos2, vec2, Align, Align2, Color32, Key, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use riffo_core::history::Rating;
use riffo_render::{layout, Metrics, View};

type Action = Box<dyn FnOnce(&mut RiffoApp)>;

const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn duration_text(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}H{:02}", secs / 3600, (secs % 3600) / 60)
    } else {
        format!("{}M{:02}", secs / 60, secs % 60)
    }
}

fn tuning_text(tuning: &[u8]) -> String {
    tuning.iter().rev().map(|m| NOTE_NAMES[(*m % 12) as usize]).collect::<Vec<_>>().join(" ")
}

fn elide(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max.saturating_sub(1)).collect::<String>())
    }
}

pub fn show(app: &mut RiffoApp, ui: &mut Ui) {
    let now = ui.input(|i| i.time);
    let picking = app.song.as_ref().is_some_and(|s| s.picking);
    crate::tour::keys(app, ui.ctx());
    if !picking {
        keyboard(app, ui.ctx());
    }
    let state = app.player.state();
    if state.playing {
        ui.ctx().request_repaint();
    }
    if let Some(song) = &mut app.song {
        if state.finished != song.last_finished {
            song.last_finished = state.finished;
            song.follow_system = None;
        }
    }

    let mut actions: Vec<Action> = Vec::new();
    top_bar(app, ui, &mut actions);
    song_map(app, ui, state, &mut actions);
    let (bar, looping) = transport(app, ui, state, &mut actions);
    app.areas.insert(Area::Transport, bar);
    if let Some(l) = looping {
        app.areas.insert(Area::Loop, l);
    }
    tracks_progress(app, ui, now, &mut actions);
    learning_rail(app, ui, state, &mut actions);
    sheet(app, ui, state, &mut actions);
    if picking {
        let r = part_picker(app, ui, &mut actions);
        app.areas.insert(Area::Picker, r);
    }
    for a in actions {
        a(app);
    }
    crate::tour::show(app, ui.ctx());
}

fn keyboard(app: &mut RiffoApp, ctx: &egui::Context) {
    if ctx.egui_wants_keyboard_input() {
        return;
    }
    let pressed = |k: Key| ctx.input(|i| i.key_pressed(k) && i.modifiers.is_none());
    if pressed(Key::Space) {
        app.play_pause();
    }
    if pressed(Key::L) {
        app.toggle_loop();
    }
    if pressed(Key::M) {
        app.toggle_metronome();
    }
    if pressed(Key::C) {
        app.toggle_count_in();
    }
    if pressed(Key::P) {
        app.toggle_play_along();
    }
    if pressed(Key::F) {
        app.toggle_focus();
    }
    if pressed(Key::H) {
        app.toggle_done_highlight();
    }
    // Rate the loops just played (only while the question is showing).
    for (k, r) in [(Key::Num1, Rating::Rough), (Key::Num2, Rating::Ok), (Key::Num3, Rating::Clean)] {
        if pressed(k) {
            app.rate(r);
        }
    }
    if ctx.input(|i| i.key_pressed(Key::OpenBracket)) {
        app.left_collapsed = !app.left_collapsed;
    }
    if ctx.input(|i| i.key_pressed(Key::CloseBracket)) {
        app.right_collapsed = !app.right_collapsed;
    }
    let tempo = app.song.as_ref().map(|s| s.session.tempo_pct as i32).unwrap_or(100);
    if pressed(Key::Minus) {
        app.set_tempo(tempo - 5);
    }
    if pressed(Key::Equals) || pressed(Key::Plus) {
        app.set_tempo(tempo + 5);
    }
    if pressed(Key::Escape) {
        app.set_range(None);
    }
    let bars = app.song.as_ref().map(|s| s.score.master_bars.len()).unwrap_or(1);
    let bar = app.player.state().bar;
    if pressed(Key::ArrowLeft) {
        app.player.seek_bar(bar.saturating_sub(1));
    }
    if pressed(Key::ArrowRight) {
        app.player.seek_bar((bar + 1).min(bars - 1));
    }
}

/// Small bordered info chip: LABEL value.
fn chip(ui: &mut Ui, label: &str, value: &str) {
    let p = ui.painter().clone();
    let gl = p.layout_no_wrap(label.to_string(), mono(8.5), MID);
    let gv = p.layout_no_wrap(value.to_string(), mono(11.0), INK);
    let w = gl.size().x + gv.size().x + 26.0;
    let (r, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
    p.rect_filled(r, 2.0, PANEL_2);
    p.rect_stroke(r, 2.0, Stroke::new(1.0, LINE), StrokeKind::Inside);
    let lw = gl.size().x;
    p.galley(pos2(r.left() + 9.0, r.center().y - gl.size().y / 2.0), gl, MID);
    p.galley(pos2(r.left() + 17.0 + lw, r.center().y - gv.size().y / 2.0), gv, INK);
}

fn top_bar(app: &mut RiffoApp, ui: &mut Ui, actions: &mut Vec<Action>) {
    let mut home: Option<Rect> = None;
    let panel = egui::Panel::top("top")
        .exact_size(60.0)
        .frame(egui::Frame::new().fill(PANEL).inner_margin(Margin::symmetric(16, 0)).stroke(Stroke::new(1.0, LINE)))
        .show(ui, |ui| {
            if app.song.is_none() {
                return;
            }
            // Badges hug the right edge (laid out right to left, so in
            // reverse order); the title gets whatever width is left.
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let (lv, _) = ui.allocate_exact_size(vec2(270.0, 48.0), Sense::hover());
                crate::badges::level_lcd(app, ui, lv);
                ui.add_space(10.0);
                let Some(song) = &app.song else { return };
                let t = &song.score.tracks[song.session.selected_track];
                let mb = &song.score.master_bars[0];
                if song.score.approximate_rhythm {
                    let r = chip_warn(ui, "APPROX. RHYTHM");
                    r.on_hover_text("This tab came as plain text, which has no rhythm. Note timing is guessed from the spacing.");
                }
                if t.capo > 0 {
                    chip(ui, "CAPO", &t.capo.to_string());
                }
                if !t.percussion {
                    chip(ui, "TUNING", &tuning_text(&t.tuning));
                }
                chip(ui, "TEMPO", &format!("{}", song.score.tempo.round()));
                chip(ui, "TIME", &format!("{}/{}", mb.numerator, mb.denominator));
                ui.add_space(18.0);
                ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                    let back = key(ui, "← Home", false, true);
                    home = Some(back.rect);
                    if back.clicked() {
                        actions.push(Box::new(|a| a.close_song()));
                    }
                    if key(ui, "Tuner", false, true).on_hover_text("Tune your instrument  [T]").clicked() {
                        actions.push(Box::new(|a| a.open_tuner()));
                    }
                    song_menu(app, ui, actions);
                    ui.add_space(12.0);
                    repeat_mark(ui, 16.0, ACCENT);
                    ui.vertical(|ui| {
                        ui.add_space(11.0);
                        ui.add(egui::Label::new(RichText::new(&song.score.title).font(sans(16.0)).color(INK)).truncate());
                        let artist = if song.score.artist.is_empty() { " ".to_string() } else { song.score.artist.to_uppercase() };
                        ui.add(egui::Label::new(RichText::new(artist).font(mono(9.5)).color(MID)).truncate());
                    });
                });
            });
        });
    app.areas.insert(Area::TopBar, panel.response.rect);
    if let Some(h) = home {
        app.areas.insert(Area::Home, h);
    }
}

fn chip_warn(ui: &mut Ui, text: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(122.0, 26.0), Sense::hover());
    ui.painter().rect_stroke(r, 2.0, Stroke::new(1.0, ACCENT), StrokeKind::Inside);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, mono(8.5), ACCENT);
    resp
}

/// The whole song in one strip: a cell per bar, filled by how busy the bar is
/// on the shown track, with sections, the loop and the playhead.
fn song_map(app: &mut RiffoApp, ui: &mut Ui, state: riffo_audio::PlayState, actions: &mut Vec<Action>) {
    let panel = egui::Panel::top("map")
        .exact_size(56.0)
        .frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(16, 6)).stroke(Stroke::new(1.0, LINE)))
        .show(ui, |ui| {
            let Some(song) = &mut app.song else { return };
            let n = song.score.master_bars.len().max(1);
            let full = ui.available_rect_before_wrap();
            let area = full;
            let resp = ui.allocate_rect(full, Sense::click_and_drag());
            let p = ui.painter();
            let part = song.session.part(song.session.selected_track).cloned();

            let cells_top = area.top() + 15.0;
            let cells = Rect::from_min_max(pos2(area.left(), cells_top), area.right_bottom());
            let cw = cells.width() / n as f32;
            let track = &song.score.tracks[song.session.selected_track];
            let density: Vec<usize> = track.bars.iter().map(|b| b.voices.iter().flat_map(|v| &v.beats).filter(|be| !be.notes.is_empty()).count()).collect();
            let max = density.iter().copied().max().unwrap_or(1).max(1) as f32;
            let range = song.dragging.or(song.session.range.map(|r| (r.start, r.end)));

            // Section bands and labels
            let sections = song.session.marker_sections(&song.score);
            let mut last_label_end = f32::MIN;
            for (k, (name, a, b)) in sections.iter().enumerate() {
                let x0 = cells.left() + *a as f32 * cw;
                let x1 = cells.left() + (*b + 1) as f32 * cw;
                if k % 2 == 0 {
                    p.rect_filled(Rect::from_min_max(pos2(x0, cells.top()), pos2(x1, cells.bottom())), 0.0, PANEL);
                }
                p.line_segment([pos2(x0, area.top() + 2.0), pos2(x0, cells.bottom())], Stroke::new(1.0, LINE));
                if x0 > last_label_end + 4.0 {
                    let g = p.layout_no_wrap(elide(name, 14).to_uppercase(), mono(10.0), MID);
                    let w = g.size().x;
                    if x0 + w < x1 + 40.0 {
                        p.galley(pos2(x0 + 4.0, area.top() + 2.0), g, MID);
                        last_label_end = x0 + 4.0 + w;
                    }
                }
            }
            // Bar cells
            for (i, d) in density.iter().enumerate() {
                let x = cells.left() + i as f32 * cw;
                let in_range = range.is_some_and(|(a, b)| i >= a && i <= b);
                let h = if *d == 0 { 2.0 } else { 6.0 + (cells.height() - 10.0) * (*d as f32 / max) };
                let r = Rect::from_min_max(pos2(x + 0.5, cells.bottom() - h), pos2(x + cw - 0.5, cells.bottom()));
                let done = !song.session.hide_done && part.as_ref().is_some_and(|p| p.is_bar_done(i));
                let color = if i == state.bar {
                    INK
                } else if in_range {
                    ACCENT
                } else if done {
                    DONE
                } else if *d == 0 {
                    LINE
                } else {
                    DIM
                };
                p.rect_filled(r, 0.0, color);
            }
            // Loop bracket
            if let Some((a, b)) = range {
                let x0 = cells.left() + a as f32 * cw;
                let x1 = cells.left() + (b + 1) as f32 * cw;
                p.rect_stroke(Rect::from_min_max(pos2(x0, cells.top() - 2.0), pos2(x1, cells.bottom() + 2.0)), 0.0, Stroke::new(1.0, ACCENT), StrokeKind::Outside);
            }
            // Playhead
            let bar_len = song.prepared.bar_len.get(state.bar).copied().unwrap_or(1).max(1) as f32;
            let x = cells.left() + (state.bar as f32 + state.tick_in_bar as f32 / bar_len) * cw;
            p.line_segment([pos2(x, area.top()), pos2(x, cells.bottom() + 3.0)], Stroke::new(2.0, ACCENT));

            // Click to jump, drag to loop
            let to_bar = |pos: egui::Pos2| (((pos.x - cells.left()) / cw).floor().max(0.0) as usize).min(n - 1);
            if resp.drag_started() {
                song.drag_anchor = resp.interact_pointer_pos().filter(|p| p.x >= cells.left()).map(to_bar);
            }
            if resp.dragged() {
                if let (Some(a), Some(pos)) = (song.drag_anchor, resp.interact_pointer_pos()) {
                    let b = to_bar(pos);
                    song.dragging = Some((a.min(b), a.max(b)));
                }
            }
            if resp.drag_stopped() {
                if let Some(r) = song.dragging.take() {
                    actions.push(Box::new(move |a| {
                        if let Some(s) = &mut a.song {
                            s.session.looping = true;
                        }
                        a.set_range(Some(r));
                    }));
                }
                song.drag_anchor = None;
            }
            if resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos().filter(|p| p.x >= cells.left()) {
                    let b = to_bar(pos);
                    actions.push(Box::new(move |a| {
                        a.player.seek_bar(b);
                        if let Some(s) = &mut a.song {
                            s.follow_system = None;
                        }
                    }));
                }
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        });
    app.areas.insert(Area::Map, panel.response.rect);
}

/// Section header with the bar's collapse button at its left. Returns true if
/// the button was clicked.
fn bar_header(ui: &mut Ui, right_side: bool, title: &str, eyebrow: &str) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        clicked = sidebar_button(ui, right_side, true).clicked();
        ui.vertical(|ui| {
            ui.add_space(7.0);
            ui.label(RichText::new(title).font(sans(15.0)).color(INK));
        });
    });
    ui.add_space(6.0);
    panel_label(ui, eyebrow);
    clicked
}

/// A folded bar: a thin strip with the button to open it again.
fn collapsed_strip(ui: &mut Ui, right_side: bool, actions: &mut Vec<Action>) {
    let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::symmetric(6, 12));
    let panel = if right_side { egui::Panel::right("learn_min") } else { egui::Panel::left("tracks_min") };
    panel.exact_size(46.0).resizable(false).frame(frame).show(ui, |ui| {
        if sidebar_button(ui, right_side, false).clicked() {
            actions.push(Box::new(move |a| {
                if right_side {
                    a.right_collapsed = false;
                } else {
                    a.left_collapsed = false;
                }
            }));
        }
    });
}

/// Left bar: the learning controls for the part on screen.
fn learning_rail(app: &mut RiffoApp, ui: &mut Ui, state: riffo_audio::PlayState, actions: &mut Vec<Action>) {
    if app.right_collapsed {
        collapsed_strip(ui, true, actions);
        return;
    }
    let panel = egui::Panel::right("learn")
        .exact_size(236.0)
        .resizable(false)
        .frame(egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::symmetric(12, 12)))
        .show(ui, |ui| {
            let Some(song) = &app.song else { return };
            let panel_w = ui.available_width();
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(panel_w);
                ui.spacing_mut().item_spacing.y = 7.0;
                let viewing = song.session.selected_track;
                let is_part = song.session.is_part(viewing);
                if bar_header(ui, true, "Practice", if is_part { "Selection" } else { "Band track" }) {
                    actions.push(Box::new(|a| a.right_collapsed = true));
                }

                if !is_part {
                    ui.label(RichText::new("This is a band track.").font(sans(13.5)).color(MID));
                    if key_sized(ui, "+ Learn this part", vec2(ui.available_width(), 40.0), true, true).clicked() {
                        actions.push(Box::new(move |a| a.add_part(viewing)));
                    }
                }

                // Selection → mark complete
                if let Some(part) = song.session.part(viewing) {
                    let w = ui.available_width();
                    match song.session.range {
                        None => {
                            ui.label(RichText::new("Drag across bars on the sheet.").font(sans(13.5)).color(MID));
                            key_sized(ui, "✓ Mark complete", vec2(w, 42.0), false, false);
                        }
                        Some(r) => {
                            let (a, b) = (r.start, r.end);
                            ui.label(RichText::new(format!("BARS {:03} – {:03}", a + 1, b + 1)).font(mono(17.0)).color(INK));
                            let done = part.is_range_done(a, b);
                            let played = part.played_tempo(a, b, &song.score.playing_bars(viewing));
                            let upgrade = part.marked_tempo(a, b).is_some_and(|t| played > t);
                            let (rr, resp) = ui.allocate_exact_size(vec2(w, 42.0), Sense::click());
                            let painter = ui.painter();
                            let hot = resp.hovered();
                            let upgrade_text = format!("↑ UPDATE TO {played}%");
                            let (fill, fg, text) = if upgrade {
                                (if hot { ACCENT } else { INK }, BG, upgrade_text.as_str())
                            } else if done {
                                (if hot { RAISED } else { DONE }, if hot { INK } else { BG }, if hot { "UNMARK" } else { "✓ COMPLETE" })
                            } else {
                                (if hot { ACCENT } else { INK }, BG, "✓ MARK COMPLETE")
                            };
                            painter.rect_filled(rr, 2.0, fill);
                            painter.text(rr.center(), Align2::CENTER_CENTER, text, mono(13.0), fg);
                            // What the mark will record: the tempo these bars were played through at.
                            let note = if played > 0 { format!("PLAYED THROUGH AT {played}%") } else { "NOT PLAYED THROUGH YET".to_string() };
                            ui.label(RichText::new(note).font(mono(9.5)).color(if played > 0 { MID } else { DIM }));
                            if hot {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                actions.push(Box::new(move |app| app.toggle_done(a, b)));
                            }
                        }
                    }
                }

                // How did it go? Asked when you stop after looping some bars.
                if let Some(st) = song.rateable(state.playing) {
                    rating_prompt(ui, st, actions);
                }
                if song.session.range.is_some()
                    && is_part
                    && key_sized(ui, "+ Save as section", vec2(ui.available_width(), 30.0), false, true)
                        .on_hover_text("Add these bars to the song's sections, with a name you choose.")
                        .clicked()
                {
                    actions.push(Box::new(|a| a.add_section_from_range()));
                }

                // Part actions (they used to live in the strip above the sheet).
                if is_part {
                    let can_default = song.session.default_part != Some(viewing);
                    let can_remove = song.session.parts.len() > 1;
                    if can_default || can_remove {
                        ui.add_space(2.0);
                        panel_label(ui, "This part");
                        ui.horizontal(|ui| {
                            if can_default && key(ui, "Make default", false, true).on_hover_text("Open the song on this part.").clicked() {
                                actions.push(Box::new(move |a| a.make_default(viewing)));
                            }
                            if can_remove && key(ui, "Remove part", false, true).clicked() {
                                actions.push(Box::new(move |a| a.remove_part(viewing)));
                            }
                        });
                    }
                }

                // Mute
                ui.add_space(2.0);
                panel_label(ui, "Play along");
                if toggle_sized(ui, "MUTE MY PARTS", song.session.play_along, vec2(ui.available_width(), 40.0)).clicked() {
                    actions.push(Box::new(|a| a.toggle_play_along()));
                }
                // Speed trainer
                ui.add_space(2.0);
                panel_label(ui, "Speed trainer");
                let t = song.session.trainer;
                ui.horizontal(|ui| {
                    if toggle_sized(ui, if t.on { "ON" } else { "OFF" }, t.on, vec2(64.0, 40.0)).clicked() {
                        actions.push(Box::new(|a| a.toggle_trainer()));
                    }
                    ui.vertical(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new(format!("{}% → {}%", t.from_pct, t.to_pct)).font(mono(15.0)).color(INK));
                    });
                });
                // Step ladder: one block per tempo step, filled up to the current tempo.
                let step = t.step_pct.max(1);
                let mut ladder: Vec<u16> = (0..)
                    .map(|k| t.from_pct + k * step)
                    .take_while(|&v| v < t.to_pct)
                    .collect();
                ladder.push(t.to_pct);
                let current = song.session.tempo_pct;
                let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                let p = ui.painter();
                lcd_panel(p, area);
                let inner = area.shrink2(vec2(8.0, 6.0));
                let n = ladder.len().max(1);
                let gap = 2.0;
                let bw = ((inner.width() - gap * (n as f32 - 1.0)) / n as f32).max(1.0);
                let label_every = ((n as f32 * 26.0 / inner.width()).ceil() as usize).max(1);
                for (k, v) in ladder.iter().enumerate() {
                    let x = inner.left() + k as f32 * (bw + gap);
                    let block = Rect::from_min_size(pos2(x, inner.top()), vec2(bw, 14.0));
                    let reached = t.on && current >= *v;
                    let is_now = t.on && (current == *v || (k + 1 < n && current > *v && current < ladder[k + 1]));
                    let color = if is_now { ACCENT } else if reached { MID } else { LINE };
                    p.rect_filled(block, 1.0, color);
                    if k % label_every == 0 || k + 1 == n {
                        let tc = if is_now { ACCENT } else if reached { INK } else { DIM };
                        p.text(pos2(x + bw / 2.0, block.bottom() + 3.0), Align2::CENTER_TOP, format!("{v}"), mono(9.5), tc);
                    }
                }
                // Loops until the next step
                if t.on {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let every = t.every_loops.max(1) as u32;
                        let done = song.trainer_loops.min(every);
                        let at_target = current >= t.to_pct;
                        for i in 0..every.min(12) {
                            let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                            let filled = at_target || i < done;
                            ui.painter().circle_filled(r.center(), 4.0, if filled { ACCENT } else { LINE });
                        }
                        let text = if at_target {
                            "TARGET REACHED".to_string()
                        } else {
                            let left = every - done;
                            format!("NEXT STEP IN {left} LOOP{}", if left == 1 { "" } else { "S" })
                        };
                        ui.label(RichText::new(text).font(mono(10.0)).color(if at_target { DONE } else { MID }));
                    });
                }
                for (i, (label, value)) in [
                    ("FROM", format!("{}%", t.from_pct)),
                    ("STEP", format!("+{}%", t.step_pct)),
                    ("EVERY", format!("{} LOOP{}", t.every_loops, if t.every_loops == 1 { "" } else { "S" })),
                    ("TARGET", format!("{}%", t.to_pct)),
                ]
                .iter()
                .enumerate()
                {
                    let d = stepper(ui, label, value);
                    if d != 0 {
                        actions.push(Box::new(move |a| a.adjust_trainer(i, d)));
                    }
                }

            });
        });
    app.areas.insert(Area::Practice, panel.response.rect);
}

/// "How did it go?": rough / OK / clean for the loops just played.
fn rating_prompt(ui: &mut Ui, st: &riffo_core::history::Stint, actions: &mut Vec<Action>) {
    let tempo = if st.tempo_last > 0 { st.tempo_last } else { st.tempo_max };
    egui::Frame::new().fill(PANEL_2).stroke(Stroke::new(1.0, ACCENT)).corner_radius(2).inner_margin(Margin::same(10)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new("HOW DID IT GO?").font(mono(10.0)).color(ACCENT));
        let loops = format!("{} LOOP{}", st.loops, if st.loops == 1 { "" } else { "S" });
        ui.label(RichText::new(format!("{:03}–{:03} · {tempo}% · {loops}", st.start + 1, st.end + 1)).font(mono(10.0)).color(MID));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = ((ui.available_width() - 8.0) / 3.0).floor();
            for (i, r) in Rating::ALL.into_iter().enumerate() {
                let hint = match r {
                    Rating::Rough => "Mistakes, or not in time. Logged only.",
                    Rating::Ok => "Mostly there. Logged only.",
                    Rating::Clean => "No mistakes: marks these bars learned at this tempo.",
                };
                if rating_key(ui, r, vec2(w, 34.0)).on_hover_text(format!("{hint}  [{}]", i + 1)).clicked() {
                    actions.push(Box::new(move |a| a.rate(r)));
                }
            }
        });
        ui.label(RichText::new(format!("CLEAN MARKS THEM LEARNED AT {tempo}%")).font(mono(8.5)).color(DIM));
    });
}

/// A rating key, outlined in the rating's colour.
fn rating_key(ui: &mut Ui, r: Rating, size: egui::Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let c = rating_color(r);
    let hot = resp.hovered();
    let p = ui.painter();
    p.rect_filled(rect, 2.0, if hot { c } else { RAISED });
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, c), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, r.label(), mono(10.5), if hot { BG } else { INK });
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn led(p: &egui::Painter, at: egui::Pos2, lit_at: f64, now: f64) {
    let on = now - lit_at < 0.12;
    if on {
        p.circle_filled(at, 6.0, Color32::from_rgba_unmultiplied(0xFF, 0x4F, 0x00, 50));
    }
    p.circle_filled(at, 3.0, if on { ACCENT } else { ACCENT_DARK });
}

/// "▾ Show more tracks (n)" / "▴ Show fewer". Returns true when clicked.
fn more_tracks_toggle(ui: &mut Ui, open: bool, others: usize) -> bool {
    ui.add_space(4.0);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, 2.0, if resp.hovered() { PANEL_2 } else { PANEL });
    p.rect_stroke(r, 2.0, Stroke::new(1.0, LINE), StrokeKind::Inside);
    let text = if open { "▴  SHOW FEWER".to_string() } else { format!("▾  SHOW MORE TRACKS ({others})") };
    p.text(r.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, text, mono(10.5), if resp.hovered() { INK } else { MID });
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.add_space(4.0);
    resp.clicked()
}

/// Right bar: compact tracks, then the progress you've marked.
fn tracks_progress(app: &mut RiffoApp, ui: &mut Ui, now: f64, actions: &mut Vec<Action>) {
    if app.left_collapsed {
        collapsed_strip(ui, false, actions);
        return;
    }
    let panel = egui::Panel::left("tracks")
        .exact_size(226.0)
        .resizable(false)
        .frame(egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::symmetric(12, 12)))
        .show(ui, |ui| {
            let show_all = app.show_all_tracks;
            let Some(song) = &mut app.song else { return };
            let panel_w = ui.available_width();
            let mut mix_changed = false;
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(panel_w);
                ui.spacing_mut().item_spacing.y = 2.0;
                if bar_header(ui, false, "Tracks & progress", "Track") {
                    actions.push(Box::new(|a| a.left_collapsed = true));
                }
                ui.add_space(2.0);
                let selected_track = song.session.selected_track;
                let total = song.score.tracks.len();
                let mut order: Vec<usize> = vec![selected_track];
                let mut toggle_at = None;
                if total > 1 {
                    toggle_at = Some(1);
                    if show_all {
                        order.extend((0..total).filter(|&t| t != selected_track));
                    }
                }
                for (k, t) in order.into_iter().enumerate() {
                    if toggle_at == Some(k)
                        && more_tracks_toggle(ui, show_all, total - 1) {
                            actions.push(Box::new(|a| a.show_all_tracks = !a.show_all_tracks));
                        }
                    let w = ui.available_width();
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
                    let p = ui.painter().clone();
                    let selected = song.session.selected_track == t;
                    let is_part = song.session.is_part(t);
                    if selected || resp.hovered() {
                        p.rect_filled(rect, 2.0, PANEL_2);
                    }
                    if selected {
                        p.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, if is_part { ACCENT } else { MID });
                    }
                    led(&p, rect.left_center() + vec2(12.0, 0.0), song.leds.get(t).map(|l| l.1).unwrap_or(-10.0), now);
                    tag(&p, Rect::from_min_size(rect.left_center() + vec2(22.0, -10.0), vec2(42.0, 20.0)), song.instruments[t].short_label(), is_part);
                    let name_w = w - 72.0 - 56.0;
                    let max_chars = (name_w / 6.3) as usize;
                    p.text(rect.left_center() + vec2(72.0, 0.0), Align2::LEFT_CENTER, elide(&song.score.tracks[t].name, max_chars), sans(13.0), if selected || is_part { INK } else { MID });
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        actions.push(Box::new(move |a| a.view_track(t)));
                    }
                    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(rect.right() - 54.0, rect.top() + 5.0), vec2(54.0, 24.0))));
                    row.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let m = &mut song.session.mix[t];
                        if mini(ui, "M", m.mute).on_hover_text("Mute").clicked() {
                            m.mute = !m.mute;
                            mix_changed = true;
                        }
                        if mini_colored(ui, "S", m.solo, ACCENT).on_hover_text("Solo").clicked() {
                            m.solo = !m.solo;
                            mix_changed = true;
                        }
                    });
                }
                if toggle_at == Some(1) && !show_all
                    && more_tracks_toggle(ui, show_all, total - 1) {
                        actions.push(Box::new(|a| a.show_all_tracks = !a.show_all_tracks));
                    }
                // Volume of the track on screen only, to keep the list compact.
                let t = song.session.selected_track;
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("VOL").font(mono(10.0)).color(MID));
                    let m = &mut song.session.mix[t];
                    let mut v = m.volume;
                    if fader(ui, &mut v, 0.0..=1.5, ui.available_width() - 6.0) {
                        m.volume = v;
                        mix_changed = true;
                    }
                });
                // Guitar sound: the file's, clean or overdriven.
                if song.instruments.get(t) == Some(&riffo_core::instrument::Instrument::Guitar) {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new("TONE").font(mono(10.0)).color(MID));
                        let w = ((ui.available_width() - 14.0) / 3.0).floor();
                        let m = &mut song.session.mix[t];
                        for tone in riffo_core::library::GuitarTone::ALL {
                            let hint = match tone {
                                riffo_core::library::GuitarTone::Auto => "The guitar sound the file asks for",
                                riffo_core::library::GuitarTone::Clean => "Clean electric guitar",
                                riffo_core::library::GuitarTone::Overdrive => "Overdriven electric guitar",
                            };
                            if key_sized(ui, tone.label(), vec2(w, 24.0), m.tone == tone, true).on_hover_text(hint).clicked() && m.tone != tone {
                                m.tone = tone;
                                mix_changed = true;
                            }
                        }
                    });
                }

                // Progress: only what the user marked.
                ui.add_space(14.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                panel_label(ui, "Progress");
                let Some(part) = song.session.part(t).cloned() else {
                    ui.label(RichText::new("No progress on band tracks.").font(sans(13.0)).color(DIM));
                    return;
                };
                let sections = riffo_core::practice::sections(song.sections(), &song.score, t, &part);
                let rank = riffo_core::practice::rank(&part, &sections);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{}%", part.progress_pct)).font(mono(34.0)).color(if part.progress_pct == 100 { DONE } else { INK }));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                        crate::badges::rank_tag(ui.painter(), r, rank, false);
                        resp.on_hover_text("Song rank. C: 25% learned · B: 60% · A: every section at 90%+ · S: every section at 100% and a full run-through at 100% without stopping.");
                        ui.label(RichText::new("RANK").font(mono(9.0)).color(MID));
                    });
                });
                // One cell per bar: green when learned
                let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
                let playing = song.score.playing_bars(t);
                let n = playing.len().max(1) as f32;
                for (i, plays) in playing.iter().enumerate() {
                    let x0 = strip.left() + i as f32 / n * strip.width();
                    let x1 = strip.left() + (i + 1) as f32 / n * strip.width();
                    let color = if part.is_bar_done(i) { DONE } else if *plays { RAISED } else { PANEL_2 };
                    ui.painter().rect_filled(Rect::from_min_max(pos2(x0, strip.top()), pos2(x1.max(x0 + 1.0), strip.bottom())), 0.0, color);
                }
                let shown = !song.session.hide_done;
                if toggle_sized(ui, "HIGHLIGHT LEARNED BARS", shown, vec2(ui.available_width(), 40.0))
                    .on_hover_text("Tint learned bars green on the sheet and song map  [H]")
                    .clicked()
                {
                    actions.push(Box::new(|a| a.toggle_done_highlight()));
                }
                let (lcd, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
                lcd_panel(ui.painter(), lcd);
                let cells = [
                    ("PRACTICED", duration_text(part.practiced_secs)),
                    ("BEST LOOP", if part.best_loop_tempo > 0 { format!("{}%", part.best_loop_tempo) } else { "—".into() }),
                    ("LOOPS", format!("{}", part.loops)),
                ];
                let cw = lcd.width() / 3.0;
                for (i, (label, value)) in cells.iter().enumerate() {
                    let x = lcd.left() + i as f32 * cw + 10.0;
                    ui.painter().text(pos2(x, lcd.top() + 6.0), Align2::LEFT_TOP, *label, mono(9.0), ACCENT);
                    ui.painter().text(pos2(x, lcd.top() + 21.0), Align2::LEFT_TOP, value, mono(15.0), INK);
                }

                // Sections: a meter each, filled by the best clean tempo.
                // Click to loop, double-click (or the pencil) to rename.
                if !sections.is_empty() {
                    ui.add_space(2.0);
                    panel_label(ui, "Sections");
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let all = song.sections();
                    for sec in &sections {
                        let index = all.iter().position(|s| s.1 == sec.start && s.2 == sec.end && s.0 == sec.name);
                        let (a, b) = (sec.start, sec.end);
                        if let (Some(i), Some((ei, buf))) = (index, &mut song.editing_section) {
                            if *ei == i {
                                let resp = ui.add(egui::TextEdit::singleline(buf).font(sans(12.5)).desired_width(ui.available_width()).char_limit(40));
                                resp.request_focus();
                                let (enter, esc) = ui.input(|inp| (inp.key_pressed(Key::Enter), inp.key_pressed(Key::Escape)));
                                if esc {
                                    actions.push(Box::new(|a| {
                                        if let Some(s) = &mut a.song {
                                            s.editing_section = None;
                                        }
                                    }));
                                } else if enter || resp.lost_focus() {
                                    let name = buf.clone();
                                    actions.push(Box::new(move |a| a.rename_section(i, name)));
                                }
                                continue;
                            }
                        }
                        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                        let hot = resp.hovered() || ui.rect_contains_pointer(row);
                        let painter = ui.painter().clone();
                        if hot {
                            painter.rect_filled(row, 2.0, PANEL_2);
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        crate::badges::meter(&painter, row.left_center() + vec2(10.0, 0.0), 6.0, sec.meter);
                        painter.text(row.left_center() + vec2(24.0, 0.0), Align2::LEFT_CENTER, elide(&sec.name, if hot { 14 } else { 18 }), sans(12.5), if sec.meter == riffo_core::practice::Meter::None { MID } else { INK });
                        let mut on_icon = false;
                        if let (true, Some(i)) = (hot, index) {
                            let del = Rect::from_center_size(row.right_center() - vec2(12.0, 0.0), vec2(20.0, 20.0));
                            let pen = Rect::from_center_size(row.right_center() - vec2(34.0, 0.0), vec2(20.0, 20.0));
                            let d = ui.interact(del, ui.scope_id().with(("sec-del", i)), Sense::click()).on_hover_text("Remove this section");
                            let r = ui.interact(pen, ui.scope_id().with(("sec-ren", i)), Sense::click()).on_hover_text("Rename");
                            painter.text(del.center(), Align2::CENTER_CENTER, "×", mono(13.0), if d.hovered() { INK } else { DIM });
                            painter.text(pen.center(), Align2::CENTER_CENTER, "✎", sans(12.0), if r.hovered() { INK } else { DIM });
                            on_icon = d.hovered() || r.hovered();
                            if d.clicked() {
                                actions.push(Box::new(move |a| a.delete_section(i)));
                            }
                            if r.clicked() {
                                let name = sec.name.clone();
                                actions.push(Box::new(move |a| {
                                    if let Some(s) = &mut a.song {
                                        s.editing_section = Some((i, name));
                                    }
                                }));
                            }
                        } else {
                            let tempo = if sec.tempo > 0 { format!("{}%", sec.tempo) } else { "—".into() };
                            painter.text(row.right_center() - vec2(6.0, 0.0), Align2::RIGHT_CENTER, tempo, mono(10.5), if sec.meter == riffo_core::practice::Meter::Mastered { DONE } else { MID });
                        }
                        let resp = resp.on_hover_text(format!("Bars {}–{}. Click to loop, double-click to rename.", a + 1, b + 1));
                        if on_icon {
                            continue;
                        }
                        if resp.double_clicked() {
                            if let Some(i) = index {
                                let name = sec.name.clone();
                                actions.push(Box::new(move |a| {
                                    if let Some(s) = &mut a.song {
                                        s.editing_section = Some((i, name));
                                    }
                                }));
                            }
                        } else if resp.clicked() {
                            actions.push(Box::new(move |app| {
                                if let Some(s) = &mut app.song {
                                    s.session.looping = true;
                                }
                                app.set_range(Some((a, b)));
                            }));
                        }
                    }
                    if song.session.sections.is_some() {
                        ui.add_space(4.0);
                        if key_sized(ui, "Reset sections", vec2(ui.available_width(), 26.0), false, true)
                            .on_hover_text("Go back to the song's own sections (its markers, or 8-bar chunks).")
                            .clicked()
                        {
                            actions.push(Box::new(|a| a.reset_sections()));
                        }
                    }
                    ui.add_space(6.0);
                    panel_label(ui, "Learned");
                }

                ui.spacing_mut().item_spacing.y = 4.0;
                if part.done.is_empty() {
                    ui.label(RichText::new("Select bars and mark them complete.").font(sans(13.0)).color(DIM));
                }
                for d in &part.done {
                    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
                    let selected = song.session.range.is_some_and(|r| r.start == d.start && r.end == d.end);
                    let painter = ui.painter();
                    painter.rect_filled(row, 2.0, if selected || resp.hovered() { PANEL_2 } else { PANEL });
                    painter.rect_filled(Rect::from_min_size(row.min, vec2(3.0, row.height())), 0.0, DONE);
                    let bars = format!("{:03}–{:03}", d.start + 1, d.end + 1);
                    match song.session.section_name(&song.score, d.start, d.end) {
                        Some(name) => {
                            painter.text(row.left_top() + vec2(12.0, 4.0), Align2::LEFT_TOP, elide(&name, 15), sans(12.5), DONE);
                            painter.text(row.left_bottom() + vec2(12.0, -4.0), Align2::LEFT_BOTTOM, bars, mono(9.0), MID);
                        }
                        None => {
                            painter.text(row.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, bars, mono(12.5), DONE);
                        }
                    }
                    let (tempo_text, tempo_color) = if d.tempo_pct > 0 { (format!("{}%", d.tempo_pct), MID) } else { ("NOT PLAYED".to_string(), DIM) };
                    painter.text(row.right_center() - vec2(34.0, 0.0), Align2::RIGHT_CENTER, tempo_text, mono(10.5), tempo_color);
                    let xr = Rect::from_center_size(row.right_center() - vec2(16.0, 0.0), vec2(22.0, 22.0));
                    let x = ui.interact(xr, ui.scope_id().with(("undone", d.start, d.end)), Sense::click());
                    ui.painter().text(xr.center(), Align2::CENTER_CENTER, "×", mono(14.0), if x.hovered() { INK } else { DIM });
                    if resp.hovered() || x.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let (a, b) = (d.start, d.end);
                    if x.clicked() {
                        actions.push(Box::new(move |app| app.toggle_done(a, b)));
                    } else if resp.clicked() {
                        actions.push(Box::new(move |app| {
                            if let Some(s) = &mut app.song {
                                s.session.looping = true;
                            }
                            app.set_range(Some((a, b)));
                        }));
                    }
                }
            });
            if mix_changed {
                actions.push(Box::new(|a| a.update_mix()));
            }
        });
    app.areas.insert(Area::Tracks, panel.response.rect);
}

/// Returns where the bar and its loop controls (LOOP and A–B) were drawn.
fn transport(app: &RiffoApp, ui: &mut Ui, state: riffo_audio::PlayState, actions: &mut Vec<Action>) -> (Rect, Option<Rect>) {
    let mut looping: Option<Rect> = None;
    let panel = egui::Panel::bottom("transport")
        .exact_size(84.0)
        .frame(egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::symmetric(20, 0)))
        .show(ui, |ui| {
            let Some(song) = &app.song else { return };
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if round(ui, Glyph::Stop, 42.0, false, true).on_hover_text("Stop").clicked() {
                    actions.push(Box::new(|a| a.player.stop()));
                }
                let glyph = if state.playing { Glyph::Pause } else { Glyph::Play };
                if round(ui, glyph, 56.0, !state.playing, app.player.error.is_none()).clicked() {
                    actions.push(Box::new(|a| a.play_pause()));
                }
                ui.add_space(14.0);

                let bars = song.score.master_bars.len();
                let bar = state.bar.min(bars.saturating_sub(1));
                let bpm = (song.prepared.tempo_at(bar, state.tick_in_bar) * song.session.tempo_pct as f32 / 100.0).round();
                let mut cells: Vec<(&str, String, String, f32)> = vec![
                    ("BAR", format!("{:03}", bar + 1), format!("/{bars:03}"), 96.0),
                    ("TIME", clock(song.prepared.seconds_at(bar, state.tick_in_bar)), format!("/{}", clock(song.prepared.total_seconds())), 134.0),
                    ("BPM", format!("{bpm:03}"), String::new(), 78.0),
                ];
                if state.counting_in {
                    cells[2] = ("COUNT", format!("{}", state.count_in_beat.max(1)), String::new(), 78.0);
                }
                if song.session.looping {
                    cells.push(("LOOPS", format!("{:02}", state.loops), String::new(), 80.0));
                }
                let total: f32 = cells.iter().map(|c| c.3).sum::<f32>() + 4.0;
                let (lcd, _) = ui.allocate_exact_size(vec2(total, 58.0), Sense::hover());
                lcd_panel(ui.painter(), lcd);
                let mut x = lcd.left() + 2.0;
                for (i, (label, value, small, w)) in cells.iter().enumerate() {
                    let r = Rect::from_min_size(pos2(x, lcd.top()), vec2(*w, lcd.height()));
                    if i > 0 {
                        ui.painter().line_segment([pos2(x, lcd.top() + 9.0), pos2(x, lcd.bottom() - 9.0)], Stroke::new(1.0, LCD_DIM));
                    }
                    lcd_cell(ui, r, label, value, small);
                    x += w;
                }
                ui.add_space(14.0);

                ui.vertical(|ui| {
                    ui.add_space(14.0);
                    ui.label(RichText::new("TEMPO").font(mono(8.5)).color(MID));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let pct = song.session.tempo_pct as i32;
                        if mini(ui, "−", false).clicked() {
                            actions.push(Box::new(move |a| a.set_tempo(pct - 5)));
                        }
                        let mut v = pct as f32;
                        if fader(ui, &mut v, 25.0..=150.0, 150.0) {
                            let nv = v.round() as i32;
                            actions.push(Box::new(move |a| a.set_tempo(nv)));
                        }
                        if mini(ui, "+", false).clicked() {
                            actions.push(Box::new(move |a| a.set_tempo(pct + 5)));
                        }
                        ui.label(RichText::new(format!("{pct:03}%")).font(mono(15.0)).color(INK));
                    });
                });
                ui.add_space(10.0);
                if toggle(ui, "CLICK", song.session.metronome).clicked() {
                    actions.push(Box::new(|a| a.toggle_metronome()));
                }
                if toggle(ui, "COUNT-IN", song.session.count_in).clicked() {
                    actions.push(Box::new(|a| a.toggle_count_in()));
                }
                let loop_key = toggle(ui, "LOOP", song.session.looping);
                if loop_key.clicked() {
                    actions.push(Box::new(|a| a.toggle_loop()));
                }
                ui.add_space(8.0);
                let ab = ui.vertical(|ui| {
                    ui.add_space(18.0);
                    ui.label(RichText::new("A–B").font(mono(8.5)).color(MID));
                    let text = match song.session.range {
                        Some(r) => format!("{:03} → {:03}", r.start + 1, r.end + 1),
                        None => "FULL SONG".into(),
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(text).font(mono(14.0)).color(INK));
                        if song.session.range.is_some() && mini(ui, "×", false).on_hover_text("Clear loop (Esc)").clicked() {
                            actions.push(Box::new(|a| a.set_range(None)));
                        }
                    });
                });
                looping = Some(loop_key.rect.union(ab.response.rect));
            });
        });
    (panel.response.rect, looping)
}

fn sheet(app: &mut RiffoApp, ui: &mut Ui, state: riffo_audio::PlayState, actions: &mut Vec<Action>) {
    let panel = egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(6, 6)))
        .show(ui, |ui| {
            let Some(song) = &mut app.song else { return };
            let width = ui.available_width().max(400.0);
            let track = song.session.selected_track;
            let stale = song.layout.as_ref().is_none_or(|l| l.track != track || (l.width - width).abs() > 1.0);
            if stale {
                song.layout = Some(layout(&song.score, track, width, Metrics::default()));
                song.follow_system = None;
            }
            let lay = song.layout.as_ref().unwrap();

            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let (resp, painter) = ui.allocate_painter(vec2(width, lay.height), Sense::click_and_drag());
                let origin = resp.rect.min;
                painter.rect_filled(resp.rect, 2.0, PAPER);

                let to_bar = |p: egui::Pos2| lay.bar_at(p - origin.to_vec2());
                let near_bar = |p: egui::Pos2| lay.bar_near(p - origin.to_vec2());
                if resp.drag_started() {
                    song.drag_anchor = resp.interact_pointer_pos().and_then(near_bar);
                }
                if resp.dragged() {
                    if let (Some(a), Some(b)) = (song.drag_anchor, resp.interact_pointer_pos().and_then(near_bar)) {
                        song.dragging = Some((a.min(b), a.max(b)));
                    }
                }
                if resp.drag_stopped() {
                    if let Some(r) = song.dragging.take() {
                        actions.push(Box::new(move |a| {
                            if let Some(s) = &mut a.song {
                                s.session.looping = true;
                            }
                            a.set_range(Some(r));
                        }));
                    }
                    song.drag_anchor = None;
                }
                if resp.clicked() {
                    match resp.interact_pointer_pos().and_then(to_bar) {
                        Some(b) => actions.push(Box::new(move |a| {
                            a.player.seek_bar(b);
                            if let Some(s) = &mut a.song {
                                s.follow_system = None;
                            }
                        })),
                        // Empty paper: clear the selection.
                        None => actions.push(Box::new(|a| a.set_range(None))),
                    }
                }
                if resp.hovered() && resp.hover_pos().and_then(to_bar).is_some() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }

                let selection = song.dragging.or(song.session.range.map(|r| (r.start, r.end)));
                let done: Vec<bool> = match song.session.part(song.session.selected_track) {
                    Some(p) if !song.session.hide_done => (0..song.score.master_bars.len()).map(|b| p.is_bar_done(b)).collect(),
                    _ => Vec::new(),
                };
                View { score: &song.score, layout: lay, origin, theme: tab_theme(), cursor: Some((state.bar, state.tick_in_bar)), selection, done: &done, clip: ui.clip_rect() }
                    .paint(&painter);

                if state.playing {
                    if let Some(bb) = lay.bar_box(state.bar) {
                        if song.follow_system != Some(bb.system) {
                            song.follow_system = Some(bb.system);
                            let r = lay.systems[bb.system].rect.translate(origin.to_vec2());
                            ui.scroll_to_rect(r, Some(Align::Center));
                        }
                    }
                }
            });
        });
    app.areas.insert(Area::Sheet, panel.response.rect);
}

/// First open: choose the part you're learning.
/// Returns where the picker card was drawn.
fn part_picker(app: &RiffoApp, ui: &mut Ui, actions: &mut Vec<Action>) -> Rect {
    let Some(song) = &app.song else { return Rect::NOTHING };
    let ctx = ui.ctx().clone();
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("picker-dim")).order(egui::Order::Foreground).fixed_pos(screen.min).show(&ctx, |ui| {
        ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(190));
        ui.allocate_rect(screen, Sense::click());
    });
    let tracks: Vec<usize> = (0..song.score.tracks.len()).collect();
    let height = (190.0 + tracks.len() as f32 * 62.0).min(screen.height() - 80.0);
    let width = 620.0;
    let card = egui::Area::new(egui::Id::unique("picker"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(screen.center().x - width / 2.0, screen.center().y - height / 2.0))
        .show(&ctx, |ui| {
            egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, MID)).corner_radius(3).inner_margin(Margin::same(24)).show(ui, |ui| {
                ui.set_width(width - 48.0);
                module_header(ui, "01", "Which part are you learning?");
                ui.label(RichText::new("You can add more parts later.").font(sans(13.5)).color(MID));
                ui.add_space(10.0);
                egui::ScrollArea::vertical().max_height(height - 150.0).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for t in tracks {
                        let track = &song.score.tracks[t];
                        let w = ui.available_width();
                        let (r, resp) = ui.allocate_exact_size(vec2(w, 56.0), Sense::click());
                        let p = ui.painter();
                        let hot = resp.hovered();
                        p.rect_filled(r, 2.0, if hot { PANEL_2 } else { RAISED });
                        p.rect_stroke(r, 2.0, Stroke::new(1.0, if hot { ACCENT } else { LINE }), StrokeKind::Inside);
                        tag(p, Rect::from_min_size(r.left_top() + vec2(14.0, 18.0), vec2(46.0, 20.0)), song.instruments[t].short_label(), hot);
                        p.text(r.left_top() + vec2(74.0, 10.0), Align2::LEFT_TOP, elide(&track.name, 40), sans(14.5), INK);
                        let detail = if track.percussion { format!("DRUMS · {} NOTES", note_count(track)) } else { format!("{} · {} NOTES", tuning_text(&track.tuning), note_count(track)) };
                        p.text(r.left_top() + vec2(74.0, 32.0), Align2::LEFT_TOP, detail, mono(9.0), MID);
                        if t == song.suggested_part {
                            p.text(r.right_center() + vec2(-14.0, 0.0), Align2::RIGHT_CENTER, "MOST NOTES", mono(8.5), ACCENT);
                        }
                        if hot {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            actions.push(Box::new(move |a| a.choose_part(t)));
                        }
                    }
                });
            });
        });
    card.response.rect
}

/// "Song ▾": export, and update from the original link.
fn song_menu(app: &RiffoApp, ui: &mut Ui, actions: &mut Vec<Action>) {
    let Some(song) = &app.song else { return };
    let resp = key(ui, "Song \u{25be}", false, true);
    let link = song.id.as_deref().and_then(|id| app.song_link(id));
    let id = song.id.clone();
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(240.0);
        if ui.button("Export as Guitar Pro file (.gp)\u{2026}").clicked() {
            actions.push(Box::new(|a| a.export_gp()));
        }
        let update = ui
            .add_enabled(link.is_some(), egui::Button::new("Update from the original link"))
            .on_hover_text("Downloads the song again and keeps your progress.")
            .on_disabled_hover_text("Only for songs added from a link.");
        if update.clicked() {
            if let Some(id) = id.clone() {
                actions.push(Box::new(move |a| a.start_reimport(&id)));
            }
        }
    });
}
