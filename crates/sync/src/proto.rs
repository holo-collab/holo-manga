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
    pub device_id: String,
    pub include_private: bool,
}

impl SyncConfig {
    pub fn normalized_url(&self) -> String {
        self.url.trim().trim_end_matches('/').to_string()
    }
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
