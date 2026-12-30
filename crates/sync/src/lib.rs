//! Optional zero-knowledge E2EE sync client (`holo-sync-client`) for Holo Manga.
//! Supports both the Cloudflare Worker + D1 backend and the self-hosted Rust/Docker backend.

pub mod ble;
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub mod ble_apple;
pub mod cloud_cache;
pub mod nearby_lan;
pub mod crypto;
pub mod http;
pub mod lan;
pub mod lan_cache;
pub mod proto;
pub mod qr_fountain;
pub mod store;
pub mod worker;

pub use ble::{
    BLE_RX_CHAR_UUID, BLE_SERVICE_UUID, BLE_TX_CHAR_UUID, BlePeer, BleReceiverSession,
    BleSenderSession, BleSignal, BleStep, BleTransport, BleWifiEvent, BleWifiHandle, MAX_BLE_BODY,
    compact_payload_for_ble,
};
pub use nearby_lan::{NEARBY_LAN_UDP_PORT, NearbyLanEvent, NearbyLanHandle};

pub use cloud_cache::{CloudCacheConfig, CloudCacheService, CloudCacheStatus, normalize_hls_seg_key};
pub use crypto::{
    CloudCacheKeys, LanCacheKeys, MIN_LAN_CACHE_KEY_LEN, VaultKeys, access_key_path,
    active_lan_cache_passphrase, derive_lan_cache_keys, derive_vault_keys, lan_cache_key_path,
    open_cache_blob, open_delta_json, open_snapshot_json, passphrase_path, read_secret, save_secret,
    seal_cache_blob, seal_cache_blob_v2, seal_delta_json, seal_snapshot_json, secret_exists,
};
pub use lan_cache::{
    LAN_CACHE_TCP_PORT, LAN_CACHE_UDP_PORT, LanCacheConfig, LanCachePaths, LanCacheService,
    LanCacheStatus, LanEpisodeHit, is_private_lan_ip, parse_lan_peer_addr,
};
pub use http::{EffectiveEndpoint, Transport, UreqTransport, config_ready, is_private_or_tailscale_url};
pub use lan::{
    LanMode, LanReceiver, LanSessionInfo, LanSyncSettings, LanTarget, LanTransferPayload,
    QrMatrix, local_lan_ipv4s, open_lan_payload, seal_lan_payload, send_lan_transfer,
};
pub use proto::{
    CacheCapabilitiesWire, Event, HealthResponseWire, Job, OutboxRow, PushDeltaWire,
    PushSnapshotWire, PushSyncRequest, RemoteDeltaWire, RemoteSnapshotWire, SetupQrPayload,
    SetupVerifyReport, SnapshotCategory, SnapshotChapter, SnapshotManga, SnapshotPayload,
    SnapshotRepo, SnapshotSource, SnapshotTrack, SyncConfig, SyncOp, SyncResponseWire, SyncSecret,
    SyncTombstone, VerifyResponseWire, render_qr_svg, render_qr_terminal,
};
pub use store::{
    ApplyReport, apply_remote, create_tables, enqueue_op, ensure_device_id, export_snapshot,
    get_dirty_ops, get_head_seq, get_needs_snapshot, get_private_synced, get_snapshot_uploaded,
    load_outbox, pending_outbox_count, record_tombstone_for_op, reset_sync_cursor, set_dirty_ops,
    set_head_seq, set_needs_snapshot, set_private_synced, set_snapshot_uploaded,
};
pub use qr_fountain::{
    DEFAULT_BLOCK_SIZE, MAX_QR_PAYLOAD_BYTES, QR_PREFIX, QrDecodeStatus, QrFountainDecoder,
    QrFountainEncoder, base45_decode, base45_encode, is_qr_fountain_frame,
};
pub use worker::{Lazy, WorkerStateRef, handle_job};
