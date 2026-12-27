//! Settings and event handling for optional DIY E2EE sync (`holo-sync`).

use holo_sync_client::{
    CloudCacheStatus, Event, Job, LanCacheStatus, LanSyncSettings, LanTarget, LanTransferPayload,
    SyncConfig, SyncSecret,
    crypto::{MIN_LAN_CACHE_KEY_LEN, MIN_PASSPHRASE_LEN},
    parse_lan_peer_addr,
    qr_fountain::QrFountainEncoder,
};

use crate::addons::is_torrentio_source;
use crate::db::MangaDb;
use crate::model::LOCAL_SOURCE_ID;
use crate::ui::{
    glass_parts as gp, AppCmd, AppState, MainTab, PROMPT_LAN_CACHE_KEY, PROMPT_LAN_CACHE_PEER,
    PROMPT_LAN_CODE, PROMPT_SYNC_ACCESS_KEY, PROMPT_SYNC_PASSPHRASE, PROMPT_SYNC_URL, RowEnd,
    Screen, Secret, SettingsSection, ToastAction, OFFICIAL_ADULT_LIST, OFFICIAL_LIST,
};
use crate::ui::ui_setup;
use manga_draw::Rect;

pub const SYNC_URL_ROW: usize = 0;
pub const SYNC_PASSPHRASE_ROW: usize = 1;
pub const SYNC_ACCESS_KEY_ROW: usize = 2;
pub const SYNC_PRIVATE_ROW: usize = 3;
pub const SYNC_AUTO_ROW: usize = 4;
pub const SYNC_CHECK_ROW: usize = 5;
pub const SYNC_NOW_ROW: usize = 6;
pub const SYNC_RESTORE_ROW: usize = 7;
pub const SYNC_ROW_COUNT: usize = 8;

pub const LAN_BLE_SEND_ROW: usize = 0;
pub const LAN_BLE_RECV_ROW: usize = 1;
pub const LAN_PRIVATE_ROW: usize = 2;
pub const LAN_SYNC_SETTINGS_ROW: usize = 3;
pub const LAN_EXPORT_QR_ROW: usize = 4;
pub const LAN_EXPORT_CODE_ROW: usize = 5;
pub const LAN_IMPORT_ROW: usize = 6;
pub const LAN_OFFLINE_QR_SEND_ROW: usize = 7;
pub const LAN_OFFLINE_QR_SCAN_ROW: usize = 8;
pub const LAN_TRANSFER_ROW_COUNT: usize = 9;

pub const CACHE_POOL_MB_CHOICES: [u32; 6] = [256, 512, 1024, 2048, 4096, 0];
pub const CACHE_TTL_DAYS_CHOICES: [u32; 5] = [7, 14, 30, 90, 0];

pub fn cache_pool_label(mb: u32) -> &'static str {
    match mb {
        0 => "Unlimited",
        256 => "256 MB",
        512 => "512 MB",
        1024 => "1 GB",
        2048 => "2 GB",
        4096 => "4 GB",
        _ => "512 MB",
    }
}

pub fn cache_ttl_label(days: u32) -> &'static str {
    match days {
        0 => "Never",
        7 => "7 days",
        14 => "14 days",
        30 => "30 days",
        90 => "90 days",
        _ => "30 days",
    }
}

pub const LAN_CACHE_SHARE_ROW: usize = 0;
pub const LAN_CACHE_REUSE_ROW: usize = 1;
pub const LAN_CACHE_KEY_ROW: usize = 2;
pub const LAN_CACHE_PEER_ROW: usize = 3;
pub const LAN_CACHE_REFRESH_ROW: usize = 4;
pub const LAN_CACHE_CLOUD_ROW: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LanQrPhase {
    Starting,
    Waiting,
    Done {
        titles: usize,
        history: usize,
        repos: usize,
        installing: usize,
    },
    Error(String),
}

#[derive(Clone, Debug)]
pub struct LanQrUiState {
    pub phase: LanQrPhase,
    pub qr_uri: String,
    pub manual_code: String,
    pub ips: Vec<String>,
    pub port: u16,
    pub qr_size: usize,
    pub qr_modules: Vec<bool>,
}

/// Looping animated QR fountain backup modal state (no Wi-Fi / LAN required).
#[derive(Clone, Debug)]
pub struct OfflineQrUiState {
    pub encoder: QrFountainEncoder,
    pub compact: bool,
    pub paused: bool,
    pub fps: u8,
    pub accum_s: f32,
    pub seq: u32,
    pub qr_size: usize,
    pub qr_modules: Vec<bool>,
    pub title_count: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct OfflineQrRects {
    pub panel: Rect,
    pub qr_box: Rect,
    pub mode_btn: Rect,
    pub speed_btn: Rect,
    pub pause_btn: Rect,
    pub close_btn: Rect,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OfflineQrRestorePhase {
    Restoring { total_bytes: usize },
    Done {
        manga: usize,
        anime: usize,
        repos: usize,
        categories: usize,
        chapters: usize,
    },
    Error(String),
}

#[derive(Clone, Debug)]
pub struct OfflineQrRestoreUiState {
    pub phase: OfflineQrRestorePhase,
    pub pending_bytes: Option<Vec<u8>>,
}

impl AppState {
    pub fn sync_configured(&self) -> bool {
        !self.settings.sync_url.trim().is_empty() && self.sync_passphrase_set
    }

    pub fn sync_config(&self, db: &MangaDb) -> SyncConfig {
        SyncConfig {
            url: self.settings.sync_url.trim().trim_end_matches('/').to_string(),
            device_id: db.sync_device_id(),
            include_private: self.settings.sync_include_private,
        }
    }

    pub fn diy_sync_summary(&self) -> String {
        let url = self.settings.sync_url.trim();
        if url.is_empty() {
            return self.tr("Off (optional)").into();
        }
        if self.sync_busy {
            return self.tr("Syncing...").into();
        }
        if !self.settings.sync_last_err.is_empty() {
            return self.settings.sync_last_err.clone();
        }
        if !self.sync_passphrase_set {
            return self.tr("Set passphrase").into();
        }
        if self.settings.sync_last_ok_ms > 0 {
            return self.tr("Ready · synced").into();
        }
        url.to_string()
    }

    pub fn sync_rows(&self) -> Vec<(String, String, RowEnd)> {
        let s = &self.settings;
        let url_note = if s.sync_url.trim().is_empty() {
            self.tr("Off (optional)").into()
        } else {
            s.sync_url.trim().to_string()
        };
        let pass_note = if self.sync_passphrase_set {
            self.tr("Set (encrypted on device)").into()
        } else {
            self.tr("Not set").into()
        };
        let key_note = if self.sync_access_key_set {
            self.tr("Set").into()
        } else {
            self.tr("None").into()
        };
        let check_note = if self.sync_checking {
            self.tr("Checking...").into()
        } else if !self.sync_health_note.is_empty() {
            self.sync_health_note.clone()
        } else {
            String::new()
        };
        let now_note = if self.sync_busy {
            self.tr("Syncing...").into()
        } else if !s.sync_last_err.is_empty() {
            s.sync_last_err.clone()
        } else if !self.sync_configured() {
            self.tr("Set server address and passphrase").into()
        } else if s.sync_last_ok_ms > 0 {
            self.tr("Synced").into()
        } else {
            self.tr("Ready").into()
        };

        let rows = vec![
            (
                self.tr("Server address").into(),
                url_note,
                RowEnd::Action(""),
            ),
            (
                self.tr("Sync passphrase").into(),
                pass_note,
                RowEnd::Action(""),
            ),
            (
                self.tr("Server access key (optional)").into(),
                key_note,
                RowEnd::Action(""),
            ),
            (
                self.tr("Include Private Vault").into(),
                String::new(),
                RowEnd::Toggle(s.sync_include_private),
            ),
            (
                self.tr("Sync automatically").into(),
                String::new(),
                RowEnd::Toggle(s.sync_auto),
            ),
            (
                self.tr("Check connection").into(),
                check_note,
                RowEnd::Action(""),
            ),
            (
                self.tr("Sync now").into(),
                now_note,
                RowEnd::Action("Sync"),
            ),
            (
                self.tr("Restore from server").into(),
                self.tr("Merge remote library and history into this device").into(),
                RowEnd::Action("Restore"),
            ),
        ];
        debug_assert_eq!(rows.len(), SYNC_ROW_COUNT);
        rows
    }

    pub fn lan_transfer_summary(&self) -> String {
        if self.lan_sending {
            self.tr("Sending...").into()
        } else {
            self.tr("Transfer over Wi-Fi, Bluetooth, or offline QR").into()
        }
    }

    pub fn lan_transfer_rows(&self) -> Vec<(String, String, RowEnd)> {
        let send_qr_note = if self.lan_sending {
            self.tr("Sending...").into()
        } else {
            self.tr("Scan the QR code on another device").into()
        };
        let send_code_note = if self.lan_sending {
            self.tr("Sending...").into()
        } else {
            self.tr("Enter the code shown on the other device").into()
        };
        let rows = vec![
            (
                self.tr("Nearby transfer (Send)").into(),
                self.tr("Finds nearby devices · uses fast Wi-Fi or Bluetooth").into(),
                RowEnd::Action("Send"),
            ),
            (
                self.tr("Nearby transfer (Receive)").into(),
                self.tr("Wait for a nearby device over Wi-Fi or Bluetooth").into(),
                RowEnd::Action("Receive"),
            ),
            (
                self.tr("Include Private Vault").into(),
                String::new(),
                RowEnd::Toggle(self.lan_include_private),
            ),
            (
                self.tr("Include Sync settings").into(),
                self.tr("Copy DIY sync URL, passphrase and access key").into(),
                RowEnd::Toggle(self.lan_include_sync),
            ),
            (
                self.tr("Wi-Fi QR (Scan to send)").into(),
                send_qr_note,
                RowEnd::Action("Scan"),
            ),
            (
                self.tr("Wi-Fi Code (Type to send)").into(),
                send_code_note,
                RowEnd::Action("Export"),
            ),
            (
                self.tr("Wi-Fi QR (Show to receive)").into(),
                self.tr("Receive over local Wi-Fi using QR or code").into(),
                RowEnd::Action("Import"),
            ),
            (
                self.tr("Offline QR backup (Send)").into(),
                self.tr("Show animated QR stream (no Wi-Fi needed)").into(),
                RowEnd::Action("Show"),
            ),
            (
                self.tr("Offline QR backup (Scan)").into(),
                self.tr("Scan animated QR stream from another device").into(),
                RowEnd::Action("Scan"),
            ),
        ];
        debug_assert_eq!(rows.len(), LAN_TRANSFER_ROW_COUNT);
        rows
    }

    pub fn on_lan_transfer_row(&mut self, idx: usize, db: &MangaDb) {
        match idx {
            LAN_EXPORT_QR_ROW => {
                if self.lan_sending {
                    self.toast(self.tr("Transfer already in progress"));
                } else {
                    self.cmds.push(AppCmd::ScanQrCode);
                }
            }
            LAN_EXPORT_CODE_ROW => self.open_lan_code_prompt(),
            LAN_IMPORT_ROW => self.open_lan_qr_receive(),
            LAN_PRIVATE_ROW => {
                self.lan_include_private = !self.lan_include_private;
            }
            LAN_SYNC_SETTINGS_ROW => {
                self.lan_include_sync = !self.lan_include_sync;
            }
            LAN_OFFLINE_QR_SEND_ROW => {
                self.open_offline_qr_send(db, true);
            }
            LAN_OFFLINE_QR_SCAN_ROW => {
                if self.desktop {
                    self.toast(self.tr("Open Offline QR backup (Scan) on your phone to scan this screen"));
                } else {
                    self.cmds.push(AppCmd::ScanQrCode);
                }
            }
            LAN_BLE_SEND_ROW => {
                self.open_ble_nearby_send(db);
            }
            LAN_BLE_RECV_ROW => {
                self.open_ble_nearby_receive(db);
            }
            _ => {}
        }
    }

    pub fn on_sync_row(&mut self, idx: usize, db: &MangaDb) {
        match idx {
            SYNC_URL_ROW => self.cmds.push(AppCmd::ShowTextPrompt {
                kind: PROMPT_SYNC_URL,
                title: self.tr("Server address").into(),
                hint: "https://holo-sync.example.workers.dev".into(),
                initial: self.settings.sync_url.clone(),
            }),
            SYNC_PASSPHRASE_ROW => self.cmds.push(AppCmd::ShowTextPrompt {
                kind: PROMPT_SYNC_PASSPHRASE,
                title: self.tr("Sync passphrase").into(),
                hint: self.tr("At least 12 characters, kept only on your devices").into(),
                initial: String::new(),
            }),
            SYNC_ACCESS_KEY_ROW => self.cmds.push(AppCmd::ShowTextPrompt {
                kind: PROMPT_SYNC_ACCESS_KEY,
                title: self.tr("Server access key (optional)").into(),
                hint: self.tr("Leave empty unless server sets SYNC_ACCESS_KEY").into(),
                initial: String::new(),
            }),
            SYNC_PRIVATE_ROW => {
                self.settings.sync_include_private = !self.settings.sync_include_private;
                let _ = db.save_settings(&self.settings);
                if self.settings.sync_include_private && db.has_private_sync_data() {
                    db.set_sync_needs_snapshot(true);
                }
            }
            SYNC_AUTO_ROW => {
                self.settings.sync_auto = !self.settings.sync_auto;
                let _ = db.save_settings(&self.settings);
            }
            SYNC_CHECK_ROW => {
                let url = self.settings.sync_url.trim();
                if url.is_empty() {
                    self.toast(self.tr("Enter a server address first"));
                    return;
                }
                if !self.sync_checking {
                    self.sync_checking = true;
                    self.sync_health_note.clear();
                    self.cmds.push(AppCmd::Sync(Job::CheckHealth {
                        config: self.sync_config(db),
                        manual: true,
                    }));
                }
            }
            SYNC_NOW_ROW => {
                self.sync_seed_tried = false;
                self.trigger_sync(db, true, false);
            }
            SYNC_RESTORE_ROW => self.trigger_restore(db),
            _ => {}
        }
    }

    pub fn on_sync_prompt(&mut self, kind: i32, raw_text: String, db: &MangaDb) {
        let trimmed = raw_text.trim().to_string();
        match kind {
            PROMPT_SYNC_URL => {
                let clean = trimmed.trim_end_matches('/').to_string();
                let changed = self.settings.sync_url != clean;
                self.settings.sync_url = clean.clone();
                self.settings.sync_last_err.clear();
                self.sync_health_note.clear();
                if changed {
                    db.reset_sync_cursor();
                    self.settings.sync_last_ok_ms = 0;
                }
                let _ = db.save_settings(&self.settings);
                self.emit_lan_cache_config(None);
                if clean.is_empty() {
                    self.toast(self.tr("DIY sync disabled"));
                } else {
                    self.toast(self.tr("Sync server saved"));
                }
            }
            PROMPT_SYNC_PASSPHRASE => {
                if !trimmed.is_empty() && trimmed.chars().count() < MIN_PASSPHRASE_LEN {
                    self.toast(self.tr("Passphrase must be at least 12 characters"));
                    return;
                }
                self.sync_passphrase_set = !trimmed.is_empty();
                self.settings.sync_last_err.clear();
                let _ = db.save_settings(&self.settings);
                self.cmds
                    .push(AppCmd::Sync(Job::SetPassphrase(SyncSecret(trimmed))));
                self.emit_lan_cache_config(None);
                if self.sync_passphrase_set {
                    self.toast(self.tr("Sync passphrase saved"));
                } else {
                    self.toast(self.tr("Sync passphrase cleared"));
                }
            }
            PROMPT_SYNC_ACCESS_KEY => {
                self.sync_access_key_set = !trimmed.is_empty();
                self.cmds
                    .push(AppCmd::Sync(Job::SetAccessKey(SyncSecret(trimmed))));
                self.emit_lan_cache_config(None);
                if self.sync_access_key_set {
                    self.toast(self.tr("Access key saved"));
                } else {
                    self.toast(self.tr("Access key cleared"));
                }
            }
            _ => {}
        }
    }

    pub fn trigger_sync(&mut self, db: &MangaDb, manual: bool, force_snapshot: bool) {
        if self.settings.sync_url.trim().is_empty() {
            if manual {
                self.toast(self.tr("Enter a server address first"));
            }
            return;
        }
        if !self.sync_passphrase_set {
            if manual {
                self.toast(self.tr("Set a sync passphrase first"));
            }
            return;
        }
        if self.sync_busy {
            return;
        }
        let pkgs = self.collect_installed_pkgs(db);
        let (config, since, outbox, snapshot) =
            db.prepare_sync_push(self.settings.sync_include_private, pkgs, force_snapshot);
        self.sync_busy = true;
        if manual {
            self.settings.sync_last_err.clear();
        }
        self.cmds.push(AppCmd::Sync(Job::Sync {
            config,
            since,
            outbox,
            snapshot,
            manual,
        }));
    }

    pub fn trigger_restore(&mut self, db: &MangaDb) {
        if self.settings.sync_url.trim().is_empty() {
            self.toast(self.tr("Enter a server address first"));
            return;
        }
        if !self.sync_passphrase_set {
            self.toast(self.tr("Set a sync passphrase first"));
            return;
        }
        if self.sync_busy {
            return;
        }
        self.sync_busy = true;
        self.settings.sync_last_err.clear();
        self.cmds.push(AppCmd::Sync(Job::Restore {
            config: self.sync_config(db),
        }));
    }

    /// Fires one non-blocking background sync if configured and auto-sync is enabled.
    pub fn maybe_auto_sync(&mut self, db: &MangaDb) {
        if self.sync_configured() && self.settings.sync_auto && !self.sync_busy {
            self.trigger_sync(db, false, false);
        }
    }

    pub fn sync_startup_probe(&mut self, db: &MangaDb) {
        if !self.settings.sync_url.trim().is_empty() {
            self.cmds.push(AppCmd::Sync(Job::ProbeSecrets));
            let _ = db;
        }
    }

    pub fn on_sync_event(&mut self, ev: Event, db: &MangaDb) {
        match ev {
            Event::SecretsStatus { passphrase_set, access_key_set } => {
                self.sync_passphrase_set = passphrase_set;
                self.sync_access_key_set = access_key_set;
                self.emit_lan_cache_config(None);
                if !self.sync_startup_done {
                    self.sync_startup_done = true;
                    self.maybe_auto_sync(db);
                }
            }
            Event::HealthChecked { ok, manual, message } => {
                self.sync_checking = false;
                self.sync_health_note = message.clone();
                if manual {
                    self.toast(if ok { message } else { format!("Sync check failed: {message}") });
                }
            }
            Event::Synced {
                ok,
                manual,
                is_restore,
                head_seq,
                acked_outbox_ids,
                uploaded_snapshot,
                snapshot,
                deltas,
                synced_at_ms,
                error,
            } => {
                self.sync_busy = false;
                if !ok {
                    let msg = error.unwrap_or_else(|| "Sync failed".into());
                    self.settings.sync_last_err = msg.clone();
                    let _ = db.save_settings(&self.settings);
                    if manual || is_restore {
                        self.toast(msg);
                    }
                    return;
                }

                // If server vault is completely empty (head_seq == 0, no snapshot) and we haven't
                // seeded it yet during a normal pull/sync, upload our local snapshot once only if
                // this device actually has data to share (never seed an empty install).
                if !is_restore
                    && !uploaded_snapshot
                    && head_seq == 0
                    && snapshot.is_none()
                    && !self.sync_seed_tried
                    && db.has_sync_data()
                {
                    self.sync_seed_tried = true;
                    self.trigger_sync(db, manual, true);
                    return;
                }

                // If this device already had pre-existing local data on its very first sync
                // (`sync_head_seq == 0`) while pulling another device's snapshot, push back the
                // merged union snapshot once so both devices converge to the combined state.
                let had_local_before = db.has_sync_data();
                let push_merged_after = !uploaded_snapshot
                    && !is_restore
                    && snapshot.is_some()
                    && db.sync_head_seq() == 0
                    && had_local_before;
                if push_merged_after {
                    // Persist before apply_sync_result advances head_seq so a failed upload
                    // (e.g. 413/timeout/offline) retries automatically on the next sync.
                    db.set_sync_needs_snapshot(true);
                } else if !uploaded_snapshot && (is_restore || (snapshot.is_some() && !had_local_before)) {
                    db.set_sync_snapshot_uploaded(true);
                }
                let follow_up_snapshot = !uploaded_snapshot
                    && !is_restore
                    && (push_merged_after
                        || db.sync_needs_snapshot()
                        || (self.settings.sync_include_private
                            && db.has_private_sync_data()
                            && !db.sync_private_synced())
                        || (head_seq > 0 && had_local_before && !db.sync_snapshot_uploaded()));

                let snap_ref = if uploaded_snapshot {
                    None
                } else {
                    snapshot.as_ref().map(|(_, s)| s)
                };
                let apply = db.apply_sync_result(
                    snap_ref,
                    &deltas,
                    self.settings.sync_include_private,
                    &acked_outbox_ids,
                    head_seq,
                    uploaded_snapshot,
                );
                match apply {
                    Ok(report) => {
                        self.settings.sync_last_err.clear();
                        self.settings.sync_last_ok_ms = synced_at_ms;
                        let _ = db.save_settings(&self.settings);

                        let mut refreshed = false;
                        if report.titles_touched > 0
                            || report.deltas_applied > 0
                            || report.repos_added > 0
                            || report.history_touched > 0
                            || is_restore
                        {
                            self.refresh_after_sync(db);
                            refreshed = true;
                        }
                        let (installing_ext, guided_toast) =
                            if report.titles_touched > 0 || report.repos_added > 0 || is_restore {
                                if !refreshed {
                                    self.refresh_after_sync(db);
                                }
                                self.reconcile_synced_sources(
                                    db,
                                    &[],
                                    self.settings.sync_include_private,
                                    is_restore,
                                    report.repos_added > 0,
                                )
                            } else {
                                (0, false)
                            };
                        if follow_up_snapshot && !self.sync_seed_tried {
                            self.sync_seed_tried = true;
                            self.trigger_sync(db, manual, true);
                            return;
                        }
                        self.sync_seed_tried = false;
                        if !guided_toast {
                            if is_restore {
                                let msg = if installing_ext > 0 {
                                    format!(
                                        "Restored {} titles and {} reading entries, installing {} extensions",
                                        report.titles_touched, report.history_touched, installing_ext
                                    )
                                } else {
                                    format!(
                                        "Restored {} titles and {} reading entries",
                                        report.titles_touched, report.history_touched
                                    )
                                };
                                self.toast(msg);
                            } else if manual {
                                if installing_ext > 0 {
                                    self.toast(format!(
                                        "Synced ({} titles, installing {} extensions)",
                                        report.titles_touched, installing_ext
                                    ));
                                } else if report.titles_touched > 0 || report.history_touched > 0 {
                                    self.toast(format!(
                                        "Synced ({} titles, {} updates)",
                                        report.titles_touched, report.history_touched
                                    ));
                                } else {
                                    self.toast(self.tr("Synced with server"));
                                }
                            }
                        }
                    }
                    Err(e) => {
                        let msg = format!("Failed to apply remote sync: {e}");
                        self.settings.sync_last_err = msg.clone();
                        let _ = db.save_settings(&self.settings);
                        if manual || is_restore {
                            self.toast(msg);
                        }
                    }
                }
            }
            Event::LanReceiveReady(info) => {
                if let Some(q) = self.lan_qr.as_mut() {
                    q.phase = LanQrPhase::Waiting;
                    q.qr_uri = info.qr_text;
                    q.manual_code = info.manual_code;
                    q.ips = info.ips;
                    q.port = info.port;
                    q.qr_size = info.qr.size;
                    q.qr_modules = info.qr.dark;
                    self.needs_redraw = true;
                }
            }
            Event::LanReceiveStopped => {
                if self.lan_qr.as_ref().is_some_and(|q| matches!(q.phase, LanQrPhase::Starting | LanQrPhase::Waiting)) {
                    self.lan_qr = None;
                    self.needs_redraw = true;
                }
            }
            Event::LanReceiveError(msg) => {
                if let Some(q) = self.lan_qr.as_mut() {
                    q.phase = LanQrPhase::Error(msg);
                    self.needs_redraw = true;
                } else {
                    self.toast(msg);
                }
            }
            Event::LanReceived { payload } => {
                let repos_before = self.repos.len();
                match self.apply_incoming_transfer_payload(payload, db) {
                    Ok((titles, history, installing)) => {
                        let repos = self.repos.len().saturating_sub(repos_before);
                        if let Some(q) = self.lan_qr.as_mut() {
                            q.phase = LanQrPhase::Done {
                                titles,
                                history,
                                repos,
                                installing,
                            };
                        }
                    }
                    Err(msg) => {
                        if let Some(q) = self.lan_qr.as_mut() {
                            q.phase = LanQrPhase::Error(msg.clone());
                        }
                        self.toast(msg);
                    }
                }
                self.needs_redraw = true;
            }
            Event::LanSent { ok: _, message } => {
                self.lan_sending = false;
                self.toast(message);
                self.needs_redraw = true;
            }
        }
    }

    /// Starts the local Wi-Fi QR receiver modal and listener thread.
    pub fn open_lan_qr_receive(&mut self) {
        self.lan_qr = Some(LanQrUiState {
            phase: LanQrPhase::Starting,
            qr_uri: String::new(),
            manual_code: String::new(),
            ips: Vec::new(),
            port: 0,
            qr_size: 0,
            qr_modules: Vec::new(),
        });
        self.needs_redraw = true;
        self.cmds.push(AppCmd::Sync(Job::LanReceiveStart));
    }

    /// Closes the QR receiver modal if currently listening, stopping the listener and keeping Done states visible.
    pub fn close_lan_qr_if_listening(&mut self, db: &MangaDb) -> bool {
        if self
            .lan_qr
            .as_ref()
            .is_some_and(|q| matches!(q.phase, LanQrPhase::Starting | LanQrPhase::Waiting))
        {
            self.close_lan_qr_receive(db);
            true
        } else {
            false
        }
    }

    /// Closes the QR receiver modal, stopping the listener if still active, and finishes setup if completed there.
    pub fn close_lan_qr_receive(&mut self, db: &MangaDb) {
        let Some(prev) = self.lan_qr.take() else { return };
        if matches!(prev.phase, LanQrPhase::Starting | LanQrPhase::Waiting) {
            self.cmds.push(AppCmd::Sync(Job::LanReceiveStop));
        }
        if matches!(prev.phase, LanQrPhase::Done { .. }) {
            if matches!(self.screen, Screen::Setup(_)) {
                self.settings.setup_done = true;
                let _ = db.save_settings(&self.settings);
            }
            self.screen = Screen::Main(MainTab::Library);
            self.back_stack.clear();
            self.big.menu_origin = None;
            self.reload_library_after_marks(db);
        }
        self.needs_redraw = true;
    }

    /// Opens the text dialog fallback for typing a LAN pairing code (`IP:PORT-PIN` or QR URI).
    pub fn open_lan_code_prompt(&mut self) {
        self.cmds.push(AppCmd::ShowTextPrompt {
            kind: PROMPT_LAN_CODE,
            title: self.tr("Export with Code").into(),
            hint: "192.168.1.50:48213-ABCD1234".into(),
            initial: String::new(),
        });
    }

    fn collect_installed_pkgs(&self, db: &MangaDb) -> Vec<String> {
        self.persist_installed_source_names(db);
        self.sources
            .iter()
            .filter(|s| !s.pkg_name.is_empty())
            .map(|s| s.pkg_name.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Builds a full `LanTransferPayload` from the local library (shared by Wi-Fi & BLE transfers).
    pub(crate) fn build_local_transfer_payload(&mut self, db: &MangaDb) -> Option<LanTransferPayload> {
        let pkgs = self.collect_installed_pkgs(db);
        let snapshot = match db.export_sync_snapshot(self.lan_include_private, pkgs) {
            Ok(s) => s,
            Err(e) => {
                self.toast(format!("Failed to prepare transfer: {e}"));
                return None;
            }
        };
        let mut needed_source_ids = Vec::new();
        let mut seen_src = std::collections::HashSet::new();
        for m in &snapshot.manga {
            if m.source_id != 0 && seen_src.insert(m.source_id) {
                needed_source_ids.push(m.source_id);
            }
        }
        let device_name = self.local_ble_device_name(db);
        let sync_url = self.settings.sync_url.trim().trim_end_matches('/').to_string();
        let sync_settings = if self.lan_include_sync && !sync_url.is_empty() {
            Some(LanSyncSettings {
                sync_url,
                auto_sync: self.settings.sync_auto,
                include_private: self.settings.sync_include_private,
                passphrase: None,
                access_key: None,
            })
        } else {
            None
        };
        let created_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        Some(LanTransferPayload {
            version: 1,
            created_ms,
            device_name,
            include_private: self.lan_include_private,
            snapshot,
            needed_source_ids,
            sync_settings,
        })
    }

    /// Applies an incoming `LanTransferPayload` (shared by Wi-Fi LAN and Bluetooth Nearby).
    pub(crate) fn apply_incoming_transfer_payload(
        &mut self,
        payload: LanTransferPayload,
        db: &MangaDb,
    ) -> Result<(usize, usize, usize), String> {
        let report = db
            .apply_sync_result(
                Some(&payload.snapshot),
                &[],
                payload.include_private,
                &[],
                0,
                false,
            )
            .map_err(|e| format!("Failed to import transfer: {e}"))?;

        let mut applied_sync = false;
        if let Some(sc) = payload.sync_settings
            && !sc.sync_url.trim().is_empty()
        {
            self.settings.sync_url = sc.sync_url.trim().trim_end_matches('/').to_string();
            self.settings.sync_auto = sc.auto_sync;
            self.settings.sync_include_private = sc.include_private;
            self.settings.sync_last_err.clear();
            self.settings.sync_last_ok_ms = 0;
            db.reset_sync_cursor();
            let _ = db.save_settings(&self.settings);
            applied_sync = true;
            if let Some(pass) = sc.passphrase.as_ref().filter(|s| !s.is_empty()) {
                self.sync_passphrase_set = true;
                self.cmds.push(AppCmd::Sync(Job::SetPassphrase(SyncSecret(pass.clone()))));
            }
            if let Some(key) = sc.access_key.as_ref().filter(|s| !s.is_empty()) {
                self.sync_access_key_set = true;
                self.cmds.push(AppCmd::Sync(Job::SetAccessKey(SyncSecret(key.clone()))));
            }
        }

        self.refresh_after_sync(db);

        let (installing, guided_toast) = self.reconcile_synced_sources(
            db,
            &payload.needed_source_ids,
            payload.include_private,
            true,
            report.repos_added > 0 || self.converted_extensions,
        );
        if matches!(self.screen, Screen::Setup(_)) {
            self.settings.setup_done = true;
            let _ = db.save_settings(&self.settings);
        }
        if applied_sync {
            self.maybe_auto_sync(db);
        }
        if !guided_toast {
            let msg = if installing > 0 {
                format!(
                    "Received {} titles, installing {} extensions",
                    report.titles_touched, installing
                )
            } else {
                format!(
                    "Received {} titles and {} history entries",
                    report.titles_touched, report.history_touched
                )
            };
            self.toast(msg);
        }
        Ok((report.titles_touched, report.history_touched, installing))
    }

    /// Handles a scanned QR string or typed pairing code from the platform scanner or dialog.
    pub fn on_qr_scanned(&mut self, raw: String, db: &MangaDb) {
        let trimmed = raw.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if let Err(msg) = LanTarget::parse(&trimmed) {
            self.toast(msg);
            return;
        }
        if self.lan_sending {
            self.toast(self.tr("Transfer already in progress"));
            return;
        }
        let pkgs = self.collect_installed_pkgs(db);
        let snapshot = match db.export_sync_snapshot(self.lan_include_private, pkgs) {
            Ok(s) => s,
            Err(e) => {
                self.toast(format!("Failed to prepare transfer: {e}"));
                return;
            }
        };
        let mut needed_source_ids = Vec::new();
        let mut seen_src = std::collections::HashSet::new();
        for m in &snapshot.manga {
            if m.source_id != 0 && seen_src.insert(m.source_id) {
                needed_source_ids.push(m.source_id);
            }
        }
        let device_name = {
            let stored = db.local_device_name();
            if !stored.is_empty() {
                stored
            } else {
                std::env::var("HOSTNAME")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "Holo Manga".into())
            }
        };
        self.lan_sending = true;
        self.toast(self.tr("Sending library over Wi-Fi..."));
        self.cmds.push(AppCmd::Sync(Job::LanSend {
            code: trimmed,
            include_private: self.lan_include_private,
            include_sync_config: self.lan_include_sync,
            sync_url: self.settings.sync_url.trim().trim_end_matches('/').to_string(),
            sync_auto: self.settings.sync_auto,
            sync_include_private: self.settings.sync_include_private,
            device_name,
            snapshot,
            needed_source_ids,
        }));
    }

    /// Queues installation of any uninstalled Manga or Anime extensions matching `lan_pending_sources`.
    pub fn try_install_lan_pending_sources(&mut self) -> usize {
        if self.lan_pending_sources.is_empty() {
            return 0;
        }
        let installed: std::collections::HashSet<i64> =
            self.sources.iter().map(|s| s.id).collect();
        self.lan_pending_sources.retain(|id| !installed.contains(id));
        if self.lan_pending_sources.is_empty() {
            return 0;
        }
        let pending_set: std::collections::HashSet<i64> =
            self.lan_pending_sources.iter().copied().collect();
        let mut to_install = Vec::new();
        for ext in &self.repo_extensions {
            if ext.installed_code == 0
                && self.is_compatible_ext(ext)
                && ext.source_ids.iter().any(|id| pending_set.contains(id))
            {
                to_install.push(ext.clone());
            }
        }
        let mut started = 0usize;
        let mut covered = std::collections::HashSet::new();
        for ext in to_install {
            if self.begin_install(&ext) {
                let apk_url = Self::extension_apk_url(&ext);
                self.cmds.push(AppCmd::InstallExtension {
                    apk_url,
                    pkg_name: ext.pkg.clone(),
                });
                started += 1;
            }
            for &id in &ext.source_ids {
                covered.insert(id);
            }
        }
        if !covered.is_empty() {
            self.lan_pending_sources.retain(|id| !covered.contains(id));
        }
        started
    }

    /// Normal-mode LAN QR pairing dialog geometry: `(panel, qr_box, button)` in page coords.
    pub fn lan_qr_rects(&self) -> Option<(Rect, Rect, Rect)> {
        self.lan_qr.as_ref()?;
        let d = self.density;
        let (x0, ww) = self.question_window();
        let (top_safe, area_h) = self.question_area();
        let side = gp::DIALOG_SIDE_DP * d;
        let pad = gp::DIALOG_PAD_DP * d;
        let btn_pad = self.box_btn_pad_dp();
        let w = (ww - 2.0 * side).min(420.0 * d).max(260.0 * d);
        let qr_max = (w - 2.0 * pad).min(210.0 * d).max(120.0 * d);
        let title_h = 26.0 * d;
        let sub_h = 36.0 * d;
        let code_h = 44.0 * d;
        let btn_h = 40.0 * d;
        let overhead = gp::DIALOG_TOP_DP * d
            + title_h
            + 8.0 * d
            + sub_h
            + 12.0 * d
            + 12.0 * d
            + code_h
            + 14.0 * d
            + btn_h
            + btn_pad * d;
        let qr_side = qr_max.min((area_h - 16.0 * d - overhead).max(110.0 * d));
        let h = (overhead + qr_side).min(area_h - 8.0 * d);
        let px = x0 + (ww - w) * 0.5;
        let py = top_safe + ((area_h - h) * 0.5).max(0.0);
        let panel = Rect::new(px, py, w, h);
        let qr_y = py + gp::DIALOG_TOP_DP * d + title_h + 8.0 * d;
        let qr_box = Rect::new(px + (w - qr_side) * 0.5, qr_y, qr_side, qr_side);
        let button = Rect::new(
            px + btn_pad * d,
            py + h - btn_pad * d - btn_h,
            w - 2.0 * btn_pad * d,
            btn_h,
        );
        Some((panel, qr_box, button))
    }

    pub(crate) fn lan_qr_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let (panel, button) = if self.big_on() {
            let g = crate::ui::big_parts::lan_qr_geom(self.window_w(), self.height);
            (g.panel, g.button)
        } else {
            let Some((panel, _, button)) = self.lan_qr_rects() else { return };
            (panel, button)
        };
        if panel.contains(x, y) && !button.contains(x, y) {
            return;
        }
        self.close_lan_qr_receive(db);
    }

    /// Opens the animated offline QR backup modal (fountain-coded `.tachibk` stream).
    pub fn open_offline_qr_send(&mut self, db: &MangaDb, compact: bool) {
        let prev_fps = self.offline_qr.as_ref().map(|q| q.fps).unwrap_or(6);
        let prev_paused = self.offline_qr.as_ref().is_some_and(|q| q.paused);
        let (raw, stats) = match crate::backup::create_tachibk_bytes_with(db, false, &[], compact) {
            Ok(res) => res,
            Err(e) => {
                self.toast(format!("Failed to prepare offline QR backup: {e}"));
                return;
            }
        };
        let mut encoder = match QrFountainEncoder::new(&raw) {
            Ok(enc) => enc,
            Err(e) => {
                self.toast(format!("Failed to encode offline QR backup: {e}"));
                return;
            }
        };
        let (seq, qr_size, qr_modules) = match encoder.next_qr_matrix() {
            Ok(frame) => frame,
            Err(e) => {
                self.toast(format!("Failed to build QR frame: {e}"));
                return;
            }
        };
        self.offline_qr = Some(OfflineQrUiState {
            encoder,
            compact,
            paused: prev_paused,
            fps: prev_fps,
            accum_s: 0.0,
            seq,
            qr_size,
            qr_modules,
            title_count: stats.manga_count + stats.anime_count,
        });
        self.needs_redraw = true;
    }

    /// Advances the animated offline QR fountain stream at the active FPS.
    pub fn step_offline_qr(&mut self, dt: f32) {
        let Some(q) = self.offline_qr.as_mut() else { return };
        if q.paused {
            return;
        }
        let interval = 1.0 / (q.fps.max(1) as f32);
        q.accum_s += dt.max(0.0);
        if q.accum_s >= interval {
            q.accum_s %= interval;
            if let Ok((seq, size, dark)) = q.encoder.next_qr_matrix() {
                q.seq = seq;
                q.qr_size = size;
                q.qr_modules = dark;
                self.needs_redraw = true;
            }
        }
    }

    pub fn close_offline_qr(&mut self) {
        if self.offline_qr.take().is_some() {
            self.needs_redraw = true;
        }
    }

    /// Begins an offline QR restore by showing an immediate progress modal before running SQLite work.
    pub fn begin_offline_qr_restore(&mut self, raw: Vec<u8>) {
        self.offline_qr = None;
        let total_bytes = raw.len();
        self.offline_qr_restore = Some(OfflineQrRestoreUiState {
            phase: OfflineQrRestorePhase::Restoring { total_bytes },
            pending_bytes: Some(raw),
        });
        self.needs_redraw = true;
    }

    /// Executes the queued offline QR backup restore and transitions the modal to Done or Error.
    pub fn run_offline_qr_restore(&mut self, db: &mut MangaDb) {
        let raw = match self.offline_qr_restore.as_mut().and_then(|s| s.pending_bytes.take()) {
            Some(b) => b,
            None => return,
        };
        let to_private = crate::backup::backup_bytes_is_private(&raw);
        match self.restore_backup_bytes(db, &raw, to_private) {
            Ok(stats) => {
                if let Some(s) = self.offline_qr_restore.as_mut() {
                    s.phase = OfflineQrRestorePhase::Done {
                        manga: stats.manga_count,
                        anime: stats.anime_count,
                        repos: stats.repo_count,
                        categories: stats.category_count,
                        chapters: stats.chapter_count,
                    };
                }
            }
            Err(err) => {
                if let Some(s) = self.offline_qr_restore.as_mut() {
                    s.phase = OfflineQrRestorePhase::Error(err);
                }
            }
        }
        self.needs_redraw = true;
    }

    /// Restores a complete `.tachibk` payload reassembled by the camera multi-QR scanner immediately.
    pub fn on_offline_qr_received(&mut self, raw: &[u8], db: &mut MangaDb) {
        self.begin_offline_qr_restore(raw.to_vec());
        self.run_offline_qr_restore(db);
    }

    /// Geometry of the offline QR restore progress / completion dialog: `(panel, button)`.
    pub fn offline_qr_restore_rects(&self) -> Option<(Rect, Rect)> {
        self.offline_qr_restore.as_ref()?;
        let d = self.density;
        let (x0, ww) = self.question_window();
        let (top_safe, area_h) = self.question_area();
        let side = gp::DIALOG_SIDE_DP * d;
        let btn_pad = self.box_btn_pad_dp();
        let w = (ww - 2.0 * side).min(380.0 * d).max(260.0 * d);
        let btn_h = 40.0 * d;
        let h = (210.0 * d).min(area_h - 16.0 * d);
        let px = x0 + (ww - w) * 0.5;
        let py = top_safe + ((area_h - h) * 0.5).max(0.0);
        let panel = Rect::new(px, py, w, h);
        let button = Rect::new(
            px + btn_pad * d,
            py + h - btn_pad * d - btn_h,
            w - 2.0 * btn_pad * d,
            btn_h,
        );
        Some((panel, button))
    }

    pub fn close_offline_qr_restore(&mut self, db: &MangaDb) {
        let Some(prev) = self.offline_qr_restore.as_ref() else { return };
        if matches!(prev.phase, OfflineQrRestorePhase::Restoring { .. }) {
            return;
        }
        let open_library = matches!(prev.phase, OfflineQrRestorePhase::Done { .. });
        self.offline_qr_restore = None;
        if open_library {
            self.back_stack.clear();
            self.screen = Screen::Main(MainTab::Library);
            self.scroll_y = 0.0;
            self.reload_library_after_marks(db);
        }
        self.needs_redraw = true;
    }

    pub(crate) fn offline_qr_restore_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some((panel, button)) = self.offline_qr_restore_rects() else { return };
        if matches!(
            self.offline_qr_restore.as_ref().map(|s| &s.phase),
            Some(OfflineQrRestorePhase::Restoring { .. })
        ) {
            return;
        }
        if button.contains(x, y) || !panel.contains(x, y) {
            self.close_offline_qr_restore(db);
        }
    }

    /// Geometry of the animated offline QR backup modal in page coords.
    pub fn offline_qr_rects(&self) -> Option<OfflineQrRects> {
        self.offline_qr.as_ref()?;
        let d = self.density;
        let (x0, ww) = self.question_window();
        let (top_safe, area_h) = self.question_area();
        let side = gp::DIALOG_SIDE_DP * d;
        let pad = gp::DIALOG_PAD_DP * d;
        let btn_pad = self.box_btn_pad_dp();
        let w = (ww - 2.0 * side).min(420.0 * d).max(260.0 * d);
        let qr_max = (w - 2.0 * pad).min(300.0 * d).max(140.0 * d);
        let title_h = 26.0 * d;
        let info_h = 38.0 * d;
        let ctrl_h = 34.0 * d;
        let btn_h = 40.0 * d;
        let overhead = gp::DIALOG_TOP_DP * d
            + title_h
            + 8.0 * d
            + 10.0 * d
            + info_h
            + 10.0 * d
            + ctrl_h
            + 10.0 * d
            + btn_h
            + btn_pad * d;
        let qr_side = qr_max.min((area_h - 16.0 * d - overhead).max(120.0 * d));
        let h = (overhead + qr_side).min(area_h - 8.0 * d);
        let px = x0 + (ww - w) * 0.5;
        let py = top_safe + ((area_h - h) * 0.5).max(0.0);
        let panel = Rect::new(px, py, w, h);
        let qr_y = py + gp::DIALOG_TOP_DP * d + title_h + 8.0 * d;
        let qr_box = Rect::new(px + (w - qr_side) * 0.5, qr_y, qr_side, qr_side);
        let close_btn = Rect::new(
            px + btn_pad * d,
            py + h - btn_pad * d - btn_h,
            w - 2.0 * btn_pad * d,
            btn_h,
        );
        let ctrl_y = close_btn.y - 10.0 * d - ctrl_h;
        let gap = 8.0 * d;
        let ctrl_total_w = close_btn.w;
        let ctrl_w = ((ctrl_total_w - 2.0 * gap) / 3.0).max(40.0 * d);
        let mode_btn = Rect::new(close_btn.x, ctrl_y, ctrl_w, ctrl_h);
        let speed_btn = Rect::new(mode_btn.x + ctrl_w + gap, ctrl_y, ctrl_w, ctrl_h);
        let pause_btn = Rect::new(speed_btn.x + ctrl_w + gap, ctrl_y, ctrl_w, ctrl_h);
        Some(OfflineQrRects {
            panel,
            qr_box,
            mode_btn,
            speed_btn,
            pause_btn,
            close_btn,
        })
    }

    pub(crate) fn offline_qr_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some(r) = self.offline_qr_rects() else { return };
        if r.mode_btn.contains(x, y) {
            let next_compact = self.offline_qr.as_ref().is_none_or(|q| !q.compact);
            self.open_offline_qr_send(db, next_compact);
            return;
        }
        if r.speed_btn.contains(x, y) {
            if let Some(q) = self.offline_qr.as_mut() {
                q.fps = match q.fps {
                    6 => 10,
                    10 => 3,
                    _ => 6,
                };
                q.accum_s = 0.0;
                self.needs_redraw = true;
            }
            return;
        }
        if r.pause_btn.contains(x, y) {
            if let Some(q) = self.offline_qr.as_mut() {
                q.paused = !q.paused;
                q.accum_s = 0.0;
                self.needs_redraw = true;
            }
            return;
        }
        if r.close_btn.contains(x, y) {
            self.close_offline_qr();
        }
    }

    fn persist_installed_source_names(&self, db: &MangaDb) {
        for s in &self.sources {
            if s.id != 0
                && s.id != LOCAL_SOURCE_ID
                && !is_torrentio_source(s.id)
                && !s.name.trim().is_empty()
            {
                let _ = db.upsert_source_name(s.id, &s.name);
            }
        }
    }

    fn reconcile_synced_sources(
        &mut self,
        db: &MangaDb,
        extra_needed: &[i64],
        include_private: bool,
        ensure_official: bool,
        force_refresh_repos: bool,
    ) -> (usize, bool) {
        let installed_ids: std::collections::HashSet<i64> =
            self.sources.iter().map(|s| s.id).collect();
        let mut missing = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut push_missing = |sid: i64| {
            if sid != 0
                && sid != LOCAL_SOURCE_ID
                && !is_torrentio_source(sid)
                && !installed_ids.contains(&sid)
                && seen.insert(sid)
            {
                missing.push(sid);
            }
        };
        for &sid in extra_needed {
            push_missing(sid);
        }
        for sid in db.list_library_source_ids(include_private) {
            push_missing(sid);
        }

        let mut added_official = false;
        if !cfg!(feature = "appstore") && self.converted_extensions && (ensure_official || !missing.is_empty()) {
            let official = ui_setup::norm_repo_url(OFFICIAL_LIST);
            if !self
                .repos
                .iter()
                .any(|r| ui_setup::norm_repo_url(&r.url) == official)
            {
                let _ = db.add_repo(OFFICIAL_LIST, "Official Holo JS");
                added_official = true;
            }
            if (include_private || self.settings.show_nsfw_sources) && !missing.is_empty() {
                let adult = ui_setup::norm_repo_url(OFFICIAL_ADULT_LIST);
                if !self
                    .repos
                    .iter()
                    .any(|r| ui_setup::norm_repo_url(&r.url) == adult)
                {
                    let _ = db.add_repo(OFFICIAL_ADULT_LIST, "Official Holo JS (18+)");
                    added_official = true;
                }
            }
            if added_official {
                self.repos = db.list_repos().unwrap_or_default();
            }
        }

        let mut merged = Vec::new();
        let mut merged_seen = std::collections::HashSet::new();
        for sid in self.lan_pending_sources.iter().copied().chain(missing) {
            if !installed_ids.contains(&sid) && merged_seen.insert(sid) {
                merged.push(sid);
            }
        }
        self.lan_pending_sources = merged;

        let installing = self.try_install_lan_pending_sources();
        if !self.lan_pending_sources.is_empty() || force_refresh_repos || added_official {
            self.refresh_repo_lists(Self::repo_now(), true);
        }
        let guided_toast = self.maybe_report_pending_sources_done();
        (installing, guided_toast)
    }

    /// Prompts to add a compatible repo or lists unmatched sources once repo refreshes settle.
    pub fn maybe_report_pending_sources_done(&mut self) -> bool {
        if self.lan_pending_sources.is_empty() || self.any_repo_loading() {
            return false;
        }
        let installed: std::collections::HashSet<i64> =
            self.sources.iter().map(|s| s.id).collect();
        self.lan_pending_sources
            .retain(|id| !installed.contains(id));
        if self.lan_pending_sources.is_empty() {
            return false;
        }
        if !self.has_compatible_repo() {
            let msg = if self.hybrid_extensions {
                self.tr("Extensions needed — add a JS or APK repo to install them")
            } else if self.converted_extensions {
                self.tr("Extensions needed — add a JS repo to install them")
            } else {
                self.tr("Extensions needed — add an APK repo to install them")
            };
            self.toast_with(msg, ToastAction::ExtensionRepos);
            return true;
        }
        let mut names = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for &sid in &self.lan_pending_sources {
            if let Some(name) = self.backup_source_names.get(&sid) {
                let trimmed = name.trim();
                if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                    names.push(trimmed.to_string());
                }
            }
        }
        let msg = if !names.is_empty() && names.len() <= 3 {
            crate::i18n::interpolate(
                self.tr("Not in your repos: {names}"),
                &[("names", &names.join(", "))],
            )
        } else {
            crate::i18n::interpolate(
                self.tr("{n} sources not available in your repos"),
                &[("n", &self.lan_pending_sources.len().to_string())],
            )
        };
        self.toast_with(msg, ToastAction::ExtensionRepos);
        self.lan_pending_sources.clear();
        true
    }

    fn refresh_after_sync(&mut self, db: &MangaDb) {
        self.categories = db.list_categories().unwrap_or_default();
        self.repos = db.list_repos().unwrap_or_default();
        self.backup_source_names = db.list_source_names();
        self.reload_library_after_marks(db);
        if self.private_unlocked {
            self.reload_private_library(db);
        }
        self.private_count = db.count_private_library(self.kind());
        self.reload_history(db, self.kind());
        if let Some(m) = self.detail_manga.as_ref() {
            self.detail_chapters = db.list_chapters(m.id).unwrap_or_default();
            self.detail_manga = db.get_manga_by_id(m.id).unwrap_or_else(|_| self.detail_manga.clone());
        }
        if self.screen == Screen::SettingsSub(SettingsSection::DiySync) {
            self.save_settings_if_changed(db);
        }
    }

    pub fn set_cache_pool_mb(&mut self, mb: u32, db: &MangaDb) {
        self.settings.cache_pool_mb = mb;
        let _ = db.save_settings(&self.settings);
        self.cmds.push(AppCmd::UpdateCachePolicy {
            pool_mb: self.settings.cache_pool_mb,
            ttl_days: self.settings.cache_ttl_days,
        });
        self.needs_redraw = true;
    }

    pub fn cycle_cache_pool_mb(&mut self, db: &MangaDb) {
        let cur = CACHE_POOL_MB_CHOICES
            .iter()
            .position(|&m| m == self.settings.cache_pool_mb)
            .unwrap_or(1);
        let next = CACHE_POOL_MB_CHOICES[(cur + 1) % CACHE_POOL_MB_CHOICES.len()];
        self.set_cache_pool_mb(next, db);
    }

    pub fn set_cache_ttl_days(&mut self, days: u32, db: &MangaDb) {
        self.settings.cache_ttl_days = days;
        let _ = db.save_settings(&self.settings);
        self.cmds.push(AppCmd::UpdateCachePolicy {
            pool_mb: self.settings.cache_pool_mb,
            ttl_days: self.settings.cache_ttl_days,
        });
        self.needs_redraw = true;
    }

    pub fn cycle_cache_ttl_days(&mut self, db: &MangaDb) {
        let cur = CACHE_TTL_DAYS_CHOICES
            .iter()
            .position(|&d| d == self.settings.cache_ttl_days)
            .unwrap_or(2);
        let next = CACHE_TTL_DAYS_CHOICES[(cur + 1) % CACHE_TTL_DAYS_CHOICES.len()];
        self.set_cache_ttl_days(next, db);
    }

    pub fn emit_lan_cache_config(&mut self, set_key: Option<Secret>) {
        self.cmds.push(AppCmd::ConfigureLanCache {
            share: self.settings.lan_cache_share,
            reuse: self.settings.lan_cache_use,
            manual_peer: self.settings.lan_cache_peer.clone(),
            incognito: self.settings.incognito_mode,
            set_key,
            cloud_cache: self.settings.cloud_cache_enabled,
            sync_url: self.settings.sync_url.clone(),
        });
    }

    /// Updates live cache pool usage, LAN cache peer/hit status, and E2EE cloud cache status reported by the host.
    pub fn on_cache_status(
        &mut self,
        used_bytes: u64,
        files: usize,
        lan_key_set: bool,
        lan: LanCacheStatus,
        cloud: CloudCacheStatus,
    ) {
        let gained_peer = lan.peer_names.iter().any(|p| !self.lan_cache_peers.contains(p));
        self.cache_pool_used_bytes = used_bytes;
        self.cache_pool_files = files;
        self.lan_cache_key_set = lan_key_set;
        self.lan_cache_sharing = lan.sharing;
        self.lan_cache_listen_addr = lan.listen_addr;
        self.lan_cache_peers = lan.peer_names;
        self.lan_cache_hits_served = lan.hits_served;
        self.lan_cache_bytes_served = lan.bytes_served;
        self.lan_cache_hits_reused = lan.hits_reused;
        self.lan_cache_bytes_reused = lan.bytes_reused;
        self.cloud_cache_ready = cloud.ready;
        self.cloud_cache_unsupported = cloud.unsupported;
        self.cloud_cache_hits = cloud.hits;
        self.cloud_cache_uploads = cloud.uploads;
        self.cloud_cache_bytes_fetched = cloud.bytes_fetched;
        self.cloud_cache_bytes_uploaded = cloud.bytes_uploaded;
        // When a LAN peer comes online (including right after cold start), clear failed covers
        // and mark any still-in-flight covers to retry without backoff if their remote fetch fails.
        if gained_peer {
            self.lan_retry_inflight_covers.extend(self.requested_covers.iter().cloned());
            self.clear_cover_failures();
        }
        self.needs_redraw = true;
    }

    pub fn lan_cache_has_key(&self) -> bool {
        self.sync_passphrase_set || self.lan_cache_key_set
    }

    pub fn lan_cache_summary(&self) -> String {
        if self.settings.incognito_mode {
            return self.tr("Paused in Incognito").into();
        }
        if !self.settings.lan_cache_share
            && !self.settings.lan_cache_use
            && !self.settings.cloud_cache_enabled
        {
            return self.tr("Off").into();
        }
        let mut parts = Vec::new();
        if self.settings.lan_cache_share || self.settings.lan_cache_use {
            if !self.lan_cache_has_key() {
                if !self.settings.cloud_cache_enabled {
                    return self.tr("Set Sync or LAN cache key").into();
                }
            } else {
                if self.lan_cache_sharing && !self.lan_cache_listen_addr.is_empty() {
                    parts.push(format!("Sharing {}", self.lan_cache_listen_addr));
                } else if self.settings.lan_cache_share {
                    parts.push(self.tr("Sharing").into());
                }
                if !self.lan_cache_peers.is_empty() {
                    parts.push(format!("{} LAN peer(s)", self.lan_cache_peers.len()));
                } else if self.settings.lan_cache_use && parts.is_empty() {
                    parts.push(self.tr("Listening on LAN").into());
                }
                if self.lan_cache_hits_reused > 0 {
                    parts.push(format!(
                        "{} reused ({})",
                        self.lan_cache_hits_reused,
                        crate::disk_cache::format_bytes(self.lan_cache_bytes_reused)
                    ));
                }
            }
        }
        if self.settings.cloud_cache_enabled {
            if self.cloud_cache_hits > 0 {
                parts.push(format!(
                    "Cloud {} hits ({})",
                    self.cloud_cache_hits,
                    crate::disk_cache::format_bytes(self.cloud_cache_bytes_fetched)
                ));
            } else if self.cloud_cache_ready {
                parts.push(self.tr("Cloud E2EE ready").into());
            } else if self.cloud_cache_unsupported {
                parts.push(self.tr("Cloud cache not configured on server").into());
            } else {
                parts.push(self.tr("Cloud cache needs DIY Sync").into());
            }
        }
        if parts.is_empty() {
            return self.tr("Set Sync or LAN cache key").into();
        }
        parts.join(" · ")
    }

    pub fn lan_cache_rows(&self) -> Vec<(String, String, RowEnd)> {
        let s = &self.settings;
        let share_note = if s.incognito_mode {
            self.tr("Paused in Incognito").into()
        } else if self.lan_cache_sharing && !self.lan_cache_listen_addr.is_empty() {
            if self.lan_cache_hits_served > 0 {
                format!(
                    "{} · {} served ({})",
                    self.lan_cache_listen_addr,
                    self.lan_cache_hits_served,
                    crate::disk_cache::format_bytes(self.lan_cache_bytes_served)
                )
            } else {
                format!("{} · LAN only", self.lan_cache_listen_addr)
            }
        } else if s.lan_cache_share && !self.lan_cache_has_key() {
            self.tr("Needs Sync passphrase or LAN key below").into()
        } else {
            self.tr("Serve cached covers, pages & downloads on Wi-Fi").into()
        };

        let reuse_note = if s.incognito_mode {
            self.tr("Paused in Incognito").into()
        } else if !self.lan_cache_peers.is_empty() {
            self.lan_cache_peers.join(", ")
        } else if !self.lan_cache_has_key() {
            self.tr("Needs Sync passphrase or LAN key below").into()
        } else {
            self.tr("Stays on local network only (never uses Cloudflare)").into()
        };

        let key_note = if self.sync_passphrase_set {
            self.tr("Using DIY sync passphrase automatically").into()
        } else if self.lan_cache_key_set {
            self.tr("Standalone LAN key set").into()
        } else {
            self.tr("Not set (tap to set a LAN key)").into()
        };

        let peer_note = if s.lan_cache_peer.trim().is_empty() {
            self.tr("Auto-discover on Wi-Fi (optional manual IP for Tailscale)").into()
        } else {
            s.lan_cache_peer.trim().to_string()
        };

        let stats_note = if self.lan_cache_hits_reused > 0 || self.lan_cache_hits_served > 0 {
            format!(
                "Reused {} ({}) · Served {} ({})",
                self.lan_cache_hits_reused,
                crate::disk_cache::format_bytes(self.lan_cache_bytes_reused),
                self.lan_cache_hits_served,
                crate::disk_cache::format_bytes(self.lan_cache_bytes_served),
            )
        } else {
            self.tr("Probe LAN devices and update stats").into()
        };

        let cloud_note = if s.incognito_mode {
            self.tr("Paused in Incognito").into()
        } else if !s.cloud_cache_enabled {
            self.tr("E2EE covers & pages via your sync server's S3 / R2 bucket").into()
        } else if s.sync_url.trim().is_empty() || !self.sync_passphrase_set {
            self.tr("Needs DIY Cloud Sync URL & passphrase").into()
        } else if self.cloud_cache_unsupported {
            self.tr("Sync server has no S3 / R2 bucket configured").into()
        } else if self.cloud_cache_hits > 0 || self.cloud_cache_uploads > 0 {
            format!(
                "E2EE active · {} hits ({}) · {} up ({})",
                self.cloud_cache_hits,
                crate::disk_cache::format_bytes(self.cloud_cache_bytes_fetched),
                self.cloud_cache_uploads,
                crate::disk_cache::format_bytes(self.cloud_cache_bytes_uploaded),
            )
        } else if self.cloud_cache_ready {
            self.tr("Ready · Zero-knowledge E2EE via sync server").into()
        } else {
            self.tr("Waiting for sync server").into()
        };

        vec![
            (
                self.tr("Share cache on LAN").into(),
                share_note,
                RowEnd::Toggle(s.lan_cache_share),
            ),
            (
                self.tr("Reuse cache from LAN peers").into(),
                reuse_note,
                RowEnd::Toggle(s.lan_cache_use),
            ),
            (
                self.tr("LAN cache key").into(),
                key_note,
                RowEnd::Action(""),
            ),
            (
                self.tr("Manual LAN / Tailscale peer").into(),
                peer_note,
                RowEnd::Action(""),
            ),
            (
                self.tr("Scan LAN peers").into(),
                stats_note,
                RowEnd::Action("Scan"),
            ),
            (
                self.tr("Encrypted cloud cache (S3 / R2)").into(),
                cloud_note,
                RowEnd::Toggle(s.cloud_cache_enabled),
            ),
        ]
    }

    pub fn on_lan_cache_row(&mut self, idx: usize, db: &MangaDb) {
        match idx {
            LAN_CACHE_SHARE_ROW => {
                self.settings.lan_cache_share = !self.settings.lan_cache_share;
                let _ = db.save_settings(&self.settings);
                self.emit_lan_cache_config(None);
                if self.settings.lan_cache_share && !self.lan_cache_has_key() {
                    self.toast(self.tr("Set a Sync passphrase or LAN cache key to start sharing"));
                }
            }
            LAN_CACHE_REUSE_ROW => {
                self.settings.lan_cache_use = !self.settings.lan_cache_use;
                let _ = db.save_settings(&self.settings);
                self.emit_lan_cache_config(None);
            }
            LAN_CACHE_KEY_ROW => {
                self.cmds.push(AppCmd::ShowTextPrompt {
                    kind: PROMPT_LAN_CACHE_KEY,
                    title: self.tr("LAN cache key").into(),
                    hint: if self.sync_passphrase_set {
                        self.tr("Optional — already using your DIY sync passphrase").into()
                    } else {
                        self.tr("Same key on your devices (at least 6 characters)").into()
                    },
                    initial: String::new(),
                });
            }
            LAN_CACHE_PEER_ROW => {
                self.cmds.push(AppCmd::ShowTextPrompt {
                    kind: PROMPT_LAN_CACHE_PEER,
                    title: self.tr("Manual LAN / Tailscale peer").into(),
                    hint: "192.168.1.10:48221 or 100.64.x.x:48221".into(),
                    initial: self.settings.lan_cache_peer.clone(),
                });
            }
            LAN_CACHE_REFRESH_ROW => {
                self.cmds.push(AppCmd::RefreshCacheStatus);
                self.toast(self.tr("Scanning local network for peers..."));
            }
            LAN_CACHE_CLOUD_ROW => {
                self.settings.cloud_cache_enabled = !self.settings.cloud_cache_enabled;
                let _ = db.save_settings(&self.settings);
                self.emit_lan_cache_config(None);
                if self.settings.cloud_cache_enabled
                    && (self.settings.sync_url.trim().is_empty() || !self.sync_passphrase_set)
                {
                    self.toast(self.tr("Configure DIY Cloud Sync URL & passphrase to use encrypted cloud cache"));
                }
            }
            _ => {}
        }
    }

    pub fn on_lan_cache_prompt(&mut self, kind: i32, raw_text: String, db: &MangaDb) {
        let trimmed = raw_text.trim().to_string();
        match kind {
            PROMPT_LAN_CACHE_KEY => {
                if !trimmed.is_empty() && trimmed.chars().count() < MIN_LAN_CACHE_KEY_LEN {
                    self.toast(self.tr("LAN cache key must be at least 6 characters"));
                    return;
                }
                self.lan_cache_key_set = !trimmed.is_empty();
                self.emit_lan_cache_config(Some(Secret(trimmed)));
                if self.lan_cache_key_set {
                    self.toast(self.tr("LAN cache key saved"));
                } else {
                    self.toast(self.tr("Standalone LAN cache key cleared"));
                }
            }
            PROMPT_LAN_CACHE_PEER => {
                if trimmed.is_empty() {
                    self.settings.lan_cache_peer.clear();
                    let _ = db.save_settings(&self.settings);
                    self.emit_lan_cache_config(None);
                    self.toast(self.tr("Manual LAN peer cleared (auto-discovery active)"));
                    return;
                }
                match parse_lan_peer_addr(&trimmed) {
                    Ok(addr) => {
                        self.settings.lan_cache_peer = addr.to_string();
                        let _ = db.save_settings(&self.settings);
                        self.emit_lan_cache_config(None);
                        self.cmds.push(AppCmd::RefreshCacheStatus);
                        self.toast(format!("LAN peer set to {addr}"));
                    }
                    Err(msg) => {
                        self.toast(msg);
                    }
                }
            }
            _ => {}
        }
    }
}
