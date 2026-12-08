//! Places bars and beats on the page: bar widths from their rhythm, line
//! wrapping, and the x position of every beat. Pure geometry, no drawing.

use egui::{pos2, Pos2, Rect};
use riffo_core::score::*;

#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    pub string_gap: f32,
    pub above: f32,
    pub below: f32,
    pub system_gap: f32,
    pub left: f32,
    pub margin: f32,
    pub bar_pad_left: f32,
    pub bar_pad_right: f32,
}

impl Default for Metrics {
    fn default() -> Self {
        Metrics {
            string_gap: 13.0,
            above: 42.0,
            below: 34.0,
            system_gap: 18.0,
            left: 24.0,
            margin: 10.0,
            bar_pad_left: 12.0,
            bar_pad_right: 8.0,
        }
    }
}

/// Drum sounds grouped into display rows, top to bottom.
pub const DRUM_ROWS: [(&str, &[u8]); 7] = [
    ("CY", &[49, 51, 52, 53, 55, 57, 59]),
    ("HH", &[42, 44, 46]),
    ("T1", &[48, 50]),
    ("SN", &[37, 38, 39, 40]),
    ("T2", &[45, 47]),
    ("T3", &[41, 43]),
    ("BD", &[35, 36]),
];

pub fn drum_row(key: u8) -> usize {
    DRUM_ROWS.iter().position(|(_, keys)| keys.contains(&key)).unwrap_or(3)
}

#[derive(Debug, Clone)]
pub struct BeatPos {
    pub voice: usize,
    pub index: usize,
    pub x: f32,
    /// Start tick inside the bar.
    pub start: u32,
    pub ticks: u32,
}

#[derive(Debug, Clone)]
pub struct BarBox {
    pub bar: usize,
    pub system: usize,
    /// Staff area of the bar (from top string to bottom string).
    pub rect: Rect,
    pub beats: Vec<BeatPos>,
}

#[derive(Debug, Clone)]
pub struct System {
    pub staff_top: f32,
    pub staff_bottom: f32,
    /// Including the space above and below for marks and rhythm.
    pub rect: Rect,
    pub first_bar: usize,
    pub last_bar: usize,
}

#[derive(Debug, Clone)]
pub struct TabLayout {
    pub track: usize,
    pub width: f32,
    pub height: f32,
    pub lines: usize,
    pub systems: Vec<System>,
    pub bars: Vec<BarBox>,
    pub metrics: Metrics,
}

fn beat_space(ticks: u32) -> f32 {
    if ticks == 0 {
        return 0.0;
    }
    (34.0 * (ticks as f32 / TICKS_PER_QUARTER as f32).powf(0.62)).max(17.0)
}

pub fn line_count(track: &Track) -> usize {
    if track.percussion {
        DRUM_ROWS.len()
    } else {
        track.tuning.len().max(1)
    }
}

pub fn layout(score: &Score, track_index: usize, width: f32, m: Metrics) -> TabLayout {
    let track = &score.tracks[track_index];
    let lines = line_count(track);
    let staff_h = (lines.saturating_sub(1)) as f32 * m.string_gap;
    let usable = (width - m.left - m.margin * 2.0).max(200.0);

    // Natural width and beat offsets of every bar (voice 0 sets the spacing).
    let natural: Vec<(f32, Vec<BeatPos>)> = (0..score.master_bars.len())
        .map(|b| {
            let bar = &track.bars[b];
            let mut beats = Vec::new();
            let mut x = m.bar_pad_left;
            let mut t = 0;
            if let Some(voice) = bar.voices.first() {
                for (i, beat) in voice.beats.iter().enumerate() {
                    let ticks = beat.ticks();
                    beats.push(BeatPos { voice: 0, index: i, x, start: t, ticks });
                    x += if beat.grace { 9.0 } else { beat_space(ticks) };
                    t += ticks;
                }
            }
            // Other voices are placed by time on top of voice 0's spacing.
            for (v, voice) in bar.voices.iter().enumerate().skip(1) {
                let mut t2 = 0;
                for (i, beat) in voice.beats.iter().enumerate() {
                    if !beat.notes.is_empty() {
                        let x2 = x_at_tick(&beats, t2, x);
                        beats.push(BeatPos { voice: v, index: i, x: x2, start: t2, ticks: beat.ticks() });
                    }
                    t2 += beat.ticks();
                }
            }
            let w = if voice_is_empty(bar) { 70.0 } else { x + m.bar_pad_right };
            (w.max(40.0), beats)
        })
        .collect();

    // Greedy line breaking.
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut row: Vec<usize> = Vec::new();
    let mut row_w = 0.0;
    for (b, (w, _)) in natural.iter().enumerate() {
        if !row.is_empty() && row_w + w > usable {
            rows.push(std::mem::take(&mut row));
            row_w = 0.0;
        }
        row.push(b);
        row_w += w;
    }
    if !row.is_empty() {
        rows.push(row);
    }

    let mut systems = Vec::new();
    let mut boxes: Vec<BarBox> = Vec::with_capacity(natural.len());
    let mut y = m.margin;
    let row_count = rows.len();
    for (si, row) in rows.into_iter().enumerate() {
        let total: f32 = row.iter().map(|&b| natural[b].0).sum();
        let last = si + 1 == row_count;
        let stretch = if last && total < usable * 0.75 { 1.0 } else { usable / total.max(1.0) };
        let staff_top = y + m.above;
        let mut x = m.margin + m.left;
        for &b in &row {
            let (w, beats) = &natural[b];
            let bw = w * stretch;
            let beats = beats
                .iter()
                .map(|p| BeatPos { x: x + p.x * stretch, ..p.clone() })
                .collect();
            boxes.push(BarBox {
                bar: b,
                system: si,
                rect: Rect::from_min_max(pos2(x, staff_top), pos2(x + bw, staff_top + staff_h)),
                beats,
            });
            x += bw;
        }
        let h = m.above + staff_h + m.below;
        systems.push(System {
            staff_top,
            staff_bottom: staff_top + staff_h,
            rect: Rect::from_min_max(pos2(m.margin, y), pos2(x, y + h)),
            first_bar: row[0],
            last_bar: *row.last().unwrap(),
        });
        y += h + m.system_gap;
    }

    TabLayout { track: track_index, width, height: y + m.margin, lines, systems, bars: boxes, metrics: m }
}

fn voice_is_empty(bar: &Bar) -> bool {
    bar.voices.iter().all(|v| v.beats.iter().all(|b| b.notes.is_empty()))
        && bar.voices.iter().map(|v| v.beats.len()).sum::<usize>() <= 1
}

fn x_at_tick(beats: &[BeatPos], tick: u32, end_x: f32) -> f32 {
    for (i, b) in beats.iter().enumerate() {
        if b.voice != 0 {
            continue;
        }
        let next_x = beats.get(i + 1).filter(|n| n.voice == 0).map(|n| n.x).unwrap_or(end_x);
        if tick >= b.start && tick < b.start + b.ticks.max(1) {
            let f = (tick - b.start) as f32 / b.ticks.max(1) as f32;
            return b.x + f * (next_x - b.x);
        }
    }
    beats.first().map(|b| b.x).unwrap_or(0.0)
}

impl TabLayout {
    pub fn line_y(&self, system: &System, line: usize) -> f32 {
        system.staff_top + line as f32 * self.metrics.string_gap
    }

    pub fn bar_box(&self, bar: usize) -> Option<&BarBox> {
        self.bars.get(bar).filter(|b| b.bar == bar).or_else(|| self.bars.iter().find(|b| b.bar == bar))
    }

    /// x position of the playback cursor inside a bar.
    pub fn cursor_x(&self, bar: usize, tick: u32) -> Option<(f32, &BarBox)> {
        let bb = self.bar_box(bar)?;
        let main: Vec<&BeatPos> = bb.beats.iter().filter(|b| b.voice == 0 && b.ticks > 0).collect();
        if main.is_empty() {
            return Some((bb.rect.left() + self.metrics.bar_pad_left, bb));
        }
        for (i, b) in main.iter().enumerate() {
            if tick < b.start + b.ticks || i + 1 == main.len() {
                let next_x = main.get(i + 1).map(|n| n.x).unwrap_or(bb.rect.right() - self.metrics.bar_pad_right);
                let f = ((tick.saturating_sub(b.start)) as f32 / b.ticks.max(1) as f32).clamp(0.0, 1.0);
                return Some((b.x + f * (next_x - b.x), bb));
            }
        }
        None
    }

    /// Which bar is under a point: inside a bar's staff area, including the
    /// marks above and the rhythm below it. Empty paper returns `None`.
    pub fn bar_at(&self, p: Pos2) -> Option<usize> {
        let m = self.metrics;
        self.bars
            .iter()
            .find(|b| {
                let r = b.rect;
                p.x >= r.left() && p.x < r.right() && p.y >= r.top() - m.above * 0.7 && p.y <= r.bottom() + m.below * 0.8
            })
            .map(|b| b.bar)
    }

    /// Like `bar_at`, but snaps to the nearest bar of the row (for dragging past the ends).
    pub fn bar_near(&self, p: Pos2) -> Option<usize> {
        if let Some(b) = self.bar_at(p) {
            return Some(b);
        }
        let sys = self.systems.iter().position(|s| p.y >= s.rect.top() - self.metrics.system_gap && p.y <= s.rect.bottom() + self.metrics.system_gap)?;
        let s = &self.systems[sys];
        let first = self.bars.iter().find(|b| b.bar == s.first_bar)?;
        Some(if p.x < first.rect.left() { s.first_bar } else { s.last_bar })
    }

    /// Vertical span of the system that holds `bar`, for scrolling it into view.
    pub fn system_rect_of(&self, bar: usize) -> Option<Rect> {
        let bb = self.bar_box(bar)?;
        Some(self.systems[bb.system].rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use riffo_core::demo::demo_score;

    #[test]
    fn wraps_and_positions_bars() {
        let s = demo_score();
        let wide = layout(&s, 0, 2400.0, Metrics::default());
        let narrow = layout(&s, 0, 500.0, Metrics::default());
        assert!(narrow.systems.len() > wide.systems.len());
        assert_eq!(narrow.bars.len(), 14);
        // Bars are left to right inside a system and don't overlap.
        for w in narrow.bars.windows(2) {
            if w[0].system == w[1].system {
                assert!(w[0].rect.right() <= w[1].rect.left() + 0.01);
            }
        }
        assert_eq!(narrow.lines, 6);
        let bass = layout(&s, 1, 800.0, Metrics::default());
        assert_eq!(bass.lines, 4);
    }

    #[test]
    fn cursor_moves_through_a_bar_and_hit_test_finds_it() {
        let s = demo_score();
        let l = layout(&s, 0, 1200.0, Metrics::default());
        let (x0, _) = l.cursor_x(2, 0).unwrap();
        let (x1, bb) = l.cursor_x(2, 1900).unwrap();
        assert!(x1 > x0);
        assert!(bb.rect.contains(pos2(x1, bb.rect.center().y)));
        assert_eq!(l.bar_at(pos2(x1, bb.rect.center().y)), Some(2));
        // Empty paper below the last line is not a bar.
        assert_eq!(l.bar_at(pos2(x1, l.height - 2.0)), None);
    }
}
