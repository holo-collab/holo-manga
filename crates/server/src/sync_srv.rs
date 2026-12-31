//! Embedded zero-knowledge E2EE `holo-sync` v1 server.
//!
//! 100% wire-compatible with `holo-sync` (Cloudflare Worker & standalone Rust server) and every
//! Holo Manga client (`holo-sync-client`):
//! - `GET  /v1/health`
//! - `GET  /v1/sync?since=<seq>&device=<id>`
//! - `POST /v1/sync`
//!
//! Also implements [`holo_sync_client::Transport`] directly in-process so `holo-server`'s own
//! sync worker can sync against the embedded vault with zero HTTP overhead.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use holo_sync_client::{
    HealthResponseWire, PushSyncRequest, RemoteDeltaWire, RemoteSnapshotWire, SyncResponseWire,
    Transport, VaultKeys, read_secret,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::config::embedded_sync_access_key_path;
use crate::e2ee_cache::{E2eeBackend, E2eeCacheService, FetchOutcome};

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS vaults (
    vault_id TEXT PRIMARY KEY,
    auth_hash TEXT NOT NULL,
    head_seq INTEGER NOT NULL DEFAULT 0,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS snapshots (
    vault_id TEXT PRIMARY KEY REFERENCES vaults(vault_id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    created_ms INTEGER NOT NULL,
    cipher_b64 TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS deltas (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    vault_id TEXT NOT NULL REFERENCES vaults(vault_id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    device_id TEXT NOT NULL,
    client_id TEXT NOT NULL,
    created_ms INTEGER NOT NULL,
    cipher_b64 TEXT NOT NULL,
    UNIQUE(vault_id, seq),
    UNIQUE(vault_id, device_id, client_id)
);

CREATE INDEX IF NOT EXISTS idx_deltas_vault_seq ON deltas(vault_id, seq);
"#;

const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
const MAX_SNAPSHOT_CHARS: usize = 4_000_000;
const MAX_DELTA_CHARS: usize = 512_000;
const MAX_DELTAS_PER_BATCH: usize = 200;
const AUTH_FAIL_WINDOW_MS: i64 = 60_000;
const AUTH_FAIL_LIMIT: u32 = 10;

#[derive(Clone, Debug, Default, Serialize)]
pub struct EmbeddedSyncStats {
    pub enabled: bool,
    pub access_key_set: bool,
    pub vaults: usize,
    pub snapshots: usize,
    pub deltas: usize,
    pub db_bytes: u64,
}

#[derive(Clone)]
pub struct EmbeddedSyncPolicy {
    pub enabled: bool,
    pub allow_new_vaults: bool,
    pub max_vaults: usize,
}

impl Default for EmbeddedSyncPolicy {
    fn default() -> Self {
        Self { enabled: true, allow_new_vaults: true, max_vaults: 0 }
    }
}

#[derive(Clone)]
pub struct EmbeddedSyncServer {
    data_dir: PathBuf,
    db_path: PathBuf,
    db: Arc<Mutex<Connection>>,
    policy: Arc<Mutex<EmbeddedSyncPolicy>>,
    auth_failures: Arc<Mutex<HashMap<String, (u32, i64)>>>,
    vault_notify: Arc<(Mutex<HashMap<String, i64>>, Condvar)>,
    shutdown: Arc<AtomicBool>,
    pub cache: Arc<E2eeCacheService>,
}

pub struct SyncHttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    pub headers: Vec<(String, String)>,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    error: &'a str,
}

#[derive(Serialize, Deserialize, Debug)]
struct SnapshotWire {
    seq: i64,
    created_ms: i64,
    cipher_b64: String,
}

#[derive(Serialize, Deserialize, Debug)]
struct DeltaOutWire {
    seq: i64,
    device_id: String,
    created_ms: i64,
    cipher_b64: String,
}

#[derive(Serialize, Deserialize, Debug)]
struct SyncGetWire {
    head_seq: i64,
    snapshot: Option<SnapshotWire>,
    deltas: Vec<DeltaOutWire>,
}

#[derive(Deserialize)]
struct DeltaInWire {
    client_id: String,
    #[serde(default)]
    created_ms: i64,
    cipher_b64: String,
}

#[derive(Deserialize)]
struct SnapshotInWire {
    #[serde(default)]
    created_ms: i64,
    cipher_b64: String,
}

#[derive(Deserialize)]
struct SyncPostInWire {
    device_id: String,
    #[serde(default)]
    since: i64,
    #[serde(default)]
    deltas: Vec<DeltaInWire>,
    snapshot: Option<SnapshotInWire>,
}

#[derive(Serialize, Deserialize, Debug)]
struct SyncPostOutWire {
    head_seq: i64,
    acked: usize,
    snapshot: Option<SnapshotWire>,
    deltas: Vec<DeltaOutWire>,
}

impl EmbeddedSyncServer {
    pub fn open(data_dir: &Path, policy: EmbeddedSyncPolicy) -> Result<Self, String> {
        std::fs::create_dir_all(data_dir).map_err(|e| format!("create data dir: {e}"))?;
        let db_path = data_dir.join("sync_vaults.db");
        let conn = Connection::open(&db_path).map_err(|e| format!("open sync_vaults.db: {e}"))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| format!("pragma sync_vaults.db: {e}"))?;
        conn.execute_batch(SCHEMA_SQL)
            .map_err(|e| format!("schema sync_vaults.db: {e}"))?;
        Ok(Self {
            data_dir: data_dir.to_path_buf(),
            db_path,
            db: Arc::new(Mutex::new(conn)),
            policy: Arc::new(Mutex::new(policy)),
            auth_failures: Arc::new(Mutex::new(HashMap::new())),
            vault_notify: Arc::new((Mutex::new(HashMap::new()), Condvar::new())),
            shutdown: Arc::new(AtomicBool::new(false)),
            cache: Arc::new(E2eeCacheService::new(E2eeBackend::None)),
        })
    }

    pub fn notify_shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
        let _g = self.vault_notify.0.lock().unwrap_or_else(|e| e.into_inner());
        self.vault_notify.1.notify_all();
    }

    pub fn set_policy(&self, policy: EmbeddedSyncPolicy) {
        *self.policy.lock().unwrap_or_else(|e| e.into_inner()) = policy;
    }

    pub fn is_enabled(&self) -> bool {
        self.policy.lock().unwrap_or_else(|e| e.into_inner()).enabled
    }

    pub fn max_body_bytes() -> usize {
        MAX_BODY_BYTES
    }

    pub fn stats(&self) -> EmbeddedSyncStats {
        let enabled = self.is_enabled();
        let access_key_set = read_secret(&embedded_sync_access_key_path(&self.data_dir)).is_some();
        let conn = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let vaults: i64 = conn.query_row("SELECT COUNT(*) FROM vaults", [], |r| r.get(0)).unwrap_or(0);
        let snapshots: i64 = conn.query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get(0)).unwrap_or(0);
        let deltas: i64 = conn.query_row("SELECT COUNT(*) FROM deltas", [], |r| r.get(0)).unwrap_or(0);
        drop(conn);
        let db_bytes = std::fs::metadata(&self.db_path).map(|m| m.len()).unwrap_or(0);
        EmbeddedSyncStats {
            enabled,
            access_key_set,
            vaults: vaults.max(0) as usize,
            snapshots: snapshots.max(0) as usize,
            deltas: deltas.max(0) as usize,
            db_bytes,
        }
    }

    /// Authorizes a request against `X-Holo-Access` + vault Bearer hash (reused by `/v1/episodes/stream`).
    pub fn verify_vault_headers(
        &self,
        headers: &[(String, String)],
        remote_ip: Option<&str>,
    ) -> Result<String, SyncHttpResponse> {
        let now = now_ms();
        let ip = client_ip(headers, remote_ip);
        let (vault_id, auth_hash) = self.authorize(headers, &ip, now)?;
        let conn = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let stored: Option<String> = conn
            .query_row("SELECT auth_hash FROM vaults WHERE vault_id = ?1", params![vault_id], |r| r.get(0))
            .optional()
            .ok()
            .flatten();
        if !stored.is_some_and(|h| ct_eq_str(&h, &auth_hash)) {
            self.record_auth_failure(&ip, now);
            return Err(err_json(401, "Wrong sync passphrase for this vault"));
        }
        self.clear_auth_failures(&ip);
        Ok(vault_id)
    }

    /// Handles a raw `holo-sync` v1 HTTP request (`/v1/health`, `/v1/verify`, `/v1/sync`, `/v1/cache/*`).
    pub fn handle_http(
        &self,
        method: &str,
        raw_url: &str,
        headers: &[(String, String)],
        body: &[u8],
        remote_ip: Option<&str>,
    ) -> SyncHttpResponse {
        let policy = self.policy.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if !policy.enabled {
            return err_json(503, "Embedded holo-sync server is disabled");
        }

        let path = raw_url.split('?').next().unwrap_or("/").trim_end_matches('/');
        let path = if path.is_empty() { "/" } else { path };

        if method == "GET" && path == "/v1/health" {
            let caps = self.cache.caps();
            let ak_req = read_secret(&embedded_sync_access_key_path(&self.data_dir)).is_some();
            return ok_json(&serde_json::json!({
                "ok": true,
                "server": "holo-sync",
                "backend": "holo-server-sqlite",
                "version": 1,
                "access_key_required": ak_req,
                "cloud_cache": caps.enabled,
                "cache": caps,
                "episodes_remote": true,
                "long_poll": true,
            }));
        }
        if method == "GET" && path == "/v1/verify" {
            return self.handle_verify(&policy, headers, remote_ip);
        }
        if path.starts_with("/v1/cache/") {
            return self.handle_cache(method, path, headers, body, remote_ip);
        }
        if path != "/v1/sync" {
            return err_json(404, "Not found");
        }

        let now = now_ms();
        let ip = client_ip(headers, remote_ip);
        let (vault_id, auth_hash) = match self.authorize(headers, &ip, now) {
            Ok(v) => v,
            Err(resp) => return resp,
        };

        if method == "GET" {
            let since = query_param(raw_url, "since")
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0)
                .max(0);
            let device = query_param(raw_url, "device").filter(|s| !s.is_empty());
            let wait_secs = query_param(raw_url, "wait")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0)
                .min(25);
            return self.handle_get(&vault_id, &auth_hash, &ip, now, since, device.as_deref(), wait_secs);
        }
        if method != "POST" {
            return err_json(405, "Method not allowed");
        }
        if body.len() > MAX_BODY_BYTES {
            return err_json(413, "Request body exceeds limit");
        }
        let parsed: SyncPostInWire = match serde_json::from_slice(body) {
            Ok(b) => b,
            Err(_) => return err_json(400, "Invalid JSON body"),
        };
        self.handle_post(&policy, &vault_id, &auth_hash, &ip, now, parsed)
    }

    fn handle_verify(
        &self,
        policy: &EmbeddedSyncPolicy,
        headers: &[(String, String)],
        remote_ip: Option<&str>,
    ) -> SyncHttpResponse {
        let now = now_ms();
        let ip = client_ip(headers, remote_ip);
        if self.is_rate_limited(&ip, now) {
            return err_json(429, "Too many failed auth attempts; try again later");
        }
        let ak_req = read_secret(&embedded_sync_access_key_path(&self.data_dir));
        let access_key_required = ak_req.is_some();
        if let Some(required) = ak_req {
            let provided = hdr(headers, "x-holo-access").unwrap_or_default();
            if !ct_eq_str(provided, &required) {
                self.record_auth_failure(&ip, now);
                return json_status(
                    403,
                    &serde_json::json!({
                        "ok": false,
                        "server": "holo-sync",
                        "backend": "holo-server-sqlite",
                        "version": 1,
                        "access_key_required": true,
                        "access_key_ok": false,
                        "vault_status": "access_key_invalid",
                        "error": "Invalid server access key",
                    }),
                );
            }
        }
        let caps = self.cache.caps();
        let cache_status = if caps.enabled { "ready" } else { "disabled" };
        let vault_id = hdr(headers, "x-holo-vault").unwrap_or_default().trim().to_ascii_lowercase();
        let auth = hdr(headers, "authorization").unwrap_or_default();
        let token = auth.strip_prefix("Bearer ").map(str::trim).unwrap_or("");
        if vault_id.is_empty() || token.is_empty() {
            return ok_json(&serde_json::json!({
                "ok": true,
                "server": "holo-sync",
                "backend": "holo-server-sqlite",
                "version": 1,
                "access_key_required": access_key_required,
                "access_key_ok": true,
                "vault_status": "missing_passphrase",
                "head_seq": 0,
                "cache": caps,
                "cache_status": cache_status,
                "cache_error": "",
                "episodes_remote": true,
            }));
        }
        if !valid_vault_id(&vault_id) || token.len() < 16 {
            self.record_auth_failure(&ip, now);
            return err_json(400, "Invalid vault credentials");
        }
        let auth_hash = sha256_hex(token);
        let conn = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let existing: Option<(String, i64)> = conn
            .query_row("SELECT auth_hash, head_seq FROM vaults WHERE vault_id = ?1", params![vault_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()
            .unwrap_or(None);
        let (ok, status_code, vault_status, head_seq) = match existing {
            Some((stored_hash, seq)) => {
                if ct_eq_str(&stored_hash, &auth_hash) {
                    self.clear_auth_failures(&ip);
                    (true, 200, "ready", seq)
                } else {
                    self.record_auth_failure(&ip, now);
                    (false, 401, "wrong_passphrase", 0)
                }
            }
            None => {
                let under_max = if policy.max_vaults > 0 {
                    let n: i64 = conn.query_row("SELECT COUNT(*) FROM vaults", [], |r| r.get(0)).unwrap_or(0);
                    (n as usize) < policy.max_vaults
                } else {
                    true
                };
                if policy.allow_new_vaults && under_max {
                    (true, 200, "new_vault", 0)
                } else {
                    (false, 200, "new_vault_disabled", 0)
                }
            }
        };
        json_status(
            status_code,
            &serde_json::json!({
                "ok": ok,
                "server": "holo-sync",
                "backend": "holo-server-sqlite",
                "version": 1,
                "access_key_required": access_key_required,
                "access_key_ok": true,
                "vault_status": vault_status,
                "head_seq": head_seq,
                "cache": caps,
                "cache_status": cache_status,
                "cache_error": "",
                "episodes_remote": true,
                "long_poll": true,
            }),
        )
    }

    fn handle_cache(
        &self,
        method: &str,
        path: &str,
        headers: &[(String, String)],
        body: &[u8],
        remote_ip: Option<&str>,
    ) -> SyncHttpResponse {
        let vault_id = match self.verify_vault_headers(headers, remote_ip) {
            Ok(v) => v,
            Err(resp) => return resp,
        };
        let rest = path.trim_start_matches("/v1/cache/");
        let now_secs = (now_ms() / 1000).max(0) as u64;
        if let Some(key) = rest.strip_suffix("/fetch") {
            if method != "POST" {
                return err_json(405, "Method not allowed");
            }
            if !valid_cache_key(key) {
                return err_json(400, "Invalid cache key");
            }
            #[derive(Deserialize)]
            struct FetchBody {
                url: String,
                #[serde(default)]
                headers: Vec<(String, String)>,
                #[serde(default)]
                kind: Option<String>,
            }
            let Ok(req) = serde_json::from_slice::<FetchBody>(body) else {
                return err_json(400, "Invalid JSON body");
            };
            let enc_key_hex = hdr(headers, "x-holo-cache-key").unwrap_or_default();
            let is_hls = req.kind.as_deref() == Some("hls");
            return match self.cache.tee_fetch(&vault_id, key, enc_key_hex, &req.url, &req.headers, is_hls, now_secs) {
                FetchOutcome::Hit(b) => bin_resp(200, b, "HIT"),
                FetchOutcome::Miss(b) => bin_resp(200, b, "MISS"),
                FetchOutcome::Redirect(loc) => SyncHttpResponse {
                    status: 307,
                    body: Vec::new(),
                    headers: vec![("Location".into(), loc)],
                },
                FetchOutcome::NotFound => err_json(404, "Not found"),
                FetchOutcome::Disabled => err_json(501, "Media cache not enabled on this server"),
                FetchOutcome::TooLarge => err_json(413, "Upstream media exceeds size limit"),
                FetchOutcome::BadRequest(m) => err_json(400, &m),
                FetchOutcome::UpstreamFail(m) => SyncHttpResponse {
                    status: 502,
                    body: serde_json::to_vec(&ErrorBody { error: &m }).unwrap_or_default(),
                    headers: vec![("X-Holo-Cache".into(), "UPSTREAM-FAIL".into())],
                },
                FetchOutcome::Error(m) => err_json(500, &m),
            };
        }
        if method == "GET" {
            if !valid_cache_key(rest) {
                return err_json(400, "Invalid cache key");
            }
            return match self.cache.get_object(&vault_id, rest, now_secs) {
                FetchOutcome::Hit(b) => bin_resp(200, b, "HIT"),
                FetchOutcome::Redirect(loc) => SyncHttpResponse {
                    status: 307,
                    body: Vec::new(),
                    headers: vec![("Location".into(), loc)],
                },
                FetchOutcome::NotFound => err_json(404, "Not found"),
                FetchOutcome::Disabled => err_json(501, "Media cache not enabled on this server"),
                _ => err_json(500, "Cache read error"),
            };
        }
        err_json(405, "Method not allowed")
    }

    fn handle_get(
        &self,
        vault_id: &str,
        auth_hash: &str,
        ip: &str,
        now: i64,
        since: i64,
        device: Option<&str>,
        wait_secs: u64,
    ) -> SyncHttpResponse {
        let (head_seq, snapshot, deltas) = {
            let conn = self.db.lock().unwrap_or_else(|e| e.into_inner());
            let vault: Option<(String, i64)> = conn
                .query_row(
                    "SELECT auth_hash, head_seq FROM vaults WHERE vault_id = ?1",
                    params![vault_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .unwrap_or(None);
            let Some((stored_hash, head_seq)) = vault else {
                drop(conn);
                if wait_secs > 0 && !self.shutdown.load(Ordering::Acquire) {
                    let deadline = Instant::now() + Duration::from_secs(wait_secs);
                    let mut map = self.vault_notify.0.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if map.get(vault_id).copied().unwrap_or(0) > since || self.shutdown.load(Ordering::Acquire) {
                            break;
                        }
                        let rem = deadline.saturating_duration_since(Instant::now());
                        if rem.is_zero() {
                            return ok_sync_json(&SyncGetWire { head_seq: 0, snapshot: None, deltas: Vec::new() });
                        }
                        let (m, _) = self.vault_notify.1.wait_timeout(map, rem).unwrap_or_else(|e| e.into_inner());
                        map = m;
                    }
                    drop(map);
                    let conn2 = self.db.lock().unwrap_or_else(|e| e.into_inner());
                    let v2: Option<(String, i64)> = conn2
                        .query_row(
                            "SELECT auth_hash, head_seq FROM vaults WHERE vault_id = ?1",
                            params![vault_id],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()
                        .unwrap_or(None);
                    let Some((sh2, seq2)) = v2 else {
                        return ok_sync_json(&SyncGetWire { head_seq: 0, snapshot: None, deltas: Vec::new() });
                    };
                    if !ct_eq_str(&sh2, auth_hash) {
                        self.record_auth_failure(ip, now);
                        return err_json(401, "Wrong sync passphrase for this vault");
                    }
                    return match load_snapshot_and_deltas(&conn2, vault_id, since, device) {
                        Ok((snapshot, deltas)) => ok_sync_json(&SyncGetWire { head_seq: seq2, snapshot, deltas }),
                        Err(_) => err_json(500, "Database read error"),
                    };
                }
                return ok_sync_json(&SyncGetWire { head_seq: 0, snapshot: None, deltas: Vec::new() });
            };
            if !ct_eq_str(&stored_hash, auth_hash) {
                self.record_auth_failure(ip, now);
                return err_json(401, "Wrong sync passphrase for this vault");
            }
            self.clear_auth_failures(ip);
            match load_snapshot_and_deltas(&conn, vault_id, since, device) {
                Ok((snapshot, deltas)) => (head_seq, snapshot, deltas),
                Err(_) => return err_json(500, "Database read error"),
            }
        };
        if wait_secs > 0 && snapshot.is_none() && deltas.is_empty() && head_seq <= since && !self.shutdown.load(Ordering::Acquire) {
            let deadline = Instant::now() + Duration::from_secs(wait_secs);
            let mut woke = false;
            {
                let mut map = self.vault_notify.0.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if map.get(vault_id).copied().unwrap_or(0) > since {
                        woke = true;
                        break;
                    }
                    if self.shutdown.load(Ordering::Acquire) {
                        break;
                    }
                    let rem = deadline.saturating_duration_since(Instant::now());
                    if rem.is_zero() {
                        break;
                    }
                    let (m, _) = self.vault_notify.1.wait_timeout(map, rem).unwrap_or_else(|e| e.into_inner());
                    map = m;
                }
            }
            if woke {
                let conn2 = self.db.lock().unwrap_or_else(|e| e.into_inner());
                let seq2: i64 = conn2
                    .query_row("SELECT head_seq FROM vaults WHERE vault_id = ?1", params![vault_id], |r| r.get(0))
                    .unwrap_or(head_seq);
                return match load_snapshot_and_deltas(&conn2, vault_id, since, device) {
                    Ok((snap2, deltas2)) => ok_sync_json(&SyncGetWire { head_seq: seq2, snapshot: snap2, deltas: deltas2 }),
                    Err(_) => err_json(500, "Database read error"),
                };
            }
            return ok_sync_json(&SyncGetWire { head_seq, snapshot: None, deltas: Vec::new() });
        }
        ok_sync_json(&SyncGetWire { head_seq, snapshot, deltas })
    }

    fn handle_post(
        &self,
        policy: &EmbeddedSyncPolicy,
        vault_id: &str,
        auth_hash: &str,
        ip: &str,
        now: i64,
        body: SyncPostInWire,
    ) -> SyncHttpResponse {
        let device_id = body.device_id.trim().to_string();
        if device_id.is_empty() || device_id.len() > 64 {
            return err_json(400, "Invalid device_id");
        }
        if body.deltas.len() > MAX_DELTAS_PER_BATCH {
            return err_json(413, "Too many deltas in one request");
        }
        for d in &body.deltas {
            if d.client_id.is_empty() || d.client_id.len() > 80 || d.cipher_b64.len() > MAX_DELTA_CHARS {
                return err_json(400, "Invalid delta payload");
            }
        }
        if let Some(s) = body.snapshot.as_ref()
            && s.cipher_b64.len() > MAX_SNAPSHOT_CHARS
        {
            return err_json(413, "Snapshot exceeds limit");
        }

        let since = body.since.max(0);
        let mut conn = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let tx = match conn.transaction() {
            Ok(t) => t,
            Err(_) => return err_json(500, "Database transaction error"),
        };

        let existing: Option<(String, i64)> = tx
            .query_row(
                "SELECT auth_hash, head_seq FROM vaults WHERE vault_id = ?1",
                params![vault_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .unwrap_or(None);

        let (stored_hash, mut head_seq) = match existing {
            Some(v) => v,
            None => {
                if !policy.allow_new_vaults {
                    return err_json(403, "New vault creation is disabled on this server");
                }
                if policy.max_vaults > 0 {
                    let n: i64 = tx.query_row("SELECT COUNT(*) FROM vaults", [], |r| r.get(0)).unwrap_or(0);
                    if n as usize >= policy.max_vaults {
                        return err_json(403, "Maximum vault limit reached on this server");
                    }
                }
                let _ = tx.execute(
                    "INSERT OR IGNORE INTO vaults (vault_id, auth_hash, head_seq, created_ms, updated_ms) VALUES (?1, ?2, 0, ?3, ?3)",
                    params![vault_id, auth_hash, now],
                );
                match tx.query_row(
                    "SELECT auth_hash, head_seq FROM vaults WHERE vault_id = ?1",
                    params![vault_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                ) {
                    Ok(v) => v,
                    Err(_) => return err_json(500, "Vault lookup error"),
                }
            }
        };

        if !ct_eq_str(&stored_hash, auth_hash) {
            self.record_auth_failure(ip, now);
            return err_json(401, "Wrong sync passphrase for this vault");
        }
        self.clear_auth_failures(ip);

        let prev_head_seq = head_seq;
        // Detect whether another device has already written a snapshot or delta past `since`.
        // If so, we still accept `body.deltas`, but refuse to let a stale client's snapshot
        // overwrite the vault snapshot and wipe unseen migration/removal deltas.
        let has_unseen_remote = if body.snapshot.is_some() && prev_head_seq > 0 {
            if since == 0 {
                true
            } else {
                let newer_snap: i64 = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM snapshots WHERE vault_id = ?1 AND seq > ?2)",
                        params![vault_id, since],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                let newer_delta: i64 = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM deltas WHERE vault_id = ?1 AND seq > ?2 AND device_id != ?3)",
                        params![vault_id, since, device_id],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                newer_snap != 0 || newer_delta != 0
            }
        } else {
            false
        };

        let mut acked = 0usize;
        let mut wrote = false;
        for d in &body.deltas {
            let seen: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM deltas WHERE vault_id = ?1 AND device_id = ?2 AND client_id = ?3",
                    params![vault_id, device_id, d.client_id],
                    |r| r.get(0),
                )
                .optional()
                .unwrap_or(None);
            if seen.is_some() {
                acked += 1;
                continue;
            }
            head_seq += 1;
            acked += 1;
            wrote = true;
            let created = if d.created_ms > 0 { d.created_ms } else { now };
            if tx
                .execute(
                    "INSERT INTO deltas (vault_id, seq, device_id, client_id, created_ms, cipher_b64) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![vault_id, head_seq, device_id, d.client_id, created, d.cipher_b64],
                )
                .is_err()
            {
                return err_json(500, "Database write error");
            }
        }

        if let Some(snap) = body.snapshot
            && !has_unseen_remote
        {
            head_seq += 1;
            wrote = true;
            let created = if snap.created_ms > 0 { snap.created_ms } else { now };
            if tx
                .execute(
                    "INSERT OR REPLACE INTO snapshots (vault_id, seq, created_ms, cipher_b64) VALUES (?1, ?2, ?3, ?4)",
                    params![vault_id, head_seq, created, snap.cipher_b64],
                )
                .is_err()
                || tx
                    .execute(
                        "DELETE FROM deltas WHERE vault_id = ?1 AND seq < ?2",
                        params![vault_id, head_seq],
                    )
                    .is_err()
            {
                return err_json(500, "Snapshot write error");
            }
        }

        if wrote {
            let _ = tx.execute(
                "UPDATE vaults SET head_seq = ?1, updated_ms = ?2 WHERE vault_id = ?3",
                params![head_seq, now, vault_id],
            );
        }

        if tx.commit().is_err() {
            return err_json(500, "Commit failed");
        }

        let resp = match load_snapshot_and_deltas(&conn, vault_id, since, Some(&device_id)) {
            Ok((snapshot, deltas)) => ok_sync_json(&SyncPostOutWire { head_seq, acked, snapshot, deltas }),
            Err(_) => err_json(500, "Database read error"),
        };
        drop(conn);
        if wrote {
            let mut map = self.vault_notify.0.lock().unwrap_or_else(|e| e.into_inner());
            let entry = map.entry(vault_id.to_string()).or_insert(0);
            *entry = (*entry).max(head_seq);
            self.vault_notify.1.notify_all();
        }
        resp
    }

    fn authorize(
        &self,
        headers: &[(String, String)],
        ip: &str,
        now: i64,
    ) -> Result<(String, String), SyncHttpResponse> {
        if self.is_rate_limited(ip, now) {
            return Err(err_json(429, "Too many failed auth attempts; try again later"));
        }
        if let Some(required) = read_secret(&embedded_sync_access_key_path(&self.data_dir)) {
            let provided = hdr(headers, "x-holo-access").unwrap_or_default();
            if !ct_eq_str(provided, &required) {
                self.record_auth_failure(ip, now);
                return Err(err_json(403, "Invalid server access key"));
            }
        }
        let vault_id = hdr(headers, "x-holo-vault")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if !valid_vault_id(&vault_id) {
            return Err(err_json(400, "Missing or invalid X-Holo-Vault header"));
        }
        let auth = hdr(headers, "authorization").unwrap_or_default();
        let token = auth.strip_prefix("Bearer ").map(str::trim).unwrap_or("");
        if token.len() < 16 {
            self.record_auth_failure(ip, now);
            return Err(err_json(401, "Missing Bearer token"));
        }
        Ok((vault_id, sha256_hex(token)))
    }

    fn is_rate_limited(&self, ip: &str, now: i64) -> bool {
        let mut map = self.auth_failures.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&(count, start)) = map.get(ip) {
            if now - start > AUTH_FAIL_WINDOW_MS {
                map.remove(ip);
                return false;
            }
            return count >= AUTH_FAIL_LIMIT;
        }
        false
    }

    fn record_auth_failure(&self, ip: &str, now: i64) {
        let mut map = self.auth_failures.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 2048 {
            map.retain(|_, (_, start)| now - *start <= AUTH_FAIL_WINDOW_MS);
        }
        let entry = map.entry(ip.to_string()).or_insert((0, now));
        if now - entry.1 > AUTH_FAIL_WINDOW_MS {
            *entry = (1, now);
        } else {
            entry.0 = entry.0.saturating_add(1);
        }
    }

    fn clear_auth_failures(&self, ip: &str) {
        self.auth_failures.lock().unwrap_or_else(|e| e.into_inner()).remove(ip);
    }

    /// Returns an in-process [`Transport`] targeting this embedded sync server directly.
    pub fn local_transport(&self) -> LocalSyncTransport {
        LocalSyncTransport { server: self.clone() }
    }
}

/// In-process `holo_sync_client::Transport` implementation backed directly by [`EmbeddedSyncServer`].
#[derive(Clone)]
pub struct LocalSyncTransport {
    server: EmbeddedSyncServer,
}

impl Transport for LocalSyncTransport {
    fn health(&self, _base_url: &str) -> Result<HealthResponseWire, String> {
        let resp = self.server.handle_http("GET", "/v1/health", &[], &[], Some("127.0.0.1"));
        if resp.status != 200 {
            return Err(format!("embedded sync health HTTP {}", resp.status));
        }
        serde_json::from_slice(&resp.body).map_err(|e| format!("parse health: {e}"))
    }

    fn pull(
        &self,
        _base_url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        since: i64,
        device_id: &str,
    ) -> Result<SyncResponseWire, String> {
        let mut headers = vec![
            ("X-Holo-Vault".to_string(), keys.vault_id.clone()),
            ("Authorization".to_string(), format!("Bearer {}", keys.auth_token)),
        ];
        if let Some(ak) = access_key.filter(|s| !s.trim().is_empty()) {
            headers.push(("X-Holo-Access".to_string(), ak.trim().to_string()));
        } else if let Some(ak) = read_secret(&embedded_sync_access_key_path(&self.server.data_dir)) {
            headers.push(("X-Holo-Access".to_string(), ak));
        }
        let url = format!("/v1/sync?since={since}&device={device_id}");
        let resp = self.server.handle_http("GET", &url, &headers, &[], Some("127.0.0.1"));
        parse_sync_wire(resp)
    }

    fn push(
        &self,
        _base_url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        req: &PushSyncRequest,
    ) -> Result<SyncResponseWire, String> {
        let mut headers = vec![
            ("X-Holo-Vault".to_string(), keys.vault_id.clone()),
            ("Authorization".to_string(), format!("Bearer {}", keys.auth_token)),
        ];
        if let Some(ak) = access_key.filter(|s| !s.trim().is_empty()) {
            headers.push(("X-Holo-Access".to_string(), ak.trim().to_string()));
        } else if let Some(ak) = read_secret(&embedded_sync_access_key_path(&self.server.data_dir)) {
            headers.push(("X-Holo-Access".to_string(), ak));
        }
        let body = serde_json::to_vec(req).map_err(|e| format!("encode push: {e}"))?;
        let resp = self.server.handle_http("POST", "/v1/sync", &headers, &body, Some("127.0.0.1"));
        parse_sync_wire(resp)
    }
}

fn parse_sync_wire(resp: SyncHttpResponse) -> Result<SyncResponseWire, String> {
    if resp.status != 200 {
        let msg = serde_json::from_slice::<serde_json::Value>(&resp.body)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(String::from))
            .unwrap_or_else(|| format!("HTTP {}", resp.status));
        return Err(msg);
    }
    let v: serde_json::Value = serde_json::from_slice(&resp.body).map_err(|e| e.to_string())?;
    let head_seq = v.get("head_seq").and_then(|x| x.as_i64()).unwrap_or(0);
    let acked = v.get("acked").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
    let snapshot = v.get("snapshot").and_then(|s| {
        if s.is_null() {
            return None;
        }
        Some(RemoteSnapshotWire {
            seq: s.get("seq")?.as_i64()?,
            created_ms: s.get("created_ms").and_then(|x| x.as_i64()).unwrap_or(0),
            cipher_b64: s.get("cipher_b64")?.as_str()?.to_string(),
        })
    });
    let deltas = v
        .get("deltas")
        .and_then(|arr| arr.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|d| {
                    Some(RemoteDeltaWire {
                        seq: d.get("seq")?.as_i64()?,
                        device_id: d.get("device_id")?.as_str()?.to_string(),
                        created_ms: d.get("created_ms").and_then(|x| x.as_i64()).unwrap_or(0),
                        cipher_b64: d.get("cipher_b64")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(SyncResponseWire { head_seq, acked, snapshot, deltas, long_poll: true })
}

fn load_snapshot_and_deltas(
    conn: &Connection,
    vault_id: &str,
    since: i64,
    device_filter: Option<&str>,
) -> rusqlite::Result<(Option<SnapshotWire>, Vec<DeltaOutWire>)> {
    let snap: Option<(i64, i64, String)> = conn
        .query_row(
            "SELECT seq, created_ms, cipher_b64 FROM snapshots WHERE vault_id = ?1",
            params![vault_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;

    let mut delta_after = since;
    let mut send_snap = None;
    if let Some((seq, created_ms, cipher_b64)) = snap
        && (since == 0 || seq > since)
    {
        delta_after = delta_after.max(seq);
        send_snap = Some(SnapshotWire { seq, created_ms, cipher_b64 });
    }

    let mut out = Vec::new();
    if let Some(dev) = device_filter {
        let mut stmt = conn.prepare(
            "SELECT seq, device_id, created_ms, cipher_b64 FROM deltas WHERE vault_id = ?1 AND seq > ?2 AND device_id != ?3 ORDER BY seq ASC LIMIT 1000",
        )?;
        let rows = stmt.query_map(params![vault_id, delta_after, dev], |r| {
            Ok(DeltaOutWire { seq: r.get(0)?, device_id: r.get(1)?, created_ms: r.get(2)?, cipher_b64: r.get(3)? })
        })?;
        for r in rows {
            out.push(r?);
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT seq, device_id, created_ms, cipher_b64 FROM deltas WHERE vault_id = ?1 AND seq > ?2 ORDER BY seq ASC LIMIT 1000",
        )?;
        let rows = stmt.query_map(params![vault_id, delta_after], |r| {
            Ok(DeltaOutWire { seq: r.get(0)?, device_id: r.get(1)?, created_ms: r.get(2)?, cipher_b64: r.get(3)? })
        })?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok((send_snap, out))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn sha256_hex(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn ct_eq_str(a: &str, b: &str) -> bool {
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

fn valid_vault_id(id: &str) -> bool {
    (16..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn hdr<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn client_ip(headers: &[(String, String)], remote_ip: Option<&str>) -> String {
    hdr(headers, "cf-connecting-ip")
        .map(str::to_string)
        .or_else(|| {
            hdr(headers, "x-forwarded-for")
                .and_then(|s| s.split(',').next().map(str::trim).map(str::to_string))
        })
        .or_else(|| remote_ip.map(str::to_string))
        .unwrap_or_else(|| "unknown".into())
}

fn query_param(url: &str, key: &str) -> Option<String> {
    let (_, query) = url.split_once('?')?;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
        {
            return Some(v.to_string());
        }
    }
    None
}

fn valid_cache_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn json_status<T: Serialize>(status: u16, val: &T) -> SyncHttpResponse {
    SyncHttpResponse {
        status,
        body: serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec()),
        headers: Vec::new(),
    }
}

fn bin_resp(status: u16, body: Vec<u8>, cache_hdr: &str) -> SyncHttpResponse {
    SyncHttpResponse {
        status,
        body,
        headers: vec![
            ("Content-Type".to_string(), "application/octet-stream".to_string()),
            ("X-Holo-Cache".to_string(), cache_hdr.to_string()),
            ("Cache-Control".to_string(), if cache_hdr == "HIT" { "private, max-age=3600" } else { "no-store" }.to_string()),
        ],
    }
}

fn ok_json<T: Serialize>(val: &T) -> SyncHttpResponse {
    json_status(200, val)
}

fn ok_sync_json<T: Serialize>(val: &T) -> SyncHttpResponse {
    let mut resp = json_status(200, val);
    resp.headers.push(("X-Holo-LongPoll".into(), "1".into()));
    resp
}

fn err_json(status: u16, msg: &str) -> SyncHttpResponse {
    json_status(status, &ErrorBody { error: msg })
}

#[cfg(test)]
mod tests {
    use super::*;
    use holo_sync_client::{
        Event, Job, WorkerStateRef, derive_vault_keys, handle_job, passphrase_path, save_secret,
    };
    use manga_core::db::MangaDb;
    use manga_core::model::MangaItem;

    #[test]
    fn embedded_sync_v1_roundtrips_with_holo_sync_client_and_enforces_access_key() {
        let base = std::env::temp_dir().join(format!("holo-srv-sync-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let srv_dir = base.join("srv");
        let dev_a_dir = base.join("dev_a");
        let dev_b_dir = base.join("dev_b");
        std::fs::create_dir_all(&dev_a_dir).unwrap();
        std::fs::create_dir_all(&dev_b_dir).unwrap();

        let pass = "holo-server-e2ee-test-passphrase";
        save_secret(&embedded_sync_access_key_path(&srv_dir), "srv-secret-42").unwrap();
        save_secret(&passphrase_path(&dev_a_dir), pass).unwrap();
        save_secret(&passphrase_path(&dev_b_dir), pass).unwrap();

        let srv = EmbeddedSyncServer::open(&srv_dir, EmbeddedSyncPolicy::default()).unwrap();
        let transport = srv.local_transport();
        let health = transport.health("http://local").unwrap();
        assert!(health.ok);
        assert_eq!(health.server, "holo-sync");

        // Wrong access key must be rejected with 403.
        let keys = derive_vault_keys(pass).unwrap();
        let wrong_hdrs = vec![
            ("X-Holo-Vault".into(), keys.vault_id.clone()),
            ("Authorization".into(), format!("Bearer {}", keys.auth_token)),
            ("X-Holo-Access".into(), "wrong-key".into()),
        ];
        let bad = srv.handle_http("GET", "/v1/sync?since=0", &wrong_hdrs, &[], Some("192.168.1.9"));
        assert_eq!(bad.status, 403);

        // Device A pushes a snapshot containing a library manga.
        let db_a = MangaDb::open(&dev_a_dir.join("manga.db")).unwrap();
        let m = MangaItem {
            source_id: 777,
            url: "/m/synced".into(),
            title: "Embedded Sync Manga".into(),
            thumbnail_url: "https://cdn.example/cover.jpg".into(),
            in_library: true,
            ..Default::default()
        };
        db_a.upsert_manga(&m).unwrap();
        let (mut cfg_a, since_a, outbox_a, snap_a) = db_a.prepare_sync_push(
            holo_sync_client::SyncConfig {
                url: "http://local".into(),
                lan_url: String::new(),
                device_id: db_a.sync_device_id(),
                include_private: false,
            },
            false,
            Vec::new,
            true,
        );
        cfg_a.url = "http://local".into();

        let mut ws_a = WorkerStateRef::default();
        let ev_a = std::cell::RefCell::new(None);
        handle_job(
            &dev_a_dir,
            &mut ws_a,
            Job::Sync { config: cfg_a, since: since_a, outbox: outbox_a, snapshot: snap_a, manual: true },
            &transport,
            &|e| *ev_a.borrow_mut() = Some(e),
        );
        match ev_a.into_inner().unwrap() {
            Event::Synced { ok, head_seq, uploaded_snapshot, .. } => {
                assert!(ok);
                assert!(uploaded_snapshot);
                assert!(head_seq >= 1);
            }
            other => panic!("unexpected event: {other:?}"),
        }
        assert_eq!(srv.stats().vaults, 1);
        assert_eq!(srv.stats().snapshots, 1);

        // Device B restores from the exact same embedded sync server!
        let db_b = MangaDb::open(&dev_b_dir.join("manga.db")).unwrap();
        let cfg_b = holo_sync_client::SyncConfig {
            url: "http://local".into(),
            lan_url: String::new(),
            device_id: db_b.sync_device_id(),
            include_private: false,
        };
        let mut ws_b = WorkerStateRef::default();
        let ev_b = std::cell::RefCell::new(None);
        handle_job(&dev_b_dir, &mut ws_b, Job::Restore { config: cfg_b }, &transport, &|e| *ev_b.borrow_mut() = Some(e));
        match ev_b.into_inner().unwrap() {
            Event::Synced { ok, snapshot, head_seq, .. } => {
                assert!(ok);
                let (_, snap) = snapshot.expect("snapshot restored");
                db_b.apply_sync_result(Some(&snap), &[], false, &[], head_seq, false).unwrap();
            }
            other => panic!("unexpected restore event: {other:?}"),
        }
        let lib_b = db_b.list_library(None, "", 0).unwrap();
        assert_eq!(lib_b.len(), 1);
        assert_eq!(lib_b[0].title, "Embedded Sync Manga");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn stale_client_snapshot_push_cannot_overwrite_newer_server_snapshot() {
        let base = std::env::temp_dir().join(format!("holo-srv-stale-snap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let srv_dir = base.join("srv");
        std::fs::create_dir_all(&srv_dir).unwrap();

        let pass = "holo-server-stale-snap-pass";
        let keys = derive_vault_keys(pass).unwrap();
        let srv = EmbeddedSyncServer::open(&srv_dir, EmbeddedSyncPolicy::default()).unwrap();
        let transport = srv.local_transport();

        // Device A uploads snapshot #1 (e.g. after bulk-migrating Weeb Central).
        let snap_a = holo_sync_client::PushSnapshotWire {
            created_ms: 1_000,
            cipher_b64: "SNAP_A_CLEAN".into(),
        };
        let req_a = PushSyncRequest {
            device_id: "dev_a".into(),
            since: 0,
            deltas: Vec::new(),
            snapshot: Some(snap_a),
        };
        let resp_a = transport.push("http://local", &keys, None, &req_a).unwrap();
        assert_eq!(resp_a.head_seq, 1);

        // Stale Device B (still at since=0, unaware of Device A's snapshot!) pushes a delta AND
        // a stale snapshot. Server MUST keep Device A's snapshot intact, store Device B's delta,
        // and return Device A's snapshot back to Device B!
        let req_b = PushSyncRequest {
            device_id: "dev_b".into(),
            since: 0,
            deltas: vec![holo_sync_client::PushDeltaWire {
                client_id: "b-1".into(),
                created_ms: 2_000,
                cipher_b64: "DELTA_B".into(),
            }],
            snapshot: Some(holo_sync_client::PushSnapshotWire {
                created_ms: 2_000,
                cipher_b64: "SNAP_B_STALE".into(),
            }),
        };
        let resp_b = transport.push("http://local", &keys, None, &req_b).unwrap();
        assert_eq!(resp_b.acked, 1);
        assert_eq!(resp_b.snapshot.as_ref().map(|s| s.cipher_b64.as_str()), Some("SNAP_A_CLEAN"));

        // Fresh Device C pulling from since=0 must STILL see SNAP_A_CLEAN + DELTA_B!
        let pull_c = transport.pull("http://local", &keys, None, 0, "dev_c").unwrap();
        assert_eq!(pull_c.snapshot.as_ref().map(|s| s.cipher_b64.as_str()), Some("SNAP_A_CLEAN"));
        assert_eq!(pull_c.deltas.len(), 1);
        assert_eq!(pull_c.deltas[0].cipher_b64, "DELTA_B");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn long_poll_wakes_immediately_on_push_and_shutdown() {
        let base = std::env::temp_dir().join(format!("holo-srv-lp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let keys = derive_vault_keys("holo-server-long-poll-passphrase").unwrap();
        let srv = Arc::new(EmbeddedSyncServer::open(&base, EmbeddedSyncPolicy::default()).unwrap());

        // Seed seq=1.
        let hdrs = vec![
            ("X-Holo-Vault".into(), keys.vault_id.clone()),
            ("Authorization".into(), format!("Bearer {}", keys.auth_token)),
        ];
        let body1 = serde_json::to_vec(&serde_json::json!({
            "device_id": "devA",
            "since": 0,
            "deltas": [{ "client_id": "c1", "created_ms": 1, "cipher_b64": "D1" }]
        }))
        .unwrap();
        let r1 = srv.handle_http("POST", "/v1/sync", &hdrs, &body1, Some("127.0.0.1"));
        assert_eq!(r1.status, 200);
        assert!(r1.headers.iter().any(|(k, v)| k == "X-Holo-LongPoll" && v == "1"));

        // Waiting GET from devB wakes in < 500 ms when devA pushes seq=2.
        let srv_w = Arc::clone(&srv);
        let hdrs_w = hdrs.clone();
        let t_start = Instant::now();
        let waiter = std::thread::spawn(move || {
            srv_w.handle_http("GET", "/v1/sync?since=1&device=devB&wait=5", &hdrs_w, &[], Some("127.0.0.1"))
        });
        std::thread::sleep(Duration::from_millis(100));
        let body2 = serde_json::to_vec(&serde_json::json!({
            "device_id": "devA",
            "since": 1,
            "deltas": [{ "client_id": "c2", "created_ms": 2, "cipher_b64": "D2" }]
        }))
        .unwrap();
        let r2 = srv.handle_http("POST", "/v1/sync", &hdrs, &body2, Some("127.0.0.1"));
        assert_eq!(r2.status, 200);
        let wake_resp = waiter.join().unwrap();
        let wake_ms = t_start.elapsed().as_millis();
        assert_eq!(wake_resp.status, 200);
        assert!(wake_ms < 500, "long-poll should wake immediately on push, took {wake_ms} ms");
        assert!(wake_resp.headers.iter().any(|(k, v)| k == "X-Holo-LongPoll" && v == "1"));
        let parsed: SyncResponseWire = serde_json::from_slice(&wake_resp.body).unwrap();
        assert_eq!(parsed.head_seq, 2);
        assert_eq!(parsed.deltas.len(), 1);
        assert_eq!(parsed.deltas[0].cipher_b64, "D2");

        // Shutdown immediately unblocks waiting GET in < 200 ms.
        let srv_s = Arc::clone(&srv);
        let hdrs_s = hdrs.clone();
        let t_sd = Instant::now();
        let waiter_s = std::thread::spawn(move || {
            srv_s.handle_http("GET", "/v1/sync?since=2&device=devB&wait=5", &hdrs_s, &[], Some("127.0.0.1"))
        });
        std::thread::sleep(Duration::from_millis(50));
        srv.notify_shutdown();
        let sd_resp = waiter_s.join().unwrap();
        let sd_ms = t_sd.elapsed().as_millis();
        assert_eq!(sd_resp.status, 200);
        assert!(sd_ms < 200, "shutdown should unblock long-poll immediately, took {sd_ms} ms");

        let _ = std::fs::remove_dir_all(&base);
    }
}
