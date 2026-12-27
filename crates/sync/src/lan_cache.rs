//! Direct local-network (LAN / Tailscale) cache & download reuse between paired Holo Manga devices.
//!
//! Strictly local-network only:
//! - NEVER routes media cache requests through Cloudflare or any public internet sync server.
//! - Every discovered or manually entered peer IP is validated through [`is_private_lan_ip`]
//!   (RFC1918, Tailscale CGNAT `100.64.0.0/10`, link-local, ULA IPv6, or loopback).
//! - Authenticated with a domain-separated Bearer token derived from the shared Sync passphrase
//!   (or standalone LAN cache key) and checked in constant time.
//! - Private vault titles (`is_private != 0` in `manga.db`) are NEVER served over LAN.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use crate::crypto::LanCacheKeys;
use crate::lan::local_lan_ipv4s;

/// UDP port for zero-config LAN cache peer discovery beacons and probes.
pub const LAN_CACHE_UDP_PORT: u16 = 48220;
/// Preferred TCP port for the direct LAN cache HTTP/1.1 server (falls back to ephemeral `:0`).
pub const LAN_CACHE_TCP_PORT: u16 = 48221;

const PROBE_PREFIX: &[u8] = b"HOLO_CACHE_WHO1 ";
const WAKE_TOKEN: &[u8] = b"WAKE";
const MAX_CONCURRENT_CONNS: usize = 16;
const CONNECT_TIMEOUT: Duration = Duration::from_millis(600);
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const HEAD_READ_TIMEOUT: Duration = Duration::from_millis(900);
const PEER_STALE_AFTER: Duration = Duration::from_secs(45);
const PEER_BACKOFF_SECS: u64 = 30;
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const TOUCH_INTERVAL: Duration = Duration::from_secs(600);

/// Returns `true` ONLY for local-network, private, Tailscale/CGNAT, link-local, or loopback IPs.
/// Public internet hosts (including Cloudflare Workers / CDN IPs) ALWAYS return `false`.
pub fn is_private_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                // Carrier-grade NAT / Tailscale (100.64.0.0/10)
                || (a == 100 && (b & 0xc0) == 64)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private_lan_ip(IpAddr::V4(v4));
            }
            let seg0 = v6.segments()[0];
            v6.is_loopback()
                // Unique Local Addresses (fc00::/7)
                || (seg0 & 0xfe00) == 0xfc00
                // Link-local (fe80::/10)
                || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

/// Validates and parses an optional manual LAN / Tailscale peer address (`192.168.1.10:48221`,
/// `100.64.1.5`, `[fd00::1]:48221`, or `http://192.168.1.10:48221`).
/// Strictly rejects public internet IP addresses, `https://` URLs, and public domain names
/// (such as Cloudflare Workers URLs) so media cache traffic never leaves LAN/VPN.
pub fn parse_lan_peer_addr(raw: &str) -> Result<SocketAddr, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("LAN peer address is empty".into());
    }
    if trimmed.starts_with("https://") {
        return Err("LAN cache peers must use a local network or Tailscale IP (not an internet URL)".into());
    }
    let host_port = trimmed.strip_prefix("http://").unwrap_or(trimmed);
    let host_port = host_port.split('/').next().unwrap_or(host_port).trim();

    let addr = if let Ok(sa) = host_port.parse::<SocketAddr>() {
        sa
    } else if let Ok(ip) = host_port.trim_matches(|c| c == '[' || c == ']').parse::<IpAddr>() {
        SocketAddr::new(ip, LAN_CACHE_TCP_PORT)
    } else {
        return Err("Enter a local network or Tailscale IP address (e.g. 192.168.1.10:48221)".into());
    };

    if !is_private_lan_ip(addr.ip()) {
        return Err("Only local network or Tailscale IP addresses are allowed for LAN cache".into());
    }
    if addr.port() == 0 {
        return Err("LAN peer port must be non-zero".into());
    }
    Ok(addr)
}

/// Local storage directories exposed by a sharing LAN cache server.
#[derive(Clone, Debug)]
pub struct LanCachePaths {
    pub pages: PathBuf,
    pub covers: PathBuf,
    pub persistent_covers: Option<PathBuf>,
    pub downloads: PathBuf,
    /// Optional path to `manga.db` (opened strictly read-only to resolve non-private downloads
    /// and block private vault titles from ever being served over LAN).
    pub db_path: Option<PathBuf>,
    /// Strictly `false` by default (Private Vault excluded). Only `holo-server` may opt in when
    /// the owner explicitly enables `include_private`.
    pub allow_private: bool,
}

/// Live configuration applied to [`LanCacheService::reconfigure`].
#[derive(Clone, Debug)]
pub struct LanCacheConfig {
    pub device_name: String,
    pub share_enabled: bool,
    pub reuse_enabled: bool,
    pub incognito: bool,
    /// Optional validated manual LAN/Tailscale peer (`""` = auto-discovery only).
    pub manual_peer: String,
    /// Active LAN cache keys (derived from Sync passphrase or standalone LAN cache key).
    pub keys: Option<LanCacheKeys>,
    pub paths: LanCachePaths,
}

/// Snapshot of live LAN cache peer activity for the Settings UI.
#[derive(Clone, Debug, Default)]
pub struct LanCacheStatus {
    pub sharing: bool,
    pub listen_addr: String,
    pub peer_count: usize,
    pub peer_names: Vec<String>,
    pub hits_served: u64,
    pub bytes_served: u64,
    pub hits_reused: u64,
    pub bytes_reused: u64,
}

/// A discovered or manual LAN peer that holds a ready-to-stream downloaded anime episode.
#[derive(Clone, Debug)]
pub struct LanEpisodeHit {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub peer_name: String,
    pub is_hls: bool,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CacheBeacon {
    v: u8,
    id: String,
    name: String,
    tag: String,
    port: u16,
    #[serde(default)]
    ips: Vec<String>,
}

#[derive(Clone, Debug)]
struct DiscoveredPeer {
    id: String,
    name: String,
    addr: SocketAddr,
    last_seen: Instant,
    backoff_until: Option<Instant>,
}

#[derive(Clone, Debug)]
struct AdvertisedServer {
    port: u16,
    device_name: String,
    tag: String,
}

struct ClientState {
    reuse_enabled: bool,
    incognito: bool,
    keys: Option<LanCacheKeys>,
    manual_peer: Option<SocketAddr>,
    manual_backoff: Option<Instant>,
    self_id: String,
    peers: HashMap<String, DiscoveredPeer>,
    advertised: Option<AdvertisedServer>,
}

struct ServerHandle {
    cancel: Arc<AtomicBool>,
    tcp_join: Option<std::thread::JoinHandle<()>>,
    port: u16,
}

impl ServerHandle {
    fn current_listen_addr(&self) -> String {
        let ip = local_lan_ipv4s()
            .into_iter()
            .next()
            .unwrap_or_else(|| "127.0.0.1".into());
        format!("{ip}:{}", self.port)
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        // Unblock the blocking `TcpListener::accept()` loop immediately via a loopback poke.
        let addr = SocketAddr::from(([127, 0, 0, 1], self.port));
        let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(100));
        if let Some(j) = self.tcp_join.take() {
            let _ = j.join();
        }
    }
}

fn set_lan_bg_qos() {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        }
        unsafe {
            let _ = pthread_set_qos_class_self_np(0x09, 0); // QOS_CLASS_BACKGROUND
        }
    }
    #[cfg(target_os = "android")]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        unsafe {
            let _ = setpriority(0, 0, 10);
        }
    }
    #[cfg(windows)]
    {
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32;
        }
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), -1);
        }
    }
}

/// Unified LAN cache server + discovery + HTTP client service owned by each app host.
/// Safe to share via `Arc<LanCacheService>` across all worker pools (covers, pages, downloads, video).
pub struct LanCacheService {
    udp_port: u16,
    preferred_tcp_port: u16,
    state: Arc<Mutex<ClientState>>,
    server: Mutex<Option<ServerHandle>>,
    discovery_cancel: Arc<AtomicBool>,
    discovery_started: AtomicBool,
    probe_requested: Arc<AtomicBool>,
    beacon_requested: Arc<AtomicBool>,
    backgrounded: Arc<AtomicBool>,
    wake_port: Arc<AtomicU16>,
    on_change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    hits_served: Arc<AtomicU64>,
    bytes_served: Arc<AtomicU64>,
    hits_reused: AtomicU64,
    bytes_reused: AtomicU64,
}

impl LanCacheService {
    /// Creates a new LAN cache service using the standard ports (`UDP 48220`, `TCP 48221`).
    pub fn new() -> Arc<Self> {
        Self::with_ports(LAN_CACHE_UDP_PORT, LAN_CACHE_TCP_PORT)
    }

    /// Creates a new LAN cache service with custom ports (used by tests to avoid port collisions).
    pub fn with_ports(udp_port: u16, preferred_tcp_port: u16) -> Arc<Self> {
        let mut rand_id = [0u8; 4];
        let _ = getrandom::getrandom(&mut rand_id);
        let self_id = format!("{:02x}{:02x}{:02x}{:02x}", rand_id[0], rand_id[1], rand_id[2], rand_id[3]);
        Arc::new(Self {
            udp_port,
            preferred_tcp_port,
            state: Arc::new(Mutex::new(ClientState {
                reuse_enabled: false,
                incognito: false,
                keys: None,
                manual_peer: None,
                manual_backoff: None,
                self_id,
                peers: HashMap::new(),
                advertised: None,
            })),
            server: Mutex::new(None),
            discovery_cancel: Arc::new(AtomicBool::new(false)),
            discovery_started: AtomicBool::new(false),
            probe_requested: Arc::new(AtomicBool::new(false)),
            beacon_requested: Arc::new(AtomicBool::new(false)),
            backgrounded: Arc::new(AtomicBool::new(false)),
            wake_port: Arc::new(AtomicU16::new(0)),
            on_change: Mutex::new(None),
            hits_served: Arc::new(AtomicU64::new(0)),
            bytes_served: Arc::new(AtomicU64::new(0)),
            hits_reused: AtomicU64::new(0),
            bytes_reused: AtomicU64::new(0),
        })
    }

    /// Live-reconfigures server sharing, client discovery, manual peer, and keys without restart.
    pub fn reconfigure(self: &Arc<Self>, cfg: LanCacheConfig) {
        let manual = if cfg.manual_peer.trim().is_empty() {
            None
        } else {
            parse_lan_peer_addr(&cfg.manual_peer).ok()
        };

        let self_id = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let keys_changed = st.keys != cfg.keys;
            st.reuse_enabled = cfg.reuse_enabled;
            st.incognito = cfg.incognito;
            st.keys = cfg.keys.clone();
            if st.manual_peer != manual {
                st.manual_peer = manual;
                st.manual_backoff = None;
            }
            if keys_changed || !cfg.reuse_enabled || cfg.incognito {
                st.peers.clear();
            }
            st.self_id.clone()
        };

        // Start or stop the LAN cache HTTP server.
        let want_server = cfg.share_enabled && !cfg.incognito && cfg.keys.is_some();
        let advertised_now = {
            let mut srv = self.server.lock().unwrap_or_else(|e| e.into_inner());
            // Always stop cleanly (joining the accept loop so TCP port is released immediately)
            // before rebinding with updated keys/paths/device name.
            *srv = None;
            if want_server
                && let Some(keys) = cfg.keys.clone()
            {
                match start_server(
                    self.preferred_tcp_port,
                    cfg.device_name.clone(),
                    keys.clone(),
                    cfg.paths,
                    self.hits_served.clone(),
                    self.bytes_served.clone(),
                ) {
                    Ok(h) => {
                        let port = h.port;
                        log::info!("lan-cache: sharing on {}", h.current_listen_addr());
                        *srv = Some(h);
                        Some(AdvertisedServer {
                            port,
                            device_name: cfg.device_name,
                            tag: keys.tag.clone(),
                        })
                    }
                    Err(e) => {
                        log::warn!("lan-cache: failed to start server: {e}");
                        None
                    }
                }
            } else {
                None
            }
        };

        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.advertised = advertised_now.clone();
        }
        let _ = self_id;

        // Start the unified UDP discovery + beacon responder loop once whenever sharing or reuse is enabled.
        let need_udp = (cfg.reuse_enabled || advertised_now.is_some()) && !cfg.incognito && cfg.keys.is_some();
        if advertised_now.is_some() {
            self.beacon_requested.store(true, Ordering::Release);
        }
        if cfg.reuse_enabled && !cfg.incognito && cfg.keys.is_some() {
            self.probe_requested.store(true, Ordering::Release);
        }
        if need_udp && !self.discovery_started.swap(true, Ordering::AcqRel) {
            self.spawn_discovery_loop();
        } else {
            self.wake_udp_loop();
        }
    }

    /// Pauses or resumes periodic UDP discovery/beacons when a mobile app moves to/from background
    /// so backgrounded devices do zero CPU or Wi-Fi wakeups.
    pub fn set_background(&self, background: bool) {
        let prev = self.backgrounded.swap(background, Ordering::AcqRel);
        if prev != background {
            if !background {
                self.probe_requested.store(true, Ordering::Release);
            }
            self.wake_udp_loop();
        }
    }

    fn wake_udp_loop(&self) {
        let port = self.wake_port.load(Ordering::Acquire);
        if port > 0
            && let Ok(s) = UdpSocket::bind("127.0.0.1:0")
        {
            let _ = s.send_to(WAKE_TOKEN, SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port));
        }
    }

    /// Registers a lightweight callback invoked whenever a new LAN peer is discovered.
    pub fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.on_change.lock().unwrap_or_else(|e| e.into_inner()) = Some(cb);
    }

    /// Invokes the registered status-change callback (e.g. after a JNI LAN cache hit).
    pub fn notify_changed(&self) {
        let cb = self.on_change.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    /// Triggers an immediate UDP discovery probe from the active listener socket.
    pub fn probe_now(&self) {
        self.probe_requested.store(true, Ordering::Release);
        self.wake_udp_loop();
    }

    /// Returns a snapshot of current LAN cache sharing, discovered peers, and reuse counters.
    pub fn status(&self) -> LanCacheStatus {
        let (sharing, listen_addr) = {
            let srv = self.server.lock().unwrap_or_else(|e| e.into_inner());
            match srv.as_ref() {
                Some(h) => (true, h.current_listen_addr()),
                None => (false, String::new()),
            }
        };
        let (peer_count, peer_names) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            st.peers.retain(|_, p| now.duration_since(p.last_seen) <= PEER_STALE_AFTER);
            let mut names: Vec<String> = st
                .peers
                .values()
                .map(|p| format!("{} ({})", p.name, p.addr.ip()))
                .collect();
            if let Some(m) = st.manual_peer
                && !st.peers.values().any(|p| p.addr == m)
            {
                names.push(format!("{m}"));
            }
            names.sort();
            (names.len(), names)
        };
        LanCacheStatus {
            sharing,
            listen_addr,
            peer_count,
            peer_names,
            hits_served: self.hits_served.load(Ordering::Relaxed),
            bytes_served: self.bytes_served.load(Ordering::Relaxed),
            hits_reused: self.hits_reused.load(Ordering::Relaxed),
            bytes_reused: self.bytes_reused.load(Ordering::Relaxed),
        }
    }

    /// Attempts to fetch a cached cover from any reachable LAN peer.
    /// Returns `None` immediately (< 1 us) if disabled, incognito, or no LAN peers are online.
    pub fn fetch_cover(&self, url: &str, cover_key: &str) -> Option<Vec<u8>> {
        let (token, peers) = self.active_targets()?;
        let path = format!(
            "/v1/lan-cache/cover?url={}&key={}",
            pct_encode(url),
            pct_encode(cover_key),
        );
        self.fetch_image_from_peers(&peers, &token, &path)
    }

    /// Attempts to fetch a cached (or downloaded) manga page from any reachable LAN peer.
    pub fn fetch_page(
        &self,
        source_id: i64,
        image_url: &str,
        chapter_url: Option<&str>,
        page_index: Option<i32>,
    ) -> Option<Vec<u8>> {
        let (token, peers) = self.active_targets()?;
        let mut path = format!(
            "/v1/lan-cache/page?source={source_id}&url={}",
            pct_encode(image_url),
        );
        if let Some(ch) = chapter_url
            && !ch.is_empty()
        {
            path.push_str("&chapter=");
            path.push_str(&pct_encode(ch));
        }
        if let Some(idx) = page_index
            && idx >= 0
        {
            path.push_str(&format!("&index={idx}"));
        }
        self.fetch_image_from_peers(&peers, &token, &path)
    }

    /// Checks whether any reachable LAN peer has a downloaded anime episode ready to stream over LAN.
    pub fn find_episode(&self, source_id: i64, chapter_url: &str) -> Option<LanEpisodeHit> {
        let (token, peers) = self.active_targets()?;
        let req_path = format!(
            "/v1/lan-cache/episode?source={source_id}&url={}",
            pct_encode(chapter_url),
        );
        for (peer_id, peer_name, addr) in peers {
            if !is_private_lan_ip(addr.ip()) {
                continue;
            }
            match http_head_lan(addr, &req_path, &token, HEAD_READ_TIMEOUT) {
                Ok(Some((content_type, content_len))) => {
                    let is_hls = content_type.contains("mpegurl");
                    let full_url = format!("http://{addr}{req_path}");
                    return Some(LanEpisodeHit {
                        url: full_url,
                        headers: vec![("Authorization".into(), format!("Bearer {token}"))],
                        peer_name,
                        is_hls,
                        size_bytes: content_len,
                    });
                }
                Ok(None) => continue,
                Err(_) => self.mark_peer_failed(&peer_id, addr),
            }
        }
        None
    }

    /// Copies a downloaded MP4/MKV anime episode directly from a LAN peer into `dest_file` at LAN speed.
    /// Returns `Ok(true)` on LAN hit, `Ok(false)` on miss (caller falls back to normal internet download).
    pub fn download_episode_to(
        &self,
        source_id: i64,
        chapter_url: &str,
        dest_file: &Path,
        progress: &dyn Fn(i32, i32),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        let Some(hit) = self.find_episode(source_id, chapter_url) else {
            return Ok(false);
        };
        if hit.is_hls || hit.size_bytes == 0 {
            return Ok(false);
        }
        let Some(addr_str) = hit.url.strip_prefix("http://").and_then(|s| s.split('/').next()) else {
            return Ok(false);
        };
        let Ok(addr) = addr_str.parse::<SocketAddr>() else {
            return Ok(false);
        };
        if !is_private_lan_ip(addr.ip()) {
            return Ok(false);
        }
        let path_q = hit
            .url
            .strip_prefix(&format!("http://{addr_str}"))
            .unwrap_or("/");
        let token = hit
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
            .and_then(|(_, v)| v.strip_prefix("Bearer "))
            .unwrap_or("");

        let mut stream = match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(s) => s,
            Err(_) => return Ok(false),
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let req = format!(
            "GET {path_q} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        );
        if stream.write_all(req.as_bytes()).is_err() {
            return Ok(false);
        }
        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        if reader.read_line(&mut status_line).is_err() || !status_line.contains(" 200 ") {
            return Ok(false);
        }
        let mut content_len: u64 = hit.size_bytes;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() || line == "\r\n" || line.is_empty() {
                break;
            }
            if let Some((k, v)) = line.split_once(':')
                && k.trim().eq_ignore_ascii_case("content-length")
                && let Ok(n) = v.trim().parse::<u64>()
            {
                content_len = n;
            }
        }
        if let Some(parent) = dest_file.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = File::create(dest_file).map_err(|e| e.to_string())?;
        let mut buf = [0u8; 65536];
        let mut copied: u64 = 0;
        let total_kb = (content_len / 1024).max(1).min(i32::MAX as u64) as i32;
        loop {
            if cancelled() {
                drop(out);
                let _ = fs::remove_file(dest_file);
                return Err("Cancelled".into());
            }
            let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            copied += n as u64;
            let done_kb = (copied / 1024).min(total_kb as u64) as i32;
            progress(done_kb, total_kb);
        }
        if copied < 1024 || (content_len > 0 && copied != content_len) {
            drop(out);
            let _ = fs::remove_file(dest_file);
            return Ok(false);
        }
        self.hits_reused.fetch_add(1, Ordering::Relaxed);
        self.bytes_reused.fetch_add(copied, Ordering::Relaxed);
        Ok(true)
    }

    fn active_targets(&self) -> Option<(String, Vec<(String, String, SocketAddr)>)> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.reuse_enabled || st.incognito {
            return None;
        }
        let token = st.keys.as_ref()?.token.clone();
        let now = Instant::now();
        st.peers.retain(|_, p| now.duration_since(p.last_seen) <= PEER_STALE_AFTER);

        let mut out = Vec::new();
        for p in st.peers.values() {
            if p.backoff_until.is_some_and(|t| t > now) {
                continue;
            }
            if is_private_lan_ip(p.addr.ip()) {
                out.push((p.id.clone(), p.name.clone(), p.addr));
            }
        }
        if let Some(m) = st.manual_peer
            && st.manual_backoff.is_none_or(|t| t <= now)
            && is_private_lan_ip(m.ip())
            && !out.iter().any(|(_, _, a)| *a == m)
        {
            out.push(("__manual__".into(), m.ip().to_string(), m));
        }
        if out.is_empty() {
            None
        } else {
            Some((token, out))
        }
    }

    fn fetch_image_from_peers(
        &self,
        peers: &[(String, String, SocketAddr)],
        token: &str,
        path: &str,
    ) -> Option<Vec<u8>> {
        for (peer_id, _, addr) in peers {
            if !is_private_lan_ip(addr.ip()) {
                continue;
            }
            match http_get_lan_bytes(*addr, path, token, READ_TIMEOUT, MAX_IMAGE_BYTES) {
                Ok(Some(bytes)) if bytes.len() > 64 => {
                    self.hits_reused.fetch_add(1, Ordering::Relaxed);
                    self.bytes_reused.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                    return Some(bytes);
                }
                Ok(_) => continue,
                Err(reason) => {
                    log::info!("lan-cache: peer {addr} failed ({reason}), backing off");
                    self.mark_peer_failed(peer_id, *addr);
                }
            }
        }
        None
    }

    fn mark_peer_failed(&self, peer_id: &str, addr: SocketAddr) {
        let until = Instant::now() + Duration::from_secs(PEER_BACKOFF_SECS);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if peer_id == "__manual__" {
            if st.manual_peer == Some(addr) {
                st.manual_backoff = Some(until);
            }
        } else if let Some(p) = st.peers.get_mut(peer_id) {
            p.backoff_until = Some(until);
        }
        // Immediately trigger a UDP discovery probe so a peer whose local DHCP IP just changed
        // is re-discovered in ~50 ms instead of waiting for the next periodic beacon.
        self.probe_requested.store(true, Ordering::Release);
        self.wake_udp_loop();
    }

    fn spawn_discovery_loop(self: &Arc<Self>) {
        let cancel = self.discovery_cancel.clone();
        let state = self.state.clone();
        let probe_flag = self.probe_requested.clone();
        let beacon_flag = self.beacon_requested.clone();
        let bg_flag = self.backgrounded.clone();
        let wake_port = self.wake_port.clone();
        let weak_self = Arc::downgrade(self);
        let udp_port = self.udp_port;
        let _ = std::thread::Builder::new()
            .name("holo-lan-cache-udp".into())
            .spawn(move || {
                set_lan_bg_qos();
                let sock = UdpSocket::bind(("0.0.0.0", udp_port))
                    .or_else(|_| UdpSocket::bind("0.0.0.0:0"));
                let Ok(sock) = sock else { return };
                if let Ok(local) = sock.local_addr() {
                    wake_port.store(local.port(), Ordering::Release);
                }
                let _ = sock.set_broadcast(true);

                let mut last_probe = Instant::now() - Duration::from_secs(120);
                let mut last_bcast = Instant::now() - Duration::from_secs(120);
                let mut cur_timeout_secs = 0u64;
                let mut buf = [0u8; 512];
                while !cancel.load(Ordering::Relaxed) {
                    let is_bg = bg_flag.load(Ordering::Acquire);
                    let (want_reuse, tag_opt, self_id, advertised, has_live_peer) = {
                        let st = state.lock().unwrap_or_else(|e| e.into_inner());
                        let now = Instant::now();
                        let live = st
                            .peers
                            .values()
                            .any(|p| now.duration_since(p.last_seen) <= PEER_STALE_AFTER && p.backoff_until.is_none_or(|t| t <= now));
                        (
                            st.reuse_enabled && !st.incognito,
                            st.keys.as_ref().map(|k| k.tag.clone()),
                            st.self_id.clone(),
                            if st.incognito { None } else { st.advertised.clone() },
                            live,
                        )
                    };
                    if is_bg || ((!want_reuse || tag_opt.is_none()) && advertised.is_none()) {
                        if cur_timeout_secs != 60 {
                            let _ = sock.set_read_timeout(Some(Duration::from_secs(60)));
                            cur_timeout_secs = 60;
                        }
                        let _ = sock.recv_from(&mut buf);
                        continue;
                    }
                    if let Some(ref adv) = advertised {
                        let forced_bcast = beacon_flag.swap(false, Ordering::AcqRel);
                        if forced_bcast || last_bcast.elapsed() >= Duration::from_secs(15) {
                            last_bcast = Instant::now();
                            let beacon_bytes = build_beacon_bytes(&self_id, adv);
                            for target in broadcast_targets(udp_port) {
                                let _ = sock.send_to(&beacon_bytes, target);
                            }
                        }
                    }
                    if want_reuse && let Some(ref tag) = tag_opt {
                        let forced = probe_flag.swap(false, Ordering::AcqRel);
                        // Avoid waking Wi-Fi every 12s when idle: only send periodic probes every
                        // 60s when no live peer is known yet (active peers beacon every 15s, and
                        // `mark_peer_failed` / `foreground` triggers an instant forced probe).
                        if forced || (!has_live_peer && last_probe.elapsed() >= Duration::from_secs(60)) {
                            last_probe = Instant::now();
                            send_probe(&sock, udp_port, tag);
                        }
                    }
                    // Long read timeout eliminates 8.3 Hz idle CPU polling; `wake_udp_loop()` pokes
                    // loopback in <0.1 ms whenever `probe_now()` / `reconfigure()` / `Drop` runs.
                    let want_timeout_secs = if advertised.is_some() { 15 } else { 60 };
                    if cur_timeout_secs != want_timeout_secs {
                        let _ = sock.set_read_timeout(Some(Duration::from_secs(want_timeout_secs)));
                        cur_timeout_secs = want_timeout_secs;
                    }
                    if let Ok((n, src)) = sock.recv_from(&mut buf) {
                        if n == WAKE_TOKEN.len() && &buf[..n] == WAKE_TOKEN && src.ip().is_loopback() {
                            continue;
                        }
                        // 1. Answer instant discovery probes from LAN or same-host peers (read fresh
                        //    `advertised` from state so a recent `reconfigure` is never missed).
                        if n > PROBE_PREFIX.len()
                            && &buf[..PROBE_PREFIX.len()] == PROBE_PREFIX
                            && is_private_lan_ip(src.ip())
                        {
                            let fresh_adv = {
                                let st = state.lock().unwrap_or_else(|e| e.into_inner());
                                if st.incognito { None } else { st.advertised.clone() }
                            };
                            if let Some(ref adv) = fresh_adv {
                                let req_tag =
                                    std::str::from_utf8(&buf[PROBE_PREFIX.len()..n]).unwrap_or("").trim();
                                if req_tag == adv.tag {
                                    let beacon_bytes = build_beacon_bytes(&self_id, adv);
                                    let _ = sock.send_to(&beacon_bytes, src);
                                }
                            }
                            continue;
                        }
                        // 2. Record beacons from other sharing peers on LAN.
                        if want_reuse
                            && let Some(ref tag) = tag_opt
                            && let Ok(beacon) = serde_json::from_slice::<CacheBeacon>(&buf[..n])
                            && beacon.v == 1
                            && beacon.tag == *tag
                            && beacon.id != self_id
                            && beacon.port > 0
                        {
                            let peer_ip = if is_private_lan_ip(src.ip()) {
                                Some(src.ip())
                            } else {
                                beacon
                                    .ips
                                    .iter()
                                    .filter_map(|s| s.parse::<IpAddr>().ok())
                                    .find(|ip| is_private_lan_ip(*ip))
                            };
                            if let Some(ip) = peer_ip {
                                let addr = SocketAddr::new(ip, beacon.port);
                                let is_new = {
                                    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                                    let name = if beacon.name.trim().is_empty() {
                                        ip.to_string()
                                    } else {
                                        beacon.name.trim().to_string()
                                    };
                                    // Replace any previous stale instance entry on the exact same IP:port
                                    // (e.g. if the sharing peer was restarted with a fresh ephemeral ID).
                                    st.peers.retain(|id, p| id == &beacon.id || p.addr != addr);
                                    let prev = st.peers.insert(
                                        beacon.id.clone(),
                                        DiscoveredPeer {
                                            id: beacon.id,
                                            name: name.clone(),
                                            addr,
                                            last_seen: Instant::now(),
                                            backoff_until: None,
                                        },
                                    );
                                    prev.is_none_or(|p| p.addr != addr || p.backoff_until.is_some())
                                };
                                if is_new {
                                    log::info!("lan-cache: discovered peer {} at {}", beacon.name, addr);
                                    if let Some(svc) = weak_self.upgrade() {
                                        let cb = svc.on_change.lock().unwrap_or_else(|e| e.into_inner()).clone();
                                        if let Some(cb) = cb {
                                            cb();
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            });
    }
}

fn build_beacon_bytes(self_id: &str, adv: &AdvertisedServer) -> Vec<u8> {
    let beacon = CacheBeacon {
        v: 1,
        id: self_id.to_string(),
        name: adv.device_name.clone(),
        tag: adv.tag.clone(),
        port: adv.port,
        ips: local_lan_ipv4s(),
    };
    serde_json::to_vec(&beacon).unwrap_or_default()
}

impl Drop for LanCacheService {
    fn drop(&mut self) {
        self.discovery_cancel.store(true, Ordering::Relaxed);
        self.wake_udp_loop();
    }
}

fn start_server(
    preferred_tcp_port: u16,
    device_name: String,
    keys: LanCacheKeys,
    paths: LanCachePaths,
    hits_served: Arc<AtomicU64>,
    bytes_served: Arc<AtomicU64>,
) -> Result<ServerHandle, String> {
    let tcp = TcpListener::bind(("0.0.0.0", preferred_tcp_port))
        .or_else(|_| TcpListener::bind("0.0.0.0:0"))
        .map_err(|e| format!("bind tcp: {e}"))?;
    let port = tcp.local_addr().map_err(|e| e.to_string())?.port();

    let cancel = Arc::new(AtomicBool::new(false));

    // Bounded multi-threaded HTTP/1.1 blocking accept loop (zero idle wakeups).
    let cancel_tcp = cancel.clone();
    let active_conns = Arc::new(AtomicUsize::new(0));
    let shared_paths = Arc::new(paths);
    let shared_token = Arc::new(keys.token.clone());
    let shared_name = Arc::new(device_name);
    let tcp_join = std::thread::Builder::new()
        .name("holo-lan-cache-srv".into())
        .spawn(move || {
            set_lan_bg_qos();
            while !cancel_tcp.load(Ordering::Acquire) {
                match tcp.accept() {
                    Ok((stream, peer)) => {
                        if cancel_tcp.load(Ordering::Acquire) {
                            break;
                        }
                        if !is_private_lan_ip(peer.ip()) {
                            continue;
                        }
                        if active_conns.load(Ordering::Acquire) >= MAX_CONCURRENT_CONNS {
                            continue;
                        }
                        active_conns.fetch_add(1, Ordering::AcqRel);
                        let active = active_conns.clone();
                        let paths = shared_paths.clone();
                        let token = shared_token.clone();
                        let name = shared_name.clone();
                        let hits = hits_served.clone();
                        let bytes = bytes_served.clone();
                        let _ = std::thread::Builder::new()
                            .name("holo-lan-cache-req".into())
                            .spawn(move || {
                                set_lan_bg_qos();
                                handle_http_conn(stream, &paths, &token, &name, &hits, &bytes);
                                active.fetch_sub(1, Ordering::AcqRel);
                            });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        if cancel_tcp.load(Ordering::Acquire) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        })
        .ok();

    Ok(ServerHandle { cancel, tcp_join, port })
}

fn handle_http_conn(
    stream: TcpStream,
    paths: &LanCachePaths,
    expected_token: &str,
    device_name: &str,
    hits_served: &AtomicU64,
    bytes_served: &AtomicU64,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let Ok(mut write_stream) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);

    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if !matches!(method, "GET" | "HEAD") {
        let _ = write_simple(&mut write_stream, "405 Method Not Allowed", "text/plain", b"");
        return;
    }

    let mut auth_header = String::new();
    let mut range_header = String::new();
    for _ in 0..64 {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                let t = line.trim();
                if t.is_empty() {
                    break;
                }
                if let Some((k, v)) = t.split_once(':') {
                    let k = k.trim();
                    if k.eq_ignore_ascii_case("authorization") {
                        auth_header = v.trim().to_string();
                    } else if k.eq_ignore_ascii_case("range") {
                        range_header = v.trim().to_string();
                    }
                }
            }
        }
    }

    let presented = auth_header.strip_prefix("Bearer ").unwrap_or("");
    let authed = !expected_token.is_empty()
        && presented.len() == expected_token.len()
        && bool::from(presented.as_bytes().ct_eq(expected_token.as_bytes()));
    if !authed {
        let _ = write_simple(&mut write_stream, "401 Unauthorized", "text/plain", b"unauthorized");
        return;
    }

    let (route, query) = target.split_once('?').unwrap_or((target, ""));
    let params = parse_query(query);
    let head_only = method == "HEAD";

    match route {
        "/v1/lan-cache/ping" => {
            let body = serde_json::json!({ "ok": true, "name": device_name }).to_string();
            let _ = write_simple(&mut write_stream, "200 OK", "application/json", body.as_bytes());
        }
        "/v1/lan-cache/cover" => {
            let url = params.get("url").map(String::as_str).unwrap_or("");
            let key = params.get("key").map(String::as_str).unwrap_or("");
            if (url.is_empty() && key.is_empty())
                || (!paths.allow_private && is_cover_private(paths.db_path.as_deref(), url, key))
            {
                let _ = write_simple(&mut write_stream, "404 Not Found", "text/plain", b"");
                return;
            }
            if let Some(p) = find_cover_file(paths, url, key)
                && let Some(data) = read_and_touch(&p)
            {
                if !head_only {
                    hits_served.fetch_add(1, Ordering::Relaxed);
                    bytes_served.fetch_add(data.len() as u64, Ordering::Relaxed);
                }
                let _ = write_file_response(
                    &mut write_stream,
                    "application/octet-stream",
                    if head_only { &[] } else { &data },
                    data.len(),
                );
            } else {
                let _ = write_simple(&mut write_stream, "404 Not Found", "text/plain", b"");
            }
        }
        "/v1/lan-cache/page" => {
            let source_id: i64 = params.get("source").and_then(|s| s.parse().ok()).unwrap_or(0);
            let url = params.get("url").map(String::as_str).unwrap_or("");
            let chapter = params.get("chapter").map(String::as_str).unwrap_or("");
            let index: Option<usize> = params.get("index").and_then(|s| s.parse().ok());
            if !paths.allow_private
                && !chapter.is_empty()
                && is_chapter_private(paths.db_path.as_deref(), source_id, chapter)
            {
                let _ = write_simple(&mut write_stream, "404 Not Found", "text/plain", b"");
                return;
            }
            let found = find_page_file(paths, source_id, url, chapter, index);
            if let Some((p, should_touch)) = found
                && let Some(data) = if should_touch { read_and_touch(&p) } else { read_plain(&p) }
            {
                if !head_only {
                    hits_served.fetch_add(1, Ordering::Relaxed);
                    bytes_served.fetch_add(data.len() as u64, Ordering::Relaxed);
                }
                let _ = write_file_response(
                    &mut write_stream,
                    "application/octet-stream",
                    if head_only { &[] } else { &data },
                    data.len(),
                );
            } else {
                let _ = write_simple(&mut write_stream, "404 Not Found", "text/plain", b"");
            }
        }
        "/v1/lan-cache/episode" => {
            let source_id: i64 = params.get("source").and_then(|s| s.parse().ok()).unwrap_or(0);
            let url = params.get("url").map(String::as_str).unwrap_or("");
            let file_param = params.get("file").map(String::as_str).unwrap_or("");
            let Some(dir) = resolve_non_private_download_dir(paths, source_id, url) else {
                let _ = write_simple(&mut write_stream, "404 Not Found", "text/plain", b"");
                return;
            };
            let Some((path, mime, is_playlist)) = resolve_episode_file(&dir, file_param) else {
                let _ = write_simple(&mut write_stream, "404 Not Found", "text/plain", b"");
                return;
            };
            if is_playlist {
                let Ok(text) = fs::read_to_string(&path) else {
                    let _ = write_simple(&mut write_stream, "404 Not Found", "text/plain", b"");
                    return;
                };
                let rewritten = rewrite_hls_playlist(&text, source_id, url);
                if !head_only {
                    hits_served.fetch_add(1, Ordering::Relaxed);
                    bytes_served.fetch_add(rewritten.len() as u64, Ordering::Relaxed);
                }
                let _ = write_file_response(
                    &mut write_stream,
                    mime,
                    if head_only { &[] } else { rewritten.as_bytes() },
                    rewritten.len(),
                );
            } else {
                serve_ranged_file(
                    &mut write_stream,
                    &path,
                    mime,
                    &range_header,
                    head_only,
                    hits_served,
                    bytes_served,
                );
            }
        }
        _ => {
            let _ = write_simple(&mut write_stream, "404 Not Found", "text/plain", b"");
        }
    }
}

fn find_cover_file(paths: &LanCachePaths, url: &str, key: &str) -> Option<PathBuf> {
    let mut names = Vec::with_capacity(4);
    if !key.is_empty() {
        names.push(format!("k_{}", fnv1a64(&[key])));
    }
    if !url.is_empty() {
        let h = fnv1a64(&[url]);
        names.push(h.clone());
        names.push(format!("u_{h}"));
    }
    let dirs = paths
        .persistent_covers
        .as_deref()
        .into_iter()
        .chain(std::iter::once(paths.covers.as_path()));
    for dir in dirs {
        for name in &names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn find_page_file(
    paths: &LanCachePaths,
    source_id: i64,
    url: &str,
    chapter: &str,
    index: Option<usize>,
) -> Option<(PathBuf, bool)> {
    if !url.is_empty() {
        let src = source_id.to_string();
        let h_rust = format!("p_{}", fnv1a64(&[&src, url]));
        let p1 = paths.pages.join(&h_rust);
        if p1.is_file() {
            return Some((p1, true));
        }
        // Also match Android Kotlin DiskImageCache's `$sourceId\n$url` naming seamlessly.
        let h_android = format!("p_{}", fnv1a64(&[&format!("{source_id}\n{url}")]));
        let p2 = paths.pages.join(&h_android);
        if p2.is_file() {
            return Some((p2, true));
        }
    }
    if !chapter.is_empty()
        && let Some(idx) = index
        && let Some(dir) = resolve_non_private_download_dir(paths, source_id, chapter)
    {
        let mut imgs: Vec<PathBuf> = fs::read_dir(&dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_image_file(p))
            .collect();
        imgs.sort();
        if let Some(p) = imgs.into_iter().nth(idx) {
            return Some((p, false));
        }
    }
    None
}

fn is_image_file(p: &Path) -> bool {
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "avif" | "gif")
}

fn resolve_episode_file(dir: &Path, file_param: &str) -> Option<(PathBuf, &'static str, bool)> {
    if !file_param.is_empty() {
        // Strict filename sanitization: forbid any path traversal or separators.
        if file_param.contains('/') || file_param.contains('\\') || file_param.contains("..") {
            return None;
        }
        let p = dir.join(file_param);
        if !p.is_file() {
            return None;
        }
        let mime = mime_for_media(&p);
        let is_pl = file_param.ends_with(".m3u8");
        return Some((p, mime, is_pl));
    }
    for (name, mime, is_pl) in [
        ("video.mp4", "video/mp4", false),
        ("video.mkv", "video/x-matroska", false),
        ("video.webm", "video/webm", false),
        ("index.m3u8", "application/vnd.apple.mpegurl", true),
    ] {
        let p = dir.join(name);
        if p.is_file() {
            return Some((p, mime, is_pl));
        }
    }
    None
}

fn mime_for_media(p: &Path) -> &'static str {
    match p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "mp4" | "m4s" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "ts" => "video/mp2t",
        "m3u8" => "application/vnd.apple.mpegurl",
        "vtt" => "text/vtt",
        "ass" | "ssa" | "srt" => "text/plain",
        _ => "application/octet-stream",
    }
}

fn rewrite_hls_playlist(text: &str, source_id: i64, chapter_url: &str) -> String {
    let base = format!(
        "/v1/lan-cache/episode?source={source_id}&url={}&file=",
        pct_encode(chapter_url),
    );
    let mut out = String::with_capacity(text.len() + 256);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            out.push_str(line);
        } else if !trimmed.contains("://") && !trimmed.contains('/') && !trimmed.contains("..") {
            out.push_str(&base);
            out.push_str(&pct_encode(trimmed));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn serve_ranged_file(
    out: &mut TcpStream,
    path: &Path,
    mime: &str,
    range_header: &str,
    head_only: bool,
    hits_served: &AtomicU64,
    bytes_served: &AtomicU64,
) {
    let Ok(mut file) = File::open(path) else {
        let _ = write_simple(out, "404 Not Found", "text/plain", b"");
        return;
    };
    let Ok(meta) = file.metadata() else {
        let _ = write_simple(out, "404 Not Found", "text/plain", b"");
        return;
    };
    let total = meta.len();
    if total == 0 {
        let _ = write_simple(out, "404 Not Found", "text/plain", b"");
        return;
    }

    let (status, start, end) = if let Some((s, e)) = parse_byte_range(range_header, total) {
        ("206 Partial Content", s, e)
    } else if !range_header.is_empty() {
        let hdr = format!(
            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = out.write_all(hdr.as_bytes());
        return;
    } else {
        ("200 OK", 0, total - 1)
    };
    let len = end - start + 1;
    let mut hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nConnection: close\r\n"
    );
    if status.starts_with("206") {
        hdr.push_str(&format!("Content-Range: bytes {start}-{end}/{total}\r\n"));
    }
    hdr.push_str("\r\n");
    if out.write_all(hdr.as_bytes()).is_err() || head_only {
        return;
    }
    if file.seek(SeekFrom::Start(start)).is_err() {
        return;
    }
    let mut remaining = len;
    let mut buf = [0u8; 65536];
    let mut sent = 0u64;
    while remaining > 0 {
        let want = (remaining as usize).min(buf.len());
        match file.read(&mut buf[..want]) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if out.write_all(&buf[..n]).is_err() {
                    break;
                }
                remaining -= n as u64;
                sent += n as u64;
            }
        }
    }
    if sent > 0 {
        hits_served.fetch_add(1, Ordering::Relaxed);
        bytes_served.fetch_add(sent, Ordering::Relaxed);
    }
}

fn parse_byte_range(hdr: &str, total: u64) -> Option<(u64, u64)> {
    let spec = hdr.strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    if a.is_empty() {
        let suffix: u64 = b.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        Some((start, total - 1))
    } else {
        let start: u64 = a.parse().ok()?;
        if start >= total {
            return None;
        }
        let end = if b.is_empty() {
            total - 1
        } else {
            b.parse::<u64>().ok()?.min(total - 1)
        };
        (start <= end).then_some((start, end))
    }
}

fn open_db_ro(db_path: Option<&Path>) -> Option<Connection> {
    let p = db_path?;
    if !p.is_file() {
        return None;
    }
    let conn = Connection::open_with_flags(
        p,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(200));
    Some(conn)
}

fn is_cover_private(db_path: Option<&Path>, url: &str, cover_key: &str) -> bool {
    let Some(conn) = open_db_ro(db_path) else {
        return false;
    };
    if let Some(rest) = cover_key.strip_prefix("cov:")
        && let Some((sid_s, murl)) = rest.split_once(':')
        && let Ok(sid) = sid_s.parse::<i64>()
        && let Ok(priv_n) = conn.query_row(
            "SELECT COALESCE(MAX(is_private), 0) FROM manga WHERE source_id = ?1 AND url = ?2",
            rusqlite::params![sid, murl],
            |r| r.get::<_, i64>(0),
        )
        && priv_n != 0
    {
        return true;
    }
    if !url.is_empty()
        && let Ok(priv_n) = conn.query_row(
            "SELECT COALESCE(MAX(is_private), 0) FROM manga WHERE thumbnail_url = ?1",
            rusqlite::params![url],
            |r| r.get::<_, i64>(0),
        )
        && priv_n != 0
    {
        return true;
    }
    false
}

fn is_chapter_private(db_path: Option<&Path>, source_id: i64, chapter_url: &str) -> bool {
    let Some(conn) = open_db_ro(db_path) else {
        return false;
    };
    conn.query_row(
        "SELECT COALESCE(MAX(m.is_private), 0)
         FROM chapters c JOIN manga m ON m.id = c.manga_id
         WHERE m.source_id = ?1 AND c.url = ?2",
        rusqlite::params![source_id, chapter_url],
        |r| r.get::<_, i64>(0),
    )
    .is_ok_and(|p| p != 0)
}

fn resolve_non_private_download_dir(paths: &LanCachePaths, source_id: i64, chapter_url: &str) -> Option<PathBuf> {
    if chapter_url.is_empty() {
        return None;
    }
    let conn = open_db_ro(paths.db_path.as_deref())?;
    let sql = if paths.allow_private {
        "SELECT c.manga_id, c.id, COALESCE(c.downloaded_path, '')
         FROM chapters c JOIN manga m ON m.id = c.manga_id
         WHERE m.source_id = ?1 AND c.url = ?2
         LIMIT 1"
    } else {
        "SELECT c.manga_id, c.id, COALESCE(c.downloaded_path, '')
         FROM chapters c JOIN manga m ON m.id = c.manga_id
         WHERE m.source_id = ?1 AND c.url = ?2 AND COALESCE(m.is_private, 0) = 0
         LIMIT 1"
    };
    let (manga_id, chapter_id, dl_path): (i64, i64, String) = conn
        .query_row(sql, rusqlite::params![source_id, chapter_url], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .ok()?;
    if !dl_path.is_empty() {
        let p = PathBuf::from(&dl_path);
        if p.is_dir() {
            return Some(p);
        }
    }
    let dir = paths
        .downloads
        .join(format!("s{source_id}"))
        .join(format!("m{manga_id}"))
        .join(format!("c{chapter_id}"));
    dir.is_dir().then_some(dir)
}

fn read_plain(path: &Path) -> Option<Vec<u8>> {
    let bytes = fs::read(path).ok()?;
    (bytes.len() > 64).then_some(bytes)
}

fn read_and_touch(path: &Path) -> Option<Vec<u8>> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() <= 64 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.len() <= 64 {
        return None;
    }
    let now = SystemTime::now();
    let stale = meta
        .modified()
        .ok()
        .and_then(|m| now.duration_since(m).ok())
        .is_none_or(|a| a >= TOUCH_INTERVAL);
    if stale
        && let Ok(f) = fs::File::options().write(true).open(path)
    {
        let _ = f.set_modified(now);
    }
    Some(bytes)
}

fn write_simple(out: &mut TcpStream, status: &str, mime: &str, body: &[u8]) -> std::io::Result<()> {
    let hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    out.write_all(hdr.as_bytes())?;
    if !body.is_empty() {
        out.write_all(body)?;
    }
    Ok(())
}

fn write_file_response(out: &mut TcpStream, mime: &str, body: &[u8], content_len: usize) -> std::io::Result<()> {
    let hdr = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {content_len}\r\nConnection: close\r\n\r\n"
    );
    out.write_all(hdr.as_bytes())?;
    if !body.is_empty() {
        out.write_all(body)?;
    }
    Ok(())
}

fn http_get_lan_bytes(
    addr: SocketAddr,
    path: &str,
    token: &str,
    read_timeout: Duration,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, String> {
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)
        .map_err(|e| format!("connect: {e}"))?;
    let _ = stream.set_read_timeout(Some(read_timeout));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).map_err(|e| format!("write: {e}"))?;
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    if reader.read_line(&mut status_line).map_err(|e| format!("status: {e}"))? == 0 {
        return Err("eof".into());
    }
    let code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut content_len: Option<usize> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).map_err(|e| format!("hdr: {e}"))? == 0 || line == "\r\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
            && let Ok(n) = v.trim().parse::<usize>()
        {
            content_len = Some(n);
        }
    }
    if code == 404 {
        return Ok(None);
    }
    if code != 200 {
        return Err(format!("HTTP {code}"));
    }
    if content_len.is_some_and(|n| n > max_bytes) {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(content_len.unwrap_or(8192).min(max_bytes));
    let mut limited = reader.take((max_bytes + 1) as u64);
    limited.read_to_end(&mut out).map_err(|e| format!("body: {e}"))?;
    if out.len() > max_bytes {
        return Ok(None);
    }
    Ok(Some(out))
}

fn http_head_lan(
    addr: SocketAddr,
    path: &str,
    token: &str,
    read_timeout: Duration,
) -> Result<Option<(String, u64)>, ()> {
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|_| ())?;
    let _ = stream.set_read_timeout(Some(read_timeout));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let req = format!(
        "HEAD {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).map_err(|_| ())?;
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    if reader.read_line(&mut status_line).map_err(|_| ())? == 0 {
        return Err(());
    }
    let code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut mime = String::new();
    let mut content_len = 0u64;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).map_err(|_| ())? == 0 || line == "\r\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim();
            if k.eq_ignore_ascii_case("content-type") {
                mime = v.trim().to_ascii_lowercase();
            } else if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    if code == 404 {
        return Ok(None);
    }
    if code != 200 {
        return Err(());
    }
    Ok(Some((mime, content_len)))
}

fn send_probe(sock: &UdpSocket, udp_port: u16, tag: &str) {
    let mut msg = Vec::with_capacity(PROBE_PREFIX.len() + tag.len());
    msg.extend_from_slice(PROBE_PREFIX);
    msg.extend_from_slice(tag.as_bytes());
    let _ = sock.send_to(&msg, SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), udp_port));
    for target in broadcast_targets(udp_port) {
        let _ = sock.send_to(&msg, target);
    }
}

fn broadcast_targets(udp_port: u16) -> Vec<SocketAddr> {
    let mut out = vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), udp_port)];
    for ip_s in local_lan_ipv4s() {
        if let Ok(ip) = ip_s.parse::<Ipv4Addr>() {
            let [a, b, c, _] = ip.octets();
            let bcast = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(a, b, c, 255)), udp_port);
            if !out.contains(&bcast) {
                out.push(bcast);
            }
        }
    }
    out
}

fn fnv1a64(parts: &[&str]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for (idx, p) in parts.iter().enumerate() {
        if idx > 0 {
            h = (h ^ 0xff).wrapping_mul(0x100000001b3);
        }
        for b in p.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    format!("{h:016x}")
}

fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn pct_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_query(q: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(pct_decode(k), pct_decode(v));
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::derive_lan_cache_keys;

    fn make_test_db(path: &Path) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE manga (id INTEGER PRIMARY KEY, source_id INTEGER, url TEXT, thumbnail_url TEXT, is_private INTEGER DEFAULT 0);
             CREATE TABLE chapters (id INTEGER PRIMARY KEY, manga_id INTEGER, url TEXT, downloaded_path TEXT DEFAULT '');
             INSERT INTO manga VALUES (10, 42, '/m/public', 'https://cdn.test/pub.jpg', 0);
             INSERT INTO manga VALUES (11, 42, '/m/secret', 'https://cdn.test/priv.jpg', 1);
             INSERT INTO chapters VALUES (100, 10, '/c/pub-1', '');
             INSERT INTO chapters VALUES (101, 11, '/c/priv-1', '');",
        )
        .unwrap();
    }

    #[test]
    fn rejects_cloudflare_and_public_ips_allows_private_and_tailscale() {
        assert!(is_private_lan_ip("192.168.1.42".parse().unwrap()));
        assert!(is_private_lan_ip("10.0.0.5".parse().unwrap()));
        assert!(is_private_lan_ip("172.16.10.2".parse().unwrap()));
        assert!(is_private_lan_ip("100.64.12.34".parse().unwrap())); // Tailscale
        assert!(is_private_lan_ip("127.0.0.1".parse().unwrap()));
        assert!(is_private_lan_ip("fd7a:115c:a1e0::1".parse().unwrap())); // Tailscale IPv6 ULA

        assert!(!is_private_lan_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_private_lan_ip("104.21.55.10".parse().unwrap())); // Cloudflare
        assert!(!is_private_lan_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_private_lan_ip("2606:4700:4700::1111".parse().unwrap()));

        assert!(parse_lan_peer_addr("https://holo-sync.example.workers.dev").is_err());
        assert!(parse_lan_peer_addr("holo-sync.example.workers.dev:48221").is_err());
        assert!(parse_lan_peer_addr("1.1.1.1:48221").is_err());
        assert_eq!(
            parse_lan_peer_addr("192.168.1.50").unwrap(),
            "192.168.1.50:48221".parse::<SocketAddr>().unwrap()
        );
        assert_eq!(
            parse_lan_peer_addr("http://100.64.1.9:49000/").unwrap(),
            "100.64.1.9:49000".parse::<SocketAddr>().unwrap()
        );
    }

    #[test]
    fn lan_cache_end_to_end_covers_pages_downloads_episodes_and_privacy() {
        let base = std::env::temp_dir().join(format!("holo-lan-cache-e2e-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let pages = base.join("pages");
        let covers = base.join("covers");
        let persistent = base.join("covers-library");
        let downloads = base.join("downloads");
        let pub_dl = downloads.join("s42").join("m10").join("c100");
        let priv_dl = downloads.join("s42").join("m11").join("c101");
        for d in [&pages, &covers, &persistent, &pub_dl, &priv_dl] {
            fs::create_dir_all(d).unwrap();
        }
        let db_path = base.join("manga.db");
        make_test_db(&db_path);

        // Seed public + private covers, cached page, downloaded chapter page, and downloaded MP4.
        let pub_cover = vec![0xAAu8; 512];
        let priv_cover = vec![0xBBu8; 512];
        let cached_page = vec![0xCCu8; 2048];
        let dl_page = vec![0xDDu8; 1024];
        let mp4_bytes: Vec<u8> = (0..10_000).map(|i| (i % 251) as u8).collect();

        fs::write(persistent.join(format!("k_{}", fnv1a64(&["cov:42:/m/public"]))), &pub_cover).unwrap();
        fs::write(persistent.join(format!("k_{}", fnv1a64(&["cov:42:/m/secret"]))), &priv_cover).unwrap();
        fs::write(pages.join(format!("p_{}", fnv1a64(&["42", "https://cdn.test/p0.webp"]))), &cached_page).unwrap();
        fs::write(pub_dl.join("000.jpg"), &dl_page).unwrap();
        fs::write(pub_dl.join("video.mp4"), &mp4_bytes).unwrap();
        fs::write(priv_dl.join("000.jpg"), &[0xEEu8; 512]).unwrap();
        fs::write(priv_dl.join("video.mp4"), &[0xFFu8; 4096]).unwrap();

        let keys = derive_lan_cache_keys("correct horse battery staple").unwrap();
        let wrong_keys = derive_lan_cache_keys("wrong passphrase here").unwrap();

        let srv = LanCacheService::with_ports(0, 0);
        srv.reconfigure(LanCacheConfig {
            device_name: "Desktop".into(),
            share_enabled: true,
            reuse_enabled: false,
            incognito: false,
            manual_peer: String::new(),
            keys: Some(keys.clone()),
            paths: LanCachePaths {
                pages: pages.clone(),
                covers: covers.clone(),
                persistent_covers: Some(persistent.clone()),
                downloads: downloads.clone(),
                db_path: Some(db_path.clone()),
                allow_private: false,
            },
        });
        let port: u16 = srv.status().listen_addr.rsplit(':').next().unwrap().parse().unwrap();
        let peer_addr = format!("127.0.0.1:{port}");

        // Client with matching keys pulls cover, cached page, downloaded page, and ranged episode!
        let cli = LanCacheService::with_ports(0, 0);
        cli.reconfigure(LanCacheConfig {
            device_name: "Phone".into(),
            share_enabled: false,
            reuse_enabled: true,
            incognito: false,
            manual_peer: peer_addr.clone(),
            keys: Some(keys.clone()),
            paths: LanCachePaths {
                pages: base.join("c_pages"),
                covers: base.join("c_covers"),
                persistent_covers: None,
                downloads: base.join("c_dl"),
                db_path: None,
                allow_private: false,
            },
        });

        assert_eq!(cli.fetch_cover("https://cdn.test/pub.jpg", "cov:42:/m/public").unwrap(), pub_cover);
        // Private cover must NEVER be served!
        assert!(cli.fetch_cover("https://cdn.test/priv.jpg", "cov:42:/m/secret").is_none());

        assert_eq!(cli.fetch_page(42, "https://cdn.test/p0.webp", None, None).unwrap(), cached_page);
        // Downloaded public chapter page fallback when URL didn't match cached page:
        assert_eq!(cli.fetch_page(42, "https://rotated.cdn/0.webp", Some("/c/pub-1"), Some(0)).unwrap(), dl_page);
        // Private chapter download must NEVER be served!
        assert!(cli.fetch_page(42, "", Some("/c/priv-1"), Some(0)).is_none());

        // Downloaded public anime episode HEAD + HTTP 206 Range streaming:
        let ep = cli.find_episode(42, "/c/pub-1").expect("public episode found");
        assert!(!ep.is_hls);
        assert_eq!(ep.size_bytes, mp4_bytes.len() as u64);
        assert!(cli.find_episode(42, "/c/priv-1").is_none(), "private episode must not be served");

        // Verify HTTP 206 Partial Content byte-exact range slice:
        let mut s = TcpStream::connect(peer_addr.parse::<SocketAddr>().unwrap()).unwrap();
        let path_q = ep.url.strip_prefix(&format!("http://{peer_addr}")).unwrap();
        let req = format!(
            "GET {path_q} HTTP/1.1\r\nHost: {peer_addr}\r\nAuthorization: Bearer {}\r\nRange: bytes=100-299\r\nConnection: close\r\n\r\n",
            keys.token
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).unwrap();
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let hdr = String::from_utf8_lossy(&raw[..split]);
        assert!(hdr.starts_with("HTTP/1.1 206 Partial Content"), "{hdr}");
        assert!(hdr.contains("Content-Range: bytes 100-299/10000"), "{hdr}");
        assert_eq!(&raw[split + 4..], &mp4_bytes[100..300]);

        // Direct LAN episode download copy:
        let copied_mp4 = base.join("copied.mp4");
        assert!(cli.download_episode_to(42, "/c/pub-1", &copied_mp4, &|_, _| {}, &|| false).unwrap());
        assert_eq!(fs::read(&copied_mp4).unwrap(), mp4_bytes);

        // Wrong passphrase client must be rejected (401 -> None):
        let bad = LanCacheService::with_ports(0, 0);
        bad.reconfigure(LanCacheConfig {
            device_name: "Stranger".into(),
            share_enabled: false,
            reuse_enabled: true,
            incognito: false,
            manual_peer: peer_addr,
            keys: Some(wrong_keys),
            paths: LanCachePaths {
                pages: base.join("b_pages"),
                covers: base.join("b_covers"),
                persistent_covers: None,
                downloads: base.join("b_dl"),
                db_path: None,
                allow_private: false,
            },
        });
        assert!(bad.fetch_cover("https://cdn.test/pub.jpg", "cov:42:/m/public").is_none());

        assert!(srv.status().hits_served >= 4);
        assert!(cli.status().hits_reused >= 4);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn unified_udp_answers_instant_probes_even_after_reconfigure_and_on_same_host() {
        let base = std::env::temp_dir().join(format!("holo_lan_udp_probe_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let keys = derive_lan_cache_keys("instant-probe-passphrase").unwrap();
        let empty_paths = || LanCachePaths {
            pages: base.join("p"),
            covers: base.join("c"),
            persistent_covers: None,
            downloads: base.join("d"),
            db_path: None,
            allow_private: false,
        };

        // Pick a free UDP port for this test.
        let probe_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let udp_port = probe_sock.local_addr().unwrap().port();
        drop(probe_sock);

        // Server starts with reuse enabled first, then enables sharing AND reconfigures twice.
        let srv = LanCacheService::with_ports(udp_port, 0);
        srv.reconfigure(LanCacheConfig {
            device_name: "Holo Server".into(),
            share_enabled: false,
            reuse_enabled: true,
            incognito: false,
            manual_peer: String::new(),
            keys: Some(keys.clone()),
            paths: empty_paths(),
        });
        std::thread::sleep(Duration::from_millis(40));
        srv.reconfigure(LanCacheConfig {
            device_name: "Holo Server".into(),
            share_enabled: true,
            reuse_enabled: true,
            incognito: false,
            manual_peer: String::new(),
            keys: Some(keys.clone()),
            paths: empty_paths(),
        });
        srv.reconfigure(LanCacheConfig {
            device_name: "Holo Server v2".into(),
            share_enabled: true,
            reuse_enabled: true,
            incognito: false,
            manual_peer: String::new(),
            keys: Some(keys.clone()),
            paths: empty_paths(),
        });

        // Client on the SAME host starts AFTER server (so client binds an ephemeral UDP port)
        // and must discover server in < 1s via instant PROBE_PREFIX reply.
        let cli = LanCacheService::with_ports(udp_port, 0);
        cli.reconfigure(LanCacheConfig {
            device_name: "Same-Host Client".into(),
            share_enabled: false,
            reuse_enabled: true,
            incognito: false,
            manual_peer: String::new(),
            keys: Some(keys),
            paths: empty_paths(),
        });

        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            if cli.status().peer_count >= 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let st = cli.status();
        assert_eq!(st.peer_count, 1, "same-host client must discover server via instant UDP probe reply");
        assert!(
            st.peer_names.first().is_some_and(|n| n.starts_with("Holo Server v2")),
            "unexpected peer_names: {:?}",
            st.peer_names
        );
        let _ = fs::remove_dir_all(&base);
    }
}
