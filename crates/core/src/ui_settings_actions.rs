//! Settings row dispatch, player/upscaler settings, app self-update flow, and prompt results.

use super::*;

impl AppState {
    /// The desktop's labelled sidebar (the app's name, then each tab's icon and name), for
    /// windows wide enough to spare it; narrower ones get the phone's icon rail.
    /// A tap on row `idx` of the player settings.
    pub fn player_settings_tap(&mut self, idx: usize, db: &MangaDb) {
        match idx {
            0 => {
                const Q: [&str; 5] = ["", "1080p", "720p", "480p", "360p"];
                let cur = Q.iter().position(|q| *q == self.settings.player_quality).unwrap_or(0);
                self.settings.player_quality = Q[(cur + 1) % Q.len()].to_string();
            }
            1 => {
                const S: [i32; 5] = [5, 10, 15, 20, 30];
                let cur = S.iter().position(|v| *v == self.settings.player_skip_s).unwrap_or(1);
                self.settings.player_skip_s = S[(cur + 1) % S.len()];
            }
            2 => {
                const W: [i32; 5] = [80, 85, 90, 95, 100];
                let cur = W.iter().position(|v| *v == self.settings.player_watched_pct).unwrap_or(2);
                self.settings.player_watched_pct = W[(cur + 1) % W.len()];
            }
            3 => self.settings.player_subs_on = !self.settings.player_subs_on,
            4 => self.cycle_player_upscaler(db),
            5 => {
                self.settings.player_smooth = match self.settings.player_smooth {
                    0 => 2,
                    n @ 2..=4 => n + 1,
                    _ => 0,
                }
            }
            i if i == self.player_hdr_row() && self.desktop && self.rtx_hdr => self.toggle_rtx_hdr(db),
            i if Some(i) == self.player_one_hand_row() => {
                self.settings.player_one_hand = self.settings.player_one_hand.next();
            }
            i if i == self.player_autoplay_row() => {
                self.settings.player_autoplay_next = !self.settings.player_autoplay_next;
            }
            _ => return,
        }
        let _ = db.save_settings(&self.settings);
    }

    /// RTX HDR on or off. Turning it on without NVIDIA's files opens Add-ons instead.
    pub(crate) fn toggle_rtx_hdr(&mut self, db: &MangaDb) {
        if !self.settings.player_rtx_hdr
            && let Some(a) = self.feature_blocked(Feature::RtxHdr)
        {
            self.needs_addon(a, db);
            return;
        }
        self.settings.player_rtx_hdr = !self.settings.player_rtx_hdr;
        let _ = db.save_settings(&self.settings);
    }

    /// Desktop: where sharpening runs, as (short value, sentence).
    pub fn sharpen_where(&self) -> (String, String) {
        match self.sharpen_device.as_deref() {
            None => ("Graphics card".into(), String::new()),
            Some("") => ("None".into(), "No graphics card found, so pages aren't sharpened".into()),
            Some(card) => ("GPU".into(), format!("On the graphics card: {card}")),
        }
    }

    /// Whether videos play in HDR made by NVIDIA RTX Video HDR.
    pub fn rtx_hdr_on(&self) -> bool {
        self.desktop && self.rtx_hdr && self.settings.player_rtx_hdr
    }

    /// What the HDR row says when it cannot work as it stands: what it still needs.
    pub fn rtx_hdr_note(&self) -> String {
        let place = if cfg!(windows) { "Windows' display settings" } else { "the display settings" };
        if let Some(note) = self.feature_note(Feature::RtxHdr) {
            note
        } else if self.hdr_screen == Some(false) {
            format!("This screen isn't showing HDR now: turn on HDR in {place}")
        } else {
            String::new()
        }
    }

    /// Whether pages are sharpened by NVIDIA RTX.
    pub fn sharpen_with_rtx(&self) -> bool {
        self.desktop && self.rtx_pages && self.settings.sharpen_rtx
    }

    /// Whether pages are sharpened by Apple's VideoToolbox AI super-resolution.
    pub fn sharpen_with_apple(&self) -> bool {
        self.apple_ai_pages && self.settings.sharpen_apple
    }

    /// The page upscaler's short name.
    pub fn page_upscaler_name(&self) -> &'static str {
        if self.sharpen_with_rtx() {
            "NVIDIA RTX"
        } else if self.sharpen_with_apple() {
            "Apple AI"
        } else if self.settings.npu_model_realesrgan {
            "Real-ESRGAN"
        } else {
            "XLSR"
        }
    }

    /// Sets the page upscaler by its short name ("XLSR", "Real-ESRGAN", "NVIDIA RTX" or "Apple AI"),
    /// saves it and says which one it is.
    pub(crate) fn set_page_upscaler(&mut self, name: &str, db: &MangaDb) {
        let s = &mut self.settings;
        match name {
            "NVIDIA RTX" => (s.sharpen_rtx, s.sharpen_apple) = (true, false),
            "Apple AI" => (s.sharpen_apple, s.sharpen_rtx) = (true, false),
            "Real-ESRGAN" => (s.sharpen_rtx, s.sharpen_apple, s.npu_model_realesrgan) = (false, false, true),
            _ => (s.sharpen_rtx, s.sharpen_apple, s.npu_model_realesrgan) = (false, false, false),
        }
        let _ = db.save_settings(&self.settings);
        self.toast(match self.page_upscaler_name() {
            "NVIDIA RTX" => "Model: NVIDIA RTX Video Super Resolution",
            "Apple AI" => "Model: Apple AI Super Resolution",
            "Real-ESRGAN" => "Model: Real-ESRGAN General x4v3",
            _ => "Model: XLSR 4x",
        });
    }

    /// The next page upscaler: XLSR, Real-ESRGAN, and NVIDIA RTX / Apple AI where supported.
    /// Stepping steps over a greyed NVIDIA RTX; it never opens Add-ons.
    pub fn cycle_page_upscaler(&mut self, db: &MangaDb) {
        let mut all = vec!["XLSR", "Real-ESRGAN"];
        if self.desktop && self.rtx_pages && self.feature_blocked(Feature::RtxPages).is_none() {
            all.push("NVIDIA RTX");
        }
        if self.apple_ai_pages {
            all.push("Apple AI");
        }
        let cur = all.iter().position(|n| *n == self.page_upscaler_name()).unwrap_or(0);
        self.set_page_upscaler(all[(cur + 1) % all.len()], db);
    }

    /// The player settings' next upscaler. The desktop has no Snapdragon GSR. A greyed NVIDIA RTX
    /// (its files missing) is stepped over; stepping never opens Add-ons.
    /// Whether this device has the video upscaler `key`.
    pub(crate) fn upscaler_offered(&self, key: &str) -> bool {
        let phone_shaders = !self.platform_lacks.contains(&Lacks::PhoneVideoShaders);
        let wgpu_shaders = !self.platform_lacks.contains(&Lacks::WgpuVideoShaders);
        match key {
            "anime4k" => phone_shaders && wgpu_shaders,
            "nis" => wgpu_shaders,
            "gsr" => !self.desktop && phone_shaders,
            "rtx" => self.desktop && self.rtx_video,
            "metalfx" => self.metalfx,
            "apple_ai" => self.apple_ai_video,
            _ => true,
        }
    }

    pub fn cycle_player_upscaler(&mut self, _db: &MangaDb) {
        let all: Vec<&str> = crate::model::PLAYER_UPSCALERS
            .iter()
            .map(|(k, _)| *k)
            .filter(|k| self.upscaler_offered(k))
            .filter(|k| Self::upscaler_feature(k).and_then(|f| self.feature_blocked(f)).is_none())
            .collect();
        if all.is_empty() {
            return;
        }
        let cur = all.iter().position(|k| *k == self.settings.player_upscaler);
        // When the current one is not in the list (RTX gone), start from the first.
        let next = all[cur.map_or(0, |c| (c + 1) % all.len())];
        self.settings.player_upscaler = next.to_string();
    }

    /// What to call the device in the app's words.
    pub fn device_word(&self) -> &'static str {
        if self.desktop { "computer" } else { "phone" }
    }

    /// A tap on row `idx` of settings page `sec`: opens its list, flips it, or does what it says.
    /// A section's own page and the wide Settings page both come here.
    pub(crate) fn settings_row_tap(&mut self, sec: SettingsSection, idx: usize, db: &MangaDb) {
    // The rows the platform leaves out shift the rest up: the row tapped is the one that is listed.
    let idx = self.listed_row_to_real(sec, idx);
    if self.settings_row_choice(sec, idx) {
        return;
    }
    match sec {
        // A computer sizes its cards to the window, so the phone's column count isn't offered.
        SettingsSection::Appearance => match self.appearance_rows().get(idx) {
            Some(AppearanceRow::Language) => unreachable!("handled by settings_row_choice"),
            Some(AppearanceRow::Display) => {
                self.settings.library_display = match self.settings.library_display {
                    LibraryDisplay::CompactGrid => LibraryDisplay::ComfortableGrid,
                    LibraryDisplay::ComfortableGrid => LibraryDisplay::List,
                    LibraryDisplay::List => LibraryDisplay::CompactGrid,
                };
                let _ = db.save_settings(&self.settings);
            }
            Some(AppearanceRow::Columns) => {
                self.settings.library_columns = match self.settings.library_columns {
                    2 => 3,
                    3 => 4,
                    _ => 2,
                };
                let _ = db.save_settings(&self.settings);
            }
            Some(AppearanceRow::Badges) => {
                self.settings.show_unread_badges = !self.settings.show_unread_badges;
                let _ = db.save_settings(&self.settings);
            }
            Some(AppearanceRow::Size) => self.cycle_ui_scale(db),
            Some(AppearanceRow::BigScreen) => self.set_big_screen(!self.big.on, true, db),
            None => {}
        },
        SettingsSection::Library => match idx {
            0 => {
                self.categories = db.list_categories().unwrap_or_default();
                self.push_screen(Screen::Categories);
            }
            1 => {
                let cur = LibrarySort::ALL
                    .iter()
                    .position(|&s| s == self.settings.library_sort)
                    .unwrap_or(0);
                self.settings.library_sort = LibrarySort::ALL[(cur + 1) % LibrarySort::ALL.len()];
                let _ = db.save_settings(&self.settings);
            }
            2 => {
                self.settings.library_sort_asc = !self.settings.library_sort_asc;
                let _ = db.save_settings(&self.settings);
            }
            3 => {
                self.settings.show_category_tabs = !self.settings.show_category_tabs;
                let _ = db.save_settings(&self.settings);
            }
            4 => {
                self.settings.update_skip_completed = !self.settings.update_skip_completed;
                let _ = db.save_settings(&self.settings);
            }
            5 => {
                self.settings.update_skip_not_started = !self.settings.update_skip_not_started;
                let _ = db.save_settings(&self.settings);
            }
            6 => {
                self.settings.update_skip_unread = !self.settings.update_skip_unread;
                let _ = db.save_settings(&self.settings);
            }
            7 => self.cycle_auto_update(db),
            8 if !self.desktop => {
                self.settings.auto_update_wifi_only = !self.settings.auto_update_wifi_only;
                let _ = db.save_settings(&self.settings);
                self.announce_auto_update();
            }
            9 if !self.desktop => {
                self.settings.auto_update_charging = !self.settings.auto_update_charging;
                let _ = db.save_settings(&self.settings);
                self.announce_auto_update();
            }
            10 if !self.desktop => {
                self.settings.secure_dns_mode = (self.settings.secure_dns_mode + 1) % 3;
                let _ = db.save_settings(&self.settings);
                self.announce_secure_dns();
            }
            11 if !self.desktop => {
                self.settings.secure_dns_provider = (self.settings.secure_dns_provider + 1) % 3;
                let _ = db.save_settings(&self.settings);
                self.announce_secure_dns();
            }
            12 if !self.desktop && self.live_updates_supported => {
                self.cmds.push(AppCmd::OpenLiveUpdateSettings);
            }
            _ => {}
        },
        SettingsSection::Reader => match idx {
            0 => {
                self.settings.default_reader_mode = self.settings.default_reader_mode.next();
                let _ = db.save_settings(&self.settings);
            }
            1 => {
                self.settings.auto_dual_page = !self.settings.auto_dual_page;
                let _ = db.save_settings(&self.settings);
                self.toast(if self.settings.auto_dual_page {
                    self.tr("Two pages side by side on a wide screen")
                } else {
                    self.tr("One page at a time")
                });
            }
            2 => {
                self.settings.keep_screen_on = !self.settings.keep_screen_on;
                let _ = db.save_settings(&self.settings);
            }
            3 => {
                self.toggle_npu_upscale(db);
            }
            4 => self.cycle_page_upscaler(db),
            5 if self.desktop => {
                let t = self.sharpen_where().1;
                self.toast(if t.is_empty() { self.tr("Not checked yet").to_string() } else { t })
            }
            5 => {
                // The files are managed on the Add-ons page: downloading, cancelling, deleting.
                if self.npu_ready {
                    self.toast(self.tr("AI chip ready: {status}").replace("{status}", &self.npu_status_text));
                } else if self.addon_usable(Addon::QualcommAi) {
                    self.open_addons();
                } else {
                    self.toast(self.npu_status_text.clone());
                }
            }
            7 => {
                self.settings.download_sharpen = !self.settings.download_sharpen;
                let _ = db.save_settings(&self.settings);
                self.toast(if self.settings.download_sharpen {
                    "New downloads will be sharpened and saved at 2x"
                } else {
                    "Downloads are saved as they are"
                });
            }
            6 => {
                self.settings.auto_webtoon = !self.settings.auto_webtoon;
                let _ = db.save_settings(&self.settings);
                self.toast(if self.settings.auto_webtoon {
                    "Webtoons open in webtoon mode"
                } else {
                    "Webtoon detection off"
                });
            }
            _ => {}
        },
        SettingsSection::Browse => match idx {
            0 => self.open_extension_repos(),
            1 => {
                self.settings.show_nsfw_sources = !self.settings.show_nsfw_sources;
                let _ = db.save_settings(&self.settings);
            }
            2 => {
                self.open_language_picker();
            }
            3 => {
                self.cmds.push(AppCmd::ReloadExtensions);
                #[cfg(feature = "appstore")]
                self.toast(self.tr("Reloading extensions..."));
                #[cfg(not(feature = "appstore"))]
                self.toast(self.tr("Reloading Mihon extensions..."));
            }
            4 => {
                self.settings.third_party_metadata = !self.settings.third_party_metadata;
                if !self.settings.third_party_metadata {
                    self.detail_meta = None;
                    self.detail_meta_key = None;
                    self.title_info_modal = None;
                }
                let _ = db.save_settings(&self.settings);
            }
            5 => {
                self.settings.third_party_airing = !self.settings.third_party_airing;
                let _ = db.save_settings(&self.settings);
                self.sync_airing_alerts(db);
            }
            6 => {
                self.settings.third_party_discovery = !self.settings.third_party_discovery;
                let _ = db.save_settings(&self.settings);
            }
            7 if self.settings.third_party_airing => {
                let idx = AIRING_ALERT_MINS.iter().position(|&m| m == self.settings.airing_alert_mins).unwrap_or(2);
                self.settings.airing_alert_mins = AIRING_ALERT_MINS[(idx + 1) % AIRING_ALERT_MINS.len()];
                let _ = db.save_settings(&self.settings);
                self.sync_airing_alerts(db);
            }
            _ => {}
        },
        SettingsSection::Translation => self.on_translation_row(idx, db),
        SettingsSection::Tracking => self.on_tracking_row(idx, db),
        SettingsSection::AiService => self.on_ai_service_row(idx, db),
        SettingsSection::Torrentio => self.on_torrentio_row(idx, db),
        SettingsSection::Extension => self.on_ext_setting_row(idx),
        SettingsSection::DiySync => self.on_sync_row(idx, db),
        SettingsSection::LanTransfer => self.on_lan_transfer_row(idx, db),
        SettingsSection::DataStorage => match DataRow::from_index(idx) {
            Some(DataRow::CreateBackup) => self.cmds.push(AppCmd::PickBackupToCreate { is_private: false }),
            Some(DataRow::PrivateBackup) => self.ask_to_create_private_backup(db),
            Some(DataRow::RestoreBackup) => self.cmds.push(AppCmd::PickBackupToRestore { preset_private: false }),
            Some(DataRow::AutoBackup) => self.cycle_auto_backup(db),
            Some(DataRow::BackupFolder) => self.cmds.push(AppCmd::PickAutoBackupFolder),
            Some(DataRow::BackupKeep) => self.cycle_auto_backup_keep(db),
            Some(DataRow::LocalFolder) => self.cmds.push(AppCmd::PickLocalFolder),
            Some(DataRow::ClearCovers) => {
                self.requested_covers.clear();
                self.cover_failures.clear();
                self.unplaced_covers.clear();
                self.cover_prefetch_queue.clear();
                self.cover_prefetch_inflight.clear();
                self.cover_wanted_visible.clear();
                self.pending_source_covers.clear();
                self.cache_pool_used_bytes = 0;
                self.cache_pool_files = 0;
                self.cmds.push(AppCmd::ClearCoverCache);
                self.toast(self.tr("Cover cache cleared"));
            }
            Some(DataRow::CacheLimit) => self.cycle_cache_pool_mb(db),
            Some(DataRow::CacheTtl) => self.cycle_cache_ttl_days(db),
            Some(DataRow::ClearHistory) => self.clear_history_asked(db, true),
            Some(DataRow::ClearDownloads) => self.clear_downloads_asked(db),
            Some(DataRow::DiySync) => {
                self.push_screen(Screen::SettingsSub(SettingsSection::DiySync));
                self.cmds.push(AppCmd::RefreshCacheStatus);
                if self.can_host_server {
                    self.cmds.push(AppCmd::DesktopServer(DesktopServerCmd::Probe));
                }
                self.maybe_auto_verify_sync(db);
            }
            Some(DataRow::LanTransfer) => self.push_screen(Screen::SettingsSub(SettingsSection::LanTransfer)),
            Some(DataRow::ClearPrivate) => {
                if self.private_count == 0 {
                    self.clear_private_armed = false;
                    self.toast(self.tr("Private Library is already empty"));
                } else if !self.clear_private_armed {
                    self.clear_private_armed = true;
                    self.toast(format!(
                        "{} Clear private library again to remove {} private titles",
                        self.click_word(),
                        self.private_count
                    ));
                } else {
                    self.clear_private_armed = false;
                    if self.private_unlocked {
                        self.apply_clear_private_library(db);
                    } else {
                        self.request_private_unlock(PendingPrivateAction::ClearPrivateLibrary);
                    }
                }
            }
            _ => {}
        },
        SettingsSection::Player => self.player_settings_tap(idx, db),
        SettingsSection::About => match idx {
            3 => {
                self.cmds.push(AppCmd::OpenWebView {
                    url: "file:///android_asset/licenses.html".into(),
                    title: self.tr("Open-source licenses").into(),
                });
            }
            4 => self.rerun_setup(db),
            5 if !cfg!(feature = "appstore") => self.tap_app_update_row(),
            6 if !cfg!(feature = "appstore") => {
                self.settings.app_update_prerelease = !self.settings.app_update_prerelease;
                if matches!(self.app_update, crate::app_update::AppUpdateState::UpToDate | crate::app_update::AppUpdateState::Failed(_)) {
                    self.app_update = crate::app_update::AppUpdateState::Idle;
                }
                let _ = db.save_settings(&self.settings);
                self.needs_redraw = true;
            }
            7 => {
                self.cmds.push(AppCmd::OpenInBrowser {
                    url: Secret("https://holocollab.app/privacy".into()),
                });
            }
            _ => {}
        },
    }
    }

    pub(crate) fn app_update_about_row(&self) -> (&'static str, String, SetRowKind) {
        use crate::app_update::{AppUpdateState, progress_words};
        let install_btn = if self.platform_lacks.contains(&Lacks::AppSelfInstall) { self.tr("View") } else { self.tr("Update") };
        match &self.app_update {
            AppUpdateState::Idle => (self.tr("Check for updates"), String::new(), SetRowKind::Action(self.tr("Check"))),
            AppUpdateState::Checking { .. } => (self.tr("Check for updates"), self.tr("Checking...").into(), SetRowKind::Action(self.tr("Check"))),
            AppUpdateState::UpToDate => (self.tr("Check for updates"), self.tr("You're up to date").into(), SetRowKind::Action(self.tr("Check"))),
            AppUpdateState::Available(info) => (self.tr("Check for updates"), self.tr("Version {version} available").replace("{version}", &info.version), SetRowKind::Action(install_btn)),
            AppUpdateState::Downloading { done, total, .. } => (self.tr("Check for updates"), progress_words(*done, *total), SetRowKind::Action(self.tr("Cancel"))),
            AppUpdateState::Installing(_) => (self.tr("Check for updates"), self.tr("Installing update...").into(), SetRowKind::Action(install_btn)),
            AppUpdateState::ReadyToRestart(info) => (self.tr("Check for updates"), self.tr("Version {version} ready").replace("{version}", &info.version), SetRowKind::Action(self.tr("Restart"))),
            AppUpdateState::Failed(err) => (self.tr("Check for updates"), err.clone(), SetRowKind::Action(self.tr("Retry"))),
        }
    }

    /// Quietly checks once per day on startup when setup has finished and incognito is off.
    pub fn maybe_auto_check_app_update(&mut self, now_s: i64) {
        if cfg!(feature = "appstore") || !self.settings.setup_done || self.settings.incognito_mode {
            return;
        }
        if !matches!(self.app_update, crate::app_update::AppUpdateState::Idle) {
            return;
        }
        if now_s.saturating_sub(self.settings.app_update_last_check) < crate::app_update::AUTO_CHECK_INTERVAL_S {
            return;
        }
        self.request_app_update_check(true);
    }

    pub fn request_app_update_check(&mut self, quiet: bool) {
        if cfg!(feature = "appstore") {
            return;
        }
        if matches!(
            self.app_update,
            crate::app_update::AppUpdateState::Checking { .. }
                | crate::app_update::AppUpdateState::Downloading { .. }
                | crate::app_update::AppUpdateState::Installing(_)
        ) {
            return;
        }
        self.app_update = crate::app_update::AppUpdateState::Checking { quiet };
        self.cmds.push(AppCmd::CheckAppUpdate {
            include_prerelease: self.settings.app_update_prerelease,
            quiet,
        });
        self.needs_redraw = true;
    }

    fn tap_app_update_row(&mut self) {
        use crate::app_update::AppUpdateState;
        match &self.app_update {
            AppUpdateState::Idle | AppUpdateState::UpToDate | AppUpdateState::Failed(_) => self.request_app_update_check(false),
            AppUpdateState::Available(_) | AppUpdateState::ReadyToRestart(_) => self.open_app_update_dialog(),
            AppUpdateState::Downloading { .. } => {
                self.app_update = AppUpdateState::Idle;
                self.cmds.push(AppCmd::CancelAppUpdate);
                self.toast(self.tr("Update cancelled"));
                self.needs_redraw = true;
            }
            AppUpdateState::Checking { .. } | AppUpdateState::Installing(_) => {}
        }
    }

    pub fn open_app_update_dialog(&mut self) {
        use crate::app_update::{AppUpdateState, short_notes};
        match &self.app_update {
            AppUpdateState::Available(info) => {
                let text = if info.notes.is_empty() {
                    format!("Holo Manga {} is ready.", info.version)
                } else {
                    short_notes(&info.notes)
                };
                let direct = !self.platform_lacks.contains(&Lacks::AppSelfInstall) && info.asset.is_some();
                let (title, go, confirm) = if direct {
                    (format!("Update to {}?", info.version), "Update", ui_history::Confirm::InstallAppUpdate)
                } else {
                    (self.tr("Version {version} available").replace("{version}", &info.version), "Open", ui_history::Confirm::OpenAppRelease)
                };
                self.history_dialog = Some(ui_history::HistoryDialog {
                    count: 0,
                    title,
                    text,
                    go: go.into(),
                    ext_pkg: None,
                    library_id: None,
                    category_id: None,
                    confirm: Some(confirm),
                });
                self.needs_redraw = true;
            }
            AppUpdateState::ReadyToRestart(info) => {
                self.history_dialog = Some(ui_history::HistoryDialog {
                    count: 0,
                    title: format!("Restart for {}?", info.version),
                    text: "The update is ready. Restart Holo Manga to finish.".into(),
                    go: "Restart".into(),
                    ext_pkg: None,
                    library_id: None,
                    category_id: None,
                    confirm: Some(ui_history::Confirm::RestartApp),
                });
                self.needs_redraw = true;
            }
            _ => {}
        }
    }

    pub(super) fn start_app_update_download(&mut self) {
        use crate::app_update::AppUpdateState;
        let info = match &self.app_update {
            AppUpdateState::Available(info) => info.clone(),
            _ => return,
        };
        let Some(asset) = info.asset.clone() else {
            if !info.html_url.is_empty() {
                self.cmds.push(AppCmd::OpenInBrowser { url: Secret(info.html_url.clone()) });
            }
            return;
        };
        self.app_update = AppUpdateState::Downloading { info: info.clone(), done: 0, total: asset.size };
        self.cmds.push(AppCmd::DownloadAppUpdate {
            version: info.version,
            url: asset.url,
            asset_name: asset.name,
            size: asset.size,
            sha256: asset.sha256,
            checksums_url: info.checksums_url,
        });
        self.toast(self.tr("Downloading update..."));
        self.needs_redraw = true;
    }

    pub fn on_app_update_checked(
        &mut self,
        quiet: bool,
        now_s: i64,
        res: Result<Option<crate::app_update::ReleaseInfo>, String>,
        db: &MangaDb,
    ) {
        use crate::app_update::AppUpdateState;
        match res {
            Ok(Some(info)) => {
                self.settings.app_update_last_check = now_s;
                let _ = db.save_settings(&self.settings);
                let msg = format!("Holo Manga {} is available", info.version);
                self.app_update = AppUpdateState::Available(info);
                self.toast_with(msg, ToastAction::AppUpdate);
            }
            Ok(None) => {
                self.settings.app_update_last_check = now_s;
                let _ = db.save_settings(&self.settings);
                self.app_update = AppUpdateState::UpToDate;
                if !quiet {
                    self.toast(self.tr("Holo Manga is up to date"));
                }
            }
            Err(err) => {
                if quiet {
                    self.app_update = AppUpdateState::Idle;
                } else {
                    self.app_update = AppUpdateState::Failed(err.clone());
                    self.toast(err);
                }
            }
        }
        self.needs_redraw = true;
    }

    pub fn on_app_update_progress(&mut self, done: u64, total: u64) {
        if let crate::app_update::AppUpdateState::Downloading { info, .. } = &self.app_update {
            let info = info.clone();
            self.app_update = crate::app_update::AppUpdateState::Downloading { info, done, total };
            self.needs_redraw = true;
        }
    }

    pub fn on_app_update_installing(&mut self) {
        if let crate::app_update::AppUpdateState::Downloading { info, .. } = &self.app_update {
            self.app_update = crate::app_update::AppUpdateState::Installing(info.clone());
            self.needs_redraw = true;
        }
    }

    pub fn on_app_update_ready(&mut self, restart_needed: bool, note: String) {
        use crate::app_update::AppUpdateState;
        let info = match &self.app_update {
            AppUpdateState::Downloading { info, .. }
            | AppUpdateState::Installing(info)
            | AppUpdateState::Available(info) => Some(info.clone()),
            _ => None,
        };
        if restart_needed {
            if let Some(info) = info {
                self.app_update = AppUpdateState::ReadyToRestart(info);
                self.toast(if note.is_empty() { self.tr("Restarting Holo Manga...").to_string() } else { note });
                self.cmds.push(AppCmd::RestartForAppUpdate);
                self.needs_redraw = true;
                return;
            }
        }
        self.app_update = AppUpdateState::Idle;
        self.toast(note);
        self.needs_redraw = true;
    }

    pub fn on_app_update_cancelled(&mut self) {
        if matches!(self.app_update, crate::app_update::AppUpdateState::Downloading { .. } | crate::app_update::AppUpdateState::Installing(_)) {
            self.app_update = crate::app_update::AppUpdateState::Idle;
            self.needs_redraw = true;
        }
    }

    pub fn on_app_update_failed(&mut self, err: String) {
        self.app_update = crate::app_update::AppUpdateState::Failed(err.clone());
        self.toast(err);
        self.needs_redraw = true;
    }

    pub fn on_prompt_result(&mut self, kind: i32, text: String, db: &MangaDb) {
        if kind == PROMPT_FILTER_TEXT {
            self.on_filter_text(text);
            return;
        }
        if kind == PROMPT_SETUP_LANG_SEARCH {
            self.setup_lang_query = text.trim().to_string();
            self.scroll_y = 0.0;
            return;
        }
        if kind == PROMPT_TRACK_PASTE {
            self.on_tracking_pasted(text);
            return;
        }
        if kind == PROMPT_TRACK_SEARCH {
            self.on_tracking_search_typed(&text, db);
            return;
        }
        if matches!(kind, PROMPT_TRACK_PROGRESS | PROMPT_TRACK_SCORE | PROMPT_TRACK_DATE) {
            self.on_tracking_typed(kind, &text, db);
            return;
        }
        if kind == PROMPT_ADDON_SOURCE {
            self.on_addon_source_typed(&text, db);
            return;
        }
        if kind == PROMPT_EXT_SETTING {
            self.on_ext_setting_typed(&text);
            return;
        }
        if kind == PROMPT_TORRENTIO_LINK {
            // An empty answer is a real one here: it puts Torrentio's own defaults back.
            self.on_torrentio_link(&text, db);
            return;
        }
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        match kind {
            PROMPT_ADD_REPO => {
                let name = repo_label(&trimmed);
                let _ = db.add_repo(&trimmed, &name);
                self.repos = db.list_repos().unwrap_or_default();
                self.request_repo_list(trimmed);
                self.maybe_auto_sync(db);
                self.toast(self.tr("Repo added — fetching index..."));
            }
            PROMPT_EDIT_REPO => {
                let Some(id) = self.editing_repo.take() else { return };
                let clean = trimmed.trim_end_matches('/').to_string();
                let old_url = self
                    .repos
                    .iter()
                    .find(|r| r.id == id)
                    .map(|r| r.url.trim().trim_end_matches('/').to_string())
                    .unwrap_or_default();
                if old_url == clean {
                    return;
                }
                let name = repo_label(&clean);
                match db.update_repo(id, &clean, &name) {
                    Ok(true) => {
                        self.repo_failed.remove(&ui_setup::norm_repo_url(&old_url));
                        self.repo_failed.remove(&ui_setup::norm_repo_url(&clean));
                        self.repo_incompatible.remove(&ui_setup::norm_repo_url(&old_url));
                        self.repo_incompatible.remove(&ui_setup::norm_repo_url(&clean));
                        self.repo_refresh.remove(&old_url);
                        self.repo_extensions.retain(|e| !e.belongs_to_repo(&old_url));
                        self.repos = db.list_repos().unwrap_or_default();
                        self.request_repo_list(clean);
                        self.maybe_auto_sync(db);
                        self.toast(self.tr("Repo updated — fetching index..."));
                    }
                    _ => self.toast(self.tr("That list is already added")),
                }
            }
            PROMPT_SETUP_MANGA_LIST => self.setup_add_list(MediaKind::Manga, trimmed, db),
            PROMPT_SETUP_ANIME_LIST => self.setup_add_list(MediaKind::Anime, trimmed, db),
            PROMPT_SETUP_NOVEL_LIST => self.setup_add_list(MediaKind::Novel, trimmed, db),
            PROMPT_TRANSLATE_ADDRESS | PROMPT_TRANSLATE_KEY | PROMPT_TRANSLATE_MODEL => {
                self.on_translate_prompt(kind, trimmed, db);
            }
            PROMPT_SYNC_URL | PROMPT_SYNC_LAN_URL | PROMPT_SYNC_SETUP_LINK | PROMPT_SYNC_PASSPHRASE | PROMPT_SYNC_ACCESS_KEY => {
                self.on_sync_prompt(kind, trimmed, db);
            }
            PROMPT_LAN_CODE => {
                self.on_qr_scanned(trimmed, db);
            }
            PROMPT_LAN_CACHE_KEY | PROMPT_LAN_CACHE_PEER => {
                self.on_lan_cache_prompt(kind, trimmed, db);
            }
            PROMPT_ADD_CATEGORY => {
                if db.add_category(&trimmed).is_ok() {
                    self.categories = db.list_categories().unwrap_or_default();
                    self.maybe_auto_sync(db);
                    self.toast(self.tr("Added category \"{trimmed}\"").replace("{trimmed}", &trimmed));
                }
            }
            PROMPT_RENAME_CATEGORY => {
                let Some(id) = self.renaming_category.take() else { return };
                if self.categories.iter().any(|c| c.id == id && c.name == trimmed) {
                    return;
                }
                match db.rename_category(id, &trimmed) {
                    Ok(true) => {
                        self.categories = db.list_categories().unwrap_or_default();
                        self.maybe_auto_sync(db);
                        self.toast(self.tr("Renamed to \"{trimmed}\"").replace("{trimmed}", &trimmed));
                    }
                    _ => self.toast(self.tr("\"{trimmed}\" is taken").replace("{trimmed}", &trimmed)),
                }
            }
            _ => {}
        }
    }
}
