//! MusicXML reader (`.musicxml`, `.xml`, and zipped `.mxl`), as written by
//! Guitar Pro, MuseScore, Sibelius, Finale and friends.
//!
//! Tab staves give string and fret directly. Parts written only in standard
//! notation get frets worked out from the pitches (lowest position first).
//! A guitar part with both a notation and a tab staff is read from the tab.

use crate::FormatError;
use riffo_core::score::*;
use roxmltree::{Document, Node};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.children().filter(move |c| c.has_tag_name(name))
}

fn text(node: Option<Node>) -> String {
    node.and_then(|n| n.text()).unwrap_or("").trim().to_string()
}

fn num<T: std::str::FromStr>(node: Option<Node>) -> Option<T> {
    text(node).parse().ok()
}

fn has(node: Node, path: &[&str]) -> bool {
    let mut n = node;
    for name in path {
        match child(n, name) {
            Some(c) => n = c,
            None => return false,
        }
    }
    true
}

/// True if the bytes look like MusicXML (or a zipped .mxl holding it).
pub fn looks_like(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]);
    head.contains("<score-partwise") || head.contains("<score-timewise") || head.contains("MusicXML")
}

/// The score XML inside an .mxl archive.
pub fn from_mxl(bytes: &[u8]) -> Result<String, FormatError> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| FormatError::NotThisFormat)?;
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok()).map(|n| n.into_owned()).collect();
    let mut read = |name: &str| -> Option<String> {
        let mut entry = zip.by_name(name).ok()?;
        if entry.size() > 64 * 1024 * 1024 {
            return None;
        }
        let mut s = String::new();
        entry.read_to_string(&mut s).ok()?;
        Some(s)
    };
    // META-INF/container.xml names the score; else take the first .xml/.musicxml.
    let root = read("META-INF/container.xml").and_then(|c| {
        let doc = Document::parse(&c).ok()?;
        let r = doc.descendants().find(|n| n.has_tag_name("rootfile"))?.attribute("full-path")?.to_string();
        Some(r)
    });
    if let Some(xml) = root.as_deref().and_then(&mut read) {
        return Ok(xml);
    }
    for name in names {
        if !name.starts_with("META-INF") && (name.ends_with(".musicxml") || name.ends_with(".xml")) {
            if let Some(xml) = read(&name) {
                return Ok(xml);
            }
        }
    }
    Err(FormatError::Invalid("no score in archive"))
}

/// What the part list says about a part.
#[derive(Default, Clone)]
struct PartInfo {
    name: String,
    program: Option<u8>,
    percussion: bool,
    /// Drum instrument id → MIDI key.
    drum_keys: HashMap<String, u8>,
}

/// A beat being collected: notes that start together in one voice.
#[derive(Default)]
struct Event {
    start: u32,
    ticks: u32,
    duration: Option<Duration>,
    notes: Vec<Note>,
    /// Sounding pitches of notes that had no tab position (fretted later).
    pitches: Vec<(u8, Note)>,
    grace: bool,
    tremolo: bool,
    fermata: bool,
    text: Option<String>,
    dynamic: Option<Dynamic>,
    tempo: Option<f32>,
}

pub fn read(xml: &str) -> Result<Score, FormatError> {
    let doc = Document::parse_with_options(xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() })
        .map_err(|_| FormatError::Invalid("musicxml"))?;
    let root = doc.root_element();
    if root.has_tag_name("score-timewise") {
        return Err(FormatError::Invalid("timewise MusicXML is not supported; export it as partwise"));
    }
    if !root.has_tag_name("score-partwise") {
        return Err(FormatError::NotThisFormat);
    }

    let mut score = Score { title: text(child(root, "work").and_then(|w| child(w, "work-title"))), ..Default::default() };
    if score.title.is_empty() {
        score.title = text(child(root, "movement-title"));
    }
    if let Some(id) = child(root, "identification") {
        let creators: Vec<Node> = children(id, "creator").collect();
        let pick = |kind: &str| creators.iter().find(|c| c.attribute("type") == Some(kind)).map(|c| text(Some(*c)));
        score.artist = pick("artist").or_else(|| pick("composer")).or_else(|| creators.first().map(|c| text(Some(*c)))).unwrap_or_default();
    }

    // Part list: names, sounds, drum kits.
    let mut infos: HashMap<String, PartInfo> = HashMap::new();
    if let Some(list) = child(root, "part-list") {
        for sp in children(list, "score-part") {
            let Some(id) = sp.attribute("id") else { continue };
            let mut info = PartInfo { name: text(child(sp, "part-name")), ..Default::default() };
            for mi in children(sp, "midi-instrument") {
                if num::<u8>(child(mi, "midi-channel")) == Some(10) {
                    info.percussion = true;
                }
                if let Some(p) = num::<u8>(child(mi, "midi-program")) {
                    info.program.get_or_insert(p.saturating_sub(1).min(127));
                }
                if let (Some(inst), Some(key)) = (mi.attribute("id"), num::<u8>(child(mi, "midi-unpitched"))) {
                    info.drum_keys.insert(inst.to_string(), key.saturating_sub(1).min(127));
                }
            }
            infos.insert(id.to_string(), info);
        }
    }

    let parts: Vec<Node> = children(root, "part").collect();
    if parts.is_empty() {
        return Err(FormatError::Invalid("no parts"));
    }
    let bar_count = parts.iter().map(|p| children(*p, "measure").count()).max().unwrap_or(0);
    if bar_count == 0 {
        return Err(FormatError::Invalid("no measures"));
    }
    score.master_bars = vec![MasterBar::default(); bar_count];
    let mut tempo_set = false;

    for (pi, part) in parts.iter().enumerate() {
        let info = part.attribute("id").and_then(|id| infos.get(id)).cloned().unwrap_or_default();
        let mut track = Track { name: info.name.clone(), program: info.program.unwrap_or(25), ..Default::default() };
        track.percussion = info.percussion;
        let first = pi == 0;

        let mut divisions: u32 = 1;
        let mut tab_staff: Option<String> = None;
        let mut tuning_low_first: Vec<u8> = Vec::new();
        let mut transpose: i32 = 0;
        let (mut num_beats, mut beat_type) = (4u8, 4u8);
        let mut has_tab_positions = false;
        // Hammer/pull and ties start on one note and end on the next.
        let mut bars_events: Vec<BTreeMap<String, Vec<Event>>> = Vec::with_capacity(bar_count);

        for (m, measure) in children(*part, "measure").enumerate() {
            let mb_template = first;
            let mut events: BTreeMap<String, Vec<Event>> = BTreeMap::new();
            let mut pos: u32 = 0; // ticks from the bar start
            let mut last_start: u32 = 0;
            let mut pending_text: Option<String> = None;
            let mut pending_dynamic: Option<Dynamic> = None;
            let mut pending_tempo: Option<f32> = None;
            let mut max_pos: u32 = 0;

            for el in measure.children().filter(|c| c.is_element()) {
                match el.tag_name().name() {
                    "attributes" => {
                        if let Some(d) = num::<u32>(child(el, "divisions")) {
                            divisions = d.max(1);
                        }
                        if let Some(t) = child(el, "time") {
                            if let (Some(b), Some(bt)) = (num::<u8>(child(t, "beats")), num::<u8>(child(t, "beat-type"))) {
                                num_beats = b;
                                beat_type = bt;
                            } else if let Some(b) = text(child(t, "beats")).split('+').map(|x| x.trim().parse::<u8>().ok()).sum::<Option<u8>>() {
                                num_beats = b;
                                beat_type = num::<u8>(child(t, "beat-type")).unwrap_or(4);
                            }
                        }
                        for clef in children(el, "clef") {
                            if text(child(clef, "sign")).eq_ignore_ascii_case("TAB") {
                                tab_staff = Some(clef.attribute("number").unwrap_or("1").to_string());
                            }
                            if text(child(clef, "sign")).eq_ignore_ascii_case("percussion") {
                                track.percussion = true;
                            }
                        }
                        for sd in children(el, "staff-details") {
                            let mut lines: Vec<(u8, u8)> = children(sd, "staff-tuning")
                                .filter_map(|st| {
                                    let line: u8 = st.attribute("line")?.parse().ok()?;
                                    Some((line, pitch_of(&text(child(st, "tuning-step")), num(child(st, "tuning-alter")).unwrap_or(0.0), num(child(st, "tuning-octave")).unwrap_or(3))?))
                                })
                                .collect();
                            if !lines.is_empty() {
                                lines.sort();
                                tuning_low_first = lines.into_iter().map(|l| l.1).collect();
                                if tab_staff.is_none() {
                                    tab_staff = sd.attribute("number").map(str::to_string);
                                }
                            }
                            if let Some(c) = num::<u8>(child(sd, "capo")) {
                                track.capo = c;
                            }
                        }
                        if let Some(t) = child(el, "transpose") {
                            transpose = num::<i32>(child(t, "chromatic")).unwrap_or(0) + 12 * num::<i32>(child(t, "octave-change")).unwrap_or(0);
                        }
                    }
                    "backup" => {
                        let d = ticks(num(child(el, "duration")).unwrap_or(0), divisions);
                        pos = pos.saturating_sub(d);
                    }
                    "forward" => {
                        pos += ticks(num(child(el, "duration")).unwrap_or(0), divisions);
                        max_pos = max_pos.max(pos);
                    }
                    "direction" => {
                        for dt in children(el, "direction-type") {
                            for c in dt.children().filter(|c| c.is_element()) {
                                match c.tag_name().name() {
                                    "dynamics" => {
                                        if let Some(d) = c.children().find(|x| x.is_element()).and_then(|x| Dynamic::parse(x.tag_name().name())) {
                                            pending_dynamic = Some(d);
                                        }
                                    }
                                    "rehearsal" if mb_template => {
                                        let t = text(Some(c));
                                        if !t.is_empty() {
                                            score.master_bars[m].section = Some(t);
                                        }
                                    }
                                    "words" => {
                                        let t = text(Some(c));
                                        if !t.is_empty() {
                                            pending_text = Some(t);
                                        }
                                    }
                                    "segno" if mb_template => add_target(&mut score.master_bars[m], Target::Segno),
                                    "coda" if mb_template => add_target(&mut score.master_bars[m], Target::Coda),
                                    "metronome" => {
                                        if let Some(bpm) = num::<f32>(child(c, "per-minute")) {
                                            let unit = text(child(c, "beat-unit"));
                                            let dotted = child(c, "beat-unit-dot").is_some();
                                            pending_tempo = Some(quarter_bpm(bpm, &unit, dotted));
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        if let Some(sound) = child(el, "sound") {
                            if let Some(t) = sound.attribute("tempo").and_then(|t| t.parse::<f32>().ok()) {
                                pending_tempo = Some(t);
                            }
                            if mb_template {
                                sound_directions(sound, &mut score.master_bars[m]);
                            }
                        }
                    }
                    "sound" => {
                        if let Some(t) = el.attribute("tempo").and_then(|t| t.parse::<f32>().ok()) {
                            pending_tempo = Some(t);
                        }
                        if mb_template {
                            sound_directions(el, &mut score.master_bars[m]);
                        }
                    }
                    "barline" if mb_template => {
                        let mb = &mut score.master_bars[m];
                        if let Some(rep) = child(el, "repeat") {
                            match rep.attribute("direction") {
                                Some("forward") => mb.repeat_start = true,
                                Some("backward") => mb.repeat_count = rep.attribute("times").and_then(|t| t.parse().ok()).unwrap_or(2),
                                _ => {}
                            }
                        }
                        if let Some(end) = child(el, "ending") {
                            for n in end.attribute("number").unwrap_or("").split([',', ' ']).filter_map(|x| x.trim().parse::<u8>().ok()) {
                                if (1..=8).contains(&n) {
                                    mb.alternate_endings |= 1 << (n - 1);
                                }
                            }
                        }
                        if has(el, &["segno"]) {
                            add_target(mb, Target::Segno);
                        }
                        if has(el, &["coda"]) {
                            add_target(mb, Target::Coda);
                        }
                    }
                    "note" => {
                        let staff = text(child(el, "staff"));
                        let staff = if staff.is_empty() { "1".to_string() } else { staff };
                        // A guitar part with notation + tab: read only the tab staff.
                        if let Some(tab) = &tab_staff {
                            if staffs_in(*part) > 1 && &staff != tab {
                                if child(el, "chord").is_none() && child(el, "grace").is_none() {
                                    pos += ticks(num(child(el, "duration")).unwrap_or(0), divisions);
                                    max_pos = max_pos.max(pos);
                                }
                                continue;
                            }
                        }
                        let voice_key = format!("{staff}/{}", text(child(el, "voice")));
                        let chord = child(el, "chord").is_some();
                        let grace = child(el, "grace").is_some();
                        let dur = ticks(num(child(el, "duration")).unwrap_or(0), divisions);
                        let start = if chord { last_start } else { pos };
                        let list = events.entry(voice_key).or_default();
                        let duration = rhythm_of(el);
                        let new_event = !chord || list.last().is_none_or(|e| e.start != start || e.grace != grace);
                        if new_event {
                            let ticks_here = if grace { 0 } else { duration.map(|d| d.ticks()).filter(|_| dur == 0).unwrap_or(dur) };
                            list.push(Event {
                                start,
                                ticks: ticks_here,
                                duration,
                                grace,
                                text: pending_text.take(),
                                dynamic: pending_dynamic.take(),
                                tempo: pending_tempo.take(),
                                ..Default::default()
                            });
                        }
                        let ev = list.last_mut().unwrap();
                        let notations: Vec<Node> = children(el, "notations").collect();
                        let find = |path: &[&str]| notations.iter().any(|n| has(*n, path));
                        if find(&["fermata"]) {
                            ev.fermata = true;
                        }
                        if find(&["ornaments", "tremolo"]) {
                            ev.tremolo = true;
                        }
                        if child(el, "rest").is_none() {
                            let mut note = Note::default();
                            let tech = notations.iter().find_map(|n| child(*n, "technical"));
                            note.tie = children(el, "tie").any(|t| t.attribute("type") == Some("stop"))
                                || notations.iter().any(|n| children(*n, "tied").any(|t| t.attribute("type") == Some("stop")));
                            note.dead = child(el, "notehead").is_some_and(|h| text(Some(h)) == "x") && !track.percussion;
                            note.ghost = child(el, "notehead").is_some_and(|h| h.attribute("parentheses") == Some("yes"));
                            note.staccato = find(&["articulations", "staccato"]);
                            note.accent = find(&["articulations", "accent"]) || find(&["articulations", "strong-accent"]);
                            note.vibrato = find(&["ornaments", "wavy-line"]) || find(&["ornaments", "vibrato"]);
                            note.palm_mute = has(el, &["play", "mute"]) && text(child(el, "play").and_then(|p| child(p, "mute"))).contains("palm");
                            if let Some(t) = tech {
                                note.hammer = children(t, "hammer-on").chain(children(t, "pull-off")).any(|h| h.attribute("type") == Some("start"));
                                if let Some(b) = child(t, "bend") {
                                    note.bend = num::<f32>(child(b, "bend-alter")).unwrap_or(0.0);
                                }
                                if let Some(h) = child(t, "harmonic") {
                                    note.harmonic = if child(h, "artificial").is_some() { Harmonic::Artificial } else { Harmonic::Natural };
                                }
                                if child(t, "dead-note").is_some() || child(t, "muted").is_some() {
                                    note.dead = true;
                                }
                            }
                            if notations.iter().any(|n| children(*n, "slide").chain(children(*n, "glissando")).any(|s| s.attribute("type") == Some("start"))) {
                                note.slide = Slide::Shift;
                            }
                            if track.percussion {
                                let key = child(el, "instrument").and_then(|i| i.attribute("id")).and_then(|id| info.drum_keys.get(id).copied());
                                let key = key.or_else(|| child(el, "unpitched").map(|u| drum_from_display(&text(child(u, "display-step")), num(child(u, "display-octave")).unwrap_or(4))));
                                note.fret = key.unwrap_or(38);
                                ev.notes.push(note);
                            } else {
                                let string = tech.and_then(|t| num::<u8>(child(t, "string")));
                                let fret = tech.and_then(|t| num::<u8>(child(t, "fret")));
                                match (string, fret) {
                                    (Some(s), Some(f)) => {
                                        has_tab_positions = true;
                                        note.string = s;
                                        note.fret = f;
                                        ev.notes.push(note);
                                    }
                                    _ => {
                                        if let Some(p) = child(el, "pitch") {
                                            let written = pitch_of(&text(child(p, "step")), num(child(p, "alter")).unwrap_or(0.0), num(child(p, "octave")).unwrap_or(4));
                                            if let Some(w) = written {
                                                let sounding = (w as i32 + transpose).clamp(0, 127) as u8;
                                                ev.pitches.push((sounding, note));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if !chord && !grace {
                            last_start = pos;
                            pos += dur;
                            max_pos = max_pos.max(pos);
                        } else if !chord {
                            last_start = pos;
                        }
                    }
                    _ => {}
                }
            }

            if mb_template {
                let mb = &mut score.master_bars[m];
                mb.numerator = num_beats;
                mb.denominator = beat_type;
                if m == 0 && measure.attribute("implicit") == Some("yes") && max_pos > 0 && max_pos < mb.nominal_ticks() {
                    mb.pickup = true;
                }
            }
            // A tempo marking on the first beat becomes the bar's (or the song's) tempo.
            for list in events.values_mut() {
                for ev in list.iter_mut() {
                    if let Some(t) = ev.tempo {
                        if first && ev.start == 0 {
                            if m == 0 && !tempo_set {
                                score.tempo = t;
                                tempo_set = true;
                            } else if m > 0 {
                                score.master_bars[m].tempo = Some(t);
                            }
                            ev.tempo = None;
                        }
                    }
                }
            }
            bars_events.push(events);
        }

        // Tuning: from the tab staff, else a standard one for the instrument.
        if !track.percussion {
            if tuning_low_first.is_empty() {
                tuning_low_first = default_tuning(&track.name, track.program);
            }
            track.tuning = tuning_low_first.iter().rev().copied().collect();
        }
        let _ = has_tab_positions;

        // Events → bars of voices (gaps become rests).
        for (m, events) in bars_events.into_iter().enumerate() {
            let bar_len = score.master_bars.get(m).map(|mb| mb.nominal_ticks()).unwrap_or(TICKS_PER_QUARTER * 4);
            let mut bar = Bar::default();
            for (_, mut list) in events {
                list.sort_by_key(|e| (e.start, !e.grace));
                let mut voice = Voice::default();
                let mut at = 0u32;
                for ev in list {
                    if !ev.grace && ev.start > at {
                        voice.beats.extend(rest_beats(ev.start - at));
                        at = ev.start;
                    }
                    let mut notes = ev.notes;
                    if !ev.pitches.is_empty() && !track.percussion {
                        notes.extend(fret_chord(&ev.pitches, &track.tuning, track.capo, &notes));
                    }
                    let duration = ev
                        .duration
                        .filter(|d| ev.grace || d.ticks() == ev.ticks)
                        .or_else(|| Duration::from_ticks(ev.ticks))
                        .unwrap_or_else(|| ev.duration.unwrap_or_default());
                    let beat = Beat {
                        duration,
                        notes,
                        text: ev.text,
                        grace: ev.grace,
                        tremolo_picking: ev.tremolo,
                        tempo: ev.tempo,
                        fermata: ev.fermata,
                        dynamic: ev.dynamic,
                        hairpin: None,
                    };
                    if !ev.grace {
                        at += beat.duration.ticks();
                    }
                    voice.beats.push(beat);
                }
                if !voice.beats.is_empty() && at < bar_len && !score.master_bars[m].pickup {
                    voice.beats.extend(rest_beats(bar_len - at));
                }
                if !voice.beats.is_empty() {
                    bar.voices.push(voice);
                }
            }
            track.bars.push(bar);
        }
        score.tracks.push(track);
    }

    if score.tracks.iter().all(|t| !t.has_notes()) {
        return Err(FormatError::Invalid("no notes"));
    }
    crate::compact_dynamics(&mut score);
    score.normalize();
    Ok(score)
}

fn ticks(duration: u32, divisions: u32) -> u32 {
    (duration as u64 * TICKS_PER_QUARTER as u64 / divisions.max(1) as u64) as u32
}

fn staffs_in(part: Node) -> usize {
    part.descendants().filter(|n| n.has_tag_name("staves")).filter_map(|n| n.text()?.trim().parse().ok()).max().unwrap_or(1)
}

/// MIDI number of a note name.
fn pitch_of(step: &str, alter: f32, octave: i32) -> Option<u8> {
    let base = match step.trim().to_ascii_uppercase().as_str() {
        "C" => 0,
        "D" => 2,
        "E" => 4,
        "F" => 5,
        "G" => 7,
        "A" => 9,
        "B" => 11,
        _ => return None,
    };
    let midi = (octave + 1) * 12 + base + alter.round() as i32;
    (0..=127).contains(&midi).then_some(midi as u8)
}

/// Tempo in quarter notes per minute from a metronome mark.
fn quarter_bpm(bpm: f32, unit: &str, dotted: bool) -> f32 {
    let quarters = match unit {
        "whole" => 4.0,
        "half" => 2.0,
        "eighth" => 0.5,
        "16th" => 0.25,
        _ => 1.0,
    };
    bpm * quarters * if dotted { 1.5 } else { 1.0 }
}

fn add_target(mb: &mut MasterBar, t: Target) {
    if !mb.targets.contains(&t) {
        mb.targets.push(t);
    }
}

/// D.C., D.S., To Coda and Fine written as playback hints on <sound>.
fn sound_directions(sound: Node, mb: &mut MasterBar) {
    let yes = |name: &str| sound.attribute(name).is_some();
    if yes("segno") {
        add_target(mb, Target::Segno);
    }
    if yes("coda") {
        add_target(mb, Target::Coda);
    }
    if yes("fine") {
        add_target(mb, Target::Fine);
    }
    if yes("dacapo") {
        mb.jump = Some(Jump::Back { from: JumpFrom::Start, until: JumpUntil::End });
    }
    if yes("dalsegno") {
        mb.jump = Some(Jump::Back { from: JumpFrom::Segno, until: JumpUntil::End });
    }
    if yes("tocoda") {
        mb.jump = Some(Jump::ToCoda);
    }
}

/// The written rhythm of a <note>: type, dots, tuplet.
fn rhythm_of(note: Node) -> Option<Duration> {
    let value = match text(child(note, "type")).as_str() {
        "breve" | "whole" => 1,
        "half" => 2,
        "quarter" => 4,
        "eighth" => 8,
        "16th" => 16,
        "32nd" => 32,
        "64th" => 64,
        "128th" => 128,
        _ => return None,
    };
    let dots = children(note, "dot").count().min(3) as u8;
    let tuplet = child(note, "time-modification").and_then(|t| {
        let actual: u8 = num(child(t, "actual-notes"))?;
        let normal: u8 = num(child(t, "normal-notes"))?;
        (actual != normal && actual > 0 && normal > 0).then_some((actual, normal))
    });
    Some(Duration { value, dots, tuplet })
}

/// Rests filling `ticks`, longest first.
fn rest_beats(mut ticks: u32) -> Vec<Beat> {
    let mut out = Vec::new();
    for value in [1u8, 2, 4, 8, 16, 32, 64] {
        for dots in [1u8, 0] {
            let d = Duration::dotted(value, dots);
            while d.ticks() <= ticks && ticks > 0 {
                out.push(Beat { duration: d, ..Default::default() });
                ticks -= d.ticks();
            }
        }
    }
    out
}

/// A standard tuning (low to high) for a part with no tab staff.
fn default_tuning(name: &str, program: u8) -> Vec<u8> {
    let n = name.to_lowercase();
    if (32..=39).contains(&program) || n.contains("bass") || n.contains("basso") {
        vec![28, 33, 38, 43]
    } else if n.contains("ukulele") || n.contains("uke") {
        vec![67, 60, 64, 69]
    } else {
        vec![40, 45, 50, 55, 59, 64]
    }
}

/// Drum key from where an unpitched note sits on the staff (common layout).
fn drum_from_display(step: &str, octave: i32) -> u8 {
    match (step, octave) {
        ("F", 4) | ("E", 4) => 36,
        ("C", 5) => 38,
        ("G", 5) | ("F", 5) => 42,
        ("A", 5) | ("B", 5) => 49,
        ("E", 5) => 48,
        ("D", 5) => 47,
        ("A", 4) => 43,
        ("D", 4) => 44,
        _ => 38,
    }
}

/// Puts the pitches of a chord on strings: low frets, one note per string,
/// avoiding strings already taken by tab notes. Notes that fit nowhere are dropped.
fn fret_chord(pitches: &[(u8, Note)], tuning_high_first: &[u8], capo: u8, taken: &[Note]) -> Vec<Note> {
    let strings = tuning_high_first.len();
    let mut used: Vec<bool> = (1..=strings).map(|s| taken.iter().any(|n| n.string as usize == s)).collect();
    let mut sorted: Vec<&(u8, Note)> = pitches.iter().collect();
    // Highest pitch first takes the highest string it fits on.
    sorted.sort_by_key(|p| std::cmp::Reverse(p.0));
    let mut out = Vec::new();
    for (pitch, note) in sorted {
        let open = |s: usize| tuning_high_first[s] as i32 + capo as i32;
        let best = (0..strings)
            .filter(|&s| !used[s])
            .filter_map(|s| {
                let fret = *pitch as i32 - open(s);
                (0..=24).contains(&fret).then_some((s, fret))
            })
            // Prefer the lowest fret; on a tie, the higher string.
            .min_by_key(|&(s, fret)| (fret, s));
        if let Some((s, fret)) = best {
            used[s] = true;
            let mut n = note.clone();
            n.string = s as u8 + 1;
            n.fret = fret as u8;
            out.push(n);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAB: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">
<score-partwise version="4.0">
  <work><work-title>Test Riff</work-title></work>
  <identification><creator type="composer">Someone</creator></identification>
  <part-list>
    <score-part id="P1"><part-name>Lead Guitar</part-name>
      <midi-instrument id="P1-I1"><midi-channel>1</midi-channel><midi-program>30</midi-program></midi-instrument>
    </score-part>
    <score-part id="P2"><part-name>Drums</part-name>
      <score-instrument id="P2-I36"><instrument-name>Kick</instrument-name></score-instrument>
      <midi-instrument id="P2-I36"><midi-channel>10</midi-channel><midi-unpitched>37</midi-unpitched></midi-instrument>
    </score-part>
  </part-list>
  <part id="P1">
    <measure number="1">
      <attributes>
        <divisions>2</divisions>
        <time><beats>4</beats><beat-type>4</beat-type></time>
        <staves>2</staves>
        <clef number="1"><sign>G</sign><line>2</line><clef-octave-change>-1</clef-octave-change></clef>
        <clef number="2"><sign>TAB</sign><line>5</line></clef>
        <staff-details number="2"><staff-lines>6</staff-lines>
          <staff-tuning line="1"><tuning-step>D</tuning-step><tuning-octave>2</tuning-octave></staff-tuning>
          <staff-tuning line="2"><tuning-step>A</tuning-step><tuning-octave>2</tuning-octave></staff-tuning>
          <staff-tuning line="3"><tuning-step>D</tuning-step><tuning-octave>3</tuning-octave></staff-tuning>
          <staff-tuning line="4"><tuning-step>G</tuning-step><tuning-octave>3</tuning-octave></staff-tuning>
          <staff-tuning line="5"><tuning-step>B</tuning-step><tuning-octave>3</tuning-octave></staff-tuning>
          <staff-tuning line="6"><tuning-step>E</tuning-step><tuning-octave>4</tuning-octave></staff-tuning>
        </staff-details>
        <transpose><diatonic>0</diatonic><chromatic>0</chromatic><octave-change>-1</octave-change></transpose>
      </attributes>
      <direction placement="above"><direction-type><rehearsal>Intro</rehearsal></direction-type></direction>
      <direction placement="above"><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>96</per-minute></metronome></direction-type><sound tempo="96"/></direction>
      <barline location="left"><repeat direction="forward"/></barline>
      <note><pitch><step>D</step><octave>3</octave></pitch><duration>2</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>
      <note><pitch><step>D</step><octave>3</octave></pitch><duration>2</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>
      <note><rest/><duration>4</duration><voice>1</voice><type>half</type><staff>1</staff></note>
      <backup><duration>8</duration></backup>
      <note><pitch><step>D</step><octave>3</octave></pitch><duration>2</duration><voice>5</voice><type>quarter</type><staff>2</staff>
        <notations><technical><string>6</string><fret>0</fret><hammer-on type="start">H</hammer-on></technical></notations></note>
      <note><chord/><pitch><step>A</step><octave>3</octave></pitch><duration>2</duration><voice>5</voice><type>quarter</type><staff>2</staff>
        <notations><technical><string>5</string><fret>0</fret></technical></notations></note>
      <note><pitch><step>E</step><octave>3</octave></pitch><duration>1</duration><voice>5</voice><type>eighth</type><staff>2</staff>
        <notations><technical><string>6</string><fret>2</fret></technical><articulations><staccato/></articulations></notations></note>
      <note><pitch><step>E</step><octave>3</octave></pitch><duration>1</duration><voice>5</voice><type>eighth</type><staff>2</staff>
        <notations><technical><string>6</string><fret>2</fret><bend><bend-alter>2</bend-alter></bend></technical></notations></note>
      <note><rest/><duration>4</duration><voice>5</voice><type>half</type><staff>2</staff></note>
      <barline location="right"><repeat direction="backward" times="3"/></barline>
    </measure>
    <measure number="2">
      <note><pitch><step>E</step><octave>3</octave></pitch><duration>8</duration><voice>5</voice><type>whole</type><staff>2</staff>
        <notations><technical><string>6</string><fret>2</fret></technical><fermata/></notations></note>
    </measure>
  </part>
  <part id="P2">
    <measure number="1">
      <attributes><divisions>1</divisions><clef><sign>percussion</sign></clef></attributes>
      <note><unpitched><display-step>F</display-step><display-octave>4</display-octave></unpitched><duration>1</duration><instrument id="P2-I36"/><voice>1</voice><type>quarter</type></note>
      <note><rest/><duration>3</duration><voice>1</voice><type>half</type><dot/></note>
    </measure>
    <measure number="2">
      <note><rest measure="yes"/><duration>4</duration><voice>1</voice></note>
    </measure>
  </part>
</score-partwise>"#;

    #[test]
    fn reads_a_tab_part_and_drums() {
        let s = read(TAB).unwrap();
        assert_eq!(s.title, "Test Riff");
        assert_eq!(s.artist, "Someone");
        assert_eq!(s.tempo, 96.0);
        assert_eq!(s.master_bars.len(), 2);
        let mb = &s.master_bars[0];
        assert_eq!(mb.section.as_deref(), Some("Intro"));
        assert!(mb.repeat_start);
        assert_eq!(mb.repeat_count, 3);

        let gtr = &s.tracks[0];
        assert_eq!(gtr.name, "Lead Guitar");
        assert_eq!(gtr.program, 29);
        assert_eq!(gtr.tuning, vec![64, 59, 55, 50, 45, 38], "drop D, high first");
        // Read from the tab staff only: chord, two eighths, rest.
        let beats = &gtr.bars[0].voices;
        assert_eq!(beats.len(), 1, "notation staff skipped");
        let b = &beats[0].beats;
        assert_eq!(b[0].notes.len(), 2);
        assert!(b[0].notes.iter().any(|n| n.string == 6 && n.fret == 0 && n.hammer));
        assert_eq!(b[1].duration, Duration::new(8));
        assert!(b[1].notes[0].staccato);
        assert_eq!(b[2].notes[0].bend, 2.0);
        assert!(b[3].is_rest());
        assert!(gtr.bars[1].voices[0].beats[0].fermata);

        let drums = &s.tracks[1];
        assert!(drums.percussion);
        assert_eq!(drums.bars[0].voices[0].beats[0].notes[0].fret, 36);
    }

    #[test]
    fn frets_standard_notation() {
        let xml = r#"<score-partwise version="3.1">
  <part-list><score-part id="P1"><part-name>Guitar</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
    <attributes><divisions>1</divisions><time><beats>3</beats><beat-type>4</beat-type></time>
      <clef><sign>G</sign><line>2</line><clef-octave-change>-1</clef-octave-change></clef>
      <transpose><chromatic>0</chromatic><octave-change>-1</octave-change></transpose></attributes>
    <note><pitch><step>E</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type></note>
    <note><chord/><pitch><step>B</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type></note>
    <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type></note>
    <note><pitch><step>G</step><alter>1</alter><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><tie type="start"/></note>
    <note><pitch><step>G</step><alter>1</alter><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><tie type="stop"/></note>
  </measure></part>
</score-partwise>"#;
        let s = read(xml).unwrap();
        let t = &s.tracks[0];
        assert_eq!(t.tuning, vec![64, 59, 55, 50, 45, 40]);
        let b = &t.bars[0].voices[0].beats;
        // Written E3 B3 E4 sound an octave lower: open low E, A string 2, D string 2.
        let mut chord: Vec<(u8, u8)> = b[0].notes.iter().map(|n| (n.string, n.fret)).collect();
        chord.sort();
        assert_eq!(chord, vec![(4, 2), (5, 2), (6, 0)]);
        for n in &b[0].notes {
            assert_eq!(t.pitch(n), [40, 47, 52][[6, 5, 4].iter().position(|&s| s == n.string).unwrap()]);
        }
        assert_eq!(s.master_bars[0].numerator, 3);
        assert!(b[2].notes[0].tie);
    }

    #[test]
    fn mxl_archive() {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        use std::io::Write;
        zip.start_file("META-INF/container.xml", opts).unwrap();
        zip.write_all(br#"<container><rootfiles><rootfile full-path="score.musicxml"/></rootfiles></container>"#).unwrap();
        zip.start_file("score.musicxml", opts).unwrap();
        zip.write_all(TAB.as_bytes()).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        let s = crate::read_bytes(&bytes).unwrap();
        assert_eq!(s.title, "Test Riff");
    }

    #[test]
    fn plain_xml_is_detected() {
        let s = crate::read_bytes(TAB.as_bytes()).unwrap();
        assert_eq!(s.tracks.len(), 2);
    }
}
