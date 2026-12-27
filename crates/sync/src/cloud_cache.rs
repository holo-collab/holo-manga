//! Personal zero-knowledge E2EE Cloud Cache client backed by `holo-sync`'s optional
//! `/v1/cache/<key>` endpoint (OpenWrt S3/R2 presigned redirects or Cloudflare Worker R2).
//!
//! Security & privacy invariants:
//! - Every object key is a keyed SHA-256 hash (`CloudCacheKeys::object_key`) so neither
//!   the sync server nor R2/S3 ever learns which source, title, chapter, or URL is cached.
//! - Every payload is encrypted client-side with `XChaCha20-Poly1305` (`HCC1` wire format)
//!   before upload; `Authorization` / `X-Holo-*` headers are NEVER forwarded to presigned
//!   S3/R2 URLs (manual redirect handling with `max_redirects(0)`).
//! - Incognito mode immediately suppresses both reads and uploads.
//!
//! Power & battery invariants:
//! - Zero background polling timers or periodic wakeups.
//! - Upload worker thread is spawned lazily on first upload with low/E-core QoS and a
//!   bounded channel (`32` items, drop-newest on overflow) so fast webtoon scrolling never
//!   pegs P-cores or buffers unbounded RAM.
//! - `404` misses are negative-cached (5 min TTL) and `501` / unreachable servers cool down
//!   automatically so missing/offline cloud cache adds zero steady-state latency or radio wake.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::crypto::{CloudCacheKeys, open_cache_blob, seal_cache_blob};

const MAX_UPLOAD_BYTES: usize = 12 * 1024 * 1024;
const MAX_DOWNLOAD_BYTES: usize = 16 * 1024 * 1024;
const MAX_PENDING_UPLOADS: usize = 32;
const MAX_TRACKED_KEYS: usize = 2048;
const MISS_TTL: Duration = Duration::from_secs(5 * 60);
const ERROR_BACKOFF: Duration = Duration::from_secs(2 * 60);
const GET_TIMEOUT: Duration = Duration::from_secs(8);
const PUT_TIMEOUT: Duration = Duration::from_secs(25);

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
    pub uploads: u64,
    pub bytes_fetched: u64,
    pub bytes_uploaded: u64,
}

struct UploadTask {
    base_url: String,
    access_key: Option<String>,
    keys: CloudCacheKeys,
    object_key: String,
    plaintext: Vec<u8>,
}

#[derive(Deserialize)]
struct UploadHandshake {
    #[serde(default)]
    mode: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    max_bytes: usize,
}

struct InnerState {
    cfg: CloudCacheConfig,
    unsupported: bool,
    backoff_until: Option<Instant>,
    misses: HashMap<String, Instant>,
    uploaded: HashSet<String>,
    uploaded_order: VecDeque<String>,
    upload_tx: Option<SyncSender<UploadTask>>,
    on_change: Option<Arc<dyn Fn() + Send + Sync>>,
}

pub struct CloudCacheService {
    state: Mutex<InnerState>,
    background: AtomicBool,
    hits: AtomicU64,
    uploads: AtomicU64,
    bytes_fetched: AtomicU64,
    bytes_uploaded: AtomicU64,
    get_agent: ureq::Agent,
    put_agent: ureq::Agent,
}

fn lower_thread_qos() {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        }
        unsafe {
            let _ = pthread_set_qos_class_self_np(0x09, 0); // QOS_CLASS_BACKGROUND
        }
    }
    #[cfg(any(target_os = "android", target_os = "linux"))]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        unsafe {
            let _ = setpriority(0, 0, 10);
        }
    }
    #[cfg(target_os = "windows")]
    {
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32;
        }
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), -1); // THREAD_PRIORITY_BELOW_NORMAL
        }
    }
}

fn build_no_redirect_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_global(Some(timeout))
        .build()
        .into()
}

impl CloudCacheService {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(InnerState {
                cfg: CloudCacheConfig::default(),
                unsupported: false,
                backoff_until: None,
                misses: HashMap::new(),
                uploaded: HashSet::new(),
                uploaded_order: VecDeque::new(),
                upload_tx: None,
                on_change: None,
            }),
            background: AtomicBool::new(false),
            hits: AtomicU64::new(0),
            uploads: AtomicU64::new(0),
            bytes_fetched: AtomicU64::new(0),
            bytes_uploaded: AtomicU64::new(0),
            get_agent: build_no_redirect_agent(GET_TIMEOUT),
            put_agent: build_no_redirect_agent(PUT_TIMEOUT),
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
                st.backoff_until = None;
                st.misses.clear();
                st.uploaded.clear();
                st.uploaded_order.clear();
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
            uploads: self.uploads.load(Ordering::Relaxed),
            bytes_fetched: self.bytes_fetched.load(Ordering::Relaxed),
            bytes_uploaded: self.bytes_uploaded.load(Ordering::Relaxed),
        }
    }

    /// Attempts to fetch and decrypt a cached cover from the user's personal E2EE cloud cache.
    pub fn fetch_cover(&self, source_id: i64, url: &str) -> Option<Vec<u8>> {
        self.fetch_object("cover", source_id, url)
    }

    /// Attempts to fetch and decrypt a cached manga page from the user's personal E2EE cloud cache.
    pub fn fetch_page(&self, source_id: i64, url: &str) -> Option<Vec<u8>> {
        self.fetch_object("page", source_id, url)
    }

    /// Opportunistically encrypts and uploads a cover in the background (low QoS, non-blocking).
    pub fn put_cover_async(self: &Arc<Self>, source_id: i64, url: &str, bytes: &[u8]) {
        self.put_object_async("cover", source_id, url, bytes);
    }

    /// Opportunistically encrypts and uploads a manga page in the background (low QoS, non-blocking).
    pub fn put_page_async(self: &Arc<Self>, source_id: i64, url: &str, bytes: &[u8]) {
        self.put_object_async("page", source_id, url, bytes);
    }

    fn active_snapshot(&self) -> Option<(String, Option<String>, CloudCacheKeys)> {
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
        Some((st.cfg.base_url.clone(), st.cfg.access_key.clone(), keys))
    }

    fn fetch_object(&self, kind: &str, source_id: i64, url: &str) -> Option<Vec<u8>> {
        let (base_url, access_key, keys) = self.active_snapshot()?;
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
                log::debug!("cloud cache GET {kind} error: {e}");
                self.mark_backoff();
                return None;
            }
        };
        let status = resp.status().as_u16();

        let ciphertext = match status {
            200 => match resp.body_mut().with_config().limit(MAX_DOWNLOAD_BYTES as u64).read_to_vec() {
                Ok(b) => b,
                Err(e) => {
                    log::debug!("cloud cache read direct body failed: {e}");
                    self.mark_backoff();
                    return None;
                }
            },
            307 | 302 | 303 => {
                let loc = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                if !is_valid_base_url(&loc) {
                    self.mark_backoff();
                    return None;
                }
                // Follow presigned S3/R2 redirect with ZERO Holo auth headers.
                let mut s3_resp = match self
                    .get_agent
                    .get(&loc)
                    .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
                    .call()
                {
                    Ok(r) => r,
                    Err(e) => {
                        log::debug!("cloud cache presigned GET failed: {e}");
                        self.mark_backoff();
                        return None;
                    }
                };
                let s3_status = s3_resp.status().as_u16();
                if s3_status == 404 {
                    self.record_miss(object_key);
                    return None;
                }
                if s3_status != 200 {
                    log::debug!("cloud cache presigned GET returned HTTP {s3_status}");
                    self.mark_backoff();
                    return None;
                }
                match s3_resp.body_mut().with_config().limit(MAX_DOWNLOAD_BYTES as u64).read_to_vec() {
                    Ok(b) => b,
                    Err(e) => {
                        log::debug!("cloud cache presigned body read failed: {e}");
                        self.mark_backoff();
                        return None;
                    }
                }
            }
            404 => {
                self.record_miss(object_key);
                return None;
            }
            501 => {
                self.mark_unsupported();
                return None;
            }
            _ => {
                log::debug!("cloud cache GET returned HTTP {status}");
                self.mark_backoff();
                return None;
            }
        };

        match open_cache_blob(&keys, &object_key, &ciphertext) {
            Ok(plain) => {
                self.hits.fetch_add(1, Ordering::Relaxed);
                self.bytes_fetched.fetch_add(plain.len() as u64, Ordering::Relaxed);
                self.record_uploaded(object_key);
                self.notify_change();
                Some(plain)
            }
            Err(e) => {
                log::warn!("cloud cache decrypt rejected tampered/mismatched blob: {e}");
                self.record_miss(object_key);
                None
            }
        }
    }

    fn put_object_async(self: &Arc<Self>, kind: &str, source_id: i64, url: &str, bytes: &[u8]) {
        if bytes.is_empty() || bytes.len() > MAX_UPLOAD_BYTES {
            return;
        }
        let Some((base_url, access_key, keys)) = self.active_snapshot() else {
            return;
        };
        let object_key = keys.object_key(kind, source_id, url);

        let tx = {
            let mut st = self.state.lock().unwrap();
            if st.uploaded.contains(&object_key) {
                return;
            }
            // Mark in-flight as known so duplicate parallel calls don't double-upload.
            if st.uploaded.insert(object_key.clone()) {
                st.uploaded_order.push_back(object_key.clone());
                while st.uploaded_order.len() > MAX_TRACKED_KEYS {
                    if let Some(old) = st.uploaded_order.pop_front() {
                        st.uploaded.remove(&old);
                    }
                }
            }
            st.misses.remove(&object_key);
            if st.upload_tx.is_none() {
                let (tx, rx) = mpsc::sync_channel::<UploadTask>(MAX_PENDING_UPLOADS);
                let svc = Arc::clone(self);
                let _ = std::thread::Builder::new()
                    .name("holo-cloud-cache-up".into())
                    .spawn(move || {
                        lower_thread_qos();
                        while let Ok(task) = rx.recv() {
                            svc.run_upload(task);
                        }
                    });
                st.upload_tx = Some(tx);
            }
            st.upload_tx.clone()
        };

        if let Some(tx) = tx {
            let _ = tx.try_send(UploadTask {
                base_url,
                access_key,
                keys,
                object_key,
                plaintext: bytes.to_vec(),
            });
        }
    }

    fn run_upload(&self, task: UploadTask) {
        if self.background.load(Ordering::Relaxed) {
            return;
        }
        {
            let st = self.state.lock().unwrap();
            if !st.cfg.enabled || st.cfg.incognito || st.unsupported {
                return;
            }
            if let Some(until) = st.backoff_until
                && Instant::now() < until
            {
                return;
            }
        }

        let ciphertext = match seal_cache_blob(&task.keys, &task.object_key, &task.plaintext) {
            Ok(b) => b,
            Err(_) => return,
        };

        let handshake_url = format!(
            "{}/v1/cache/{}/upload?size={}",
            task.base_url,
            task.object_key,
            ciphertext.len()
        );
        let mut hreq = self
            .put_agent
            .post(&handshake_url)
            .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
            .header("X-Holo-Vault", &task.keys.vault_id)
            .header("Authorization", &format!("Bearer {}", task.keys.auth_token));
        if let Some(ak) = task.access_key.as_deref().filter(|k| !k.trim().is_empty()) {
            hreq = hreq.header("X-Holo-Access", ak.trim());
        }

        let mut hresp = match hreq.send_empty() {
            Ok(r) => r,
            Err(e) => {
                log::debug!("cloud cache upload handshake failed: {e}");
                self.mark_backoff();
                self.unmark_uploaded(&task.object_key);
                return;
            }
        };
        let hstatus = hresp.status().as_u16();
        if hstatus == 501 {
            self.mark_unsupported();
            return;
        }
        if hstatus == 413 {
            return;
        }
        if hstatus != 200 {
            log::debug!("cloud cache upload handshake HTTP {hstatus}");
            self.mark_backoff();
            self.unmark_uploaded(&task.object_key);
            return;
        }

        let hs: UploadHandshake = match hresp
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_to_string()
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
        {
            Some(v) => v,
            None => {
                self.mark_backoff();
                self.unmark_uploaded(&task.object_key);
                return;
            }
        };
        if hs.max_bytes > 0 && ciphertext.len() > hs.max_bytes {
            return;
        }

        let put_ok = match hs.mode.as_str() {
            "presigned" if is_valid_base_url(&hs.url) => {
                // Direct PUT to presigned S3/R2 URL with ZERO Holo auth headers.
                match self
                    .put_agent
                    .put(&hs.url)
                    .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
                    .header("Content-Type", "application/octet-stream")
                    .send(&ciphertext[..])
                {
                    Ok(r) => matches!(r.status().as_u16(), 200 | 201 | 204),
                    Err(e) => {
                        log::debug!("cloud cache presigned PUT failed: {e}");
                        false
                    }
                }
            }
            "direct" => {
                let target = if is_valid_base_url(&hs.url) {
                    hs.url
                } else {
                    format!("{}/v1/cache/{}", task.base_url, task.object_key)
                };
                let mut preq = self
                    .put_agent
                    .put(&target)
                    .header("User-Agent", concat!("Holo Manga/", env!("CARGO_PKG_VERSION")))
                    .header("Content-Type", "application/octet-stream")
                    .header("X-Holo-Vault", &task.keys.vault_id)
                    .header("Authorization", &format!("Bearer {}", task.keys.auth_token));
                if let Some(ak) = task.access_key.as_deref().filter(|k| !k.trim().is_empty()) {
                    preq = preq.header("X-Holo-Access", ak.trim());
                }
                match preq.send(&ciphertext[..]) {
                    Ok(r) => matches!(r.status().as_u16(), 200 | 201 | 204),
                    Err(e) => {
                        log::debug!("cloud cache direct PUT failed: {e}");
                        false
                    }
                }
            }
            _ => false,
        };

        if put_ok {
            self.uploads.fetch_add(1, Ordering::Relaxed);
            self.bytes_uploaded.fetch_add(ciphertext.len() as u64, Ordering::Relaxed);
            self.notify_change();
        } else {
            self.mark_backoff();
            self.unmark_uploaded(&task.object_key);
        }
    }

    fn record_miss(&self, key: String) {
        let mut st = self.state.lock().unwrap();
        if st.misses.len() >= MAX_TRACKED_KEYS {
            let now = Instant::now();
            st.misses.retain(|_, &mut exp| exp > now);
            if st.misses.len() >= MAX_TRACKED_KEYS {
                st.misses.clear();
            }
        }
        st.misses.insert(key, Instant::now() + MISS_TTL);
    }

    fn record_uploaded(&self, key: String) {
        let mut st = self.state.lock().unwrap();
        if st.uploaded.insert(key.clone()) {
            st.uploaded_order.push_back(key);
            while st.uploaded_order.len() > MAX_TRACKED_KEYS {
                if let Some(old) = st.uploaded_order.pop_front() {
                    st.uploaded.remove(&old);
                }
            }
        }
    }

    fn unmark_uploaded(&self, key: &str) {
        let mut st = self.state.lock().unwrap();
        st.uploaded.remove(key);
    }

    fn mark_backoff(&self) {
        self.state.lock().unwrap().backoff_until = Some(Instant::now() + ERROR_BACKOFF);
    }

    fn mark_unsupported(&self) {
        let cb = {
            let mut st = self.state.lock().unwrap();
            st.unsupported = true;
            st.on_change.clone()
        };
        if let Some(cb) = cb {
            cb();
        }
    }

    fn notify_change(&self) {
        let cb = self.state.lock().unwrap().on_change.clone();
        if let Some(cb) = cb {
            cb();
        }
    }
}

fn is_valid_base_url(raw: &str) -> bool {
    let s = raw.trim();
    (s.starts_with("https://") || s.starts_with("http://")) && !s.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::derive_vault_keys;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn seal_open_cache_blob_is_zero_knowledge_and_authenticated() {
        let vk = derive_vault_keys("super-secret-passphrase-123").unwrap();
        let ck = vk.cloud_cache_keys();
        let key = ck.object_key("page", 42, "https://site.example/manga/1/page1.webp");
        assert_eq!(key.len(), 64);
        assert!(key.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(!key.contains("site") && !key.contains("page1"));

        let plain = b"\x89PNG\r\n\x1a\nfake-image-payload-bytes";
        let sealed = seal_cache_blob(&ck, &key, plain).unwrap();
        assert_eq!(&sealed[..4], b"HCC1");
        assert!(!sealed.windows(4).any(|w| w == b"fake"), "ciphertext must not leak plaintext");

        let opened = open_cache_blob(&ck, &key, &sealed).unwrap();
        assert_eq!(opened, plain);

        // Swapping to another object key fails AAD verification
        let other_key = ck.object_key("page", 42, "https://site.example/manga/1/page2.webp");
        assert!(open_cache_blob(&ck, &other_key, &sealed).is_err());

        // Flipping 1 byte fails AEAD authentication
        let mut tampered = sealed.clone();
        *tampered.last_mut().unwrap() ^= 0x01;
        assert!(open_cache_blob(&ck, &key, &tampered).is_err());

        // Different passphrase cannot decrypt
        let vk2 = derive_vault_keys("another-different-passphrase").unwrap();
        assert!(open_cache_blob(&vk2.cloud_cache_keys(), &key, &sealed).is_err());
    }

    fn read_http_req(stream: &mut std::net::TcpStream) -> (String, String, HashMap<String, String>, Vec<u8>) {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let header_end;
        loop {
            let n = stream.read(&mut tmp).unwrap();
            if n == 0 {
                header_end = buf.len();
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = pos + 4;
                break;
            }
        }
        let head_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let mut lines = head_str.lines();
        let first = lines.next().unwrap_or("");
        let mut parts = first.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("").to_string();
        let mut headers = HashMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        let content_len: usize = headers.get("content-length").and_then(|s| s.parse().ok()).unwrap_or(0);
        let mut body = buf[header_end..].to_vec();
        while body.len() < content_len {
            let n = stream.read(&mut tmp).unwrap();
            if n == 0 {
                break;
            }
            body.extend_from_slice(&tmp[..n]);
        }
        body.truncate(content_len);
        (method, path, headers, body)
    }

    #[test]
    fn presigned_redirect_roundtrip_never_leaks_auth_headers_to_s3() {
        let s3_store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let leaked_auth = Arc::new(AtomicBool::new(false));

        // Mock S3/R2 server
        let s3_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let s3_addr = s3_listener.local_addr().unwrap();
        let s3_store_bg = Arc::clone(&s3_store);
        let leaked_bg = Arc::clone(&leaked_auth);
        std::thread::spawn(move || {
            for stream in s3_listener.incoming().flatten() {
                let mut stream = stream;
                let (method, path, headers, body) = read_http_req(&mut stream);
                if headers.contains_key("authorization")
                    || headers.contains_key("x-holo-vault")
                    || headers.contains_key("x-holo-access")
                {
                    leaked_bg.store(true, Ordering::SeqCst);
                }
                let key = path.split('?').next().unwrap_or("").to_string();
                let resp = match method.as_str() {
                    "PUT" => {
                        s3_store_bg.lock().unwrap().insert(key, body);
                        b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                    }
                    "GET" => {
                        if let Some(data) = s3_store_bg.lock().unwrap().get(&key) {
                            let mut r = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                data.len()
                            )
                            .into_bytes();
                            r.extend_from_slice(data);
                            r
                        } else {
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                        }
                    }
                    _ => b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                };
                let _ = stream.write_all(&resp);
            }
        });

        // Mock OpenWrt holo-sync server returning presigned redirect/JSON
        let router_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let router_addr = router_listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in router_listener.incoming().flatten() {
                let mut stream = stream;
                let (method, path, headers, _body) = read_http_req(&mut stream);
                let ok_auth = headers.contains_key("x-holo-vault") && headers.contains_key("authorization");
                let resp = if !ok_auth {
                    b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                } else if method == "POST" && path.contains("/upload") {
                    let key = path.trim_start_matches("/v1/cache/").split('/').next().unwrap();
                    let body = format!(
                        r#"{{"mode":"presigned","url":"http://{s3_addr}/bucket/{key}.bin?X-Amz-Signature=ok","expires_in":60,"max_bytes":16777216}}"#
                    );
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .into_bytes()
                } else if method == "GET" && path.starts_with("/v1/cache/") {
                    let key = path.trim_start_matches("/v1/cache/");
                    format!(
                        "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{s3_addr}/bucket/{key}.bin?X-Amz-Signature=ok\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .into_bytes()
                } else {
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                };
                let _ = stream.write_all(&resp);
            }
        });

        let vk = derive_vault_keys("my-router-r2-test-passphrase").unwrap();
        let svc = CloudCacheService::new();
        svc.reconfigure(CloudCacheConfig {
            enabled: true,
            base_url: format!("http://{router_addr}"),
            access_key: Some("router-gate".into()),
            keys: Some(vk.cloud_cache_keys()),
            incognito: false,
        });

        let payload = b"WEBP-ENCRYPTED-MANGA-PAGE-1234567890";
        // Upload asynchronously
        svc.put_page_async(99, "https://comix.li/p/1.webp", payload);
        let deadline = Instant::now() + Duration::from_secs(5);
        while svc.status().uploads == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(svc.status().uploads, 1, "expected 1 upload to S3");

        // Verify stored object in S3 is encrypted (not plaintext!)
        {
            let map = s3_store.lock().unwrap();
            assert_eq!(map.len(), 1);
            let stored = map.values().next().unwrap();
            assert_eq!(&stored[..4], b"HCC1");
            assert!(!stored.windows(4).any(|w| w == b"WEBP"));
        }

        // Fetch back via a fresh client instance (no local memory cache)
        let svc2 = CloudCacheService::new();
        svc2.reconfigure(CloudCacheConfig {
            enabled: true,
            base_url: format!("http://{router_addr}"),
            access_key: Some("router-gate".into()),
            keys: Some(vk.cloud_cache_keys()),
            incognito: false,
        });
        let got = svc2.fetch_page(99, "https://comix.li/p/1.webp").expect("expected cloud cache hit");
        assert_eq!(got, payload);
        assert_eq!(svc2.status().hits, 1);
        assert!(!leaked_auth.load(Ordering::SeqCst), "Holo auth headers must NEVER be sent to presigned S3/R2 URL!");
    }
}
