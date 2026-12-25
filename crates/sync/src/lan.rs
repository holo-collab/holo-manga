//! Ephemeral, mutually-authenticated local-network (`Wi-Fi` / `LAN`) pairing via QR code or
//! 8-character code using SPAKE2 (RFC 9382 / Ed25519), key confirmation, and `XChaCha20-Poly1305`.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64_URL;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use hmac::{Hmac, Mac};
use qrcode::{Color, EcLevel, QrCode};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::proto::{Event, SnapshotPayload};

const LAN_MAGIC: &[u8; 4] = b"HLN2";
const AAD_LAN_V2: &[u8] = b"holo-lan-transfer-v2";
const SPAKE_MSG_LEN: usize = 33;
const MAX_LAN_BODY: usize = 64 << 20;
const MAX_DECOMPRESSED_LAN_BODY: u64 = 128 << 20;
const READ_CHUNK_BYTES: usize = 64 << 10;
const LAN_TTL: Duration = Duration::from_secs(180);
const LAN_MAX_FAILS: usize = 3;
const LAN_MAX_CONCURRENT_CONNS: usize = 6;
const LAN_MAX_ACTIVE_PER_IP: usize = 2;
const LAN_MAX_BAD_CONNS_PER_IP: usize = 3;
const LAN_MAX_BAD_CONNS_TOTAL: usize = 20;
const HANDSHAKE_IO_TIMEOUT: Duration = Duration::from_secs(5);
const HANDSHAKE_TOTAL_DEADLINE: Duration = Duration::from_secs(12);
const TRANSFER_IO_TIMEOUT: Duration = Duration::from_secs(15);
const TRANSFER_TOTAL_DEADLINE: Duration = Duration::from_secs(60);
const ACCEPT_POLL_INTERVAL: Duration = Duration::from_millis(25);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const PIN_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

const DOMAIN_RECV_CONFIRM: &[u8] = b"holo-lan-v2:confirm:recv";
const DOMAIN_SEND_CONFIRM: &[u8] = b"holo-lan-v2:confirm:send";
const DOMAIN_DATA_KEY: &[u8] = b"holo-lan-v2:data-key";
const DOMAIN_ACK_MAC: &[u8] = b"holo-lan-v2:ack";

/// Square boolean QR matrix ready to render directly in UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrMatrix {
    pub size: usize,
    pub dark: Vec<bool>,
}

impl QrMatrix {
    pub fn encode(data: &str) -> Result<Self, String> {
        let code = QrCode::with_error_correction_level(data.as_bytes(), EcLevel::M)
            .map_err(|e| format!("QR encode failed: {e}"))?;
        let size = code.width();
        let dark = code
            .to_colors()
            .into_iter()
            .map(|c| c == Color::Dark)
            .collect();
        Ok(Self { size, dark })
    }
}

/// Optional DIY sync configuration piggybacked onto the local LAN setup transfer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct LanSyncSettings {
    #[zeroize(skip)]
    pub sync_url: String,
    pub passphrase: Option<String>,
    pub access_key: Option<String>,
    #[zeroize(skip)]
    pub include_private: bool,
    #[zeroize(skip)]
    pub auto_sync: bool,
}

impl std::fmt::Debug for LanSyncSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanSyncSettings")
            .field("sync_url", &self.sync_url)
            .field("passphrase", &self.passphrase.as_ref().map(|_| "[REDACTED]"))
            .field("access_key", &self.access_key.as_ref().map(|_| "[REDACTED]"))
            .field("include_private", &self.include_private)
            .field("auto_sync", &self.auto_sync)
            .finish()
    }
}

/// Full encrypted setup bundle transferred over the local network.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LanTransferPayload {
    pub version: u32,
    pub created_ms: i64,
    pub device_name: String,
    pub include_private: bool,
    pub snapshot: SnapshotPayload,
    #[serde(default)]
    pub needed_source_ids: Vec<i64>,
    #[serde(default)]
    pub sync_settings: Option<LanSyncSettings>,
}

/// Ephemeral pairing info shown on the receiving device while listening.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanSessionInfo {
    pub qr_text: String,
    pub manual_code: String,
    pub qr: QrMatrix,
    pub ips: Vec<String>,
    pub port: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanMode {
    Qr,
    Pin,
}

impl LanMode {
    fn byte(self) -> u8 {
        match self {
            Self::Qr => 0x01,
            Self::Pin => 0x02,
        }
    }

    fn from_byte(b: u8) -> Option<Self> {
        match b {
            0x01 => Some(Self::Qr),
            0x02 => Some(Self::Pin),
            _ => None,
        }
    }

    fn sender_id(self) -> &'static [u8] {
        match self {
            Self::Qr => b"holo-lan-v2:sender:qr",
            Self::Pin => b"holo-lan-v2:sender:pin",
        }
    }

    fn receiver_id(self) -> &'static [u8] {
        match self {
            Self::Qr => b"holo-lan-v2:receiver:qr",
            Self::Pin => b"holo-lan-v2:receiver:pin",
        }
    }
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub enum LanSecret {
    QrKey([u8; 32]),
    Pin(String),
}

impl std::fmt::Debug for LanSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::QrKey(_) => f.write_str("QrKey([REDACTED])"),
            Self::Pin(_) => f.write_str("Pin([REDACTED])"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LanTarget {
    pub ips: Vec<String>,
    pub port: u16,
    pub secret: LanSecret,
}

impl LanTarget {
    /// Parses either `hololan1://<ip1>[,<ip2>]:<port>#<b64url_32byte_key>` or `<ip>:<port>-<8_CHAR_PIN>`.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("Enter a QR or pairing code".into());
        }
        if let Some(rest) = trimmed.strip_prefix("hololan1://") {
            let (authority, key_b64) = rest
                .split_once('#')
                .ok_or_else(|| "Invalid QR pairing code".to_string())?;
            let (ips, port) = parse_ips_and_port(authority)?;
            let raw_key = B64_URL
                .decode(key_b64.trim())
                .map_err(|_| "Corrupted QR pairing key".to_string())?;
            let key: [u8; 32] = raw_key
                .try_into()
                .map_err(|_| "Invalid QR pairing key length".to_string())?;
            return Ok(Self { ips, port, secret: LanSecret::QrKey(key) });
        }

        let (authority, pin_raw) = trimmed
            .rsplit_once('-')
            .ok_or_else(|| "Invalid pairing code (expected IP:port-PIN)".to_string())?;
        let (ips, port) = parse_ips_and_port(authority)?;
        let pin: String = pin_raw
            .trim()
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| c.to_ascii_uppercase())
            .collect();
        if pin.len() != 8 || !pin.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err("Pairing PIN must be 8 letters or digits".into());
        }
        Ok(Self { ips, port, secret: LanSecret::Pin(pin) })
    }

    pub fn mode(&self) -> LanMode {
        match self.secret {
            LanSecret::QrKey(_) => LanMode::Qr,
            LanSecret::Pin(_) => LanMode::Pin,
        }
    }

    fn password_bytes(&self) -> &[u8] {
        match &self.secret {
            LanSecret::QrKey(k) => k.as_slice(),
            LanSecret::Pin(pin) => pin.as_bytes(),
        }
    }
}

fn parse_ips_and_port(authority: &str) -> Result<(Vec<String>, u16), String> {
    let (hosts_part, port_part) = authority
        .trim()
        .rsplit_once(':')
        .ok_or_else(|| "Missing port in pairing address".to_string())?;
    let port: u16 = port_part
        .trim()
        .parse()
        .ok()
        .filter(|&p| p > 0)
        .ok_or_else(|| "Invalid port in pairing address".to_string())?;
    let mut ips = Vec::new();
    for h in hosts_part.split(',') {
        let addr: Ipv4Addr = h
            .trim()
            .parse()
            .map_err(|_| format!("Invalid IP address '{}'", h.trim()))?;
        let s = addr.to_string();
        if !ips.contains(&s) {
            ips.push(s);
        }
    }
    if ips.is_empty() {
        return Err("Missing IP address in pairing code".into());
    }
    Ok((ips, port))
}

#[derive(Zeroize, ZeroizeOnDrop)]
struct SessionKeys {
    recv_confirm: [u8; 32],
    send_confirm: [u8; 32],
    data_key: [u8; 32],
    ack_mac: [u8; 32],
}

fn derive_mac_key(
    shared: &[u8],
    domain: &[u8],
    mode: LanMode,
    port: u16,
    msg_a: &[u8],
    msg_b: &[u8],
) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(shared).expect("HMAC accepts any key size");
    mac.update(domain);
    mac.update(&[mode.byte()]);
    mac.update(&port.to_le_bytes());
    mac.update(msg_a);
    mac.update(msg_b);
    mac.finalize().into_bytes().into()
}

fn derive_session_keys(
    mut shared: Vec<u8>,
    mode: LanMode,
    port: u16,
    msg_a: &[u8],
    msg_b: &[u8],
) -> SessionKeys {
    let keys = SessionKeys {
        recv_confirm: derive_mac_key(&shared, DOMAIN_RECV_CONFIRM, mode, port, msg_a, msg_b),
        send_confirm: derive_mac_key(&shared, DOMAIN_SEND_CONFIRM, mode, port, msg_a, msg_b),
        data_key: derive_mac_key(&shared, DOMAIN_DATA_KEY, mode, port, msg_a, msg_b),
        ack_mac: derive_mac_key(&shared, DOMAIN_ACK_MAC, mode, port, msg_a, msg_b),
    };
    shared.zeroize();
    keys
}

fn is_usable_lan_ip(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() && !ip.is_multicast()
}

fn ip_priority(ip: Ipv4Addr) -> u8 {
    let o = ip.octets();
    if ip.is_private() {
        0
    } else if o[0] == 100 && (o[1] & 0xc0) == 64 {
        // CGNAT / Tailscale-style mesh interface; prefer physical RFC1918 LAN first.
        1
    } else {
        2
    }
}

/// Discovers up to 3 candidate local LAN IPv4 addresses, prioritizing private Wi-Fi/Ethernet IPs.
pub fn local_lan_ipv4s() -> Vec<String> {
    let mut candidates: Vec<(u8, usize, Ipv4Addr)> = Vec::new();
    let mut order = 0usize;
    let mut push_ip = |ip: Ipv4Addr| {
        if is_usable_lan_ip(ip) && !candidates.iter().any(|(_, _, x)| *x == ip) {
            candidates.push((ip_priority(ip), order, ip));
            order += 1;
        }
    };

    for probe in ["192.168.1.1:80", "10.0.0.1:80", "1.1.1.1:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
            && sock.connect(probe).is_ok()
            && let Ok(std::net::SocketAddr::V4(v4)) = sock.local_addr()
        {
            push_ip(*v4.ip());
        }
    }

    #[cfg(unix)]
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) == 0 {
            let mut cur = ifap;
            while !cur.is_null() {
                let ifa = &*cur;
                let up = (ifa.ifa_flags as i32 & libc::IFF_UP) != 0;
                let loopb = (ifa.ifa_flags as i32 & libc::IFF_LOOPBACK) != 0;
                if up && !loopb && !ifa.ifa_addr.is_null() && (*ifa.ifa_addr).sa_family as i32 == libc::AF_INET {
                    let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                    let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                    push_ip(ip);
                }
                cur = ifa.ifa_next;
            }
            libc::freeifaddrs(ifap);
        }
    }

    candidates.sort_by_key(|(prio, idx, _)| (*prio, *idx));
    candidates
        .into_iter()
        .take(3)
        .map(|(_, _, ip)| ip.to_string())
        .collect()
}

fn generate_pin() -> Result<String, String> {
    let mut rnd = [0u8; 8];
    getrandom::getrandom(&mut rnd).map_err(|e| format!("csprng: {e}"))?;
    Ok(rnd
        .iter()
        .map(|b| PIN_ALPHABET[(*b as usize) % PIN_ALPHABET.len()] as char)
        .collect())
}

fn compress_lan_payload(payload: &LanTransferPayload) -> Result<Vec<u8>, String> {
    let raw = serde_json::to_vec(payload).map_err(|e| format!("json serialize: {e}"))?;
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&raw).map_err(|e| format!("gzip encode: {e}"))?;
    gz.finish().map_err(|e| format!("gzip finish: {e}"))
}

fn encrypt_compressed_lan_payload(key: &[u8; 32], compressed: &[u8]) -> Result<Vec<u8>, String> {
    let mut nonce = [0u8; 24];
    getrandom::getrandom(&mut nonce).map_err(|e| format!("csprng: {e}"))?;
    let cipher = XChaCha20Poly1305::new(key.into());
    let ct = cipher
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: compressed, aad: AAD_LAN_V2 })
        .map_err(|_| "local transfer encryption failed".to_string())?;

    let mut frame = Vec::with_capacity(24 + ct.len());
    frame.extend_from_slice(&nonce);
    frame.extend_from_slice(&ct);
    if frame.len() > MAX_LAN_BODY {
        return Err("Library snapshot exceeds 64 MB local transfer limit".into());
    }
    Ok(frame)
}

pub fn seal_lan_payload(key: &[u8; 32], payload: &LanTransferPayload) -> Result<Vec<u8>, String> {
    let mut compressed = compress_lan_payload(payload)?;
    let frame = encrypt_compressed_lan_payload(key, &compressed);
    compressed.zeroize();
    frame
}

pub fn open_lan_payload(key: &[u8; 32], frame: &[u8]) -> Result<LanTransferPayload, String> {
    open_lan_payload_with_limit(key, frame, MAX_DECOMPRESSED_LAN_BODY)
}

pub(crate) fn open_lan_payload_with_limit(
    key: &[u8; 32],
    frame: &[u8],
    max_decompressed: u64,
) -> Result<LanTransferPayload, String> {
    if frame.len() < 24 + 16 {
        return Err("Truncated transfer frame".into());
    }
    let (nonce, ct) = frame.split_at(24);
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut compressed = cipher
        .decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad: AAD_LAN_V2 })
        .map_err(|_| "Invalid pairing code or tampered transfer".to_string())?;

    let mut raw = Vec::new();
    let res = {
        let mut limited = GzDecoder::new(compressed.as_slice()).take(max_decompressed + 1);
        limited.read_to_end(&mut raw)
    };
    compressed.zeroize();
    if let Err(e) = res {
        raw.zeroize();
        return Err(format!("Corrupted transfer gzip data: {e}"));
    }
    if (raw.len() as u64) > max_decompressed {
        raw.zeroize();
        return Err("Decompressed transfer exceeds size limit".into());
    }
    let decoded = serde_json::from_slice(&raw).map_err(|e| format!("Invalid transfer payload: {e}"));
    raw.zeroize();
    decoded
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadErr {
    Cancelled,
    Timeout,
    Eof,
    Io,
}

fn read_exact_with_limits(
    stream: &mut TcpStream,
    buf: &mut [u8],
    io_timeout: Duration,
    total_deadline: Duration,
    cancel: &AtomicBool,
) -> Result<(), ReadErr> {
    let start = Instant::now();
    let deadline = start + total_deadline;
    let mut last_progress = start;
    let mut pos = 0usize;
    while pos < buf.len() {
        if cancel.load(Ordering::SeqCst) {
            return Err(ReadErr::Cancelled);
        }
        let now = Instant::now();
        if now >= deadline || now.duration_since(last_progress) >= io_timeout {
            return Err(ReadErr::Timeout);
        }
        let rem_deadline = deadline.saturating_duration_since(now);
        let rem_idle = io_timeout.saturating_sub(now.duration_since(last_progress));
        let step = rem_deadline
            .min(rem_idle)
            .min(Duration::from_millis(200))
            .max(Duration::from_millis(1));
        let _ = stream.set_read_timeout(Some(step));
        match stream.read(&mut buf[pos..]) {
            Ok(0) => return Err(ReadErr::Eof),
            Ok(n) => {
                pos += n;
                last_progress = Instant::now();
            }
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => return Err(ReadErr::Io),
        }
    }
    Ok(())
}

fn read_body_streaming(
    stream: &mut TcpStream,
    total_len: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, ReadErr> {
    let start = Instant::now();
    let deadline = start + TRANSFER_TOTAL_DEADLINE;
    let mut last_progress = start;
    let mut body = Vec::new();
    let mut chunk = vec![0u8; READ_CHUNK_BYTES];

    while body.len() < total_len {
        if cancel.load(Ordering::SeqCst) {
            body.zeroize();
            return Err(ReadErr::Cancelled);
        }
        let now = Instant::now();
        if now >= deadline || now.duration_since(last_progress) >= TRANSFER_IO_TIMEOUT {
            body.zeroize();
            return Err(ReadErr::Timeout);
        }
        let rem_deadline = deadline.saturating_duration_since(now);
        let rem_idle = TRANSFER_IO_TIMEOUT.saturating_sub(now.duration_since(last_progress));
        let step = rem_deadline
            .min(rem_idle)
            .min(Duration::from_millis(200))
            .max(Duration::from_millis(1));
        let _ = stream.set_read_timeout(Some(step));

        let want = (total_len - body.len()).min(READ_CHUNK_BYTES);
        match stream.read(&mut chunk[..want]) {
            Ok(0) => {
                body.zeroize();
                return Err(ReadErr::Eof);
            }
            Ok(n) => {
                body.extend_from_slice(&chunk[..n]);
                last_progress = Instant::now();
            }
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => {
                body.zeroize();
                return Err(ReadErr::Io);
            }
        }
    }
    chunk.zeroize();
    Ok(body)
}

fn sender_read_exact(stream: &mut TcpStream, buf: &mut [u8], timeout: Duration) -> Result<(), ReadErr> {
    let cancel = AtomicBool::new(false);
    read_exact_with_limits(stream, buf, timeout, timeout, &cancel)
}

enum SendAttemptErr {
    ConnectOrProbeFailed,
    AuthFailed,
    TransferFailed(String),
}

fn try_send_to_ip(
    ip: &str,
    target: &LanTarget,
    compressed_payload: &[u8],
    title_count: usize,
) -> Result<String, SendAttemptErr> {
    let addr: SocketAddr = format!("{ip}:{}", target.port)
        .parse()
        .map_err(|_| SendAttemptErr::ConnectOrProbeFailed)?;
    let mut stream =
        TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|_| SendAttemptErr::ConnectOrProbeFailed)?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(HANDSHAKE_IO_TIMEOUT));

    let mode = target.mode();
    let (spake_state, msg_a) = Spake2::<Ed25519Group>::start_a(
        &Password::new(target.password_bytes()),
        &Identity::new(mode.sender_id()),
        &Identity::new(mode.receiver_id()),
    );
    if msg_a.len() != SPAKE_MSG_LEN {
        return Err(SendAttemptErr::TransferFailed("Unexpected SPAKE2 key size".into()));
    }

    // 1. ClientHello: HLN2 || mode(1) || len(1 == 33) || msg_a(33)
    let mut client_hello = [0u8; 6 + SPAKE_MSG_LEN];
    client_hello[..4].copy_from_slice(LAN_MAGIC);
    client_hello[4] = mode.byte();
    client_hello[5] = SPAKE_MSG_LEN as u8;
    client_hello[6..].copy_from_slice(&msg_a);
    stream
        .write_all(&client_hello)
        .and_then(|_| stream.flush())
        .map_err(|_| SendAttemptErr::ConnectOrProbeFailed)?;

    // 2. ServerHello: HLN2 || len(1 == 33) || msg_b(33) || recv_confirm(32)
    let mut server_hdr = [0u8; 5];
    if sender_read_exact(&mut stream, &mut server_hdr, HANDSHAKE_IO_TIMEOUT).is_err() {
        return Err(SendAttemptErr::ConnectOrProbeFailed);
    }
    if &server_hdr[..4] != LAN_MAGIC || server_hdr[4] as usize != SPAKE_MSG_LEN {
        return Err(SendAttemptErr::ConnectOrProbeFailed);
    }
    let mut server_rest = [0u8; SPAKE_MSG_LEN + 32];
    if sender_read_exact(&mut stream, &mut server_rest, HANDSHAKE_TOTAL_DEADLINE).is_err() {
        return Err(SendAttemptErr::ConnectOrProbeFailed);
    }
    let msg_b = &server_rest[..SPAKE_MSG_LEN];
    let server_confirm = &server_rest[SPAKE_MSG_LEN..];

    let shared = spake_state
        .finish(msg_b)
        .map_err(|_| SendAttemptErr::AuthFailed)?;
    let keys = derive_session_keys(shared, mode, target.port, &msg_a, msg_b);

    // Authenticate the receiver BEFORE sending ClientConfirm or any library payload bytes.
    if !bool::from(server_confirm.ct_eq(&keys.recv_confirm)) {
        return Err(SendAttemptErr::AuthFailed);
    }

    // 3. Encrypt pre-compressed payload & send ClientConfirm || frame_len(4 BE) || encrypted frame
    let mut frame = encrypt_compressed_lan_payload(&keys.data_key, compressed_payload)
        .map_err(SendAttemptErr::TransferFailed)?;
    let _ = stream.set_write_timeout(Some(TRANSFER_IO_TIMEOUT));
    let len_bytes = (frame.len() as u32).to_be_bytes();
    let write_res = stream
        .write_all(&keys.send_confirm)
        .and_then(|_| stream.write_all(&len_bytes))
        .and_then(|_| stream.write_all(&frame))
        .and_then(|_| stream.flush());
    frame.zeroize();
    if write_res.is_err() {
        return Err(SendAttemptErr::TransferFailed(
            "Failed to send encrypted transfer to the other device".into(),
        ));
    }

    // 4. ServerAck: 0x00 || ack_mac(32)
    let mut ack = [0u8; 33];
    if sender_read_exact(&mut stream, &mut ack, TRANSFER_IO_TIMEOUT).is_err() {
        return Err(SendAttemptErr::TransferFailed(
            "Other device disconnected before confirming import".into(),
        ));
    }
    if ack[0] != 0x00 || !bool::from(ack[1..].ct_eq(&keys.ack_mac)) {
        return Err(SendAttemptErr::TransferFailed(
            "Other device failed transfer confirmation".into(),
        ));
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);

    Ok(format!("Sent {title_count} titles to {ip}"))
}

/// Sends a mutually-authenticated encrypted snapshot + optional sync settings over LAN to the QR/PIN target.
pub fn send_lan_transfer(raw_target: &str, payload: &LanTransferPayload) -> Result<String, String> {
    let target = LanTarget::parse(raw_target)?;
    // Serialize & gzip-compress ONCE before opening the TCP socket so slow/large libraries never
    // stall the receiver's handshake deadline waiting for ClientConfirm.
    let mut compressed = compress_lan_payload(payload)?;
    let title_count = payload.snapshot.manga.len();
    for ip in &target.ips {
        match try_send_to_ip(ip, &target, &compressed, title_count) {
            Ok(msg) => {
                compressed.zeroize();
                return Ok(msg);
            }
            Err(SendAttemptErr::ConnectOrProbeFailed) => continue,
            Err(SendAttemptErr::AuthFailed) => {
                compressed.zeroize();
                return Err("Invalid pairing code or untrusted device".into());
            }
            Err(SendAttemptErr::TransferFailed(msg)) => {
                compressed.zeroize();
                return Err(msg);
            }
        }
    }
    compressed.zeroize();
    Err("Couldn't reach the other device. Make sure both devices are on the same Wi-Fi network.".into())
}

#[derive(Default)]
struct TrackerState {
    active_total: usize,
    active_by_ip: HashMap<IpAddr, usize>,
    bad_by_ip: HashMap<IpAddr, usize>,
    bad_total: usize,
}

enum AcquireOutcome {
    Acquired,
    Busy,
    BannedIp,
    FloodShutdown,
}

#[derive(Clone, Default)]
struct IpTracker {
    inner: Arc<Mutex<TrackerState>>,
}

impl IpTracker {
    fn try_acquire(&self, ip: IpAddr) -> AcquireOutcome {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if st.bad_total >= LAN_MAX_BAD_CONNS_TOTAL {
            return AcquireOutcome::FloodShutdown;
        }
        if st.bad_by_ip.get(&ip).copied().unwrap_or(0) >= LAN_MAX_BAD_CONNS_PER_IP {
            return AcquireOutcome::BannedIp;
        }
        if st.active_total >= LAN_MAX_CONCURRENT_CONNS {
            return AcquireOutcome::Busy;
        }
        let active_ip = st.active_by_ip.get(&ip).copied().unwrap_or(0);
        if active_ip >= LAN_MAX_ACTIVE_PER_IP {
            return AcquireOutcome::Busy;
        }
        st.active_total += 1;
        *st.active_by_ip.entry(ip).or_insert(0) += 1;
        AcquireOutcome::Acquired
    }

    fn release(&self, ip: IpAddr, record_bad: bool) -> bool {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.active_total = st.active_total.saturating_sub(1);
        if let Some(cnt) = st.active_by_ip.get_mut(&ip) {
            *cnt = cnt.saturating_sub(1);
            if *cnt == 0 {
                st.active_by_ip.remove(&ip);
            }
        }
        if record_bad {
            *st.bad_by_ip.entry(ip).or_insert(0) += 1;
            st.bad_total += 1;
        }
        st.bad_total >= LAN_MAX_BAD_CONNS_TOTAL
    }
}

struct ConnGuard {
    tracker: IpTracker,
    ip: IpAddr,
    record_bad: bool,
    cancel: Arc<AtomicBool>,
    error_emitted: Arc<AtomicBool>,
    completed: Arc<AtomicBool>,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        let flood = self.tracker.release(self.ip, self.record_bad);
        if flood
            && !self.completed.load(Ordering::SeqCst)
            && !self.error_emitted.swap(true, Ordering::SeqCst)
        {
            (self.emit)(Event::LanReceiveError(
                "Too many invalid connections; pairing closed".into(),
            ));
            self.cancel.store(true, Ordering::SeqCst);
        }
    }
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
struct ReceiverSecrets {
    qr_key: [u8; 32],
    pin: String,
    #[zeroize(skip)]
    port: u16,
}

impl ReceiverSecrets {
    fn password_for(&self, mode: LanMode) -> &[u8] {
        match mode {
            LanMode::Qr => &self.qr_key,
            LanMode::Pin => self.pin.as_bytes(),
        }
    }
}

struct AcceptCtx {
    secrets: Arc<ReceiverSecrets>,
    tracker: IpTracker,
    auth_started: Arc<AtomicUsize>,
    auth_failed: Arc<AtomicUsize>,
    completed: Arc<AtomicBool>,
    error_emitted: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
}

impl AcceptCtx {
    fn trigger_lockout(&self, msg: &str) {
        if !self.completed.load(Ordering::SeqCst) && !self.error_emitted.swap(true, Ordering::SeqCst) {
            (self.emit)(Event::LanReceiveError(msg.to_string()));
        }
        self.cancel.store(true, Ordering::SeqCst);
    }

    fn record_auth_failure(&self) {
        let fails = self.auth_failed.fetch_add(1, Ordering::SeqCst) + 1;
        if fails >= LAN_MAX_FAILS && !self.completed.load(Ordering::SeqCst) {
            self.trigger_lockout("Too many invalid attempts; pairing closed");
        }
    }
}

/// Active ephemeral mutually-authenticated LAN pairing receiver.
pub struct LanReceiver {
    cancel: Arc<AtomicBool>,
    handle: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl LanReceiver {
    pub fn cancel_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn join(&self) {
        if let Some(h) = self.handle.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = h.join();
        }
    }

    /// Starts an ephemeral receiver bound on `0.0.0.0:0` using discovered local LAN IPs.
    pub fn start(emit: Arc<dyn Fn(Event) + Send + Sync>) -> Result<(LanSessionInfo, Self), String> {
        let ips = local_lan_ipv4s();
        if ips.is_empty() {
            return Err("No local Wi-Fi or LAN connection found. Connect both devices to the same network.".into());
        }
        Self::start_with_bind("0.0.0.0:0", ips, LAN_TTL, emit)
    }

    /// Starts an ephemeral receiver on `127.0.0.1:0` for loopback tests.
    #[cfg(test)]
    pub(crate) fn start_loopback(
        ttl: Duration,
        emit: Arc<dyn Fn(Event) + Send + Sync>,
    ) -> Result<(LanSessionInfo, Self), String> {
        Self::start_with_bind("127.0.0.1:0", vec!["127.0.0.1".into()], ttl, emit)
    }

    fn start_with_bind(
        bind_addr: &str,
        ips: Vec<String>,
        ttl: Duration,
        emit: Arc<dyn Fn(Event) + Send + Sync>,
    ) -> Result<(LanSessionInfo, Self), String> {
        let listener = TcpListener::bind(bind_addr)
            .map_err(|e| format!("Couldn't start local pairing listener: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Listener setup failed: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Listener address unavailable: {e}"))?
            .port();

        let mut qr_key = [0u8; 32];
        getrandom::getrandom(&mut qr_key).map_err(|e| format!("csprng: {e}"))?;
        let pin = generate_pin()?;

        let qr_text = format!("hololan1://{}:{port}#{}", ips.join(","), B64_URL.encode(qr_key));
        let manual_code = format!("{}:{port}-{pin}", ips[0]);
        let qr = QrMatrix::encode(&qr_text)?;
        let info = LanSessionInfo { qr_text, manual_code, qr, ips, port };

        let secrets = Arc::new(ReceiverSecrets { qr_key, pin, port });
        qr_key.zeroize();

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let handle = std::thread::Builder::new()
            .name("holo-lan-recv".into())
            .spawn(move || serve_receiver(listener, secrets, ttl, cancel_bg, emit))
            .map_err(|e| format!("Couldn't spawn pairing thread: {e}"))?;

        Ok((info, Self { cancel, handle: Mutex::new(Some(handle)) }))
    }
}

fn serve_receiver(
    listener: TcpListener,
    secrets: Arc<ReceiverSecrets>,
    ttl: Duration,
    cancel: Arc<AtomicBool>,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
) {
    let deadline = Instant::now() + ttl;
    let ctx = Arc::new(AcceptCtx {
        secrets,
        tracker: IpTracker::default(),
        auth_started: Arc::new(AtomicUsize::new(0)),
        auth_failed: Arc::new(AtomicUsize::new(0)),
        completed: Arc::new(AtomicBool::new(false)),
        error_emitted: Arc::new(AtomicBool::new(false)),
        cancel,
        emit,
    });

    loop {
        if ctx.cancel.load(Ordering::SeqCst) || ctx.completed.load(Ordering::SeqCst) {
            break;
        }
        if Instant::now() >= deadline {
            if !ctx.completed.load(Ordering::SeqCst)
                && !ctx.error_emitted.swap(true, Ordering::SeqCst)
            {
                (ctx.emit)(Event::LanReceiveError(
                    "Pairing QR code expired. Open again to retry.".into(),
                ));
            }
            ctx.cancel.store(true, Ordering::SeqCst);
            break;
        }
        match listener.accept() {
            Ok((stream, addr)) => {
                let ip = addr.ip();
                match ctx.tracker.try_acquire(ip) {
                    AcquireOutcome::Acquired => {
                        let c = Arc::clone(&ctx);
                        let _ = std::thread::Builder::new()
                            .name("holo-lan-conn".into())
                            .spawn(move || handle_client(stream, ip, c));
                    }
                    AcquireOutcome::FloodShutdown => {
                        drop(stream);
                        ctx.trigger_lockout("Too many invalid connections; pairing closed");
                        break;
                    }
                    AcquireOutcome::BannedIp | AcquireOutcome::Busy => {
                        drop(stream);
                    }
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(ACCEPT_POLL_INTERVAL);
            }
            Err(_) => {
                std::thread::sleep(ACCEPT_POLL_INTERVAL);
            }
        }
    }

    drop(listener);
}

fn handle_client(mut stream: TcpStream, ip: IpAddr, ctx: Arc<AcceptCtx>) {
    let mut guard = ConnGuard {
        tracker: ctx.tracker.clone(),
        ip,
        record_bad: true,
        cancel: Arc::clone(&ctx.cancel),
        error_emitted: Arc::clone(&ctx.error_emitted),
        completed: Arc::clone(&ctx.completed),
        emit: Arc::clone(&ctx.emit),
    };

    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(HANDSHAKE_IO_TIMEOUT));

    // 1. Read fixed 6-byte ClientHello prefix: HLN2 || mode(1) || len(1)
    let mut hdr = [0u8; 6];
    if read_exact_with_limits(
        &mut stream,
        &mut hdr,
        HANDSHAKE_IO_TIMEOUT,
        HANDSHAKE_TOTAL_DEADLINE,
        &ctx.cancel,
    )
    .is_err()
    {
        return;
    }
    if &hdr[..4] != LAN_MAGIC {
        return;
    }
    let Some(mode) = LanMode::from_byte(hdr[4]) else {
        return;
    };
    if hdr[5] as usize != SPAKE_MSG_LEN {
        return;
    }

    let mut msg_a = [0u8; SPAKE_MSG_LEN];
    if read_exact_with_limits(
        &mut stream,
        &mut msg_a,
        HANDSHAKE_IO_TIMEOUT,
        HANDSHAKE_TOTAL_DEADLINE,
        &ctx.cancel,
    )
    .is_err()
    {
        return;
    }

    if ctx.cancel.load(Ordering::SeqCst) || ctx.completed.load(Ordering::SeqCst) {
        guard.record_bad = false;
        return;
    }

    // Reserve an auth slot BEFORE sending any SPAKE2 server message back.
    let attempt = ctx.auth_started.fetch_add(1, Ordering::SeqCst) + 1;
    if attempt > LAN_MAX_FAILS {
        ctx.trigger_lockout("Too many invalid attempts; pairing closed");
        return;
    }

    let (spake_state, msg_b) = Spake2::<Ed25519Group>::start_b(
        &Password::new(ctx.secrets.password_for(mode)),
        &Identity::new(mode.sender_id()),
        &Identity::new(mode.receiver_id()),
    );
    if msg_b.len() != SPAKE_MSG_LEN {
        ctx.record_auth_failure();
        return;
    }
    let Ok(shared) = spake_state.finish(&msg_a) else {
        ctx.record_auth_failure();
        return;
    };
    let keys = derive_session_keys(shared, mode, ctx.secrets.port, &msg_a, &msg_b);

    // 2. ServerHello: HLN2 || len(1 == 33) || msg_b(33) || recv_confirm(32)
    let mut server_hello = [0u8; 5 + SPAKE_MSG_LEN + 32];
    server_hello[..4].copy_from_slice(LAN_MAGIC);
    server_hello[4] = SPAKE_MSG_LEN as u8;
    server_hello[5..5 + SPAKE_MSG_LEN].copy_from_slice(&msg_b);
    server_hello[5 + SPAKE_MSG_LEN..].copy_from_slice(&keys.recv_confirm);
    if stream
        .write_all(&server_hello)
        .and_then(|_| stream.flush())
        .is_err()
    {
        ctx.record_auth_failure();
        return;
    }

    // 3. ClientConfirm(32) || frame_len(4 BE) BEFORE any payload allocation!
    let mut confirm_and_len = [0u8; 36];
    if read_exact_with_limits(
        &mut stream,
        &mut confirm_and_len,
        HANDSHAKE_IO_TIMEOUT,
        HANDSHAKE_TOTAL_DEADLINE,
        &ctx.cancel,
    )
    .is_err()
    {
        ctx.record_auth_failure();
        return;
    }
    if !bool::from(confirm_and_len[..32].ct_eq(&keys.send_confirm)) {
        ctx.record_auth_failure();
        return;
    }

    let frame_len = u32::from_be_bytes([
        confirm_and_len[32],
        confirm_and_len[33],
        confirm_and_len[34],
        confirm_and_len[35],
    ]) as usize;
    if !(24 + 16..=MAX_LAN_BODY).contains(&frame_len) {
        return;
    }

    // Stream encrypted body in bounded 64 KiB chunks.
    let Ok(mut body) = read_body_streaming(&mut stream, frame_len, &ctx.cancel) else {
        return;
    };
    let open_res = open_lan_payload(&keys.data_key, &body);
    body.zeroize();
    let Ok(payload) = open_res else {
        ctx.record_auth_failure();
        return;
    };

    if ctx
        .completed
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        guard.record_bad = false;
        return;
    }

    guard.record_bad = false;
    let mut ack = [0u8; 33];
    ack[0] = 0x00;
    ack[1..].copy_from_slice(&keys.ack_mac);
    let _ = stream.set_write_timeout(Some(HANDSHAKE_IO_TIMEOUT));
    let _ = stream.write_all(&ack).and_then(|_| stream.flush());
    // Graceful half-close + brief drain so the sender reads ServerAck before the socket closes.
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
    let _ = stream.read(&mut [0u8; 1]);

    (ctx.emit)(Event::LanReceived { payload });
    ctx.cancel.store(true, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{SnapshotManga, SnapshotRepo, SnapshotSource};
    use std::sync::mpsc;

    fn sample_payload() -> LanTransferPayload {
        LanTransferPayload {
            version: 1,
            created_ms: 1_797_350_000_000,
            device_name: "Pixel Phone".into(),
            include_private: false,
            snapshot: SnapshotPayload {
                version: 1,
                created_ms: 1_797_350_000_000,
                categories: Vec::new(),
                repos: vec![SnapshotRepo {
                    url: "https://example.com/index.json".into(),
                    name: "Official".into(),
                    sides: 3,
                }],
                backup_sources: vec![SnapshotSource {
                    source_id: 2499283573021220255,
                    name: "MangaDex".into(),
                }],
                installed_pkgs: vec!["eu.kanade.tachiyomi.extension.all.mangadex".into()],
                manga: vec![SnapshotManga {
                    source_id: 2499283573021220255,
                    url: "/title/abc".into(),
                    title: "Frieren".into(),
                    in_library: true,
                    ..Default::default()
                }],
                tombstones: Vec::new(),
                ..Default::default()
            },
            needed_source_ids: vec![2499283573021220255],
            sync_settings: Some(LanSyncSettings {
                sync_url: "http://192.168.1.1:8787".into(),
                passphrase: Some("super-secret-passphrase-123".into()),
                access_key: Some("router-key".into()),
                include_private: true,
                auto_sync: true,
            }),
        }
    }

    #[test]
    fn qr_matrix_and_target_parse_roundtrip() {
        let key = [0x42u8; 32];
        let uri = format!("hololan1://192.168.1.50,10.0.0.5:48123#{}", B64_URL.encode(key));
        let qr = QrMatrix::encode(&uri).unwrap();
        assert!(qr.size >= 21);
        assert_eq!(qr.dark.len(), qr.size * qr.size);

        let parsed = LanTarget::parse(&uri).unwrap();
        assert_eq!(parsed.ips, vec!["192.168.1.50", "10.0.0.5"]);
        assert_eq!(parsed.port, 48123);
        assert_eq!(parsed.mode(), LanMode::Qr);
        assert_eq!(parsed.password_bytes(), &key);

        let pin = LanTarget::parse("192.168.1.50:48123-ab34ef78").unwrap();
        assert_eq!(pin.ips, vec!["192.168.1.50"]);
        assert_eq!(pin.port, 48123);
        assert_eq!(pin.mode(), LanMode::Pin);
        let pin_upper = LanTarget::parse("192.168.1.50:48123-AB34EF78").unwrap();
        assert_eq!(pin.password_bytes(), pin_upper.password_bytes());

        assert!(LanTarget::parse("not-valid").is_err());
        assert!(LanTarget::parse("192.168.1.50:0-ABCD2345").is_err());
        assert!(LanTarget::parse("192.168.1.50:1234-SHORT").is_err());
        assert!(LanTarget::parse("hololan1://192.168.1.50:1234#bad").is_err());
    }

    #[test]
    fn loopback_qr_transfer_roundtrip() {
        let (tx, rx) = mpsc::channel();
        let emit = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let (info, recv) = LanReceiver::start_loopback(Duration::from_secs(10), emit).unwrap();
        let sent = sample_payload();
        let msg = send_lan_transfer(&info.qr_text, &sent).unwrap();
        assert!(msg.contains("127.0.0.1"));
        let ev = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let Event::LanReceived { payload } = ev else {
            panic!("expected LanReceived, got {ev:?}");
        };
        assert_eq!(payload, sent);
        recv.join();
        assert!(TcpStream::connect(("127.0.0.1", info.port)).is_err());
    }

    #[test]
    fn loopback_manual_pin_transfer_roundtrip() {
        let (tx, rx) = mpsc::channel();
        let emit = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let (info, recv) = LanReceiver::start_loopback(Duration::from_secs(10), emit).unwrap();
        let sent = sample_payload();
        let msg = send_lan_transfer(&info.manual_code.to_lowercase(), &sent).unwrap();
        assert!(msg.contains("127.0.0.1"));
        let Event::LanReceived { payload } = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!("expected LanReceived");
        };
        assert_eq!(payload, sent);
        recv.join();
        assert!(TcpStream::connect(("127.0.0.1", info.port)).is_err());
    }

    #[test]
    fn wrong_key_tampered_frame_and_three_failures_auto_close() {
        let (tx, rx) = mpsc::channel();
        let emit = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let (info, recv) = LanReceiver::start_loopback(Duration::from_secs(10), emit).unwrap();

        let wrong_pin = format!("127.0.0.1:{}-ZZZZZZZZ", info.port);
        let payload = sample_payload();
        for _ in 0..2 {
            let err = send_lan_transfer(&wrong_pin, &payload).unwrap_err();
            assert!(err.contains("Invalid") || err.contains("untrusted"), "{err}");
            std::thread::sleep(Duration::from_millis(20));
        }
        let wrong_qr = format!("hololan1://127.0.0.1:{}#{}", info.port, B64_URL.encode([0x99u8; 32]));
        let err3 = send_lan_transfer(&wrong_qr, &payload).unwrap_err();
        assert!(err3.contains("Invalid") || err3.contains("untrusted"), "{err3}");

        let ev = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(ev, Event::LanReceiveError(_)), "expected LanReceiveError, got {ev:?}");
        recv.join();
        assert!(TcpStream::connect(("127.0.0.1", info.port)).is_err());
    }

    #[test]
    fn http_scanner_and_garbage_get_zero_bytes_and_ban_attacker_ip() {
        let (tx, _rx) = mpsc::channel();
        let emit = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let (info, recv) = LanReceiver::start_loopback(Duration::from_secs(10), emit).unwrap();

        for _ in 0..LAN_MAX_BAD_CONNS_PER_IP {
            let mut s = TcpStream::connect(("127.0.0.1", info.port)).unwrap();
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            s.write_all(b"GET /v1/lan-ping HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
            let mut resp = Vec::new();
            let _ = s.read_to_end(&mut resp);
            assert!(resp.is_empty(), "expected zero bytes leaked to HTTP scanner, got {resp:?}");
        }

        // Subsequent connection from the banned loopback IP should close immediately with 0 bytes
        // even if it sends a well-formed HLN2 prefix.
        let mut banned_sock = TcpStream::connect(("127.0.0.1", info.port)).unwrap();
        let _ = banned_sock.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = banned_sock.write_all(&[b'H', b'L', b'N', b'2', 0x01, 33]);
        let mut resp = Vec::new();
        let _ = banned_sock.read_to_end(&mut resp);
        assert!(resp.is_empty(), "banned IP must receive zero bytes");

        recv.cancel();
        recv.join();
    }

    #[test]
    fn slowloris_attacker_does_not_block_legitimate_transfer_or_cancel() {
        let (tx, _rx) = mpsc::channel();
        let emit = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let (info, recv) = LanReceiver::start_loopback(Duration::from_secs(10), emit).unwrap();

        // Keep an idle slowloris socket connected and silent.
        let _slowloris = TcpStream::connect(("127.0.0.1", info.port)).unwrap();
        let t0 = Instant::now();
        recv.cancel();
        recv.join();
        assert!(
            t0.elapsed() < Duration::from_secs(1),
            "cancel/join must not wait on idle client ({:?})",
            t0.elapsed()
        );
        assert!(TcpStream::connect(("127.0.0.1", info.port)).is_err());

        // Separate check: idle slowloris does not block another connection's accept path.
        let (tx2, rx2) = mpsc::channel();
        let emit2 = Arc::new(move |ev| {
            let _ = tx2.send(ev);
        });
        let (info2, recv2) = LanReceiver::start_loopback(Duration::from_secs(10), emit2).unwrap();
        let _idle2 = TcpStream::connect(("127.0.0.1", info2.port)).unwrap();
        let sent = sample_payload();
        send_lan_transfer(&info2.qr_text, &sent).unwrap();
        let ev = rx2.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(ev, Event::LanReceived { .. }));
        recv2.join();
    }

    #[test]
    fn fake_receiver_mitm_gets_zero_library_bytes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();

        let mitm = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut ch = [0u8; 6 + SPAKE_MSG_LEN];
            stream.read_exact(&mut ch).unwrap();
            // Send syntactically valid HLN2 ServerHello with wrong/forged keys.
            let (_st, bogus_b) = Spake2::<Ed25519Group>::start_b(
                &Password::new(b"attacker-guess"),
                &Identity::new(LanMode::Pin.sender_id()),
                &Identity::new(LanMode::Pin.receiver_id()),
            );
            let mut sh = [0u8; 5 + SPAKE_MSG_LEN + 32];
            sh[..4].copy_from_slice(LAN_MAGIC);
            sh[4] = SPAKE_MSG_LEN as u8;
            sh[5..5 + SPAKE_MSG_LEN].copy_from_slice(&bogus_b);
            sh[5 + SPAKE_MSG_LEN..].copy_from_slice(&[0xAAu8; 32]);
            stream.write_all(&sh).unwrap();
            stream.flush().unwrap();

            let mut leftover = Vec::new();
            let _ = stream.read_to_end(&mut leftover);
            let _ = tx.send(leftover);
        });

        let code = format!("127.0.0.1:{port}-ABCD2345");
        let err = send_lan_transfer(&code, &sample_payload()).unwrap_err();
        assert!(err.contains("Invalid") || err.contains("untrusted"), "{err}");

        let received_after_hello = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(
            received_after_hello.is_empty(),
            "sender must abort before sending ClientConfirm or payload bytes, got {} bytes",
            received_after_hello.len()
        );
        mitm.join().unwrap();
    }

    #[test]
    fn disconnect_after_server_hello_counts_against_attempt_limit() {
        let (tx, rx) = mpsc::channel();
        let emit = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let (info, recv) = LanReceiver::start_loopback(Duration::from_secs(10), emit).unwrap();

        for i in 0..LAN_MAX_FAILS {
            let mut s = TcpStream::connect(("127.0.0.1", info.port)).unwrap();
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let (_st, msg_a) = Spake2::<Ed25519Group>::start_a(
                &Password::new(b"WRONGPIN"),
                &Identity::new(LanMode::Pin.sender_id()),
                &Identity::new(LanMode::Pin.receiver_id()),
            );
            let mut ch = [0u8; 6 + SPAKE_MSG_LEN];
            ch[..4].copy_from_slice(LAN_MAGIC);
            ch[4] = LanMode::Pin.byte();
            ch[5] = SPAKE_MSG_LEN as u8;
            ch[6..].copy_from_slice(&msg_a);
            s.write_all(&ch).unwrap();
            let mut sh = [0u8; 5 + SPAKE_MSG_LEN + 32];
            s.read_exact(&mut sh).unwrap_or_else(|e| panic!("probe {i} failed to read ServerHello: {e}"));
            drop(s);
            std::thread::sleep(Duration::from_millis(20));
        }

        let ev = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(ev, Event::LanReceiveError(_)), "expected lockout, got {ev:?}");
        recv.join();
        assert!(TcpStream::connect(("127.0.0.1", info.port)).is_err());
    }

    #[test]
    fn gzip_decompression_bomb_is_rejected() {
        let key = [0x55u8; 32];
        let mut payload = sample_payload();
        payload.device_name = "A".repeat(4096);
        let frame = seal_lan_payload(&key, &payload).unwrap();
        let err = open_lan_payload_with_limit(&key, &frame, 1024).unwrap_err();
        assert!(err.contains("size limit"), "{err}");
    }
}
