//! Wire protocol models, sync operations, and snapshot payloads for `holo-sync`.

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Zeroized wrapper for secrets in commands (never formatted in Debug).
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct SyncSecret(pub String);

impl std::fmt::Debug for SyncSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SyncSecret([REDACTED])")
    }
}

/// Non-secret client configuration sent alongside sync jobs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConfig {
    pub url: String,
    #[serde(default)]
    pub lan_url: String,
    pub device_id: String,
    pub include_private: bool,
}

impl SyncConfig {
    pub fn normalized_url(&self) -> String {
        self.url.trim().trim_end_matches('/').to_string()
    }

    pub fn normalized_lan_url(&self) -> String {
        self.lan_url.trim().trim_end_matches('/').to_string()
    }
}

/// Capabilities advertised by a `holo-sync` / `holo-server` media cache backend.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheCapabilitiesWire {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_cache_backend")]
    pub backend: String,
    #[serde(default)]
    pub tee_fetch: bool,
    #[serde(default)]
    pub hls_enabled: bool,
    #[serde(default)]
    pub max_object_bytes: usize,
    #[serde(default)]
    pub cap_mb: u64,
    #[serde(default)]
    pub hls_cap_mb: u64,
}

fn default_cache_backend() -> String {
    "none".to_string()
}

impl Default for CacheCapabilitiesWire {
    fn default() -> Self {
        Self {
            enabled: false,
            backend: "none".to_string(),
            tee_fetch: false,
            hls_enabled: false,
            max_object_bytes: 0,
            cap_mb: 0,
            hls_cap_mb: 0,
        }
    }
}

/// Authenticated setup verification response (`GET /v1/verify`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyResponseWire {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub access_key_required: bool,
    #[serde(default)]
    pub access_key_ok: bool,
    #[serde(default)]
    pub vault_status: String,
    #[serde(default)]
    pub head_seq: i64,
    #[serde(default)]
    pub cache: CacheCapabilitiesWire,
    #[serde(default)]
    pub cache_status: String,
    #[serde(default)]
    pub cache_error: String,
    #[serde(default)]
    pub episodes_remote: bool,
    #[serde(default)]
    pub long_poll: bool,
}

/// Structured result emitted to the UI after running `Job::VerifySetup`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetupVerifyReport {
    pub ok: bool,
    pub manual: bool,
    pub via_lan: bool,
    pub active_url: String,
    pub backend: String,
    pub access_key_required: bool,
    pub access_key_ok: bool,
    pub vault_status: String,
    pub head_seq: i64,
    pub cache: CacheCapabilitiesWire,
    pub cache_status: String,
    pub cache_error: String,
    pub episodes_remote: bool,
    pub long_poll: bool,
    pub message: String,
}

/// Setup QR link payload (`holosync://setup?url=...&lan=...&key=...`).
/// Intentionally NEVER includes the user's private Sync Passphrase.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct SetupQrPayload {
    #[zeroize(skip)]
    pub url: String,
    #[zeroize(skip)]
    pub lan_url: String,
    pub access_key: Option<String>,
}

impl std::fmt::Debug for SetupQrPayload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetupQrPayload")
            .field("url", &self.url)
            .field("lan_url", &self.lan_url)
            .field("access_key", &self.access_key.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

impl SetupQrPayload {
    pub fn is_setup_uri(raw: &str) -> bool {
        raw.trim().starts_with("holosync://setup")
    }

    pub fn encode(&self) -> Result<String, String> {
        let url = validate_setup_http_url(&self.url)?;
        let mut parts = vec![format!("url={}", pct_encode_qr(&url))];
        let lan = self.lan_url.trim().trim_end_matches('/');
        if !lan.is_empty() {
            let valid_lan = validate_setup_http_url(lan)?;
            parts.push(format!("lan={}", pct_encode_qr(&valid_lan)));
        }
        if let Some(key) = self.access_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            if key.contains('\r') || key.contains('\n') {
                return Err("Access key contains invalid control characters".into());
            }
            parts.push(format!("key={}", pct_encode_qr(key)));
        }
        Ok(format!("holosync://setup?{}", parts.join("&")))
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let t = raw.trim();
        if t.contains('\r') || t.contains('\n') {
            return Err("Invalid setup QR link".into());
        }
        let rest = t
            .strip_prefix("holosync://setup")
            .ok_or_else(|| "Not a holosync://setup link".to_string())?;
        let query = rest
            .strip_prefix('?')
            .or_else(|| rest.strip_prefix("/?"))
            .ok_or_else(|| "Setup QR link is missing parameters".to_string())?;
        let mut url = String::new();
        let mut lan_url = String::new();
        let mut access_key = None;
        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k, v) = pair
                .split_once('=')
                .ok_or_else(|| "Malformed setup QR parameter".to_string())?;
            let decoded = pct_decode_qr(v)?;
            match k {
                "url" => url = decoded,
                "lan" => lan_url = decoded,
                "key" => {
                    if !decoded.is_empty() {
                        access_key = Some(decoded);
                    }
                }
                _ => {}
            }
        }
        let url = validate_setup_http_url(&url)?;
        let lan_url = if lan_url.trim().is_empty() {
            String::new()
        } else {
            validate_setup_http_url(&lan_url)?
        };
        Ok(Self { url, lan_url, access_key })
    }
}

fn validate_setup_http_url(raw: &str) -> Result<String, String> {
    let clean = raw.trim().trim_end_matches('/');
    if clean.is_empty() {
        return Err("Setup URL is empty".into());
    }
    if clean.contains('\r') || clean.contains('\n') || clean.contains(' ') {
        return Err("Setup URL contains invalid characters".into());
    }
    if !clean.starts_with("https://") && !clean.starts_with("http://") {
        return Err("Setup URL must start with https:// or http://".into());
    }
    Ok(clean.to_string())
}

fn pct_encode_qr(s: &str) -> String {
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

fn pct_decode_qr(s: &str) -> Result<String, String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                match (hi, lo) {
                    (Some(h), Some(l)) => {
                        out.push(((h << 4) | l) as u8);
                        i += 3;
                    }
                    _ => return Err("Invalid percent-encoding in setup QR".into()),
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "Invalid UTF-8 in setup QR".into())
}

/// Renders `text` as a compact UTF-8 half-block QR code for terminals.
pub fn render_qr_terminal(text: &str) -> Result<String, String> {
    let m = crate::lan::QrMatrix::encode(text)?;
    let quiet = 2usize;
    let total = m.size + quiet * 2;
    let is_dark = |x: usize, y: usize| -> bool {
        if x < quiet || y < quiet || x >= quiet + m.size || y >= quiet + m.size {
            false
        } else {
            m.dark[(y - quiet) * m.size + (x - quiet)]
        }
    };
    let mut out = String::new();
    let mut y = 0;
    while y < total {
        for x in 0..total {
            // Invert for dark terminals so the quiet zone and light modules are white blocks.
            let top_light = !is_dark(x, y);
            let bot_light = if y + 1 < total { !is_dark(x, y + 1) } else { true };
            out.push(match (top_light, bot_light) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push('\n');
        y += 2;
    }
    Ok(out)
}

/// Renders `text` as a crisp self-contained inline SVG QR code (safe for dark/light web dashboards).
pub fn render_qr_svg(text: &str) -> Result<String, String> {
    let m = crate::lan::QrMatrix::encode(text)?;
    let quiet = 3usize;
    let total = m.size + quiet * 2;
    let mut d = String::with_capacity(m.size * m.size * 6);
    for y in 0..m.size {
        for x in 0..m.size {
            if m.dark[y * m.size + x] {
                d.push_str(&format!("M{} {}h1v1h-1z", x + quiet, y + quiet));
            }
        }
    }
    Ok(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {total} {total}" shape-rendering="crispEdges" role="img" aria-label="Holo Sync setup QR code"><rect width="{total}" height="{total}" fill="#ffffff"/><path d="{d}" fill="#0c0e12"/></svg>"##
    ))
}

/// Full library + progress + history + settings-adjacent snapshot encrypted as one E2EE blob.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SnapshotPayload {
    #[serde(default = "default_snap_version")]
    pub version: u32,
    #[serde(default)]
    pub created_ms: i64,
    #[serde(default)]
    pub categories: Vec<SnapshotCategory>,
    #[serde(default)]
    pub repos: Vec<SnapshotRepo>,
    #[serde(default)]
    pub backup_sources: Vec<SnapshotSource>,
    #[serde(default)]
    pub installed_pkgs: Vec<String>,
    #[serde(default)]
    pub manga: Vec<SnapshotManga>,
    #[serde(default)]
    pub tombstones: Vec<SyncTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usage_devices: Vec<String>,
    /// Friendly display names parallel to `usage_devices` (empty string if unknown).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usage_device_names: Vec<String>,
    /// Compact `[dev_idx, slot, dur_s]` tuples for `usage_habits`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usage_habits: Vec<[i64; 3]>,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub stats_reset_ms: i64,
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

fn default_snap_version() -> u32 {
    1
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotCategory {
    pub name: String,
    #[serde(default)]
    pub sort_order: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRepo {
    pub url: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub sides: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotSource {
    pub source_id: i64,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SnapshotManga {
    pub source_id: i64,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub status: i32,
    #[serde(default)]
    pub thumbnail_url: String,
    #[serde(default)]
    pub in_library: bool,
    #[serde(default)]
    pub is_private: bool,
    #[serde(default)]
    pub category_name: Option<String>,
    #[serde(default)]
    pub reader_mode: Option<String>,
    #[serde(default)]
    pub last_updated: i64,
    #[serde(default)]
    pub date_added: i64,
    /// Exact millisecond timestamp when `in_library` was last toggled (for conflict-safe tombstone comparison).
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub library_updated_ms: i64,
    #[serde(default)]
    pub kind: i32,
    #[serde(default)]
    pub chapters: Vec<SnapshotChapter>,
    #[serde(default)]
    pub tracks: Vec<SnapshotTrack>,
    /// Compact `[day_id, dev_idx, dur_s, units, pages]` tuples for `usage_daily`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usage_daily: Vec<[i64; 5]>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SnapshotChapter {
    pub url: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub scanlator: String,
    #[serde(default = "default_ch_num")]
    pub chapter_number: f32,
    #[serde(default)]
    pub date_upload: i64,
    #[serde(default)]
    pub date_fetch: i64,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub last_page_read: i32,
    #[serde(default)]
    pub total_pages: i32,
    #[serde(default)]
    pub source_order: i32,
    #[serde(default)]
    pub position_ms: i64,
    #[serde(default)]
    pub duration_ms: i64,
    #[serde(default)]
    pub last_read_ms: i64,
}

fn default_ch_num() -> f32 {
    -1.0
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SnapshotTrack {
    pub tracker_id: i32,
    #[serde(default)]
    pub remote_id: i64,
    #[serde(default)]
    pub library_id: i64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub last_chapter_read: f32,
    #[serde(default)]
    pub total_chapters: i32,
    #[serde(default)]
    pub score: f32,
    #[serde(default)]
    pub status: i32,
    #[serde(default)]
    pub start_date: i64,
    #[serde(default)]
    pub finish_date: i64,
    #[serde(default)]
    pub tracking_url: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub episode_offset: i32,
    #[serde(default)]
    pub synced_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncTombstone {
    pub kind: String,
    pub key: String,
    pub deleted_ms: i64,
}

/// Incremental mutation queued in local `sync_outbox` and sent encrypted to the server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SyncOp {
    MangaLibrary {
        source_id: i64,
        url: String,
        title: String,
        #[serde(default)]
        author: String,
        #[serde(default)]
        artist: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        genre: String,
        #[serde(default)]
        status: i32,
        #[serde(default)]
        thumbnail_url: String,
        in_library: bool,
        is_private: bool,
        #[serde(default)]
        kind: i32,
        #[serde(default)]
        category_name: Option<String>,
        #[serde(default)]
        reader_mode: Option<String>,
        #[serde(default)]
        date_added: i64,
        updated_ms: i64,
    },
    MangaCategory {
        source_id: i64,
        url: String,
        category_name: Option<String>,
        updated_ms: i64,
    },
    MangaReaderMode {
        source_id: i64,
        url: String,
        reader_mode: Option<String>,
        updated_ms: i64,
    },
    ChapterProgress {
        source_id: i64,
        manga_url: String,
        manga_title: String,
        #[serde(default)]
        kind: i32,
        chapter_url: String,
        #[serde(default)]
        chapter_name: String,
        #[serde(default)]
        scanlator: String,
        #[serde(default = "default_ch_num")]
        chapter_number: f32,
        #[serde(default)]
        source_order: i32,
        #[serde(default)]
        date_upload: i64,
        #[serde(default)]
        date_fetch: i64,
        read: bool,
        last_page_read: i32,
        total_pages: i32,
        position_ms: i64,
        duration_ms: i64,
        last_read_ms: i64,
        updated_ms: i64,
    },
    MarkChapters {
        source_id: i64,
        manga_url: String,
        chapter_urls: Vec<String>,
        read: bool,
        updated_ms: i64,
    },
    CategoryUpsert {
        name: String,
        #[serde(default)]
        old_name: Option<String>,
        #[serde(default)]
        sort_order: i32,
        updated_ms: i64,
    },
    CategoryDelete {
        name: String,
        updated_ms: i64,
    },
    RepoUpsert {
        url: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        old_url: Option<String>,
        updated_ms: i64,
    },
    RepoDelete {
        url: String,
        updated_ms: i64,
    },
    ClearHistory {
        #[serde(default)]
        kind: Option<i32>,
        updated_ms: i64,
    },
    ClearPrivate {
        updated_ms: i64,
    },
    TracksReplace {
        source_id: i64,
        manga_url: String,
        tracks: Vec<SnapshotTrack>,
        updated_ms: i64,
    },
    UsageDaily {
        device_id: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        device_name: String,
        day_id: i64,
        source_id: i64,
        manga_url: String,
        dur_s: i64,
        units: i64,
        pages: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        habit: Option<(i64, i64)>,
        updated_ms: i64,
    },
    StatsReset {
        reset_ms: i64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutboxRow {
    pub id: i64,
    pub client_id: String,
    pub created_ms: i64,
    pub op: SyncOp,
}

/// Wire JSON bodies exchanged with `holo-sync` HTTP v1 endpoints.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PushDeltaWire {
    pub client_id: String,
    pub created_ms: i64,
    pub cipher_b64: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PushSnapshotWire {
    pub created_ms: i64,
    pub cipher_b64: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PushSyncRequest {
    pub device_id: String,
    pub since: i64,
    #[serde(default)]
    pub deltas: Vec<PushDeltaWire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<PushSnapshotWire>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RemoteSnapshotWire {
    pub seq: i64,
    pub created_ms: i64,
    pub cipher_b64: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RemoteDeltaWire {
    pub seq: i64,
    pub device_id: String,
    pub created_ms: i64,
    pub cipher_b64: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SyncResponseWire {
    #[serde(default)]
    pub head_seq: i64,
    #[serde(default)]
    pub acked: usize,
    #[serde(default)]
    pub snapshot: Option<RemoteSnapshotWire>,
    #[serde(default)]
    pub deltas: Vec<RemoteDeltaWire>,
    #[serde(default)]
    pub long_poll: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HealthResponseWire {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub cloud_cache: bool,
    #[serde(default)]
    pub access_key_required: bool,
    #[serde(default)]
    pub cache: CacheCapabilitiesWire,
    #[serde(default)]
    pub episodes_remote: bool,
    #[serde(default)]
    pub long_poll: bool,
}

impl HealthResponseWire {
    /// Returns normalized cache capabilities, mapping legacy servers that only advertise `cloud_cache: true`.
    pub fn effective_cache(&self) -> CacheCapabilitiesWire {
        if self.cache.enabled || self.cache.backend != "none" {
            return self.cache.clone();
        }
        if self.cloud_cache {
            return CacheCapabilitiesWire {
                enabled: true,
                backend: "r2".to_string(),
                tee_fetch: true,
                hls_enabled: false,
                max_object_bytes: 16 * 1024 * 1024,
                cap_mb: 0,
                hls_cap_mb: 0,
            };
        }
        CacheCapabilitiesWire::default()
    }
}

/// Commands queued from UI / app state to the non-blocking background sync worker.
#[derive(Clone, Debug)]
pub enum Job {
    SetPassphrase(SyncSecret),
    SetAccessKey(SyncSecret),
    ProbeSecrets,
    CheckHealth {
        config: SyncConfig,
        manual: bool,
    },
    VerifySetup {
        config: SyncConfig,
        manual: bool,
    },
    Sync {
        config: SyncConfig,
        since: i64,
        outbox: Vec<OutboxRow>,
        snapshot: Option<SnapshotPayload>,
        manual: bool,
    },
    Restore {
        config: SyncConfig,
    },
    WatchStart {
        config: SyncConfig,
        since: i64,
    },
    WatchStop,
    LanReceiveStart,
    LanReceiveStop,
    LanSend {
        code: String,
        include_private: bool,
        include_sync_config: bool,
        sync_url: String,
        sync_auto: bool,
        sync_include_private: bool,
        device_name: String,
        snapshot: SnapshotPayload,
        needed_source_ids: Vec<i64>,
    },
}

/// Events emitted back to the UI thread after background network/crypto finishes.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    SecretsStatus {
        passphrase_set: bool,
        access_key_set: bool,
    },
    HealthChecked {
        ok: bool,
        manual: bool,
        message: String,
    },
    SetupVerified(SetupVerifyReport),
    Synced {
        ok: bool,
        manual: bool,
        is_restore: bool,
        head_seq: i64,
        acked_outbox_ids: Vec<i64>,
        uploaded_snapshot: bool,
        snapshot: Option<(i64, SnapshotPayload)>,
        deltas: Vec<SyncOp>,
        synced_at_ms: i64,
        error: Option<String>,
        long_poll: bool,
    },
    LanReceiveReady(crate::lan::LanSessionInfo),
    LanReceiveStopped,
    LanReceiveError(String),
    LanReceived {
        payload: crate::lan::LanTransferPayload,
    },
    LanSent {
        ok: bool,
        message: String,
    },
}
