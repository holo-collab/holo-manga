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
    pub access_key: Option<String>,
    pub keys: Option<CloudCacheKeys>,
    pub incognito: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudCacheStatus {
    pub enabled: bool,
    pub ready: bool,
    pub unsupported: bool,
    pub hits: u64,
    /// Number of cache-miss tee-fetches populated into R2 by the Worker/server (0 bytes uploaded by client).
    pub uploads: u64,
    pub bytes_fetched: u64,
    pub bytes_uploaded: u64,
}

#[derive(Serialize)]
struct TeeFetchBody<'a> {
    url: &'a str,
    headers: &'a [(String, String)],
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
    background: AtomicBool,
    hits: AtomicU64,
    tee_cached: AtomicU64,
    bytes_fetched: AtomicU64,
    bytes_tee_cached: AtomicU64,
    get_agent: ureq::Agent,
    fetch_agent: ureq::Agent,
}

fn build_no_redirect_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(4)))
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
            background: AtomicBool::new(false),
            hits: AtomicU64::new(0),
            tee_cached: AtomicU64::new(0),
            bytes_fetched: AtomicU64::new(0),
            bytes_tee_cached: AtomicU64::new(0),
            get_agent: build_no_redirect_agent(GET_TIMEOUT),
            fetch_agent: build_no_redirect_agent(FETCH_TIMEOUT),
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
        let cb = {
            let mut st = self.state.lock().unwrap();
            let endpoint_changed = st.cfg.base_url != cfg.base_url
                || st.cfg.enabled != cfg.enabled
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

    pub fn status(&self) -> CloudCacheStatus {
        let st = self.state.lock().unwrap();
        let ready = st.cfg.enabled
            && !st.cfg.incognito
            && !st.unsupported
            && st.cfg.keys.is_some()
            && is_valid_base_url(&st.cfg.base_url);
        CloudCacheStatus {
            enabled: st.cfg.enabled,
            ready,
            unsupported: st.unsupported,
            hits: self.hits.load(Ordering::Relaxed),
            uploads: self.tee_cached.load(Ordering::Relaxed),
            bytes_fetched: self.bytes_fetched.load(Ordering::Relaxed),
            bytes_uploaded: self.bytes_tee_cached.load(Ordering::Relaxed),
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

    /// Single-roundtrip R2 HIT or Worker tee-fetch for a cover (zero image bytes uploaded by client).
    /// Returns `None` on upstream block/error so caller falls back cleanly to direct local fetch.
    pub fn fetch_cover_or_tee(
        &self,
        cache_key_url: &str,
        target_url: &str,
        headers: &[(String, String)],
    ) -> Option<Vec<u8>> {
        self.fetch_or_tee("cover", 0, cache_key_url, target_url, headers)
    }

    /// Single-roundtrip R2 HIT or Worker tee-fetch for a manga page (zero image bytes uploaded by client).
    /// Returns `None` on upstream block/error so caller falls back cleanly to direct local fetch.
    pub fn fetch_page_or_tee(
        &self,
        source_id: i64,
        url: &str,
        headers: &[(String, String)],
    ) -> Option<Vec<u8>> {
        self.fetch_or_tee("page", source_id, url, url, headers)
    }

    fn active_snapshot(&self) -> Option<(String, Option<String>, CloudCacheKeys, bool)> {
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
        if !is_valid_base_url(&st.cfg.base_url) {
            return None;
        }
        let keys = st.cfg.keys.clone()?;
        Some((
            st.cfg.base_url.clone(),
            st.cfg.access_key.clone(),
            keys,
            st.tee_unsupported,
        ))
    }

    fn fetch_or_tee(
        &self,
        kind: &str,
        source_id: i64,
        cache_key_url: &str,
        target_url: &str,
        headers: &[(String, String)],
    ) -> Option<Vec<u8>> {
        if !target_url.starts_with("http://") && !target_url.starts_with("https://") {
            return None;
        }
        let (base_url, access_key, keys, tee_unsupported) = self.active_snapshot()?;
        if tee_unsupported {
            return self.fetch_object_readonly(kind, source_id, cache_key_url);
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
        let endpoint = format!("{base_url}/v1/cache/{object_key}/fetch");
        let cache_key_hex = keys.enc_key_hex();
        let mut req = self
            .fetch_agent
            .post(&endpoint)
            .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
            .header("X-Holo-Vault", &keys.vault_id)
            .header("Authorization", &format!("Bearer {}", keys.auth_token))
            .header("X-Holo-Cache-Key", &cache_key_hex);
        if let Some(ak) = access_key.as_deref().filter(|k| !k.trim().is_empty()) {
            req = req.header("X-Holo-Access", ak.trim());
        }

        let payload = TeeFetchBody { url: target_url, headers };
        let mut resp = match req.send_json(&payload) {
            Ok(r) => r,
            Err(e) => {
                log::debug!("cloud_cache: tee-fetch network error: {e}");
                self.note_network_backoff();
                return None;
            }
        };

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
                    self.hits.fetch_add(1, Ordering::Relaxed);
                    self.bytes_fetched
                        .fetch_add(plain.len() as u64, Ordering::Relaxed);
                } else {
                    self.tee_cached.fetch_add(1, Ordering::Relaxed);
                    self.bytes_tee_cached
                        .fetch_add(plain.len() as u64, Ordering::Relaxed);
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
                self.hits.fetch_add(1, Ordering::Relaxed);
                self.bytes_fetched
                    .fetch_add(plain.len() as u64, Ordering::Relaxed);
                self.notify_changed();
                Some(plain)
            }
            502 => {
                // Upstream site blocked Cloudflare IP (e.g. cf_clearance) or returned non-image.
                // Cool down ONLY this upstream host for 5 min and fall back to direct phone fetch!
                if let Some(h) = host {
                    self.note_host_blocked(h);
                }
                None
            }
            404 | 405 => {
                // Sync server doesn't implement /fetch yet (e.g. older OpenWrt binary); fall back to read-only GET.
                self.state.lock().unwrap().tee_unsupported = true;
                self.fetch_object_readonly(kind, source_id, cache_key_url)
            }
            501 => {
                self.note_unsupported();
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
        let (base_url, access_key, keys, _) = self.active_snapshot()?;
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

        let endpoint = format!("{base_url}/v1/cache/{object_key}");
        let mut req = self
            .get_agent
            .get(&endpoint)
            .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
            .header("X-Holo-Vault", &keys.vault_id)
            .header("Authorization", &format!("Bearer {}", keys.auth_token));
        if let Some(ak) = access_key.as_deref().filter(|k| !k.trim().is_empty()) {
            req = req.header("X-Holo-Access", ak.trim());
        }

        let mut resp = match req.call() {
            Ok(r) => r,
            Err(e) => {
                log::debug!("cloud_cache: GET network error: {e}");
                self.note_network_backoff();
                return None;
            }
        };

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
            keys: Some(ck),
            incognito: false,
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

        // 4. Incognito suppresses completely
        svc.reconfigure(CloudCacheConfig {
            enabled: true,
            base_url: format!("http://{addr}"),
            access_key: None,
            keys: None,
            incognito: true,
        });
        assert!(svc.fetch_page_or_tee(7, url, &[]).is_none());
    }
}
