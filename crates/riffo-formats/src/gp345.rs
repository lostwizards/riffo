//! Reader for the binary Guitar Pro 3, 4 and 5 formats (`.gp3`, `.gp4`, `.gp5`).
//!
//! Layout: version string, song info, (lyrics, page setup), tempo, 64 MIDI
//! channels, (directions), bar headers, tracks, then for every bar and track
//! the voices with their beats and notes.

use crate::FormatError;
use riffo_core::score::*;

const MAX_BARS: i32 = 4096;
const MAX_TRACKS: i32 = 128;
const MAX_BEATS: i32 = 512;
const MAX_POINTS: i32 = 256;

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

type R<T> = Result<T, FormatError>;

impl<'a> Reader<'a> {
    fn u8(&mut self) -> R<u8> {
        let b = *self.data.get(self.pos).ok_or(FormatError::Truncated)?;
        self.pos += 1;
        Ok(b)
    }
    fn i8(&mut self) -> R<i8> {
        Ok(self.u8()? as i8)
    }
    fn bool(&mut self) -> R<bool> {
        Ok(self.u8()? != 0)
    }
    fn i16(&mut self) -> R<i16> {
        let b = self.bytes(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }
    fn i32(&mut self) -> R<i32> {
        let b = self.bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn bytes(&mut self, n: usize) -> R<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(FormatError::Truncated)?;
        let s = self.data.get(self.pos..end).ok_or(FormatError::Truncated)?;
        self.pos = end;
        Ok(s)
    }
    fn skip(&mut self, n: usize) -> R<()> {
        self.bytes(n).map(|_| ())
    }

    /// Fixed-size field: 1 length byte followed by `size` bytes.
    fn string_byte_len(&mut self, size: usize) -> R<String> {
        let len = self.u8()? as usize;
        let b = self.bytes(size)?;
        Ok(decode(&b[..len.min(size)]))
    }
    /// Int32 (ignored) + length byte + text.
    fn string_int_unused(&mut self) -> R<String> {
        self.skip(4)?;
        let len = self.u8()? as usize;
        Ok(decode(self.bytes(len)?))
    }
    /// Int32 length + text.
    fn string_int(&mut self) -> R<String> {
        let len = self.i32()?;
        if !(0..=1 << 20).contains(&len) {
            return Err(FormatError::Invalid("string length"));
        }
        Ok(decode(self.bytes(len as usize)?))
    }
    /// Int32 (length + 1) + length byte + text.
    fn string_int_byte(&mut self) -> R<String> {
        let len = self.i32()? - 1;
        self.u8()?;
        if !(0..=1 << 20).contains(&len) {
            return Err(FormatError::Invalid("string length"));
        }
        Ok(decode(self.bytes(len as usize)?))
    }
}

/// Guitar Pro 3–5 store text in a Windows code page; Latin-1 covers it well
/// enough for titles and names, and valid UTF-8 is kept as is.
fn decode(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.trim_end_matches('\0').to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect::<String>().trim_end_matches('\0').to_string(),
    }
}

fn bound(value: i32, max: i32, what: &'static str) -> R<usize> {
    if value < 0 || value > max {
        Err(FormatError::Invalid(what))
    } else {
        Ok(value as usize)
    }
}

#[derive(Clone, Copy, Default)]
struct Channel {
    program: i32,
}

pub fn read(data: &[u8]) -> Result<Score, FormatError> {
    let mut r = Reader { data, pos: 0 };
    let version = read_version(&mut r)?;

    // Song information
    let mut score = Score { title: r.string_int_unused()?, ..Default::default() };
    let _subtitle = r.string_int_unused()?;
    score.artist = r.string_int_unused()?;
    let _album = r.string_int_unused()?;
    let _words = r.string_int_unused()?;
    if version >= 500 {
        let _music = r.string_int_unused()?;
    }
    let _copyright = r.string_int_unused()?;
    let _tab = r.string_int_unused()?;
    let _instructions = r.string_int_unused()?;
    let notice_lines = bound(r.i32()?, 1000, "notice lines")?;
    for _ in 0..notice_lines {
        r.string_int_unused()?;
    }

    // GP3/4: one triplet feel for the whole song (GP5 stores it per bar).
    let song_swing = if version < 500 { r.bool()? } else { false };
    if version >= 400 {
        r.i32()?; // lyrics track
        for _ in 0..5 {
            r.i32()?;
            r.string_int()?;
        }
    }
    if version >= 510 {
        r.skip(19)?; // master effect / equalizer
    }
    if version >= 500 {
        // page setup
        r.skip(28)?;
        r.i16()?;
        for _ in 0..10 {
            r.string_int_byte()?;
        }
        r.string_int_byte()?; // tempo label
    }
    score.tempo = r.i32()? as f32;
    if version >= 510 {
        r.bool()?; // hide tempo
    }
    r.i32()?; // key signature
    if version >= 400 {
        r.u8()?; // octave
    }

    let mut channels = [Channel::default(); 64];
    for ch in channels.iter_mut() {
        ch.program = r.i32()?;
        r.skip(6)?; // volume, balance, chorus, reverb, phaser, tremolo
        r.skip(2)?;
    }

    // GP5: where the musical directions are (a 1-based bar number, or -1).
    let mut directions: Vec<(&str, i16)> = Vec::new();
    if version >= 500 {
        for name in GP5_DIRECTIONS {
            directions.push((name, r.i16()?));
        }
        r.skip(4)?; // master reverb
    }

    let bar_count = bound(r.i32()?, MAX_BARS, "bar count")?;
    let track_count = bound(r.i32()?, MAX_TRACKS, "track count")?;

    for i in 0..bar_count {
        let prev = score.master_bars.last().cloned();
        let mut mb = read_master_bar(&mut r, version, prev.as_ref(), &score.master_bars, i)?;
        if song_swing {
            mb.triplet_feel = TripletFeel::Eighth;
        }
        score.master_bars.push(mb);
    }
    for (name, bar) in directions {
        if let Some(mb) = usize::try_from(bar).ok().and_then(|b| b.checked_sub(1)).and_then(|b| score.master_bars.get_mut(b)) {
            crate::add_direction(mb, name);
        }
    }

    for _ in 0..track_count {
        let track = read_track(&mut r, version, &channels)?;
        score.tracks.push(track);
    }

    for _ in 0..bar_count {
        for t in 0..track_count {
            let bar = read_bar(&mut r, version, &mut score.tracks[t], &mut score.master_bars)?;
            score.tracks[t].bars.push(bar);
        }
    }

    for track in &mut score.tracks {
        if track.percussion {
            track.tuning.clear();
            track.program = 0; // drums always play on the drum channel
        }
    }
    crate::compact_dynamics(&mut score);
    score.normalize();
    Ok(score)
}

fn read_version(r: &mut Reader) -> R<u32> {
    let v = r.string_byte_len(30)?;
    let rest = v.strip_prefix("FICHIER GUITAR PRO v").ok_or(FormatError::NotThisFormat)?;
    let mut parts = rest.split('.');
    let major: u32 = parts.next().and_then(|s| s.trim().parse().ok()).ok_or(FormatError::NotThisFormat)?;
    let minor: u32 = parts
        .next()
        .map(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if !(3..=5).contains(&major) {
        return Err(FormatError::NotThisFormat);
    }
    Ok(major * 100 + minor)
}

fn read_master_bar(
    r: &mut Reader,
    version: u32,
    prev: Option<&MasterBar>,
    previous_bars: &[MasterBar],
    _index: usize,
) -> R<MasterBar> {
    let mut mb = MasterBar::default();
    if let Some(p) = prev {
        mb.numerator = p.numerator;
        mb.denominator = p.denominator;
    }
    let flags = r.u8()?;
    if flags & 0x01 != 0 {
        mb.numerator = r.u8()?;
    }
    if flags & 0x02 != 0 {
        mb.denominator = r.u8()?;
    }
    mb.repeat_start = flags & 0x04 != 0;
    if flags & 0x08 != 0 {
        let count = r.u8()?;
        mb.repeat_count = if version >= 500 { count } else { count.saturating_add(1) };
    }
    if flags & 0x10 != 0 && version < 500 {
        // GP3/4 store "number of the ending"; turn it into a bitmask that
        // excludes endings already used since the last repeat start.
        let mut existing = 0u8;
        for b in previous_bars.iter().rev() {
            if b.repeat_start {
                break;
            }
            if b.repeat_count > 0 && !std::ptr::eq(b, previous_bars.last().unwrap()) {
                break;
            }
            existing |= b.alternate_endings;
        }
        let mask = r.u8()?;
        let mut alt = 0u8;
        for i in 0..8u8 {
            if mask > i && existing & (1 << i) == 0 {
                alt |= 1 << i;
            }
        }
        mb.alternate_endings = alt;
    }
    if flags & 0x20 != 0 {
        let name = r.string_int_byte()?;
        r.skip(4)?; // colour
        mb.section = Some(name);
    }
    if flags & 0x40 != 0 {
        r.i8()?;
        r.u8()?; // key signature
    }
    if version >= 500 {
        if flags & 0x03 != 0 {
            r.skip(4)?; // beaming groups
        }
        mb.alternate_endings = r.u8()?;
        mb.triplet_feel = match r.u8()? {
            1 => TripletFeel::Eighth,
            2 => TripletFeel::Sixteenth,
            _ => TripletFeel::None,
        };
        r.u8()?;
    }
    if mb.numerator == 0 {
        mb.numerator = 4;
    }
    if mb.denominator == 0 {
        mb.denominator = 4;
    }
    Ok(mb)
}

fn read_track(r: &mut Reader, version: u32, channels: &[Channel; 64]) -> R<Track> {
    let mut track = Track::default();
    let flags = r.u8()?;
    track.name = r.string_byte_len(40)?;
    track.percussion = flags & 0x01 != 0;
    let string_count = bound(r.i32()?, 7, "string count")?;
    let mut tuning = Vec::with_capacity(string_count);
    for i in 0..7 {
        let t = r.i32()?;
        if i < string_count {
            tuning.push(t.clamp(0, 127) as u8);
        }
    }
    let port = r.i32()? - 1;
    let channel = r.i32()? - 1;
    let _effect_channel = r.i32()?;
    r.skip(4)?; // fret count
    if (0..4).contains(&port) && (0..16).contains(&channel) {
        let info = channels[(port * 16 + channel) as usize];
        track.program = info.program.clamp(0, 127) as u8;
        if channel == 9 {
            track.percussion = true;
        }
    }
    track.capo = r.i32()?.clamp(0, 24) as u8;
    r.skip(4)?; // colour
    if version >= 500 {
        r.u8()?; // staff flags
        r.u8()?;
        r.u8()?;
        r.u8()?; // bank
        r.u8()?;
        r.i32()?; // clef-ish
        r.i32()?;
        r.i32()?;
        r.skip(10)?;
        r.u8()?;
        r.u8()?;
        r.skip(16)?; // RSE bank
        if version >= 510 {
            r.skip(4)?;
            r.string_int_byte()?;
            r.string_int_byte()?;
        }
    }
    // Percussion keeps its stored string count while reading; it's cleared afterwards.
    track.tuning = tuning;
    Ok(track)
}

fn read_bar(r: &mut Reader, version: u32, track: &mut Track, master_bars: &mut [MasterBar]) -> R<Bar> {
    let mut bar = Bar::default();
    let voice_count = if version >= 500 {
        r.u8()?;
        2
    } else {
        1
    };
    let bar_index = track.bars.len();
    for _ in 0..voice_count {
        let beat_count = bound(r.i32()?, MAX_BEATS, "beat count")?;
        let mut voice = Voice::default();
        for _ in 0..beat_count {
            let (beat, graces) = read_beat(r, version, track, &mut voice, master_bars.get_mut(bar_index))?;
            voice.beats.extend(graces);
            voice.beats.push(beat);
        }
        // Drop voices that hold nothing but empty placeholder beats.
        let empty = voice.beats.iter().all(|b| b.notes.is_empty() && b.text.is_none());
        if !(empty && !bar.voices.is_empty()) {
            bar.voices.push(voice);
        }
    }
    Ok(bar)
}

fn read_beat(
    r: &mut Reader,
    version: u32,
    track: &Track,
    voice: &mut Voice,
    master_bar: Option<&mut MasterBar>,
) -> R<(Beat, Vec<Beat>)> {
    let mut beat = Beat::default();
    let mut graces = Vec::new();
    let flags = r.u8()?;
    if flags & 0x01 != 0 {
        beat.duration.dots = 1;
    }
    let mut empty = false;
    if flags & 0x40 != 0 {
        empty = r.u8()? & 0x02 == 0;
    }
    beat.duration.value = match r.i8()? {
        -2 => 1,
        -1 => 2,
        0 => 4,
        1 => 8,
        2 => 16,
        3 => 32,
        4 => 64,
        _ => 4,
    };
    if flags & 0x20 != 0 {
        let n = r.i32()?;
        let m = match n {
            3 => 2,
            5..=7 => 4,
            9..=13 => 8,
            _ => 0,
        };
        if m > 0 {
            beat.duration.tuplet = Some((n as u8, m));
        }
    }
    if flags & 0x02 != 0 {
        read_chord(r, version, track.tuning.len().max(6))?;
    }
    if flags & 0x04 != 0 {
        let text = r.string_int_unused()?;
        if !text.trim().is_empty() {
            beat.text = Some(text);
        }
    }
    let mut beat_harmonic = Harmonic::None;
    let mut beat_vibrato = false;
    if flags & 0x08 != 0 {
        (beat_harmonic, beat_vibrato) = read_beat_effects(r, version)?;
    }
    if flags & 0x10 != 0 {
        let tempo = read_mix_table(r, version)?;
        if let Some(t) = tempo {
            if voice.beats.is_empty() {
                if let Some(mb) = master_bar {
                    if mb.tempo.is_none() {
                        mb.tempo = Some(t);
                    }
                }
            }
            beat.tempo = Some(t);
        }
    }
    let string_flags = r.u8()?;
    for i in (0..=6u8).rev() {
        if string_flags & (1 << i) == 0 {
            continue;
        }
        let string_index = 6 - i; // 0 = highest string
        if string_index as usize >= track.tuning.len() {
            continue; // the format stores nothing for strings the track doesn't have
        }
        if let Some((mut note, grace, dynamic)) = read_note(r, version, track, string_index + 1)? {
            beat.dynamic = Some(beat.dynamic.map_or(dynamic, |d| d.max(dynamic)));
            if let Some(g) = grace {
                graces.push(g);
            }
            if beat_harmonic != Harmonic::None {
                note.harmonic = beat_harmonic;
            }
            note.vibrato |= beat_vibrato;
            beat.notes.push(note);
        }
    }
    if version >= 500 {
        let flags2 = r.i16()?;
        if flags2 & 0x0800 != 0 {
            r.u8()?;
        }
    }
    if empty {
        beat.notes.clear();
    }
    Ok((beat, graces))
}

fn read_chord(r: &mut Reader, version: u32, strings: usize) -> R<()> {
    let _ = strings;
    if version >= 500 {
        r.skip(17)?;
        r.string_byte_len(21)?;
        r.skip(4)?;
        r.i32()?;
        r.skip(7 * 4)?;
        r.u8()?;
        r.skip(5)?;
        r.skip(26)?;
        return Ok(());
    }
    if r.u8()? != 0 {
        if version >= 400 {
            r.skip(16)?;
            r.string_byte_len(21)?;
            r.skip(4)?;
            r.i32()?;
            r.skip(7 * 4)?;
            r.u8()?;
            r.skip(5)?;
            r.skip(26)?;
        } else {
            r.skip(25)?;
            r.string_byte_len(34)?;
            r.i32()?;
            r.skip(6 * 4)?;
            r.skip(36)?;
        }
    } else {
        let strings = if version >= 406 { 7 } else { 6 };
        r.string_int_byte()?;
        let first_fret = r.i32()?;
        if first_fret > 0 {
            r.skip(strings * 4)?;
        }
    }
    Ok(())
}

fn read_beat_effects(r: &mut Reader, version: u32) -> R<(Harmonic, bool)> {
    let flags = r.u8()?;
    let flags2 = if version >= 400 { r.u8()? } else { 0 };
    let vibrato = (version < 400 && flags & 0x01 != 0) || flags & 0x02 != 0;
    if flags & 0x20 != 0 {
        r.i8()?; // tap / slap / pop
        if version < 400 {
            r.skip(4)?;
        }
    }
    if flags2 & 0x04 != 0 {
        read_bend_points(r)?; // tremolo bar
    }
    if flags & 0x40 != 0 {
        r.u8()?;
        r.u8()?; // strum up/down
    }
    if flags2 & 0x02 != 0 {
        r.i8()?; // pick stroke
    }
    let harmonic = if version < 400 && flags & 0x04 != 0 {
        Harmonic::Natural
    } else if version < 400 && flags & 0x08 != 0 {
        Harmonic::Artificial
    } else {
        Harmonic::None
    };
    Ok((harmonic, vibrato))
}

/// Returns the highest point in semitones.
fn read_bend_points(r: &mut Reader) -> R<f32> {
    r.u8()?;
    r.i32()?;
    let count = bound(r.i32()?, MAX_POINTS, "bend points")?;
    let mut max = 0i32;
    for _ in 0..count {
        r.i32()?; // position
        let value = r.i32()?;
        r.bool()?;
        if value.abs() > max.abs() {
            max = value;
        }
    }
    // 100 = a full step (two semitones).
    Ok(max as f32 / 50.0)
}

fn read_mix_table(r: &mut Reader, version: u32) -> R<Option<f32>> {
    r.i8()?; // instrument
    if version >= 500 {
        r.skip(16)?;
    }
    let volume = r.i8()?;
    let balance = r.i8()?;
    let chorus = r.i8()?;
    let reverb = r.i8()?;
    let phaser = r.i8()?;
    let tremolo = r.i8()?;
    if version >= 500 {
        r.string_int_byte()?; // tempo name
    }
    let tempo = r.i32()?;
    for v in [volume, balance, chorus, reverb, phaser, tremolo] {
        if v >= 0 {
            r.u8()?;
        }
    }
    if tempo >= 0 {
        r.i8()?;
        if version >= 510 {
            r.u8()?;
        }
    }
    if version >= 400 {
        r.u8()?;
    }
    if version >= 500 {
        r.i8()?; // wah
    }
    if version >= 510 {
        r.string_int_byte()?;
        r.string_int_byte()?;
    }
    Ok(if tempo > 0 { Some(tempo as f32) } else { None })
}

/// GP5 stores a few drum sounds under other numbers.
fn percussion_key(fret: i8) -> u8 {
    match fret {
        27 => 42,
        28 => 60,
        32 => 31,
        f if f > 0 => f as u8,
        _ => 38,
    }
}

/// The order of the GP5 header's musical directions.
const GP5_DIRECTIONS: [&str; 19] = [
    "Coda",
    "DoubleCoda",
    "Segno",
    "SegnoSegno",
    "Fine",
    "DaCapo",
    "DaCapoAlCoda",
    "DaCapoAlDoubleCoda",
    "DaCapoAlFine",
    "DaSegno",
    "DaSegnoAlCoda",
    "DaSegnoAlDoubleCoda",
    "DaSegnoAlFine",
    "DaSegnoSegno",
    "DaSegnoSegnoAlCoda",
    "DaSegnoSegnoAlDoubleCoda",
    "DaSegnoSegnoAlFine",
    "DaCoda",
    "DaDoubleCoda",
];

/// GP3–5 note loudness, 1 = ppp … 8 = fff (6 = f when not given).
fn gp_dynamic(level: i8) -> Dynamic {
    Dynamic::ALL[(level.clamp(1, 8) - 1) as usize]
}

fn read_note(r: &mut Reader, version: u32, track: &Track, string: u8) -> R<Option<(Note, Option<Beat>, Dynamic)>> {
    let mut note = Note::new(string, 0);
    let flags = r.u8()?;
    note.accent = flags & 0x02 != 0 || flags & 0x40 != 0;
    note.ghost = flags & 0x04 != 0;
    if flags & 0x20 != 0 {
        match r.u8()? {
            2 => note.tie = true,
            3 => note.dead = true,
            _ => {}
        }
    }
    if flags & 0x01 != 0 && version < 500 {
        r.u8()?;
        r.u8()?;
    }
    let mut dynamic = Dynamic::F;
    if flags & 0x10 != 0 {
        dynamic = gp_dynamic(r.i8()?);
    }
    let has_fret = flags & 0x20 != 0;
    if has_fret {
        let fret = r.i8()?;
        if track.percussion {
            note.fret = percussion_key(fret);
        } else if fret < 0 {
            note.dead = true;
        } else {
            note.fret = fret.min(99) as u8;
        }
    }
    if flags & 0x80 != 0 {
        r.i8()?;
        r.i8()?; // fingering
    }
    if version >= 500 {
        if flags & 0x01 != 0 {
            r.skip(8)?; // duration percent (f64)
        }
        r.u8()?;
    }
    let mut grace = None;
    if flags & 0x08 != 0 {
        grace = read_note_effects(r, version, track, &mut note)?;
    }
    Ok(if has_fret { Some((note, grace, dynamic)) } else { None })
}

/// Returns the grace beat played before this note, if any.
fn read_note_effects(r: &mut Reader, version: u32, track: &Track, note: &mut Note) -> R<Option<Beat>> {
    let flags = r.u8()?;
    let flags2 = if version >= 400 { r.u8()? } else { 0 };
    if flags & 0x01 != 0 {
        note.bend = read_bend_points(r)?;
    }
    let mut grace = None;
    if flags & 0x10 != 0 {
        // grace note: fret, dynamic, transition, duration (+ flags in GP5)
        let fret = r.i8()?;
        r.i8()?;
        let transition = r.i8()?;
        r.u8()?;
        let mut dead = false;
        if version >= 500 {
            dead = r.u8()? & 0x01 != 0;
        }
        let mut g = Note::new(note.string, 0);
        if track.percussion {
            g.fret = percussion_key(fret);
        } else if fret < 0 {
            g.dead = true;
        } else {
            g.fret = fret.min(99) as u8;
        }
        g.dead |= dead;
        g.hammer = transition == 3;
        if transition == 1 {
            g.slide = Slide::Legato;
        }
        grace = Some(Beat { duration: Duration::new(32), notes: vec![g], grace: true, ..Default::default() });
    }
    if flags2 & 0x04 != 0 {
        r.u8()?; // tremolo picking speed
    }
    if flags2 & 0x08 != 0 {
        let t = r.i8()?;
        note.slide = if version >= 500 {
            let t = t as u8;
            if t & 0x01 != 0 {
                Slide::Shift
            } else if t & 0x02 != 0 {
                Slide::Legato
            } else if t & 0x04 != 0 {
                Slide::OutDown
            } else if t & 0x08 != 0 {
                Slide::OutUp
            } else if t & 0x10 != 0 {
                Slide::InBelow
            } else if t & 0x20 != 0 {
                Slide::InAbove
            } else {
                Slide::None
            }
        } else {
            match t {
                1 => Slide::Shift,
                2 => Slide::Legato,
                3 => Slide::OutDown,
                4 => Slide::OutUp,
                -1 => Slide::InBelow,
                -2 => Slide::InAbove,
                _ => Slide::None,
            }
        };
    } else if version < 400 && flags & 0x04 != 0 {
        note.slide = Slide::Shift;
    }
    if flags2 & 0x10 != 0 {
        let kind = r.u8()?;
        note.harmonic = match kind {
            1 => Harmonic::Natural,
            2 => {
                if version >= 500 {
                    r.skip(3)?;
                }
                Harmonic::Artificial
            }
            3 => {
                if version >= 500 {
                    r.u8()?;
                }
                Harmonic::Tapped
            }
            4 => Harmonic::Pinch,
            5 => Harmonic::Semi,
            15 | 17 | 22 => Harmonic::Artificial,
            _ => Harmonic::None,
        };
    }
    if flags2 & 0x20 != 0 {
        r.u8()?;
        r.u8()?; // trill
    }
    note.let_ring = flags & 0x08 != 0;
    note.hammer = flags & 0x02 != 0;
    if flags2 & 0x40 != 0 {
        note.vibrato = true;
    }
    note.palm_mute = flags2 & 0x02 != 0;
    note.staccato = flags2 & 0x01 != 0;
    Ok(grace)
}
