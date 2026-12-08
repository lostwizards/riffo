//! Gamification UI: the level / XP / streak readout, the badges screen,
//! unlock toasts, section meters and rank tags.

use crate::app::RiffoApp;
use crate::theme::*;
use egui::{pos2, vec2, Align2, Color32, Margin, Rect, RichText, Sense, Stroke, StrokeKind};
use riffo_core::practice::{Badge, Meter, Rank, Unlock, MAX_LEVEL, MAX_REST_TOKENS};
use std::time::{Duration, Instant};

/// How long an unlock stays on screen.
const UNLOCK_SECS: f32 = 2.4;

/// Short monogram drawn inside a badge's hexagon.
fn monogram(b: Badge) -> &'static str {
    match b {
        Badge::FirstRiff => "1",
        Badge::SlowHands => "60",
        Badge::FullSpeed => "100",
        Badge::Overdrive => "120",
        Badge::SectionMaster => "10",
        Badge::SRank => "S",
        Badge::WeekOne => "7D",
        Badge::MonthOne => "30D",
        Badge::Marathon => "60M",
        Badge::LowEnd => "B",
        Badge::FourStrings => "4",
        Badge::Multi => "2X",
        Badge::Collector => "25",
        Badge::NightShift => "0H",
    }
}

fn hexagon(center: egui::Pos2, r: f32) -> Vec<egui::Pos2> {
    (0..6)
        .map(|i| {
            let a = std::f32::consts::FRAC_PI_3 * i as f32 + std::f32::consts::FRAC_PI_6;
            center + vec2(a.cos(), a.sin()) * r
        })
        .collect()
}

/// Badge icon: filled hexagon when unlocked, outlined when locked.
pub fn badge_icon(p: &egui::Painter, center: egui::Pos2, r: f32, badge: Badge, unlocked: bool) {
    let pts = hexagon(center, r);
    if unlocked {
        p.add(egui::Shape::convex_polygon(pts, ACCENT, Stroke::NONE));
    } else {
        p.add(egui::Shape::closed_line(pts, Stroke::new(1.0, DIM)));
    }
    p.text(center, Align2::CENTER_CENTER, monogram(badge), mono(r * 0.62), if unlocked { BG } else { DIM });
}

/// Section meter: a ring filled like a pie by the best clean tempo
/// (○ started · ◔ 50 % · ◑ 75 % · ◕ 90 % · ● mastered).
pub fn meter(p: &egui::Painter, center: egui::Pos2, r: f32, m: Meter) {
    let color = if m == Meter::Mastered { DONE } else { INK };
    p.circle_stroke(center, r, Stroke::new(1.2, if m == Meter::None { DIM } else { color }));
    let fill = m.fill();
    if fill >= 1.0 {
        p.circle_filled(center, r, color);
    } else if fill > 0.0 {
        let steps = 24;
        let mut pts = vec![center];
        for i in 0..=steps {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * fill * i as f32 / steps as f32;
            pts.push(center + vec2(a.cos(), a.sin()) * r);
        }
        // A pie slice under 50 % is convex; above, draw it as two halves.
        if fill <= 0.5 {
            p.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        } else {
            let half = steps / 2;
            let first: Vec<_> = pts[..=half + 1].to_vec();
            let mut second = vec![center];
            second.extend_from_slice(&pts[half + 1..]);
            p.add(egui::Shape::convex_polygon(first, color, Stroke::NONE));
            p.add(egui::Shape::convex_polygon(second, color, Stroke::NONE));
        }
    }
}

/// Rank letter in a small square: S and A light up.
pub fn rank_tag(p: &egui::Painter, rect: Rect, rank: Rank, dimmed: bool) {
    let (fill, fg, border) = match rank {
        _ if dimmed => (PANEL_2, MID, LINE),
        Rank::S => (ACCENT, BG, ACCENT),
        Rank::A => (INK, BG, INK),
        _ => (PANEL_2, INK, LINE),
    };
    p.rect_filled(rect, 2.0, fill);
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, border), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, rank.letter(), mono(rect.height() * 0.62), fg);
}

/// The compact status readout: `LV 07` with an XP bar, the streak, and total
/// practice time.
/// Clicking it opens the badges screen.
pub fn level_lcd(app: &mut RiffoApp, ui: &mut egui::Ui, rect: Rect) {
    let resp = ui.interact(rect, ui.scope_id().with("level-lcd"), Sense::click());
    let p = ui.painter();
    lcd_panel(p, rect);
    if resp.hovered() {
        p.rect_stroke(rect, 2.0, Stroke::new(1.0, MID), StrokeKind::Inside);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let level = app.progress.level();
    let (into, span) = app.progress.level_progress();
    let streak = app.streak();
    let secs = app.totals.2;
    let xp_text = if level >= MAX_LEVEL { "MAX".to_string() } else { format!("{into}/{span} XP") };
    let lv_text = format!("LV {level:02}");
    let streak_text = format!("{:02}D", streak.days);
    let time_text = format!("{:02}H{:02}", secs / 3600, (secs % 3600) / 60);

    // Columns sized from what they hold, so nothing spills into the next one.
    // Wide: the XP bar and count sit beside the level. Narrow (the player's
    // header): the bar runs under the level and the count moves to the tooltip.
    const PAD: f32 = 12.0;
    let width = |text: &str, size: f32| p.layout_no_wrap(text.to_string(), mono(size), INK).size().x;
    let label_w = |text: &str| width(text, 8.5);
    let (lv_w, xp_w) = (width(&lv_text, 16.0), label_w(&xp_text));
    let streak_w = width(&streak_text, 16.0);
    let dots_w = 12.0 + (MAX_REST_TOKENS as f32 - 1.0) * 11.0 + 7.0;
    let col2 = PAD + label_w("STREAK").max(streak_w + dots_w) + PAD;
    let col3 = PAD + label_w("PRACTICED").max(width(&time_text, 16.0)) + PAD;
    let wide_col1 = PAD + lv_w + PAD + xp_w.max(60.0) + PAD;
    let wide = wide_col1 + col2 + col3 <= rect.width();
    let col1 = if wide { wide_col1 } else { PAD + lv_w.max(label_w("LEVEL")) + PAD };
    // Share out what's left, mostly to the XP bar.
    let extra = (rect.width() - col1 - col2 - col3).max(0.0);
    let (col1, col2) = if wide { (col1 + extra * 0.6, col2 + extra * 0.2) } else { (col1 + extra / 3.0, col2 + extra / 3.0) };
    let split = rect.left() + col1;
    let split2 = split + col2;

    // Level and XP bar
    p.text(pos2(rect.left() + PAD, rect.top() + 8.0), Align2::LEFT_TOP, "LEVEL", mono(8.5), ACCENT);
    p.text(pos2(rect.left() + PAD, rect.top() + 19.0), Align2::LEFT_TOP, &lv_text, mono(16.0), INK);
    let f = if span == 0 { 1.0 } else { into as f32 / span as f32 };
    let bar = if wide {
        Rect::from_min_max(pos2(rect.left() + PAD + lv_w + PAD, rect.top() + 26.0), pos2(split - PAD, rect.top() + 30.0))
    } else {
        Rect::from_min_max(pos2(rect.left() + PAD, rect.bottom() - 8.0), pos2(split - PAD, rect.bottom() - 5.0))
    };
    p.rect_filled(bar, 1.0, RAISED);
    p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * f, bar.height())), 1.0, ACCENT);
    if wide {
        p.text(pos2(bar.left(), bar.bottom() + 4.0), Align2::LEFT_TOP, &xp_text, mono(8.5), LCD_DIM);
    }

    // Streak and rest tokens
    p.line_segment([pos2(split, rect.top() + 8.0), pos2(split, rect.bottom() - 8.0)], Stroke::new(1.0, LCD_DIM));
    p.text(pos2(split + PAD, rect.top() + 8.0), Align2::LEFT_TOP, "STREAK", mono(8.5), ACCENT);
    p.text(pos2(split + PAD, rect.top() + 19.0), Align2::LEFT_TOP, &streak_text, mono(16.0), if streak.today_done { INK } else { MID });
    for i in 0..MAX_REST_TOKENS {
        let c = pos2(split + PAD + streak_w + 12.0 + 3.5 + i as f32 * 11.0, rect.top() + 29.0);
        if i < streak.tokens {
            p.circle_filled(c, 3.5, INK);
        } else {
            p.circle_stroke(c, 3.5, Stroke::new(1.0, LCD_DIM));
        }
    }

    // Total practice time
    p.line_segment([pos2(split2, rect.top() + 8.0), pos2(split2, rect.bottom() - 8.0)], Stroke::new(1.0, LCD_DIM));
    p.text(pos2(split2 + PAD, rect.top() + 8.0), Align2::LEFT_TOP, "PRACTICED", mono(8.5), ACCENT);
    p.text(pos2(split2 + PAD, rect.top() + 19.0), Align2::LEFT_TOP, &time_text, mono(16.0), INK);
    let tip = format!(
        "{}{} XP total. Streak: practise 5 min a day; every 7 days earns a rest day (dots).{}",
        if level >= MAX_LEVEL { "Top level. ".to_string() } else { format!("Level {level}: {into} of {span} XP to the next. ") },
        app.progress.xp,
        if streak.today_done { "" } else { " Today isn't counted yet." }
    );
    if resp.on_hover_text(tip).clicked() {
        app.page = crate::app::Page::Progress(crate::app::ProgressTab::Overview);
    }
}

/// Shows queued level-ups and badges one at a time, top centre.
pub fn unlock_toast(app: &mut RiffoApp, ctx: &egui::Context) {
    if app.unlock_shown.as_ref().is_some_and(|(_, at)| at.elapsed().as_secs_f32() > UNLOCK_SECS) {
        app.unlock_shown = None;
    }
    if app.unlock_shown.is_none() {
        if let Some(u) = app.unlocks.pop_front() {
            app.unlock_shown = Some((u, Instant::now()));
        }
    }
    let Some((unlock, _)) = app.unlock_shown else { return };
    egui::Area::new(egui::Id::unique("riffo-unlock"))
        .order(egui::Order::Tooltip)
        .anchor(Align2::CENTER_TOP, vec2(0.0, 74.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(LCD)
                .stroke(Stroke::new(1.0, ACCENT))
                .corner_radius(2)
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                        let (eyebrow, title) = match unlock {
                            Unlock::Badge(b) => {
                                badge_icon(ui.painter(), r.center(), 18.0, b, true);
                                ("BADGE UNLOCKED", b.label().to_string())
                            }
                            Unlock::Level(l) => {
                                ui.painter().rect_filled(r.shrink(2.0), 2.0, ACCENT);
                                ui.painter().text(r.center(), Align2::CENTER_CENTER, format!("{l}"), mono(13.0), BG);
                                ("LEVEL UP", format!("LV {l:02}"))
                            }
                        };
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(eyebrow).font(mono(9.0)).color(ACCENT));
                            ui.label(RichText::new(title).font(mono(14.0)).color(INK));
                        });
                    });
                });
        });
    ctx.request_repaint_after(Duration::from_millis(200));
}

/// The badges screen: level, streak and totals, then a grid of badge tiles.
/// Level, XP, streak, rest days and today's practice, as one LCD strip.
pub fn stats_strip(app: &RiffoApp, ui: &mut egui::Ui) {
    let streak = app.streak();
    let level = app.progress.level();
    let (into, span) = app.progress.level_progress();
    let today = crate::app::local_day_hour().0;
    let today_mins = app.progress.day_secs(today) / 60;
    let (lcd, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
    let p = ui.painter();
    lcd_panel(p, lcd);
    let next = if level >= MAX_LEVEL { "MAX".to_string() } else { format!("{} TO GO", span - into) };
    let cells = [
        ("LEVEL", format!("{level:02}"), next),
        ("XP", format!("{}", app.progress.xp), String::new()),
        ("STREAK", format!("{}D", streak.days), format!("BEST {}D", streak.best)),
        ("REST DAYS", format!("{}", streak.tokens), format!("OF {MAX_REST_TOKENS}")),
        ("TODAY", format!("{today_mins}M"), if streak.today_done { "COUNTED".into() } else { "5M TO COUNT".into() }),
    ];
    let cw = lcd.width() / cells.len() as f32;
    for (i, (label, value, small)) in cells.iter().enumerate() {
        let x = lcd.left() + i as f32 * cw;
        if i > 0 {
            p.line_segment([pos2(x, lcd.top() + 8.0), pos2(x, lcd.bottom() - 8.0)], Stroke::new(1.0, LCD_DIM));
        }
        p.text(pos2(x + 12.0, lcd.top() + 8.0), Align2::LEFT_TOP, *label, mono(8.5), ACCENT);
        p.text(pos2(x + 12.0, lcd.top() + 20.0), Align2::LEFT_TOP, value, mono(18.0), INK);
        if !small.is_empty() {
            p.text(pos2(x + 12.0, lcd.bottom() - 6.0), Align2::LEFT_BOTTOM, small, mono(8.5), LCD_DIM);
        }
    }
}

/// Every badge, unlocked or not, with how to get it.
pub fn badge_grid(app: &RiffoApp, ui: &mut egui::Ui) {
    let unlocked = Badge::ALL.iter().filter(|b| app.progress.has(**b)).count();
    panel_label(ui, &format!("Badges  {unlocked} / {}", Badge::ALL.len()));
    ui.add_space(6.0);
    let cols = 4.0;
    let gap = 10.0;
    let tile_w = ((ui.available_width() - gap * (cols - 1.0)) / cols).floor();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        for b in Badge::ALL {
            let at = app.progress.badges.get(&b).copied();
            tile(ui, tile_w, b, at);
        }
    });
    ui.add_space(14.0);
    ui.label(
        RichText::new("XP: 1 per minute played, 2 per loop (3 at full speed), 10 for bars learned at a new best tempo (15 at 100%), 20 per mastered section, 25 per run-through at full speed.")
            .font(sans(12.0))
            .color(DIM),
    );
}

fn tile(ui: &mut egui::Ui, w: f32, badge: Badge, unlocked_at: Option<u64>) {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 74.0), Sense::hover());
    let p = ui.painter();
    let on = unlocked_at.is_some();
    p.rect_filled(rect, 2.0, if on { PANEL_2 } else { PANEL });
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, if on { ACCENT } else { LINE }), StrokeKind::Inside);
    badge_icon(p, pos2(rect.left() + 30.0, rect.center().y), 20.0, badge, on);
    let x = rect.left() + 58.0;
    p.text(pos2(x, rect.top() + 14.0), Align2::LEFT_TOP, badge.label(), mono(10.5), if on { INK } else { MID });
    let mut job = egui::text::LayoutJob::simple(badge.hint().to_string(), sans(11.5), if on { MID } else { DIM }, rect.right() - x - 8.0);
    job.wrap.max_rows = 2;
    p.galley(pos2(x, rect.top() + 32.0), p.layout_job(job), Color32::PLACEHOLDER);
    if let Some(at) = unlocked_at {
        let date = chrono::DateTime::from_timestamp(at as i64, 0)
            .map(|d| d.with_timezone(&chrono::Local).format("%d %b %Y").to_string().to_uppercase())
            .unwrap_or_default();
        resp.on_hover_text(format!("Unlocked {date}"));
    }
}
