//! First-launch tour: opens the demo song and walks through the player one
//! area at a time. The rest of the window is dimmed, the area on show gets an
//! orange outline, and a small card explains it.

use crate::app::RiffoApp;
use crate::theme::*;
use egui::{pos2, vec2, Color32, Key, Rect, RichText, Sense, Stroke, StrokeKind};

/// Parts of the player the tour points at. The player records where each was
/// drawn every frame (`RiffoApp::areas`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Area {
    Picker,
    Map,
    Sheet,
    Transport,
    Loop,
    Tracks,
    Practice,
    TopBar,
    Home,
}

struct Step {
    area: Area,
    title: &'static str,
    text: &'static str,
}

const STEPS: [Step; 9] = [
    Step {
        area: Area::Picker,
        title: "Pick your part",
        text: "Choose the instrument you play. riff.o follows that track and keeps your progress on it. Pick one to continue.",
    },
    Step {
        area: Area::Map,
        title: "The whole song",
        text: "One block per bar, grouped into sections like Verse and Chorus. Taller blocks are busier bars. Click to jump anywhere, drag to select bars.",
    },
    Step {
        area: Area::Sheet,
        title: "Your part",
        text: "The tab for the part you're learning. Click a bar to play from there, or drag across bars to select them for practice.",
    },
    Step {
        area: Area::Transport,
        title: "Play and slow down",
        text: "Play and stop with Space. The display shows the bar, the time and the tempo. Slow the tempo down while you learn; the click and count-in keep you on time.",
    },
    Step {
        area: Area::Loop,
        title: "Loop the hard bits",
        text: "Turn on LOOP to repeat the bars you selected (A–B) until they stick. Esc clears the selection.",
    },
    Step {
        area: Area::Tracks,
        title: "Tracks and progress",
        text: "Every instrument in the song. Mute (M) or solo (S) a track, set its volume and tone. Below: how much of your part you've learned.",
    },
    Step {
        area: Area::Practice,
        title: "Practice tools",
        text: "Mark the bars you've selected as learned, mute your part to play along with the band, and let the speed trainer raise the tempo a little every few loops.",
    },
    Step {
        area: Area::TopBar,
        title: "Level, song and tuner",
        text: "Your level, streak and practice time. SONG ▾ exports to Guitar Pro or updates the tab from its link. TUNER (or T) tunes your instrument.",
    },
    Step {
        area: Area::Home,
        title: "Your library",
        text: "Back home you'll find your songs. Add them from your favorite online tab source or from a file. Have fun!",
    },
];

/// Where the tour is.
#[derive(Debug, Clone, Copy)]
pub struct Tour {
    pub step: usize,
    /// The demo opened with the part picker (shown as the first step).
    pub with_picker: bool,
}

impl Tour {
    fn first(&self) -> usize {
        if self.with_picker { 0 } else { 1 }
    }
}

impl RiffoApp {
    /// Opens the demo song and starts the tour on it.
    pub fn start_tour(&mut self) {
        self.page = crate::app::Page::Main;
        self.add_open = false;
        self.open_demo();
        self.left_collapsed = false;
        self.right_collapsed = false;
        self.areas.clear();
        let with_picker = self.song.as_ref().is_some_and(|s| s.picking);
        self.tour = Some(Tour { step: if with_picker { 0 } else { 1 }, with_picker });
    }

    /// Ends the tour (finished or skipped: either way it won't start again by
    /// itself). `home` also closes the demo.
    pub fn end_tour(&mut self, home: bool) {
        self.tour = None;
        if !self.settings.tour_done {
            self.settings.tour_done = true;
            self.save_settings();
        }
        if home {
            self.close_song();
        }
    }

    fn tour_move(&mut self, by: isize) {
        let Some(t) = &mut self.tour else { return };
        if t.step == 0 {
            return; // the picker step moves on when a part is picked
        }
        let next = t.step as isize + by;
        if next >= STEPS.len() as isize {
            self.end_tour(true);
        } else if next >= t.first().max(1) as isize {
            t.step = next as usize;
        }
    }
}

/// Esc skips, arrows and Enter move. Call before the player's own keys so
/// these don't also act on the song.
pub fn keys(app: &mut RiffoApp, ctx: &egui::Context) {
    if app.tour.is_none() {
        return;
    }
    let (esc, next, back) = ctx.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, Key::Escape),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowRight) | i.consume_key(egui::Modifiers::NONE, Key::Enter),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft),
        )
    });
    if esc {
        app.end_tour(false);
    } else if next {
        app.tour_move(1);
    } else if back {
        app.tour_move(-1);
    }
}

/// Draws the current step over the player. Call after the player is drawn.
pub fn show(app: &mut RiffoApp, ctx: &egui::Context) {
    let Some(tour) = app.tour else { return };
    let picking = app.song.as_ref().is_some_and(|s| s.picking);
    // The picker step ends once a part is picked.
    if tour.step == 0 && !picking {
        app.tour = Some(Tour { step: 1, ..tour });
        ctx.request_repaint();
        return;
    }
    let step = &STEPS[tour.step];
    let screen = ctx.content_rect();
    let target = app.areas.get(&step.area).copied().map(|r| r.expand(3.0).intersect(screen.shrink(2.0)));

    // Dim everything but the target, and keep clicks off the dimmed part
    // (the picker dims the window itself).
    if tour.step != 0 {
        egui::Area::new(egui::Id::unique("tour-dim")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            let dim = Color32::from_black_alpha(175);
            let pieces = match target {
                Some(t) => vec![
                    Rect::from_min_max(screen.min, pos2(screen.max.x, t.top())),
                    Rect::from_min_max(pos2(screen.min.x, t.bottom()), screen.max),
                    Rect::from_min_max(pos2(screen.min.x, t.top()), pos2(t.left(), t.bottom())),
                    Rect::from_min_max(pos2(t.right(), t.top()), pos2(screen.max.x, t.bottom())),
                ],
                None => vec![screen],
            };
            for (i, r) in pieces.into_iter().enumerate() {
                if r.is_positive() {
                    ui.painter().rect_filled(r, 0.0, dim);
                    ui.interact(r, egui::Id::unique(("tour-block", i)), Sense::click_and_drag());
                }
            }
        });
    }

    // The outline and the card sit above everything else.
    let card_id = egui::Id::unique("tour-card");
    let size = ctx.memory(|m| m.area_rect(card_id)).map(|r| r.size()).unwrap_or(vec2(CARD_W, 170.0));
    let at = card_position(target, size, screen);
    let mut action: Option<isize> = None;
    let mut skip = false;
    egui::Area::new(card_id).order(egui::Order::Tooltip).fixed_pos(at).show(ctx, |ui| {
        if let Some(t) = target {
            ui.painter().rect_stroke(t, 4.0, Stroke::new(2.0, ACCENT), StrokeKind::Outside);
        }
        egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, ACCENT)).corner_radius(3).inner_margin(egui::Margin::same(18)).show(ui, |ui| {
            ui.set_width(CARD_W - 36.0);
            let total = STEPS.len() - tour.first();
            let n = tour.step - tour.first() + 1;
            ui.label(RichText::new(format!("TOUR · {n} / {total}")).font(mono(9.5)).color(ACCENT));
            ui.add_space(4.0);
            ui.label(RichText::new(step.title).font(sans(17.0)).color(INK));
            ui.add_space(4.0);
            ui.label(RichText::new(step.text).font(sans(13.0)).color(MID));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let skip_text = RichText::new("Skip tour").font(sans(12.5)).color(DIM);
                if ui.add(egui::Label::new(skip_text).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    skip = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if tour.step == 0 {
                        return; // picking a part is the way on
                    }
                    let last = tour.step + 1 == STEPS.len();
                    if key(ui, if last { "Finish" } else { "Next →" }, true, true).clicked() {
                        action = Some(1);
                    }
                    if tour.step > tour.first().max(1) && key(ui, "← Back", false, true).clicked() {
                        action = Some(-1);
                    }
                });
            });
        });
    });
    if skip {
        app.end_tour(false);
    } else if let Some(by) = action {
        app.tour_move(by);
    }
}

const CARD_W: f32 = 360.0;

/// Next to the target: below, above, right or left, whichever fits first;
/// over its middle if none do.
fn card_position(target: Option<Rect>, size: egui::Vec2, screen: Rect) -> egui::Pos2 {
    let gap = 14.0;
    let Some(t) = target else { return screen.center() - size / 2.0 };
    let fits = |p: egui::Pos2| screen.shrink(8.0).contains_rect(Rect::from_min_size(p, size));
    let cx = (t.center().x - size.x / 2.0).clamp(screen.left() + 12.0, screen.right() - size.x - 12.0);
    let cy = (t.center().y - size.y / 2.0).clamp(screen.top() + 12.0, screen.bottom() - size.y - 12.0);
    let options = [
        pos2(cx, t.bottom() + gap),
        pos2(cx, t.top() - gap - size.y),
        pos2(t.right() + gap, cy),
        pos2(t.left() - gap - size.x, cy),
    ];
    options.into_iter().find(|&p| fits(p)).unwrap_or(t.center() - size / 2.0)
}
