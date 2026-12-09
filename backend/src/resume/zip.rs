//! Minimal ZIP writer / reader for DOCX files (deflate via `flate2`).
//! Supports what Word documents need: no encryption, no ZIP64.

use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use std::io::{Read, Write};

const LOCAL_SIG: u32 = 0x0403_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const END_SIG: u32 = 0x0605_4b50;
/// 1980-01-01 in MS-DOS date format.
const DOS_DATE: u16 = 0x0021;

fn put16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Build a ZIP archive from (path, content) entries.
pub fn write(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).expect("writing to memory cannot fail");
        let compressed = encoder.finish().expect("writing to memory cannot fail");
        let crc = crc32fast::hash(data);
        let offset = out.len() as u32;
        let name_bytes = name.as_bytes();

        put32(&mut out, LOCAL_SIG);
        put16(&mut out, 20); // version needed
        put16(&mut out, 0x0800); // UTF-8 names
        put16(&mut out, 8); // deflate
        put16(&mut out, 0); // time
        put16(&mut out, DOS_DATE);
        put32(&mut out, crc);
        put32(&mut out, compressed.len() as u32);
        put32(&mut out, data.len() as u32);
        put16(&mut out, name_bytes.len() as u16);
        put16(&mut out, 0); // extra
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);

        put32(&mut central, CENTRAL_SIG);
        put16(&mut central, 20); // made by
        put16(&mut central, 20); // needed
        put16(&mut central, 0x0800);
        put16(&mut central, 8);
        put16(&mut central, 0);
        put16(&mut central, DOS_DATE);
        put32(&mut central, crc);
        put32(&mut central, compressed.len() as u32);
        put32(&mut central, data.len() as u32);
        put16(&mut central, name_bytes.len() as u16);
        put16(&mut central, 0); // extra
        put16(&mut central, 0); // comment
        put16(&mut central, 0); // disk
        put16(&mut central, 0); // internal attrs
        put32(&mut central, 0); // external attrs
        put32(&mut central, offset);
        central.extend_from_slice(name_bytes);
    }
    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    out.extend_from_slice(&central);
    put32(&mut out, END_SIG);
    put16(&mut out, 0);
    put16(&mut out, 0);
    put16(&mut out, entries.len() as u16);
    put16(&mut out, entries.len() as u16);
    put32(&mut out, central_size);
    put32(&mut out, central_offset);
    put16(&mut out, 0);
    out
}

fn get16(data: &[u8], at: usize) -> Option<u16> {
    data.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn get32(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Read one file from a ZIP archive by path.
pub fn read_file(data: &[u8], wanted: &str) -> Result<Vec<u8>, String> {
    const MAX_UNCOMPRESSED: u64 = 50 * 1024 * 1024;
    let not_zip = || "The file is not a valid DOCX (ZIP) document.".to_string();
    if data.len() < 22 {
        return Err(not_zip());
    }
    let start = data.len().saturating_sub(22 + 65_535);
    let end = (start..=data.len() - 22)
        .rev()
        .find(|&i| get32(data, i) == Some(END_SIG))
        .ok_or_else(not_zip)?;
    let count = get16(data, end + 10).ok_or_else(not_zip)? as usize;
    let mut at = get32(data, end + 16).ok_or_else(not_zip)? as usize;
    for _ in 0..count {
        if get32(data, at) != Some(CENTRAL_SIG) {
            return Err(not_zip());
        }
        let method = get16(data, at + 10).ok_or_else(not_zip)?;
        let compressed = get32(data, at + 20).ok_or_else(not_zip)? as usize;
        let name_len = get16(data, at + 28).ok_or_else(not_zip)? as usize;
        let extra_len = get16(data, at + 30).ok_or_else(not_zip)? as usize;
        let comment_len = get16(data, at + 32).ok_or_else(not_zip)? as usize;
        let local = get32(data, at + 42).ok_or_else(not_zip)? as usize;
        let name = data.get(at + 46..at + 46 + name_len).ok_or_else(not_zip)?;
        at += 46 + name_len + extra_len + comment_len;
        if name != wanted.as_bytes() {
            continue;
        }
        if get32(data, local) != Some(LOCAL_SIG) {
            return Err(not_zip());
        }
        let local_name = get16(data, local + 26).ok_or_else(not_zip)? as usize;
        let local_extra = get16(data, local + 28).ok_or_else(not_zip)? as usize;
        let body_start = local + 30 + local_name + local_extra;
        let body = data.get(body_start..body_start + compressed).ok_or_else(not_zip)?;
        return match method {
            0 => Ok(body.to_vec()),
            8 => {
                let mut out = Vec::new();
                DeflateDecoder::new(body)
                    .take(MAX_UNCOMPRESSED)
                    .read_to_end(&mut out)
                    .map_err(|e| format!("Could not decompress {wanted}: {e}"))?;
                Ok(out)
            }
            other => Err(format!("Unsupported ZIP compression method {other}.")),
        };
    }
    Err(format!("{wanted} was not found in the document."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_files() {
        let zip = write(&[("a.txt", b"hello".to_vec()), ("dir/b.xml", "<x>é</x>".repeat(100).into_bytes())]);
        assert_eq!(&zip[0..4], b"PK\x03\x04");
        assert_eq!(read_file(&zip, "a.txt").unwrap(), b"hello");
        assert_eq!(read_file(&zip, "dir/b.xml").unwrap(), "<x>é</x>".repeat(100).into_bytes());
        assert!(read_file(&zip, "missing").is_err());
        assert!(read_file(b"not a zip at all, definitely not", "a.txt").is_err());
    }
}
