//! Settings and event handling for optional DIY E2EE sync (`holo-sync`).

use holo_sync_client::{Event, Job, SyncConfig, SyncSecret, crypto::MIN_PASSPHRASE_LEN};

use crate::db::MangaDb;
use crate::ui::{
    AppCmd, AppState, PROMPT_SYNC_ACCESS_KEY, PROMPT_SYNC_PASSPHRASE, PROMPT_SYNC_URL, RowEnd,
    Screen, SettingsSection,
};

pub const SYNC_URL_ROW: usize = 0;
pub const SYNC_PASSPHRASE_ROW: usize = 1;
pub const SYNC_ACCESS_KEY_ROW: usize = 2;
pub const SYNC_PRIVATE_ROW: usize = 3;
pub const SYNC_AUTO_ROW: usize = 4;
pub const SYNC_CHECK_ROW: usize = 5;
pub const SYNC_NOW_ROW: usize = 6;
pub const SYNC_RESTORE_ROW: usize = 7;
pub const SYNC_ROW_COUNT: usize = 8;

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
        let pkgs: Vec<String> = self
            .sources
            .iter()
            .filter(|s| !s.pkg_name.is_empty())
            .map(|s| s.pkg_name.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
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

                        if report.titles_touched > 0
                            || report.deltas_applied > 0
                            || report.repos_added > 0
                            || report.history_touched > 0
                            || is_restore
                        {
                            self.refresh_after_sync(db);
                        }
                        if follow_up_snapshot && !self.sync_seed_tried {
                            self.sync_seed_tried = true;
                            self.trigger_sync(db, manual, true);
                            return;
                        }
                        self.sync_seed_tried = false;
                        if is_restore {
                            self.toast(format!(
                                "Restored {} titles and {} reading entries",
                                report.titles_touched, report.history_touched
                            ));
                        } else if manual {
                            if report.titles_touched > 0 || report.history_touched > 0 {
                                self.toast(format!(
                                    "Synced ({} titles, {} updates)",
                                    report.titles_touched, report.history_touched
                                ));
                            } else {
                                self.toast(self.tr("Synced with server"));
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
        }
    }

    fn refresh_after_sync(&mut self, db: &MangaDb) {
        self.categories = db.list_categories().unwrap_or_default();
        self.repos = db.list_repos().unwrap_or_default();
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
}
