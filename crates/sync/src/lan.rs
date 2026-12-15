//! Ephemeral local-network (`Wi-Fi` / `LAN`) pairing via QR code or short PIN for one-tap
//! encrypted full-setup transfer from phone to handheld / desktop.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64_URL;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use qrcode::{Color, EcLevel, QrCode};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::proto::{Event, SnapshotPayload};

const AAD_LAN_V1: &[u8] = b"holo-lan-transfer-v1";
const PIN_SALT_PREFIX: &[u8] = b"holo-lan-pin-v1-";
const MAX_LAN_BODY: usize = 64 << 20;
const MAX_HEADER_BYTES: usize = 16 << 10;
const LAN_TTL: Duration = Duration::from_secs(300);
const LAN_MAX_FAILS: usize = 3;
const PIN_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

const ARGON_M_KIB: u32 = 19 * 1024;
const ARGON_T_COST: u32 = 2;
const ARGON_P_COST: u32 = 1;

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

/// Full encrypted setup bundle sent from phone to handheld over the local network.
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

/// Ephemeral pairing info shown on the receiving handheld/desktop while listening.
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
    fn as_header(self) -> &'static str {
        match self {
            Self::Qr => "qr",
            Self::Pin => "pin",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "qr" => Some(Self::Qr),
            "pin" => Some(Self::Pin),
            _ => None,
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

    pub fn encryption_key(&self) -> Result<[u8; 32], String> {
        match &self.secret {
            LanSecret::QrKey(k) => Ok(*k),
            LanSecret::Pin(pin) => derive_pin_key(pin, self.port),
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

fn derive_pin_key(pin: &str, port: u16) -> Result<[u8; 32], String> {
    let mut salt = Vec::with_capacity(PIN_SALT_PREFIX.len() + 2);
    salt.extend_from_slice(PIN_SALT_PREFIX);
    salt.extend_from_slice(&port.to_le_bytes());
    let params = argon2::Params::new(ARGON_M_KIB, ARGON_T_COST, ARGON_P_COST, Some(32))
        .map_err(|e| format!("argon2 params: {e}"))?;
    let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = [0u8; 32];
    argon
        .hash_password_into(pin.as_bytes(), &salt, &mut key)
        .map_err(|e| format!("argon2 hash: {e}"))?;
    Ok(key)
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

pub fn seal_lan_payload(key: &[u8; 32], payload: &LanTransferPayload) -> Result<Vec<u8>, String> {
    let raw = serde_json::to_vec(payload).map_err(|e| format!("json serialize: {e}"))?;
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&raw).map_err(|e| format!("gzip encode: {e}"))?;
    let compressed = gz.finish().map_err(|e| format!("gzip finish: {e}"))?;

    let mut nonce = [0u8; 24];
    getrandom::getrandom(&mut nonce).map_err(|e| format!("csprng: {e}"))?;
    let cipher = XChaCha20Poly1305::new(key.into());
    let ct = cipher
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: &compressed, aad: AAD_LAN_V1 })
        .map_err(|_| "local transfer encryption failed".to_string())?;

    let mut frame = Vec::with_capacity(24 + ct.len());
    frame.extend_from_slice(&nonce);
    frame.extend_from_slice(&ct);
    if frame.len() > MAX_LAN_BODY {
        return Err("Library snapshot exceeds 64 MB local transfer limit".into());
    }
    Ok(frame)
}

pub fn open_lan_payload(key: &[u8; 32], frame: &[u8]) -> Result<LanTransferPayload, String> {
    if frame.len() < 24 + 16 {
        return Err("Truncated transfer frame".into());
    }
    let (nonce, ct) = frame.split_at(24);
    let cipher = XChaCha20Poly1305::new(key.into());
    let compressed = cipher
        .decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad: AAD_LAN_V1 })
        .map_err(|_| "Invalid pairing code or tampered transfer".to_string())?;

    let mut decoder = GzDecoder::new(compressed.as_slice());
    let mut raw = Vec::new();
    decoder
        .read_to_end(&mut raw)
        .map_err(|e| format!("Corrupted transfer gzip data: {e}"))?;
    serde_json::from_slice(&raw).map_err(|e| format!("Invalid transfer payload: {e}"))
}

/// Sends an encrypted snapshot + optional sync settings over LAN to the QR/PIN target.
pub fn send_lan_transfer(raw_target: &str, payload: &LanTransferPayload) -> Result<String, String> {
    let target = LanTarget::parse(raw_target)?;
    let mut key = target.encryption_key()?;
    let frame = seal_lan_payload(&key, payload);
    key.zeroize();
    let frame = frame?;

    let ping_agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(false)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(2)))
        .build()
        .into();

    let mut reachable_ip: Option<String> = None;
    for ip in &target.ips {
        let url = format!("http://{ip}:{}/v1/lan-ping", target.port);
        if let Ok(mut resp) = ping_agent.get(&url).call()
            && resp.status().as_u16() == 200
            && let Ok(body) = resp.body_mut().with_config().limit(4096).read_to_string()
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&body)
            && v["app"].as_str() == Some("holo-manga")
        {
            reachable_ip = Some(ip.clone());
            break;
        }
    }

    let Some(ip) = reachable_ip else {
        return Err("Couldn't reach the other device. Make sure both devices are on the same Wi-Fi network.".into());
    };

    let push_agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(false)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    let url = format!("http://{ip}:{}/v1/lan-transfer", target.port);
    let mut resp = push_agent
        .post(&url)
        .header("Content-Type", "application/octet-stream")
        .header("X-Holo-Lan-Mode", target.mode().as_header())
        .send(frame.as_slice())
        .map_err(|_| "Failed to send transfer to the other device".to_string())?;
    let status = resp.status().as_u16();
    let body = resp
        .body_mut()
        .with_config()
        .limit(8192)
        .read_to_string()
        .unwrap_or_default();
    if !(200..300).contains(&status) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body)
            && let Some(msg) = v.get("error").and_then(|e| e.as_str())
        {
            return Err(msg.to_string());
        }
        return Err(format!("Other device refused transfer (HTTP {status})"));
    }
    Ok(format!("Sent {} titles to {ip}", payload.snapshot.manga.len()))
}

/// Active ephemeral HTTP/1.1 LAN pairing receiver.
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
    pub(crate) fn start_loopback(ttl: Duration, emit: Arc<dyn Fn(Event) + Send + Sync>) -> Result<(LanSessionInfo, Self), String> {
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
        let pin_key = derive_pin_key(&pin, port)?;

        let qr_text = format!("hololan1://{}:{port}#{}", ips.join(","), B64_URL.encode(qr_key));
        let manual_code = format!("{}:{port}-{pin}", ips[0]);
        let qr = QrMatrix::encode(&qr_text)?;
        let info = LanSessionInfo { qr_text, manual_code, qr, ips, port };

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let handle = std::thread::Builder::new()
            .name("holo-lan-recv".into())
            .spawn(move || serve_receiver(listener, qr_key, pin_key, ttl, cancel_bg, emit))
            .map_err(|e| format!("Couldn't spawn pairing thread: {e}"))?;

        Ok((info, Self { cancel, handle: Mutex::new(Some(handle)) }))
    }
}

fn serve_receiver(
    listener: TcpListener,
    mut qr_key: [u8; 32],
    mut pin_key: [u8; 32],
    ttl: Duration,
    cancel: Arc<AtomicBool>,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
) {
    let deadline = Instant::now() + ttl;
    let mut fails = 0usize;

    loop {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        if Instant::now() >= deadline {
            emit(Event::LanReceiveError("Pairing QR code expired. Open again to retry.".into()));
            break;
        }
        match listener.accept() {
            Ok((stream, _addr)) => {
                let outcome = handle_client(stream, &qr_key, &pin_key);
                match outcome {
                    ClientOutcome::Ping => {}
                    ClientOutcome::Done(payload) => {
                        emit(Event::LanReceived { payload });
                        break;
                    }
                    ClientOutcome::AuthFailed => {
                        fails += 1;
                        if fails >= LAN_MAX_FAILS {
                            emit(Event::LanReceiveError("Too many invalid attempts; pairing closed".into()));
                            break;
                        }
                    }
                    ClientOutcome::Ignored => {}
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    qr_key.zeroize();
    pin_key.zeroize();
}

enum ClientOutcome {
    Ping,
    Done(LanTransferPayload),
    AuthFailed,
    Ignored,
}

fn write_http(stream: &mut TcpStream, status: &str, body: &str) {
    let msg = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(msg.as_bytes());
    let _ = stream.flush();
}

fn handle_client(mut stream: TcpStream, qr_key: &[u8; 32], pin_key: &[u8; 32]) -> ClientOutcome {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));

    let Ok(clone) = stream.try_clone() else {
        return ClientOutcome::Ignored;
    };
    let mut reader = BufReader::new(clone);

    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return ClientOutcome::Ignored;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut header_bytes = req_line.len();
    let mut content_len: usize = 0;
    let mut mode = LanMode::Qr;
    loop {
        let mut line = String::new();
        let n = match reader.read_line(&mut line) {
            Ok(n) => n,
            Err(_) => return ClientOutcome::Ignored,
        };
        header_bytes += n;
        if header_bytes > MAX_HEADER_BYTES {
            write_http(&mut stream, "431 Request Header Fields Too Large", "{\"error\":\"headers too large\"}");
            return ClientOutcome::Ignored;
        }
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim();
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(usize::MAX);
            } else if k.eq_ignore_ascii_case("x-holo-lan-mode")
                && let Some(m) = LanMode::parse(v)
            {
                mode = m;
            }
        }
    }

    if method == "GET" && path == "/v1/lan-ping" {
        write_http(&mut stream, "200 OK", "{\"app\":\"holo-manga\",\"v\":1}");
        return ClientOutcome::Ping;
    }

    if method != "POST" || path != "/v1/lan-transfer" {
        write_http(&mut stream, "404 Not Found", "{\"error\":\"not found\"}");
        return ClientOutcome::Ignored;
    }

    if content_len == 0 || content_len > MAX_LAN_BODY {
        write_http(&mut stream, "413 Payload Too Large", "{\"error\":\"payload too large\"}");
        return ClientOutcome::Ignored;
    }

    let mut body = vec![0u8; content_len];
    if reader.read_exact(&mut body).is_err() {
        write_http(&mut stream, "400 Bad Request", "{\"error\":\"incomplete body\"}");
        return ClientOutcome::Ignored;
    }

    let key = match mode {
        LanMode::Qr => qr_key,
        LanMode::Pin => pin_key,
    };

    match open_lan_payload(key, &body) {
        Ok(payload) => {
            write_http(&mut stream, "200 OK", "{\"ok\":true}");
            ClientOutcome::Done(payload)
        }
        Err(_) => {
            write_http(&mut stream, "401 Unauthorized", "{\"error\":\"Invalid pairing code or key\"}");
            ClientOutcome::AuthFailed
        }
    }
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
        assert_eq!(parsed.encryption_key().unwrap(), key);

        let pin = LanTarget::parse("192.168.1.50:48123-ab34ef78").unwrap();
        assert_eq!(pin.ips, vec!["192.168.1.50"]);
        assert_eq!(pin.port, 48123);
        assert_eq!(pin.mode(), LanMode::Pin);
        let pin_upper = LanTarget::parse("192.168.1.50:48123-AB34EF78").unwrap();
        assert_eq!(pin.encryption_key().unwrap(), pin_upper.encryption_key().unwrap());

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
            assert!(err.contains("Invalid") || err.contains("401"), "{err}");
        }
        // Third failed attempt triggers tamper/auth lockout and shuts listener down.
        let wrong_qr = format!("hololan1://127.0.0.1:{}#{}", info.port, B64_URL.encode([0x99u8; 32]));
        let err3 = send_lan_transfer(&wrong_qr, &payload).unwrap_err();
        assert!(err3.contains("Invalid") || err3.contains("401"), "{err3}");

        let ev = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(ev, Event::LanReceiveError(_)), "expected LanReceiveError, got {ev:?}");
        recv.join();
    }
}
