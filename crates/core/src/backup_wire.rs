//! Low-level Protobuf wire codec & gzip helpers for `.tachibk` backups.

use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;

pub(super) const EMPTY_BACKUP: &str = "This backup is empty: it was made from a library with nothing in it";
#[cfg(not(feature = "appstore"))]
pub(super) const NOT_A_BACKUP: &str = "This file isn't a backup. Pick a .tachibk file made by Holo Manga, Mihon, Aniyomi or Tachiyomi";
#[cfg(feature = "appstore")]
pub(super) const NOT_A_BACKUP: &str = "This file isn't a backup. Pick a valid .tachibk library backup file";

pub(super) fn read_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() {
        let b = buf[*pos];
        *pos += 1;
        val |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return Some(val);
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
    None
}

pub(super) fn for_each_field<'a, F: FnMut(u32, u8, u64, &'a [u8])>(buf: &'a [u8], mut f: F) {
    let mut pos = 0usize;
    while pos < buf.len() {
        let Some(tag) = read_varint(buf, &mut pos) else { break };
        let fn_num = (tag >> 3) as u32;
        let wt = (tag & 7) as u8;
        match wt {
            0 => {
                let Some(v) = read_varint(buf, &mut pos) else { break };
                f(fn_num, wt, v, &[]);
            }
            1 => {
                if pos + 8 > buf.len() {
                    break;
                }
                let slice = &buf[pos..pos + 8];
                pos += 8;
                f(fn_num, wt, 0, slice);
            }
            2 => {
                let Some(len) = read_varint(buf, &mut pos) else { break };
                let end = pos.saturating_add(len as usize).min(buf.len());
                let slice = &buf[pos..end];
                pos = end;
                f(fn_num, wt, 0, slice);
            }
            5 => {
                if pos + 4 > buf.len() {
                    break;
                }
                let slice = &buf[pos..pos + 4];
                pos += 4;
                f(fn_num, wt, 0, slice);
            }
            _ => break,
        }
    }
}

/// True when `buf` reads as a whole message from start to end: a picture or a text file
/// renamed to .tachibk falls apart somewhere along the way.
pub(super) fn wire_is_clean(buf: &[u8]) -> bool {
    let mut pos = 0usize;
    while pos < buf.len() {
        let Some(tag) = read_varint(buf, &mut pos) else { return false };
        if tag >> 3 == 0 {
            return false;
        }
        let skip = match tag & 7 {
            0 => {
                if read_varint(buf, &mut pos).is_none() {
                    return false;
                }
                0
            }
            1 => 8,
            2 => match read_varint(buf, &mut pos) {
                Some(len) => len as usize,
                None => return false,
            },
            5 => 4,
            _ => return false,
        };
        match pos.checked_add(skip).filter(|&end| end <= buf.len()) {
            Some(end) => pos = end,
            None => return false,
        }
    }
    true
}

/// Decompresses a `.tachibk` payload (if gzipped) and validates protobuf wire framing.
pub(super) fn decode_tachibk(raw: &[u8]) -> Result<Vec<u8>, String> {
    let zipped = raw.starts_with(&[0x1F, 0x8B]);
    let pb = if zipped {
        let mut dec = GzDecoder::new(raw);
        let mut out = Vec::new();
        dec.read_to_end(&mut out)
            .map_err(|_| "This backup file is damaged or incomplete".to_string())?;
        out
    } else {
        raw.to_vec()
    };
    if pb.is_empty() && zipped {
        return Err(EMPTY_BACKUP.into());
    }
    if pb.is_empty() || !wire_is_clean(&pb) {
        return Err(NOT_A_BACKUP.into());
    }
    Ok(pb)
}

/// Reads a `.tachibk` file and returns its validated protobuf bytes, or `None` if unreadable/invalid.
pub(super) fn read_tachibk_clean(path: &Path) -> Option<Vec<u8>> {
    let raw = std::fs::read(path).ok()?;
    let pb = if raw.starts_with(&[0x1F, 0x8B]) {
        let mut out = Vec::new();
        GzDecoder::new(&raw[..]).read_to_end(&mut out).ok()?;
        out
    } else {
        raw
    };
    wire_is_clean(&pb).then_some(pb)
}

pub(super) fn as_str(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

pub(super) fn le_f32(b: &[u8]) -> f32 {
    f32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

pub(super) fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

pub(super) fn write_tag(out: &mut Vec<u8>, fn_num: u32, wt: u8) {
    write_varint(out, ((fn_num as u64) << 3) | (wt as u64));
}

pub(super) fn write_str(out: &mut Vec<u8>, fn_num: u32, s: &str) {
    if !s.is_empty() {
        write_str_always(out, fn_num, s);
    }
}

/// Like write_str, but an empty string is still written: for fields Mihon requires.
pub(super) fn write_str_always(out: &mut Vec<u8>, fn_num: u32, s: &str) {
    write_tag(out, fn_num, 2);
    write_varint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

pub(super) fn write_bytes(out: &mut Vec<u8>, fn_num: u32, b: &[u8]) {
    write_tag(out, fn_num, 2);
    write_varint(out, b.len() as u64);
    out.extend_from_slice(b);
}

pub(super) fn write_i64(out: &mut Vec<u8>, fn_num: u32, v: i64) {
    if v != 0 {
        write_tag(out, fn_num, 0);
        write_varint(out, v as u64);
    }
}

pub(super) fn write_f32(out: &mut Vec<u8>, fn_num: u32, v: f32) {
    write_tag(out, fn_num, 5);
    out.extend_from_slice(&v.to_le_bytes());
}
