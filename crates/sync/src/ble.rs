//! Secure Bluetooth Low Energy (BLE) Nearby Transfer protocol (`HBL1`).
//!
//! Works across Android, iOS, macOS, Windows, and Linux using standard unbonded BLE GATT
//! (`WRITE_WITHOUT_RESPONSE` + `NOTIFY`), with zero Wi-Fi, zero cables, and zero USB debugging:
//!
//! 1. **Explicit consent**: Advertising & scanning run only while the Nearby Transfer modal is open.
//! 2. **MITM-proof key agreement**: Ephemeral Ed25519 Diffie-Hellman (via `spake2`) derives a
//!    transcript-bound 6-digit Short Authentication String (SAS, e.g. `482 917`) shown on BOTH
//!    devices. Zero library bytes are sent until the receiver verifies the code and taps Accept,
//!    returning an HMAC-authenticated `ACCEPT` token.
//! 3. **End-to-end AEAD encryption**: The gzipped `LanTransferPayload` is sealed with
//!    `XChaCha20-Poly1305` (24-byte CSPRNG nonce, transcript hash as AAD).
//! 4. **Reliable windowed chunking**: Transfers over any BLE MTU (20–512 B) in 8-chunk sliding
//!    windows with cumulative `DATA_ACK`s, retransmission on timeout, and bounded size limits.

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::lan::LanTransferPayload;

/// Custom 128-bit GATT Service UUID (`"holomanga-nearby"` in ASCII).
pub const BLE_SERVICE_UUID: &str = "686f6c6f-6d61-6e67-612d-6e6561726279";
/// Central → Peripheral write characteristic (`"holomanga-nearrx"`).
pub const BLE_RX_CHAR_UUID: &str = "686f6c6f-6d61-6e67-612d-6e6561727278";
/// Peripheral → Central notify characteristic (`"holomanga-neartx"`).
pub const BLE_TX_CHAR_UUID: &str = "686f6c6f-6d61-6e67-612d-6e6561727478";

const BLE_MAGIC: &[u8; 4] = b"HBL1";
const SPAKE_MSG_LEN: usize = 33;
const BLE_DH_CONTEXT: &[u8] = b"holo-ble-v1-ecdh";
const BLE_SENDER_ID: &[u8] = b"holo-ble-v1:sender";
const BLE_RECEIVER_ID: &[u8] = b"holo-ble-v1:receiver";

const DOMAIN_TRANSCRIPT: &[u8] = b"holo-ble-v1:transcript";
const DOMAIN_SAS: &[u8] = b"holo-ble-v1:sas";
const DOMAIN_ACCEPT: &[u8] = b"holo-ble-v1:accept";
const DOMAIN_DATA_KEY: &[u8] = b"holo-ble-v1:data-key";
const DOMAIN_ACK: &[u8] = b"holo-ble-v1:ack";
const DOMAIN_WIFI_TOKEN: &[u8] = b"holo-ble-v1:wifi-token";
const DOMAIN_WIFI_HINT_AAD: &[u8] = b"holo-ble-v1:wifi-hint";
const WIFI_UPGRADE_MAGIC: &[u8; 4] = b"HBLW";
const WIFI_CONNECT_TIMEOUT: Duration = Duration::from_millis(2000);
const WIFI_IO_TIMEOUT: Duration = Duration::from_secs(15);
const WIFI_LISTEN_TIMEOUT: Duration = Duration::from_secs(20);
const WIFI_CHUNK_BYTES: usize = 32 * 1024;

/// Maximum encrypted BLE payload size (16 MiB) and decompressed JSON cap (64 MiB).
pub const MAX_BLE_BODY: usize = 16 << 20;
const MAX_BLE_DECOMPRESSED: u64 = 64 << 20;
/// When transferring over BLE GATT (not Wi-Fi) and the gzipped full snapshot exceeds this,
/// automatically trim bulky unread chapters & synopses while preserving 100% of titles,
/// reading/watching progress, trackers, categories, and repos.
const BLE_COMPACT_THRESHOLD: usize = 32 * 1024;
const MAX_CTRL_MSG: usize = 4096;
const MAX_NAME_LEN: usize = 48;
/// Pipelined sliding window size (`in_flight` chunks) and receiver ACK cadence.
/// Keeping 32 chunks in flight while ACKing every 8 saturates BLE 2M PHY without stop-and-wait stalls.
pub const BLE_WINDOW_CHUNKS: u32 = 32;
pub const BLE_ACK_EVERY: u32 = 8;
const RETRANSMIT_MS: u64 = 600;
const NACK_COOLDOWN_MS: u64 = 300;
const MAX_RETRIES: u8 = 12;

const MSG_HELLO_A: u8 = 0x01;
const MSG_HELLO_B: u8 = 0x02;
const MSG_ACCEPT: u8 = 0x03;
const MSG_DECLINE: u8 = 0x04;
const MSG_DATA_START: u8 = 0x05;
const MSG_DATA_CHUNK: u8 = 0x06;
const MSG_DATA_ACK: u8 = 0x07;
const MSG_FINAL_ACK: u8 = 0x08;

/// A nearby Holo Manga device discovered via BLE scanning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlePeer {
    pub id: String,
    pub name: String,
    pub rssi: i32,
}

/// Which transport is carrying the encrypted payload after BLE discovery & SAS verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BleTransport {
    Wifi,
    Bluetooth,
}

/// Async progress/completion events from the automatic Wi-Fi fast-path upgrade thread.
#[derive(Debug)]
pub enum BleWifiEvent {
    Progress { done_bytes: usize, total_bytes: usize },
    SentOverWifi { titles: usize, peer_name: String },
    ReceivedOverWifi(LanTransferPayload),
    FallbackToBle,
}

/// Owns the cancel flag and event channel for an active Wi-Fi upgrade listener or sender thread.
/// Dropping cancels the background thread promptly.
pub struct BleWifiHandle {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<BleWifiEvent>,
}

impl BleWifiHandle {
    /// Creates a handle backed by a caller-provided event receiver (for unit tests).
    #[doc(hidden)]
    pub fn from_receiver(rx: mpsc::Receiver<BleWifiEvent>) -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            rx,
        }
    }

    pub fn try_recv(&self) -> Option<BleWifiEvent> {
        self.rx.try_recv().ok()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for BleWifiHandle {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Zeroize, ZeroizeOnDrop)]
struct BleKeys {
    transcript_hash: [u8; 32],
    #[zeroize(skip)]
    sas: String,
    accept_mac: [u8; 32],
    data_key: [u8; 32],
    ack_mac: [u8; 32],
    wifi_token: [u8; 16],
}

fn sanitize_name(name: &str) -> String {
    let clean: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_LEN)
        .collect();
    if clean.is_empty() { "Holo Manga".into() } else { clean }
}

fn compute_transcript_hash(
    msg_a: &[u8],
    msg_b: &[u8],
    sender_name: &str,
    receiver_name: &str,
    title_count: u32,
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(DOMAIN_TRANSCRIPT);
    h.update(msg_a);
    h.update(msg_b);
    let sn = sender_name.as_bytes();
    let rn = receiver_name.as_bytes();
    h.update((sn.len() as u16).to_be_bytes());
    h.update(sn);
    h.update((rn.len() as u16).to_be_bytes());
    h.update(rn);
    h.update(title_count.to_be_bytes());
    h.finalize().into()
}

fn hmac_domain(shared: &[u8], domain: &[u8], transcript_hash: &[u8; 32]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(shared).expect("HMAC accepts any key size");
    mac.update(domain);
    mac.update(transcript_hash);
    mac.finalize().into_bytes().into()
}

fn derive_ble_keys(
    mut shared: Vec<u8>,
    msg_a: &[u8],
    msg_b: &[u8],
    sender_name: &str,
    receiver_name: &str,
    title_count: u32,
) -> BleKeys {
    let th = compute_transcript_hash(msg_a, msg_b, sender_name, receiver_name, title_count);
    let sas_raw = hmac_domain(&shared, DOMAIN_SAS, &th);
    let code = u32::from_be_bytes([sas_raw[0], sas_raw[1], sas_raw[2], sas_raw[3]]) % 1_000_000;
    let sas = format!("{:03} {:03}", code / 1000, code % 1000);
    let wifi_full = hmac_domain(&shared, DOMAIN_WIFI_TOKEN, &th);
    let mut wifi_token = [0u8; 16];
    wifi_token.copy_from_slice(&wifi_full[..16]);
    let keys = BleKeys {
        transcript_hash: th,
        sas,
        accept_mac: hmac_domain(&shared, DOMAIN_ACCEPT, &th),
        data_key: hmac_domain(&shared, DOMAIN_DATA_KEY, &th),
        ack_mac: hmac_domain(&shared, DOMAIN_ACK, &th),
        wifi_token,
    };
    shared.zeroize();
    keys
}

/// Produces a slim BLE-optimized copy of `payload` that keeps 100% of library titles,
/// reading/watching progress (read & in-progress chapters), trackers, categories, repos,
/// and sync settings while omitting unread chapter rows and long synopsis descriptions.
pub fn compact_payload_for_ble(payload: &LanTransferPayload) -> LanTransferPayload {
    let mut out = payload.clone();
    out.snapshot.manga.retain(|m| m.in_library || m.is_private);
    for m in &mut out.snapshot.manga {
        m.description.clear();
        m.author.clear();
        m.artist.clear();
        m.genre.clear();
        m.chapters.retain(|c| {
            c.read || c.last_page_read > 0 || c.position_ms > 0 || c.last_read_ms > 0
        });
        for c in &mut m.chapters {
            c.scanlator.clear();
            c.date_fetch = 0;
        }
    }
    out
}

fn seal_ble_payload(keys: &BleKeys, payload: &LanTransferPayload) -> Result<Vec<u8>, String> {
    let raw = serde_json::to_vec(payload).map_err(|e| format!("json serialize: {e}"))?;
    let mut gz = GzEncoder::new(Vec::new(), Compression::best());
    gz.write_all(&raw).map_err(|e| format!("gzip encode: {e}"))?;
    let compressed = gz.finish().map_err(|e| format!("gzip finish: {e}"))?;

    let mut nonce = [0u8; 24];
    getrandom::getrandom(&mut nonce).map_err(|e| format!("csprng: {e}"))?;
    let cipher = XChaCha20Poly1305::new((&keys.data_key).into());
    let ct = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload { msg: &compressed, aad: &keys.transcript_hash },
        )
        .map_err(|_| "BLE transfer encryption failed".to_string())?;

    let mut frame = Vec::with_capacity(24 + ct.len());
    frame.extend_from_slice(&nonce);
    frame.extend_from_slice(&ct);
    if frame.len() > MAX_BLE_BODY {
        return Err("Library snapshot exceeds 16 MB Bluetooth transfer limit".into());
    }
    Ok(frame)
}

fn open_ble_payload(keys: &BleKeys, frame: &[u8]) -> Result<LanTransferPayload, String> {
    if frame.len() < 24 + 16 {
        return Err("Truncated Bluetooth transfer frame".into());
    }
    let (nonce, ct) = frame.split_at(24);
    let cipher = XChaCha20Poly1305::new((&keys.data_key).into());
    let mut compressed = cipher
        .decrypt(
            XNonce::from_slice(nonce),
            Payload { msg: ct, aad: &keys.transcript_hash },
        )
        .map_err(|_| "Bluetooth transfer authentication failed".to_string())?;

    let mut raw = Vec::new();
    let res = {
        let mut limited = GzDecoder::new(compressed.as_slice()).take(MAX_BLE_DECOMPRESSED + 1);
        limited.read_to_end(&mut raw)
    };
    compressed.zeroize();
    if let Err(e) = res {
        raw.zeroize();
        return Err(format!("Corrupted Bluetooth gzip data: {e}"));
    }
    if (raw.len() as u64) > MAX_BLE_DECOMPRESSED {
        raw.zeroize();
        return Err("Decompressed Bluetooth transfer exceeds size limit".into());
    }
    let decoded = serde_json::from_slice(&raw).map_err(|e| format!("Invalid transfer payload: {e}"));
    raw.zeroize();
    decoded
}

fn wifi_hint_aad(transcript_hash: &[u8; 32]) -> Vec<u8> {
    let mut aad = Vec::with_capacity(DOMAIN_WIFI_HINT_AAD.len() + 32);
    aad.extend_from_slice(DOMAIN_WIFI_HINT_AAD);
    aad.extend_from_slice(transcript_hash);
    aad
}

/// Encrypts `(port, ips)` with the BLE session's `data_key` so passive BLE sniffers never see LAN IPs.
fn seal_wifi_hint(keys: &BleKeys, port: u16, ips: &[String]) -> Option<Vec<u8>> {
    if port == 0 || ips.is_empty() {
        return None;
    }
    let mut plain = Vec::new();
    plain.extend_from_slice(&port.to_be_bytes());
    let limited: Vec<&str> = ips.iter().map(|s| s.as_str()).filter(|s| s.len() <= 45).take(6).collect();
    if limited.is_empty() {
        return None;
    }
    plain.push(limited.len() as u8);
    for ip in limited {
        let b = ip.as_bytes();
        plain.push(b.len() as u8);
        plain.extend_from_slice(b);
    }
    let mut nonce = [0u8; 24];
    getrandom::getrandom(&mut nonce).ok()?;
    let aad = wifi_hint_aad(&keys.transcript_hash);
    let cipher = XChaCha20Poly1305::new((&keys.data_key).into());
    let ct = cipher
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: &plain, aad: &aad })
        .ok()?;
    let mut out = Vec::with_capacity(1 + 24 + ct.len());
    out.push(0x01);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Some(out)
}

fn open_wifi_hint(keys: &BleKeys, extra: &[u8]) -> Option<(u16, Vec<String>)> {
    if extra.len() < 1 + 24 + 16 || extra[0] != 0x01 {
        return None;
    }
    let nonce = &extra[1..25];
    let ct = &extra[25..];
    let aad = wifi_hint_aad(&keys.transcript_hash);
    let cipher = XChaCha20Poly1305::new((&keys.data_key).into());
    let plain = cipher
        .decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad: &aad })
        .ok()?;
    if plain.len() < 3 {
        return None;
    }
    let port = u16::from_be_bytes([plain[0], plain[1]]);
    let count = plain[2] as usize;
    let mut off = 3usize;
    let mut ips = Vec::with_capacity(count);
    for _ in 0..count {
        if off >= plain.len() {
            return None;
        }
        let n = plain[off] as usize;
        off += 1;
        if off + n > plain.len() {
            return None;
        }
        if let Ok(s) = std::str::from_utf8(&plain[off..off + n]) {
            ips.push(s.to_string());
        }
        off += n;
    }
    if port == 0 || ips.is_empty() { None } else { Some((port, ips)) }
}

fn open_ble_payload_parts(data_key: &[u8; 32], transcript_hash: &[u8; 32], frame: &[u8]) -> Result<LanTransferPayload, String> {
    if frame.len() < 24 + 16 {
        return Err("Truncated transfer frame".into());
    }
    let (nonce, ct) = frame.split_at(24);
    let cipher = XChaCha20Poly1305::new(data_key.into());
    let mut compressed = cipher
        .decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad: transcript_hash })
        .map_err(|_| "Transfer authentication failed".to_string())?;
    let mut raw = Vec::new();
    let res = {
        let mut limited = GzDecoder::new(compressed.as_slice()).take(MAX_BLE_DECOMPRESSED + 1);
        limited.read_to_end(&mut raw)
    };
    compressed.zeroize();
    if let Err(e) = res {
        raw.zeroize();
        return Err(format!("Corrupted gzip data: {e}"));
    }
    if (raw.len() as u64) > MAX_BLE_DECOMPRESSED {
        raw.zeroize();
        return Err("Decompressed transfer exceeds size limit".into());
    }
    let decoded = serde_json::from_slice(&raw).map_err(|e| format!("Invalid transfer payload: {e}"));
    raw.zeroize();
    decoded
}

fn spawn_wifi_listener(
    ips: Vec<String>,
    wifi_token: [u8; 16],
    data_key: [u8; 32],
    transcript_hash: [u8; 32],
    ack_mac: [u8; 32],
) -> Option<(u16, Vec<String>, BleWifiHandle)> {
    if ips.is_empty() {
        return None;
    }
    let listener = TcpListener::bind("0.0.0.0:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    let _ = listener.set_nonblocking(true);
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_bg = cancel.clone();
    let (tx, rx) = mpsc::channel();

    let _ = std::thread::Builder::new().name("holo-ble-wifi-rx".into()).spawn(move || {
        let deadline = Instant::now() + WIFI_LISTEN_TIMEOUT;
        while !cancel_bg.load(Ordering::Relaxed) && Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_nodelay(true);
                    // Short timeout for the immediate 24-byte HBLW+token header so losing parallel dials never stall the listener.
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
                    let _ = stream.set_write_timeout(Some(WIFI_IO_TIMEOUT));
                    let mut hdr = [0u8; 24];
                    if stream.read_exact(&mut hdr).is_err() {
                        continue;
                    }
                    if &hdr[0..4] != WIFI_UPGRADE_MAGIC || !bool::from(hdr[4..20].ct_eq(&wifi_token)) {
                        // Reject unauthorized LAN probes without aborting the session.
                        continue;
                    }
                    let _ = stream.set_read_timeout(Some(WIFI_IO_TIMEOUT));
                    let total_bytes = u32::from_be_bytes([hdr[20], hdr[21], hdr[22], hdr[23]]) as usize;
                    if !(40..=MAX_BLE_BODY).contains(&total_bytes) {
                        continue;
                    }
                    let mut frame = vec![0u8; total_bytes];
                    let mut got = 0usize;
                    let mut read_ok = true;
                    let _ = tx.send(BleWifiEvent::Progress { done_bytes: 0, total_bytes });
                    while got < total_bytes {
                        if cancel_bg.load(Ordering::Relaxed) {
                            read_ok = false;
                            break;
                        }
                        let end = (got + WIFI_CHUNK_BYTES).min(total_bytes);
                        match stream.read(&mut frame[got..end]) {
                            Ok(0) => {
                                read_ok = false;
                                break;
                            }
                            Ok(n) => {
                                got += n;
                                let _ = tx.send(BleWifiEvent::Progress { done_bytes: got, total_bytes });
                            }
                            Err(_) => {
                                read_ok = false;
                                break;
                            }
                        }
                    }
                    if !read_ok {
                        frame.zeroize();
                        continue;
                    }
                    let res = open_ble_payload_parts(&data_key, &transcript_hash, &frame);
                    frame.zeroize();
                    if let Ok(payload) = res {
                        let mut fin = [0u8; 33];
                        fin[0] = 0x00;
                        fin[1..].copy_from_slice(&ack_mac);
                        let _ = stream.write_all(&fin);
                        let _ = stream.flush();
                        // Graceful half-close + brief drain so the sender is guaranteed to read
                        // the 33-byte cryptographic ACK before we close the TCP socket.
                        let _ = stream.shutdown(std::net::Shutdown::Write);
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
                        let _ = stream.read(&mut [0u8; 1]);
                        let _ = tx.send(BleWifiEvent::ReceivedOverWifi(payload));
                        return;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
    });

    Some((port, ips, BleWifiHandle { cancel, rx }))
}

fn spawn_wifi_sender(
    ips: Vec<String>,
    port: u16,
    wifi_token: [u8; 16],
    ack_mac: [u8; 32],
    titles: usize,
    peer_name: String,
    frame: Vec<u8>,
) -> BleWifiHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_bg = cancel.clone();
    let (tx, rx) = mpsc::channel();

    let _ = std::thread::Builder::new().name("holo-ble-wifi-tx".into()).spawn(move || {
        // Race all advertised LAN IPs in parallel so the reachable Wi-Fi IP connects in < 5ms.
        let (conn_tx, conn_rx) = mpsc::channel::<TcpStream>();
        let mut launched = 0usize;
        for ip_str in ips {
            let Ok(ip) = ip_str.parse::<IpAddr>() else { continue };
            let addr = SocketAddr::new(ip, port);
            let ctx = conn_tx.clone();
            launched += 1;
            let _ = std::thread::Builder::new().name("holo-ble-wifi-dial".into()).spawn(move || {
                if let Ok(s) = TcpStream::connect_timeout(&addr, WIFI_CONNECT_TIMEOUT) {
                    let _ = ctx.send(s);
                }
            });
        }
        drop(conn_tx);
        let stream = if launched > 0 {
            conn_rx.recv_timeout(WIFI_CONNECT_TIMEOUT + Duration::from_millis(100)).ok()
        } else {
            None
        };
        // Drop the receiver immediately so losing parallel dials close their TCP sockets right away.
        drop(conn_rx);
        let Some(mut stream) = stream else {
            if !cancel_bg.load(Ordering::Relaxed) {
                let _ = tx.send(BleWifiEvent::FallbackToBle);
            }
            return;
        };
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(WIFI_IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(WIFI_IO_TIMEOUT));

        let total_bytes = frame.len();
        let mut hdr = [0u8; 24];
        hdr[0..4].copy_from_slice(WIFI_UPGRADE_MAGIC);
        hdr[4..20].copy_from_slice(&wifi_token);
        hdr[20..24].copy_from_slice(&(total_bytes as u32).to_be_bytes());
        if stream.write_all(&hdr).is_err() {
            if !cancel_bg.load(Ordering::Relaxed) {
                let _ = tx.send(BleWifiEvent::FallbackToBle);
            }
            return;
        }
        let mut sent = 0usize;
        while sent < total_bytes {
            if cancel_bg.load(Ordering::Relaxed) {
                return;
            }
            let end = (sent + WIFI_CHUNK_BYTES).min(total_bytes);
            if stream.write_all(&frame[sent..end]).is_err() {
                if !cancel_bg.load(Ordering::Relaxed) {
                    let _ = tx.send(BleWifiEvent::FallbackToBle);
                }
                return;
            }
            sent = end;
            let _ = tx.send(BleWifiEvent::Progress { done_bytes: sent, total_bytes });
        }
        let _ = stream.flush();

        let mut fin = [0u8; 33];
        if stream.read_exact(&mut fin).is_ok()
            && fin[0] == 0x00
            && bool::from(fin[1..33].ct_eq(&ack_mac))
        {
            let _ = stream.shutdown(std::net::Shutdown::Both);
            let _ = tx.send(BleWifiEvent::SentOverWifi { titles, peer_name });
        } else if !cancel_bg.load(Ordering::Relaxed) {
            let _ = tx.send(BleWifiEvent::FallbackToBle);
        }
    });

    BleWifiHandle { cancel, rx }
}

/// Effective ATT packet payload budget for a negotiated BLE MTU (ATT overhead = 3 bytes).
pub fn effective_att_payload(mtu: usize) -> usize {
    mtu.saturating_sub(3).clamp(20, 509)
}

/// Splits a control message into 1..N ATT packets: `[msg_type, frag_idx, frag_total, body...]`.
fn fragment_control(msg_type: u8, body: &[u8], att_payload: usize) -> Vec<Vec<u8>> {
    let max_part = att_payload.saturating_sub(3).max(1);
    let total = body.len().div_ceil(max_part).max(1);
    debug_assert!(total <= 255);
    let mut out = Vec::with_capacity(total);
    for idx in 0..total {
        let start = idx * max_part;
        let end = ((idx + 1) * max_part).min(body.len());
        let mut pkt = Vec::with_capacity(3 + (end - start));
        pkt.push(msg_type);
        pkt.push(idx as u8);
        pkt.push(total as u8);
        pkt.extend_from_slice(&body[start..end]);
        out.push(pkt);
    }
    out
}

#[derive(Default)]
struct ControlReassembler {
    msg_type: u8,
    expected_idx: u8,
    total: u8,
    buf: Vec<u8>,
}

impl ControlReassembler {
    fn reset(&mut self) {
        self.msg_type = 0;
        self.expected_idx = 0;
        self.total = 0;
        self.buf.clear();
    }

    /// Feeds one control ATT packet. Returns `Some((msg_type, full_body))` once complete.
    fn feed(&mut self, pkt: &[u8]) -> Result<Option<(u8, Vec<u8>)>, String> {
        if pkt.len() < 3 {
            return Err("Malformed BLE control packet".into());
        }
        let msg_type = pkt[0];
        let idx = pkt[1];
        let total = pkt[2];
        if total == 0 {
            return Err("Invalid BLE fragment count".into());
        }
        if idx == 0 {
            self.reset();
            self.msg_type = msg_type;
            self.total = total;
            self.expected_idx = 0;
        }
        if msg_type != self.msg_type || total != self.total || idx != self.expected_idx {
            self.reset();
            return Err("Out-of-order BLE control fragment".into());
        }
        if self.buf.len() + (pkt.len() - 3) > MAX_CTRL_MSG {
            self.reset();
            return Err("BLE control message too large".into());
        }
        self.buf.extend_from_slice(&pkt[3..]);
        self.expected_idx += 1;
        if self.expected_idx == self.total {
            let full = std::mem::take(&mut self.buf);
            self.reset();
            Ok(Some((msg_type, full)))
        } else {
            Ok(None)
        }
    }
}

/// Output produced by stepping either `BleSenderSession` or `BleReceiverSession`.
#[derive(Debug)]
pub struct BleStep {
    /// Raw ATT packets to transmit over GATT (`WRITE_WITHOUT_RESPONSE` or `NOTIFY`).
    pub tx: Vec<Vec<u8>>,
    /// High-level state transition for the UI.
    pub signal: Option<BleSignal>,
}

impl BleStep {
    fn empty() -> Self {
        Self { tx: Vec::new(), signal: None }
    }
    fn tx_only(tx: Vec<Vec<u8>>) -> Self {
        Self { tx, signal: None }
    }
    fn with_signal(tx: Vec<Vec<u8>>, signal: BleSignal) -> Self {
        Self { tx, signal: Some(signal) }
    }
}

#[derive(Debug)]
pub enum BleSignal {
    /// Handshake complete — display `sas` (e.g. `"482 917"`) on both screens.
    /// On Receiver, ask the user to confirm and call `accept()` or `decline()`.
    VerifyCode {
        sas: String,
        peer_name: String,
        title_count: u32,
    },
    /// Transfer progress (`sent_or_recv_bytes`, `total_bytes`).
    Progress {
        done_bytes: usize,
        total_bytes: usize,
    },
    /// Receiver completed decryption & authentication of the full library payload.
    Received(LanTransferPayload),
    /// Sender received verified `FINAL_ACK` from Receiver.
    Sent {
        titles: usize,
        peer_name: String,
    },
    /// Either peer declined/cancelled or authentication/transfer failed.
    Failed(String),
}

// ---- BLE Sender (Central) ----

enum SenderPhase {
    AwaitHelloB {
        spake: Spake2<Ed25519Group>,
        msg_a: Vec<u8>,
    },
    AwaitAccept {
        keys: BleKeys,
        peer_name: String,
    },
    WifiUpgrade {
        keys: BleKeys,
        peer_name: String,
        payload: Option<LanTransferPayload>,
        frame: Vec<u8>,
        chunk_size: usize,
        total_chunks: u32,
        ips: Vec<String>,
        port: u16,
        started: bool,
    },
    Streaming {
        keys: BleKeys,
        peer_name: String,
        frame: Vec<u8>,
        chunk_size: usize,
        total_chunks: u32,
        acked_chunks: u32,
        next_send: u32,
        last_send_ms: u64,
        last_nack_ms: u64,
        retries: u8,
    },
    Done,
}

pub struct BleSenderSession {
    sender_name: String,
    payload: Option<LanTransferPayload>,
    title_count: u32,
    att_payload: usize,
    ctrl: ControlReassembler,
    phase: SenderPhase,
}

impl BleSenderSession {
    /// Creates a sender session and returns the initial `HELLO_A` packets to write to RX.
    pub fn start(
        sender_name: &str,
        payload: LanTransferPayload,
        mtu: usize,
    ) -> Result<(Self, BleStep), String> {
        let sender_name = sanitize_name(sender_name);
        let title_count = payload.snapshot.manga.len() as u32;
        let att_payload = effective_att_payload(mtu);

        let (spake, msg_a) = Spake2::<Ed25519Group>::start_a(
            &Password::new(BLE_DH_CONTEXT),
            &Identity::new(BLE_SENDER_ID),
            &Identity::new(BLE_RECEIVER_ID),
        );
        if msg_a.len() != SPAKE_MSG_LEN {
            return Err("Unexpected BLE DH message length".into());
        }

        let name_b = sender_name.as_bytes();
        let mut body = Vec::with_capacity(4 + SPAKE_MSG_LEN + 4 + 1 + name_b.len());
        body.extend_from_slice(BLE_MAGIC);
        body.extend_from_slice(&msg_a);
        body.extend_from_slice(&title_count.to_be_bytes());
        body.push(name_b.len() as u8);
        body.extend_from_slice(name_b);

        let tx = fragment_control(MSG_HELLO_A, &body, att_payload);
        let sess = Self {
            sender_name,
            payload: Some(payload),
            title_count,
            att_payload,
            ctrl: ControlReassembler::default(),
            phase: SenderPhase::AwaitHelloB { spake, msg_a },
        };
        Ok((sess, BleStep::tx_only(tx)))
    }

    pub fn update_mtu(&mut self, mtu: usize) {
        self.att_payload = effective_att_payload(mtu);
    }

    pub fn cancel(&mut self) -> BleStep {
        self.phase = SenderPhase::Done;
        let tx = fragment_control(MSG_DECLINE, &[], self.att_payload);
        BleStep::with_signal(tx, BleSignal::Failed("Transfer cancelled".into()))
    }

    pub fn on_rx(&mut self, pkt: &[u8], now_ms: u64) -> BleStep {
        if matches!(self.phase, SenderPhase::Done) {
            return BleStep::empty();
        }
        let msg = match self.ctrl.feed(pkt) {
            Ok(Some(m)) => m,
            Ok(None) => return BleStep::empty(),
            Err(e) => {
                self.phase = SenderPhase::Done;
                return BleStep::with_signal(Vec::new(), BleSignal::Failed(e));
            }
        };
        let (msg_type, body) = msg;
        if msg_type == MSG_DECLINE {
            self.phase = SenderPhase::Done;
            return BleStep::with_signal(
                Vec::new(),
                BleSignal::Failed("The other device declined the transfer".into()),
            );
        }

        match std::mem::replace(&mut self.phase, SenderPhase::Done) {
            SenderPhase::AwaitHelloB { spake, msg_a } => {
                if msg_type != MSG_HELLO_B || body.len() < 4 + SPAKE_MSG_LEN + 1 || &body[..4] != BLE_MAGIC {
                    return BleStep::with_signal(Vec::new(), BleSignal::Failed("Invalid Bluetooth peer response".into()));
                }
                let msg_b = &body[4..4 + SPAKE_MSG_LEN];
                let nlen = body[4 + SPAKE_MSG_LEN] as usize;
                let rest = &body[5 + SPAKE_MSG_LEN..];
                if rest.len() < nlen {
                    return BleStep::with_signal(Vec::new(), BleSignal::Failed("Truncated Bluetooth peer name".into()));
                }
                let peer_name = sanitize_name(&String::from_utf8_lossy(&rest[..nlen]));
                let Ok(shared) = spake.finish(msg_b) else {
                    return BleStep::with_signal(Vec::new(), BleSignal::Failed("Bluetooth key exchange failed".into()));
                };
                let keys = derive_ble_keys(
                    shared,
                    &msg_a,
                    msg_b,
                    &self.sender_name,
                    &peer_name,
                    self.title_count,
                );
                let sas = keys.sas.clone();
                let pn = peer_name.clone();
                self.phase = SenderPhase::AwaitAccept { keys, peer_name };
                BleStep::with_signal(
                    Vec::new(),
                    BleSignal::VerifyCode { sas, peer_name: pn, title_count: self.title_count },
                )
            }
            SenderPhase::AwaitAccept { keys, peer_name } => {
                if msg_type != MSG_ACCEPT || body.len() < 32 {
                    return BleStep::with_signal(Vec::new(), BleSignal::Failed("Unexpected Bluetooth response".into()));
                }
                if !bool::from(body[..32].ct_eq(&keys.accept_mac)) {
                    return BleStep::with_signal(
                        Vec::new(),
                        BleSignal::Failed("Bluetooth security check failed (code mismatch)".into()),
                    );
                }
                let Some(payload) = self.payload.take() else {
                    return BleStep::with_signal(Vec::new(), BleSignal::Failed("Transfer payload missing".into()));
                };
                let full_frame = match seal_ble_payload(&keys, &payload) {
                    Ok(f) => f,
                    Err(e) => return BleStep::with_signal(Vec::new(), BleSignal::Failed(e)),
                };
                let chunk_size = self.att_payload.saturating_sub(5).max(15);

                // AirDrop fast-path: if Receiver sent an encrypted LAN Wi-Fi hint inside ACCEPT,
                // send the 100% full payload over direct encrypted Wi-Fi TCP (~10-50 MB/s),
                // falling back to compact BLE if devices aren't on the same Wi-Fi.
                if let Some((port, ips)) = open_wifi_hint(&keys, &body[32..]) {
                    let total_chunks = full_frame.len().div_ceil(chunk_size) as u32;
                    let total_bytes = full_frame.len();
                    self.phase = SenderPhase::WifiUpgrade {
                        keys,
                        peer_name,
                        payload: Some(payload),
                        frame: full_frame,
                        chunk_size,
                        total_chunks,
                        ips,
                        port,
                        started: false,
                    };
                    return BleStep::with_signal(Vec::new(), BleSignal::Progress { done_bytes: 0, total_bytes });
                }

                // Direct BLE path (no Wi-Fi available): automatically compact if > 32 KiB.
                let frame = if full_frame.len() > BLE_COMPACT_THRESHOLD {
                    let slim = compact_payload_for_ble(&payload);
                    match seal_ble_payload(&keys, &slim) {
                        Ok(f) if f.len() < full_frame.len() => f,
                        _ => full_frame,
                    }
                } else {
                    full_frame
                };
                let total_chunks = frame.len().div_ceil(chunk_size) as u32;
                let total_bytes = frame.len();

                let mut start_body = [0u8; 10];
                start_body[0..4].copy_from_slice(&(total_bytes as u32).to_be_bytes());
                start_body[4..6].copy_from_slice(&(chunk_size as u16).to_be_bytes());
                start_body[6..10].copy_from_slice(&total_chunks.to_be_bytes());

                let mut tx = fragment_control(MSG_DATA_START, &start_body, self.att_payload);
                let next_send = Self::push_range(&frame, chunk_size, total_chunks, 0, BLE_WINDOW_CHUNKS, &mut tx);
                self.phase = SenderPhase::Streaming {
                    keys,
                    peer_name,
                    frame,
                    chunk_size,
                    total_chunks,
                    acked_chunks: 0,
                    next_send,
                    last_send_ms: now_ms,
                    last_nack_ms: 0,
                    retries: 0,
                };
                BleStep::with_signal(tx, BleSignal::Progress { done_bytes: 0, total_bytes })
            }
            SenderPhase::WifiUpgrade {
                keys,
                peer_name,
                payload,
                frame,
                chunk_size,
                total_chunks,
                ips,
                port,
                started,
            } => {
                // Keep waiting for Wi-Fi upgrade result; BLE traffic is idle until fallback.
                self.phase = SenderPhase::WifiUpgrade {
                    keys,
                    peer_name,
                    payload,
                    frame,
                    chunk_size,
                    total_chunks,
                    ips,
                    port,
                    started,
                };
                BleStep::empty()
            }
            SenderPhase::Streaming {
                keys,
                peer_name,
                mut frame,
                chunk_size,
                total_chunks,
                mut acked_chunks,
                mut next_send,
                mut last_send_ms,
                mut last_nack_ms,
                mut retries,
            } => {
                if msg_type == MSG_FINAL_ACK {
                    frame.zeroize();
                    if body.len() >= 33 && body[0] == 0x00 && bool::from(body[1..33].ct_eq(&keys.ack_mac)) {
                        return BleStep::with_signal(
                            Vec::new(),
                            BleSignal::Sent { titles: self.title_count as usize, peer_name },
                        );
                    }
                    return BleStep::with_signal(
                        Vec::new(),
                        BleSignal::Failed("Receiver failed transfer confirmation".into()),
                    );
                }
                if msg_type != MSG_DATA_ACK || body.len() < 4 {
                    self.phase = SenderPhase::Streaming {
                        keys,
                        peer_name,
                        frame,
                        chunk_size,
                        total_chunks,
                        acked_chunks,
                        next_send,
                        last_send_ms,
                        last_nack_ms,
                        retries,
                    };
                    return BleStep::empty();
                }
                let next_expected = u32::from_be_bytes([body[0], body[1], body[2], body[3]]).min(total_chunks);
                let mut tx = Vec::new();
                if next_expected > acked_chunks {
                    // Forward progress: slide the window without stalling or resending in-flight chunks!
                    acked_chunks = next_expected;
                    if next_send < acked_chunks {
                        next_send = acked_chunks;
                    }
                    let target = (acked_chunks + BLE_WINDOW_CHUNKS).min(total_chunks);
                    if next_send < target {
                        next_send = Self::push_range(&frame, chunk_size, total_chunks, next_send, target, &mut tx);
                    }
                    last_send_ms = now_ms;
                    retries = 0;
                } else if next_expected == acked_chunks
                    && acked_chunks < total_chunks
                    && now_ms.saturating_sub(last_nack_ms) >= NACK_COOLDOWN_MS
                {
                    // Genuine NACK for a dropped chunk: rewind and resend once (rate-limited).
                    let target = (acked_chunks + BLE_WINDOW_CHUNKS).min(total_chunks);
                    next_send = Self::push_range(&frame, chunk_size, total_chunks, acked_chunks, target, &mut tx);
                    last_send_ms = now_ms;
                    last_nack_ms = now_ms;
                }
                let total_bytes = frame.len();
                let done_bytes = (acked_chunks as usize * chunk_size).min(total_bytes);
                self.phase = SenderPhase::Streaming {
                    keys,
                    peer_name,
                    frame,
                    chunk_size,
                    total_chunks,
                    acked_chunks,
                    next_send,
                    last_send_ms,
                    last_nack_ms,
                    retries,
                };
                BleStep::with_signal(tx, BleSignal::Progress { done_bytes, total_bytes })
            }
            SenderPhase::Done => BleStep::empty(),
        }
    }

    /// Spawns the background encrypted Wi-Fi upgrade transfer if the receiver offered LAN IPs.
    pub fn start_wifi_upgrade(&mut self) -> Option<BleWifiHandle> {
        let SenderPhase::WifiUpgrade {
            keys,
            peer_name,
            frame,
            ips,
            port,
            started,
            ..
        } = &mut self.phase
        else {
            return None;
        };
        if *started {
            return None;
        }
        *started = true;
        Some(spawn_wifi_sender(
            ips.clone(),
            *port,
            keys.wifi_token,
            keys.ack_mac,
            self.title_count as usize,
            peer_name.clone(),
            frame.clone(),
        ))
    }

    /// Marks the sender complete after the encrypted Wi-Fi fast-path succeeded.
    pub fn mark_sent_over_wifi(&mut self) -> BleStep {
        if let SenderPhase::WifiUpgrade { mut frame, peer_name, .. } =
            std::mem::replace(&mut self.phase, SenderPhase::Done)
        {
            frame.zeroize();
            return BleStep::with_signal(
                Vec::new(),
                BleSignal::Sent { titles: self.title_count as usize, peer_name },
            );
        }
        BleStep::empty()
    }

    /// Seamlessly transitions from an unreachable Wi-Fi upgrade to the pipelined BLE GATT stream,
    /// compacting oversized snapshots (> 32 KiB) while preserving 100% of titles, read progress, and trackers.
    pub fn begin_ble_fallback(&mut self, now_ms: u64) -> BleStep {
        let SenderPhase::WifiUpgrade {
            keys,
            peer_name,
            payload,
            frame: full_frame,
            chunk_size,
            ..
        } = std::mem::replace(&mut self.phase, SenderPhase::Done)
        else {
            return BleStep::empty();
        };
        let frame = if full_frame.len() > BLE_COMPACT_THRESHOLD
            && let Some(p) = payload.as_ref()
        {
            let slim = compact_payload_for_ble(p);
            match seal_ble_payload(&keys, &slim) {
                Ok(f) if f.len() < full_frame.len() => f,
                _ => full_frame,
            }
        } else {
            full_frame
        };
        let total_chunks = frame.len().div_ceil(chunk_size) as u32;
        let total_bytes = frame.len();
        let mut start_body = [0u8; 10];
        start_body[0..4].copy_from_slice(&(total_bytes as u32).to_be_bytes());
        start_body[4..6].copy_from_slice(&(chunk_size as u16).to_be_bytes());
        start_body[6..10].copy_from_slice(&total_chunks.to_be_bytes());

        let mut tx = fragment_control(MSG_DATA_START, &start_body, self.att_payload);
        let next_send = Self::push_range(&frame, chunk_size, total_chunks, 0, BLE_WINDOW_CHUNKS, &mut tx);
        self.phase = SenderPhase::Streaming {
            keys,
            peer_name,
            frame,
            chunk_size,
            total_chunks,
            acked_chunks: 0,
            next_send,
            last_send_ms: now_ms,
            last_nack_ms: 0,
            retries: 0,
        };
        BleStep::with_signal(tx, BleSignal::Progress { done_bytes: 0, total_bytes })
    }

    /// Periodic tick for retransmitting a stalled window if a GATT write was dropped.
    pub fn tick(&mut self, now_ms: u64) -> BleStep {
        let SenderPhase::Streaming {
            frame,
            chunk_size,
            total_chunks,
            acked_chunks,
            next_send,
            last_send_ms,
            retries,
            ..
        } = &mut self.phase
        else {
            return BleStep::empty();
        };
        if now_ms.saturating_sub(*last_send_ms) < RETRANSMIT_MS {
            return BleStep::empty();
        }
        if *retries >= MAX_RETRIES {
            self.phase = SenderPhase::Done;
            return BleStep::with_signal(
                Vec::new(),
                BleSignal::Failed("Bluetooth connection timed out".into()),
            );
        }
        *retries += 1;
        *last_send_ms = now_ms;
        let mut tx = Vec::new();
        let target = (*acked_chunks + BLE_WINDOW_CHUNKS).min(*total_chunks);
        *next_send = Self::push_range(frame, *chunk_size, *total_chunks, *acked_chunks, target, &mut tx);
        BleStep::tx_only(tx)
    }

    fn push_range(
        frame: &[u8],
        chunk_size: usize,
        total_chunks: u32,
        start_idx: u32,
        end_idx: u32,
        tx: &mut Vec<Vec<u8>>,
    ) -> u32 {
        let end_idx = end_idx.min(total_chunks);
        for idx in start_idx..end_idx {
            let off = idx as usize * chunk_size;
            let end = (off + chunk_size).min(frame.len());
            let mut pkt = Vec::with_capacity(5 + (end - off));
            pkt.push(MSG_DATA_CHUNK);
            pkt.extend_from_slice(&idx.to_be_bytes());
            pkt.extend_from_slice(&frame[off..end]);
            tx.push(pkt);
        }
        end_idx
    }
}

// ---- BLE Receiver (Peripheral) ----

enum ReceiverPhase {
    AwaitHelloA,
    AwaitUserAccept {
        keys: BleKeys,
    },
    AwaitDataStart {
        keys: BleKeys,
    },
    Receiving {
        keys: BleKeys,
        total_bytes: usize,
        chunk_size: usize,
        total_chunks: u32,
        next_expected: u32,
        window_seen: u32,
        last_nack_for: Option<u32>,
        buf: Vec<u8>,
    },
    Done,
}

pub struct BleReceiverSession {
    receiver_name: String,
    att_payload: usize,
    ctrl: ControlReassembler,
    phase: ReceiverPhase,
}

impl BleReceiverSession {
    pub fn new(receiver_name: &str, mtu: usize) -> Self {
        Self {
            receiver_name: sanitize_name(receiver_name),
            att_payload: effective_att_payload(mtu),
            ctrl: ControlReassembler::default(),
            phase: ReceiverPhase::AwaitHelloA,
        }
    }

    pub fn update_mtu(&mut self, mtu: usize) {
        self.att_payload = effective_att_payload(mtu);
    }

    /// Called ONLY when the user explicitly confirms the 6-digit SAS code matches and taps Accept.
    /// Starts an optional encrypted LAN Wi-Fi listener (AirDrop-style fast path) while keeping
    /// BLE GATT ready for automatic offline fallback if devices are not on the same Wi-Fi network.
    pub fn accept_with_wifi(&mut self) -> (BleStep, Option<BleWifiHandle>) {
        self.accept_with_ips(crate::lan::local_lan_ipv4s())
    }

    /// Same as `accept_with_wifi`, with explicit candidate LAN IPs (used by unit tests).
    pub fn accept_with_ips(&mut self, candidate_ips: Vec<String>) -> (BleStep, Option<BleWifiHandle>) {
        match std::mem::replace(&mut self.phase, ReceiverPhase::Done) {
            ReceiverPhase::AwaitUserAccept { keys } => {
                let mut body = keys.accept_mac.to_vec();
                let handle = if let Some((port, ips, h)) = spawn_wifi_listener(
                    candidate_ips,
                    keys.wifi_token,
                    keys.data_key,
                    keys.transcript_hash,
                    keys.ack_mac,
                ) {
                    if let Some(hint) = seal_wifi_hint(&keys, port, &ips) {
                        body.extend_from_slice(&hint);
                    }
                    Some(h)
                } else {
                    None
                };
                let tx = fragment_control(MSG_ACCEPT, &body, self.att_payload);
                self.phase = ReceiverPhase::AwaitDataStart { keys };
                (BleStep::tx_only(tx), handle)
            }
            other => {
                self.phase = other;
                (BleStep::empty(), None)
            }
        }
    }

    /// BLE-only accept without spawning a Wi-Fi upgrade listener.
    pub fn accept(&mut self) -> BleStep {
        self.accept_with_ips(Vec::new()).0
    }

    /// Marks the receiver session complete when payload arrived over the encrypted Wi-Fi fast-path.
    pub fn mark_received_over_wifi(&mut self) {
        self.phase = ReceiverPhase::Done;
    }

    pub fn decline(&mut self) -> BleStep {
        self.phase = ReceiverPhase::Done;
        let tx = fragment_control(MSG_DECLINE, &[], self.att_payload);
        BleStep::with_signal(tx, BleSignal::Failed("Transfer declined".into()))
    }

    pub fn on_rx(&mut self, pkt: &[u8]) -> BleStep {
        if matches!(self.phase, ReceiverPhase::Done) || pkt.is_empty() {
            return BleStep::empty();
        }

        // Fast path: raw DATA_CHUNK (`[0x06, chunk_idx(4 BE), bytes...]`)
        if pkt[0] == MSG_DATA_CHUNK {
            return self.on_data_chunk(pkt);
        }

        let msg = match self.ctrl.feed(pkt) {
            Ok(Some(m)) => m,
            Ok(None) => return BleStep::empty(),
            Err(e) => {
                self.phase = ReceiverPhase::Done;
                return BleStep::with_signal(Vec::new(), BleSignal::Failed(e));
            }
        };
        let (msg_type, body) = msg;
        if msg_type == MSG_DECLINE {
            self.phase = ReceiverPhase::Done;
            return BleStep::with_signal(Vec::new(), BleSignal::Failed("Sender cancelled transfer".into()));
        }

        match std::mem::replace(&mut self.phase, ReceiverPhase::Done) {
            ReceiverPhase::AwaitHelloA => {
                if msg_type != MSG_HELLO_A || body.len() < 4 + SPAKE_MSG_LEN + 5 || &body[..4] != BLE_MAGIC {
                    return BleStep::with_signal(Vec::new(), BleSignal::Failed("Invalid Bluetooth sender hello".into()));
                }
                let msg_a = &body[4..4 + SPAKE_MSG_LEN];
                let title_count = u32::from_be_bytes([
                    body[4 + SPAKE_MSG_LEN],
                    body[5 + SPAKE_MSG_LEN],
                    body[6 + SPAKE_MSG_LEN],
                    body[7 + SPAKE_MSG_LEN],
                ]);
                let nlen = body[8 + SPAKE_MSG_LEN] as usize;
                let rest = &body[9 + SPAKE_MSG_LEN..];
                if rest.len() < nlen {
                    return BleStep::with_signal(Vec::new(), BleSignal::Failed("Truncated sender name".into()));
                }
                let sender_name = sanitize_name(&String::from_utf8_lossy(&rest[..nlen]));

                let (spake, msg_b) = Spake2::<Ed25519Group>::start_b(
                    &Password::new(BLE_DH_CONTEXT),
                    &Identity::new(BLE_SENDER_ID),
                    &Identity::new(BLE_RECEIVER_ID),
                );
                if msg_b.len() != SPAKE_MSG_LEN {
                    return BleStep::with_signal(Vec::new(), BleSignal::Failed("BLE DH error".into()));
                }
                let Ok(shared) = spake.finish(msg_a) else {
                    return BleStep::with_signal(Vec::new(), BleSignal::Failed("BLE key exchange failed".into()));
                };
                let keys = derive_ble_keys(
                    shared,
                    msg_a,
                    &msg_b,
                    &sender_name,
                    &self.receiver_name,
                    title_count,
                );

                let rname = self.receiver_name.as_bytes();
                let mut hb = Vec::with_capacity(4 + SPAKE_MSG_LEN + 1 + rname.len());
                hb.extend_from_slice(BLE_MAGIC);
                hb.extend_from_slice(&msg_b);
                hb.push(rname.len() as u8);
                hb.extend_from_slice(rname);
                let tx = fragment_control(MSG_HELLO_B, &hb, self.att_payload);
                let sas = keys.sas.clone();
                self.phase = ReceiverPhase::AwaitUserAccept { keys };
                BleStep::with_signal(
                    tx,
                    BleSignal::VerifyCode { sas, peer_name: sender_name, title_count },
                )
            }
            ReceiverPhase::AwaitUserAccept { keys } => {
                // Ignore any premature data before explicit user Accept!
                self.phase = ReceiverPhase::AwaitUserAccept { keys };
                BleStep::empty()
            }
            ReceiverPhase::AwaitDataStart { keys } => {
                if msg_type != MSG_DATA_START || body.len() < 10 {
                    return BleStep::with_signal(Vec::new(), BleSignal::Failed("Expected BLE transfer header".into()));
                }
                let total_bytes = u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize;
                let chunk_size = u16::from_be_bytes([body[4], body[5]]) as usize;
                let total_chunks = u32::from_be_bytes([body[6], body[7], body[8], body[9]]);
                if !(40..=MAX_BLE_BODY).contains(&total_bytes)
                    || !(15..=512).contains(&chunk_size)
                    || total_chunks == 0
                    || total_chunks as usize != total_bytes.div_ceil(chunk_size)
                {
                    return BleStep::with_signal(Vec::new(), BleSignal::Failed("Invalid Bluetooth transfer size".into()));
                }
                self.phase = ReceiverPhase::Receiving {
                    keys,
                    total_bytes,
                    chunk_size,
                    total_chunks,
                    next_expected: 0,
                    window_seen: 0,
                    last_nack_for: None,
                    buf: Vec::with_capacity(total_bytes),
                };
                BleStep::with_signal(Vec::new(), BleSignal::Progress { done_bytes: 0, total_bytes })
            }
            other => {
                self.phase = other;
                BleStep::empty()
            }
        }
    }

    fn on_data_chunk(&mut self, pkt: &[u8]) -> BleStep {
        let ReceiverPhase::Receiving {
            keys,
            total_bytes,
            chunk_size,
            total_chunks,
            next_expected,
            window_seen,
            last_nack_for,
            buf,
        } = &mut self.phase
        else {
            return BleStep::empty();
        };
        if pkt.len() < 6 {
            return BleStep::empty();
        }
        let idx = u32::from_be_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
        let data = &pkt[5..];

        if idx == *next_expected {
            let expected_len = if idx + 1 == *total_chunks {
                *total_bytes - (idx as usize * *chunk_size)
            } else {
                *chunk_size
            };
            if data.len() != expected_len || buf.len() + data.len() > *total_bytes {
                self.phase = ReceiverPhase::Done;
                return BleStep::with_signal(Vec::new(), BleSignal::Failed("Malformed Bluetooth data chunk".into()));
            }
            buf.extend_from_slice(data);
            *next_expected += 1;
            *window_seen += 1;
            *last_nack_for = None;
        } else if idx > *next_expected {
            // Dropped packet in the current window: send ONE NACK for this gap (never flood).
            if *last_nack_for == Some(*next_expected) {
                return BleStep::empty();
            }
            *last_nack_for = Some(*next_expected);
            let ack = next_expected.to_be_bytes();
            let tx = fragment_control(MSG_DATA_ACK, &ack, self.att_payload);
            *window_seen = 0;
            return BleStep::tx_only(tx);
        } else {
            // Duplicate retransmission of an already-received chunk: ignore (let normal ACK/tick drive).
            return BleStep::empty();
        }

        if *next_expected == *total_chunks {
            let open_res = open_ble_payload(keys, buf);
            buf.zeroize();
            let ack_mac = keys.ack_mac;
            self.phase = ReceiverPhase::Done;
            return match open_res {
                Ok(payload) => {
                    let mut fin = [0u8; 33];
                    fin[0] = 0x00;
                    fin[1..].copy_from_slice(&ack_mac);
                    let tx = fragment_control(MSG_FINAL_ACK, &fin, self.att_payload);
                    BleStep::with_signal(tx, BleSignal::Received(payload))
                }
                Err(e) => BleStep::with_signal(Vec::new(), BleSignal::Failed(e)),
            };
        }

        let done_bytes = buf.len();
        let total = *total_bytes;
        let mut tx = Vec::new();
        if *window_seen >= BLE_ACK_EVERY {
            *window_seen = 0;
            let ack = next_expected.to_be_bytes();
            tx = fragment_control(MSG_DATA_ACK, &ack, self.att_payload);
        }
        BleStep::with_signal(tx, BleSignal::Progress { done_bytes, total_bytes: total })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{SnapshotManga, SnapshotPayload, SnapshotRepo};

    fn sample_payload(count: usize) -> LanTransferPayload {
        let mut manga = Vec::with_capacity(count);
        for i in 0..count {
            manga.push(SnapshotManga {
                source_id: 101,
                url: format!("/manga/{i}"),
                title: format!("Sample Anime & Manga Title #{i}"),
                in_library: true,
                ..Default::default()
            });
        }
        LanTransferPayload {
            version: 1,
            created_ms: 1_797_700_000_000,
            device_name: "Galaxy Fold".into(),
            include_private: false,
            snapshot: SnapshotPayload {
                version: 1,
                created_ms: 1_797_700_000_000,
                repos: vec![SnapshotRepo {
                    url: "https://example.com/index.json".into(),
                    name: "Official".into(),
                    sides: 3,
                }],
                manga,
                ..Default::default()
            },
            needed_source_ids: vec![101],
            sync_settings: None,
        }
    }

    fn run_ble_roundtrip(mtu: usize, drop_chunk_idx: Option<u32>) {
        let payload = sample_payload(80);
        let (mut sender, mut s_step) = BleSenderSession::start("Galaxy Fold", payload.clone(), mtu).unwrap();
        let mut receiver = BleReceiverSession::new("iPhone 13 Pro", mtu);

        let mut sender_sas = String::new();
        let mut recv_sas = String::new();
        let mut received_payload = None;
        let mut sent_ok = false;
        let mut dropped_once = false;
        let mut now_ms = 1_000u64;

        // 1. Handshake HELLO_A -> HELLO_B
        let mut to_recv = std::mem::take(&mut s_step.tx);
        let mut to_send = Vec::new();
        for pkt in to_recv.drain(..) {
            let st = receiver.on_rx(&pkt);
            to_send.extend(st.tx);
            if let Some(BleSignal::VerifyCode { sas, peer_name, title_count }) = st.signal {
                recv_sas = sas;
                assert_eq!(peer_name, "Galaxy Fold");
                assert_eq!(title_count, 80);
            }
        }
        for pkt in to_send.drain(..) {
            let st = sender.on_rx(&pkt, now_ms);
            to_recv.extend(st.tx);
            if let Some(BleSignal::VerifyCode { sas, peer_name, .. }) = st.signal {
                sender_sas = sas;
                assert_eq!(peer_name, "iPhone 13 Pro");
            }
        }
        assert!(!sender_sas.is_empty());
        assert_eq!(sender_sas, recv_sas, "SAS must match on both devices");

        // 2. Receiver explicitly taps Accept
        let acc = receiver.accept();
        to_send.extend(acc.tx);

        // 3. Pump full transfer (optionally dropping one DATA_CHUNK to test loss recovery)
        for _ in 0..500 {
            if received_payload.is_some() && sent_ok {
                break;
            }
            for pkt in to_send.drain(..) {
                let st = sender.on_rx(&pkt, now_ms);
                to_recv.extend(st.tx);
                match st.signal {
                    Some(BleSignal::Sent { titles, .. }) => {
                        assert_eq!(titles, 80);
                        sent_ok = true;
                    }
                    Some(BleSignal::Failed(e)) => panic!("sender failed: {e}"),
                    _ => {}
                }
            }
            for pkt in to_recv.drain(..) {
                if let Some(drop_i) = drop_chunk_idx
                    && !dropped_once
                    && pkt.len() >= 5
                    && pkt[0] == MSG_DATA_CHUNK
                    && u32::from_be_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]) == drop_i
                {
                    dropped_once = true;
                    continue;
                }
                let st = receiver.on_rx(&pkt);
                to_send.extend(st.tx);
                match st.signal {
                    Some(BleSignal::Received(p)) => received_payload = Some(p),
                    Some(BleSignal::Failed(e)) => panic!("receiver failed: {e}"),
                    _ => {}
                }
            }
            if to_send.is_empty() && to_recv.is_empty() && !(received_payload.is_some() && sent_ok) {
                now_ms += RETRANSMIT_MS + 50;
                let st = sender.tick(now_ms);
                to_recv.extend(st.tx);
            }
        }
        assert_eq!(received_payload.as_ref(), Some(&payload));
        assert!(sent_ok);
    }

    #[test]
    fn ble_roundtrip_works_at_min_mtu_23_ios_185_and_android_512() {
        run_ble_roundtrip(23, None);
        run_ble_roundtrip(185, None);
        run_ble_roundtrip(512, Some(3));
    }

    #[test]
    fn active_mitm_produces_mismatched_sas_and_receiver_decline_sends_zero_data() {
        let payload = sample_payload(5);
        let (mut sender, s_step) = BleSenderSession::start("Phone A", payload.clone(), 185).unwrap();
        let mut mitm_as_recv = BleReceiverSession::new("Phone B", 185);
        let (mut mitm_as_send, m_step) = BleSenderSession::start("Phone A", payload, 185).unwrap();
        let mut real_recv = BleReceiverSession::new("Phone B", 185);

        let mut s_sas = String::new();
        let mut r_sas = String::new();
        for p in s_step.tx {
            let st = mitm_as_recv.on_rx(&p);
            for rp in st.tx {
                if let Some(BleSignal::VerifyCode { sas, .. }) = sender.on_rx(&rp, 0).signal {
                    s_sas = sas;
                }
            }
        }
        for p in m_step.tx {
            let st = real_recv.on_rx(&p);
            if let Some(BleSignal::VerifyCode { sas, .. }) = st.signal {
                r_sas = sas;
            }
            for rp in st.tx {
                let _ = mitm_as_send.on_rx(&rp, 0);
            }
        }
        assert!(!s_sas.is_empty() && !r_sas.is_empty());
        assert_ne!(s_sas, r_sas, "active MITM must produce distinct 6-digit SAS codes");

        // When user declines, sender aborts without transmitting any DATA_START/DATA_CHUNK.
        let dec = mitm_as_recv.decline();
        let mut saw_fail = false;
        for p in dec.tx {
            let st = sender.on_rx(&p, 0);
            assert!(st.tx.is_empty(), "sender must transmit zero bytes after decline");
            if matches!(st.signal, Some(BleSignal::Failed(_))) {
                saw_fail = true;
            }
        }
        assert!(saw_fail);
    }

    #[test]
    fn airdrop_wifi_upgrade_transfers_encrypted_payload_and_rejects_wrong_token() {
        let payload = sample_payload(60);
        let (mut sender, s_step) = BleSenderSession::start("Fold", payload.clone(), 185).unwrap();
        let mut receiver = BleReceiverSession::new("iPhone", 185);

        let mut to_recv = s_step.tx;
        let mut to_send = Vec::new();
        let mut s_sas = String::new();
        let mut r_sas = String::new();
        for _ in 0..8 {
            for p in std::mem::take(&mut to_recv) {
                let st = receiver.on_rx(&p);
                to_send.extend(st.tx);
                if let Some(BleSignal::VerifyCode { sas, .. }) = st.signal {
                    r_sas = sas;
                }
            }
            for p in std::mem::take(&mut to_send) {
                let st = sender.on_rx(&p, 100);
                to_recv.extend(st.tx);
                if let Some(BleSignal::VerifyCode { sas, .. }) = st.signal {
                    s_sas = sas;
                }
            }
        }
        assert_eq!(s_sas, r_sas);

        // Receiver accepts with loopback IP -> binds encrypted Wi-Fi TCP listener
        let (acc, rx_wifi) = receiver.accept_with_ips(vec!["127.0.0.1".into()]);
        let rx_wifi = rx_wifi.expect("Wi-Fi listener spawned");

        // Feed encrypted ACCEPT over BLE to Sender
        for p in acc.tx {
            let st = sender.on_rx(&p, 200);
            assert!(st.tx.is_empty(), "sender should hold BLE chunks while trying Wi-Fi upgrade");
        }

        // First simulate an unauthorized LAN attacker hitting the port with a bogus token
        if let SenderPhase::WifiUpgrade { port, .. } = &sender.phase {
            let mut bad = TcpStream::connect(("127.0.0.1", *port)).unwrap();
            let _ = bad.write_all(b"HBLW0000000000000000\x00\x00\x00\x30");
            drop(bad);
        }

        // Now start legitimate Sender Wi-Fi upgrade
        let tx_wifi = sender.start_wifi_upgrade().expect("sender Wi-Fi handle");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got_payload = None;
        let mut sent_ok = false;
        while Instant::now() < deadline && !(got_payload.is_some() && sent_ok) {
            while let Some(ev) = rx_wifi.try_recv() {
                if let BleWifiEvent::ReceivedOverWifi(p) = ev {
                    got_payload = Some(p);
                }
            }
            while let Some(ev) = tx_wifi.try_recv() {
                if let BleWifiEvent::SentOverWifi { titles, .. } = ev {
                    assert_eq!(titles, 60);
                    let st = sender.mark_sent_over_wifi();
                    assert!(matches!(st.signal, Some(BleSignal::Sent { titles: 60, .. })));
                    sent_ok = true;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(sent_ok, "expected fast Wi-Fi upgrade completion");
        assert_eq!(got_payload.as_ref(), Some(&payload));
    }

    #[test]
    fn unreachable_wifi_automatically_falls_back_to_ble_gatt() {
        let payload = sample_payload(12);
        let (mut sender, s_step) = BleSenderSession::start("Fold", payload.clone(), 185).unwrap();
        let mut receiver = BleReceiverSession::new("iPhone", 185);

        let mut to_recv = s_step.tx;
        let mut to_send = Vec::new();
        for _ in 0..8 {
            for p in std::mem::take(&mut to_recv) {
                to_send.extend(receiver.on_rx(&p).tx);
            }
            for p in std::mem::take(&mut to_send) {
                to_recv.extend(sender.on_rx(&p, 100).tx);
            }
        }

        // Receiver advertises a non-routable IP (TEST-NET) so Wi-Fi connect fails -> BLE fallback!
        let (acc, rx_wifi) = receiver.accept_with_ips(vec!["127.0.0.1".into()]);
        drop(rx_wifi); // immediately close listener so TCP dial gets ECONNREFUSED instantly!
        std::thread::sleep(Duration::from_millis(40));

        for p in acc.tx {
            let _ = sender.on_rx(&p, 200);
        }
        let tx_wifi = sender.start_wifi_upgrade().expect("sender Wi-Fi handle");
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut fell_back = false;
        while Instant::now() < deadline && !fell_back {
            if let Some(BleWifiEvent::FallbackToBle) = tx_wifi.try_recv() {
                fell_back = true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(fell_back, "sender must fall back to BLE when Wi-Fi is unreachable");

        // Now complete transfer over BLE seamlessly
        let mut now_ms = 500u64;
        let mut to_recv = sender.begin_ble_fallback(now_ms).tx;
        let mut to_send = Vec::new();
        let mut received = None;
        let mut sent_ok = false;
        for _ in 0..400 {
            if received.is_some() && sent_ok {
                break;
            }
            for p in std::mem::take(&mut to_recv) {
                let st = receiver.on_rx(&p);
                to_send.extend(st.tx);
                if let Some(BleSignal::Received(p)) = st.signal {
                    received = Some(p);
                }
            }
            for p in std::mem::take(&mut to_send) {
                now_ms += 5;
                let st = sender.on_rx(&p, now_ms);
                to_recv.extend(st.tx);
                if let Some(BleSignal::Sent { .. }) = st.signal {
                    sent_ok = true;
                }
            }
        }
        assert!(sent_ok);
        assert_eq!(received.as_ref(), Some(&payload));
    }

    #[test]
    fn ble_compaction_slashes_size_while_keeping_read_progress_and_trackers() {
        use crate::proto::{SnapshotChapter, SnapshotTrack};
        let mut payload = sample_payload(120);
        for m in &mut payload.snapshot.manga {
            m.description = "A very long anime/manga synopsis describing the full plot and characters in detail. ".repeat(12);
            m.chapters = (1..=60)
                .map(|c| SnapshotChapter {
                    url: format!("{}/ch/{c}", m.url),
                    name: format!("Chapter {c}: Episode Title"),
                    scanlator: "ExampleScanGroup".into(),
                    chapter_number: c as f32,
                    read: c <= 3,
                    last_page_read: if c == 4 { 12 } else { 0 },
                    ..Default::default()
                })
                .collect();
            m.tracks.push(SnapshotTrack {
                tracker_id: 1,
                remote_id: 12345,
                title: m.title.clone(),
                last_chapter_read: 3.0,
                ..Default::default()
            });
        }
        let slim = compact_payload_for_ble(&payload);
        let keys = derive_ble_keys(vec![7u8; 32], &[1u8; 33], &[2u8; 33], "A", "B", 120);
        let full_bytes = seal_ble_payload(&keys, &payload).unwrap().len();
        let slim_bytes = seal_ble_payload(&keys, &slim).unwrap().len();
        assert!(
            slim_bytes * 4 < full_bytes,
            "expected >75% reduction over BLE: full={full_bytes}B slim={slim_bytes}B"
        );
        assert_eq!(slim.snapshot.manga.len(), 120);
        assert_eq!(slim.snapshot.manga[0].chapters.len(), 4); // 3 read + 1 in-progress
        assert_eq!(slim.snapshot.manga[0].tracks.len(), 1);
    }
}
