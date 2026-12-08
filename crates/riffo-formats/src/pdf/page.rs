//! Turns a PDF page into what was drawn on it: positioned characters and
//! painted shapes. Coordinates are in points, origin at the top-left of the
//! page, y growing downwards (like the screen).

use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn empty() -> Rect {
        Rect { x0: f32::MAX, y0: f32::MAX, x1: f32::MIN, y1: f32::MIN }
    }
    pub fn add(&mut self, (x, y): (f32, f32)) {
        self.x0 = self.x0.min(x);
        self.y0 = self.y0.min(y);
        self.x1 = self.x1.max(x);
        self.y1 = self.y1.max(y);
    }
    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> f32 {
        self.y1 - self.y0
    }
    pub fn cx(&self) -> f32 {
        (self.x0 + self.x1) / 2.0
    }
    pub fn cy(&self) -> f32 {
        (self.y0 + self.y1) / 2.0
    }
    pub fn contains(&self, o: &Rect, slack: f32) -> bool {
        o.x0 >= self.x0 - slack && o.x1 <= self.x1 + slack && o.y0 >= self.y0 - slack && o.y1 <= self.y1 + slack
    }
}

/// One character, positioned at the left end of its baseline.
#[derive(Debug, Clone)]
pub struct Glyph {
    pub ch: char,
    pub x: f32,
    pub y: f32,
    /// Advance width.
    pub w: f32,
    /// Font size on the page.
    pub size: f32,
    pub bold: bool,
}

impl Glyph {
    /// Approximate box of the glyph (digits are about 0.72 em tall).
    pub fn rect(&self) -> Rect {
        Rect { x0: self.x, y0: self.y - self.size * 0.72, x1: self.x + self.w, y1: self.y }
    }
}

#[derive(Debug, Clone)]
pub struct SubPath {
    pub pts: Vec<(f32, f32)>,
    pub bbox: Rect,
    /// Number of Bézier segments (round shapes have some, straight ones none).
    pub curves: usize,
    pub closed: bool,
}

/// One painted path.
#[derive(Debug, Clone)]
pub struct Shape {
    pub subs: Vec<SubPath>,
    pub bbox: Rect,
    pub fill: bool,
    pub stroke: bool,
    /// Stroke width on the page.
    pub width: f32,
}

#[derive(Debug, Default)]
pub struct Page {
    pub width: f32,
    pub height: f32,
    pub glyphs: Vec<Glyph>,
    pub shapes: Vec<Shape>,
}

type Matrix = [f32; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `a` then `b`.
fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn apply(m: &Matrix, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn num(o: &Object) -> f32 {
    o.as_float().unwrap_or(0.0)
}

fn matrix_of(ops: &[Object]) -> Option<Matrix> {
    if ops.len() < 6 {
        return None;
    }
    Some([num(&ops[0]), num(&ops[1]), num(&ops[2]), num(&ops[3]), num(&ops[4]), num(&ops[5])])
}

// ---------------------------------------------------------------- fonts

#[derive(Debug, Default)]
struct Font {
    two_byte: bool,
    /// code → text, from /ToUnicode.
    to_unicode: HashMap<u32, String>,
    /// code → glyph width (1/1000 em).
    widths: HashMap<u32, f32>,
    default_width: f32,
    bold: bool,
}

impl Font {
    fn load(doc: &Document, dict: &Dictionary) -> Font {
        let mut font = Font { default_width: 500.0, ..Default::default() };
        let subtype = dict.get(b"Subtype").and_then(Object::as_name).unwrap_or(b"");
        let base = dict.get(b"BaseFont").and_then(Object::as_name).unwrap_or(b"");
        font.bold = String::from_utf8_lossy(base).to_ascii_lowercase().contains("bold");
        if let Ok(tu) = dict.get_deref(b"ToUnicode", doc).and_then(Object::as_stream) {
            if let Ok(bytes) = tu.decompressed_content().or_else(|_| Ok::<_, lopdf::Error>(tu.content.clone())) {
                font.to_unicode = parse_cmap(&bytes);
            }
        }
        if subtype == b"Type0" {
            font.two_byte = true;
            let desc = dict
                .get_deref(b"DescendantFonts", doc)
                .and_then(Object::as_array)
                .ok()
                .and_then(|a| a.first())
                .and_then(|o| doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_dict().ok());
            if let Some(desc) = desc {
                font.default_width = desc.get(b"DW").map(num).unwrap_or(1000.0);
                if let Ok(w) = desc.get_deref(b"W", doc).and_then(Object::as_array) {
                    let mut i = 0;
                    while i < w.len() {
                        let first = num(&w[i]) as u32;
                        match w.get(i + 1).map(|o| doc.dereference(o).map(|(_, o)| o)) {
                            Some(Ok(Object::Array(list))) => {
                                for (k, v) in list.iter().enumerate() {
                                    font.widths.insert(first + k as u32, num(v));
                                }
                                i += 2;
                            }
                            Some(Ok(last)) if i + 2 < w.len() => {
                                let last = num(last) as u32;
                                let v = num(&w[i + 2]);
                                for c in first..=last.min(first + 65535) {
                                    font.widths.insert(c, v);
                                }
                                i += 3;
                            }
                            _ => break,
                        }
                    }
                }
            }
        } else {
            let first = dict.get(b"FirstChar").map(num).unwrap_or(0.0) as u32;
            if let Ok(w) = dict.get_deref(b"Widths", doc).and_then(Object::as_array) {
                for (k, v) in w.iter().enumerate() {
                    let v = doc.dereference(v).map(|(_, o)| num(o)).unwrap_or(0.0);
                    font.widths.insert(first + k as u32, v);
                }
            }
        }
        font
    }

    fn decode(&self, bytes: &[u8]) -> Vec<(u32, String)> {
        let mut out = Vec::new();
        if self.two_byte {
            for c in bytes.chunks(2) {
                let code = if c.len() == 2 { (c[0] as u32) << 8 | c[1] as u32 } else { c[0] as u32 };
                let text = self.to_unicode.get(&code).cloned().unwrap_or_default();
                out.push((code, text));
            }
        } else {
            for &b in bytes {
                let code = b as u32;
                let text = match self.to_unicode.get(&code) {
                    Some(t) => t.clone(),
                    None => (b as char).to_string(),
                };
                out.push((code, text));
            }
        }
        out
    }

    fn width(&self, code: u32) -> f32 {
        self.widths.get(&code).copied().unwrap_or(self.default_width)
    }
}

/// Reads `bfchar` / `bfrange` entries of a ToUnicode CMap.
fn parse_cmap(bytes: &[u8]) -> HashMap<u32, String> {
    #[derive(Debug)]
    enum Tok {
        Hex(Vec<u8>),
        Open,
        Close,
        Word(String),
    }
    let mut toks = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'<' && bytes.get(i + 1) != Some(&b'<') {
            let end = bytes[i..].iter().position(|&b| b == b'>').map(|p| i + p).unwrap_or(bytes.len());
            let hex: Vec<u8> = bytes[i + 1..end].iter().copied().filter(|b| b.is_ascii_hexdigit()).collect();
            let mut v = Vec::new();
            for pair in hex.chunks(2) {
                let s = std::str::from_utf8(pair).unwrap_or("0");
                let s = if s.len() == 1 { format!("{s}0") } else { s.to_string() };
                v.push(u8::from_str_radix(&s, 16).unwrap_or(0));
            }
            toks.push(Tok::Hex(v));
            i = end + 1;
        } else if c == b'[' {
            toks.push(Tok::Open);
            i += 1;
        } else if c == b']' {
            toks.push(Tok::Close);
            i += 1;
        } else if c.is_ascii_alphabetic() {
            let end = bytes[i..].iter().position(|b| !b.is_ascii_alphanumeric()).map(|p| i + p).unwrap_or(bytes.len());
            toks.push(Tok::Word(String::from_utf8_lossy(&bytes[i..end]).into_owned()));
            i = end;
        } else {
            i += 1;
        }
    }
    fn code(v: &[u8]) -> u32 {
        v.iter().fold(0u32, |a, &b| a << 8 | b as u32)
    }
    fn text(v: &[u8]) -> String {
        let units: Vec<u16> = v.chunks(2).map(|c| if c.len() == 2 { (c[0] as u16) << 8 | c[1] as u16 } else { c[0] as u16 }).collect();
        String::from_utf16_lossy(&units)
    }
    let mut map = HashMap::new();
    let mut mode = "";
    let mut k = 0;
    while k < toks.len() {
        match &toks[k] {
            Tok::Word(w) if w == "beginbfchar" => mode = "char",
            Tok::Word(w) if w == "beginbfrange" => mode = "range",
            Tok::Word(w) if w.starts_with("end") => mode = "",
            Tok::Hex(src) if mode == "char" => {
                if let Some(Tok::Hex(dst)) = toks.get(k + 1) {
                    map.insert(code(src), text(dst));
                    k += 1;
                }
            }
            Tok::Hex(lo) if mode == "range" => {
                if let Some(Tok::Hex(hi)) = toks.get(k + 1) {
                    let (lo, hi) = (code(lo), code(hi).min(code(lo) + 65535));
                    match toks.get(k + 2) {
                        Some(Tok::Hex(dst)) => {
                            let mut base = dst.clone();
                            for c in lo..=hi {
                                map.insert(c, text(&base));
                                if let Some(last) = base.last_mut() {
                                    *last = last.wrapping_add(1);
                                }
                            }
                            k += 2;
                        }
                        Some(Tok::Open) => {
                            let mut j = k + 3;
                            let mut c = lo;
                            while let Some(Tok::Hex(dst)) = toks.get(j) {
                                map.insert(c, text(dst));
                                c += 1;
                                j += 1;
                            }
                            k = j;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        k += 1;
    }
    map
}

// ---------------------------------------------------------------- interpreter

#[derive(Clone)]
struct State {
    ctm: Matrix,
    line_width: f32,
    fill_white: bool,
    stroke_white: bool,
    char_spacing: f32,
    word_spacing: f32,
    h_scale: f32,
    leading: f32,
    rise: f32,
    font: Option<Vec<u8>>,
    font_size: f32,
}

struct Ctx<'a> {
    doc: &'a Document,
    fonts: HashMap<ObjectId, std::rc::Rc<Font>>,
    inline_fonts: HashMap<*const Dictionary, std::rc::Rc<Font>>,
    page: Page,
    /// Page box origin: (x0, y1) of the MediaBox.
    origin: (f32, f32),
    depth: usize,
}

impl Ctx<'_> {
    fn to_page(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (x - self.origin.0, self.origin.1 - y)
    }

    fn font(&mut self, resources: &[&Dictionary], name: &[u8]) -> Option<std::rc::Rc<Font>> {
        for res in resources {
            let Ok(fonts) = res.get_deref(b"Font", self.doc).and_then(Object::as_dict) else { continue };
            let Ok(entry) = fonts.get(name) else { continue };
            match entry {
                Object::Reference(id) => {
                    if let Some(f) = self.fonts.get(id) {
                        return Some(f.clone());
                    }
                    let dict = self.doc.get_dictionary(*id).ok()?;
                    let f = std::rc::Rc::new(Font::load(self.doc, dict));
                    self.fonts.insert(*id, f.clone());
                    return Some(f);
                }
                Object::Dictionary(d) => {
                    let key = d as *const Dictionary;
                    if let Some(f) = self.inline_fonts.get(&key) {
                        return Some(f.clone());
                    }
                    let f = std::rc::Rc::new(Font::load(self.doc, d));
                    self.inline_fonts.insert(key, f.clone());
                    return Some(f);
                }
                _ => {}
            }
        }
        None
    }

    fn run(&mut self, content: &[u8], resources: &[&Dictionary], start: Matrix) {
        self.depth += 1;
        if self.depth > 8 {
            return;
        }
        let Ok(ops) = lopdf::content::Content::decode(content) else { return };
        let mut st = State {
            ctm: start,
            line_width: 1.0,
            fill_white: false,
            stroke_white: false,
            char_spacing: 0.0,
            word_spacing: 0.0,
            h_scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            font: None,
            font_size: 0.0,
        };
        let mut stack: Vec<State> = Vec::new();
        let mut subs: Vec<SubPath> = Vec::new();
        let mut cur: Option<SubPath> = None;
        let mut last = (0.0f32, 0.0f32); // user space
        let mut tm = IDENTITY;
        let mut tlm = IDENTITY;
        let mut font: Option<std::rc::Rc<Font>> = None;

        for op in &ops.operations {
            let a = &op.operands;
            match op.operator.as_str() {
                "q" => stack.push(st.clone()),
                "Q" => {
                    if let Some(s) = stack.pop() {
                        st = s;
                    }
                }
                "cm" => {
                    if let Some(m) = matrix_of(a) {
                        st.ctm = mul(&m, &st.ctm);
                    }
                }
                "w" => st.line_width = a.first().map(num).unwrap_or(1.0),
                "g" | "rg" | "k" | "sc" | "scn" => st.fill_white = is_white(op.operator.as_str(), a),
                "G" | "RG" | "K" | "SC" | "SCN" => st.stroke_white = is_white(op.operator.as_str(), a),
                "cs" | "CS" => {}
                // ---- paths
                "m" if a.len() >= 2 => {
                    if let Some(s) = cur.take() {
                        subs.push(s);
                    }
                    last = (num(&a[0]), num(&a[1]));
                    let p = self.to_page(apply(&st.ctm, last.0, last.1));
                    let mut bbox = Rect::empty();
                    bbox.add(p);
                    cur = Some(SubPath { pts: vec![p], bbox, curves: 0, closed: false });
                }
                "l" if a.len() >= 2 => {
                    last = (num(&a[0]), num(&a[1]));
                    let p = self.to_page(apply(&st.ctm, last.0, last.1));
                    if let Some(s) = cur.as_mut() {
                        s.pts.push(p);
                        s.bbox.add(p);
                    }
                }
                "c" | "v" | "y" => {
                    let pts: Vec<(f32, f32)> = a.chunks(2).filter(|c| c.len() == 2).map(|c| (num(&c[0]), num(&c[1]))).collect();
                    if let Some(s) = cur.as_mut() {
                        // The curve stays inside its control points; sample it for a tight box.
                        let (p0, p1, p2, p3) = match (op.operator.as_str(), pts.len()) {
                            ("c", 3) => (last, pts[0], pts[1], pts[2]),
                            ("v", 2) => (last, last, pts[0], pts[1]),
                            ("y", 2) => (last, pts[0], pts[1], pts[1]),
                            _ => continue,
                        };
                        for i in 1..=6 {
                            let t = i as f32 / 6.0;
                            let u = 1.0 - t;
                            let x = u * u * u * p0.0 + 3.0 * u * u * t * p1.0 + 3.0 * u * t * t * p2.0 + t * t * t * p3.0;
                            let y = u * u * u * p0.1 + 3.0 * u * u * t * p1.1 + 3.0 * u * t * t * p2.1 + t * t * t * p3.1;
                            let p = self.to_page(apply(&st.ctm, x, y));
                            s.bbox.add(p);
                            if i == 6 {
                                s.pts.push(p);
                            }
                        }
                        s.curves += 1;
                        last = p3;
                    }
                }
                "h" => {
                    if let Some(s) = cur.as_mut() {
                        s.closed = true;
                    }
                }
                "re" if a.len() >= 4 => {
                    if let Some(s) = cur.take() {
                        subs.push(s);
                    }
                    let (x, y, w, h) = (num(&a[0]), num(&a[1]), num(&a[2]), num(&a[3]));
                    let mut bbox = Rect::empty();
                    let mut pts = Vec::new();
                    for (px, py) in [(x, y), (x + w, y), (x + w, y + h), (x, y + h)] {
                        let p = self.to_page(apply(&st.ctm, px, py));
                        bbox.add(p);
                        pts.push(p);
                    }
                    subs.push(SubPath { pts, bbox, curves: 0, closed: true });
                    last = (x, y);
                }
                "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "n" => {
                    if let Some(s) = cur.take() {
                        subs.push(s);
                    }
                    let o = op.operator.as_str();
                    let fill = matches!(o, "f" | "F" | "f*" | "B" | "B*" | "b" | "b*") && !st.fill_white;
                    let stroke = matches!(o, "S" | "s" | "B" | "B*" | "b" | "b*") && !st.stroke_white;
                    let subs_now = std::mem::take(&mut subs);
                    if (fill || stroke) && !subs_now.is_empty() {
                        let mut bbox = Rect::empty();
                        for s in &subs_now {
                            bbox.add((s.bbox.x0, s.bbox.y0));
                            bbox.add((s.bbox.x1, s.bbox.y1));
                        }
                        let scale = ((st.ctm[0] * st.ctm[0] + st.ctm[1] * st.ctm[1]).sqrt()
                            + (st.ctm[2] * st.ctm[2] + st.ctm[3] * st.ctm[3]).sqrt())
                            / 2.0;
                        self.page.shapes.push(Shape { subs: subs_now, bbox, fill, stroke, width: st.line_width * scale });
                    }
                }
                // ---- text
                "BT" => {
                    tm = IDENTITY;
                    tlm = IDENTITY;
                }
                "Tf" if a.len() >= 2 => {
                    st.font = a[0].as_name().ok().map(|n| n.to_vec());
                    st.font_size = num(&a[1]);
                    font = st.font.clone().and_then(|n| self.font(resources, &n));
                }
                "Tc" => st.char_spacing = a.first().map(num).unwrap_or(0.0),
                "Tw" => st.word_spacing = a.first().map(num).unwrap_or(0.0),
                "Tz" => st.h_scale = a.first().map(num).unwrap_or(100.0) / 100.0,
                "TL" => st.leading = a.first().map(num).unwrap_or(0.0),
                "Ts" => st.rise = a.first().map(num).unwrap_or(0.0),
                "Tm" => {
                    if let Some(m) = matrix_of(a) {
                        tm = m;
                        tlm = m;
                    }
                }
                "Td" | "TD" if a.len() >= 2 => {
                    let (tx, ty) = (num(&a[0]), num(&a[1]));
                    if op.operator == "TD" {
                        st.leading = -ty;
                    }
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, tx, ty], &tlm);
                    tm = tlm;
                }
                "T*" => {
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -st.leading], &tlm);
                    tm = tlm;
                }
                "Tj" | "'" | "\"" | "TJ" => {
                    if op.operator == "'" || op.operator == "\"" {
                        if op.operator == "\"" && a.len() >= 3 {
                            st.word_spacing = num(&a[0]);
                            st.char_spacing = num(&a[1]);
                        }
                        tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -st.leading], &tlm);
                        tm = tlm;
                    }
                    let Some(f) = font.clone() else { continue };
                    let items: Vec<&Object> = if op.operator == "TJ" {
                        a.first().and_then(|o| o.as_array().ok()).map(|v| v.iter().collect()).unwrap_or_default()
                    } else {
                        a.last().into_iter().collect()
                    };
                    for item in items {
                        match item {
                            Object::String(bytes, _) => {
                                for (code, text) in f.decode(bytes) {
                                    let trm = mul(&mul(&[st.font_size * st.h_scale, 0.0, 0.0, st.font_size, 0.0, st.rise], &tm), &st.ctm);
                                    let size = (trm[2] * trm[2] + trm[3] * trm[3]).sqrt();
                                    let w0 = f.width(code) / 1000.0;
                                    let space = !f.two_byte && code == 32;
                                    let tx = (w0 * st.font_size + st.char_spacing + if space { st.word_spacing } else { 0.0 }) * st.h_scale;
                                    let (x, y) = self.to_page(apply(&trm, 0.0, 0.0));
                                    let adv = w0 * (trm[0] * trm[0] + trm[1] * trm[1]).sqrt();
                                    for ch in text.chars() {
                                        if !ch.is_control() {
                                            self.page.glyphs.push(Glyph { ch, x, y, w: adv, size, bold: f.bold });
                                        }
                                    }
                                    tm = mul(&[1.0, 0.0, 0.0, 1.0, tx, 0.0], &tm);
                                }
                            }
                            other => {
                                let n = num(other);
                                let tx = -n / 1000.0 * st.font_size * st.h_scale;
                                tm = mul(&[1.0, 0.0, 0.0, 1.0, tx, 0.0], &tm);
                            }
                        }
                    }
                }
                // ---- forms
                "Do" => {
                    let Some(name) = a.first().and_then(|o| o.as_name().ok()) else { continue };
                    let form = resources.iter().find_map(|r| {
                        r.get_deref(b"XObject", self.doc).and_then(Object::as_dict).ok()?.get_deref(name, self.doc).ok()?.as_stream().ok()
                    });
                    let Some(form) = form else { continue };
                    if form.dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Form") {
                        continue;
                    }
                    let Ok(data) = form.decompressed_content().or_else(|_| Ok::<_, lopdf::Error>(form.content.clone())) else { continue };
                    let m = form.dict.get(b"Matrix").ok().and_then(|o| o.as_array().ok()).and_then(|v| matrix_of(v)).unwrap_or(IDENTITY);
                    let mut res: Vec<&Dictionary> = Vec::new();
                    if let Ok(r) = form.dict.get_deref(b"Resources", self.doc).and_then(Object::as_dict) {
                        res.push(r);
                    }
                    res.extend_from_slice(resources);
                    let start = mul(&m, &st.ctm);
                    self.run(&data, &res, start);
                }
                _ => {}
            }
        }
        self.depth -= 1;
    }
}

fn is_white(op: &str, a: &[Object]) -> bool {
    let v: Vec<f32> = a.iter().filter_map(|o| o.as_float().ok()).collect();
    match (op, v.len()) {
        ("k" | "K", 4) => v.iter().all(|&c| c < 0.05),
        (_, 1) | (_, 3) => v.iter().all(|&c| c > 0.95),
        _ => false,
    }
}

/// Reads every page of a PDF.
pub fn read_pages(bytes: &[u8]) -> Result<Vec<Page>, lopdf::Error> {
    let doc = Document::load_mem(bytes)?;
    let mut pages = Vec::new();
    let mut ctx = Ctx { doc: &doc, fonts: HashMap::new(), inline_fonts: HashMap::new(), page: Page::default(), origin: (0.0, 0.0), depth: 0 };
    for (_, id) in doc.get_pages() {
        let page_dict = doc.get_dictionary(id)?;
        let mbox = inherited(&doc, page_dict, b"MediaBox")
            .and_then(|o| o.as_array().ok().cloned())
            .map(|v| v.iter().map(num).collect::<Vec<f32>>())
            .filter(|v| v.len() == 4)
            .unwrap_or_else(|| vec![0.0, 0.0, 612.0, 792.0]);
        ctx.origin = (mbox[0].min(mbox[2]), mbox[1].max(mbox[3]));
        ctx.page = Page { width: (mbox[2] - mbox[0]).abs(), height: (mbox[3] - mbox[1]).abs(), ..Default::default() };
        let (direct, ids) = doc.get_page_resources(id)?;
        let mut res: Vec<&Dictionary> = direct.into_iter().collect();
        for rid in ids {
            if let Ok(d) = doc.get_dictionary(rid) {
                res.push(d);
            }
        }
        let content = doc.get_page_content(id);
        ctx.depth = 0;
        ctx.run(&content, &res, IDENTITY);
        pages.push(std::mem::take(&mut ctx.page));
    }
    Ok(pages)
}

fn inherited<'a>(doc: &'a Document, mut dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    for _ in 0..16 {
        if let Ok(v) = dict.get_deref(key, doc) {
            return Some(v);
        }
        dict = dict.get(b"Parent").and_then(Object::as_reference).ok().and_then(|id| doc.get_dictionary(id).ok())?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmap_chars_and_ranges() {
        let cmap = b"beginbfchar\n<0003> <0020>\nendbfchar\nbeginbfrange\n<0013> <001C> <0030>\n<0020> <0021> [<0041> <0042>]\nendbfrange";
        let m = parse_cmap(cmap);
        assert_eq!(m[&3], " ");
        assert_eq!(m[&0x13], "0");
        assert_eq!(m[&0x1c], "9");
        assert_eq!(m[&0x21], "B");
    }

    #[test]
    fn matrices_compose_in_order() {
        let scale = [2.0, 0.0, 0.0, 2.0, 0.0, 0.0];
        let shift = [1.0, 0.0, 0.0, 1.0, 10.0, 0.0];
        assert_eq!(apply(&mul(&scale, &shift), 1.0, 1.0), (12.0, 2.0));
    }
}
