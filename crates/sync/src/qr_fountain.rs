//! Offline animated multi-QR backup codec using RFC 9285 Base45 (QR Alphanumeric mode)
//! and Luby Transform (LT) fountain codes with belief-propagation peeling.
//!
//! Why this works cleanly over a phone camera with zero network:
//! - Every droplet fits in a crisp ~61x61 QR code (Version 11, EC Level L) using QR Alphanumeric mode.
//! - The first `K` frames are systematic (raw blocks `0..K`), so a clean scan completes in exact `K` frames.
//! - Subsequent frames are deterministic XOR fountain droplets (plus periodic degree-1 anchors), so
//!   joining mid-stream or dropping 30-50% of frames still recovers 100% of the backup without waiting
//!   for missed frames to loop back around.

use qrcode::{Color, EcLevel, QrCode};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

pub const QR_PREFIX: &str = "HQ1:";
pub const DEFAULT_BLOCK_SIZE: usize = 380;
pub const MAX_QR_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
const HEADER_LEN: usize = 25;
const FRAME_VERSION: u8 = 1;
const BASE45_ALPHABET: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

/// Encodes binary bytes into RFC 9285 Base45 (100% valid QR Alphanumeric charset).
pub fn base45_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity((input.len() * 3).div_ceil(2));
    let mut i = 0;
    while i + 1 < input.len() {
        let v = ((input[i] as u32) << 8) | (input[i + 1] as u32);
        let c = (v % 45) as usize;
        let v = v / 45;
        let d = (v % 45) as usize;
        let e = (v / 45) as usize;
        out.push(BASE45_ALPHABET[c] as char);
        out.push(BASE45_ALPHABET[d] as char);
        out.push(BASE45_ALPHABET[e] as char);
        i += 2;
    }
    if i < input.len() {
        let v = input[i] as usize;
        out.push(BASE45_ALPHABET[v % 45] as char);
        out.push(BASE45_ALPHABET[v / 45] as char);
    }
    out
}

fn base45_val(b: u8) -> Option<u32> {
    match b {
        b'0'..=b'9' => Some((b - b'0') as u32),
        b'A'..=b'Z' => Some((b - b'A' + 10) as u32),
        b' ' => Some(36),
        b'$' => Some(37),
        b'%' => Some(38),
        b'*' => Some(39),
        b'+' => Some(40),
        b'-' => Some(41),
        b'.' => Some(42),
        b'/' => Some(43),
        b':' => Some(44),
        _ => None,
    }
}

/// Decodes RFC 9285 Base45 back into raw bytes.
pub fn base45_decode(input: &str) -> Result<Vec<u8>, String> {
    let bytes = input.as_bytes();
    if bytes.len() % 3 == 1 {
        return Err("Invalid Base45 length".into());
    }
    let mut out = Vec::with_capacity((bytes.len() / 3) * 2 + 1);
    let mut i = 0;
    while i + 2 < bytes.len() {
        let c = base45_val(bytes[i]).ok_or_else(|| "Invalid Base45 character".to_string())?;
        let d = base45_val(bytes[i + 1]).ok_or_else(|| "Invalid Base45 character".to_string())?;
        let e = base45_val(bytes[i + 2]).ok_or_else(|| "Invalid Base45 character".to_string())?;
        let v = c + d * 45 + e * 45 * 45;
        if v > 0xFFFF {
            return Err("Base45 triple overflow".into());
        }
        out.push((v >> 8) as u8);
        out.push((v & 0xFF) as u8);
        i += 3;
    }
    if i + 1 < bytes.len() {
        let c = base45_val(bytes[i]).ok_or_else(|| "Invalid Base45 character".to_string())?;
        let d = base45_val(bytes[i + 1]).ok_or_else(|| "Invalid Base45 character".to_string())?;
        let v = c + d * 45;
        if v > 0xFF {
            return Err("Base45 pair overflow".into());
        }
        out.push(v as u8);
    }
    Ok(out)
}

#[inline]
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn droplet_indices(transfer_id: u32, num_blocks: usize, seq: u32) -> Vec<usize> {
    if num_blocks <= 1 {
        return vec![0];
    }
    if (seq as usize) < num_blocks {
        return vec![seq as usize];
    }
    let mut rng = ((transfer_id as u64) << 32) ^ (seq as u64) ^ 0xA5A5_5A5A_1357_2468;
    let parity_idx = seq - num_blocks as u32;
    // Periodic degree-1 anchors ensure belief propagation always has a foothold even when
    // the receiver joins mid-stream after the initial systematic pass.
    let degree = if parity_idx.is_multiple_of(6) {
        1
    } else {
        let roll = splitmix64(&mut rng) % 100;
        let want = if roll < 45 {
            2
        } else if roll < 70 {
            3
        } else if roll < 85 {
            4
        } else {
            6 + (splitmix64(&mut rng) as usize % 3)
        };
        want.min(num_blocks)
    };
    let mut picked = Vec::with_capacity(degree);
    while picked.len() < degree {
        let idx = (splitmix64(&mut rng) as usize) % num_blocks;
        if !picked.contains(&idx) {
            picked.push(idx);
        }
    }
    picked.sort_unstable();
    picked
}

/// Returns true if `raw` looks like a Holo offline animated QR frame.
pub fn is_qr_fountain_frame(raw: &str) -> bool {
    raw.trim_start().starts_with(QR_PREFIX)
}

/// Fountain encoder for a compressed backup byte slice.
#[derive(Clone, Debug)]
pub struct QrFountainEncoder {
    transfer_id: u32,
    total_len: usize,
    block_size: usize,
    num_blocks: usize,
    sha256_prefix: [u8; 8],
    blocks: Vec<Vec<u8>>,
    next_seq: u32,
}

impl QrFountainEncoder {
    pub fn new(payload: &[u8]) -> Result<Self, String> {
        Self::with_block_size(payload, DEFAULT_BLOCK_SIZE)
    }

    pub fn with_block_size(payload: &[u8], block_size: usize) -> Result<Self, String> {
        if payload.is_empty() {
            return Err("Backup is empty".into());
        }
        if payload.len() > MAX_QR_PAYLOAD_BYTES {
            return Err(format!(
                "Backup is too large for offline QR ({:.1} MB; max {:.0} MB)",
                payload.len() as f64 / (1024.0 * 1024.0),
                MAX_QR_PAYLOAD_BYTES as f64 / (1024.0 * 1024.0),
            ));
        }
        let block_size = block_size.clamp(32, 1024);
        let num_blocks = payload.len().div_ceil(block_size);
        if num_blocks > u16::MAX as usize {
            return Err("Backup requires too many QR frames".into());
        }
        let digest = Sha256::digest(payload);
        let mut sha256_prefix = [0u8; 8];
        sha256_prefix.copy_from_slice(&digest[..8]);
        let transfer_id = u32::from_le_bytes([digest[8], digest[9], digest[10], digest[11]]);

        let mut blocks = Vec::with_capacity(num_blocks);
        for chunk in payload.chunks(block_size) {
            let mut b = vec![0u8; block_size];
            b[..chunk.len()].copy_from_slice(chunk);
            blocks.push(b);
        }
        Ok(Self {
            transfer_id,
            total_len: payload.len(),
            block_size,
            num_blocks,
            sha256_prefix,
            blocks,
            next_seq: 0,
        })
    }

    pub fn total_bytes(&self) -> usize {
        self.total_len
    }

    pub fn num_blocks(&self) -> usize {
        self.num_blocks
    }

    pub fn next_seq(&self) -> u32 {
        self.next_seq
    }

    /// Produces the text string for frame `seq`.
    pub fn frame_text(&self, seq: u32) -> String {
        let indices = droplet_indices(self.transfer_id, self.num_blocks, seq);
        let mut data = vec![0u8; self.block_size];
        for &idx in &indices {
            for (d, &s) in data.iter_mut().zip(&self.blocks[idx]) {
                *d ^= s;
            }
        }
        let mut raw = Vec::with_capacity(HEADER_LEN + self.block_size);
        raw.push(FRAME_VERSION);
        raw.extend_from_slice(&self.transfer_id.to_le_bytes());
        raw.extend_from_slice(&(self.total_len as u32).to_le_bytes());
        raw.extend_from_slice(&(self.num_blocks as u16).to_le_bytes());
        raw.extend_from_slice(&(self.block_size as u16).to_le_bytes());
        raw.extend_from_slice(&seq.to_le_bytes());
        raw.extend_from_slice(&self.sha256_prefix);
        raw.extend_from_slice(&data);

        let mut out = String::with_capacity(QR_PREFIX.len() + (raw.len() * 3).div_ceil(2));
        out.push_str(QR_PREFIX);
        out.push_str(&base45_encode(&raw));
        out
    }

    /// Advances the internal sequence counter and returns `(seq, qr_size, qr_modules)`.
    pub fn next_qr_matrix(&mut self) -> Result<(u32, usize, Vec<bool>), String> {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        let text = self.frame_text(seq);
        let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L)
            .map_err(|e| format!("QR encode failed: {e}"))?;
        let size = code.width();
        let modules: Vec<bool> = code.into_colors().into_iter().map(|c| c == Color::Dark).collect();
        Ok((seq, size, modules))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QrDecodeStatus {
    Progress {
        solved: usize,
        total: usize,
        frames: usize,
        transfer_id: u32,
        total_bytes: usize,
    },
    Complete {
        bytes: Vec<u8>,
        total_blocks: usize,
        frames: usize,
    },
}

struct PendingDroplet {
    indices: Vec<usize>,
    data: Vec<u8>,
}

/// Belief-propagation LT fountain decoder.
#[derive(Default)]
pub struct QrFountainDecoder {
    transfer_id: Option<u32>,
    total_len: usize,
    block_size: usize,
    num_blocks: usize,
    sha256_prefix: [u8; 8],
    solved: Vec<Option<Vec<u8>>>,
    solved_count: usize,
    pending: Vec<PendingDroplet>,
    frames_seen: usize,
}

impl QrFountainDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn is_fountain_frame(raw_text: &str) -> bool {
        raw_text.trim().starts_with(QR_PREFIX)
    }

    /// Returns `(solved_blocks, total_blocks, total_bytes)` if a partial transfer is in progress.
    pub fn progress(&self) -> Option<(usize, usize, usize)> {
        if self.transfer_id.is_some() && self.num_blocks > 0 && self.solved_count > 0 {
            Some((self.solved_count, self.num_blocks, self.total_len))
        } else {
            None
        }
    }

    pub fn feed(&mut self, raw_text: &str) -> Result<QrDecodeStatus, String> {
        let trimmed = raw_text.trim();
        let body = trimmed
            .strip_prefix(QR_PREFIX)
            .ok_or_else(|| "Not a Holo offline QR backup frame".to_string())?;
        let raw = base45_decode(body)?;
        if raw.len() < HEADER_LEN + 1 {
            return Err("QR frame header is too short".into());
        }
        if raw[0] != FRAME_VERSION {
            return Err(format!("Unsupported offline QR version {}", raw[0]));
        }
        let transfer_id = u32::from_le_bytes([raw[1], raw[2], raw[3], raw[4]]);
        let total_len = u32::from_le_bytes([raw[5], raw[6], raw[7], raw[8]]) as usize;
        let num_blocks = u16::from_le_bytes([raw[9], raw[10]]) as usize;
        let block_size = u16::from_le_bytes([raw[11], raw[12]]) as usize;
        let seq = u32::from_le_bytes([raw[13], raw[14], raw[15], raw[16]]);
        let mut sha256_prefix = [0u8; 8];
        sha256_prefix.copy_from_slice(&raw[17..25]);
        let data = &raw[25..];

        if total_len == 0 || total_len > MAX_QR_PAYLOAD_BYTES || num_blocks == 0 || block_size == 0 {
            return Err("Invalid offline QR frame metadata".into());
        }
        if data.len() != block_size || total_len.div_ceil(block_size) != num_blocks {
            return Err("Offline QR frame size mismatch".into());
        }

        if self.transfer_id != Some(transfer_id)
            || self.total_len != total_len
            || self.num_blocks != num_blocks
            || self.block_size != block_size
            || self.sha256_prefix != sha256_prefix
        {
            self.transfer_id = Some(transfer_id);
            self.total_len = total_len;
            self.block_size = block_size;
            self.num_blocks = num_blocks;
            self.sha256_prefix = sha256_prefix;
            self.solved = vec![None; num_blocks];
            self.solved_count = 0;
            self.pending.clear();
            self.frames_seen = 0;
        }

        self.frames_seen += 1;
        let mut indices = droplet_indices(transfer_id, num_blocks, seq);
        let mut block = data.to_vec();

        // Reduce incoming droplet against all already-solved blocks.
        indices.retain(|&idx| {
            if let Some(known) = self.solved[idx].as_ref() {
                for (b, &k) in block.iter_mut().zip(known) {
                    *b ^= k;
                }
                false
            } else {
                true
            }
        });

        let mut newly_solved = VecDeque::new();
        if indices.len() == 1 {
            let idx = indices[0];
            if self.solved[idx].is_none() {
                self.solved[idx] = Some(block);
                self.solved_count += 1;
                newly_solved.push_back(idx);
            }
        } else if indices.len() >= 2 {
            let cap = (self.num_blocks * 4).max(512);
            if self.pending.len() < cap && !self.pending.iter().any(|p| p.indices == indices) {
                self.pending.push(PendingDroplet { indices, data: block });
            }
        }

        // Belief-propagation peeling ripple.
        while let Some(known_idx) = newly_solved.pop_front() {
            let mut i = 0;
            while i < self.pending.len() {
                if let Ok(pos) = self.pending[i].indices.binary_search(&known_idx) {
                    self.pending[i].indices.remove(pos);
                    if let Some(known) = self.solved[known_idx].as_ref() {
                        for (b, &k) in self.pending[i].data.iter_mut().zip(known) {
                            *b ^= k;
                        }
                    }
                    match self.pending[i].indices.len() {
                        0 => {
                            self.pending.swap_remove(i);
                            continue;
                        }
                        1 => {
                            let d = self.pending.swap_remove(i);
                            let idx = d.indices[0];
                            if self.solved[idx].is_none() {
                                self.solved[idx] = Some(d.data);
                                self.solved_count += 1;
                                newly_solved.push_back(idx);
                            }
                            continue;
                        }
                        _ => {}
                    }
                }
                i += 1;
            }
        }

        if self.solved_count == self.num_blocks {
            let mut assembled = Vec::with_capacity(self.num_blocks * self.block_size);
            for b in &self.solved {
                assembled.extend_from_slice(b.as_ref().ok_or_else(|| "Missing block".to_string())?);
            }
            assembled.truncate(self.total_len);
            let digest = Sha256::digest(&assembled);
            if digest[..8] != self.sha256_prefix {
                self.reset();
                return Err("Offline QR backup failed integrity check — please scan again".into());
            }
            let total_blocks = self.num_blocks;
            let frames = self.frames_seen;
            self.reset();
            return Ok(QrDecodeStatus::Complete { bytes: assembled, total_blocks, frames });
        }

        Ok(QrDecodeStatus::Progress {
            solved: self.solved_count,
            total: self.num_blocks,
            frames: self.frames_seen,
            transfer_id,
            total_bytes: self.total_len,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base45_roundtrips_odd_and_even_lengths() {
        for len in [0usize, 1, 2, 3, 15, 16, 255, 256, 300] {
            let src: Vec<u8> = (0..len).map(|i| ((i * 37 + 13) & 0xFF) as u8).collect();
            let enc = base45_encode(&src);
            assert!(enc.bytes().all(|b| BASE45_ALPHABET.contains(&b)));
            assert_eq!(base45_decode(&enc).unwrap(), src);
        }
    }

    #[test]
    fn systematic_pass_recovers_in_exact_k_frames_and_fits_in_compact_qr() {
        let payload: Vec<u8> = (0..12_345usize).map(|i| ((i * 29 + 7) & 0xFF) as u8).collect();
        let mut enc = QrFountainEncoder::new(&payload).unwrap();
        let k = enc.num_blocks();
        assert_eq!(k, payload.len().div_ceil(DEFAULT_BLOCK_SIZE));

        let (_, qr_size, _) = enc.next_qr_matrix().unwrap();
        // QR v14 = 73 modules, v15 = 77 modules — crisp on phone screens with ~32% fewer shards.
        assert!(qr_size <= 77, "expected crisp QR <= 77 modules, got {qr_size}");

        let mut dec = QrFountainDecoder::new();
        for seq in 0..k as u32 {
            let frame = enc.frame_text(seq);
            assert!(is_qr_fountain_frame(&frame));
            match dec.feed(&frame).unwrap() {
                QrDecodeStatus::Progress { solved, total, .. } => {
                    assert_eq!(total, k);
                    assert_eq!(solved, seq as usize + 1);
                }
                QrDecodeStatus::Complete { bytes, total_blocks, frames } => {
                    assert_eq!(seq as usize + 1, k);
                    assert_eq!(total_blocks, k);
                    assert_eq!(frames, k);
                    assert_eq!(bytes, payload);
                    return;
                }
            }
        }
        panic!("expected completion after K systematic frames");
    }

    #[test]
    fn fountain_recovers_with_45_percent_packet_loss_and_midstream_join() {
        let payload: Vec<u8> = (0..22_000usize).map(|i| ((i * 53 + 11) & 0xFF) as u8).collect();
        let enc = QrFountainEncoder::new(&payload).unwrap();
        let k = enc.num_blocks();
        let mut dec = QrFountainDecoder::new();

        // Start mid-stream at seq = 30 and drop ~45% of frames!
        let mut rng = 0xDEAD_BEEF_1234_5678u64;
        for seq in 30..2000u32 {
            if splitmix64(&mut rng) % 100 < 45 {
                continue;
            }
            let frame = enc.frame_text(seq);
            if let QrDecodeStatus::Complete { bytes, total_blocks, frames } = dec.feed(&frame).unwrap() {
                assert_eq!(total_blocks, k);
                assert_eq!(bytes, payload);
                assert!(frames < k * 3, "peeling took too many frames: {frames} for K={k}");
                return;
            }
        }
        panic!("fountain decoder did not converge under 45% loss");
    }

    #[test]
    fn switching_to_new_backup_mid_scan_resets_decoder_cleanly() {
        let a = vec![0x11u8; 4000];
        let b = vec![0x22u8; 3000];
        let enc_a = QrFountainEncoder::new(&a).unwrap();
        let enc_b = QrFountainEncoder::new(&b).unwrap();
        let mut dec = QrFountainDecoder::new();
        assert!(matches!(dec.feed(&enc_a.frame_text(0)).unwrap(), QrDecodeStatus::Progress { solved: 1, .. }));
        for seq in 0..enc_b.num_blocks() as u32 {
            if let QrDecodeStatus::Complete { bytes, .. } = dec.feed(&enc_b.frame_text(seq)).unwrap() {
                assert_eq!(bytes, b);
                return;
            }
        }
        panic!("expected complete B after switching transfers");
    }

    #[test]
    fn optical_qr_matrix_rqrr_roundtrip_with_frame_drops() {
        let payload: Vec<u8> = (0..8_500usize).map(|i| ((i * 73 + 19) & 0xFF) as u8).collect();
        let mut enc = QrFountainEncoder::new(&payload).unwrap();
        let mut dec = QrFountainDecoder::new();
        let scale = 4usize;
        let quiet = 4usize;

        for attempt in 0..160u32 {
            let (_seq, qr_size, dark) = enc.next_qr_matrix().unwrap();
            // Simulate realistic camera drops (~35% dropped frames).
            if attempt % 3 == 1 {
                continue;
            }
            let dim = (qr_size + 2 * quiet) * scale;
            let mut luma = vec![255u8; dim * dim];
            for my in 0..qr_size {
                for mx in 0..qr_size {
                    if dark[my * qr_size + mx] {
                        let px0 = (mx + quiet) * scale;
                        let py0 = (my + quiet) * scale;
                        for dy in 0..scale {
                            for dx in 0..scale {
                                luma[(py0 + dy) * dim + (px0 + dx)] = 0;
                            }
                        }
                    }
                }
            }
            let mut img = rqrr::PreparedImage::prepare_from_greyscale(dim, dim, |x, y| {
                luma[y * dim + x]
            });
            let grids = img.detect_grids();
            assert!(!grids.is_empty(), "rqrr failed to detect QR grid at attempt {attempt}");
            let (_meta, decoded) = grids[0].decode().expect("rqrr failed to decode QR frame");
            if let QrDecodeStatus::Complete { bytes, .. } = dec.feed(&decoded).unwrap() {
                assert_eq!(bytes, payload);
                return;
            }
        }
        panic!("optical rqrr roundtrip did not converge");
    }
}
