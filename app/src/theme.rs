//! The look: a dark instrument panel, light labels, one signal-orange accent.
//! Only the tab sheet is white paper. Controls are drawn by hand so they look
//! the same on every OS.

use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};

pub const BG: Color32 = Color32::from_rgb(0x11, 0x11, 0x10);
pub const PANEL: Color32 = Color32::from_rgb(0x19, 0x19, 0x18);
pub const PANEL_2: Color32 = Color32::from_rgb(0x22, 0x22, 0x20);
pub const RAISED: Color32 = Color32::from_rgb(0x2A, 0x2A, 0x27);
pub const INK: Color32 = Color32::from_rgb(0xEC, 0xEB, 0xE6);
pub const MID: Color32 = Color32::from_rgb(0x8C, 0x8B, 0x86);
pub const DIM: Color32 = Color32::from_rgb(0x5C, 0x5B, 0x57);
pub const LINE: Color32 = Color32::from_rgb(0x34, 0x33, 0x30);
pub const ACCENT: Color32 = Color32::from_rgb(0xFF, 0x4F, 0x00);
pub const ACCENT_DARK: Color32 = Color32::from_rgb(0x5A, 0x22, 0x08);
pub const LCD: Color32 = Color32::from_rgb(0x08, 0x08, 0x08);
pub const LCD_DIM: Color32 = Color32::from_rgb(0x4A, 0x4A, 0x46);
/// Learned bars: very light green on the sheet, a soft green on dark panels.
pub const DONE_SHEET: Color32 = Color32::from_rgb(0xE2, 0xF3, 0xDC);
pub const DONE: Color32 = Color32::from_rgb(0xB9, 0xE3, 0xAE);
/// The tab sheet stays light.
/// Self-rating colours: rough, OK, clean.
pub const ROUGH: Color32 = Color32::from_rgb(0xE5, 0x5B, 0x4A);
pub const OKAY: Color32 = Color32::from_rgb(0xE6, 0xB8, 0x4C);

pub fn rating_color(r: riffo_core::history::Rating) -> Color32 {
    match r {
        riffo_core::history::Rating::Rough => ROUGH,
        riffo_core::history::Rating::Ok => OKAY,
        riffo_core::history::Rating::Clean => DONE,
    }
}

/// A learned tempo as a colour: red when slow, through amber, to green at 100 %.
pub fn tempo_color(tempo: u16) -> Color32 {
    let lerp = |a: Color32, b: Color32, t: f32| {
        let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
        Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
    };
    let t = tempo as f32;
    if t >= 100.0 {
        DONE
    } else if t >= 75.0 {
        lerp(OKAY, DONE, (t - 75.0) / 25.0)
    } else {
        lerp(ROUGH, OKAY, ((t - 25.0) / 50.0).clamp(0.0, 1.0))
    }
}

pub const PAPER: Color32 = Color32::from_rgb(0xF7, 0xF7, 0xF4);

/// Smallest label size: nothing in the UI goes below this.
const MIN_TEXT: f32 = 10.0;

pub fn mono(size: f32) -> FontId {
    FontId::new(size.max(MIN_TEXT), FontFamily::Monospace)
}
pub fn sans(size: f32) -> FontId {
    FontId::new(size.max(MIN_TEXT + 1.5), FontFamily::Proportional)
}

/// Overall UI scale (text and controls).
pub const ZOOM: f32 = 1.15;

pub fn tab_theme() -> riffo_render::Theme {
    riffo_render::Theme {
        paper: PAPER,
        ink: Color32::from_rgb(0x11, 0x11, 0x11),
        mid: Color32::from_rgb(0x8A, 0x8A, 0x85),
        line: Color32::from_rgb(0xC9, 0xC8, 0xC2),
        accent: ACCENT,
        accent_soft: Color32::from_rgba_unmultiplied(0xFF, 0x4F, 0x00, 38),
        cursor_bar: Color32::from_rgba_unmultiplied(0xFF, 0x4F, 0x00, 16),
        done: DONE_SHEET,
    }
}

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = LCD;
    v.text_edit_bg_color = Some(LCD);
    v.faint_bg_color = PANEL_2;
    v.override_text_color = Some(INK);
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0xFF, 0x4F, 0x00, 90);
    v.selection.stroke = Stroke::new(1.0, INK);
    v.window_corner_radius = CornerRadius::same(2);
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.window_stroke = Stroke::new(1.0, LINE);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(2);
        w.bg_stroke = Stroke::new(1.0, LINE);
        w.fg_stroke = Stroke::new(1.0, INK);
        w.bg_fill = RAISED;
        w.weak_bg_fill = RAISED;
        w.expansion = 0.0;
    }
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, MID);
    v.widgets.active.bg_stroke = Stroke::new(1.0, INK);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.text_cursor.stroke = Stroke::new(2.0, ACCENT);
    // Always dark, whatever the system theme (otherwise egui's light visuals
    // show up in combo boxes and popups on a light-mode Mac).
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.set_zoom_factor(ZOOM);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.interaction.selectable_labels = false;
        s.animation_time = 0.09;
    });
}

/// Rectangular key. `filled` = light key (primary action).
pub fn key(ui: &mut Ui, text: &str, filled: bool, enabled: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_uppercase(), mono(11.0), INK);
    let size = vec2(galley.size().x + 30.0, 34.0);
    key_sized(ui, text, size, filled, enabled)
}

pub fn key_sized(ui: &mut Ui, text: &str, size: Vec2, filled: bool, enabled: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let r = if pressed { rect.translate(vec2(0.0, 1.0)) } else { rect };
    let (bg, fg, border) = match (filled, enabled, hovered) {
        (_, false, _) => (PANEL, DIM, LINE),
        (true, true, true) => (ACCENT, BG, ACCENT),
        (true, true, false) => (INK, BG, INK),
        (false, true, true) => (PANEL_2, INK, MID),
        (false, true, false) => (RAISED, INK, LINE),
    };
    p.rect_filled(r, 2.0, bg);
    p.rect_stroke(r, 2.0, Stroke::new(1.0, border), StrokeKind::Inside);
    p.text(r.center(), Align2::CENTER_CENTER, text.to_uppercase(), mono(10.5), fg);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Square mini key (M / S / − / +).
pub fn mini(ui: &mut Ui, text: &str, on: bool) -> Response {
    mini_colored(ui, text, on, INK)
}

pub fn mini_colored(ui: &mut Ui, text: &str, on: bool, on_color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    let p = ui.painter();
    let border = if on { on_color } else if resp.hovered() { MID } else { LINE };
    p.rect_filled(rect, 2.0, if on { on_color } else { RAISED });
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, border), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, text, mono(11.0), if on { BG } else { INK });
    resp
}

/// Toggle key with an LED that lights orange when on.
pub fn toggle(ui: &mut Ui, text: &str, on: bool) -> Response {
    toggle_sized(ui, text, on, vec2(78.0, 44.0))
}

pub fn toggle_sized(ui: &mut Ui, text: &str, on: bool, size: Vec2) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let border = if on || resp.hovered() { MID } else { LINE };
    p.rect_filled(rect, 2.0, RAISED);
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, border), StrokeKind::Inside);
    let led = pos2(rect.center().x, rect.top() + 13.0);
    led_dot(p, led, on);
    p.text(pos2(rect.center().x, rect.bottom() - 12.0), Align2::CENTER_CENTER, text, mono(9.5), INK);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn led_dot(p: &egui::Painter, at: egui::Pos2, on: bool) {
    if on {
        p.circle_filled(at, 7.0, Color32::from_rgba_unmultiplied(0xFF, 0x4F, 0x00, 50));
    }
    p.circle_filled(at, 4.0, if on { ACCENT } else { ACCENT_DARK });
}

pub enum Glyph {
    Play,
    Pause,
    Stop,
}

/// Round transport key.
pub fn round(ui: &mut Ui, glyph: Glyph, size: f32, accent: bool, enabled: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let c = rect.center();
    let r = size / 2.0 - 0.5;
    let pressed = enabled && resp.is_pointer_button_down_on();
    let rr = if pressed { r - 1.0 } else { r };
    let (fill, border, glyph_color) = if accent {
        (if enabled { ACCENT } else { DIM }, if enabled { ACCENT } else { DIM }, BG)
    } else {
        (RAISED, if resp.hovered() { MID } else { LINE }, INK)
    };
    p.circle_filled(c, rr, fill);
    p.circle_stroke(c, rr, Stroke::new(1.0, border));
    match glyph {
        Glyph::Play => {
            let s = size * 0.16;
            p.add(egui::Shape::convex_polygon(
                vec![pos2(c.x - s * 0.7, c.y - s), pos2(c.x - s * 0.7, c.y + s), pos2(c.x + s * 1.1, c.y)],
                glyph_color,
                Stroke::NONE,
            ));
        }
        Glyph::Pause => {
            let s = size * 0.15;
            for dx in [-s * 0.55, s * 0.55] {
                p.rect_filled(Rect::from_center_size(pos2(c.x + dx, c.y), vec2(s * 0.5, s * 2.0)), 0.0, glyph_color);
            }
        }
        Glyph::Stop => {
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(size * 0.28)), 0.0, glyph_color);
        }
    }
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Horizontal fader. Returns true when the value changed.
pub fn fader(ui: &mut Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, width: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click_and_drag());
    let (lo, hi) = (*range.start(), *range.end());
    let y = rect.center().y;
    let mut changed = false;
    if let Some(pos) = resp.interact_pointer_pos() {
        let nf = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        let v = lo + nf * (hi - lo);
        if (v - *value).abs() > f32::EPSILON {
            *value = v;
            changed = true;
        }
    }
    let p = ui.painter();
    let f = ((*value - lo) / (hi - lo)).clamp(0.0, 1.0);
    let x = rect.left() + f * rect.width();
    p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(2.0, LINE));
    p.line_segment([pos2(rect.left(), y), pos2(x, y)], Stroke::new(2.0, MID));
    let thumb = Rect::from_center_size(pos2(x, y), vec2(10.0, 18.0));
    let hot = resp.hovered() || resp.dragged();
    p.rect_filled(thumb, 1.0, if hot { ACCENT } else { INK });
    p.line_segment([pos2(x, y - 5.0), pos2(x, y + 5.0)], Stroke::new(1.0, if hot { BG } else { MID }));
    changed
}

/// LCD cell: small orange label above a large readout.
pub fn lcd_cell(ui: &mut Ui, rect: Rect, label: &str, value: &str, small: &str) {
    let p = ui.painter();
    p.text(rect.left_top() + vec2(14.0, 9.0), Align2::LEFT_TOP, label, mono(8.5), ACCENT);
    let g = p.layout_no_wrap(value.to_string(), mono(21.0), INK);
    let w = g.size().x;
    p.galley(rect.left_top() + vec2(14.0, 21.0), g, INK);
    if !small.is_empty() {
        p.text(rect.left_top() + vec2(14.0 + w + 2.0, 39.0), Align2::LEFT_BOTTOM, small, mono(11.0), LCD_DIM);
    }
}

/// A black LCD panel with an inset border.
pub fn lcd_panel(p: &egui::Painter, rect: Rect) {
    p.rect_filled(rect, 2.0, LCD);
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, LINE), StrokeKind::Inside);
}

/// A numbered module header like "01  PASTE YOUR LINK".
pub fn module_header(ui: &mut Ui, number: &str, title: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(egui::RichText::new(number).font(mono(11.0)).color(ACCENT));
        ui.label(egui::RichText::new(title.to_uppercase()).font(mono(11.0)).color(INK));
    });
}

/// Section label inside a panel: "SPEED TRAINER ————".
pub fn panel_label(ui: &mut Ui, text: &str) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
    let p = ui.painter();
    let g = p.layout_no_wrap(text.to_uppercase(), mono(9.5), MID);
    let tw = g.size().x;
    p.galley(pos2(rect.left(), rect.center().y - g.size().y / 2.0), g, MID);
    p.line_segment([pos2(rect.left() + tw + 8.0, rect.center().y), pos2(rect.right(), rect.center().y)], Stroke::new(1.0, LINE));
}

/// Instrument tag like [GTR]; `on` = filled.
pub fn tag(p: &egui::Painter, rect: Rect, text: &str, on: bool) {
    p.rect_filled(rect, 2.0, if on { INK } else { RAISED });
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, if on { INK } else { LINE }), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, text, mono(9.5), if on { BG } else { INK });
}

/// −/value/+ stepper used in the practice panel. Returns the delta clicked.
pub fn stepper(ui: &mut Ui, label: &str, value: &str) -> i32 {
    let mut delta = 0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (lr, _) = ui.allocate_exact_size(vec2(66.0, 24.0), Sense::hover());
        ui.painter().text(lr.left_center(), Align2::LEFT_CENTER, label, mono(9.0), MID);
        if mini(ui, "−", false).clicked() {
            delta = -1;
        }
        let (vr, _) = ui.allocate_exact_size(vec2(64.0, 24.0), Sense::hover());
        lcd_panel(ui.painter(), vr);
        ui.painter().text(vr.center(), Align2::CENTER_CENTER, value, mono(12.0), INK);
        if mini(ui, "+", false).clicked() {
            delta = 1;
        }
    });
    delta
}

/// Sidebar toggle icon: a window outline with the left or right column filled
/// (filled = bar shown, outlined = bar hidden). Returns the click response.
pub fn sidebar_button(ui: &mut Ui, right_side: bool, shown: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
    let p = ui.painter();
    let hot = resp.hovered();
    p.rect_filled(rect, 2.0, if hot { PANEL_2 } else { RAISED });
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, if hot { MID } else { LINE }), StrokeKind::Inside);
    let icon = Rect::from_center_size(rect.center(), vec2(18.0, 14.0));
    let color = if hot || shown { INK } else { MID };
    p.rect_stroke(icon, 2.0, Stroke::new(1.3, color), StrokeKind::Inside);
    let col = if right_side {
        Rect::from_min_max(pos2(icon.right() - 6.0, icon.top()), icon.right_bottom())
    } else {
        Rect::from_min_size(icon.min, vec2(6.0, icon.height()))
    };
    if shown {
        p.rect_filled(col, 1.0, color);
    } else {
        let x = if right_side { col.left() } else { col.right() };
        p.line_segment([pos2(x, icon.top()), pos2(x, icon.bottom())], Stroke::new(1.3, color));
    }
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let tip = match (right_side, shown) {
        (false, true) => "Hide tracks and progress  [",
        (false, false) => "Show tracks and progress  [",
        (true, true) => "Hide learning controls  ]",
        (true, false) => "Show learning controls  ]",
    };
    resp.on_hover_text(tip)
}

/// The riff.o mark: an end-repeat sign (dots, thin bar, thick bar), the
/// "go back and play it again" of sheet music. `size` is the bars' height.
pub fn repeat_icon(p: &egui::Painter, center: egui::Pos2, size: f32, color: Color32) {
    // Laid out on a 52-unit-tall grid centred on `center`.
    let u = size / 52.0;
    let bar = |x0: f32, w: f32, r: f32| {
        let rect = Rect::from_min_size(center + vec2(x0, -26.0) * u, vec2(w, 52.0) * u);
        p.rect_filled(rect, r * u, color);
    };
    p.circle_filled(center + vec2(-14.0, -9.0) * u, 5.5 * u, color);
    p.circle_filled(center + vec2(-14.0, 9.0) * u, 5.5 * u, color);
    bar(-3.0, 4.5, 1.5);
    bar(8.0, 11.0, 2.0);
}

/// Allocates room for the repeat sign in a layout and draws it.
pub fn repeat_mark(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size * 0.8, size), Sense::hover());
    repeat_icon(ui.painter(), rect.center(), size, color);
}

/// Small line icon for an instrument, drawn inside `rect` (square works best).
pub fn instrument_icon(p: &egui::Painter, rect: Rect, inst: riffo_core::instrument::Instrument, color: Color32) {
    use riffo_core::instrument::Instrument;
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let line = Stroke::new((s * 0.07).max(1.3), color);
    // Body at lower left, neck towards the upper right.
    let fretted = |body: f32, neck: f32, head: f32| {
        let dir = vec2(1.0, -1.0).normalized();
        let lower = c + vec2(-0.20, 0.20) * s;
        let upper = lower + dir * body * 1.15 * s;
        p.circle_filled(lower, body * s, color);
        p.circle_filled(upper, body * 0.75 * s, color);
        p.circle_filled(lower + dir * body * 0.5 * s, body * 0.32 * s, PANEL);
        let neck_end = lower + dir * neck * s;
        p.line_segment([upper, neck_end], Stroke::new((s * 0.09).max(1.5), color));
        p.line_segment([neck_end, neck_end + dir * head * s], Stroke::new((s * 0.15).max(2.5), color));
    };
    match inst {
        Instrument::Guitar => fretted(0.20, 0.72, 0.14),
        Instrument::Bass => fretted(0.18, 0.82, 0.12),
        Instrument::Ukulele => fretted(0.16, 0.50, 0.12),
        Instrument::Drums => {
            let w = s * 0.70;
            let top = Rect::from_center_size(c - vec2(0.0, s * 0.10), vec2(w, s * 0.22));
            let shell = Rect::from_min_max(pos2(top.left(), top.center().y), pos2(top.right(), c.y + s * 0.26));
            p.rect_filled(shell, 0.0, color);
            p.add(egui::Shape::ellipse_filled(pos2(c.x, shell.bottom()), vec2(w / 2.0, s * 0.11), color));
            p.add(egui::Shape::ellipse_filled(top.center(), vec2(w / 2.0, s * 0.11), PANEL));
            p.add(egui::Shape::ellipse_stroke(top.center(), vec2(w / 2.0, s * 0.11), line));
            // Sticks
            p.line_segment([c + vec2(-0.05, -0.20) * s, c + vec2(-0.36, -0.44) * s], line);
            p.line_segment([c + vec2(0.05, -0.20) * s, c + vec2(0.36, -0.44) * s], line);
        }
        Instrument::Other => {
            // An eighth note.
            let head = c + vec2(-0.10, 0.22) * s;
            p.add(egui::Shape::ellipse_filled(head, vec2(s * 0.15, s * 0.11), color));
            let stem_x = head.x + s * 0.13;
            p.line_segment([pos2(stem_x, head.y), pos2(stem_x, c.y - s * 0.36)], line);
            p.line_segment([pos2(stem_x, c.y - s * 0.36), pos2(stem_x + s * 0.20, c.y - s * 0.16)], line);
        }
    }
}
