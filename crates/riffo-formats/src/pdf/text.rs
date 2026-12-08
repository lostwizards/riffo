//! Rebuilds lines of text from positioned characters.

use super::page::{Glyph, Page};

#[derive(Debug, Clone)]
pub struct Line {
    pub text: String,
    pub x0: f32,
    pub x1: f32,
    /// Baseline.
    pub y: f32,
    pub size: f32,
    pub bold: bool,
}

impl Line {
    pub fn lower(&self) -> String {
        self.text.to_lowercase()
    }
}

/// Horizontal lines of text, top to bottom, left to right.
pub fn lines(page: &Page) -> Vec<Line> {
    let mut glyphs: Vec<&Glyph> = page.glyphs.iter().filter(|g| g.size > 0.5).collect();
    glyphs.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    let mut rows: Vec<Vec<&Glyph>> = Vec::new();
    for g in glyphs {
        let row = rows.iter_mut().rev().take(6).find(|r| {
            let f = r[0];
            (f.y - g.y).abs() < f.size.min(g.size) * 0.3 && (f.size - g.size).abs() < f.size * 0.25
        });
        match row {
            Some(r) => r.push(g),
            None => rows.push(vec![g]),
        }
    }
    let mut out = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        // Split the row where the gap is wide: separate pieces of text.
        let mut piece: Vec<&Glyph> = Vec::new();
        let flush = |piece: &mut Vec<&Glyph>, out: &mut Vec<Line>| {
            if piece.is_empty() {
                return;
            }
            let mut text = String::new();
            let mut prev_end: Option<f32> = None;
            for g in piece.iter() {
                if let Some(end) = prev_end {
                    if g.x - end > g.size * 0.2 && !text.ends_with(' ') && g.ch != ' ' {
                        text.push(' ');
                    }
                }
                text.push(g.ch);
                prev_end = Some(g.x + g.w);
            }
            let text = text.trim().to_string();
            if !text.is_empty() {
                let first = piece[0];
                let last = piece[piece.len() - 1];
                out.push(Line {
                    text,
                    x0: first.x,
                    x1: last.x + last.w,
                    y: first.y,
                    size: first.size,
                    bold: piece.iter().filter(|g| g.bold).count() * 2 > piece.len(),
                });
            }
            piece.clear();
        };
        for g in row {
            if let Some(last) = piece.last() {
                if g.x - (last.x + last.w) > last.size * 1.5 {
                    flush(&mut piece, &mut out);
                }
            }
            piece.push(g);
        }
        flush(&mut piece, &mut out);
    }
    out
}

/// Text written sideways (a staff label turned 90°), read bottom to top.
pub fn vertical_words(page: &Page) -> Vec<(String, f32, f32)> {
    let mut glyphs: Vec<&Glyph> = page.glyphs.iter().collect();
    glyphs.sort_by(|a, b| a.x.total_cmp(&b.x).then(b.y.total_cmp(&a.y)));
    let mut out: Vec<(String, f32, f32, f32)> = Vec::new(); // text, x, last y, size
    for g in glyphs {
        if let Some(last) = out.last_mut() {
            if (last.1 - g.x).abs() < 0.5 && last.2 > g.y && last.2 - g.y < g.size * 1.2 {
                last.0.push(g.ch);
                last.2 = g.y;
                continue;
            }
        }
        out.push((g.ch.to_string(), g.x, g.y, g.size));
    }
    out.into_iter().filter(|w| w.0.chars().count() > 1).map(|(t, x, y, _)| (t, x, y)).collect()
}

/// Rebuilds a page of monospaced text (a printed text tab), keeping columns.
pub fn monospace(page: &Page) -> String {
    let mut widths: Vec<f32> = page.glyphs.iter().filter(|g| g.ch != ' ' && g.w > 0.0).map(|g| g.w).collect();
    if widths.is_empty() {
        return String::new();
    }
    widths.sort_by(f32::total_cmp);
    let cell = widths[widths.len() / 2].max(0.5);
    let left = page.glyphs.iter().map(|g| g.x).fold(f32::MAX, f32::min);
    let mut out = String::new();
    let mut rows: Vec<(f32, f32, Vec<&Glyph>)> = Vec::new();
    let mut glyphs: Vec<&Glyph> = page.glyphs.iter().collect();
    glyphs.sort_by(|a, b| a.y.total_cmp(&b.y));
    for g in glyphs {
        match rows.last_mut() {
            Some((y, size, r)) if (g.y - *y).abs() < *size * 0.4 => r.push(g),
            _ => rows.push((g.y, g.size, vec![g])),
        }
    }
    for (_, _, mut row) in rows {
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut line: Vec<char> = Vec::new();
        for g in row {
            let col = ((g.x - left) / cell).round().max(0.0) as usize;
            if line.len() < col {
                line.resize(col, ' ');
            }
            // A space that lands on an already-filled column adds nothing.
            if line.len() == col || g.ch != ' ' {
                line.push(g.ch);
            }
        }
        out.extend(line);
        out.push('\n');
    }
    out
}
