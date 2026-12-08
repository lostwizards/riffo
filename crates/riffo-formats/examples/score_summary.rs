//! Prints a whole score compactly, one bar per line: `score_summary <file> [track]`.
//! Beats are `value[.][³]:string/fret…`, `t` tied, `pm` palm mute, `h` hammer-on, `b2` bend,
//! `~` vibrato, `/` slide, `>` accent, `.` staccato, `g` ghost, `x` dead, `lr` let ring, `r` rest.
//! Beats may carry `{ff}` (dynamic), `<`/`>>` (hairpin), `𝄐` (fermata), `*` (grace).
//! Bars show swing, glides, jumps and signs.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let score = riffo_formats::read_file(std::path::Path::new(&a[1])).unwrap_or_else(|e| panic!("{e}"));
    let t: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
    println!("{} — {} | tempo {} | approx {} | tracks {}", score.title, score.artist, score.tempo, score.approximate_rhythm, score.tracks.len());
    for tr in &score.tracks {
        println!("track {:?} program {} tuning {:?} capo {}", tr.name, tr.program, tr.tuning, tr.capo);
    }
    for (i, (mb, bar)) in score.master_bars.iter().zip(&score.tracks[t].bars).enumerate() {
        let beats: Vec<String> = bar.voices[0]
            .beats
            .iter()
            .map(|b| {
                let d = format!("{}{}{}", b.duration.value, ".".repeat(b.duration.dots as usize), if b.duration.tuplet.is_some() { "³" } else { "" });
                let mut pre = String::new();
                if let Some(x) = b.dynamic {
                    pre += &format!("{{{x:?}}}").to_lowercase();
                }
                match b.hairpin {
                    Some(riffo_core::score::Hairpin::Crescendo) => pre += "<",
                    Some(riffo_core::score::Hairpin::Decrescendo) => pre += ">>",
                    None => {}
                }
                if b.fermata {
                    pre += "𝄐";
                }
                if b.grace {
                    pre += "*";
                }
                let d = format!("{pre}{d}");
                if b.notes.is_empty() {
                    return format!("{d}r");
                }
                let ns: Vec<String> = b.notes.iter().map(|n| {
                        let mut f = String::new();
                        if n.tie { f += "t" }
                        if n.palm_mute { f += "pm" }
                        if n.hammer { f += "h" }
                        if n.bend != 0.0 { f += &format!("b{}", n.bend) }
                        if n.vibrato { f += "~" }
                        if n.slide != riffo_core::score::Slide::None { f += &format!("/{:?}", n.slide) }
                        if n.accent { f += ">" }
                        if n.staccato { f += "." }
                        if n.ghost { f += "g" }
                        if n.dead { f += "x" }
                        if n.let_ring { f += "lr" }
                        format!("{}/{}{f}", n.string, n.fret)
                    }).collect();
                format!("{d}:{}", ns.join(","))
            })
            .collect();
        println!("{:>3} {}/{}{} {}{}", i + 1, mb.numerator, mb.denominator, {
            let mut m = String::new();
            if !mb.triplet_feel.is_none() { m += " swing" }
            if let Some(t) = mb.tempo { m += &format!(" ♩={t}") }
            if let Some(g) = mb.glide_to { m += &format!(" →♩={g:.0}") }
            if mb.repeat_start { m += " |:" }
            if mb.repeat_count > 0 { m += &format!(" :|x{}", mb.repeat_count) }
            if mb.alternate_endings != 0 { m += &format!(" [{:b}]", mb.alternate_endings) }
            for t in &mb.targets { m += &format!(" @{t:?}") }
            if let Some(j) = mb.jump { m += &format!(" ⤴{j:?}") }
            m
        }, mb.section.as_deref().map(|s| format!("[{s}] ")).unwrap_or_default(), beats.join("  "));
    }
}
