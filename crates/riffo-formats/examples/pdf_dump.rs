//! Prints what the PDF reader sees on one page: `pdf_dump file.pdf [page] [y0 y1] [subs]`.
//! With `subs`, every subpath is listed on its own (staff lines often share one big path).
use riffo_formats::pdf::page::read_pages;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let pages = read_pages(&std::fs::read(&a[1]).unwrap()).unwrap();
    let n: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let (y0, y1): (f32, f32) = (a.get(3).and_then(|s| s.parse().ok()).unwrap_or(0.0), a.get(4).and_then(|s| s.parse().ok()).unwrap_or(1e9));
    let p = &pages[n];
    println!("{} pages; page {n}: {}x{}  glyphs {} shapes {}", pages.len(), p.width, p.height, p.glyphs.len(), p.shapes.len());
    for g in p.glyphs.iter().filter(|g| g.y >= y0 && g.y <= y1) {
        println!("G {:?} x={:.1} y={:.1} w={:.1} size={:.1}{}", g.ch, g.x, g.y, g.w, g.size, if g.bold { " bold" } else { "" });
    }
    if a.get(5).is_some_and(|x| x == "subs") {
        for s in &p.shapes {
            for x in s.subs.iter().filter(|x| x.bbox.y0 >= y0 && x.bbox.y1 <= y1) {
                let b = x.bbox;
                println!("P {}{} ({:.1},{:.1})-({:.1},{:.1}) {:.1}x{:.1} {}pts {}c", if s.fill { "F" } else { "" }, if s.stroke { "S" } else { "" }, b.x0, b.y0, b.x1, b.y1, b.w(), b.h(), x.pts.len(), x.curves);
            }
        }
        return;
    }
    for s in p.shapes.iter().filter(|s| s.bbox.y0 >= y0 && s.bbox.y1 <= y1) {
        let b = s.bbox;
        let subs: Vec<String> = s.subs.iter().map(|x| format!("[{}pts {}c {:.1}x{:.1}]", x.pts.len(), x.curves, x.bbox.w(), x.bbox.h())).collect();
        println!("S {}{} w={:.2} box=({:.1},{:.1})-({:.1},{:.1}) {:.1}x{:.1} {}", if s.fill { "F" } else { "" }, if s.stroke { "S" } else { "" }, s.width, b.x0, b.y0, b.x1, b.y1, b.w(), b.h(), subs.join(" "));
    }
}
