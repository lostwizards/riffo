//! Draws a `TabLayout` with an egui `Painter`.

use crate::layout::{drum_row, BarBox, TabLayout, DRUM_ROWS};
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};
use riffo_core::score::*;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub paper: Color32,
    pub ink: Color32,
    pub mid: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub cursor_bar: Color32,
    /// Background of bars marked as learned.
    pub done: Color32,
}

pub struct View<'a> {
    pub score: &'a Score,
    pub layout: &'a TabLayout,
    /// Where the layout's (0,0) is on screen.
    pub origin: Pos2,
    pub theme: Theme,
    /// Playback position: (bar, tick in bar).
    pub cursor: Option<(usize, u32)>,
    pub selection: Option<(usize, usize)>,
    /// Bars marked as learned (index = bar).
    pub done: &'a [bool],
    pub clip: Rect,
}

const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}
fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

impl View<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y)
    }
    fn rect(&self, r: Rect) -> Rect {
        r.translate(self.origin.to_vec2())
    }

    pub fn paint(&self, p: &Painter) {
        let l = self.layout;
        let track = &self.score.tracks[l.track];
        let t = self.theme;

        // Learned bars: very light green, behind everything.
        for bb in l.bars.iter().filter(|bb| self.done.get(bb.bar).copied().unwrap_or(false)) {
            p.rect_filled(self.rect(bb.rect).expand2(vec2(0.0, 16.0)), 0.0, t.done);
        }

        // Selection (loop range)
        if let Some((a, b)) = self.selection {
            for bb in l.bars.iter().filter(|bb| bb.bar >= a && bb.bar <= b) {
                let r = self.rect(bb.rect).expand2(vec2(0.0, 10.0));
                p.rect_filled(r, 0.0, t.accent_soft);
            }
        }

        for (si, sys) in l.systems.iter().enumerate() {
            let sys_rect = self.rect(sys.rect);
            if !sys_rect.intersects(self.clip) {
                continue;
            }
            let bars: Vec<&BarBox> = l.bars.iter().filter(|b| b.system == si).collect();
            let (Some(first), Some(last)) = (bars.first(), bars.last()) else { continue };
            let x0 = first.rect.left();
            let x1 = last.rect.right();

            // Cursor bar tint
            if let Some((cb, _)) = self.cursor {
                if let Some(bb) = bars.iter().find(|b| b.bar == cb) {
                    p.rect_filled(self.rect(bb.rect).expand2(vec2(0.0, 10.0)), 0.0, t.cursor_bar);
                }
            }

            // String lines and labels
            for line in 0..l.lines {
                let y = l.line_y(sys, line);
                p.line_segment([self.at(x0, y), self.at(x1, y)], Stroke::new(1.0, t.line));
                let label = if track.percussion {
                    DRUM_ROWS[line].0.to_string()
                } else {
                    NOTE_NAMES[(track.tuning[line] % 12) as usize].to_string()
                };
                p.text(self.at(x0 - 8.0, y), Align2::RIGHT_CENTER, label, mono(9.5), t.mid);
            }

            // Bar lines, numbers, sections, repeats
            for bb in &bars {
                let r = bb.rect;
                let mb = &self.score.master_bars[bb.bar];
                p.line_segment([self.at(r.left(), r.top()), self.at(r.left(), r.bottom())], Stroke::new(1.0, t.ink));
                p.text(self.at(r.left() + 2.0, r.top() - 14.0), Align2::LEFT_BOTTOM, format!("{}", bb.bar + 1), mono(9.0), t.mid);
                if let Some(section) = &mb.section {
                    let text: String = if section.chars().count() > 28 {
                        format!("{}…", section.chars().take(27).collect::<String>())
                    } else {
                        section.clone()
                    };
                    let g = p.layout_no_wrap(text, sans(11.5), t.paper);
                    let box_r = Rect::from_min_size(self.at(r.left() + 16.0, r.top() - 40.0), g.size() + vec2(10.0, 4.0));
                    p.rect_filled(box_r, 2.0, t.ink);
                    p.galley(box_r.min + vec2(5.0, 2.0), g, t.paper);
                }
                if mb.repeat_start {
                    self.repeat_dots(p, sys, r.left() + 5.0);
                    p.line_segment([self.at(r.left() + 2.5, r.top()), self.at(r.left() + 2.5, r.bottom())], Stroke::new(2.5, t.ink));
                }
                if mb.repeat_count > 0 {
                    self.repeat_dots(p, sys, r.right() - 5.0);
                    p.line_segment([self.at(r.right() - 2.5, r.top()), self.at(r.right() - 2.5, r.bottom())], Stroke::new(2.5, t.ink));
                    if mb.repeat_count > 2 {
                        p.text(self.at(r.right() - 4.0, r.top() - 4.0), Align2::RIGHT_BOTTOM, format!("x{}", mb.repeat_count), mono(9.0), t.ink);
                    }
                }
                if mb.alternate_endings != 0 {
                    let label: Vec<String> = (0..8).filter(|i| mb.alternate_endings & (1 << i) != 0).map(|i| format!("{}.", i + 1)).collect();
                    let y = r.top() - 22.0;
                    p.line_segment([self.at(r.left() + 1.0, y), self.at(r.right() - 1.0, y)], Stroke::new(1.0, t.ink));
                    p.line_segment([self.at(r.left() + 1.0, y), self.at(r.left() + 1.0, y + 8.0)], Stroke::new(1.0, t.ink));
                    p.text(self.at(r.left() + 4.0, y + 1.0), Align2::LEFT_TOP, label.join(" "), mono(9.0), t.ink);
                }
                if let Some(tempo) = mb.tempo {
                    p.text(self.at(r.left() + 2.0, r.top() - 24.0), Align2::LEFT_BOTTOM, format!("♩={}", tempo.round()), sans(10.0), t.mid);
                }
            }
            p.line_segment([self.at(x1, first.rect.top()), self.at(x1, first.rect.bottom())], Stroke::new(1.0, t.ink));
            if sys.last_bar + 1 == self.score.master_bars.len() {
                p.line_segment([self.at(x1 - 3.0, first.rect.top()), self.at(x1 - 3.0, first.rect.bottom())], Stroke::new(1.0, t.ink));
                p.line_segment([self.at(x1, first.rect.top()), self.at(x1, first.rect.bottom())], Stroke::new(3.0, t.ink));
            }

            for bb in &bars {
                self.paint_bar(p, sys, bb);
            }

            // Cursor line
            if let Some((cb, tick)) = self.cursor {
                if let Some((x, bb)) = l.cursor_x(cb, tick) {
                    if bb.system == si {
                        p.line_segment(
                            [self.at(x, bb.rect.top() - 10.0), self.at(x, bb.rect.bottom() + 10.0)],
                            Stroke::new(2.0, t.accent),
                        );
                    }
                }
            }
        }
    }

    fn repeat_dots(&self, p: &Painter, sys: &crate::layout::System, x: f32) {
        let mid = (sys.staff_top + sys.staff_bottom) / 2.0;
        let gap = self.layout.metrics.string_gap;
        for dy in [-gap / 2.0, gap / 2.0] {
            p.circle_filled(self.at(x + 3.0, mid + dy), 1.8, self.theme.ink);
        }
    }

    fn paint_bar(&self, p: &Painter, sys: &crate::layout::System, bb: &BarBox) {
        let l = self.layout;
        let t = self.theme;
        let track = &self.score.tracks[l.track];
        let bar = &track.bars[bb.bar];
        let gap = l.metrics.string_gap;

        // Notes
        for pos in &bb.beats {
            let beat = &bar.voices[pos.voice].beats[pos.index];
            let size = if beat.grace { 8.5 } else { 11.0 };
            let color = if pos.voice == 0 { t.ink } else { t.mid };
            for note in &beat.notes {
                let line = if track.percussion { drum_row(note.fret) } else { (note.string as usize).saturating_sub(1) };
                if line >= l.lines {
                    continue;
                }
                let y = l.line_y(sys, line);
                let label = if track.percussion {
                    if note.fret == 35 || note.fret == 36 { "o".to_string() } else { "x".to_string() }
                } else if note.dead {
                    "x".to_string()
                } else if note.harmonic != Harmonic::None {
                    format!("<{}>", note.fret)
                } else if note.ghost || note.tie {
                    format!("({})", note.fret)
                } else {
                    note.fret.to_string()
                };
                let col = if note.tie { t.mid } else { color };
                let g = p.layout_no_wrap(label, mono(size), col);
                let r = Rect::from_center_size(self.at(pos.x, y), g.size());
                p.rect_filled(r.expand2(vec2(1.5, -1.0)), 0.0, t.paper);
                p.galley(r.min, g, col);
            }
        }

        if track.percussion {
            self.paint_rhythm(p, sys, bb, bar);
            return;
        }

        // Techniques above the staff and between notes
        let above = sys.staff_top - 9.0;
        let main: Vec<(&crate::layout::BeatPos, &Beat)> =
            bb.beats.iter().filter(|b| b.voice == 0).map(|b| (b, &bar.voices[0].beats[b.index])).collect();
        let mut pm_run: Option<(f32, f32)> = None;
        let flush_pm = |run: &mut Option<(f32, f32)>| {
            if let Some((a, b)) = run.take() {
                p.text(self.at(a - 4.0, above), Align2::LEFT_CENTER, "PM", mono(8.5), t.mid);
                if b - a > 22.0 {
                    let dash = Stroke::new(1.0, t.mid);
                    let mut x = a + 14.0;
                    while x < b {
                        p.line_segment([self.at(x, above), self.at((x + 3.0).min(b), above)], dash);
                        x += 6.0;
                    }
                }
            }
        };
        for (i, (pos, beat)) in main.iter().enumerate() {
            let pm = !beat.notes.is_empty() && beat.notes.iter().all(|n| n.palm_mute);
            if pm {
                pm_run = Some(match pm_run {
                    Some((a, _)) => (a, pos.x),
                    None => (pos.x, pos.x),
                });
            } else if !beat.notes.is_empty() {
                flush_pm(&mut pm_run);
            }
            for note in &beat.notes {
                let line = (note.string as usize).saturating_sub(1);
                if line >= l.lines {
                    continue;
                }
                let y = l.line_y(sys, line);
                if note.vibrato {
                    p.text(self.at(pos.x + 4.0, above), Align2::LEFT_CENTER, "~~", mono(10.0), t.ink);
                }
                let ring_before = i > 0 && main[i - 1].1.notes.iter().any(|n| n.let_ring);
                if note.let_ring && !note.vibrato && !ring_before {
                    p.text(self.at(pos.x, above), Align2::LEFT_CENTER, "let ring", mono(8.5), t.mid);
                }
                if note.bend != 0.0 {
                    let label = match (note.bend.abs() * 2.0).round() as i32 {
                        1 => "¼",
                        2 => "½",
                        3 => "¾",
                        4 => "full",
                        n => {
                            if n >= 6 { "1½" } else { "full" }
                        }
                    };
                    let start = self.at(pos.x + 6.0, y - 2.0);
                    let top = self.at(pos.x + 12.0, sys.staff_top - 4.0);
                    p.line(vec![start, pos2(start.x + 5.0, start.y - 2.0), top], Stroke::new(1.0, t.ink));
                    p.arrow(top + vec2(0.0, 6.0), vec2(0.0, -6.0), Stroke::new(1.0, t.ink));
                    p.text(top - vec2(0.0, 3.0), Align2::CENTER_BOTTOM, label, sans(9.0), t.ink);
                }
                // Connect to the next note on the same string for h/p and slides.
                let next = main.get(i + 1).and_then(|(np, nb)| nb.notes.iter().find(|n| n.string == note.string).map(|n| (np, n)));
                if let Some((np, nn)) = next {
                    if note.hammer {
                        let a = self.at(pos.x + 4.0, y - 6.0);
                        let b = self.at(np.x - 4.0, y - 6.0);
                        let mid = pos2((a.x + b.x) / 2.0, a.y - 6.0);
                        p.line(arc(a, mid, b), Stroke::new(1.0, t.ink));
                        let letter = if nn.fret >= note.fret { "h" } else { "p" };
                        p.text(mid - vec2(0.0, 2.0), Align2::CENTER_BOTTOM, letter, mono(8.5), t.ink);
                    }
                    if matches!(note.slide, Slide::Shift | Slide::Legato) {
                        let up = nn.fret >= note.fret;
                        let (dy0, dy1) = if up { (3.0, -3.0) } else { (-3.0, 3.0) };
                        p.line_segment([self.at(pos.x + 7.0, y + dy0), self.at(np.x - 7.0, y + dy1)], Stroke::new(1.0, t.ink));
                    }
                }
                match note.slide {
                    Slide::OutDown => {
                        p.line_segment([self.at(pos.x + 7.0, y - 2.0), self.at(pos.x + 15.0, y + 4.0)], Stroke::new(1.0, t.ink));
                    }
                    Slide::OutUp => {
                        p.line_segment([self.at(pos.x + 7.0, y + 2.0), self.at(pos.x + 15.0, y - 4.0)], Stroke::new(1.0, t.ink));
                    }
                    Slide::InBelow => {
                        p.line_segment([self.at(pos.x - 15.0, y + 4.0), self.at(pos.x - 7.0, y - 2.0)], Stroke::new(1.0, t.ink));
                    }
                    Slide::InAbove => {
                        p.line_segment([self.at(pos.x - 15.0, y - 4.0), self.at(pos.x - 7.0, y + 2.0)], Stroke::new(1.0, t.ink));
                    }
                    _ => {}
                }
            }
            if let Some(text) = &beat.text {
                p.text(self.at(pos.x, sys.staff_top - 22.0), Align2::LEFT_BOTTOM, text, sans(9.5), t.mid);
            }
        }
        flush_pm(&mut pm_run);
        let _ = gap;

        self.paint_rhythm(p, sys, bb, bar);
    }

    /// Stems, beams, flags and rests under the staff.
    fn paint_rhythm(&self, p: &Painter, sys: &crate::layout::System, bb: &BarBox, bar: &Bar) {
        let t = self.theme;
        let top = sys.staff_bottom + 7.0;
        let bottom = top + 18.0;
        let stroke = Stroke::new(1.2, t.ink);
        let mb = &self.score.master_bars[bb.bar];
        let group = if mb.denominator == 8 && mb.numerator.is_multiple_of(3) { TICKS_PER_QUARTER * 3 / 2 } else { TICKS_PER_QUARTER };

        let main: Vec<(&crate::layout::BeatPos, &Beat)> = bb
            .beats
            .iter()
            .filter(|b| b.voice == 0)
            .map(|b| (b, &bar.voices[0].beats[b.index]))
            .filter(|(_, be)| !be.grace)
            .collect();
        if main.iter().all(|(_, b)| b.notes.is_empty()) && main.len() <= 1 {
            // Whole-bar rest
            let x = (bb.rect.left() + bb.rect.right()) / 2.0;
            p.rect_filled(Rect::from_center_size(self.at(x, top + 4.0), vec2(9.0, 3.5)), 0.0, t.ink);
            return;
        }

        let mut i = 0;
        while i < main.len() {
            let (pos, beat) = main[i];
            let value = beat.duration.value;
            if beat.notes.is_empty() {
                self.rest(p, pos.x, top, value);
                i += 1;
                continue;
            }
            if value < 8 {
                let end = if value == 1 { top } else if value == 2 { top + 10.0 } else { bottom };
                if value >= 2 {
                    p.line_segment([self.at(pos.x, top), self.at(pos.x, end)], stroke);
                }
                self.dots(p, pos.x, bottom, beat.duration.dots);
                i += 1;
                continue;
            }
            // Beam group: consecutive notes of 8th or shorter within the same beat.
            let g = pos.start / group;
            let mut j = i;
            while j + 1 < main.len() {
                let (np, nb) = main[j + 1];
                if nb.notes.is_empty() || nb.duration.value < 8 || np.start / group != g {
                    break;
                }
                j += 1;
            }
            for (pp, be) in &main[i..=j] {
                p.line_segment([self.at(pp.x, top), self.at(pp.x, bottom)], stroke);
                self.dots(p, pp.x, bottom, be.duration.dots);
            }
            if i == j {
                // Flag(s)
                for k in 0..beams(value) {
                    let y = bottom - k as f32 * 4.0;
                    p.line_segment([self.at(pos.x, y), self.at(pos.x + 6.0, y - 5.0)], stroke);
                }
            } else {
                let x0 = main[i].0.x;
                let x1 = main[j].0.x;
                p.line_segment([self.at(x0, bottom), self.at(x1, bottom)], Stroke::new(2.5, t.ink));
                for k in 1..4 {
                    // Secondary beams between neighbours that both need them.
                    for w in i..j {
                        let (a, ab) = main[w];
                        let (b, bb2) = main[w + 1];
                        if beams(ab.duration.value) > k && beams(bb2.duration.value) > k {
                            let y = bottom - k as f32 * 4.0;
                            p.line_segment([self.at(a.x, y), self.at(b.x, y)], Stroke::new(2.5, t.ink));
                        } else if beams(ab.duration.value) > k && w == i {
                            let y = bottom - k as f32 * 4.0;
                            p.line_segment([self.at(a.x, y), self.at(a.x + 5.0, y)], Stroke::new(2.5, t.ink));
                        }
                    }
                }
                if let Some((n, _)) = main[i].1.duration.tuplet {
                    p.text(self.at((x0 + x1) / 2.0, bottom + 2.0), Align2::CENTER_TOP, n.to_string(), mono(8.5), t.ink);
                }
            }
            i = j + 1;
        }
    }

    fn dots(&self, p: &Painter, x: f32, y: f32, dots: u8) {
        for d in 0..dots {
            p.circle_filled(self.at(x + 4.0 + d as f32 * 3.5, y - 2.0), 1.3, self.theme.ink);
        }
    }

    fn rest(&self, p: &Painter, x: f32, top: f32, value: u8) {
        let ink = self.theme.ink;
        match value {
            1 => {
                p.rect_filled(Rect::from_center_size(self.at(x, top + 4.0), vec2(8.0, 3.0)), 0.0, ink);
            }
            2 => {
                p.rect_filled(Rect::from_center_size(self.at(x, top + 6.0), vec2(8.0, 3.0)), 0.0, ink);
            }
            4 => {
                let pts = [(1.0, 0.0), (-2.0, 4.0), (2.0, 8.0), (-1.5, 12.0), (1.0, 15.0)];
                let pts: Vec<Pos2> = pts.iter().map(|(dx, dy)| self.at(x + dx, top + 2.0 + dy)).collect();
                p.line(pts, Stroke::new(1.4, ink));
            }
            _ => {
                let n = beams(value);
                p.line_segment([self.at(x + 3.0, top + 2.0), self.at(x - 1.0, top + 8.0 + n as f32 * 3.0)], Stroke::new(1.2, ink));
                for k in 0..n {
                    let y = top + 2.0 + k as f32 * 3.5;
                    p.circle_filled(self.at(x - 1.5, y + 0.5), 1.5, ink);
                    p.line_segment([self.at(x - 1.5, y), self.at(x + 3.0 - k as f32 * 0.6, y)], Stroke::new(1.0, ink));
                }
            }
        }
    }
}

fn beams(value: u8) -> u32 {
    match value {
        8 => 1,
        16 => 2,
        32 => 3,
        64 | 128 => 4,
        _ => 0,
    }
}

fn arc(a: Pos2, mid: Pos2, b: Pos2) -> Vec<Pos2> {
    (0..=8)
        .map(|i| {
            let s = i as f32 / 8.0;
            let p0: Vec2 = a.to_vec2() * (1.0 - s) * (1.0 - s);
            let p1: Vec2 = mid.to_vec2() * 2.0 * (1.0 - s) * s;
            let p2: Vec2 = b.to_vec2() * s * s;
            (p0 + p1 + p2).to_pos2()
        })
        .collect()
}

/// Stroke helper so callers don't need to import StrokeKind.
pub fn outline(p: &Painter, r: Rect, color: Color32) {
    p.rect_stroke(r, 0.0, Stroke::new(1.0, color), StrokeKind::Inside);
}
