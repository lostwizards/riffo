//! Plain-text (ASCII) tabs, e.g.
//!
//! ```text
//! e|-----------0---|
//! B|-------1-------|
//! G|---2-------2---|
//! ```
//!
//! Text tabs say which fret to play but not when, so the rhythm is guessed
//! from the spacing between columns, quantised to a 16th-note grid inside each
//! bar. The resulting score is flagged `approximate_rhythm`.

use riffo_core::score::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstrumentHint {
    Guitar,
    Bass,
    Ukulele,
}

struct TabLine<'a> {
    label: Option<String>,
    body: &'a str,
}

/// Splits `e|---3---|` into label `e` and body `---3---|`.
fn split_line(line: &str) -> Option<TabLine<'_>> {
    let trimmed = line.trim_end();
    let start = trimmed.len() - trimmed.trim_start().len();
    let s = &trimmed[start..];
    // Optional note-name label followed by a separator.
    let mut label = None;
    let mut body = s;
    let chars: Vec<char> = s.chars().take(4).collect();
    if let Some(&c0) = chars.first() {
        if "abcdefgABCDEFG".contains(c0) {
            let mut len = 1;
            if let Some(&c1) = chars.get(1) {
                if c1 == '#' || c1 == 'b' {
                    len = 2;
                }
            }
            let rest = &s[len..];
            let rest_trim = rest.trim_start();
            if rest_trim.starts_with(['|', ')', ':', '-']) {
                label = Some(s[..len].to_string());
                body = rest_trim.strip_prefix(['|', ')', ':']).unwrap_or(rest_trim);
            }
        }
    }
    body = body.strip_prefix('|').unwrap_or(body);
    let dashes = body.chars().filter(|&c| c == '-').count();
    if dashes < 4 {
        return None;
    }
    let allowed = |c: char| c.is_ascii_digit() || "-|hpbr/\\~xsvtX()<>.^*=+ ".contains(c);
    let good = body.chars().filter(|&c| allowed(c)).count();
    if good * 10 < body.chars().count() * 9 {
        return None;
    }
    Some(TabLine { label, body })
}

#[derive(Debug, Clone)]
struct Token {
    col: usize,
    width: usize,
    string: u8,
    fret: u8,
    dead: bool,
    slide_into: bool,
    bend: bool,
    vibrato: bool,
}

fn tokens(line: &str, string: u8) -> Vec<Token> {
    let b: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_digit() || c == 'x' || c == 'X' {
            let start = i;
            let (fret, dead) = if c == 'x' || c == 'X' {
                i += 1;
                (0u8, true)
            } else {
                let mut j = i;
                while j < b.len() && b[j].is_ascii_digit() && j - i < 2 {
                    j += 1;
                }
                let mut num: u32 = b[i..j].iter().collect::<String>().parse().unwrap_or(0);
                if num > 24 && j - i == 2 {
                    // "35" with no separator is two notes in a row: keep the first digit.
                    j = i + 1;
                    num = b[i].to_digit(10).unwrap_or(0);
                }
                i = j;
                (num as u8, false)
            };
            let before = if start > 0 { b[start - 1] } else { '-' };
            let after = b.get(i).copied().unwrap_or('-');
            out.push(Token {
                col: start,
                width: i - start,
                string,
                fret,
                dead,
                slide_into: before == '/' || before == '\\',
                bend: after == 'b',
                vibrato: after == '~' || after == 'v',
            });
        } else {
            i += 1;
        }
    }
    out
}

const STANDARD: [(InstrumentHint, &[u8]); 7] = [
    (InstrumentHint::Guitar, &[64, 59, 55, 50, 45, 40]),
    (InstrumentHint::Guitar, &[64, 59, 55, 50, 45, 40, 35]),
    (InstrumentHint::Guitar, &[64, 59, 55, 50, 45, 40, 35, 30]),
    (InstrumentHint::Bass, &[43, 38, 33, 28]),
    (InstrumentHint::Bass, &[43, 38, 33, 28, 23]),
    (InstrumentHint::Bass, &[48, 43, 38, 33, 28, 23]),
    (InstrumentHint::Ukulele, &[69, 64, 60, 67]),
];

fn note_class(name: &str) -> Option<i32> {
    let mut chars = name.chars();
    let base = match chars.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let acc = match chars.next() {
        Some('#') => 1,
        Some('b') => -1,
        _ => 0,
    };
    Some((base + acc + 12) % 12)
}

/// Moves each standard pitch to the nearest pitch with the given note name.
fn retune(standard: &[u8], names_high_to_low: &[Option<i32>]) -> Vec<u8> {
    standard
        .iter()
        .zip(names_high_to_low.iter().chain(std::iter::repeat(&None)))
        .map(|(&p, name)| match name {
            Some(class) => {
                let p = p as i32;
                (p - 6..=p + 5).find(|q| q.rem_euclid(12) == *class).unwrap_or(p).clamp(0, 127) as u8
            }
            None => p,
        })
        .collect()
}

pub(crate) fn pick_tuning(hint: InstrumentHint, strings: usize, labels: &[Option<String>], declared: Option<&str>) -> (InstrumentHint, Vec<u8>) {
    // Four lines labelled G C E A are a ukulele whatever the page says.
    let label_classes: Vec<Option<i32>> = labels.iter().map(|l| l.as_deref().and_then(note_class)).collect();
    let uke = strings == 4 && label_classes == [Some(9), Some(4), Some(0), Some(7)];
    let hint = if uke {
        InstrumentHint::Ukulele
    } else if strings == 4 && hint == InstrumentHint::Guitar {
        InstrumentHint::Bass
    } else if strings == 6 && hint == InstrumentHint::Ukulele {
        InstrumentHint::Guitar
    } else {
        hint
    };
    let standard = STANDARD
        .iter()
        .find(|(h, t)| *h == hint && t.len() == strings)
        .or_else(|| STANDARD.iter().find(|(_, t)| t.len() == strings))
        .map(|(_, t)| t.to_vec())
        .unwrap_or_else(|| vec![64, 59, 55, 50, 45, 40][..strings.min(6)].to_vec());

    // The page's declared tuning is written low → high, e.g. "Eb Ab Db Gb Bb Eb".
    if let Some(declared) = declared {
        let names: Vec<Option<i32>> = declared.split_whitespace().rev().map(note_class).collect();
        if names.len() == strings && names.iter().all(Option::is_some) {
            return (hint, retune(&standard, &names));
        }
    }
    if label_classes.iter().all(Option::is_some) {
        return (hint, retune(&standard, &label_classes));
    }
    (hint, standard)
}

/// Lengths a single note can have, in 16ths.
const PLAIN: [u32; 8] = [16, 12, 8, 6, 4, 3, 2, 1];

fn split_length(mut sixteenths: u32) -> Vec<u32> {
    let mut parts = Vec::new();
    while sixteenths > 0 {
        let p = PLAIN.iter().copied().find(|&p| p <= sixteenths).unwrap_or(1);
        parts.push(p);
        sixteenths -= p;
    }
    parts
}

fn duration_of(sixteenths: u32) -> Duration {
    Duration::from_ticks(sixteenths * TICKS_PER_QUARTER / 4).unwrap_or_else(|| Duration::new(16))
}

/// Builds one 4/4 bar from beats at column positions inside a bar `width` columns wide.
fn build_bar(beats: &[(usize, Vec<Token>)], width: usize, string_count: usize) -> Bar {
    let mut voice = Voice::default();
    if beats.is_empty() {
        voice.beats.push(Beat { duration: Duration::new(1), ..Default::default() });
        return Bar { voices: vec![voice] };
    }
    let slots: u32 = 16;
    let n = beats.len();
    let mut positions: Vec<u32> = if n as u32 > slots {
        (0..n as u32).collect()
    } else {
        let w = width.max(1) as f64;
        let mut p: Vec<u32> = beats.iter().map(|(col, _)| ((*col as f64 / w) * slots as f64).floor() as u32).collect();
        for i in 1..p.len() {
            if p[i] <= p[i - 1] {
                p[i] = p[i - 1] + 1;
            }
        }
        // Too crowded at the end: fall back to even spacing.
        if p.last().copied().unwrap_or(0) >= slots {
            let step = slots / n as u32;
            p = (0..n as u32).map(|i| i * step.max(1)).collect();
        }
        p
    };
    let total = if n as u32 > slots { n as u32 } else { slots };
    positions.push(total);

    if positions[0] > 0 {
        for part in split_length(positions[0]) {
            voice.beats.push(Beat { duration: duration_of(part), ..Default::default() });
        }
    }
    for (i, (_, toks)) in beats.iter().enumerate() {
        let len = positions[i + 1] - positions[i];
        let parts = split_length(len.max(1));
        for (k, part) in parts.iter().enumerate() {
            let notes = toks
                .iter()
                .filter(|t| (t.string as usize) <= string_count)
                .map(|t| Note {
                    string: t.string,
                    fret: t.fret,
                    dead: t.dead,
                    tie: k > 0,
                    hammer: false,
                    slide: if t.slide_into && k == 0 { Slide::InBelow } else { Slide::None },
                    bend: if t.bend && k == 0 { 2.0 } else { 0.0 },
                    vibrato: t.vibrato,
                    ..Default::default()
                })
                .collect();
            let duration = if n as u32 > slots { Duration::new(16) } else { duration_of(*part) };
            voice.beats.push(Beat { duration, notes, ..Default::default() });
        }
    }
    Bar { voices: vec![voice] }
}

/// Parses all tab blocks in `content`. Returns `None` if there's no tab in it.
pub fn parse(content: &str, hint: InstrumentHint, declared_tuning: Option<&str>) -> Option<Score> {
    let cleaned = content.replace("[tab]", "\n").replace("[/tab]", "\n").replace("[ch]", "").replace("[/ch]", "");
    let lines: Vec<&str> = cleaned.lines().collect();

    // Group consecutive tab lines into blocks.
    let mut blocks: Vec<Vec<TabLine>> = Vec::new();
    let mut current: Vec<TabLine> = Vec::new();
    for line in &lines {
        match split_line(line) {
            Some(t) => current.push(t),
            None => {
                if !current.is_empty() {
                    blocks.push(std::mem::take(&mut current));
                }
            }
        }
    }
    if !current.is_empty() {
        blocks.push(current);
    }

    // The most common block height is the string count; split taller blocks.
    let mut counts = [0usize; 9];
    for b in &blocks {
        if (4..=8).contains(&b.len()) {
            counts[b.len()] += 1;
        }
    }
    let strings = (4..=8).max_by_key(|&n| (counts[n], n == 6))?;
    if counts[strings] == 0 {
        return None;
    }
    let systems: Vec<Vec<TabLine>> = blocks
        .into_iter()
        .flat_map(|b| {
            let mut out = Vec::new();
            let mut it = b.into_iter().peekable();
            while it.peek().is_some() {
                let chunk: Vec<TabLine> = it.by_ref().take(strings).collect();
                if chunk.len() == strings {
                    out.push(chunk);
                }
            }
            out
        })
        .collect();
    if systems.is_empty() {
        return None;
    }

    let labels: Vec<Option<String>> = systems[0].iter().map(|l| l.label.clone()).collect();
    let (instrument, tuning) = pick_tuning(hint, strings, &labels, declared_tuning);

    let mut bars = Vec::new();
    for system in &systems {
        let width = system.iter().map(|l| l.body.chars().count()).max().unwrap_or(0);
        // Bar lines: columns where most strings have '|'.
        let grid: Vec<Vec<char>> = system.iter().map(|l| l.body.chars().collect()).collect();
        let mut bar_cols: Vec<usize> = (0..width)
            .filter(|&c| grid.iter().filter(|row| row.get(c) == Some(&'|')).count() * 2 > strings)
            .collect();
        bar_cols.dedup_by(|a, b| *a == *b + 1);

        let mut all: Vec<Token> = Vec::new();
        for (s, row) in system.iter().enumerate() {
            all.extend(tokens(row.body, s as u8 + 1));
        }
        all.sort_by_key(|t| t.col);
        // Cluster tokens that start in the same column (allowing two-digit frets).
        let mut beats: Vec<(usize, Vec<Token>)> = Vec::new();
        for t in all {
            match beats.last_mut() {
                Some((col, toks)) if t.col < *col + toks.iter().map(|x| x.width).max().unwrap_or(1) => {
                    if !toks.iter().any(|x| x.string == t.string) {
                        toks.push(t);
                    }
                }
                _ => beats.push((t.col, vec![t])),
            }
        }
        if beats.is_empty() {
            continue;
        }

        if bar_cols.is_empty() {
            // No bar lines: play the notes as 8ths, eight to a 4/4 bar.
            for chunk in beats.chunks(8) {
                let mut voice = Voice::default();
                for (_, toks) in chunk {
                    let notes = toks
                        .iter()
                        .filter(|t| (t.string as usize) <= strings)
                        .map(|t| Note { string: t.string, fret: t.fret, dead: t.dead, vibrato: t.vibrato, ..Default::default() })
                        .collect();
                    voice.beats.push(Beat { duration: Duration::new(8), notes, ..Default::default() });
                }
                for _ in chunk.len()..8 {
                    voice.beats.push(Beat { duration: Duration::new(8), ..Default::default() });
                }
                bars.push(Bar { voices: vec![voice] });
            }
        } else {
            let mut edges = vec![0usize];
            edges.extend(bar_cols.iter().copied());
            edges.push(width);
            for w in edges.windows(2) {
                let (a, b) = (w[0], w[1]);
                if b <= a + 2 {
                    continue;
                }
                let inside: Vec<(usize, Vec<Token>)> = beats
                    .iter()
                    .filter(|(c, _)| *c > a && *c < b || (a == 0 && *c == 0))
                    .map(|(c, t)| (c - a, t.clone()))
                    .collect();
                if inside.is_empty() && a == 0 {
                    continue; // leading space before the first bar line
                }
                bars.push(build_bar(&inside, b - a, strings));
            }
        }
    }
    if bars.is_empty() || bars.iter().all(|b| b.voices[0].beats.iter().all(|be| be.notes.is_empty())) {
        return None;
    }

    // Hammer-ons/pull-offs are marked on the note they lead into; move them to the origin.
    let mut score = Score {
        title: String::new(),
        artist: String::new(),
        tempo: 90.0,
        master_bars: vec![MasterBar::default(); bars.len()],
        tracks: vec![Track {
            name: match instrument {
                InstrumentHint::Guitar => "Guitar".into(),
                InstrumentHint::Bass => "Bass".into(),
                InstrumentHint::Ukulele => "Ukulele".into(),
            },
            tuning,
            program: match instrument {
                InstrumentHint::Guitar => 25,
                InstrumentHint::Bass => 33,
                InstrumentHint::Ukulele => 24,
            },
            bars,
            capo: header_capo(content),
            ..Default::default()
        }],
        approximate_rhythm: true,
    };
    if let Some(feel) = header_feel(content) {
        for mb in &mut score.master_bars {
            mb.triplet_feel = feel;
        }
    }
    score.normalize();
    Some(score)
}

/// Text lines that aren't tab staff lines.
fn header_lines(content: &str) -> impl Iterator<Item = &str> {
    content.lines().filter(|l| l.matches(['|', '-']).count() < 6)
}

/// "Capo 3", "capo: III" written around the tab.
fn header_capo(content: &str) -> u8 {
    header_lines(content).find_map(crate::pdf::words::capo_in).unwrap_or(0)
}

/// "Swing", "Shuffle", "swung 16ths" written around the tab.
fn header_feel(content: &str) -> Option<TripletFeel> {
    header_lines(content).find_map(|l| {
        let low = l.to_lowercase();
        if !(low.contains("swing") || low.contains("shuffle") || low.contains("swung")) || low.contains("no swing") || low.contains("straight") {
            return None;
        }
        Some(if low.contains("16") || low.contains("sixteenth") { TripletFeel::Sixteenth } else { TripletFeel::Eighth })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIFF: &str = "\
Intro riff
e|----------------|----------------|
B|----------------|----------------|
G|----------------|----------------|
D|----------------|--------2-------|
A|----2-----------|--0h2-------0---|
E|0-------3---0---|0---------------|
";

    #[test]
    fn swing_and_capo_written_above_the_tab() {
        let tab = format!("Capo 3\nShuffle feel\n{RIFF}");
        let score = parse(&tab, InstrumentHint::Guitar, None).unwrap();
        assert_eq!(score.tracks[0].capo, 3);
        assert!(score.master_bars.iter().all(|mb| mb.triplet_feel == TripletFeel::Eighth));
        let plain = parse(RIFF, InstrumentHint::Guitar, None).unwrap();
        assert_eq!(plain.tracks[0].capo, 0);
        assert!(plain.master_bars.iter().all(|mb| mb.triplet_feel == TripletFeel::None));
    }

    #[test]
    fn parses_bars_and_spacing() {
        let s = parse(RIFF, InstrumentHint::Guitar, None).unwrap();
        let t = &s.tracks[0];
        assert_eq!(t.tuning, vec![64, 59, 55, 50, 45, 40]);
        assert_eq!(s.master_bars.len(), 2);
        let b0: Vec<Vec<(u8, u8)>> =
            t.bars[0].voices[0].beats.iter().map(|b| b.notes.iter().map(|n| (n.string, n.fret)).collect()).collect();
        assert_eq!(b0, vec![vec![(6, 0)], vec![(5, 2)], vec![(6, 3)], vec![(6, 0)]]);
        // Evenly spaced quarter notes: positions 0, 4, 8, 12 of 16.
        assert!(t.bars[0].voices[0].beats.iter().all(|b| b.duration == Duration::new(4)));
        for (i, bar) in t.bars.iter().enumerate() {
            let len: u32 = bar.voices[0].beats.iter().map(Beat::ticks).sum();
            assert_eq!(len, 3840, "bar {i}");
        }
        assert!(s.approximate_rhythm);
    }

    #[test]
    fn reads_tunings_from_labels_and_declarations() {
        let drop_d = "e|-----|\nB|-----|\nG|-----|\nD|-----|\nA|-----|\nD|-0---|\n";
        let s = parse(drop_d, InstrumentHint::Guitar, None).unwrap();
        assert_eq!(s.tracks[0].tuning, vec![64, 59, 55, 50, 45, 38]);
        let s = parse(drop_d, InstrumentHint::Guitar, Some("Eb Ab Db Gb Bb Eb")).unwrap();
        assert_eq!(s.tracks[0].tuning, vec![63, 58, 54, 49, 44, 39]);
    }

    #[test]
    fn ukulele_and_bass() {
        let uke = "A|--0--|\nE|--0--|\nC|--0--|\nG|--2--|\n";
        let s = parse(uke, InstrumentHint::Guitar, None).unwrap();
        assert_eq!(s.tracks[0].tuning, vec![69, 64, 60, 67]);
        assert_eq!(s.tracks[0].program, 24);
        let bass = "G|------|\nD|------|\nA|--5---|\nE|3-----|\n";
        let s = parse(bass, InstrumentHint::Bass, None).unwrap();
        assert_eq!(s.tracks[0].tuning, vec![43, 38, 33, 28]);
    }

    #[test]
    fn no_bar_lines_and_two_digit_frets() {
        let t = "e)-----12-----\nb)------------\ng)------------\nd)------------\na)--7--9------\ne)--5--7------\n";
        let s = parse(t, InstrumentHint::Guitar, None).unwrap();
        let notes: Vec<Vec<(u8, u8)>> = s.tracks[0].bars[0].voices[0]
            .beats
            .iter()
            .filter(|b| !b.notes.is_empty())
            .map(|b| {
                let mut n: Vec<(u8, u8)> = b.notes.iter().map(|n| (n.string, n.fret)).collect();
                n.sort();
                n
            })
            .collect();
        assert_eq!(notes, vec![vec![(5, 7), (6, 5)], vec![(1, 12), (5, 9), (6, 7)]]);
    }

    #[test]
    fn prose_is_not_a_tab() {
        assert!(parse("Just some lyrics\nand chords Am G C", InstrumentHint::Guitar, None).is_none());
    }
}
