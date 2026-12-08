//! Writes a song as a Guitar Pro 7/8 file (`.gp`): a zip holding
//! `Content/score.gpif` plus the small binary files Guitar Pro expects.
//!
//! GPIF is normalised (see `gpif.rs`): master bars point at one bar per track,
//! bars at voices, voices at beats, beats at notes and a shared rhythm.

use riffo_core::instrument::{classify, Instrument, TrackInput};
use riffo_core::score::*;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;

/// The whole `.gp` file.
pub fn write(score: &Score) -> std::io::Result<Vec<u8>> {
    let gpif = gpif(score);
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut put = |name: &str, bytes: &[u8]| -> std::io::Result<()> {
        zip.start_file(name, opts).map_err(std::io::Error::other)?;
        zip.write_all(bytes)
    };
    put("VERSION", b"7.0")?;
    put("meta.json", b"{\n}\n")?;
    put("Content/BinaryStylesheet", &binary_stylesheet())?;
    put("Content/PartConfiguration", &part_configuration(score.tracks.len()))?;
    put("Content/LayoutConfiguration", &[0, 0, 0, 4, 1, 0, 0xff, 0xff, 0, 0, 0, 0])?;
    put("Content/score.gpif", gpif.as_bytes())?;
    Ok(zip.finish().map_err(std::io::Error::other)?.into_inner())
}

/// An empty style sheet: Guitar Pro fills in its defaults.
fn binary_stylesheet() -> Vec<u8> {
    0u32.to_be_bytes().to_vec()
}

/// Which staves each view shows: one view with every track, then one per track,
/// each with notation and tab (flags 1 | 2).
fn part_configuration(tracks: usize) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(tracks as u32 + 1).to_be_bytes());
    out.push(0); // no multi-rests
    out.extend_from_slice(&(tracks as u32).to_be_bytes());
    out.extend(std::iter::repeat_n(3u8, tracks));
    for _ in 0..tracks {
        out.push(0);
        out.extend_from_slice(&1u32.to_be_bytes());
        out.push(3);
    }
    out.extend_from_slice(&1u32.to_be_bytes());
    out
}

fn cdata(text: &str) -> String {
    format!("<![CDATA[{}]]>", text.replace("]]>", "]] >"))
}

const STEPS: [(&str, &str); 12] = [
    ("C", ""),
    ("C", "#"),
    ("D", ""),
    ("D", "#"),
    ("E", ""),
    ("F", ""),
    ("F", "#"),
    ("G", ""),
    ("G", "#"),
    ("A", ""),
    ("A", "#"),
    ("B", ""),
];

fn pitch_xml(midi: i32) -> String {
    let (step, acc) = STEPS[midi.rem_euclid(12) as usize];
    format!("<Pitch><Step>{step}</Step><Accidental>{acc}</Accidental><Octave>{}</Octave></Pitch>", midi.div_euclid(12) - 1)
}

fn note_value(value: u8) -> &'static str {
    match value {
        1 => "Whole",
        2 => "Half",
        4 => "Quarter",
        8 => "Eighth",
        16 => "16th",
        32 => "32nd",
        64 => "64th",
        _ => "128th",
    }
}

fn dynamic_name(d: Dynamic) -> &'static str {
    match d {
        Dynamic::PPP => "PPP",
        Dynamic::PP => "PP",
        Dynamic::P => "P",
        Dynamic::MP => "MP",
        Dynamic::MF => "MF",
        Dynamic::F => "F",
        Dynamic::FF => "FF",
        Dynamic::FFF => "FFF",
    }
}

fn target_name(t: Target) -> &'static str {
    match t {
        Target::Segno => "Segno",
        Target::SegnoSegno => "SegnoSegno",
        Target::Coda => "Coda",
        Target::DoubleCoda => "DoubleCoda",
        Target::Fine => "Fine",
    }
}

fn jump_name(j: Jump) -> &'static str {
    use JumpFrom as F;
    use JumpUntil as U;
    match j {
        Jump::ToCoda => "DaCoda",
        Jump::ToDoubleCoda => "DaDoubleCoda",
        Jump::Back { from, until } => match (from, until) {
            (F::Start, U::End) => "DaCapo",
            (F::Start, U::Coda) => "DaCapoAlCoda",
            (F::Start, U::DoubleCoda) => "DaCapoAlDoubleCoda",
            (F::Start, U::Fine) => "DaCapoAlFine",
            (F::Segno, U::End) => "DaSegno",
            (F::Segno, U::Coda) => "DaSegnoAlCoda",
            (F::Segno, U::DoubleCoda) => "DaSegnoAlDoubleCoda",
            (F::Segno, U::Fine) => "DaSegnoAlFine",
            (F::SegnoSegno, U::End) => "DaSegnoSegno",
            (F::SegnoSegno, U::Coda) => "DaSegnoSegnoAlCoda",
            (F::SegnoSegno, U::DoubleCoda) => "DaSegnoSegnoAlDoubleCoda",
            (F::SegnoSegno, U::Fine) => "DaSegnoSegnoAlFine",
        },
    }
}

/// How each kind of track is described to Guitar Pro.
struct Sound {
    set_name: &'static str,
    set_type: &'static str,
    sound_name: &'static str,
    path: &'static str,
    clef: &'static str,
    /// Written an octave above how it sounds (guitar, bass).
    octave_up: bool,
}

fn sound_for(track: &Track) -> Sound {
    let inst = classify(&TrackInput { tuning: track.tuning.clone(), program: track.program, is_percussion: track.percussion });
    match inst {
        Instrument::Drums => Sound {
            set_name: "Drums",
            set_type: "drumKit",
            sound_name: "Drums",
            path: "Drums/Drums/Drum Kit",
            clef: "Neutral",
            octave_up: false,
        },
        Instrument::Bass => Sound {
            set_name: "Electric Bass",
            set_type: "electricBass",
            sound_name: "Electric Bass",
            path: "Stringed/Basses/Clean Bass",
            clef: "F4",
            octave_up: true,
        },
        Instrument::Ukulele => Sound {
            set_name: "Ukulele",
            set_type: "ukulele",
            sound_name: "Ukulele",
            path: "Stringed/Acoustic Guitars/Ukulele",
            clef: "G2",
            octave_up: false,
        },
        _ if (24..=25).contains(&track.program) => Sound {
            set_name: if track.program == 24 { "Nylon Guitar" } else { "Steel Guitar" },
            set_type: if track.program == 24 { "nylonGuitar" } else { "steelGuitar" },
            sound_name: if track.program == 24 { "Acoustic Guitar (Nylon)" } else { "Acoustic Guitar (Steel)" },
            path: if track.program == 24 { "Stringed/Acoustic Guitars/Nylon Guitar" } else { "Stringed/Acoustic Guitars/Steel Guitar" },
            clef: "G2",
            octave_up: true,
        },
        _ => Sound {
            set_name: "Electric Guitar",
            set_type: "electricGuitar",
            sound_name: "Electric Guitar",
            path: "Stringed/Electric Guitars/Clean Guitar",
            clef: "G2",
            octave_up: true,
        },
    }
}

/// A rhythm's value, dots and tuplet: rhythms are shared between beats.
type RhythmKey = (u8, u8, Option<(u8, u8)>);

/// A note waiting to be written; ties and hammer-ons are linked to the next
/// note on the same string after the fact.
struct NoteOut {
    track: usize,
    note: Note,
    tie_origin: bool,
    hopo_destination: bool,
}

/// The GPIF document.
pub fn gpif(score: &Score) -> String {
    let mut x = String::with_capacity(64 * 1024);
    let _ = writeln!(x, "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<GPIF>\n<GPVersion>7</GPVersion>\n<GPRevision>12020</GPRevision>");
    let _ = writeln!(x, "<Encoding><EncodingDescription>GP7</EncodingDescription></Encoding>");
    let _ = writeln!(
        x,
        "<Score>\n<Title>{}</Title>\n<SubTitle>{}</SubTitle>\n<Artist>{}</Artist>\n<Album>{}</Album>\n<Words>{}</Words>\n<Music>{}</Music>\n<WordsAndMusic>{}</WordsAndMusic>\n<Copyright>{}</Copyright>\n<Tabber>{}</Tabber>\n<Instructions>{}</Instructions>\n<Notices>{}</Notices>\n<ScoreSystemsDefaultLayout>4</ScoreSystemsDefaultLayout>\n<ScoreSystemsLayout>4</ScoreSystemsLayout>\n<ScoreZoomPolicy>Value</ScoreZoomPolicy>\n<ScoreZoom>1</ScoreZoom>\n<MultiVoice>0</MultiVoice>\n</Score>",
        cdata(&score.title),
        cdata(""),
        cdata(&score.artist),
        cdata(""),
        cdata(""),
        cdata(""),
        cdata(""),
        cdata(""),
        cdata("riff.o"),
        cdata(""),
        cdata(""),
    );

    // ----- body first (ids are needed by the master track's automations) -----
    let n_tracks = score.tracks.len();
    let mut bars_xml = String::new();
    let mut voices_xml = String::new();
    let mut beats_xml = String::new();
    let mut rhythms: Vec<Duration> = Vec::new();
    let mut rhythm_ids: HashMap<RhythmKey, usize> = HashMap::new();
    let mut notes: Vec<NoteOut> = Vec::new();
    let (mut bar_id, mut voice_id, mut beat_id) = (0usize, 0usize, 0usize);
    // Per master bar: the bar id of each track.
    let mut bar_ids: Vec<Vec<usize>> = vec![Vec::new(); score.master_bars.len()];
    // Beat tempo changes: (bar, position in the bar 0..1, bpm).
    let mut beat_tempos: Vec<(usize, f32, f32)> = Vec::new();
    // Fermatas: (bar, offset ticks).
    let mut fermatas: Vec<(usize, u32)> = Vec::new();

    let mut rhythm_ref = |d: Duration, rhythms: &mut Vec<Duration>| -> usize {
        let key = (d.value, d.dots, d.tuplet);
        *rhythm_ids.entry(key).or_insert_with(|| {
            rhythms.push(d);
            rhythms.len() - 1
        })
    };

    for (t, track) in score.tracks.iter().enumerate() {
        let sound = sound_for(track);
        let strings = track.tuning.len();
        // Last note per (voice, string), for ties and hammer-ons.
        let mut last_on_string: HashMap<(usize, u8), usize> = HashMap::new();
        // Loudness so far per voice: GP stores it on every beat.
        let mut loud: [Dynamic; 4] = [Dynamic::F; 4];
        #[allow(clippy::needless_range_loop)] // m also indexes the score's bars
        for m in 0..score.master_bars.len() {
            let empty = Bar::default();
            let bar = track.bars.get(m).unwrap_or(&empty);
            let mut voice_refs: Vec<String> = Vec::new();
            let has_beats = bar.voices.iter().any(|v| !v.beats.is_empty());
            let filler;
            let voices: &[Voice] = if has_beats {
                &bar.voices[..bar.voices.len().min(4)]
            } else {
                // An empty bar still needs a rest the length of the bar.
                filler = vec![Voice { beats: rests_for(score.bar_ticks(m)) }];
                &filler
            };
            for (v, voice) in voices.iter().enumerate() {
                if voice.beats.is_empty() {
                    voice_refs.push("-1".into());
                    continue;
                }
                let mut beat_refs = Vec::with_capacity(voice.beats.len());
                let mut at = 0u32;
                for beat in &voice.beats {
                    let r = rhythm_ref(beat.duration, &mut rhythms);
                    if let Some(d) = beat.dynamic {
                        loud[v] = d;
                    }
                    let mut b = String::new();
                    let _ = write!(b, "<Beat id=\"{beat_id}\">\n<Dynamic>{}</Dynamic>\n<Rhythm ref=\"{r}\" />\n", dynamic_name(loud[v]));
                    if beat.grace {
                        b.push_str("<GraceNotes>BeforeBeat</GraceNotes>\n");
                    }
                    if beat.tremolo_picking {
                        b.push_str("<Tremolo>1/8</Tremolo>\n");
                    }
                    if let Some(h) = beat.hairpin {
                        let _ = writeln!(b, "<Hairpin>{}</Hairpin>", if h == Hairpin::Crescendo { "Crescendo" } else { "Decrescendo" });
                    }
                    if let Some(text) = &beat.text {
                        let _ = writeln!(b, "<FreeText>{}</FreeText>", cdata(text));
                    }
                    if !beat.notes.is_empty() {
                        let mut ids = Vec::new();
                        for note in &beat.notes {
                            let id = notes.len();
                            let key = (v, note.string);
                            let mut out = NoteOut { track: t, note: note.clone(), tie_origin: false, hopo_destination: false };
                            if let Some(&prev) = last_on_string.get(&key) {
                                if note.tie {
                                    notes[prev].tie_origin = true;
                                }
                                if notes[prev].note.hammer {
                                    out.hopo_destination = true;
                                }
                            }
                            if !track.percussion && (note.string == 0 || note.string as usize > strings) {
                                continue;
                            }
                            notes.push(out);
                            last_on_string.insert(key, id);
                            ids.push(id.to_string());
                        }
                        if !ids.is_empty() {
                            let _ = writeln!(b, "<Notes>{}</Notes>", ids.join(" "));
                        }
                    }
                    b.push_str("</Beat>\n");
                    beats_xml.push_str(&b);
                    beat_refs.push(beat_id.to_string());
                    beat_id += 1;
                    if t == 0 && v == 0 {
                        if let Some(bpm) = beat.tempo {
                            let len = score.bar_ticks(m).max(1) as f32;
                            beat_tempos.push((m, at as f32 / len, bpm));
                        }
                        if beat.fermata {
                            fermatas.push((m, at));
                        }
                    }
                    at += beat.ticks();
                }
                let _ = writeln!(voices_xml, "<Voice id=\"{voice_id}\">\n<Beats>{}</Beats>\n</Voice>", beat_refs.join(" "));
                voice_refs.push(voice_id.to_string());
                voice_id += 1;
            }
            while voice_refs.len() < 4 {
                voice_refs.push("-1".into());
            }
            let _ = writeln!(bars_xml, "<Bar id=\"{bar_id}\">\n<Clef>{}</Clef>\n<Voices>{}</Voices>\n</Bar>", sound.clef, voice_refs.join(" "));
            bar_ids[m].push(bar_id);
            bar_id += 1;
        }
    }

    // ----- master track: track order, tempo map -----
    let _ = writeln!(x, "<MasterTrack>\n<Tracks>{}</Tracks>", (0..n_tracks).map(|i| i.to_string()).collect::<Vec<_>>().join(" "));
    if score.master_bars.first().is_some_and(|m| m.pickup) {
        x.push_str("<Anacrusis />\n");
    }
    x.push_str("<Automations>\n");
    let mut tempos: Vec<(usize, f32, f32, bool)> = vec![(0, 0.0, score.tempo, score.master_bars.first().is_some_and(|m| m.glide_to.is_some()))];
    for (i, mb) in score.master_bars.iter().enumerate().skip(1) {
        if let Some(t) = mb.tempo {
            tempos.push((i, 0.0, t, mb.glide_to.is_some()));
        }
    }
    for &(bar, pos, bpm) in &beat_tempos {
        if !(bar == 0 && pos == 0.0) {
            tempos.push((bar, pos, bpm, false));
        }
    }
    tempos.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap_or(std::cmp::Ordering::Equal));
    for (bar, pos, bpm, linear) in tempos {
        let _ = writeln!(
            x,
            "<Automation>\n<Type>Tempo</Type>\n<Linear>{linear}</Linear>\n<Bar>{bar}</Bar>\n<Position>{pos}</Position>\n<Visible>true</Visible>\n<Value>{} 2</Value>\n</Automation>",
            (bpm * 100.0).round() / 100.0
        );
    }
    x.push_str("</Automations>\n</MasterTrack>\n");

    // ----- tracks -----
    x.push_str("<Tracks>\n");
    let drums: Vec<Vec<u8>> = (0..n_tracks).map(|t| drum_keys(&notes, t)).collect();
    for (t, track) in score.tracks.iter().enumerate() {
        track_xml(&mut x, t, track, &drums[t]);
    }
    x.push_str("</Tracks>\n");

    // ----- master bars -----
    x.push_str("<MasterBars>\n");
    for (m, mb) in score.master_bars.iter().enumerate() {
        x.push_str("<MasterBar>\n<Key>\n<AccidentalCount>0</AccidentalCount>\n<Mode>Major</Mode>\n</Key>\n");
        let _ = writeln!(x, "<Time>{}/{}</Time>", mb.numerator.max(1), mb.denominator.max(1));
        if mb.repeat_start || mb.repeat_count > 0 {
            let _ = writeln!(x, "<Repeat start=\"{}\" end=\"{}\" count=\"{}\"/>", mb.repeat_start, mb.repeat_count > 0, mb.repeat_count);
        }
        if mb.alternate_endings != 0 {
            let list: Vec<String> = (0..8).filter(|k| mb.alternate_endings & (1 << k) != 0).map(|k| (k + 1).to_string()).collect();
            let _ = writeln!(x, "<AlternateEndings>{}</AlternateEndings>", list.join(" "));
        }
        if let Some(name) = &mb.section {
            let _ = writeln!(x, "<Section>\n<Letter>{}</Letter>\n<Text>{}</Text>\n</Section>", cdata(""), cdata(name));
        }
        match mb.triplet_feel {
            TripletFeel::Eighth => x.push_str("<TripletFeel>Triplet8th</TripletFeel>\n"),
            TripletFeel::Sixteenth => x.push_str("<TripletFeel>Triplet16th</TripletFeel>\n"),
            TripletFeel::None => {}
        }
        if !mb.targets.is_empty() || mb.jump.is_some() {
            x.push_str("<Directions>\n");
            for t in &mb.targets {
                let _ = writeln!(x, "<Target>{}</Target>", target_name(*t));
            }
            if let Some(j) = mb.jump {
                let _ = writeln!(x, "<Jump>{}</Jump>", jump_name(j));
            }
            x.push_str("</Directions>\n");
        }
        let here: Vec<u32> = fermatas.iter().filter(|f| f.0 == m).map(|f| f.1).collect();
        if !here.is_empty() {
            x.push_str("<Fermatas>\n");
            for ticks in here {
                // Offset in whole notes, as a fraction.
                let whole = TICKS_PER_QUARTER * 4;
                let g = gcd(ticks, whole);
                let _ = writeln!(x, "<Fermata>\n<Type>Medium</Type>\n<Length>0.5</Length>\n<Offset>{}/{}</Offset>\n</Fermata>", ticks / g, whole / g);
            }
            x.push_str("</Fermatas>\n");
        }
        let _ = writeln!(x, "<Bars>{}</Bars>\n</MasterBar>", bar_ids[m].iter().map(|b| b.to_string()).collect::<Vec<_>>().join(" "));
    }
    x.push_str("</MasterBars>\n");

    let _ = writeln!(x, "<Bars>\n{bars_xml}</Bars>\n<Voices>\n{voices_xml}</Voices>\n<Beats>\n{beats_xml}</Beats>");

    // ----- notes -----
    x.push_str("<Notes>\n");
    for (id, n) in notes.iter().enumerate() {
        note_xml(&mut x, id, n, &score.tracks[n.track], &drums[n.track]);
    }
    x.push_str("</Notes>\n<Rhythms>\n");
    for (id, d) in rhythms.iter().enumerate() {
        let _ = write!(x, "<Rhythm id=\"{id}\">\n<NoteValue>{}</NoteValue>\n", note_value(d.value));
        if d.dots > 0 {
            let _ = writeln!(x, "<AugmentationDot count=\"{}\" />", d.dots);
        }
        if let Some((n, m)) = d.tuplet {
            let _ = writeln!(x, "<PrimaryTuplet num=\"{n}\" den=\"{m}\" />");
        }
        x.push_str("</Rhythm>\n");
    }
    x.push_str("</Rhythms>\n</GPIF>\n");
    x
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a.max(1)
    } else {
        gcd(b, a % b)
    }
}

/// Rests that fill `ticks`, longest first.
fn rests_for(mut ticks: u32) -> Vec<Beat> {
    let mut out = Vec::new();
    if let Some(d) = Duration::from_ticks(ticks).filter(|d| d.tuplet.is_none()) {
        return vec![Beat { duration: d, ..Default::default() }];
    }
    for value in [1u8, 2, 4, 8, 16, 32, 64] {
        let d = Duration::new(value);
        while d.ticks() <= ticks && ticks > 0 {
            out.push(Beat { duration: d, ..Default::default() });
            ticks -= d.ticks();
        }
    }
    if out.is_empty() {
        out.push(Beat { duration: Duration::new(1), ..Default::default() });
    }
    out
}

fn track_xml(x: &mut String, id: usize, track: &Track, drum_keys: &[u8]) {
    let sound = sound_for(track);
    let name = if track.name.trim().is_empty() { format!("Track {}", id + 1) } else { track.name.clone() };
    let short: String = name.chars().take(6).collect();
    let _ = writeln!(
        x,
        "<Track id=\"{id}\">\n<Name>{}</Name>\n<ShortName>{}</ShortName>\n<Color>{}</Color>\n<SystemsDefautLayout>3</SystemsDefautLayout>\n<SystemsLayout>1</SystemsLayout>\n<PalmMute>0</PalmMute>\n<AutoAccentuation>0</AutoAccentuation>\n<PlayingStyle>Default</PlayingStyle>\n<UseOneChannelPerString />\n<IconId>{}</IconId>",
        cdata(&name),
        cdata(&short),
        ["246 74 38", "38 136 246", "96 190 70", "230 180 40", "170 90 220", "40 200 190"][id % 6],
        if track.percussion { 18 } else { 1 },
    );

    // Instrument set. Drums get one articulation per drum the song uses.
    let _ = write!(x, "<InstrumentSet>\n<Name>{}</Name>\n<Type>{}</Type>\n<LineCount>{}</LineCount>\n<Elements>\n", sound.set_name, sound.set_type, 5);
    if track.percussion {
        x.push_str("<Element>\n<Name>Drums</Name>\n<Type>drums</Type>\n<SoundbankName></SoundbankName>\n<Articulations>\n");
        for &key in drum_keys {
            let _ = writeln!(
                x,
                "<Articulation>\n<Name>{}</Name>\n<StaffLine>{}</StaffLine>\n<Noteheads>noteheadBlack noteheadHalf noteheadWhole</Noteheads>\n<TechniquePlacement>outside</TechniquePlacement>\n<TechniqueSymbol></TechniqueSymbol>\n<InputMidiNumbers>{key}</InputMidiNumbers>\n<OutputRSESound></OutputRSESound>\n<OutputMidiNumber>{key}</OutputMidiNumber>\n</Articulation>",
                cdata(&format!("Key {key}")),
                drum_line(key)
            );
        }
        x.push_str("</Articulations>\n</Element>\n");
    } else {
        x.push_str("<Element>\n<Name>Pitched</Name>\n<Type>pitched</Type>\n<SoundbankName></SoundbankName>\n<Articulations>\n<Articulation>\n<Name></Name>\n<StaffLine>0</StaffLine>\n<Noteheads>noteheadBlack noteheadHalf noteheadWhole</Noteheads>\n<TechniquePlacement>outside</TechniquePlacement>\n<TechniqueSymbol></TechniqueSymbol>\n<InputMidiNumbers></InputMidiNumbers>\n<OutputRSESound></OutputRSESound>\n<OutputMidiNumber>0</OutputMidiNumber>\n</Articulation>\n</Articulations>\n</Element>\n");
    }
    x.push_str("</Elements>\n</InstrumentSet>\n");
    let _ = writeln!(x, "<Transpose>\n<Chromatic>0</Chromatic>\n<Octave>{}</Octave>\n</Transpose>", if sound.octave_up { -1 } else { 0 });
    let _ = writeln!(
        x,
        "<Sounds>\n<Sound>\n<Name>{0}</Name>\n<Label>{0}</Label>\n<Path>{1}</Path>\n<Role>User</Role>\n<MIDI>\n<LSB>0</LSB>\n<MSB>0</MSB>\n<Program>{2}</Program>\n</MIDI>\n</Sound>\n</Sounds>",
        cdata(sound.sound_name),
        sound.path,
        track.program
    );
    // Two channels per pitched track (GP's second is for effects), never 9 or 10.
    let channel = if track.percussion {
        9
    } else {
        [0u32, 2, 4, 6, 10, 12, 14][id % 7]
    };
    let _ = writeln!(
        x,
        "<MidiConnection>\n<Port>0</Port>\n<PrimaryChannel>{channel}</PrimaryChannel>\n<SecondaryChannel>{}</SecondaryChannel>\n<ForeOneChannelPerString>false</ForeOneChannelPerString>\n</MidiConnection>\n<PlaybackState>Default</PlaybackState>\n<AudioEngineState>MIDI</AudioEngineState>",
        if track.percussion { 9 } else { (channel + 1) % 16 }
    );

    // Staff: tuning (low to high), capo.
    x.push_str("<Staves>\n<Staff>\n<Properties>\n");
    let _ = writeln!(x, "<Property name=\"CapoFret\">\n<Fret>{}</Fret>\n</Property>", track.capo);
    x.push_str("<Property name=\"FretCount\">\n<Number>24</Number>\n</Property>\n");
    x.push_str("<Property name=\"PartialCapoFret\">\n<Fret>0</Fret>\n</Property>\n<Property name=\"PartialCapoStringFlags\">\n<Flags>0</Flags>\n</Property>\n");
    if !track.percussion {
        let pitches: Vec<String> = track.tuning.iter().rev().map(|p| p.to_string()).collect();
        let _ = writeln!(x, "<Property name=\"Tuning\">\n<Pitches>{}</Pitches>\n</Property>", pitches.join(" "));
    }
    x.push_str("</Properties>\n</Staff>\n</Staves>\n");
    let _ = writeln!(
        x,
        "<Automations>\n<Automation>\n<Type>Sound</Type>\n<Linear>false</Linear>\n<Bar>0</Bar>\n<Position>0</Position>\n<Visible>true</Visible>\n<Value>{}</Value>\n</Automation>\n</Automations>\n</Track>",
        cdata(&format!("{};{};User", sound.path, sound.sound_name))
    );
}

/// The MIDI keys a drum track plays, in order (the articulation list).
fn drum_keys(notes: &[NoteOut], id: usize) -> Vec<u8> {
    let mut keys: Vec<u8> = notes.iter().filter(|n| n.track == id).map(|n| n.note.fret).collect();
    keys.sort_unstable();
    keys.dedup();
    if keys.is_empty() {
        keys.push(38);
    }
    keys
}

/// Rough staff line for a drum (kick low, cymbals high).
fn drum_line(key: u8) -> i32 {
    match key {
        35 | 36 => 11,
        37..=40 => 7,
        41 | 43 => 9,
        45 | 47 => 6,
        48 | 50 => 5,
        42 | 44 | 46 => 3,
        49 | 52 | 55 | 57 => 2,
        51 | 53 | 59 => 3,
        _ => 4,
    }
}

fn note_xml(x: &mut String, id: usize, n: &NoteOut, track: &Track, drum_keys: &[u8]) {
    let note = &n.note;
    let _ = writeln!(x, "<Note id=\"{id}\">");
    if note.tie || n.tie_origin {
        let _ = writeln!(x, "<Tie origin=\"{}\" destination=\"{}\" />", n.tie_origin, note.tie);
    }
    if note.let_ring {
        x.push_str("<LetRing />\n");
    }
    if note.vibrato {
        x.push_str("<Vibrato>Slight</Vibrato>\n");
    }
    if note.ghost {
        x.push_str("<AntiAccent>Normal</AntiAccent>\n");
    }
    let accent = (note.staccato as u32) | if note.accent { 8 } else { 0 };
    if accent != 0 {
        let _ = writeln!(x, "<Accent>{accent}</Accent>");
    }
    x.push_str("<Properties>\n");
    if track.percussion {
        let _ = writeln!(x, "<Property name=\"Midi\">\n<Number>{}</Number>\n</Property>", note.fret);
    } else {
        let strings = track.tuning.len() as i32;
        let gp_string = strings - note.string as i32;
        let pitch = track.pitch(note) as i32;
        let octave_up = sound_for(track).octave_up;
        let _ = writeln!(x, "<Property name=\"ConcertPitch\">\n{}\n</Property>", pitch_xml(pitch));
        let _ = writeln!(x, "<Property name=\"TransposedPitch\">\n{}\n</Property>", pitch_xml(pitch + if octave_up { 12 } else { 0 }));
        let _ = writeln!(x, "<Property name=\"Fret\">\n<Fret>{}</Fret>\n</Property>", note.fret);
        let _ = writeln!(x, "<Property name=\"Midi\">\n<Number>{pitch}</Number>\n</Property>");
        let _ = writeln!(x, "<Property name=\"String\">\n<String>{gp_string}</String>\n</Property>");
    }
    if note.dead {
        x.push_str("<Property name=\"Muted\">\n<Enable />\n</Property>\n");
    }
    if note.palm_mute {
        x.push_str("<Property name=\"PalmMuted\">\n<Enable />\n</Property>\n");
    }
    if note.hammer {
        x.push_str("<Property name=\"HopoOrigin\">\n<Enable />\n</Property>\n");
    }
    if n.hopo_destination {
        x.push_str("<Property name=\"HopoDestination\">\n<Enable />\n</Property>\n");
    }
    let slide = match note.slide {
        Slide::None => 0,
        Slide::Shift => 1,
        Slide::Legato => 2,
        Slide::OutDown => 4,
        Slide::OutUp => 8,
        Slide::InBelow => 16,
        Slide::InAbove => 32,
    };
    if slide != 0 {
        let _ = writeln!(x, "<Property name=\"Slide\">\n<Flags>{slide}</Flags>\n</Property>");
    }
    if note.bend != 0.0 {
        let v = note.bend * 50.0;
        x.push_str("<Property name=\"Bended\">\n<Enable />\n</Property>\n");
        for (name, value) in [("BendOriginValue", 0.0), ("BendMiddleValue", v), ("BendDestinationValue", v)] {
            let _ = writeln!(x, "<Property name=\"{name}\">\n<Float>{value:.6}</Float>\n</Property>");
        }
        for (name, value) in [("BendOriginOffset", 0.0), ("BendMiddleOffset1", 12.0), ("BendMiddleOffset2", 12.0), ("BendDestinationOffset", 100.0)] {
            let _ = writeln!(x, "<Property name=\"{name}\">\n<Float>{value:.6}</Float>\n</Property>");
        }
    }
    let harmonic = match note.harmonic {
        Harmonic::None => None,
        Harmonic::Natural => Some("Natural"),
        Harmonic::Artificial => Some("Artificial"),
        Harmonic::Pinch => Some("Pinch"),
        Harmonic::Tapped => Some("Tap"),
        Harmonic::Semi => Some("Semi"),
    };
    if let Some(h) = harmonic {
        let _ = writeln!(x, "<Property name=\"HarmonicType\">\n<HType>{h}</HType>\n</Property>");
        let fret = if note.harmonic == Harmonic::Natural { note.fret as f32 } else { 12.0 };
        let _ = writeln!(x, "<Property name=\"HarmonicFret\">\n<HFret>{fret}</HFret>\n</Property>");
    }
    x.push_str("</Properties>\n");
    // Drums: index into the track's articulation list.
    let articulation = if track.percussion { drum_keys.iter().position(|&k| k == note.fret).unwrap_or(0) } else { 0 };
    let _ = writeln!(x, "<InstrumentArticulation>{articulation}</InstrumentArticulation>");
    x.push_str("</Note>\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_back(score: &Score) -> Score {
        let bytes = write(score).unwrap();
        crate::read_bytes(&bytes).expect("our own .gp file reads back")
    }

    #[test]
    fn demo_round_trips() {
        let score = riffo_core::demo::demo_score();
        let back = read_back(&score);
        assert_eq!(back.title, score.title);
        assert_eq!(back.artist, score.artist);
        assert_eq!(back.master_bars.len(), score.master_bars.len());
        assert_eq!(back.tracks.len(), score.tracks.len());
        assert!((back.tempo - score.tempo).abs() < 0.01);
        for (a, b) in score.tracks.iter().zip(&back.tracks) {
            assert_eq!(a.name, b.name);
            assert_eq!(a.tuning, b.tuning);
            assert_eq!(a.percussion, b.percussion);
            assert_eq!(a.capo, b.capo);
            for (m, (ba, bb)) in a.bars.iter().zip(&b.bars).enumerate() {
                let notes = |bar: &Bar| -> Vec<(u32, u8, u8, bool)> {
                    let mut out = Vec::new();
                    for v in &bar.voices {
                        let mut t = 0;
                        for beat in &v.beats {
                            for n in &beat.notes {
                                out.push((t, n.string, n.fret, n.tie));
                            }
                            t += beat.ticks();
                        }
                    }
                    out.sort();
                    out
                };
                assert_eq!(notes(ba), notes(bb), "track {} bar {m}", a.name);
            }
        }
    }

    #[test]
    fn guitar_pro_fixtures_round_trip() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for name in ["effects.gp5", "effects.gpx", "notes.gp5", "repeat-close-alternate-endings.gp5", "bass-tuning.gp5", "time-signatures.gp3", "bends.gp"] {
            let score = crate::read_file(&dir.join(name)).unwrap();
            let back = read_back(&score);
            assert_eq!(back.master_bars.len(), score.master_bars.len(), "{name}");
            assert_eq!(back.play_order(), score.play_order(), "{name}: repeats and jumps");
            for (a, b) in score.master_bars.iter().zip(&back.master_bars) {
                let sec = |m: &MasterBar| m.section.as_deref().map(str::trim).map(str::to_string);
                assert_eq!((a.numerator, a.denominator, sec(a)), (b.numerator, b.denominator, sec(b)), "{name}");
                assert_eq!((a.repeat_start, a.repeat_count, a.alternate_endings), (b.repeat_start, b.repeat_count, b.alternate_endings), "{name}");
            }
            for (a, b) in score.tracks.iter().zip(&back.tracks) {
                assert_eq!(a.tuning, b.tuning, "{name}");
                assert_eq!(a.percussion, b.percussion, "{name}");
                let count = |t: &Track| t.bars.iter().flat_map(|b| &b.voices).flat_map(|v| &v.beats).map(|b| b.notes.len()).sum::<usize>();
                assert_eq!(count(a), count(b), "{name}: {}", a.name);
            }
            let effects = |s: &Score| {
                s.tracks
                    .iter()
                    .flat_map(|t| &t.bars)
                    .flat_map(|b| &b.voices)
                    .flat_map(|v| &v.beats)
                    .flat_map(|b| &b.notes)
                    .map(|n| (n.dead, n.palm_mute, n.hammer, n.slide, n.harmonic, n.let_ring, n.vibrato, n.ghost, (n.bend * 4.0).round() as i32))
                    .collect::<Vec<_>>()
            };
            assert_eq!(effects(&score), effects(&back), "{name}: note effects");
        }
    }

    #[test]
    fn empty_bars_get_a_rest() {
        let mut score = riffo_core::demo::demo_score();
        score.tracks[0].bars[0] = Bar::default();
        let xml = gpif(&score);
        assert!(roxmltree::Document::parse(&xml).is_ok());
        let back = read_back(&score);
        assert!(back.tracks[0].bars[0].voices[0].beats.iter().all(Beat::is_rest));
    }

    #[test]
    fn rests_fill_odd_bars() {
        let total: u32 = rests_for(TICKS_PER_QUARTER * 7 / 2).iter().map(Beat::ticks).sum();
        assert_eq!(total, TICKS_PER_QUARTER * 7 / 2);
    }

    /// Writes .gp copies of the test songs to $RIFFO_EXPORT_DIR, to open in
    /// Guitar Pro by hand: `RIFFO_EXPORT_DIR=/some/dir cargo test -p riffo-formats export_samples -- --ignored`
    #[test]
    #[ignore]
    fn export_samples() {
        let out = std::path::PathBuf::from(std::env::var("RIFFO_EXPORT_DIR").expect("set RIFFO_EXPORT_DIR"));
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("demo.gp"), write(&riffo_core::demo::demo_score()).unwrap()).unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for name in ["effects.gp5", "repeat-close-alternate-endings.gp5", "bass-tuning.gp5", "notes.gp5"] {
            let score = crate::read_file(&dir.join(name)).unwrap();
            let stem = name.split('.').next().unwrap();
            std::fs::write(out.join(format!("{stem}.gp")), write(&score).unwrap()).unwrap();
        }
    }
}
