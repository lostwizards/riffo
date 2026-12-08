//! Words printed on engraved tabs that change how the music is played:
//! jumps (D.S. al Coda…), signs, repeat counts, endings, tempo words, capo.

use riffo_core::score::{Jump, JumpFrom, JumpUntil, Target};

/// What a piece of text on the score means.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Word {
    Jump(Jump),
    Target(Target),
    /// "x3" / "3x" at the end of a repeat: play it this many times.
    Times(u8),
    /// "1." / "2." / "1., 2." over an ending: bit 0 = first time…
    Ending(u8),
    Rit,
    Accel,
    ATempo,
    LetRing,
}

fn squeeze(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect()
}

/// Reads one text line of the score.
pub fn word(text: &str) -> Option<Word> {
    let t = text.trim();
    let sq = squeeze(t);
    if sq.is_empty() {
        return None;
    }
    // Jumps back: D.C. / D.S. / D.S.S. (al Fine, al Coda, al Double Coda).
    let from = if sq.starts_with("d.c.") || sq.starts_with("dacapo") {
        Some(JumpFrom::Start)
    } else if sq.starts_with("d.s.s.") || sq.starts_with("dalsegnosegno") || sq.starts_with("dasegnosegno") {
        Some(JumpFrom::SegnoSegno)
    } else if sq.starts_with("d.s.") || sq.starts_with("dalsegno") || sq.starts_with("dasegno") {
        Some(JumpFrom::Segno)
    } else {
        None
    };
    if let Some(from) = from {
        let until = if sq.contains("alfine") {
            JumpUntil::Fine
        } else if sq.contains("aldoublecoda") {
            JumpUntil::DoubleCoda
        } else if sq.contains("alcoda") {
            JumpUntil::Coda
        } else {
            JumpUntil::End
        };
        return Some(Word::Jump(Jump::Back { from, until }));
    }
    let bare = sq.trim_end_matches(['𝄌', '𝄋', '.', ':']);
    match bare {
        "tocoda" | "alcoda" => return Some(Word::Jump(Jump::ToCoda)),
        "todoublecoda" => return Some(Word::Jump(Jump::ToDoubleCoda)),
        "fine" => return Some(Word::Target(Target::Fine)),
        "coda" => return Some(Word::Target(Target::Coda)),
        "doublecoda" => return Some(Word::Target(Target::DoubleCoda)),
        "segno" => return Some(Word::Target(Target::Segno)),
        "segnosegno" => return Some(Word::Target(Target::SegnoSegno)),
        "rit" | "ritard" | "ritardando" | "rall" | "rallentando" | "ritenuto" | "riten" => return Some(Word::Rit),
        "accel" | "accelerando" => return Some(Word::Accel),
        "atempo" => return Some(Word::ATempo),
        "letring" => return Some(Word::LetRing),
        _ => {}
    }
    // The music-font signs, when the PDF maps them to text.
    if sq.contains('𝄌') && sq.contains("to") {
        return Some(Word::Jump(Jump::ToCoda));
    }
    if sq == "𝄌" {
        return Some(Word::Target(Target::Coda));
    }
    if sq == "𝄋" {
        return Some(Word::Target(Target::Segno));
    }
    // "x3", "3x", "×4"
    let digits: String = sq.chars().filter(char::is_ascii_digit).collect();
    let marks: String = sq.chars().filter(|c| !c.is_ascii_digit()).collect();
    if !digits.is_empty() && (marks == "x" || marks == "×") {
        return digits.parse::<u8>().ok().filter(|n| (2..=16).contains(n)).map(Word::Times);
    }
    // "1." "2." "1.2." "1.,2." "1.-3."
    if sq.ends_with('.') && sq.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-')) {
        let mut bits = 0u8;
        for part in sq.replace(".-", "-").split([',', '.']).filter(|p| !p.is_empty()) {
            if let Some((a, b)) = part.split_once('-') {
                let (a, b): (u8, u8) = (a.parse().ok()?, b.parse().ok()?);
                for k in a..=b.min(8) {
                    bits |= 1 << (k.max(1) - 1);
                }
            } else {
                let k: u8 = part.parse().ok()?;
                if !(1..=8).contains(&k) {
                    return None;
                }
                bits |= 1 << (k - 1);
            }
        }
        return (bits != 0).then_some(Word::Ending(bits));
    }
    None
}

/// "Capo 2", "Capo: 3rd fret", "capo fret 4", "Capo II".
pub fn capo_in(text: &str) -> Option<u8> {
    let low = text.to_lowercase();
    let at = low.find("capo")?;
    let rest = &low[at + 4..];
    if rest.trim_start().starts_with("no") || rest.contains("none") {
        return None;
    }
    let digits: String = rest.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
    if let Ok(n) = digits.parse::<u8>() {
        return (1..=12).contains(&n).then_some(n);
    }
    let roman = rest.trim_start_matches([' ', ':', '-']).split_whitespace().next()?;
    ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii"].iter().position(|r| *r == roman).map(|i| i as u8 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumps_and_signs() {
        assert_eq!(word("D.S. al Coda"), Some(Word::Jump(Jump::Back { from: JumpFrom::Segno, until: JumpUntil::Coda })));
        assert_eq!(word("D.C. al Fine"), Some(Word::Jump(Jump::Back { from: JumpFrom::Start, until: JumpUntil::Fine })));
        assert_eq!(word("Da Capo"), Some(Word::Jump(Jump::Back { from: JumpFrom::Start, until: JumpUntil::End })));
        assert_eq!(word("D.S.S. al Double Coda"), Some(Word::Jump(Jump::Back { from: JumpFrom::SegnoSegno, until: JumpUntil::DoubleCoda })));
        assert_eq!(word("To Coda"), Some(Word::Jump(Jump::ToCoda)));
        assert_eq!(word("Fine"), Some(Word::Target(Target::Fine)));
        assert_eq!(word("Coda"), Some(Word::Target(Target::Coda)));
        assert_eq!(word("Verse"), None);
        assert_eq!(word("Final Chorus"), None);
    }

    #[test]
    fn repeat_counts_endings_and_tempo_words() {
        assert_eq!(word("x3"), Some(Word::Times(3)));
        assert_eq!(word("4x"), Some(Word::Times(4)));
        assert_eq!(word("1."), Some(Word::Ending(0b1)));
        assert_eq!(word("2."), Some(Word::Ending(0b10)));
        assert_eq!(word("1., 2."), Some(Word::Ending(0b11)));
        assert_eq!(word("1.-3."), Some(Word::Ending(0b111)));
        assert_eq!(word("12"), None);
        assert_eq!(word("rit."), Some(Word::Rit));
        assert_eq!(word("accel."), Some(Word::Accel));
        assert_eq!(word("a tempo"), Some(Word::ATempo));
        assert_eq!(word("let ring"), Some(Word::LetRing));
    }

    #[test]
    fn capo() {
        assert_eq!(capo_in("Capo 2"), Some(2));
        assert_eq!(capo_in("capo: 3rd fret"), Some(3));
        assert_eq!(capo_in("Capo fret 4"), Some(4));
        assert_eq!(capo_in("Capo III"), Some(3));
        assert_eq!(capo_in("No capo"), None);
        assert_eq!(capo_in("Standard tuning"), None);
    }
}
