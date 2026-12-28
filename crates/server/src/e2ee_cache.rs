//! Zero-upload E2EE media cache (`none`, `disk`, `s3`/`r2`) for `holo-server`.
//!
//! Uses `HCC2` (`AES-256-GCM` via `ring`) so blobs stored on NAS Local Disk or S3/R2 are
//! byte-for-byte compatible with `holo-sync-client` and the Cloudflare Worker.
//! Local Disk uses **separate** bounded LRU pools (`media/` for covers & manga pages,
//! `hls/` for anime video segments) so video chunks never evict manga covers/pages.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use holo_sync_client::CacheCapabilitiesWire;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use sha2::{Digest, Sha256};

const MAX_OBJECT_BYTES: usize = 16 * 1024 * 1024;
const TOUCH_INTERVAL_SECS: u64 = 3600;

#[derive(Clone)]
pub struct S3Cfg {
    pub endpoint: String,
    pub host_header: String,
    pub base_path: String,
    pub bucket: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
}

impl S3Cfg {
    pub fn new(
        endpoint: &str,
        bucket: &str,
        region: &str,
        access_key: &str,
        secret_key: &str,
    ) -> Result<Self, String> {
        let ep = endpoint.trim().trim_end_matches('/');
        let rest = ep
            .strip_prefix("https://")
            .or_else(|| ep.strip_prefix("http://"))
            .ok_or_else(|| "S3 endpoint must start with https:// or http://".to_string())?;
        let (host_header, base_path) = match rest.find('/') {
            Some(i) => (&rest[..i], rest[i..].trim_end_matches('/')),
            None => (rest, ""),
        };
        if host_header.is_empty() || host_header.contains(char::is_whitespace) {
            return Err("Invalid S3 endpoint host".into());
        }
        let bucket = bucket.trim().trim_matches('/');
        if bucket.is_empty() {
            return Err("S3 bucket name is required".into());
        }
        let region = region.trim();
        let region = if region.is_empty() { "auto" } else { region };
        if access_key.trim().is_empty() || secret_key.trim().is_empty() {
            return Err("S3 access key and secret key are required".into());
        }
        Ok(Self {
            endpoint: ep.to_string(),
            host_header: host_header.to_string(),
            base_path: base_path.to_string(),
            bucket: bucket.to_string(),
            region: region.to_string(),
            access_key: access_key.trim().to_string(),
            secret_key: secret_key.trim().to_string(),
        })
    }

    pub fn is_r2(&self) -> bool {
        self.endpoint.to_ascii_lowercase().contains("r2.cloudflarestorage.com")
    }

    pub fn presign(&self, method: &str, object_key: &str, now_unix_secs: u64, expires: u64) -> String {
        let (amz_date, date_stamp) = format_amz_timestamps(now_unix_secs);
        let scope = format!("{date_stamp}/{}/s3/aws4_request", self.region);
        let cred = format!("{}/{scope}", self.access_key);

        let mut uri = String::new();
        if !self.base_path.is_empty() {
            for seg in self.base_path.trim_start_matches('/').split('/') {
                uri.push('/');
                uri.push_str(&aws_uri_encode(seg));
            }
        }
        uri.push('/');
        uri.push_str(&aws_uri_encode(&self.bucket));
        for seg in object_key.trim_start_matches('/').split('/') {
            uri.push('/');
            uri.push_str(&aws_uri_encode(seg));
        }
        let mut qs = [
            ("X-Amz-Algorithm", "AWS4-HMAC-SHA256".to_string()),
            ("X-Amz-Credential", aws_uri_encode(&cred)),
            ("X-Amz-Date", amz_date.clone()),
            ("X-Amz-Expires", expires.clamp(15, 300).to_string()),
            ("X-Amz-SignedHeaders", "host".to_string()),
        ];
        qs.sort_by(|a, b| a.0.cmp(b.0));
        let canon_q = qs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
        let canon_hdr = format!("host:{}\n", self.host_header.to_ascii_lowercase());
        let canon_req = format!("{method}\n{uri}\n{canon_q}\n{canon_hdr}\nhost\nUNSIGNED-PAYLOAD");
        let canon_hash = hex_lower(&Sha256::digest(canon_req.as_bytes()));
        let sts = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{canon_hash}");
        let k_date = hmac_sha256(format!("AWS4{}", self.secret_key).as_bytes(), date_stamp.as_bytes());
        let k_reg = hmac_sha256(&k_date, self.region.as_bytes());
        let k_svc = hmac_sha256(&k_reg, b"s3");
        let k_sig = hmac_sha256(&k_svc, b"aws4_request");
        let sig = hex_lower(&hmac_sha256(&k_sig, sts.as_bytes()));
        let scheme = if self.endpoint.starts_with("http://") { "http" } else { "https" };
        format!("{scheme}://{}{uri}?{canon_q}&X-Amz-Signature={sig}", self.host_header)
    }
}

#[derive(Clone)]
pub enum E2eeBackend {
    None,
    Disk {
        media: Arc<PoolDir>,
        hls: Arc<PoolDir>,
        hls_enabled: bool,
    },
    S3 {
        cfg: Arc<S3Cfg>,
        hls_enabled: bool,
    },
}

pub struct PoolDir {
    pub root: PathBuf,
    pub max_bytes: u64,
    used_bytes: AtomicU64,
    evict_lock: Mutex<()>,
}

impl PoolDir {
    pub fn open(root: PathBuf, max_bytes: u64) -> Result<Self, String> {
        fs::create_dir_all(&root).map_err(|e| format!("create cache dir {}: {e}", root.display()))?;
        let used = dir_bin_bytes(&root);
        Ok(Self {
            root,
            max_bytes,
            used_bytes: AtomicU64::new(used),
            evict_lock: Mutex::new(()),
        })
    }

    pub fn used(&self) -> u64 {
        self.used_bytes.load(Ordering::Relaxed)
    }

    fn path_for(&self, vault_id: &str, key: &str) -> PathBuf {
        self.root.join("v1").join(vault_id).join(format!("{key}.bin"))
    }

    pub fn get(&self, vault_id: &str, key: &str) -> Option<Vec<u8>> {
        let p = self.path_for(vault_id, key);
        let meta = fs::metadata(&p).ok()?;
        let data = fs::read(&p).ok()?;
        if data.is_empty() {
            return None;
        }
        if let Ok(mtime) = meta.modified()
            && mtime.elapsed().unwrap_or_default().as_secs() >= TOUCH_INTERVAL_SECS
            && let Ok(f) = fs::OpenOptions::new().write(true).open(&p)
        {
            let _ = f.set_modified(SystemTime::now());
        }
        Some(data)
    }

    pub fn put(&self, vault_id: &str, key: &str, blob: &[u8]) -> Result<(), String> {
        let p = self.path_for(vault_id, key);
        let parent = p.parent().ok_or_else(|| "invalid cache path".to_string())?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let old = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        let tmp = parent.join(format!("{key}.tmp"));
        fs::write(&tmp, blob).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
        let new = blob.len() as u64;
        if new >= old {
            self.used_bytes.fetch_add(new - old, Ordering::Relaxed);
        } else {
            let cur = self.used_bytes.load(Ordering::Relaxed);
            self.used_bytes.store(cur.saturating_sub(old - new), Ordering::Relaxed);
        }
        if self.max_bytes > 0 && self.used_bytes.load(Ordering::Relaxed) > self.max_bytes {
            self.evict_lru();
        }
        Ok(())
    }

    fn evict_lru(&self) {
        let Ok(_g) = self.evict_lock.try_lock() else { return };
        let target = (self.max_bytes / 10).saturating_mul(9);
        let mut files = Vec::new();
        collect_bins(&self.root, &mut files);
        let mut total: u64 = files.iter().map(|(_, s, _)| *s).sum();
        if total <= self.max_bytes {
            self.used_bytes.store(total, Ordering::Relaxed);
            return;
        }
        files.sort_by_key(|(_, _, mt)| *mt);
        for (p, sz, _) in files {
            if total <= target {
                break;
            }
            if fs::remove_file(&p).is_ok() {
                total = total.saturating_sub(sz);
            }
        }
        self.used_bytes.store(total, Ordering::Relaxed);
    }
}

pub enum FetchOutcome {
    Hit(Vec<u8>),
    Redirect(String),
    Miss(Vec<u8>),
    NotFound,
    UpstreamFail(String),
    BadRequest(String),
    Disabled,
    TooLarge,
    Error(String),
}

pub struct E2eeCacheService {
    backend: Mutex<E2eeBackend>,
    fetch_agent: ureq::Agent,
    s3_agent: ureq::Agent,
}

impl E2eeCacheService {
    pub fn new(backend: E2eeBackend) -> Self {
        Self {
            backend: Mutex::new(backend),
            fetch_agent: ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_connect(Some(Duration::from_secs(5)))
                .timeout_global(Some(Duration::from_secs(15)))
                .max_redirects(5)
                .build()
                .into(),
            s3_agent: ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_connect(Some(Duration::from_secs(5)))
                .timeout_global(Some(Duration::from_secs(15)))
                .max_redirects(0)
                .build()
                .into(),
        }
    }

    pub fn set_backend(&self, backend: E2eeBackend) {
        *self.backend.lock().unwrap_or_else(|e| e.into_inner()) = backend;
    }

    pub fn caps(&self) -> CacheCapabilitiesWire {
        match &*self.backend.lock().unwrap_or_else(|e| e.into_inner()) {
            E2eeBackend::None => CacheCapabilitiesWire::default(),
            E2eeBackend::Disk { media, hls, hls_enabled } => CacheCapabilitiesWire {
                enabled: true,
                backend: "disk".to_string(),
                tee_fetch: true,
                hls_enabled: *hls_enabled,
                max_object_bytes: MAX_OBJECT_BYTES,
                cap_mb: media.max_bytes / (1024 * 1024),
                hls_cap_mb: hls.max_bytes / (1024 * 1024),
            },
            E2eeBackend::S3 { cfg, hls_enabled } => CacheCapabilitiesWire {
                enabled: true,
                backend: if cfg.is_r2() { "r2" } else { "s3" }.to_string(),
                tee_fetch: true,
                hls_enabled: *hls_enabled,
                max_object_bytes: MAX_OBJECT_BYTES,
                cap_mb: 0,
                hls_cap_mb: 0,
            },
        }
    }

    pub fn disk_usage(&self) -> (u64, u64) {
        match &*self.backend.lock().unwrap_or_else(|e| e.into_inner()) {
            E2eeBackend::Disk { media, hls, .. } => (media.used(), hls.used()),
            _ => (0, 0),
        }
    }

    pub fn get_object(&self, vault_id: &str, key: &str, now_secs: u64) -> FetchOutcome {
        let backend = self.backend.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match backend {
            E2eeBackend::None => FetchOutcome::Disabled,
            E2eeBackend::Disk { media, hls, .. } => {
                if let Some(b) = media.get(vault_id, key) {
                    FetchOutcome::Hit(b)
                } else if let Some(b) = hls.get(vault_id, key) {
                    FetchOutcome::Hit(b)
                } else {
                    FetchOutcome::NotFound
                }
            }
            E2eeBackend::S3 { cfg, .. } => {
                let obj_key = format!("v1/{vault_id}/{key}.bin");
                FetchOutcome::Redirect(cfg.presign("GET", &obj_key, now_secs, 60))
            }
        }
    }

    pub fn tee_fetch(
        &self,
        vault_id: &str,
        key: &str,
        enc_key_hex: &str,
        target_url: &str,
        headers: &[(String, String)],
        is_hls: bool,
        now_secs: u64,
    ) -> FetchOutcome {
        let backend = self.backend.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match &backend {
            E2eeBackend::None => return FetchOutcome::Disabled,
            E2eeBackend::Disk { hls_enabled, .. } | E2eeBackend::S3 { hls_enabled, .. } => {
                if is_hls && !hls_enabled {
                    return FetchOutcome::Disabled;
                }
            }
        }
        let Some(enc_key) = parse_hex32(enc_key_hex) else {
            return FetchOutcome::BadRequest("Missing or invalid X-Holo-Cache-Key header".into());
        };
        if !is_safe_upstream_url(target_url) {
            return FetchOutcome::BadRequest("Invalid or disallowed upstream URL".into());
        }

        // 1. Check backend store first.
        match &backend {
            E2eeBackend::None => unreachable!(),
            E2eeBackend::Disk { media, hls, .. } => {
                let pool = if is_hls { hls } else { media };
                if let Some(hit) = pool.get(vault_id, key) {
                    return FetchOutcome::Hit(hit);
                }
            }
            E2eeBackend::S3 { cfg, .. } => {
                let prefix = if is_hls { "hls" } else { "v1" };
                let obj_key = format!("{prefix}/{vault_id}/{key}.bin");
                let get_url = cfg.presign("GET", &obj_key, now_secs, 60);
                if let Ok(mut resp) = self.s3_agent.get(&get_url).call()
                    && resp.status().as_u16() == 200
                    && let Some(hit) = read_bounded(resp.body_mut(), MAX_OBJECT_BYTES + 64)
                {
                    return FetchOutcome::Hit(hit);
                }
            }
        }

        // 2. Fetch upstream from host IP.
        let mut req = self.fetch_agent.get(target_url);
        let mut has_ua = false;
        for (name, val) in headers {
            let low = name.trim().to_ascii_lowercase();
            let v = val.trim();
            if v.is_empty() || v.len() > 4096 || !allowed_hdr(&low) {
                continue;
            }
            if low == "user-agent" {
                has_ua = true;
            }
            req = req.header(low.as_str(), v);
        }
        if !has_ua {
            req = req.header(
                "user-agent",
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
            );
        }
        let mut upstream = match req.call() {
            Ok(r) => r,
            Err(_) => return FetchOutcome::UpstreamFail("Upstream fetch failed".into()),
        };
        let status = upstream.status().as_u16();
        if !(200..300).contains(&status) {
            return FetchOutcome::UpstreamFail(format!("Upstream HTTP {status}"));
        }
        let ctype = upstream
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ctype.contains("text/html") || ctype.contains("application/xhtml") {
            return FetchOutcome::UpstreamFail("Upstream returned HTML challenge".into());
        }
        if let Some(cl) = upstream
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<usize>().ok())
            && cl > MAX_OBJECT_BYTES
        {
            return FetchOutcome::TooLarge;
        }
        let Some(plain) = read_bounded(upstream.body_mut(), MAX_OBJECT_BYTES) else {
            return FetchOutcome::UpstreamFail("Upstream media unreadable or exceeds limit".into());
        };
        if is_hls {
            if !looks_like_hls_media(&plain) {
                return FetchOutcome::UpstreamFail("Upstream body is not valid HLS media".into());
            }
        } else if !looks_like_image(&plain) {
            return FetchOutcome::UpstreamFail("Upstream body is not a valid image".into());
        }

        // 3. Encrypt HCC2 AES-256-GCM (byte-compatible with holo-sync-client) and persist.
        let encrypted = match seal_hcc2(&enc_key, key, &plain) {
            Ok(b) => b,
            Err(e) => return FetchOutcome::Error(e),
        };
        drop(plain);
        match &backend {
            E2eeBackend::None => unreachable!(),
            E2eeBackend::Disk { media, hls, .. } => {
                let pool = if is_hls { hls } else { media };
                let _ = pool.put(vault_id, key, &encrypted);
            }
            E2eeBackend::S3 { cfg, .. } => {
                let prefix = if is_hls { "hls" } else { "v1" };
                let obj_key = format!("{prefix}/{vault_id}/{key}.bin");
                let put_url = cfg.presign("PUT", &obj_key, now_secs, 60);
                let _ = self
                    .s3_agent
                    .put(&put_url)
                    .header("Content-Type", "application/octet-stream")
                    .send(&encrypted[..]);
            }
        }
        FetchOutcome::Miss(encrypted)
    }

    /// Real write/read/delete probe for the Web Dashboard's "Test Cache" button.
    pub fn test_probe(&self, now_secs: u64) -> Result<String, String> {
        let backend = self.backend.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match backend {
            E2eeBackend::None => Err("Cache backend is set to None (Sync only)".into()),
            E2eeBackend::Disk { media, hls, hls_enabled } => {
                for (name, pool) in [("media", media), ("hls", hls)] {
                    fs::create_dir_all(&pool.root).map_err(|e| format!("{name} dir: {e}"))?;
                    let probe = pool.root.join(".holo_probe.tmp");
                    fs::write(&probe, b"holo-ok").map_err(|e| format!("{name} write: {e}"))?;
                    let got = fs::read(&probe).map_err(|e| format!("{name} read: {e}"))?;
                    let _ = fs::remove_file(&probe);
                    if got != b"holo-ok" {
                        return Err(format!("{name} probe readback mismatch"));
                    }
                }
                Ok(if hls_enabled {
                    "Local Disk E2EE verified (manga + HLS pools writable)".into()
                } else {
                    "Local Disk E2EE verified (manga pool writable)".into()
                })
            }
            E2eeBackend::S3 { cfg, hls_enabled } => {
                let obj_key = format!("v1/_probe/srv-{now_secs}.bin");
                let payload = b"holo-s3-probe";
                let put_url = cfg.presign("PUT", &obj_key, now_secs, 60);
                let pr = self
                    .s3_agent
                    .put(&put_url)
                    .header("Content-Type", "application/octet-stream")
                    .send(&payload[..])
                    .map_err(|e| format!("S3 PUT failed: {e}"))?;
                if !(200..300).contains(&pr.status().as_u16()) {
                    return Err(format!("S3 PUT returned HTTP {}", pr.status().as_u16()));
                }
                let get_url = cfg.presign("GET", &obj_key, now_secs, 60);
                let mut gr = self.s3_agent.get(&get_url).call().map_err(|e| format!("S3 GET failed: {e}"))?;
                let ok = (200..300).contains(&gr.status().as_u16())
                    && read_bounded(gr.body_mut(), 1024).as_deref() == Some(payload.as_slice());
                let del_url = cfg.presign("DELETE", &obj_key, now_secs, 60);
                let _ = self.s3_agent.delete(&del_url).call();
                if !ok {
                    return Err("S3 GET readback verification failed".into());
                }
                Ok(format!(
                    "{} bucket '{}' verified{}",
                    if cfg.is_r2() { "Cloudflare R2" } else { "S3" },
                    cfg.bucket,
                    if hls_enabled { " (remember 3-7 day lifecycle rule on hls/ prefix)" } else { "" }
                ))
            }
        }
    }
}

fn seal_hcc2(raw_key: &[u8; 32], object_key: &str, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let mut iv = [0u8; 12];
    getrandom::getrandom(&mut iv).map_err(|e| format!("rng: {e}"))?;
    let unbound = UnboundKey::new(&AES_256_GCM, raw_key).map_err(|_| "aes key init".to_string())?;
    let key = LessSafeKey::new(unbound);
    let aad = format!("HOLO-CACHE-V2:{object_key}");
    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(iv), Aad::from(aad.as_bytes()), &mut in_out)
        .map_err(|_| "aes-gcm encrypt failed".to_string())?;
    let mut out = Vec::with_capacity(4 + 12 + in_out.len());
    out.extend_from_slice(b"HCC2");
    out.extend_from_slice(&iv);
    out.extend_from_slice(&in_out);
    Ok(out)
}

fn dir_bin_bytes(root: &Path) -> u64 {
    let mut files = Vec::new();
    collect_bins(root, &mut files);
    files.iter().map(|(_, s, _)| *s).sum()
}

fn collect_bins(dir: &Path, out: &mut Vec<(PathBuf, u64, SystemTime)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_bins(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("bin")
            && let Ok(meta) = entry.metadata()
        {
            out.push((p, meta.len(), meta.modified().unwrap_or(UNIX_EPOCH)));
        }
    }
}

fn parse_hex32(hex: &str) -> Option<[u8; 32]> {
    let t = hex.trim();
    if t.len() != 64 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&t[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn allowed_hdr(low: &str) -> bool {
    matches!(
        low,
        "referer" | "user-agent" | "cookie" | "accept" | "accept-language" | "origin" | "sec-fetch-dest" | "sec-fetch-mode" | "sec-fetch-site"
    )
}

pub fn is_safe_upstream_url(raw_url: &str) -> bool {
    let t = raw_url.trim();
    if t.is_empty() || t.len() > 4096 {
        return false;
    }
    let Some(rest) = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")) else {
        return false;
    };
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("").split('@').next_back().unwrap_or("");
    let host = if let Some(s) = host_port.strip_prefix('[') {
        s.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    let h = host.trim().to_ascii_lowercase();
    if h.is_empty() || h == "localhost" || h.ends_with(".local") || h.ends_with(".internal") || h.ends_with(".localhost") {
        return false;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return !holo_sync_client::is_private_lan_ip(ip);
    }
    true
}

fn looks_like_image(b: &[u8]) -> bool {
    if b.len() < 12 {
        return false;
    }
    (b[0] == 0xff && b[1] == 0xd8 && b[2] == 0xff)
        || (b[0] == 0x89 && b[1] == 0x50 && b[2] == 0x4e && b[3] == 0x47)
        || (b[0] == 0x47 && b[1] == 0x49 && b[2] == 0x46 && b[3] == 0x38)
        || (b[0] == 0x52 && b[1] == 0x49 && b[2] == 0x46 && b[3] == 0x46 && b[8] == 0x57 && b[9] == 0x45 && b[10] == 0x42 && b[11] == 0x50)
        || (b[0] == 0x42 && b[1] == 0x4d)
        || (b[4] == 0x66 && b[5] == 0x74 && b[6] == 0x79 && b[7] == 0x70)
}

fn looks_like_hls_media(b: &[u8]) -> bool {
    if b.len() < 8 {
        return false;
    }
    // MPEG-TS sync byte (0x47), ID3 tag (AAC/TS), ISO BMFF fMP4 box, HLS playlist, or WebVTT.
    if b[0] == 0x47 || b.starts_with(b"ID3") || b.starts_with(b"#EXTM3U") || b.starts_with(b"WEBVTT") {
        return true;
    }
    matches!(&b[4..8], b"ftyp" | b"styp" | b"moof" | b"sidx" | b"mdat" | b"free")
}

fn read_bounded(body: &mut ureq::Body, max_bytes: usize) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    body.as_reader().take((max_bytes + 1) as u64).read_to_end(&mut buf).ok()?;
    if buf.is_empty() || buf.len() > max_bytes {
        return None;
    }
    Some(buf)
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        k_block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let ih = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(ih);
    outer.finalize().into()
}

fn hex_lower(bytes: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(H[(b >> 4) as usize] as char);
        out.push(H[(b & 0xf) as usize] as char);
    }
    out
}

fn aws_uri_encode(s: &str) -> String {
    const H: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => {
                out.push('%');
                out.push(H[(b >> 4) as usize] as char);
                out.push(H[(b & 0xf) as usize] as char);
            }
        }
    }
    out
}

fn format_amz_timestamps(unix_secs: u64) -> (String, String) {
    let days = (unix_secs / 86_400) as i64;
    let sod = unix_secs % 86_400;
    let (h, m, s) = (sod / 3600, (sod % 3600) / 60, sod % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = y + if mo <= 2 { 1 } else { 0 };
    let ds = format!("{yr:04}{mo:02}{d:02}");
    (format!("{ds}T{h:02}{m:02}{s:02}Z"), ds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use holo_sync_client::{derive_vault_keys, open_cache_blob};

    #[test]
    fn separate_media_and_hls_lru_pools_and_hcc2_compat() {
        let base = std::env::temp_dir().join(format!("holo-srv-e2ee-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let media = Arc::new(PoolDir::open(base.join("media"), 400).unwrap());
        let hls = Arc::new(PoolDir::open(base.join("hls"), 400).unwrap());
        let vk = derive_vault_keys("holo-server-e2ee-compat-passphrase").unwrap();
        let ck = vk.cloud_cache_keys();
        let obj_key = ck.object_key("page", 1, "https://cdn.example/1.jpg");
        let plain = b"\xff\xd8\xff\xe0HELLO_MANGA_PAGE";
        let blob = seal_hcc2(&ck.enc_key, &obj_key, plain).unwrap();
        media.put(&ck.vault_id, &obj_key, &blob).unwrap();

        // Decrypt with holo-sync-client's open_cache_blob!
        let got = media.get(&ck.vault_id, &obj_key).unwrap();
        assert_eq!(open_cache_blob(&ck, &obj_key, &got).unwrap(), plain);

        // Filling HLS pool must NOT evict media pool!
        for i in 0..4 {
            let hk = format!("{i:064x}");
            hls.put(&ck.vault_id, &hk, &vec![0x47u8; 188]).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(media.get(&ck.vault_id, &obj_key).is_some(), "HLS pressure must never evict manga media pool");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn hls_media_magic_check_accepts_ts_and_fmp4_rejects_html() {
        assert!(looks_like_hls_media(&[0x47, 0x40, 0x00, 0x10, 0, 0, 0, 0]));
        assert!(looks_like_hls_media(b"\x00\x00\x00\x18ftypisom"));
        assert!(looks_like_hls_media(b"\x00\x00\x00\x18moof\x00\x00\x00\x10"));
        assert!(!looks_like_hls_media(b"<html>blocked</html>"));
    }
}
