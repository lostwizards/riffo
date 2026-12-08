//! Guitar Pro 6 (`.gpx`) container: a small sector-based file system ("BCFS"),
//! optionally wrapped in a bit-level LZ compression ("BCFZ"). The song itself
//! is the `score.gpif` XML file inside.

use crate::FormatError;

const SECTOR: usize = 4096;
const MAX_UNPACKED: usize = 64 * 1024 * 1024;

struct BitReader<'a> {
    data: &'a [u8],
    byte: usize,
    bit: u8, // 0..8, 8 = need next byte
    current: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        BitReader { data, byte: 0, bit: 8, current: 0 }
    }
    fn bit(&mut self) -> Option<u32> {
        if self.bit >= 8 {
            self.current = *self.data.get(self.byte)?;
            self.byte += 1;
            self.bit = 0;
        }
        let v = (self.current >> (7 - self.bit)) & 1;
        self.bit += 1;
        Some(v as u32)
    }
    /// Most significant bit first.
    fn bits(&mut self, count: u32) -> Option<u32> {
        let mut v = 0;
        for i in (0..count).rev() {
            v |= self.bit()? << i;
        }
        Some(v)
    }
    /// Least significant bit first.
    fn bits_reversed(&mut self, count: u32) -> Option<u32> {
        let mut v = 0;
        for i in 0..count {
            v |= self.bit()? << i;
        }
        Some(v)
    }
    fn byte(&mut self) -> Option<u8> {
        self.bits(8).map(|b| b as u8)
    }
}

fn le_i32(data: &[u8], at: usize) -> Option<i32> {
    let b = data.get(at..at + 4)?;
    Some(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn decompress(data: &[u8]) -> Result<Vec<u8>, FormatError> {
    let mut r = BitReader::new(data);
    let mut len_bytes = [0u8; 4];
    for b in &mut len_bytes {
        *b = r.byte().ok_or(FormatError::Truncated)?;
    }
    let expected = i32::from_le_bytes(len_bytes);
    if expected < 0 || expected as usize > MAX_UNPACKED {
        return Err(FormatError::Invalid("gpx size"));
    }
    let expected = expected as usize;
    let mut out: Vec<u8> = Vec::with_capacity(expected);
    while out.len() < expected {
        let Some(flag) = r.bit() else { break };
        if flag == 1 {
            let Some(word) = r.bits(4) else { break };
            let (Some(offset), Some(size)) = (r.bits_reversed(word), r.bits_reversed(word)) else { break };
            let offset = offset as usize;
            if offset == 0 || offset > out.len() {
                return Err(FormatError::Invalid("gpx back-reference"));
            }
            let start = out.len() - offset;
            let count = offset.min(size as usize);
            for i in 0..count {
                out.push(out[start + i]);
            }
        } else {
            let Some(size) = r.bits_reversed(2) else { break };
            for _ in 0..size {
                let Some(b) = r.byte() else { break };
                out.push(b);
            }
        }
    }
    Ok(out)
}

/// Returns the files of a BCFS block as `(name, bytes)`.
fn read_file_system(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, FormatError> {
    let mut files = Vec::new();
    let mut offset = SECTOR;
    while offset + 3 < data.len() {
        if le_i32(data, offset) == Some(2) {
            let name_bytes = data.get(offset + 4..offset + 4 + 127).ok_or(FormatError::Truncated)?;
            let name: String = name_bytes.iter().take_while(|&&b| b != 0).map(|&b| b as char).collect();
            let size = le_i32(data, offset + 140).ok_or(FormatError::Truncated)?;
            if size < 0 || size as usize > data.len() {
                return Err(FormatError::Invalid("gpx file size"));
            }
            let size = size as usize;
            let pointers = offset + 148;
            let mut content = Vec::with_capacity(size);
            let mut k = 0;
            loop {
                let sector = le_i32(data, pointers + 4 * k).ok_or(FormatError::Truncated)?;
                k += 1;
                if sector == 0 {
                    break;
                }
                let start = sector as usize * SECTOR;
                if sector < 0 || start >= data.len() {
                    return Err(FormatError::Invalid("gpx sector"));
                }
                offset = offset.max(start);
                if content.len() < size {
                    let end = (start + SECTOR).min(data.len());
                    content.extend_from_slice(&data[start..end]);
                }
            }
            content.truncate(size);
            files.push((name, content));
        }
        offset += SECTOR;
    }
    Ok(files)
}

/// Extracts `score.gpif` from a `.gpx` file.
pub fn extract_gpif(data: &[u8]) -> Result<String, FormatError> {
    let header = data.get(0..4).ok_or(FormatError::Truncated)?;
    let block = match header {
        b"BCFZ" => {
            let unpacked = decompress(&data[4..])?;
            // The unpacked data starts with its own "BCFS" header.
            unpacked.get(4..).ok_or(FormatError::Truncated)?.to_vec()
        }
        b"BCFS" => data[4..].to_vec(),
        _ => return Err(FormatError::NotThisFormat),
    };
    let files = read_file_system(&block)?;
    let (_, xml) = files
        .into_iter()
        .find(|(name, _)| name == "score.gpif")
        .ok_or(FormatError::Invalid("no score.gpif in gpx"))?;
    Ok(String::from_utf8_lossy(&xml).into_owned())
}
