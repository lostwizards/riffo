//! Prints the text lines of every page: `pdf_text file.pdf`.
use riffo_formats::pdf::{page::read_pages, text};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let pages = read_pages(&std::fs::read(&a[1]).unwrap()).unwrap();
    for (i, p) in pages.iter().enumerate() {
        for l in text::lines(p) {
            if l.text.chars().any(char::is_alphabetic) || l.text.contains('=') {
                println!("p{} y={:.0} x={:.0} s={:.1}{} {:?}", i + 1, l.y, l.x0, l.size, if l.bold { " b" } else { "" }, l.text);
            }
        }
    }
}
