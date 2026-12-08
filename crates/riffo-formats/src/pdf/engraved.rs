//! Engraved tabs (Guitar Pro, MuseScore… exported to PDF).
//!
//! Fret numbers are real text sitting on the tab staff lines; everything
//! musical in the standard-notation staff above (noteheads, stems, beams,
//! flags, dots, rests) is drawn as shapes. The rhythm is read from those
//! shapes: hollow or filled heads, stems, the number of beams or flags, dots.
//! A bar whose note lengths don't add up falls back to the spacing of its
//! notes, and the score is then flagged `approximate_rhythm`.

use super::page::{Page, Rect, Shape};
use super::text;
use super::words::{self, Word};
use crate::text_tab::{pick_tuning, InstrumentHint};
use riffo_core::score::*;

// ---------------------------------------------------------------- geometry

#[derive(Debug, Clone, Copy)]
struct HSeg {
    y: f32,
    x0: f32,
    x1: f32,
    stroke: bool,
}

#[derive(Debug, Clone, Copy)]
struct VSeg {
    x: f32,
    y0: f32,
    y1: f32,
}

#[derive(Debug, Clone)]
pub struct Staff {
    pub lines: Vec<f32>,
    pub x0: f32,
    pub x1: f32,
    pub space: f32,
    pub tab: bool,
    pub id: usize,
}

impl Staff {
    fn top(&self) -> f32 {
        self.lines[0]
    }
    fn bottom(&self) -> f32 {
        *self.lines.last().unwrap()
    }
}

fn segments(page: &Page) -> (Vec<HSeg>, Vec<VSeg>) {
    let mut h = Vec::new();
    let mut v = Vec::new();
    for s in &page.shapes {
        for sub in &s.subs {
            if s.stroke {
                for w in sub.pts.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    let (dx, dy) = ((b.0 - a.0).abs(), (b.1 - a.1).abs());
                    if dy < 0.3 && dx > 1.0 {
                        h.push(HSeg { y: (a.1 + b.1) / 2.0, x0: a.0.min(b.0), x1: a.0.max(b.0), stroke: true });
                    } else if dx < 0.3 && dy > 1.0 {
                        v.push(VSeg { x: (a.0 + b.0) / 2.0, y0: a.1.min(b.1), y1: a.1.max(b.1) });
                    }
                }
            }
            if s.fill && sub.curves == 0 && sub.pts.len() <= 5 {
                let b = sub.bbox;
                if b.h() < 1.3 && b.w() > 4.0 {
                    h.push(HSeg { y: b.cy(), x0: b.x0, x1: b.x1, stroke: false });
                } else if b.w() < 1.6 && b.h() > 3.0 {
                    v.push(VSeg { x: b.cx(), y0: b.y0, y1: b.y1 });
                }
            }
        }
    }
    (h, v)
}

/// Long horizontal lines (staff lines), joining the pieces they're drawn in.
fn long_lines(h: &[HSeg], page_width: f32) -> Vec<HSeg> {
    let mut segs: Vec<HSeg> = h.to_vec();
    segs.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut groups: Vec<Vec<HSeg>> = Vec::new();
    for s in segs {
        match groups.last_mut() {
            Some(g) if (g[0].y - s.y).abs() < 0.35 => g.push(s),
            _ => groups.push(vec![s]),
        }
    }
    let mut out = Vec::new();
    for mut g in groups {
        g.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut run: Option<HSeg> = None;
        for s in g {
            match run.as_mut() {
                // Tab lines are broken around the fret numbers.
                Some(r) if s.x0 <= r.x1 + 45.0 => r.x1 = r.x1.max(s.x1),
                _ => {
                    if let Some(r) = run.take() {
                        out.push(r);
                    }
                    run = Some(s);
                }
            }
        }
        if let Some(r) = run {
            out.push(r);
        }
    }
    out.retain(|l| l.x1 - l.x0 >= page_width * 0.2);
    out.sort_by(|a, b| a.y.total_cmp(&b.y));
    out
}

fn staves(lines: &[HSeg]) -> Vec<Staff> {
    let mut out: Vec<Staff> = Vec::new();
    let mut cur: Vec<HSeg> = Vec::new();
    let finish = |cur: &mut Vec<HSeg>, out: &mut Vec<Staff>| {
        if (4..=8).contains(&cur.len()) {
            let space = (cur[cur.len() - 1].y - cur[0].y) / (cur.len() - 1) as f32;
            out.push(Staff {
                lines: cur.iter().map(|l| l.y).collect(),
                x0: cur.iter().map(|l| l.x0).fold(f32::MAX, f32::min),
                x1: cur.iter().map(|l| l.x1).fold(f32::MIN, f32::max),
                space,
                tab: false,
                id: 0,
            });
        }
        cur.clear();
    };
    let mut used = vec![false; lines.len()];
    for i in 0..lines.len() {
        if used[i] {
            continue;
        }
        cur.push(lines[i]);
        used[i] = true;
        let mut spacing: Option<f32> = None;
        for j in i + 1..lines.len() {
            if used[j] {
                continue;
            }
            let last = cur[cur.len() - 1];
            let l = lines[j];
            let d = l.y - last.y;
            if d < 0.5 {
                continue;
            }
            // Same start; the end may differ where a line is broken by a run of numbers.
            let overlap = l.x1.min(cur[0].x1) - l.x0.max(cur[0].x0);
            let aligned = (l.x0 - cur[0].x0).abs() < 8.0 && overlap >= 0.6 * (cur[0].x1 - cur[0].x0).max(l.x1 - l.x0);
            let ok = match spacing {
                None => (3.0..=20.0).contains(&d),
                Some(s) => (d - s).abs() < s * 0.12,
            };
            if aligned && ok {
                spacing.get_or_insert(d);
                cur.push(l);
                used[j] = true;
            } else if spacing.is_some_and(|s| d > s * 1.2) || d > 20.0 {
                break;
            }
        }
        finish(&mut cur, &mut out);
    }
    out.sort_by(|a, b| a.top().total_cmp(&b.top()));
    for (i, s) in out.iter_mut().enumerate() {
        s.id = i;
    }
    out
}

// ---------------------------------------------------------------- tab numbers

#[derive(Debug, Clone)]
struct TabNum {
    x0: f32,
    x1: f32,
    string: u8,
    fret: u8,
    paren: bool,
    dead: bool,
    harmonic: bool,
}

impl TabNum {
    fn cx(&self) -> f32 {
        (self.x0 + self.x1) / 2.0
    }
}

#[derive(Debug, Clone)]
struct Column {
    cx: f32,
    nums: Vec<TabNum>,
}

fn is_tab_char(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, 'x' | 'X' | '(' | ')' | '<' | '>')
}

/// Fret numbers on `staff`.
fn tab_numbers(page: &Page, staff: &Staff) -> Vec<TabNum> {
    let mut per_string: Vec<Vec<&super::page::Glyph>> = vec![Vec::new(); staff.lines.len()];
    for g in &page.glyphs {
        if !is_tab_char(g.ch) || g.x < staff.x0 - 2.0 || g.x > staff.x1 + 2.0 {
            continue;
        }
        let cy = g.y - g.size * 0.36;
        if let Some((i, d)) = staff.lines.iter().enumerate().map(|(i, y)| (i, (cy - y).abs())).min_by(|a, b| a.1.total_cmp(&b.1)) {
            if d < staff.space * 0.4 {
                per_string[i].push(g);
            }
        }
    }
    let mut out = Vec::new();
    for (i, mut gs) in per_string.into_iter().enumerate() {
        gs.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut groups: Vec<Vec<&super::page::Glyph>> = Vec::new();
        for g in gs {
            match groups.last_mut() {
                // The digits of one number touch; two numbers side by side ("12 14") have a gap.
                // (Kerning may pull "11" slightly together.)
                Some(grp) if g.x - (grp.last().unwrap().x + grp.last().unwrap().w) < g.size * 0.06 => grp.push(g),
                _ => groups.push(vec![g]),
            }
        }
        for grp in groups {
            let s: String = grp.iter().map(|g| g.ch).collect();
            let has_digit = s.chars().any(|c| c.is_ascii_digit());
            let dead = s.contains(['x', 'X']);
            if !has_digit && !dead {
                continue;
            }
            // Ignore stray glyphs that only happen to sit on a line (bar numbers are above the staff).
            let marks: Vec<&&super::page::Glyph> = grp.iter().filter(|g| g.ch.is_ascii_digit() || g.ch == 'x' || g.ch == 'X').collect();
            // Crowded tabs can print two numbers touching ("1210" for 12 then 10): no fret
            // has more than two digits, so longer runs are cut into frets of at most 24.
            let mut chunks: Vec<&[&&super::page::Glyph]> = Vec::new();
            let mut rest: &[&&super::page::Glyph] = &marks;
            while !rest.is_empty() {
                let pair = rest.len() >= 2
                    && rest[0].ch.is_ascii_digit()
                    && rest[1].ch.is_ascii_digit()
                    && rest[0].ch != '0'
                    && (rest.len() == 2 || format!("{}{}", rest[0].ch, rest[1].ch).parse::<u32>().is_ok_and(|v| v <= 24));
                let n = if pair { 2 } else { 1 };
                chunks.push(&rest[..n]);
                rest = &rest[n..];
            }
            for c in chunks {
                let digits: String = c.iter().map(|g| g.ch).filter(char::is_ascii_digit).collect();
                out.push(TabNum {
                    x0: c.iter().map(|g| g.x).fold(f32::MAX, f32::min),
                    x1: c.iter().map(|g| g.x + g.w).fold(f32::MIN, f32::max),
                    string: i as u8 + 1,
                    fret: digits.parse::<u32>().unwrap_or(0).min(36) as u8,
                    paren: s.contains('(') || s.contains(')'),
                    dead: c.iter().any(|g| g.ch == 'x' || g.ch == 'X'),
                    harmonic: s.contains('<'),
                });
            }
        }
    }
    out
}

fn columns(nums: Vec<TabNum>, size: f32) -> Vec<Column> {
    let mut nums = nums;
    nums.sort_by(|a, b| a.cx().total_cmp(&b.cx()));
    let mut cols: Vec<Column> = Vec::new();
    for n in nums {
        match cols.last_mut() {
            Some(c) if (n.cx() - c.cx).abs() < size * 0.55 && !c.nums.iter().any(|m| m.string == n.string) => {
                c.nums.push(n);
                c.cx = c.nums.iter().map(TabNum::cx).sum::<f32>() / c.nums.len() as f32;
            }
            _ => cols.push(Column { cx: n.cx(), nums: vec![n] }),
        }
    }
    cols
}

// ---------------------------------------------------------------- notation

#[derive(Debug, Clone)]
struct Head {
    r: Rect,
    hollow: bool,
    wide: bool,
}

#[derive(Debug, Clone)]
enum EventKind {
    Notes,
    Rest,
}

/// Something that takes time in the notation staff: a chord or a rest.
#[derive(Debug, Clone)]
struct Event {
    x: f32,
    /// x of every head (to match against tab columns).
    xs: Vec<f32>,
    ticks: Option<u32>,
    kind: EventKind,
    /// A whole-bar rest lasts the whole bar whatever the time signature.
    whole_bar: bool,
    accent: bool,
    staccato: bool,
    fermata: bool,
}

/// Vertical extent of a straight polygon at `x`.
fn span_at(pts: &[(f32, f32)], x: f32) -> Option<(f32, f32)> {
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    let n = pts.len();
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let (xa, xb) = (a.0.min(b.0), a.0.max(b.0));
        if x < xa - 0.01 || x > xb + 0.01 {
            continue;
        }
        let y = if (b.0 - a.0).abs() < 1e-3 {
            lo = lo.min(a.1.min(b.1));
            hi = hi.max(a.1.max(b.1));
            continue;
        } else {
            a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0)
        };
        lo = lo.min(y);
        hi = hi.max(y);
    }
    (lo <= hi).then_some((lo, hi))
}

struct Beam {
    pts: Vec<(f32, f32)>,
    r: Rect,
}

fn classify_heads(shapes: &[&Shape], s: f32) -> Vec<Head> {
    let mut heads: Vec<Head> = Vec::new();
    for sh in shapes {
        let r = sh.bbox;
        if !sh.fill || sh.subs.is_empty() || sh.subs.len() > 2 {
            continue;
        }
        if !(0.8 * s..=1.25 * s).contains(&r.h()) || !(1.0 * s..=2.0 * s).contains(&r.w()) || sh.subs[0].curves < 2 {
            continue;
        }
        let hollow = sh.subs.len() == 2 && sh.subs[0].bbox.contains(&sh.subs[1].bbox, 0.2);
        if sh.subs.len() == 2 && !hollow {
            continue;
        }
        // The same head drawn twice (some PDFs paint everything twice).
        if heads.iter().any(|h| (h.r.x0 - r.x0).abs() < 0.3 && (h.r.y0 - r.y0).abs() < 0.3) {
            continue;
        }
        heads.push(Head { r, hollow, wide: r.w() > 1.45 * s });
    }
    heads
}

/// Reads the rhythm of one notation staff (or of the rhythm marks under a tab staff).
fn notation_events(page: &Page, vsegs: &[VSeg], staff: &Staff, y_lo: f32, y_hi: f32, x0: f32, x1: f32) -> Vec<Event> {
    let s = staff.space;
    let inside = |r: &Rect| r.x0 >= x0 - 1.0 && r.x1 <= x1 + 1.0 && r.y0 >= y_lo && r.y1 <= y_hi;
    let shapes: Vec<&Shape> = page.shapes.iter().filter(|sh| sh.fill && inside(&sh.bbox)).collect();
    let heads = classify_heads(&shapes, s);

    let mut beams: Vec<Beam> = Vec::new();
    let mut dots: Vec<Rect> = Vec::new();
    for sh in &shapes {
        let r = sh.bbox;
        if sh.subs.len() == 1 && sh.subs[0].curves == 0 && (4..=5).contains(&sh.subs[0].pts.len()) && r.w() >= 0.8 * s {
            if let Some((lo, hi)) = span_at(&sh.subs[0].pts, r.cx()) {
                let t = hi - lo;
                if (0.3 * s..=0.9 * s).contains(&t) {
                    beams.push(Beam { pts: sh.subs[0].pts.clone(), r });
                    continue;
                }
            }
        }
        if (0.2 * s..=0.6 * s).contains(&r.w()) && (0.2 * s..=0.6 * s).contains(&r.h()) && sh.subs[0].curves >= 2 {
            dots.push(r);
        }
    }

    let stems: Vec<VSeg> = vsegs
        .iter()
        .copied()
        .filter(|v| v.x >= x0 && v.x <= x1 && v.y0 >= y_lo - 1.0 && v.y1 <= y_hi + 1.0 && (v.y1 - v.y0) >= 1.5 * s && (v.y1 - v.y0) <= 14.0 * s)
        .collect();

    let mut used = vec![false; heads.len()];
    let mut events: Vec<Event> = Vec::new();
    let mut stem_xs: Vec<f32> = Vec::new();
    let mut taken_stems: Vec<f32> = Vec::new();
    for st in &stems {
        if taken_stems.iter().any(|&x| (x - st.x).abs() < 0.2 * s) {
            continue; // drawn twice
        }
        let mine: Vec<usize> = (0..heads.len())
            .filter(|&i| {
                let h = &heads[i];
                ((h.r.x0 - st.x).abs() < 0.3 * s || (h.r.x1 - st.x).abs() < 0.3 * s) && h.r.cy() >= st.y0 - 0.7 * s && h.r.cy() <= st.y1 + 0.7 * s
            })
            .collect();
        if mine.is_empty() {
            continue;
        }
        let mid = (st.y0 + st.y1) / 2.0;
        let heads_low = mine.iter().map(|&i| heads[i].r.cy()).sum::<f32>() / mine.len() as f32 > mid;
        // The head must sit at one end of the stem.
        let end = if heads_low { st.y1 } else { st.y0 };
        if !mine.iter().any(|&i| (heads[i].r.cy() - end).abs() < 1.0 * s) {
            continue;
        }
        taken_stems.push(st.x);
        let tip = if heads_low { st.y0 } else { st.y1 };
        for &i in &mine {
            used[i] = true;
        }
        stem_xs.push(st.x);
        let hollow = mine.iter().any(|&i| heads[i].hollow);

        // Beams crossing the stem near its free end.
        let mut beam_ys: Vec<f32> = Vec::new();
        for b in &beams {
            if st.x < b.r.x0 - 0.6 || st.x > b.r.x1 + 0.6 {
                continue;
            }
            let x = st.x.clamp(b.r.x0 + 0.01, b.r.x1 - 0.01);
            let Some((lo, hi)) = span_at(&b.pts, x) else { continue };
            let c = (lo + hi) / 2.0;
            if c >= st.y0 - 0.4 * s && c <= st.y1 + 0.4 * s && (c - tip).abs() < 3.5 * s && !beam_ys.iter().any(|y| (y - c).abs() < 0.25 * s) {
                beam_ys.push(c);
            }
        }
        // Flags hang off the free end of a stem.
        let mut flags = 0;
        let mut flag_boxes: Vec<Rect> = Vec::new();
        for sh in &shapes {
            let r = sh.bbox;
            if sh.subs.first().map(|p| p.curves).unwrap_or(0) < 2 || heads.iter().any(|h| h.r == r) {
                continue;
            }
            if (r.x0 - st.x).abs() < 0.4 * s
                && (0.4 * s..=1.9 * s).contains(&r.w())
                && (1.4 * s..=5.5 * s).contains(&r.h())
                && tip >= r.y0 - 0.4 * s
                && tip <= r.y1 + 0.4 * s
                && !flag_boxes.iter().any(|f| (f.y0 - r.y0).abs() < 0.2 && (f.x0 - r.x0).abs() < 0.2)
            {
                flag_boxes.push(r);
                // One flag per hook: either drawn as separate subpaths or as one taller shape.
                flags += if r.h() < 3.3 * s { 1 } else { 2 }.max(sh.subs.len().min(4));
            }
        }
        let value = if hollow { 2 } else { (4u32 << (beam_ys.len() + flags).min(4)) as u8 };
        let right = mine.iter().map(|&i| heads[i].r.x1).fold(f32::MIN, f32::max);
        let d = count_dots(&dots, &heads, right, mine.iter().map(|&i| heads[i].r.cy()), s);
        let xs: Vec<f32> = mine.iter().map(|&i| heads[i].r.cx()).collect();
        events.push(Event { x: st.x, xs, ticks: Some(Duration::dotted(value, d).ticks()), kind: EventKind::Notes, whole_bar: false, accent: false, staccato: false, fermata: false });
    }

    // Heads without a stem: whole notes (stacked into chords).
    let mut free: Vec<&Head> = heads.iter().enumerate().filter(|(i, _)| !used[*i]).map(|(_, h)| h).collect();
    free.sort_by(|a, b| a.r.x0.total_cmp(&b.r.x0));
    let mut groups: Vec<Vec<&Head>> = Vec::new();
    for h in free {
        match groups.last_mut() {
            Some(g) if h.r.x0 < g.iter().map(|x| x.r.x1).fold(f32::MIN, f32::max) + 0.2 * s => g.push(h),
            _ => groups.push(vec![h]),
        }
    }
    for g in groups {
        // A filled head always has a stem: a filled blob without one is some other sign (an accent…).
        if !g.iter().any(|h| h.hollow) {
            continue;
        }
        let value = if g.iter().any(|h| h.hollow && h.wide) { 1 } else { 2 };
        let right = g.iter().map(|h| h.r.x1).fold(f32::MIN, f32::max);
        let d = count_dots(&dots, &heads, right, g.iter().map(|h| h.r.cy()), s);
        let xs: Vec<f32> = g.iter().map(|h| h.r.cx()).collect();
        let x = g.iter().map(|h| h.r.x0).fold(f32::MAX, f32::min) + 0.5 * s;
        events.push(Event { x, xs, ticks: Some(Duration::dotted(value, d).ticks()), kind: EventKind::Notes, whole_bar: false, accent: false, staccato: false, fermata: false });
    }

    // Rests: single shapes inside the staff that are none of the above.
    let start = content_start(&shapes, &heads, staff);
    for sh in &shapes {
        let r = sh.bbox;
        if sh.subs.len() != 1 || r.x0 < start || r.cy() < staff.top() - 0.2 * s || r.cy() > staff.bottom() + 0.2 * s {
            continue;
        }
        if heads.iter().any(|h| h.r == r) || beams.iter().any(|b| b.r == r) || dots.contains(&r) {
            continue;
        }
        if stem_xs.iter().any(|&x| (r.x0 - x).abs() < 0.45 * s || (r.x1 - x).abs() < 0.3 * s) {
            continue; // a flag
        }
        // An accidental (straight lines, or a few curves for a flat) sits just left of a head.
        if sh.subs[0].curves < 12 && heads.iter().any(|h| h.r.x0 >= r.x1 - 0.3 * s && h.r.x0 <= r.x1 + 1.6 * s && h.r.y0 < r.y1 && h.r.y1 > r.y0) {
            continue;
        }
        let curves = sh.subs[0].curves;
        let (w, h) = (r.w() / s, r.h() / s);
        let mut whole_bar = false;
        let block = (0.3..=0.75).contains(&h) && (0.9..=2.2).contains(&w) && curves <= 4 && sh.subs[0].pts.len() <= 10;
        // A half rest sits on a line, a whole rest hangs from one.
        let sits = staff.lines.iter().any(|y| (r.y1 - y).abs() < 0.2 * s);
        let hangs = staff.lines.iter().any(|y| (r.y0 - y).abs() < 0.2 * s);
        let value: u8 = if block && (curves == 0 || sits != hangs) {
            let middle = staff.lines[staff.lines.len() / 2];
            if hangs && !sits || !sits && r.cy() < middle {
                whole_bar = true;
                1
            } else {
                2
            }
        } else if curves >= 3 && w < 1.5 {
            match h {
                // A 16th rest is as tall as a quarter rest but wider.
                h if (2.4..3.4).contains(&h) && w / h > 0.42 => 16,
                h if (2.4..3.4).contains(&h) => 4,
                h if (1.5..2.4).contains(&h) => 8,
                h if (3.4..4.6).contains(&h) => 16,
                h if (4.6..6.0).contains(&h) => 32,
                _ => continue,
            }
        } else {
            continue;
        };
        if events.iter().any(|e| matches!(e.kind, EventKind::Rest) && (e.x - r.cx()).abs() < 0.3 * s) {
            continue; // drawn twice
        }
        let d = count_dots(&dots, &heads, r.x1, std::iter::once(r.cy() - 0.5 * s), s);
        events.push(Event { x: r.cx(), xs: vec![], ticks: Some(Duration::dotted(value, d).ticks()), kind: EventKind::Rest, whole_bar, accent: false, staccato: false, fermata: false });
    }
    events.sort_by(|a, b| a.x.total_cmp(&b.x));

    // Accents (">"), staccato dots and fermatas over or under the notes.
    let head_rects: Vec<Rect> = heads.iter().enumerate().filter(|(i, _)| used[*i]).map(|(_, h)| h.r).collect();
    let nearest = |events: &mut Vec<Event>, x: f32, reach: f32, notes_only: bool| -> Option<usize> {
        events
            .iter()
            .enumerate()
            .filter(|(_, e)| !notes_only || matches!(e.kind, EventKind::Notes))
            .map(|(i, e)| (i, e.xs.iter().map(|hx| (hx - x).abs()).fold((e.x - x).abs(), f32::min)))
            .filter(|(_, d)| *d < reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    };
    let mut dots_used = vec![false; dots.len()];
    for sh in &shapes {
        let r = sh.bbox;
        if head_rects.contains(&r) {
            continue;
        }
        let one = sh.subs.len() == 1;
        // Accent: a ">" about a head wide, drawn as a filled outline.
        if one && sh.subs[0].curves >= 6 && (1.1 * s..=1.8 * s).contains(&r.w()) && (0.6 * s..=1.2 * s).contains(&r.h()) {
            if let Some(i) = nearest(&mut events, r.cx(), 1.2 * s, true) {
                events[i].accent = true;
            }
            continue;
        }
        // Fermata: an arch with a dot under it (one shape or two).
        let arch = (1.6 * s..=3.4 * s).contains(&r.w()) && (0.7 * s..=1.9 * s).contains(&r.h()) && sh.subs[0].curves >= 2;
        if arch && (r.y1 < staff.top() - 0.3 * s || r.y0 > staff.bottom() + 0.3 * s) {
            let dot_inside = sh.subs.iter().skip(1).any(|d| d.bbox.w() < 0.7 * s && (d.bbox.cx() - r.cx()).abs() < 0.4 * s)
                || dots.iter().any(|d| (d.cx() - r.cx()).abs() < 0.4 * s && r.contains(d, 0.5));
            if dot_inside {
                if let Some(i) = nearest(&mut events, r.cx(), 1.6 * s, false) {
                    events[i].fermata = true;
                }
            }
        }
    }
    // Staccato: a dot right above or below a head (a rhythm dot sits to its right).
    for (k, d) in dots.iter().enumerate() {
        let on_head = head_rects.iter().any(|h| (h.cx() - d.cx()).abs() < 0.45 * s && (d.cy() < h.y0 - 0.2 * s || d.cy() > h.y1 + 0.2 * s) && (d.cy() - h.cy()).abs() < 4.0 * s);
        let in_head_column = head_rects.iter().any(|h| d.cx() > h.x0 && d.cx() < h.x1 && d.cy() > h.y0 && d.cy() < h.y1);
        if on_head && !in_head_column && !dots_used[k] {
            if let Some(i) = nearest(&mut events, d.cx(), 1.0 * s, true) {
                events[i].staccato = true;
                dots_used[k] = true;
            }
        }
    }
    events
}

fn count_dots(dots: &[Rect], heads: &[Head], right: f32, ys: impl Iterator<Item = f32>, s: f32) -> u8 {
    let ys: Vec<f32> = ys.collect();
    // A dot past the next head belongs to that one.
    let limit = heads.iter().map(|h| h.r.x0).filter(|&x| x > right + 0.1 * s).fold(right + 1.8 * s, f32::min);
    let mut xs: Vec<f32> = dots
        .iter()
        .filter(|d| d.x0 >= right - 0.1 * s && d.x0 <= limit && ys.iter().any(|y| (d.cy() - y).abs() < 0.75 * s))
        .map(|d| d.x0)
        .collect();
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < 0.4 * s);
    xs.len().min(2) as u8
}

/// Where the music starts: after the clef, key and time signature.
fn content_start(shapes: &[&Shape], heads: &[Head], staff: &Staff) -> f32 {
    let s = staff.space;
    let mut items: Vec<Rect> = shapes
        .iter()
        .map(|sh| sh.bbox)
        .filter(|r| r.cy() > staff.top() - 2.5 * s && r.cy() < staff.bottom() + 2.5 * s && r.w() < 5.0 * s)
        .collect();
    items.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut cursor = staff.x0;
    for r in items {
        if r.x1 <= cursor {
            continue;
        }
        if r.x0 > cursor + 1.7 * s || heads.iter().any(|h| h.r == r) {
            break;
        }
        cursor = r.x1;
    }
    cursor
}

// ---------------------------------------------------------------- assembling bars

#[derive(Debug, Clone)]
enum Item {
    /// Tab notes with the length read from the notation (if any).
    Notes(Column, Option<u32>),
    /// A note in the notation with no fret number: held from the previous beat.
    Held(u32),
    /// A fret number squeezed right before the next one on its string, with no
    /// notation of its own (the small grace notes aren't read): a grace note.
    Grace(Column),
    Rest(u32, bool),
}

/// Playing marks of one tab staff, by position.
#[derive(Debug, Clone, Default)]
struct Marks {
    palm: Vec<(f32, f32)>,
    /// (x0 of the fret number, string, slide).
    slides: Vec<(f32, u8, Slide)>,
    /// (x of the column, semitones).
    bends: Vec<(f32, f32)>,
    /// x of the columns that are hammered on / pulled off to the next one.
    hammers: Vec<f32>,
    vibrato: Vec<(f32, f32)>,
    let_ring: Vec<(f32, f32)>,
    /// x of a written loudness (the nearest beat gets it).
    dynamics: Vec<(f32, Dynamic)>,
    hairpins: Vec<(f32, f32, Hairpin)>,
    /// From the notation: x of accented / staccato / held (fermata) notes.
    accents: Vec<f32>,
    staccato: Vec<f32>,
    fermatas: Vec<f32>,
}

#[derive(Debug, Clone, Default)]
struct RawBar {
    items: Vec<(f32, Item)>,
    x0: f32,
    x1: f32,
    section: Option<String>,
    tempo: Option<f32>,
    /// A swing / straight marking starting at this bar.
    feel: Option<TripletFeel>,
    marks: std::rc::Rc<Marks>,
    repeat_start: bool,
    /// Closes a repeat: total number of times (2 unless "x3"…).
    repeat_end: Option<u8>,
    endings: u8,
    targets: Vec<Target>,
    jump: Option<Jump>,
    /// Under "rit." / "accel." (true = slowing down).
    gradual: Option<bool>,
    a_tempo: bool,
}

fn merge(cols: Vec<Column>, events: Vec<Event>, tol: f32, grace_gap: f32) -> Vec<(f32, Item)> {
    // Numbers and notes both run left to right, so pair them in order: the cheapest
    // alignment where matches never cross. (Greedy nearest-first pairing swaps two
    // notes whose heads crowd together, e.g. a second drawn 7pt apart.)
    let (cn, en) = (cols.len(), events.len());
    let dist = |ci: usize, ei: usize| -> Option<f32> {
        let (c, e) = (&cols[ci], &events[ei]);
        if !matches!(e.kind, EventKind::Notes) {
            return None;
        }
        let d = e.xs.iter().map(|x| (x - c.cx).abs()).fold((e.x - c.cx).abs(), f32::min);
        (d < tol).then_some(d)
    };
    // cost[i][j]: best cost of the first i columns against the first j events;
    // leaving something unmatched costs `tol`.
    let mut cost = vec![vec![0f32; en + 1]; cn + 1];
    for i in 0..=cn {
        for j in 0..=en {
            if i == 0 || j == 0 {
                cost[i][j] = (i + j) as f32 * tol;
                continue;
            }
            let mut best = cost[i - 1][j].min(cost[i][j - 1]) + tol;
            if let Some(d) = dist(i - 1, j - 1) {
                best = best.min(cost[i - 1][j - 1] + d);
            }
            cost[i][j] = best;
        }
    }
    let mut col_ev: Vec<Option<usize>> = vec![None; cn];
    let mut ev_used = vec![false; en];
    let (mut i, mut j) = (cn, en);
    while i > 0 && j > 0 {
        if dist(i - 1, j - 1).is_some_and(|d| (cost[i - 1][j - 1] + d - cost[i][j]).abs() < 1e-3) {
            col_ev[i - 1] = Some(j - 1);
            ev_used[j - 1] = true;
            i -= 1;
            j -= 1;
        } else if (cost[i - 1][j] + tol - cost[i][j]).abs() < 1e-3 {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    let mut out: Vec<(f32, Item)> = Vec::new();
    for (ci, c) in cols.into_iter().enumerate() {
        let ticks = col_ev[ci].and_then(|ei| events[ei].ticks);
        out.push((c.cx, Item::Notes(c, ticks)));
    }
    for (ei, e) in events.into_iter().enumerate() {
        if ev_used[ei] {
            continue;
        }
        match e.kind {
            EventKind::Notes => out.push((e.x, Item::Held(e.ticks.unwrap_or(0)))),
            EventKind::Rest => out.push((e.x, Item::Rest(e.ticks.unwrap_or(0), e.whole_bar))),
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    for i in 0..out.len().saturating_sub(1) {
        let (Item::Notes(c, None), (nx, Item::Notes(next, _))) = (&out[i].1, &out[i + 1]) else { continue };
        if nx - c.cx < grace_gap && c.nums.iter().any(|n| next.nums.iter().any(|m| m.string == n.string)) {
            out[i].1 = Item::Grace(c.clone());
        }
    }
    out
}

fn item_ticks(item: &Item) -> Option<u32> {
    match item {
        Item::Notes(_, t) => *t,
        Item::Held(t) => Some(*t).filter(|&t| t > 0),
        Item::Rest(t, _) => Some(*t).filter(|&t| t > 0),
        Item::Grace(_) => Some(0),
    }
}

/// Splits a length into plain note values (the first is played, the rest tied).
fn split_ticks(mut t: u32) -> Vec<Duration> {
    let mut out = Vec::new();
    while t >= 60 {
        let d = [1u8, 2, 4, 8, 16, 32, 64]
            .iter()
            .flat_map(|&v| [Duration::dotted(v, 1), Duration::new(v)])
            .find(|d| d.ticks() <= t)
            .unwrap_or(Duration::new(64));
        t -= d.ticks();
        out.push(d);
    }
    out
}

/// The same note held on (tied), without the effects of its attack.
fn held_on(n: &Note) -> Note {
    Note { tie: true, slide: Slide::None, bend: 0.0, hammer: false, accent: false, staccato: false, ghost: false, ..n.clone() }
}

/// Index of the item nearest to `x` (within `reach`).
fn nearest_item(items: &[(f32, Item)], x: f32, reach: f32, wanted: impl Fn(&Item) -> bool) -> Option<usize> {
    items
        .iter()
        .enumerate()
        .filter(|(_, (_, it))| wanted(it))
        .map(|(i, (ix, _))| (i, (ix - x).abs()))
        .filter(|(_, d)| *d < reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

fn build_voice(bar: &RawBar, lengths: &[u32], prev: &mut Vec<Note>) -> Voice {
    let mut voice = Voice::default();
    let m = &bar.marks;
    let notes_item = |it: &Item| matches!(it, Item::Notes(..));
    let any_item = |it: &Item| !matches!(it, Item::Grace(_));
    let flagged = |xs: &[f32], reach: f32, wanted: &dyn Fn(&Item) -> bool| -> Vec<usize> { xs.iter().filter(|x| **x >= bar.x0 - 1.0 && **x < bar.x1 + 1.0).filter_map(|x| nearest_item(&bar.items, *x, reach, wanted)).collect() };
    let accented = flagged(&m.accents, 8.0, &notes_item);
    let short = flagged(&m.staccato, 8.0, &notes_item);
    let held = flagged(&m.fermatas, 14.0, &any_item);
    let mut loud: Vec<(usize, Dynamic)> = m
        .dynamics
        .iter()
        .filter(|(x, _)| *x >= bar.x0 - 2.0 && *x < bar.x1)
        .filter_map(|(x, d)| nearest_item(&bar.items, *x, f32::MAX, any_item).map(|i| (i, *d)))
        .collect();
    loud.sort_by_key(|l| l.0);
    for (k, ((x, item), &len)) in bar.items.iter().zip(lengths).enumerate() {
        let palm = m.palm.iter().any(|(a, b)| x >= a && x <= b);
        let ring = m.let_ring.iter().any(|(a, b)| x >= a && x <= b);
        let hairpin = m.hairpins.iter().find(|(a, b, _)| x >= a && x <= b).map(|h| h.2);
        let notes: Vec<Note> = match item {
            Item::Notes(col, _) | Item::Grace(col) => {
                let bend = m.bends.iter().find(|(bx, _)| (bx - col.cx).abs() < 1.0).map(|b| b.1).unwrap_or(0.0);
                let hammer = m.hammers.iter().any(|hx| (hx - col.cx).abs() < 1.0);
                let vibrato = m.vibrato.iter().any(|(a, b)| col.cx >= *a && col.cx <= *b);
                let mut ns: Vec<Note> = col
                    .nums
                    .iter()
                    .map(|n| {
                        let slide = m.slides.iter().find(|(sx, string, _)| *string == n.string && (sx - n.x0).abs() < 1.0).map(|s| s.2).unwrap_or_default();
                        // In parentheses: held over from the same note before, else a ghost note.
                        let tie = n.paren && prev.iter().any(|p| p.string == n.string && p.fret == n.fret);
                        Note {
                            string: n.string,
                            fret: n.fret,
                            tie,
                            ghost: n.paren && !tie,
                            accent: accented.contains(&k),
                            staccato: short.contains(&k),
                            let_ring: ring,
                            dead: n.dead,
                            harmonic: if n.harmonic { Harmonic::Natural } else { Harmonic::None },
                            palm_mute: palm,
                            slide,
                            bend,
                            hammer,
                            vibrato,
                        }
                    })
                    .collect();
                ns.sort_by_key(|n| n.string);
                ns
            }
            Item::Held(_) => prev.iter().map(held_on).collect(),
            Item::Rest(..) => Vec::new(),
        };
        if matches!(item, Item::Grace(_)) {
            voice.beats.push(Beat { duration: Duration::new(32), notes: notes.clone(), grace: true, ..Default::default() });
            continue;
        }
        let dynamic = loud.iter().rev().find(|l| l.0 == k).map(|l| l.1);
        // Triplets have a length of their own; anything else is split into plain values.
        let parts = Duration::from_ticks(len).map(|d| vec![d]).unwrap_or_else(|| split_ticks(len));
        for (j, d) in parts.into_iter().enumerate() {
            let first = j == 0;
            let notes = if first { notes.clone() } else { notes.iter().map(held_on).collect() };
            voice.beats.push(Beat { duration: d, notes, dynamic: dynamic.filter(|_| first), hairpin, fermata: held.contains(&k), ..Default::default() });
        }
        if !notes.is_empty() {
            *prev = notes;
        } else if matches!(item, Item::Rest(..)) {
            prev.clear();
        }
    }
    if voice.beats.is_empty() {
        voice.beats.push(Beat { duration: Duration::new(1), ..Default::default() });
    }
    voice
}

/// Lengths from the spacing of the notes, on a 16th grid.
fn lengths_from_spacing(bar: &RawBar, total: u32) -> Vec<u32> {
    let n = bar.items.len();
    let slots = (total / 240).max(1);
    if n == 0 {
        return vec![];
    }
    if n as u32 > slots {
        let each = total / n as u32;
        return (0..n).map(|i| if i + 1 == n { total - each * (n as u32 - 1) } else { each }).collect();
    }
    let first = bar.items[0].0;
    let lead = (first - bar.x0).max(0.0);
    let (a, b) = (first, (bar.x1 - lead * 0.5).max(first + 1.0));
    let mut pos: Vec<u32> = bar.items.iter().map(|(x, _)| (((x - a) / (b - a)) * slots as f32).round() as u32).collect();
    pos[0] = 0;
    for i in 1..n {
        if pos[i] <= pos[i - 1] {
            pos[i] = pos[i - 1] + 1;
        }
    }
    if pos[n - 1] >= slots {
        let step = slots / n as u32;
        pos = (0..n as u32).map(|i| i * step.max(1)).collect();
    }
    pos.push(slots);
    pos.windows(2).map(|w| (w[1] - w[0]) * 240).collect()
}

// ---------------------------------------------------------------- the score

struct System {
    staves: Vec<Staff>,
}

fn systems(page_staves: Vec<Staff>, vsegs: &[VSeg]) -> Vec<System> {
    let mut out: Vec<System> = Vec::new();
    for st in page_staves {
        let joined = out.last().is_some_and(|sys| {
            let prev = sys.staves.last().unwrap();
            let left = prev.x0.min(st.x0);
            vsegs.iter().any(|v| v.x <= left + 4.0 && v.x >= left - 25.0 && v.y0 <= prev.top() + 1.5 && v.y1 >= st.bottom() - 1.5)
                || page_shapes_bracket(sys, &st)
        });
        if joined {
            out.last_mut().unwrap().staves.push(st);
        } else {
            out.push(System { staves: vec![st] });
        }
    }
    out
}

/// A notation staff is always tied to the tab staff right under it.
fn page_shapes_bracket(sys: &System, st: &Staff) -> bool {
    let prev = sys.staves.last().unwrap();
    !prev.tab && st.tab && st.top() - prev.bottom() < prev.space * 14.0
}

fn tempo_in(text: &str) -> Option<f32> {
    let i = text.find('=')?;
    let digits: String = text[i + 1..].trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
    let v: f32 = digits.parse().ok()?;
    (20.0..=400.0).contains(&v).then_some(v)
}

fn hint_from(text: &str) -> Option<InstrumentHint> {
    let t = text.to_lowercase();
    if t.contains("bass") || t.contains("bajo") || t.contains("basso") {
        Some(InstrumentHint::Bass)
    } else if t.contains("ukulele") || t.contains("uke") {
        Some(InstrumentHint::Ukulele)
    } else if t.contains("guit") || t.contains("gtr") || t.contains("-gt") || t.contains("chitarra") {
        Some(InstrumentHint::Guitar)
    } else {
        None
    }
}

/// "Tuning: D A D G B E", "Drop D"… written low to high. `None` for standard tuning.
fn declared_tuning(lines: &[String]) -> Option<String> {
    for l in lines {
        let low = l.to_lowercase();
        if !low.contains("tuning") && !low.contains("drop") {
            continue;
        }
        if low.contains("drop d") {
            return Some("D A D G B E".into());
        }
        if low.contains("standard") && !low.contains(':') {
            return None;
        }
        let after = l.split_once(':').map(|(_, r)| r).unwrap_or(l);
        let names: Vec<&str> = after
            .split(|c: char| c.is_whitespace() || c == ',' || c == '-')
            .filter(|w| {
                let mut ch = w.chars();
                matches!(ch.next(), Some('A'..='G')) && matches!(ch.next(), None | Some('#') | Some('b'))
            })
            .collect();
        if names.len() >= 4 {
            return Some(names.join(" "));
        }
    }
    None
}

/// Reads an engraved tab. `None` when the pages hold no tab staff.
pub fn read(pages: &[Page]) -> Option<Score> {
    let mut tracks_bars: Vec<Vec<RawBar>> = Vec::new();
    let mut track_strings: Vec<usize> = Vec::new();
    let mut labels: Vec<String> = Vec::new();
    let mut first_page_text: Vec<String> = Vec::new();
    let mut title = String::new();
    let mut tempo: Option<f32> = None;
    let mut page_tempo: Option<f32> = None;
    let mut bars_so_far = 0usize;

    for (pi, page) in pages.iter().enumerate() {
        let (hsegs, vsegs) = segments(page);
        let longs = long_lines(&hsegs, page.width);
        if std::env::var_os("RIFFO_PDF_LINES").is_some() {
            for l in &longs {
                eprintln!("page {} line y={:.1} x {:.0}-{:.0}", pi + 1, l.y, l.x0, l.x1);
            }
        }
        let mut stv = staves(&longs);
        if stv.is_empty() {
            continue;
        }
        let mut nums_cache: Vec<Vec<TabNum>> = Vec::new();
        for st in stv.iter_mut() {
            let nums = tab_numbers(page, st);
            st.tab = st.lines.len() != 5 || nums.len() >= 2;
            nums_cache.push(if st.tab { nums } else { Vec::new() });
        }
        if std::env::var_os("RIFFO_PDF_DEBUG").is_some() {
            for st in &stv {
                eprintln!("page {} staff {} lines {:?} x {:.0}-{:.0} tab {}", pi + 1, st.id, st.lines.iter().map(|y| y.round()).collect::<Vec<_>>(), st.x0, st.x1, st.tab);
            }
        }
        let text_lines = text::lines(page);
        if pi == 0 || first_page_text.is_empty() {
            first_page_text.extend(text_lines.iter().map(|l| l.text.clone()));
            if title.is_empty() {
                let top = stv[0].top();
                if let Some(l) = text_lines
                    .iter()
                    .filter(|l| l.y < top && l.text.chars().any(char::is_alphabetic) && !l.text.contains('='))
                    .max_by(|a, b| a.size.total_cmp(&b.size))
                {
                    title = l.text.clone();
                }
            }
        }
        if page_tempo.is_none() {
            // "♩ = 130" printed under the title, however far above the music.
            let top = stv[0].top();
            page_tempo = text_lines.iter().filter(|l| l.y < top).find_map(|l| tempo_in(&l.text));
        }
        let verticals = text::vertical_words(page);
        let mut above = 0.0f32;
        for sys in systems(stv.clone(), &vsegs) {
            let feel = swing_mark(page, &text_lines, above, sys.staves[0].top());
            above = sys.staves.last().unwrap().bottom();
            let tabs: Vec<&Staff> = sys.staves.iter().filter(|s| s.tab).collect();
            if tabs.is_empty() {
                continue;
            }
            let lead = tabs[0];
            // Bar lines of the first tab staff; the other staves line up with them.
            let mut xs: Vec<f32> = vsegs
                .iter()
                .filter(|v| v.x > lead.x0 - 2.0 && v.x < lead.x1 + 2.0 && v.y0 <= lead.top() + 1.5 && v.y1 >= lead.bottom() - 1.5)
                .map(|v| v.x)
                .collect();
            xs.sort_by(f32::total_cmp);
            xs.dedup_by(|a, b| (*a - *b).abs() < lead.space * 0.6);
            if xs.first().is_none_or(|&x| x > lead.x0 + 4.0) {
                xs.insert(0, lead.x0);
            }
            if xs.last().is_some_and(|&x| x < lead.x1 - 4.0) {
                xs.push(lead.x1);
            }
            let edges: Vec<(f32, f32)> = xs.windows(2).map(|w| (w[0], w[1])).filter(|(a, b)| b - a > lead.space).collect();
            if edges.is_empty() {
                continue;
            }
            let sys_top = sys.staves[0].top();
            let sys_space = sys.staves[0].space;

            // Sections and tempo marks written above the system.
            let mut sections: Vec<(f32, String)> = Vec::new();
            let mut tempos: Vec<(f32, f32)> = Vec::new();
            for l in &text_lines {
                if l.y > sys_top - 0.2 * sys_space || l.y < sys_top - 9.0 * sys_space {
                    continue;
                }
                if let Some(t) = tempo_in(&l.text) {
                    tempos.push((l.x0, t));
                } else if l.bold && l.y > sys_top - 6.0 * sys_space && l.text.chars().any(char::is_alphabetic) {
                    sections.push((l.x0, l.text.clone()));
                }
            }

            // Repeat signs, endings, jumps and tempo words of this system (they go on the first track).
            let sys_bottom = sys.staves.last().unwrap().bottom();
            let signs = repeat_signs(page, &sys.staves[0]);
            let mut sys_words: Vec<(f32, f32, Word)> = Vec::new();
            for l in &text_lines {
                if l.y < sys_top - 9.0 * sys_space || l.y > sys_bottom + 5.0 * sys_space || l.x1 < lead.x0 || l.x0 > lead.x1 {
                    continue;
                }
                let Some(w) = words::word(&l.text) else { continue };
                let end = match w {
                    // A dashed line may carry it on ("rit. - - - -").
                    Word::Rit | Word::Accel => {
                        let mut end = l.x1;
                        let mut dashes: Vec<&HSeg> = hsegs.iter().filter(|h| h.stroke && (h.y - (l.y - 0.3 * l.size)).abs() < 0.6 * l.size && h.x0 >= l.x1 - 1.0).collect();
                        dashes.sort_by(|a, b| a.x0.total_cmp(&b.x0));
                        for d in dashes {
                            if d.x0 <= end + 2.0 * l.size {
                                end = end.max(d.x1);
                            }
                        }
                        end
                    }
                    // The bracket over an ending.
                    Word::Ending(_) => hsegs
                        .iter()
                        .filter(|h| h.stroke && h.y < l.y && h.y > l.y - 2.0 * l.size && h.x0 > l.x0 - 1.5 * l.size && h.x0 < l.x0 + 0.5 * l.size)
                        .map(|h| h.x1)
                        .fold(l.x1, f32::max),
                    _ => l.x1,
                };
                if !matches!(w, Word::LetRing) {
                    sys_words.push((l.x0, end, w));
                }
            }

            for (k, tab) in tabs.iter().enumerate() {
                if tracks_bars.len() <= k {
                    tracks_bars.push(vec![RawBar { x1: 1.0, ..Default::default() }; bars_so_far]);
                    track_strings.push(tab.lines.len());
                }
                if labels.len() <= k {
                    // The staff's name, written left of it on its first system.
                    let notation_top = sys.staves.iter().filter(|s| !s.tab && s.bottom() < tab.top()).map(|s| s.top()).next_back().unwrap_or(tab.top());
                    let mut label = String::new();
                    for l in &text_lines {
                        if l.x1 < tab.x0 && l.y > notation_top - tab.space && l.y < tab.bottom() + tab.space && l.text.chars().any(char::is_alphabetic) {
                            label = l.text.clone();
                        }
                    }
                    for (w, x, y) in &verticals {
                        if *x < tab.x0 && *y > notation_top - tab.space && *y < tab.bottom() + tab.space {
                            label = w.clone();
                        }
                    }
                    labels.push(label);
                }
                let notation = sys
                    .staves
                    .iter()
                    .filter(|s| !s.tab && s.bottom() < tab.top()).rfind(|s| !tabs.iter().any(|t| t.top() > s.bottom() && t.top() < tab.top()));
                let ti = tab.id;
                let nums = &nums_cache[ti];
                let size = page.glyphs.iter().filter(|g| g.ch.is_ascii_digit()).map(|g| g.size).fold(0.0, f32::max).max(tab.space);

                let band_top = notation.map(|n| n.bottom()).unwrap_or(tab.top() - 6.0 * tab.space);
                let mut marks = staff_marks(page, &text_lines, &hsegs, tab, nums, size, band_top);
                let (mut events_all, zone) = match notation {
                    Some(n) => {
                        let y_lo = n.top() - 7.0 * n.space;
                        let y_hi = (n.bottom() + 7.0 * n.space).min(tab.top() - 0.3 * tab.space);
                        (notation_events(page, &vsegs, n, y_lo, y_hi, n.x0, n.x1), (y_lo, tab.top() - 0.3 * tab.space, n.space))
                    }
                    None => {
                        // Rhythm marks under the tab staff: treat the tab staff as the staff.
                        let y_lo = tab.bottom() + 0.2 * tab.space;
                        let y_hi = tab.bottom() + 6.0 * tab.space;
                        (rhythm_under_tab(page, &vsegs, tab, y_lo, y_hi), (y_lo, y_hi + 2.0 * tab.space, tab.space * 0.7))
                    }
                };
                apply_tuplets(page, &mut events_all, zone, tab.x0, tab.x1, size);
                for e in &events_all {
                    let x = if e.xs.is_empty() { e.x } else { e.xs.iter().sum::<f32>() / e.xs.len() as f32 };
                    if e.accent {
                        marks.accents.push(x);
                    }
                    if e.staccato {
                        marks.staccato.push(x);
                    }
                    if e.fermata {
                        marks.fermatas.push(x);
                    }
                }
                let marks = std::rc::Rc::new(marks);

                for (bi, &(x0, x1)) in edges.iter().enumerate() {
                    let cols = columns(nums.iter().filter(|n| n.cx() > x0 && n.cx() < x1).cloned().collect(), size);
                    let evs: Vec<Event> = events_all.iter().filter(|e| e.x > x0 + 0.5 && e.x < x1 - 0.5).cloned().collect();
                    let tol = notation.map(|n| n.space).unwrap_or(tab.space) * 1.4;
                    if std::env::var_os("RIFFO_PDF_DEBUG").is_some() {
                        eprintln!("bar {} x {x0:.0}-{x1:.0}", tracks_bars[k].len() + 1);
                        for e in &evs {
                            eprintln!("   ev x={:.1} {:?} t={:?} xs={:?}", e.x, e.kind, e.ticks, e.xs.iter().map(|x| x.round()).collect::<Vec<_>>());
                        }
                        for c in &cols {
                            eprintln!("   col x={:.1} {:?}", c.cx, c.nums.iter().map(|n| (n.string, n.fret)).collect::<Vec<_>>());
                        }
                    }
                    let items = merge(cols, evs, tol, 1.3 * size);
                    let section = if k == 0 {
                        sections.iter().filter(|(x, _)| *x >= x0 - sys_space * 2.0 && *x < x1 - sys_space).map(|(_, t)| t.clone()).next()
                    } else {
                        None
                    };
                    let bar_tempo = tempos.iter().filter(|(x, _)| *x >= x0 - 30.0 && *x < x1).map(|(_, t)| *t).next();
                    if bi == 0 && tempo.is_none() && k == 0 {
                        tempo = bar_tempo.or_else(|| tempos.first().map(|t| t.1));
                    }
                    let feel = if bi == 0 { feel } else { None };
                    let mut raw = RawBar { items, x0, x1, section, tempo: bar_tempo, feel, marks: marks.clone(), ..Default::default() };
                    if k == 0 {
                        let s = sys_space;
                        let first = bi == 0;
                        let last = bi + 1 == edges.len();
                        // A start sign at the bar line (or after the clef on the first bar).
                        raw.repeat_start = signs.iter().any(|&(x, start)| start && x >= x0 - s && (x < x0 + 1.5 * s || (first && x < x1 - 2.0 * s && raw.items.first().is_none_or(|it| x < it.0))));
                        let closes = signs.iter().any(|&(x, start)| !start && x > x1 - 2.5 * s && x <= x1 + s) || (last && signs.iter().any(|&(x, start)| !start && x > x1 - 2.5 * s));
                        if closes {
                            let times = sys_words.iter().find_map(|&(a, b, w)| match w {
                                Word::Times(n) if b > x1 - 6.0 * s && a < x1 + 3.0 * s => Some(n),
                                _ => None,
                            });
                            raw.repeat_end = Some(times.unwrap_or(2));
                        }
                        for &(a, b, w) in &sys_words {
                            let at_end = b - 1.0 >= x0 && b - 1.0 < x1;
                            let at_start = a + 1.0 >= x0 && a + 1.0 < x1;
                            match w {
                                Word::Jump(j) if at_end => raw.jump = Some(j),
                                Word::Target(Target::Fine) if at_end => raw.targets.push(Target::Fine),
                                Word::Target(t) if at_start && t != Target::Fine => raw.targets.push(t),
                                // An ending covers every bar under its bracket.
                                Word::Ending(bits) if a < x1 - s && b > x0 + s => raw.endings |= bits,
                                Word::Rit | Word::Accel if a < x1 - s && b > x0 + s => raw.gradual = Some(matches!(w, Word::Rit)),
                                Word::ATempo if at_start => raw.a_tempo = true,
                                _ => {}
                            }
                        }
                    }
                    tracks_bars[k].push(raw);
                }
            }
            // Tracks missing from this system get empty bars.
            bars_so_far += edges.len();
            for tb in tracks_bars.iter_mut() {
                while tb.len() < bars_so_far {
                    tb.push(RawBar { x1: 1.0, ..Default::default() });
                }
            }
        }
    }
    if tracks_bars.is_empty() || tracks_bars[0].iter().all(|b| b.items.is_empty()) {
        return None;
    }

    // Time signature: the commonest length among bars whose rhythm reads fully.
    let mut counts: std::collections::BTreeMap<u32, usize> = Default::default();
    for b in tracks_bars.iter().flatten() {
        let ts: Vec<Option<u32>> = b.items.iter().map(|(_, i)| item_ticks(i)).collect();
        let whole_rest = b.items.iter().any(|(_, i)| matches!(i, Item::Rest(_, true)));
        if !ts.is_empty() && !whole_rest && ts.iter().all(Option::is_some) {
            *counts.entry(ts.iter().map(|t| t.unwrap()).sum()).or_default() += 1;
        }
    }
    let meter = counts.iter().max_by_key(|(t, n)| (**n, **t == 3840)).map(|(t, _)| *t).filter(|&t| t >= 480).unwrap_or(3840);
    let sig = |t: u32| -> (u8, u8) {
        if t.is_multiple_of(960) {
            ((t / 960).clamp(1, 32) as u8, 4)
        } else if t.is_multiple_of(480) {
            ((t / 480).clamp(1, 32) as u8, 8)
        } else {
            ((t / 240).clamp(1, 64) as u8, 16)
        }
    };

    let n_bars = tracks_bars[0].len();
    let mut approximate = false;
    let mut master_bars = Vec::with_capacity(n_bars);
    let mut bar_lengths = Vec::with_capacity(n_bars);
    let mut feel = TripletFeel::None;
    for (i, b) in tracks_bars[0].iter().enumerate() {
        feel = b.feel.unwrap_or(feel);
        // The first track decides the bar length (others follow it).
        let ts: Vec<Option<u32>> = b.items.iter().map(|(_, it)| item_ticks(it)).collect();
        let full = !ts.is_empty() && ts.iter().all(Option::is_some);
        let sum: u32 = ts.iter().flatten().sum();
        let len = if full && sum != meter && sum.is_multiple_of(480) && (960..=7 * 960).contains(&sum) && !b.items.iter().any(|(_, it)| matches!(it, Item::Rest(_, true))) {
            sum
        } else {
            meter
        };
        let (numerator, denominator) = sig(len);
        master_bars.push(MasterBar {
            numerator,
            denominator,
            section: b.section.clone(),
            tempo: if i == 0 { None } else { b.tempo },
            triplet_feel: feel,
            repeat_start: b.repeat_start,
            repeat_count: b.repeat_end.unwrap_or(0),
            alternate_endings: b.endings,
            targets: b.targets.clone(),
            jump: b.jump,
            ..Default::default()
        });
        bar_lengths.push(len);
    }
    // rit. / accel.: the tempo glides over the bars they cover, to 3/4 (or 5/4) of where it
    // started; "a tempo" goes back.
    let start_tempo = tempo.or(page_tempo).unwrap_or(120.0);
    let mut now = start_tempo;
    let mut before_glide = start_tempo;
    let mut i = 0;
    while i < n_bars {
        let raw = &tracks_bars[0][i];
        if raw.a_tempo && master_bars[i].tempo.is_none() {
            master_bars[i].tempo = Some(before_glide);
        }
        if let Some(t) = master_bars[i].tempo {
            now = t;
        }
        let Some(slow) = raw.gradual else {
            i += 1;
            continue;
        };
        let run = tracks_bars[0][i..].iter().take_while(|b| b.gradual == Some(slow)).count();
        before_glide = now;
        let target = now * if slow { 0.75 } else { 1.25 };
        for k in 0..run {
            master_bars[i + k].glide_to = Some(((now + (target - now) * (k + 1) as f32 / run as f32) * 10.0).round() / 10.0);
        }
        now = target;
        i += run;
    }

    let joined_text: String = first_page_text.join("\n");
    let mut tracks = Vec::new();
    for (k, raw) in tracks_bars.iter().enumerate() {
        let strings = track_strings[k];
        let label = labels.get(k).cloned().unwrap_or_default();
        let hint = hint_from(&label)
            .or_else(|| if tracks_bars.len() == 1 { hint_from(&joined_text) } else { None })
            .unwrap_or(if strings <= 5 && strings != 4 { InstrumentHint::Bass } else { InstrumentHint::Guitar });
        let declared = declared_tuning(&first_page_text);
        let (instrument, tuning) = pick_tuning(hint, strings, &vec![None; strings], declared.as_deref());
        let capo = first_page_text.iter().find_map(|l| words::capo_in(l)).unwrap_or(0);
        let mut prev: Vec<Note> = Vec::new();
        let mut bars = Vec::with_capacity(n_bars);
        for (i, b) in raw.iter().enumerate() {
            let total = bar_lengths[i];
            let ts: Vec<Option<u32>> = b.items.iter().map(|(_, it)| item_ticks(it)).collect();
            let lengths: Vec<u32> = if b.items.len() == 1 && matches!(b.items[0].1, Item::Rest(_, true)) {
                vec![total]
            } else if ts.iter().all(Option::is_some) && ts.iter().flatten().sum::<u32>() == total {
                ts.iter().flatten().copied().collect()
            } else {
                if b.items.iter().any(|(_, it)| matches!(it, Item::Notes(..))) {
                    approximate = true;
                    if std::env::var_os("RIFFO_PDF_DEBUG").is_some() {
                        eprintln!("approximate: track {k} bar {} reads {:?} for {total}", i + 1, ts);
                    }
                }
                lengths_from_spacing(b, total)
            };
            let mut voice = build_voice(b, &lengths, &mut prev);
            if b.items.is_empty() {
                voice.beats = split_ticks(total).into_iter().map(|d| Beat { duration: d, ..Default::default() }).collect();
            }
            bars.push(Bar { voices: vec![voice] });
        }
        let name = if label.trim().is_empty() {
            match instrument {
                InstrumentHint::Guitar => "Guitar".to_string(),
                InstrumentHint::Bass => "Bass".to_string(),
                InstrumentHint::Ukulele => "Ukulele".to_string(),
            }
        } else {
            label.trim().to_string()
        };
        tracks.push(Track {
            name,
            tuning,
            program: match instrument {
                InstrumentHint::Guitar => guitar_program(&label),
                InstrumentHint::Bass => 33,
                InstrumentHint::Ukulele => 24,
            },
            bars,
            capo,
            ..Default::default()
        });
    }

    let (title, artist) = match title.split_once(" - ") {
        Some((t, a)) => (t.trim().to_string(), a.trim().to_string()),
        None => (title.trim().to_string(), String::new()),
    };
    let mut score = Score { title, artist, tempo: tempo.or(page_tempo).unwrap_or(120.0), master_bars, tracks, approximate_rhythm: approximate };
    score.normalize();
    Some(score)
}

/// Swing marking between `y0` and `y1`: "( ♫ = ♪³♪ )" or the words swing / shuffle.
/// A "straight" marking gives `TripletFeel::None`.
fn swing_mark(page: &Page, lines: &[text::Line], y0: f32, y1: f32) -> Option<TripletFeel> {
    for l in lines.iter().filter(|l| l.y > y0 && l.y < y1) {
        let low = l.text.to_lowercase();
        if low.contains("straight") {
            return Some(TripletFeel::None);
        }
        if low.contains("swing") || low.contains("shuffle") {
            return Some(if low.contains("16") { TripletFeel::Sixteenth } else { TripletFeel::Eighth });
        }
    }
    // "( = )" with the notes drawn as shapes: the text is only the brackets and "=".
    let on = |g: &&super::page::Glyph| g.y > y0 && g.y < y1;
    for open in page.glyphs.iter().filter(on).filter(|g| g.ch == '(') {
        let same_line: Vec<&super::page::Glyph> = page.glyphs.iter().filter(|g| (g.y - open.y).abs() < 0.3 * open.size && g.x > open.x && g.x < open.x + 8.0 * open.size).collect();
        let Some(close) = same_line.iter().filter(|g| g.ch == ')').min_by(|a, b| a.x.total_cmp(&b.x)) else { continue };
        let inside: Vec<char> = same_line.iter().filter(|g| g.x < close.x && !g.ch.is_whitespace()).map(|g| g.ch).collect();
        if inside != ['='] {
            continue;
        }
        let eq = same_line.iter().find(|g| g.ch == '=').unwrap().x;
        let l = text::Line { text: String::new(), x0: open.x, x1: close.x, y: open.y, size: open.size, bold: false };
        // Count the beams of the straight pair left of "=".
        let mut ys: Vec<f32> = page
            .shapes
            .iter()
            .filter(|sh| {
                let r = sh.bbox;
                sh.fill && sh.subs.len() == 1 && sh.subs[0].curves == 0 && r.x0 > l.x0 && r.x1 < eq && r.w() > 0.5 * l.size && r.h() < 0.3 * l.size && r.y1 < l.y + 0.2 * l.size && r.y0 > l.y - 2.5 * l.size
            })
            .map(|sh| sh.bbox.cy())
            .collect();
        ys.sort_by(f32::total_cmp);
        ys.dedup_by(|a, b| (*a - *b).abs() < 0.1 * l.size);
        return Some(if ys.len() >= 2 { TripletFeel::Sixteenth } else { TripletFeel::Eighth });
    }
    None
}

/// Triplets: a lone "3" (with or without its bracket) over notes squeezes them to 2/3.
fn apply_tuplets(page: &Page, events: &mut [Event], (y_lo, y_hi, s): (f32, f32, f32), x0: f32, x1: f32, tab_digit: f32) {
    for g in page.glyphs.iter().filter(|g| g.ch == '3' && g.y > y_lo && g.y < y_hi + g.size && g.x > x0 && g.x < x1) {
        let lone = !page.glyphs.iter().any(|o| o.ch.is_ascii_digit() && !std::ptr::eq(o, g) && (o.y - g.y).abs() < 0.3 * g.size && (o.x - g.x).abs() < 1.2 * g.w.max(o.w));
        if !lone {
            continue;
        }
        let mid = g.y - 0.36 * g.size;
        let bracket = |left: bool| {
            page.shapes
                .iter()
                .filter(|sh| sh.stroke && sh.subs.len() == 1 && (2..=3).contains(&sh.subs[0].pts.len()) && sh.bbox.h() < 1.2 * g.size && sh.bbox.w() > 0.5 * s)
                .filter(|sh| (sh.bbox.y0 - mid).abs() < 0.8 * g.size || (sh.bbox.y1 - mid).abs() < 0.8 * g.size)
                .find(|sh| {
                    if left {
                        sh.bbox.x1 <= g.x + 0.3 * g.size && g.x - sh.bbox.x1 < 1.5 * g.size
                    } else {
                        sh.bbox.x0 >= g.x + g.w - 0.3 * g.size && sh.bbox.x0 - (g.x + g.w) < 1.5 * g.size
                    }
                })
                .map(|sh| sh.bbox)
        };
        let range = match (bracket(true), bracket(false)) {
            (Some(l), Some(r)) => Some((l.x0 - 0.3 * s, r.x1 + 0.3 * s)),
            // No bracket (beamed triplets): a bigger digit than the frets, over the three nearest notes.
            _ if g.size > tab_digit * 1.05 => {
                let cx = g.x + g.w / 2.0;
                let mut near: Vec<f32> = events.iter().map(|e| e.x).collect();
                near.sort_by(|a, b| (a - cx).abs().total_cmp(&(b - cx).abs()));
                near.truncate(3);
                (near.len() == 3).then(|| (near.iter().copied().fold(f32::MAX, f32::min) - 0.3 * s, near.iter().copied().fold(f32::MIN, f32::max) + 0.3 * s))
            }
            _ => None,
        };
        let Some((a, b)) = range else { continue };
        // A stem sits at one side of its head: check the heads too.
        for e in events.iter_mut().filter(|e| (e.x >= a && e.x <= b) || e.xs.iter().any(|x| *x >= a && *x <= b)) {
            if let Some(t) = e.ticks.as_mut() {
                if t.is_multiple_of(3) {
                    *t = *t * 2 / 3;
                }
            }
        }
    }
}

/// Palm mutes, slides, bends, hammer-ons and vibrato written on or above a tab staff.
fn staff_marks(page: &Page, lines: &[text::Line], hsegs: &[HSeg], tab: &Staff, nums: &[TabNum], size: f32, band_top: f32) -> Marks {
    let ts = tab.space;
    let mut m = Marks::default();
    let cols = columns(nums.to_vec(), size);
    let col_left_of = |x: f32| cols.iter().filter(|c| c.cx < x && c.cx > x - 5.0 * ts).map(|c| c.cx).next_back();

    // A label followed by a dashed line ("P.M. - - - -|", "let ring - - -|"): its reach.
    let dashed_end = |l: &text::Line| {
        let mut end = l.x1;
        let mut dashes: Vec<&HSeg> = hsegs.iter().filter(|h| h.stroke && h.y <= l.y && h.y >= l.y - l.size && h.x0 >= l.x1 - 1.0).collect();
        dashes.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        for d in dashes {
            if d.x0 <= end + 2.0 * l.size {
                end = end.max(d.x1);
            }
        }
        end + 0.3 * l.size
    };
    for l in lines {
        let word = l.text.trim();
        // Loudness is written under the notation, or under the tab.
        let below_tab = l.y > tab.bottom() + 0.5 * ts && l.y < tab.bottom() + 5.0 * ts;
        if let Some(d) = Dynamic::parse(word).filter(|_| below_tab || (l.y >= band_top && l.y <= tab.top())) {
            m.dynamics.push((l.x0, d));
            continue;
        }
        if l.y < band_top || l.y > tab.top() + 0.5 * ts {
            continue;
        }
        let cx = (l.x0 + l.x1) / 2.0;
        if word.to_lowercase().replace(' ', "") == "letring" {
            m.let_ring.push((l.x0 - 0.2 * l.size, dashed_end(l)));
            continue;
        }
        // Guitar Pro prints "sl." over every slide; the slur says whether it's legato.
        if word == "sl." {
            continue;
        }
        // Palm mutes: "P.M." between the staves, with an optional dashed line.
        if word.replace(' ', "").to_uppercase().starts_with("P.M") {
            m.palm.push((l.x0 - 0.2 * l.size, dashed_end(l)));
            continue;
        }
        // Bends: the amount is written at the tip of the arrow, right of the note.
        let amount = match word {
            "full" | "Full" | "1" => Some(2.0),
            "½" | "1/2" => Some(1.0),
            "¼" | "1/4" => Some(0.5),
            "1½" | "1 1/2" => Some(3.0),
            "2" if l.y < tab.top() - 0.5 * ts => Some(4.0),
            _ => None,
        };
        if let Some(a) = amount.filter(|_| l.y < tab.top() - 0.3 * ts) {
            if let Some(x) = col_left_of(cx) {
                m.bends.push((x, a));
            }
            continue;
        }
        // Hammer-on / pull-off: an "H" or "P" between the two notes.
        if matches!(word, "H" | "P" | "h" | "HO" | "PO") {
            if let Some(x) = col_left_of(cx) {
                m.hammers.push(x);
            }
        }
    }

    // Vibrato: a chain of little waves above the staff.
    let mut waves: Vec<Rect> = page
        .shapes
        .iter()
        .filter(|sh| sh.fill && sh.subs.len() == 1 && sh.subs[0].curves >= 8)
        .map(|sh| sh.bbox)
        .filter(|r| r.y0 >= band_top && r.y1 <= tab.top() + 0.2 * ts && (0.2 * ts..=0.7 * ts).contains(&r.h()) && (0.5 * ts..=1.6 * ts).contains(&r.w()) && r.w() > 1.4 * r.h())
        .collect();
    waves.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    for w in waves {
        match m.vibrato.last_mut() {
            Some(v) if w.x0 <= v.1 + 0.3 * ts => v.1 = v.1.max(w.x1),
            _ => m.vibrato.push((w.x0, w.x1)),
        }
    }
    for v in m.vibrato.iter_mut() {
        *v = (v.0 - 0.8 * ts, v.1 - 0.5 * ts);
    }

    // Hairpins: two long, nearly flat lines meeting at one end, under the notation or the tab.
    let mut lines2: Vec<((f32, f32), (f32, f32))> = Vec::new();
    for sh in page.shapes.iter().filter(|s| s.stroke) {
        for sub in &sh.subs {
            for w in sub.pts.windows(2) {
                let (a, b) = if w[0].0 <= w[1].0 { (w[0], w[1]) } else { (w[1], w[0]) };
                let (dx, dy) = (b.0 - a.0, (b.1 - a.1).abs());
                let y = (a.1 + b.1) / 2.0;
                let zone = (y > band_top && y < tab.top() - 0.3 * ts) || (y > tab.bottom() + 0.5 * ts && y < tab.bottom() + 5.0 * ts);
                if dx > 2.5 * ts && dy > 0.15 * ts && dy < 0.35 * dx && zone {
                    lines2.push((a, b));
                }
            }
        }
    }
    for (i, &(a1, b1)) in lines2.iter().enumerate() {
        for &(a2, b2) in &lines2[i + 1..] {
            let near = |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).abs() < 1.0 && (p.1 - q.1).abs() < 1.0;
            let opening = |p: (f32, f32), q: (f32, f32)| (p.1 - q.1).abs() > 0.3 * ts && (p.1 - q.1).abs() < 2.5 * ts;
            if near(a1, a2) && opening(b1, b2) {
                m.hairpins.push((a1.0, b1.0.max(b2.0), Hairpin::Crescendo));
            } else if near(b1, b2) && opening(a1, a2) {
                m.hairpins.push((a1.0.min(a2.0), b1.0, Hairpin::Decrescendo));
            }
        }
    }

    // Slides: a slanted stroke on a string, from a note, into a note or between two.
    for sh in page.shapes.iter().filter(|s| s.stroke && s.subs.len() == 1 && s.subs[0].pts.len() == 2) {
        let (a, b) = if sh.subs[0].pts[0].0 <= sh.subs[0].pts[1].0 { (sh.subs[0].pts[0], sh.subs[0].pts[1]) } else { (sh.subs[0].pts[1], sh.subs[0].pts[0]) };
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        if dx < 1.0 || dy.abs() < 1.0 || dx > 3.0 * ts || sh.bbox.y0 < tab.top() - ts || sh.bbox.y1 > tab.bottom() + ts {
            continue;
        }
        let cy = sh.bbox.cy();
        let Some(string) = tab.lines.iter().position(|y| (y - cy).abs() < 0.6 * ts).map(|i| i as u8 + 1) else { continue };
        let on = |n: &&TabNum| n.string == string;
        // The left note may be in parentheses (a tied note), whose ")" isn't part of its box.
        let left = nums.iter().filter(on).filter(|n| a.0 - n.x1 > -0.3 * ts && a.0 - n.x1 < 1.6 * ts).max_by(|p, q| p.x1.total_cmp(&q.x1));
        let right = nums.iter().filter(on).filter(|n| n.x0 - b.0 > -0.3 * ts && n.x0 - b.0 < 1.0 * ts).min_by(|p, q| p.x0.total_cmp(&q.x0));
        let falling = dy > 0.0; // y grows downwards
        match (left, right) {
            (Some(l), Some(r)) => {
                // A slur over both notes makes it legato.
                let slur = page.shapes.iter().any(|o| {
                    o.fill && o.subs.len() == 1 && o.subs[0].curves >= 1 && o.subs[0].pts.len() <= 6 && (o.bbox.x0 - l.cx()).abs() < 1.2 * ts && (o.bbox.x1 - r.cx()).abs() < 1.2 * ts && (o.bbox.cy() - cy).abs() < 2.0 * ts
                });
                m.slides.push((l.x0, string, if slur { Slide::Legato } else { Slide::Shift }));
            }
            (Some(l), None) => m.slides.push((l.x0, string, if falling { Slide::OutDown } else { Slide::OutUp })),
            (None, Some(r)) => m.slides.push((r.x0, string, if falling { Slide::InAbove } else { Slide::InBelow })),
            (None, None) => {}
        }
    }
    m
}

/// Repeat signs on a staff: two dots stacked in the middle spaces next to a bar
/// line. `(x of the line, true = start repeat)` — the dots are on the side of the
/// music that repeats.
fn repeat_signs(page: &Page, staff: &Staff) -> Vec<(f32, bool)> {
    let s = staff.space;
    let mid = (staff.top() + staff.bottom()) / 2.0;
    let mut dots: Vec<Rect> = page
        .shapes
        .iter()
        .filter(|sh| sh.fill && sh.subs.len() == 1 && sh.subs[0].curves >= 2)
        .map(|sh| sh.bbox)
        .filter(|r| (0.25 * s..=0.8 * s).contains(&r.w()) && (0.25 * s..=0.8 * s).contains(&r.h()) && (r.cy() - mid).abs() < 1.6 * s && r.x0 > staff.x0 && r.x1 < staff.x1)
        .collect();
    dots.sort_by(|a, b| a.cx().total_cmp(&b.cx()));
    dots.dedup_by(|a, b| (a.cx() - b.cx()).abs() < 0.2 && (a.cy() - b.cy()).abs() < 0.2);
    // Lines that cross the whole staff (thin or thick).
    let lines: Vec<f32> = page
        .shapes
        .iter()
        .flat_map(|sh| sh.subs.iter().map(move |sub| (sh, sub)))
        .filter(|(_, sub)| sub.curves == 0 && sub.bbox.w() < 0.9 * s && sub.bbox.y0 <= staff.top() + 1.0 && sub.bbox.y1 >= staff.bottom() - 1.0 && sub.bbox.h() < staff.bottom() - staff.top() + 6.0 * s)
        .map(|(_, sub)| sub.bbox.cx())
        .collect();
    let mut out: Vec<(f32, bool)> = Vec::new();
    for (i, a) in dots.iter().enumerate() {
        // Its partner: same x, one space above or below, on the other side of the middle line.
        let Some(_) = dots[i + 1..].iter().chain(dots[..i].iter()).find(|b| (b.cx() - a.cx()).abs() < 0.3 * s && (b.cy() - a.cy()).abs() > 0.6 * s && (b.cy() - a.cy()).abs() < 2.4 * s) else { continue };
        let Some(&line) = lines.iter().filter(|x| (*x - a.cx()).abs() < 2.5 * s).min_by(|p, q| (*p - a.cx()).abs().total_cmp(&(*q - a.cx()).abs())) else { continue };
        let start = a.cx() > line;
        if !out.iter().any(|(x, st)| *st == start && (x - line).abs() < 1.5 * s) {
            out.push((line, start));
        }
    }
    out
}

/// General MIDI guitar sound for a staff label ("E-Gt", "Dist. Guitar", "Acoustic"…).
fn guitar_program(label: &str) -> u8 {
    let l = label.to_lowercase();
    if l.contains("dist") {
        30
    } else if l.contains("overdr") || l.contains("crunch") || l.starts_with("od") || l.contains(" od") {
        29
    } else if l.contains("nylon") || l.contains("classic") {
        24
    } else if l.contains("acou") || l.contains("ac.") {
        25
    } else if l.contains("e-gt") || l.contains("el") || l.contains("clean") {
        27
    } else {
        25
    }
}

/// Rhythm drawn under a tab staff (no notation staff): stems, beams, flags.
fn rhythm_under_tab(page: &Page, vsegs: &[VSeg], tab: &Staff, y_lo: f32, y_hi: f32) -> Vec<Event> {
    let s = tab.space * 0.7;
    let shapes: Vec<&Shape> = page.shapes.iter().filter(|sh| sh.fill && sh.bbox.y0 >= y_lo && sh.bbox.y1 <= y_hi).collect();
    let mut out = Vec::new();
    for v in vsegs.iter().filter(|v| v.y0 >= y_lo - 1.0 && v.y1 <= y_hi && v.x > tab.x0 && v.x < tab.x1 && v.y1 - v.y0 > 1.2 * s) {
        if out.iter().any(|e: &Event| (e.x - v.x).abs() < 0.5) {
            continue;
        }
        let mut beams = 0;
        let mut ys: Vec<f32> = Vec::new();
        for sh in &shapes {
            if sh.subs.len() == 1 && sh.subs[0].curves == 0 && sh.bbox.w() >= 0.9 * s && v.x >= sh.bbox.x0 - 0.6 && v.x <= sh.bbox.x1 + 0.6 {
                if let Some((lo, hi)) = span_at(&sh.subs[0].pts, v.x.clamp(sh.bbox.x0 + 0.01, sh.bbox.x1 - 0.01)) {
                    let c = (lo + hi) / 2.0;
                    if hi - lo < 1.0 * s && c >= v.y0 - 0.5 && c <= v.y1 + 0.5 && !ys.iter().any(|y| (y - c).abs() < 0.25 * s) {
                        ys.push(c);
                        beams += 1;
                    }
                }
            }
        }
        let value = (4u32 << beams.min(4)) as u8;
        out.push(Event { x: v.x, xs: vec![v.x], ticks: Some(Duration::new(value).ticks()), kind: EventKind::Notes, whole_bar: false, accent: false, staccato: false, fermata: false });
    }
    out.sort_by(|a, b| a.x.total_cmp(&b.x));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lengths_into_plain_values() {
        let v: Vec<u32> = split_ticks(960 * 3).iter().map(Duration::ticks).collect();
        assert_eq!(v, vec![2880]);
        let v: Vec<u32> = split_ticks(960 * 5).iter().map(Duration::ticks).collect();
        assert_eq!(v, vec![3840, 960]);
    }

    #[test]
    fn reads_tempo_and_tuning_text() {
        assert_eq!(tempo_in("= 140"), Some(140.0));
        assert_eq!(tempo_in("Riff"), None);
        assert_eq!(declared_tuning(&["Standard tuning".into()]), None);
        assert_eq!(declared_tuning(&["Tuning: D A D G B E".into()]).as_deref(), Some("D A D G B E"));
        assert_eq!(declared_tuning(&["Drop D tuning".into()]).as_deref(), Some("D A D G B E"));
    }

    #[test]
    fn beam_span() {
        let pts = [(0.0, 10.0), (10.0, 0.0), (10.0, 3.0), (0.0, 13.0)];
        let (lo, hi) = span_at(&pts, 5.0).unwrap();
        assert!((lo - 5.0).abs() < 1e-3 && (hi - 8.0).abs() < 1e-3);
    }
}
