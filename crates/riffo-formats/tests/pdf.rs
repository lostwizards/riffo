//! PDF import: small PDFs drawn here the way tab programs export them.

use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Document, Object, Stream};
use riffo_core::score::{Dynamic, Jump, JumpFrom, JumpUntil, Target};

fn op(o: &str, args: Vec<Object>) -> Operation {
    Operation::new(o, args)
}
fn n(v: f32) -> Object {
    Object::Real(v as f64)
}

/// One page (600 × 400) with Helvetica as /F1, Courier as /F2 and Helvetica Bold as /F3.
fn pdf(ops: Vec<Operation>) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let helv = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
    let cour = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier" });
    let bold = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica-Bold" });
    let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => helv, "F2" => cour, "F3" => bold } });
    let content = doc.add_object(Stream::new(dictionary! {}, Content { operations: ops }.encode().unwrap()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => content, "Resources" => resources,
        "MediaBox" => vec![0.into(), 0.into(), 600.into(), 400.into()],
    });
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn text(ops: &mut Vec<Operation>, font: &str, size: f32, x: f32, y: f32, s: &str) {
    ops.push(op("BT", vec![]));
    ops.push(op("Tf", vec![Object::Name(font.as_bytes().to_vec()), n(size)]));
    ops.push(op("Td", vec![n(x), n(y)]));
    ops.push(op("Tj", vec![Object::string_literal(s)]));
    ops.push(op("ET", vec![]));
}

fn hline(ops: &mut Vec<Operation>, x0: f32, x1: f32, y: f32) {
    ops.push(op("m", vec![n(x0), n(y)]));
    ops.push(op("l", vec![n(x1), n(y)]));
    ops.push(op("S", vec![]));
}

/// An ellipse path (four Bézier quarters).
fn ellipse(ops: &mut Vec<Operation>, cx: f32, cy: f32, rx: f32, ry: f32) {
    let k = 0.5523;
    ops.push(op("m", vec![n(cx + rx), n(cy)]));
    ops.push(op("c", vec![n(cx + rx), n(cy + k * ry), n(cx + k * rx), n(cy + ry), n(cx), n(cy + ry)]));
    ops.push(op("c", vec![n(cx - k * rx), n(cy + ry), n(cx - rx), n(cy + k * ry), n(cx - rx), n(cy)]));
    ops.push(op("c", vec![n(cx - rx), n(cy - k * ry), n(cx - k * rx), n(cy - ry), n(cx), n(cy - ry)]));
    ops.push(op("c", vec![n(cx + k * rx), n(cy - ry), n(cx + rx), n(cy - k * ry), n(cx + rx), n(cy)]));
    ops.push(op("h", vec![]));
}

const S: f32 = 7.0; // staff space
const NOTE_Y: f32 = 286.0; // middle line of the notation staff
const TAB_TOP: f32 = 220.0;

/// A head on the middle line with a stem going up. Returns the stem's x and tip.
fn note(ops: &mut Vec<Operation>, cx: f32, hollow: bool, stem: bool) -> (f32, f32) {
    ellipse(ops, cx, NOTE_Y, 4.5, 3.5);
    if hollow {
        ellipse(ops, cx, NOTE_Y, 3.0, 2.0);
        ops.push(op("f*", vec![]));
    } else {
        ops.push(op("f", vec![]));
    }
    let x = cx + 4.3;
    let tip = NOTE_Y + 3.5 * S;
    if stem {
        ops.push(op("w", vec![n(0.8)]));
        ops.push(op("m", vec![n(x), n(NOTE_Y)]));
        ops.push(op("l", vec![n(x), n(tip)]));
        ops.push(op("S", vec![]));
    }
    (x, tip)
}

fn fret(ops: &mut Vec<Operation>, cx: f32, string: usize, fret: &str) {
    let y = TAB_TOP - (string as f32 - 1.0) * 10.0;
    // Helvetica without /Widths: every glyph counts 0.5 em wide.
    text(ops, "F1", 10.0, cx - 2.5 * fret.len() as f32, y - 3.6, fret);
}

fn engraved_pdf() -> Vec<u8> {
    engraved_pdf_with(|_| {})
}

fn engraved_pdf_with(extra: impl Fn(&mut Vec<Operation>)) -> Vec<u8> {
    let mut ops = Vec::new();
    text(&mut ops, "F1", 20.0, 150.0, 370.0, "Test Song - Riffo Band");
    text(&mut ops, "F1", 10.0, 50.0, 330.0, "q = 100");
    text(&mut ops, "F3", 10.0, 60.0, 312.0, "Intro");
    ops.push(op("w", vec![n(0.4)]));
    for i in 0..5 {
        hline(&mut ops, 50.0, 550.0, 300.0 - i as f32 * S);
    }
    for i in 0..6 {
        hline(&mut ops, 50.0, 550.0, TAB_TOP - i as f32 * 10.0);
    }
    // Bar lines, one per staff.
    for x in [50.0, 300.0, 550.0] {
        ops.push(op("re", vec![n(x - 0.5), n(272.0), n(1.0), n(28.0)]));
        ops.push(op("re", vec![n(x - 0.5), n(170.0), n(1.0), n(50.0)]));
        ops.push(op("f", vec![]));
    }
    // Bar 1: four quarters, 3rd fret on the B string.
    for cx in [90.0, 150.0, 210.0, 270.0] {
        note(&mut ops, cx, false, true);
        fret(&mut ops, cx, 2, "3");
    }
    // Bar 2: two beamed eighths, then a half note (open high E).
    let (x1, tip) = note(&mut ops, 340.0, false, true);
    let (x2, _) = note(&mut ops, 380.0, false, true);
    ops.push(op("m", vec![n(x1 - 0.4), n(tip)]));
    ops.push(op("l", vec![n(x2 + 0.4), n(tip)]));
    ops.push(op("l", vec![n(x2 + 0.4), n(tip - 3.5)]));
    ops.push(op("l", vec![n(x1 - 0.4), n(tip - 3.5)]));
    ops.push(op("h", vec![]));
    ops.push(op("f", vec![]));
    fret(&mut ops, 340.0, 3, "5");
    fret(&mut ops, 380.0, 3, "7");
    note(&mut ops, 450.0, true, true);
    fret(&mut ops, 450.0, 1, "0");
    extra(&mut ops);
    pdf(ops)
}

/// A small filled dot.
fn dot(ops: &mut Vec<Operation>, cx: f32, cy: f32) {
    ellipse(ops, cx, cy, 1.5, 1.5);
    ops.push(op("f", vec![]));
}

#[test]
fn engraved_tab_reads_repeats_jumps_and_words() {
    let bytes = engraved_pdf_with(|ops| {
        text(ops, "F1", 10.0, 400.0, 350.0, "Capo 2");
        // Start repeat after the clef, end repeat (x3) at the end of bar 1.
        for y in [NOTE_Y + 0.5 * S, NOTE_Y - 0.5 * S] {
            dot(ops, 56.0, y);
            dot(ops, 295.0, y);
        }
        ops.push(op("re", vec![n(52.0), n(272.0), n(1.0), n(28.0)]));
        ops.push(op("f", vec![]));
        text(ops, "F1", 9.0, 280.0, 306.0, "x3");
        text(ops, "F1", 9.0, 60.0, 318.0, "Segno");
        text(ops, "F1", 9.0, 470.0, 318.0, "D.S. al Coda");
        text(ops, "F1", 9.0, 320.0, 306.0, "rit.");
        // A dynamic under the tab.
        text(ops, "F1", 10.0, 86.0, 150.0, "pp");
    });
    let score = riffo_formats::read_bytes(&bytes).unwrap();
    assert!(!score.approximate_rhythm);
    assert_eq!(score.tracks[0].capo, 2);
    let mb = &score.master_bars;
    assert_eq!(mb.len(), 2);
    assert!(mb[0].repeat_start);
    assert_eq!(mb[0].repeat_count, 3);
    assert!(!mb[1].repeat_start);
    assert_eq!(mb[1].repeat_count, 0);
    assert_eq!(mb[0].targets, vec![Target::Segno]);
    assert_eq!(mb[1].jump, Some(Jump::Back { from: JumpFrom::Segno, until: JumpUntil::Coda }));
    assert_eq!(mb[1].glide_to, Some(75.0));
    assert_eq!(score.tracks[0].bars[0].voices[0].beats[0].dynamic, Some(Dynamic::PP));
    // The repeat dots are not read as notes or dots.
    let values: Vec<(u8, bool)> = score.tracks[0].bars[0].voices[0].beats.iter().map(|b| (b.duration.value, b.duration.dots > 0)).collect();
    assert_eq!(values, vec![(4, false); 4]);
}

#[test]
fn engraved_tab_reads_notes_and_rhythm() {
    let score = riffo_formats::read_bytes(&engraved_pdf()).unwrap();
    assert_eq!(score.title, "Test Song");
    assert_eq!(score.artist, "Riffo Band");
    assert_eq!(score.tempo, 100.0);
    assert!(!score.approximate_rhythm);
    assert_eq!(score.master_bars.len(), 2);
    assert_eq!((score.master_bars[0].numerator, score.master_bars[0].denominator), (4, 4));
    assert_eq!(score.master_bars[0].section.as_deref(), Some("Intro"));

    let track = &score.tracks[0];
    assert_eq!(track.tuning, vec![64, 59, 55, 50, 45, 40]);
    let beats = |b: usize| -> Vec<(u8, Vec<(u8, u8)>)> {
        track.bars[b].voices[0].beats.iter().map(|x| (x.duration.value, x.notes.iter().map(|n| (n.string, n.fret)).collect())).collect()
    };
    assert_eq!(beats(0), vec![(4, vec![(2, 3)]); 4]);
    assert_eq!(beats(1), vec![(8, vec![(3, 5)]), (8, vec![(3, 7)]), (2, vec![(1, 0)])]);
}

#[test]
fn text_tab_pdf_is_read_with_its_columns() {
    let mut ops = Vec::new();
    text(&mut ops, "F2", 16.0, 50.0, 360.0, "Little Riff - Somebody");
    let rows = ["e|-------0-------|", "B|-----1---1-----|", "G|---2-------2---|", "D|-2-----------2-|", "A|---------------|", "E|---------------|"];
    for (i, r) in rows.iter().enumerate() {
        text(&mut ops, "F2", 10.0, 50.0, 300.0 - i as f32 * 12.0, r);
    }
    let score = riffo_formats::read_bytes(&pdf(ops)).unwrap();
    assert_eq!(score.title, "Little Riff");
    assert!(score.approximate_rhythm);
    let notes: Vec<Vec<(u8, u8)>> = score.tracks[0].bars[0].voices[0]
        .beats
        .iter()
        .filter(|b| !b.notes.is_empty())
        .map(|b| b.notes.iter().map(|n| (n.string, n.fret)).collect())
        .collect();
    assert_eq!(notes, vec![vec![(4, 2)], vec![(3, 2)], vec![(2, 1)], vec![(1, 0)], vec![(2, 1)], vec![(3, 2)], vec![(4, 2)]]);
}

#[test]
fn pdf_without_text_is_refused() {
    let ops = vec![op("re", vec![n(10.0), n(10.0), n(100.0), n(100.0)]), op("f", vec![])];
    let err = riffo_formats::read_bytes(&pdf(ops)).unwrap_err();
    assert!(err.to_string().contains("scan"), "{err}");
}
