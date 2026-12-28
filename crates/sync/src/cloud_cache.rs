//! Zero-upload personal E2EE Cloud Cache client backed by `holo-sync`'s optional
//! `/v1/cache/<key>` and `/v1/cache/<key>/fetch` endpoints (Cloudflare Worker + R2
//! or self-hosted S3/R2 presigned redirects).
//!
//! Design invariants:
//! - **Zero phone/client uploads**: Clients NEVER upload image bytes to R2. On a cache
//!   miss, the client sends a tiny JSON request (`url` + safe headers) to the user's
//!   `holo-sync` Worker, which fetches from upstream, encrypts in RAM (`HCC2` AES-256-GCM),
//!   stores the ciphertext into R2 via `ctx.waitUntil`, and returns it in 1 roundtrip.
//! - **Encrypted at rest in R2**: Every object key is a keyed SHA-256 hash and every blob
//!   is `HCC2` AES-256-GCM (or `HCC1` XChaCha20-Poly1305) ciphertext bound to the object key.
//!   Auth headers are NEVER leaked to presigned S3/R2 redirect targets (`max_redirects(0)`).
//! - **Zero background threads & zero idle wakeups**: Spawns no threads, timers, or polling
//!   loops. Per-host upstream-failure cooldown (`5 min`) automatically bypasses the Worker
//!   for sites that block Cloudflare datacenter IPs (`cf_clearance`), falling back to direct
//!   local fetch cleanly.
//! - **Incognito & mobile suspend**: Immediately suppressed in Incognito or when backgrounded.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::crypto::{CloudCacheKeys, open_cache_blob};
use crate::http::{EffectiveEndpoint, is_private_or_tailscale_url};
use crate::lan_cache::LanEpisodeHit;

const MAX_DOWNLOAD_BYTES: usize = 16 * 1024 * 1024;
const MAX_TRACKED_KEYS: usize = 2048;
const MAX_TRACKED_HOSTS: usize = 256;
const MISS_TTL: Duration = Duration::from_secs(5 * 60);
const HOST_FAIL_TTL: Duration = Duration::from_secs(5 * 60);
const ERROR_BACKOFF: Duration = Duration::from_secs(2 * 60);
const FETCH_TIMEOUT: Duration = Duration::from_secs(12);
const GET_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, Default)]
pub struct CloudCacheConfig {
    pub enabled: bool,
    pub base_url: String,
    pub lan_url: String,
    pub access_key: Option<String>,
    pub keys: Option<CloudCacheKeys>,
    pub incognito: bool,
    pub hls_enabled: bool,
    pub server_cache_backend: String,
    pub server_hls_supported: bool,
    pub server_episodes_remote: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudCacheStatus {
    pub enabled: bool,
    pub ready: bool,
    pub unsupported: bool,
    pub backend: String,
    pub via_lan: bool,
    pub hls_active: bool,
    pub hls_paused_cf_tunnel: bool,
    pub hits: u64,
    /// Number of cache-miss tee-fetches populated into R2/S3/Disk by the server (0 bytes uploaded by client).
    pub uploads: u64,
    pub bytes_fetched: u64,
    pub bytes_uploaded: u64,
    pub hls_hits: u64,
    pub hls_cached: u64,
    pub hls_bytes_fetched: u64,
}

#[derive(Serialize)]
struct TeeFetchBody<'a> {
    url: &'a str,
    headers: &'a [(String, String)],
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'a str>,
}

struct InnerState {
    cfg: CloudCacheConfig,
    unsupported: bool,
    tee_unsupported: bool,
    backoff_until: Option<Instant>,
    misses: HashMap<String, Instant>,
    blocked_hosts: HashMap<String, Instant>,
    on_change: Option<Arc<dyn Fn() + Send + Sync>>,
}

pub struct CloudCacheService {
    state: Mutex<InnerState>,
    endpoint: EffectiveEndpoint,
    background: AtomicBool,
    hits: AtomicU64,
    tee_cached: AtomicU64,
    bytes_fetched: AtomicU64,
    bytes_tee_cached: AtomicU64,
    hls_hits: AtomicU64,
    hls_cached: AtomicU64,
    hls_bytes_fetched: AtomicU64,
    get_agent: ureq::Agent,
    fetch_agent: ureq::Agent,
    lan_get_agent: ureq::Agent,
    lan_fetch_agent: ureq::Agent,
}

fn build_no_redirect_agent(connect_timeout: Duration, timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(connect_timeout))
        .timeout_global(Some(timeout))
        .build()
        .into()
}

fn is_valid_base_url(url: &str) -> bool {
    let u = url.trim();
    u.starts_with("https://") || u.starts_with("http://")
}

fn extract_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.split('@').next_back()?;
    let host = if let Some(stripped) = host.strip_prefix('[') {
        stripped.split(']').next()?
    } else {
        host.split(':').next()?
    };
    let h = host.trim().to_ascii_lowercase();
    (!h.is_empty()).then_some(h)
}

fn is_header_hit(val: Option<&str>) -> bool {
    val.is_some_and(|v| v.eq_ignore_ascii_case("HIT"))
}

impl CloudCacheService {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(InnerState {
                cfg: CloudCacheConfig::default(),
                unsupported: false,
                tee_unsupported: false,
                backoff_until: None,
                misses: HashMap::new(),
                blocked_hosts: HashMap::new(),
                on_change: None,
            }),
            endpoint: EffectiveEndpoint::default(),
            background: AtomicBool::new(false),
            hits: AtomicU64::new(0),
            tee_cached: AtomicU64::new(0),
            bytes_fetched: AtomicU64::new(0),
            bytes_tee_cached: AtomicU64::new(0),
            hls_hits: AtomicU64::new(0),
            hls_cached: AtomicU64::new(0),
            hls_bytes_fetched: AtomicU64::new(0),
            get_agent: build_no_redirect_agent(Duration::from_secs(4), GET_TIMEOUT),
            fetch_agent: build_no_redirect_agent(Duration::from_secs(4), FETCH_TIMEOUT),
            lan_get_agent: build_no_redirect_agent(Duration::from_millis(450), Duration::from_secs(5)),
            lan_fetch_agent: build_no_redirect_agent(Duration::from_millis(450), FETCH_TIMEOUT),
        })
    }

    pub fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        self.state.lock().unwrap().on_change = Some(cb);
    }

    pub fn set_background(&self, bg: bool) {
        self.background.store(bg, Ordering::Relaxed);
    }

    pub fn reconfigure(&self, mut cfg: CloudCacheConfig) {
        cfg.base_url = cfg.base_url.trim().trim_end_matches('/').to_string();
        cfg.lan_url = cfg.lan_url.trim().trim_end_matches('/').to_string();
        self.endpoint.update(&cfg.base_url, &cfg.lan_url);
        let cb = {
            let mut st = self.state.lock().unwrap();
            let endpoint_changed = st.cfg.base_url != cfg.base_url
                || st.cfg.lan_url != cfg.lan_url
                || st.cfg.enabled != cfg.enabled
                || st.cfg.server_cache_backend != cfg.server_cache_backend
                || st.cfg.keys.as_ref().map(|k| &k.vault_id)
                    != cfg.keys.as_ref().map(|k| &k.vault_id);
            st.cfg = cfg;
            if endpoint_changed {
                st.unsupported = false;
                st.tee_unsupported = false;
                st.backoff_until = None;
                st.misses.clear();
                st.blocked_hosts.clear();
            }
            st.on_change.clone()
        };
        if let Some(cb) = cb {
            cb();
        }
    }

    pub fn is_active(&self) -> bool {
        self.active_snapshot().is_some()
    }

    /// True when HLS video segment caching can run right now without violating Cloudflare Tunnel rules.
    pub fn is_hls_active(&self) -> bool {
        if self.background.load(Ordering::Relaxed) {
            return false;
        }
        let st = self.state.lock().unwrap();
        if !st.cfg.enabled
            || !st.cfg.hls_enabled
            || !st.cfg.server_hls_supported
            || st.cfg.incognito
            || st.unsupported
            || st.cfg.keys.is_none()
        {
            return false;
        }
        let Some((active_url, _)) = self.endpoint.preferred() else {
            return false;
        };
        if !is_valid_base_url(&active_url) {
            return false;
        }
        !(st.cfg.server_cache_backend == "disk" && !is_private_or_tailscale_url(&active_url))
    }

    pub fn status(&self) -> CloudCacheStatus {
        let st = self.state.lock().unwrap();
        let pref = self.endpoint.preferred();
        let via_lan = pref.as_ref().is_some_and(|(_, lan)| *lan);
        let active_url = pref.map(|(u, _)| u).unwrap_or_default();
        let ready = st.cfg.enabled
            && !st.cfg.incognito
            && !st.unsupported
            && st.cfg.keys.is_some()
            && is_valid_base_url(&active_url);
        let hls_paused_cf_tunnel = ready
            && st.cfg.hls_enabled
            && st.cfg.server_hls_supported
            && st.cfg.server_cache_backend == "disk"
            && !is_private_or_tailscale_url(&active_url);
        let hls_active = ready
            && st.cfg.hls_enabled
            && st.cfg.server_hls_supported
            && !hls_paused_cf_tunnel;
        CloudCacheStatus {
            enabled: st.cfg.enabled,
            ready,
            unsupported: st.unsupported,
            backend: st.cfg.server_cache_backend.clone(),
            via_lan,
            hls_active,
            hls_paused_cf_tunnel,
            hits: self.hits.load(Ordering::Relaxed),
            uploads: self.tee_cached.load(Ordering::Relaxed),
            bytes_fetched: self.bytes_fetched.load(Ordering::Relaxed),
            bytes_uploaded: self.bytes_tee_cached.load(Ordering::Relaxed),
            hls_hits: self.hls_hits.load(Ordering::Relaxed),
            hls_cached: self.hls_cached.load(Ordering::Relaxed),
            hls_bytes_fetched: self.hls_bytes_fetched.load(Ordering::Relaxed),
        }
    }

    /// Read-only lookup for an already-cached cover (zero uploads).
    pub fn fetch_cover(&self, source_id: i64, cache_key_url: &str) -> Option<Vec<u8>> {
        self.fetch_object_readonly("cover", source_id, cache_key_url)
    }

    /// Read-only lookup for an already-cached manga page (zero uploads).
    pub fn fetch_page(&self, source_id: i64, cache_key_url: &str) -> Option<Vec<u8>> {
        self.fetch_object_readonly("page", source_id, cache_key_url)
    }

    /// Single-roundtrip R2/S3/Disk HIT or server tee-fetch for a cover (zero image bytes uploaded by client).
    /// Returns `None` on upstream block/error so caller falls back cleanly to direct local fetch.
    pub fn fetch_cover_or_tee(
        &self,
        cache_key_url: &str,
        target_url: &str,
        headers: &[(String, String)],
    ) -> Option<Vec<u8>> {
        self.fetch_or_tee("cover", 0, cache_key_url, target_url, headers, None)
    }

    /// Single-roundtrip R2/S3/Disk HIT or server tee-fetch for a manga page (zero image bytes uploaded by client).
    /// Returns `None` on upstream block/error so caller falls back cleanly to direct local fetch.
    pub fn fetch_page_or_tee(
        &self,
        source_id: i64,
        url: &str,
        headers: &[(String, String)],
    ) -> Option<Vec<u8>> {
        self.fetch_or_tee("page", source_id, url, url, headers, None)
    }

    /// Single-roundtrip E2EE HLS video segment cache HIT or server tee-fetch.
    /// Automatically bypassed when a home-disk cache is reached over a public Cloudflare Tunnel.
    pub fn fetch_hls_segment_or_tee(
        &self,
        source_id: i64,
        episode_url: &str,
        seg_key: &str,
        target_url: &str,
        headers: &[(String, String)],
    ) -> Option<Vec<u8>> {
        if !self.is_hls_active() {
            return None;
        }
        let norm_seg = normalize_hls_seg_key(seg_key);
        let cache_key_url = format!("{episode_url}|{norm_seg}");
        self.fetch_or_tee("hls", source_id, &cache_key_url, target_url, headers, Some("hls"))
    }

    /// Probes `holo-server`'s `/v1/episodes/stream` for a pre-downloaded episode over LAN or Tailscale.
    /// Never routes home-disk video streams over public Cloudflare Tunnels.
    pub fn find_remote_episode(&self, source_id: i64, chapter_url: &str) -> Option<LanEpisodeHit> {
        if self.background.load(Ordering::Relaxed) {
            return None;
        }
        let (access_key, keys) = {
            let st = self.state.lock().unwrap();
            if !st.cfg.server_episodes_remote || st.cfg.incognito {
                return None;
            }
            (st.cfg.access_key.clone(), st.cfg.keys.clone()?)
        };
        let encoded_url = pct_encode_query(chapter_url);
        for (base_url, is_lan) in self.endpoint.candidates() {
            if !is_valid_base_url(&base_url) || !is_private_or_tailscale_url(&base_url) {
                continue;
            }
            let stream_url = format!("{base_url}/v1/episodes/stream?source={source_id}&url={encoded_url}");
            let agent = if is_lan { &self.lan_get_agent } else { &self.get_agent };
            let mut req = agent
                .head(&stream_url)
                .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
                .header("X-Holo-Vault", &keys.vault_id)
                .header("Authorization", &format!("Bearer {}", keys.auth_token));
            if let Some(ak) = access_key.as_deref().filter(|k| !k.trim().is_empty()) {
                req = req.header("X-Holo-Access", ak.trim());
            }
            match req.call() {
                Ok(resp) => {
                    if is_lan {
                        self.endpoint.mark_lan_up();
                    }
                    if resp.status().as_u16() == 200 {
                        let ctype = resp
                            .headers()
                            .get("content-type")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        let size_bytes = resp
                            .headers()
                            .get("content-length")
                            .and_then(|v| v.to_str().ok())
                            .and_then(|s| s.parse::<u64>().ok())
                            .unwrap_or(0);
                        let mut headers = vec![
                            ("X-Holo-Vault".to_string(), keys.vault_id.clone()),
                            ("Authorization".to_string(), format!("Bearer {}", keys.auth_token)),
                        ];
                        if let Some(ak) = access_key.as_deref().filter(|k| !k.trim().is_empty()) {
                            headers.push(("X-Holo-Access".to_string(), ak.trim().to_string()));
                        }
                        let label = if is_lan { "Holo Server · LAN" } else { "Holo Server · Tailscale" };
                        return Some(LanEpisodeHit {
                            url: stream_url,
                            headers,
                            peer_name: label.to_string(),
                            is_hls: ctype.contains("mpegurl"),
                            size_bytes,
                        });
                    }
                }
                Err(_) => {
                    if is_lan {
                        self.endpoint.mark_lan_down();
                    }
                }
            }
        }
        None
    }

    fn active_snapshot(&self) -> Option<(Vec<(String, bool)>, Option<String>, CloudCacheKeys, bool)> {
        if self.background.load(Ordering::Relaxed) {
            return None;
        }
        let st = self.state.lock().unwrap();
        if !st.cfg.enabled || st.cfg.incognito || st.unsupported {
            return None;
        }
        if let Some(until) = st.backoff_until
            && Instant::now() < until
        {
            return None;
        }
        let cands: Vec<(String, bool)> = self
            .endpoint
            .candidates()
            .into_iter()
            .filter(|(u, _)| is_valid_base_url(u))
            .collect();
        if cands.is_empty() {
            return None;
        }
        let keys = st.cfg.keys.clone()?;
        Some((cands, st.cfg.access_key.clone(), keys, st.tee_unsupported))
    }

    fn fetch_or_tee(
        &self,
        kind: &str,
        source_id: i64,
        cache_key_url: &str,
        target_url: &str,
        headers: &[(String, String)],
        wire_kind: Option<&str>,
    ) -> Option<Vec<u8>> {
        if !target_url.starts_with("http://") && !target_url.starts_with("https://") {
            return None;
        }
        let is_hls = wire_kind == Some("hls");
        let (candidates, access_key, keys, tee_unsupported) = self.active_snapshot()?;
        if tee_unsupported {
            return if is_hls {
                None
            } else {
                self.fetch_object_readonly(kind, source_id, cache_key_url)
            };
        }
        let host = extract_host(target_url);
        if let Some(ref h) = host {
            let mut st = self.state.lock().unwrap();
            if let Some(&until) = st.blocked_hosts.get(h) {
                if Instant::now() < until {
                    return None;
                }
                st.blocked_hosts.remove(h);
            }
        }

        let object_key = keys.object_key(kind, source_id, cache_key_url);
        let cache_key_hex = keys.enc_key_hex();
        let payload = TeeFetchBody { url: target_url, headers, kind: wire_kind };
        let backend = self.state.lock().unwrap().cfg.server_cache_backend.clone();

        let mut resp_opt = None;
        for (base_url, is_lan) in candidates {
            if is_hls && backend == "disk" && !is_private_or_tailscale_url(&base_url) {
                continue;
            }
            let endpoint = format!("{base_url}/v1/cache/{object_key}/fetch");
            let agent = if is_lan { &self.lan_fetch_agent } else { &self.fetch_agent };
            let mut req = agent
                .post(&endpoint)
                .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
                .header("X-Holo-Vault", &keys.vault_id)
                .header("Authorization", &format!("Bearer {}", keys.auth_token))
                .header("X-Holo-Cache-Key", &cache_key_hex);
            if let Some(ak) = access_key.as_deref().filter(|k| !k.trim().is_empty()) {
                req = req.header("X-Holo-Access", ak.trim());
            }
            match req.send_json(&payload) {
                Ok(r) => {
                    if is_lan {
                        self.endpoint.mark_lan_up();
                    }
                    resp_opt = Some(r);
                    break;
                }
                Err(e) => {
                    log::debug!("cloud_cache: tee-fetch network error (lan={is_lan}): {e}");
                    if is_lan {
                        self.endpoint.mark_lan_down();
                        continue;
                    }
                    self.note_network_backoff();
                    return None;
                }
            }
        }
        let mut resp = resp_opt?;

        let status = resp.status().as_u16();
        match status {
            200 => {
                let is_hit = is_header_hit(
                    resp.headers()
                        .get("x-holo-cache")
                        .and_then(|v| v.to_str().ok()),
                );
                let enc = read_bounded(resp.body_mut(), MAX_DOWNLOAD_BYTES)?;
                let plain = open_cache_blob(&keys, &object_key, &enc).ok()?;
                if is_hit {
                    if is_hls {
                        self.hls_hits.fetch_add(1, Ordering::Relaxed);
                        self.hls_bytes_fetched.fetch_add(plain.len() as u64, Ordering::Relaxed);
                    } else {
                        self.hits.fetch_add(1, Ordering::Relaxed);
                        self.bytes_fetched.fetch_add(plain.len() as u64, Ordering::Relaxed);
                    }
                } else if is_hls {
                    self.hls_cached.fetch_add(1, Ordering::Relaxed);
                    self.hls_bytes_fetched.fetch_add(plain.len() as u64, Ordering::Relaxed);
                } else {
                    self.tee_cached.fetch_add(1, Ordering::Relaxed);
                    self.bytes_tee_cached.fetch_add(plain.len() as u64, Ordering::Relaxed);
                }
                self.notify_changed();
                Some(plain)
            }
            302 | 307 => {
                // Presigned S3/R2 HIT redirect (follow WITHOUT auth headers).
                let location = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())?
                    .to_string();
                let mut s3_resp = self
                    .get_agent
                    .get(&location)
                    .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
                    .call()
                    .ok()?;
                if s3_resp.status().as_u16() != 200 {
                    return None;
                }
                let enc = read_bounded(s3_resp.body_mut(), MAX_DOWNLOAD_BYTES)?;
                let plain = open_cache_blob(&keys, &object_key, &enc).ok()?;
                if is_hls {
                    self.hls_hits.fetch_add(1, Ordering::Relaxed);
                    self.hls_bytes_fetched.fetch_add(plain.len() as u64, Ordering::Relaxed);
                } else {
                    self.hits.fetch_add(1, Ordering::Relaxed);
                    self.bytes_fetched.fetch_add(plain.len() as u64, Ordering::Relaxed);
                }
                self.notify_changed();
                Some(plain)
            }
            502 => {
                // Upstream site blocked server IP (e.g. cf_clearance) or returned non-media.
                // Cool down ONLY this upstream host for 5 min and fall back to direct phone fetch!
                if let Some(h) = host {
                    self.note_host_blocked(h);
                }
                None
            }
            404 | 405 => {
                // Sync server doesn't implement /fetch yet (e.g. older OpenWrt binary); fall back to read-only GET.
                self.state.lock().unwrap().tee_unsupported = true;
                if is_hls {
                    None
                } else {
                    self.fetch_object_readonly(kind, source_id, cache_key_url)
                }
            }
            501 => {
                if !is_hls {
                    self.note_unsupported();
                }
                None
            }
            401 | 403 | 429 | 500..=599 => {
                self.note_network_backoff();
                None
            }
            _ => None,
        }
    }

    fn fetch_object_readonly(&self, kind: &str, source_id: i64, url: &str) -> Option<Vec<u8>> {
        let (candidates, access_key, keys, _) = self.active_snapshot()?;
        let object_key = keys.object_key(kind, source_id, url);

        // Negative-miss fast path
        {
            let mut st = self.state.lock().unwrap();
            if let Some(&exp) = st.misses.get(&object_key) {
                if Instant::now() < exp {
                    return None;
                }
                st.misses.remove(&object_key);
            }
        }

        let mut resp_opt = None;
        for (base_url, is_lan) in candidates {
            let endpoint = format!("{base_url}/v1/cache/{object_key}");
            let agent = if is_lan { &self.lan_get_agent } else { &self.get_agent };
            let mut req = agent
                .get(&endpoint)
                .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
                .header("X-Holo-Vault", &keys.vault_id)
                .header("Authorization", &format!("Bearer {}", keys.auth_token));
            if let Some(ak) = access_key.as_deref().filter(|k| !k.trim().is_empty()) {
                req = req.header("X-Holo-Access", ak.trim());
            }
            match req.call() {
                Ok(r) => {
                    if is_lan {
                        self.endpoint.mark_lan_up();
                    }
                    resp_opt = Some(r);
                    break;
                }
                Err(e) => {
                    log::debug!("cloud_cache: GET network error (lan={is_lan}): {e}");
                    if is_lan {
                        self.endpoint.mark_lan_down();
                        continue;
                    }
                    self.note_network_backoff();
                    return None;
                }
            }
        }
        let mut resp = resp_opt?;

        let status = resp.status().as_u16();
        let ciphertext = match status {
            200 => read_bounded(resp.body_mut(), MAX_DOWNLOAD_BYTES)?,
            302 | 307 => {
                let location = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())?
                    .to_string();
                let mut s3_resp = match self
                    .get_agent
                    .get(&location)
                    .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
                    .call()
                {
                    Ok(r) => r,
                    Err(e) => {
                        log::debug!("cloud_cache: presigned GET error: {e}");
                        self.note_network_backoff();
                        return None;
                    }
                };
                match s3_resp.status().as_u16() {
                    200 => read_bounded(s3_resp.body_mut(), MAX_DOWNLOAD_BYTES)?,
                    404 => {
                        self.note_miss(object_key);
                        return None;
                    }
                    _ => return None,
                }
            }
            404 => {
                self.note_miss(object_key);
                return None;
            }
            501 => {
                self.note_unsupported();
                return None;
            }
            401 | 403 | 429 | 500..=599 => {
                self.note_network_backoff();
                return None;
            }
            _ => return None,
        };

        let plaintext = match open_cache_blob(&keys, &object_key, &ciphertext) {
            Ok(p) => p,
            Err(e) => {
                log::debug!("cloud_cache: decrypt failed: {e}");
                return None;
            }
        };
        self.hits.fetch_add(1, Ordering::Relaxed);
        self.bytes_fetched
            .fetch_add(plaintext.len() as u64, Ordering::Relaxed);
        self.notify_changed();
        Some(plaintext)
    }

    fn note_miss(&self, key: String) {
        let mut st = self.state.lock().unwrap();
        if st.misses.len() >= MAX_TRACKED_KEYS {
            let now = Instant::now();
            st.misses.retain(|_, exp| *exp > now);
            if st.misses.len() >= MAX_TRACKED_KEYS {
                st.misses.clear();
            }
        }
        st.misses.insert(key, Instant::now() + MISS_TTL);
    }

    fn note_host_blocked(&self, host: String) {
        let mut st = self.state.lock().unwrap();
        if st.blocked_hosts.len() >= MAX_TRACKED_HOSTS {
            let now = Instant::now();
            st.blocked_hosts.retain(|_, exp| *exp > now);
            if st.blocked_hosts.len() >= MAX_TRACKED_HOSTS {
                st.blocked_hosts.clear();
            }
        }
        st.blocked_hosts.insert(host, Instant::now() + HOST_FAIL_TTL);
    }

    fn note_unsupported(&self) {
        let cb = {
            let mut st = self.state.lock().unwrap();
            st.unsupported = true;
            st.on_change.clone()
        };
        if let Some(cb) = cb {
            cb();
        }
    }

    fn note_network_backoff(&self) {
        self.state.lock().unwrap().backoff_until = Some(Instant::now() + ERROR_BACKOFF);
    }

    fn notify_changed(&self) {
        let cb = self.state.lock().unwrap().on_change.clone();
        if let Some(cb) = cb {
            cb();
        }
    }
}

fn read_bounded(body: &mut ureq::Body, max_bytes: usize) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut reader = body.as_reader().take((max_bytes + 1) as u64);
    let mut buf = Vec::new();
    reader.read_to_end(&mut buf).ok()?;
    if buf.is_empty() || buf.len() > max_bytes {
        return None;
    }
    Some(buf)
}

/// Strips volatile CDN auth/expiry query parameters so cached HLS segments still HIT across token rotation.
pub fn normalize_hls_seg_key(raw: &str) -> String {
    let trimmed = raw.trim();
    let Some((base, query)) = trimmed.split_once('?') else {
        return trimmed.to_string();
    };
    let query = query.split('#').next().unwrap_or("");
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let key = pair.split('=').next().unwrap_or("").to_ascii_lowercase();
            !matches!(
                key.as_str(),
                "token"
                    | "sig"
                    | "signature"
                    | "expires"
                    | "exp"
                    | "hdnts"
                    | "auth"
                    | "key"
                    | "hash"
                    | "t"
                    | "e"
                    | "md5"
                    | "s"
                    | "st"
                    | "policy"
                    | "key-pair-id"
            ) && !key.is_empty()
        })
        .collect();
    if kept.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", kept.join("&"))
    }
}

fn pct_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{derive_vault_keys, seal_cache_blob, seal_cache_blob_v2};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn seal_open_cache_blob_v1_and_v2_are_zero_knowledge_and_authenticated() {
        let vk = derive_vault_keys("super-secret-passphrase-12345").unwrap();
        let ck = vk.cloud_cache_keys();
        let key = ck.object_key("page", 42, "https://cdn.example.com/ch1/001.jpg");
        assert_eq!(key.len(), 64);
        assert_eq!(ck.enc_key_hex().len(), 64);

        let plain = b"\xff\xd8\xff\xe0FAKE_JPEG_DATA_FOR_TEST";

        // HCC2 (AES-256-GCM, Worker compatible)
        let enc2 = seal_cache_blob_v2(&ck, &key, plain).unwrap();
        assert_eq!(&enc2[..4], b"HCC2");
        assert!(!enc2.windows(plain.len()).any(|w| w == plain));
        assert_eq!(open_cache_blob(&ck, &key, &enc2).unwrap(), plain);

        // Wrong object key AAD fails
        let other_key = ck.object_key("page", 42, "https://cdn.example.com/ch1/002.jpg");
        assert!(open_cache_blob(&ck, &other_key, &enc2).is_err());

        // Wrong passphrase fails
        let other_ck = derive_vault_keys("different-passphrase-99999").unwrap().cloud_cache_keys();
        assert!(open_cache_blob(&other_ck, &key, &enc2).is_err());

        // Legacy HCC1 (XChaCha20-Poly1305) still decrypts cleanly
        let enc1 = seal_cache_blob(&ck, &key, plain).unwrap();
        assert_eq!(&enc1[..4], b"HCC1");
        assert_eq!(open_cache_blob(&ck, &key, &enc1).unwrap(), plain);
    }

    #[test]
    fn tee_fetch_roundtrip_and_host_cooldown_on_502_never_uploads_images() {
        let vk = derive_vault_keys("test-passphrase-for-tee-fetch").unwrap();
        let ck = vk.cloud_cache_keys();
        let ck_srv = ck.clone();
        let img_bytes = b"\xff\xd8\xff\xe0FAKE_PAGE_IMAGE_PAYLOAD_1234567890".to_vec();
        let img_srv = img_bytes.clone();

        let srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = srv.local_addr().unwrap();
        let r2_store = Arc::new(Mutex::new(HashMap::<String, Vec<u8>>::new()));
        let r2_srv = r2_store.clone();
        let blocked_calls = Arc::new(AtomicU64::new(0));
        let blocked_srv = blocked_calls.clone();

        std::thread::spawn(move || {
            for stream in srv.incoming().flatten() {
                let mut stream = stream;
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let n = stream.read(&mut tmp).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let hdr_s = String::from_utf8_lossy(&buf[..pos]);
                        for line in hdr_s.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(hend) = header_end
                        && buf.len() >= hend + content_len
                    {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&buf);
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("");
                let body_str = header_end.map(|h| String::from_utf8_lossy(&buf[h..])).unwrap_or_default();

                if path.starts_with("/v1/cache/") && path.ends_with("/fetch") {
                    let obj_key = path
                        .trim_start_matches("/v1/cache/")
                        .trim_end_matches("/fetch")
                        .to_string();
                    if body_str.contains("blocked.example.com") {
                        blocked_srv.fetch_add(1, Ordering::Relaxed);
                        let _ = stream.write_all(
                            b"HTTP/1.1 502 Bad Gateway\r\nX-Holo-Cache: UPSTREAM-FAIL\r\nContent-Length: 2\r\n\r\n{}",
                        );
                        continue;
                    }
                    let mut store = r2_srv.lock().unwrap();
                    if let Some(hit) = store.get(&obj_key) {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nX-Holo-Cache: HIT\r\nContent-Length: {}\r\n\r\n",
                            hit.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(hit);
                    } else {
                        let enc = seal_cache_blob_v2(&ck_srv, &obj_key, &img_srv).unwrap();
                        store.insert(obj_key, enc.clone());
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nX-Holo-Cache: MISS\r\nContent-Length: {}\r\n\r\n",
                            enc.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(&enc);
                    }
                }
            }
        });

        let svc = CloudCacheService::new();
        svc.reconfigure(CloudCacheConfig {
            enabled: true,
            base_url: format!("http://{addr}"),
            access_key: None,
            keys: Some(ck.clone()),
            incognito: false,
            server_cache_backend: "disk".into(),
            ..CloudCacheConfig::default()
        });

        let url = "https://cdn.example.com/ch1/page1.jpg";
        // 1. MISS -> Worker fetches upstream, encrypts HCC2, returns image in 1 roundtrip!
        let got1 = svc.fetch_page_or_tee(7, url, &[("Referer".into(), "https://example.com".into())]);
        assert_eq!(got1.as_deref(), Some(img_bytes.as_slice()));
        assert_eq!(svc.status().uploads, 1);
        assert_eq!(svc.status().hits, 0);

        // 2. HIT -> served straight from R2!
        let got2 = svc.fetch_page_or_tee(7, url, &[]);
        assert_eq!(got2.as_deref(), Some(img_bytes.as_slice()));
        assert_eq!(svc.status().hits, 1);

        // 3. Blocked upstream host returns 502 -> falls back cleanly AND cools down host (second call hits 0 network!)
        assert!(svc.fetch_page_or_tee(7, "https://blocked.example.com/1.jpg", &[]).is_none());
        assert!(svc.fetch_page_or_tee(7, "https://blocked.example.com/2.jpg", &[]).is_none());
        assert_eq!(blocked_calls.load(Ordering::Relaxed), 1, "blocked host must cool down after first 502");

        // 4. Home disk cache over a public Cloudflare Tunnel URL automatically bypasses HLS caching!
        svc.reconfigure(CloudCacheConfig {
            enabled: true,
            base_url: "https://sync.example.com".into(),
            keys: Some(ck.clone()),
            hls_enabled: true,
            server_cache_backend: "disk".into(),
            server_hls_supported: true,
            ..CloudCacheConfig::default()
        });
        assert!(!svc.is_hls_active());
        assert!(svc.status().hls_paused_cf_tunnel);

        // Same home disk over LAN or Tailscale enables HLS caching.
        svc.reconfigure(CloudCacheConfig {
            enabled: true,
            base_url: "https://sync.example.com".into(),
            lan_url: format!("http://{addr}"),
            keys: Some(ck.clone()),
            hls_enabled: true,
            server_cache_backend: "disk".into(),
            server_hls_supported: true,
            ..CloudCacheConfig::default()
        });
        assert!(svc.is_hls_active());
        assert!(!svc.status().hls_paused_cf_tunnel);

        // 5. Incognito suppresses completely
        svc.reconfigure(CloudCacheConfig {
            enabled: true,
            base_url: format!("http://{addr}"),
            access_key: None,
            keys: None,
            incognito: true,
            ..CloudCacheConfig::default()
        });
        assert!(svc.fetch_page_or_tee(7, url, &[]).is_none());
    }

    #[test]
    fn normalize_hls_seg_key_strips_volatile_tokens() {
        let a = normalize_hls_seg_key("https://cdn.example/v/seg01.ts?token=abc&expires=111&q=1080");
        let b = normalize_hls_seg_key("https://cdn.example/v/seg01.ts?token=xyz&expires=999&q=1080");
        assert_eq!(a, b);
        assert_eq!(a, "https://cdn.example/v/seg01.ts?q=1080");
    }
}
