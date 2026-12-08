//! Reader for GPIF, the XML song format inside Guitar Pro 6 (`.gpx`) and
//! Guitar Pro 7/8 (`.gp`, a zip archive) files.
//!
//! GPIF is normalised: master bars list bar ids per track, bars list voice ids,
//! voices list beat ids, beats list note ids and point to a shared rhythm.

use crate::FormatError;
use riffo_core::score::*;
use roxmltree::{Document, Node};
use std::collections::HashMap;

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.children().filter(move |c| c.has_tag_name(name))
}

fn text<'a>(node: Option<Node<'a, '_>>) -> String {
    node.map(|n| n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>().trim().to_string())
        .unwrap_or_default()
}

fn path<'a, 'i>(node: Node<'a, 'i>, names: &[&str]) -> Option<Node<'a, 'i>> {
    let mut n = node;
    for name in names {
        n = child(n, name)?;
    }
    Some(n)
}

fn ids(s: &str) -> Vec<i64> {
    s.split_whitespace().filter_map(|p| p.parse().ok()).collect()
}

fn property<'a, 'i>(props: Option<Node<'a, 'i>>, name: &str) -> Option<Node<'a, 'i>> {
    props?.children().find(|p| p.has_tag_name("Property") && p.attribute("name") == Some(name))
}

fn id_of(node: Node) -> Option<i64> {
    node.attribute("id")?.parse().ok()
}

fn index_by_id<'a, 'i>(root: Node<'a, 'i>, list: &str, item: &'a str) -> HashMap<i64, Node<'a, 'i>> {
    child(root, list)
        .map(|l| children(l, item).filter_map(|n| id_of(n).map(|id| (id, n))).collect())
        .unwrap_or_default()
}

struct TrackInfo {
    tuning: Vec<u8>, // low to high, as stored
    percussion: bool,
    articulation_keys: Vec<u8>,
}

pub fn read(xml: &str) -> Result<Score, FormatError> {
    let doc = Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    )
    .map_err(|_| FormatError::Invalid("gpif xml"))?;
    let root = doc.root_element();

    let mut score = Score::default();
    if let Some(s) = child(root, "Score") {
        score.title = text(child(s, "Title"));
        score.artist = text(child(s, "Artist"));
    }

    // Tracks, in the order the master bars refer to them.
    let track_nodes = index_by_id(root, "Tracks", "Track");
    let master_track = child(root, "MasterTrack");
    let mut order: Vec<i64> = master_track.map(|m| ids(&text(child(m, "Tracks")))).unwrap_or_default();
    if order.is_empty() {
        let mut keys: Vec<i64> = track_nodes.keys().copied().collect();
        keys.sort();
        order = keys;
    }

    let mut infos = Vec::new();
    for id in &order {
        let Some(node) = track_nodes.get(id) else { continue };
        let (track, info) = read_track(*node);
        score.tracks.push(track);
        infos.push(info);
    }

    // Tempo changes and pick-up bar
    let mut tempo_by_bar: HashMap<usize, f32> = HashMap::new();
    // Tempo automations in bar order: (bar, value, glides to the next one).
    let mut tempo_points: Vec<(usize, f32, bool)> = Vec::new();
    let mut anacrusis = false;
    if let Some(mt) = master_track {
        anacrusis = child(mt, "Anacrusis").is_some();
        if let Some(autos) = child(mt, "Automations") {
            for a in children(autos, "Automation") {
                if text(child(a, "Type")) != "Tempo" {
                    continue;
                }
                let bar: usize = text(child(a, "Bar")).parse().unwrap_or(0);
                let parts: Vec<f32> = text(child(a, "Value")).split_whitespace().filter_map(|p| p.parse().ok()).collect();
                let Some(&value) = parts.first() else { continue };
                let factor = match parts.get(1).map(|r| *r as i32) {
                    Some(1) => 0.5,
                    Some(3) => 1.5,
                    Some(4) => 2.0,
                    Some(5) => 3.0,
                    _ => 1.0,
                };
                tempo_by_bar.entry(bar).or_insert(value * factor);
                tempo_points.push((bar, value * factor, text(child(a, "Linear")).eq_ignore_ascii_case("true")));
            }
        }
    }
    score.tempo = tempo_by_bar.get(&0).copied().unwrap_or(120.0);
    // A "linear" automation glides bar by bar until the next one.
    tempo_points.sort_by_key(|p| p.0);
    let mut glide_by_bar: HashMap<usize, f32> = HashMap::new();
    for w in tempo_points.windows(2) {
        let ((b0, v0, linear), (b1, v1, _)) = (w[0], w[1]);
        if linear && b1 > b0 {
            let span = (b1 - b0) as f32;
            for k in b0..b1 {
                glide_by_bar.insert(k, v0 + (v1 - v0) * (k - b0 + 1) as f32 / span);
            }
        }
    }

    let bars = index_by_id(root, "Bars", "Bar");
    let voices = index_by_id(root, "Voices", "Voice");
    let beats = index_by_id(root, "Beats", "Beat");
    let notes = index_by_id(root, "Notes", "Note");
    let rhythms: HashMap<i64, Duration> = index_by_id(root, "Rhythms", "Rhythm")
        .into_iter()
        .map(|(id, n)| (id, read_rhythm(n)))
        .collect();

    let master_bars: Vec<Node> = child(root, "MasterBars").map(|m| children(m, "MasterBar").collect()).unwrap_or_default();
    for (index, mb_node) in master_bars.iter().enumerate() {
        let mut mb = MasterBar::default();
        let time = text(child(*mb_node, "Time"));
        if let Some((n, d)) = time.split_once('/') {
            mb.numerator = n.trim().parse().unwrap_or(4);
            mb.denominator = d.trim().parse().unwrap_or(4);
        }
        if let Some(section) = child(*mb_node, "Section") {
            let name = text(child(section, "Text"));
            let letter = text(child(section, "Letter"));
            let name = if name.is_empty() { letter } else { name };
            if !name.is_empty() {
                mb.section = Some(name);
            }
        }
        if let Some(rep) = child(*mb_node, "Repeat") {
            mb.repeat_start = rep.attribute("start").is_some_and(|v| v.eq_ignore_ascii_case("true"));
            if rep.attribute("end").is_some_and(|v| v.eq_ignore_ascii_case("true")) {
                mb.repeat_count = rep.attribute("count").and_then(|c| c.parse().ok()).unwrap_or(2);
            }
        }
        if let Some(alt) = child(*mb_node, "AlternateEndings") {
            for n in ids(&text(Some(alt))) {
                if (1..=8).contains(&n) {
                    mb.alternate_endings |= 1 << (n - 1);
                }
            }
        }
        mb.triplet_feel = match text(child(*mb_node, "TripletFeel")).as_str() {
            "Triplet8th" => TripletFeel::Eighth,
            "Triplet16th" => TripletFeel::Sixteenth,
            _ => TripletFeel::None,
        };
        mb.tempo = tempo_by_bar.get(&index).copied().filter(|_| index > 0);
        mb.glide_to = glide_by_bar.get(&index).copied();
        if let Some(dirs) = child(*mb_node, "Directions") {
            for d in dirs.children().filter(|c| c.is_element()) {
                crate::add_direction(&mut mb, text(Some(d)).trim());
            }
        }
        // Fermatas: offsets in whole notes from the bar start ("1/4" = after one quarter).
        let fermatas: Vec<u32> = child(*mb_node, "Fermatas")
            .map(|f| {
                children(f, "Fermata")
                    .filter_map(|x| {
                        let off = text(child(x, "Offset"));
                        let (a, b) = off.split_once('/')?;
                        let (a, b): (u32, u32) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
                        (b > 0).then(|| a * TICKS_PER_QUARTER * 4 / b)
                    })
                    .collect()
            })
            .unwrap_or_default();
        mb.pickup = anacrusis && index == 0;
        score.master_bars.push(mb);

        let bar_ids = ids(&text(child(*mb_node, "Bars")));
        for (t, track) in score.tracks.iter_mut().enumerate() {
            let info = &infos[t];
            let bar_node = bar_ids.get(t).and_then(|id| bars.get(id));
            let mut bar = Bar::default();
            if let Some(bar_node) = bar_node {
                for vid in ids(&text(child(*bar_node, "Voices"))) {
                    if vid < 0 {
                        continue;
                    }
                    let Some(v) = voices.get(&vid) else { continue };
                    let mut voice = Voice::default();
                    let mut at = 0u32;
                    for bid in ids(&text(child(*v, "Beats"))) {
                        let Some(b) = beats.get(&bid) else { continue };
                        let mut beat = read_beat(*b, &rhythms, &notes, info);
                        beat.fermata = fermatas.contains(&at) && beat.ticks() > 0;
                        at += beat.ticks();
                        voice.beats.push(beat);
                    }
                    bar.voices.push(voice);
                }
            }
            track.bars.push(bar);
        }
    }

    for (track, info) in score.tracks.iter_mut().zip(&infos) {
        track.tuning = if info.percussion { Vec::new() } else { info.tuning.iter().rev().copied().collect() };
        track.percussion = info.percussion;
    }
    crate::compact_dynamics(&mut score);
    score.normalize();
    Ok(score)
}

fn read_track(node: Node) -> (Track, TrackInfo) {
    let mut track = Track { name: text(child(node, "Name")), ..Default::default() };

    // Tuning and capo: GP7+ keep them per staff, GP6 per track.
    let staff_props = path(node, &["Staves", "Staff", "Properties"]);
    let track_props = child(node, "Properties");
    let tuning_prop = property(staff_props, "Tuning").or_else(|| property(track_props, "Tuning"));
    let tuning: Vec<u8> = tuning_prop
        .map(|p| ids(&text(child(p, "Pitches"))).into_iter().map(|v| v.clamp(0, 127) as u8).collect())
        .unwrap_or_default();
    let capo_prop = property(staff_props, "CapoFret").or_else(|| property(track_props, "CapoFret"));
    track.capo = capo_prop.and_then(|p| text(child(p, "Fret")).parse::<u8>().ok()).unwrap_or(0);

    // Sound: GP7+ <Sounds><Sound><MIDI><Program>, GP6 <GeneralMidi><Program>.
    let program = path(node, &["Sounds", "Sound", "MIDI", "Program"])
        .or_else(|| path(node, &["GeneralMidi", "Program"]))
        .map(|n| text(Some(n)))
        .and_then(|t| t.parse::<i64>().ok())
        .unwrap_or(25);
    track.program = program.clamp(0, 127) as u8;

    let channel = path(node, &["MidiConnection", "PrimaryChannel"])
        .or_else(|| path(node, &["GeneralMidi", "PrimaryChannel"]))
        .and_then(|n| text(Some(n)).parse::<i64>().ok());
    let instrument_type = path(node, &["InstrumentSet", "Type"]).map(|n| text(Some(n)).to_ascii_lowercase()).unwrap_or_default();
    let gp6_instrument = child(node, "Instrument").and_then(|i| i.attribute("ref")).unwrap_or("").to_ascii_lowercase();
    let percussion = instrument_type.contains("drum")
        || instrument_type.contains("percussion")
        || gp6_instrument.contains("drum")
        || channel == Some(9)
        || (tuning.is_empty() && path(node, &["GeneralMidi"]).and_then(|g| g.attribute("table")) == Some("Percussion"));

    let articulation_keys = node
        .descendants()
        .filter(|d| d.has_tag_name("Articulation"))
        .map(|a| text(child(a, "OutputMidiNumber")).parse::<i64>().unwrap_or(38).clamp(0, 127) as u8)
        .collect();

    (track, TrackInfo { tuning, percussion, articulation_keys })
}

fn read_rhythm(node: Node) -> Duration {
    let value = match text(child(node, "NoteValue")).as_str() {
        "Whole" | "DoubleWhole" => 1,
        "Half" => 2,
        "Quarter" => 4,
        "Eighth" => 8,
        "16th" => 16,
        "32nd" => 32,
        "64th" => 64,
        "128th" => 128,
        _ => 4,
    };
    let dots = child(node, "AugmentationDot").and_then(|d| d.attribute("count")).and_then(|c| c.parse().ok()).unwrap_or(0);
    let tuplet = child(node, "PrimaryTuplet").and_then(|t| {
        let n: u8 = t.attribute("num")?.parse().ok()?;
        let m: u8 = t.attribute("den")?.parse().ok()?;
        (n > 0 && m > 0 && n != m).then_some((n, m))
    });
    Duration { value, dots, tuplet }
}

fn read_beat(node: Node, rhythms: &HashMap<i64, Duration>, notes: &HashMap<i64, Node>, info: &TrackInfo) -> Beat {
    let mut beat = Beat::default();
    if let Some(r) = child(node, "Rhythm").and_then(|r| r.attribute("ref")).and_then(|r| r.parse::<i64>().ok()) {
        beat.duration = rhythms.get(&r).copied().unwrap_or_default();
    }
    beat.grace = child(node, "GraceNotes").is_some();
    beat.tremolo_picking = child(node, "Tremolo").is_some();
    beat.dynamic = Dynamic::parse(&text(child(node, "Dynamic")).to_lowercase());
    beat.hairpin = match text(child(node, "Hairpin")).as_str() {
        "Crescendo" => Some(Hairpin::Crescendo),
        "Decrescendo" => Some(Hairpin::Decrescendo),
        _ => None,
    };
    let free = text(child(node, "FreeText"));
    if !free.is_empty() {
        beat.text = Some(free);
    }
    let string_count = info.tuning.len() as i64;
    for nid in ids(&text(child(node, "Notes"))) {
        let Some(n) = notes.get(&nid) else { continue };
        if let Some(note) = read_note(*n, string_count, info) {
            beat.notes.push(note);
        }
    }
    beat
}

fn enabled(props: Option<Node>, name: &str) -> bool {
    property(props, name).is_some_and(|p| child(p, "Enable").is_some())
}

fn float_prop(props: Option<Node>, name: &str) -> Option<f32> {
    property(props, name).and_then(|p| text(child(p, "Float")).parse().ok())
}

fn read_note(node: Node, string_count: i64, info: &TrackInfo) -> Option<Note> {
    let props = child(node, "Properties");
    let mut note = Note::default();

    if info.percussion {
        let midi = property(props, "Midi").and_then(|p| text(child(p, "Number")).parse::<i64>().ok());
        let artic = text(child(node, "InstrumentArticulation"))
            .parse::<usize>()
            .ok()
            .and_then(|i| info.articulation_keys.get(i).copied());
        note.fret = midi.map(|m| m.clamp(0, 127) as u8).or(artic).unwrap_or(38);
        note.string = 0;
    } else {
        let string: i64 = property(props, "String").map(|p| text(child(p, "String"))).and_then(|s| s.parse().ok())?;
        if string < 0 || string >= string_count {
            return None;
        }
        note.string = (string_count - string) as u8; // GPIF counts from the lowest string
        note.fret = property(props, "Fret").and_then(|p| text(child(p, "Fret")).parse::<i64>().ok()).unwrap_or(0).clamp(0, 99) as u8;
    }

    note.dead = enabled(props, "Muted");
    note.palm_mute = enabled(props, "PalmMuted");
    note.hammer = enabled(props, "HopoOrigin");
    if let Some(flags) = property(props, "Slide").and_then(|p| text(child(p, "Flags")).parse::<u32>().ok()) {
        note.slide = if flags & 1 != 0 {
            Slide::Shift
        } else if flags & 2 != 0 {
            Slide::Legato
        } else if flags & 4 != 0 {
            Slide::OutDown
        } else if flags & 8 != 0 {
            Slide::OutUp
        } else if flags & 16 != 0 {
            Slide::InBelow
        } else if flags & 32 != 0 {
            Slide::InAbove
        } else {
            Slide::None
        };
    }
    if property(props, "Bended").is_some() {
        let values = ["BendOriginValue", "BendMiddleValue", "BendDestinationValue"];
        let max = values.iter().filter_map(|v| float_prop(props, v)).fold(0.0f32, |a, b| if b.abs() > a.abs() { b } else { a });
        note.bend = max / 50.0; // 100 = a full step
    }
    if let Some(h) = property(props, "HarmonicType").map(|p| text(child(p, "HType")).to_ascii_lowercase()) {
        note.harmonic = match h.as_str() {
            "natural" => Harmonic::Natural,
            "artificial" => Harmonic::Artificial,
            "pinch" => Harmonic::Pinch,
            "tap" => Harmonic::Tapped,
            "semi" => Harmonic::Semi,
            _ => Harmonic::None,
        };
    }
    if let Some(tie) = child(node, "Tie") {
        note.tie = tie.attribute("destination").is_some_and(|v| v.eq_ignore_ascii_case("true"));
    }
    note.let_ring = child(node, "LetRing").is_some();
    note.vibrato = child(node, "Vibrato").is_some();
    note.ghost = text(child(node, "AntiAccent")).eq_ignore_ascii_case("normal");
    if let Some(acc) = child(node, "Accent").and_then(|a| text(Some(a)).parse::<u32>().ok()) {
        note.staccato = acc & 1 != 0;
        note.accent = acc & (4 | 8 | 16) != 0;
    }
    Some(note)
}
