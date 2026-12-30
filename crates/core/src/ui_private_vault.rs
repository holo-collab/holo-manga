//! Private library vault unlock, password/biometric auth, secure screen, and confirmations.

use super::*;

impl AppState {
    pub fn should_secure_screen(&self) -> bool {
        // The Library under its Private chip shows the private covers; the private library's
        // settings page stays blocked as it always was.
        // A password being typed is not for screenshots either.
        self.phone_prompt.as_ref().is_some_and(|p| p.secret())
            || self.screen == Screen::PrivateLibrary
            || (self.screen == Screen::Main(MainTab::Library) && self.private_view())
            || (self.screen == Screen::MangaDetail
                && self.detail_manga.as_ref().is_some_and(|m| m.is_private))
            || (self.screen == Screen::Reader
                && self.reader.as_ref().is_some_and(|r| r.manga.is_private))
            || (self.screen == Screen::NovelReader
                && self.novel_reader.as_ref().is_some_and(|r| r.manga.is_private))
            || (self.screen == Screen::Player
                && self.player.as_ref().is_some_and(|p| p.manga.is_private))
    }

    /// Why the screen is (or is not) kept out of screenshots, for the log.
    pub fn secure_reason(&self) -> &'static str {
        match self.screen {
            Screen::PrivateLibrary => "the private library is open",
            Screen::Main(MainTab::Library) if self.private_view() => "the private library is open",
            Screen::MangaDetail if self.should_secure_screen() => "a private title is open",
            Screen::Reader if self.should_secure_screen() => "a private title is being read",
            Screen::NovelReader if self.should_secure_screen() => "a private novel is being read",
            Screen::Player if self.should_secure_screen() => "a private title is playing",
            Screen::MangaDetail => "the title page is not private",
            Screen::Reader => "the title being read is not private",
            Screen::NovelReader => "the novel being read is not private",
            Screen::Player => "the title playing is not private",
            _ => "nothing private is open",
        }
    }

    /// Takes the app's requests for the host, once per turn. The block on screenshots is
    /// re-checked here first, so no screen change can leave it out of step, and it goes out
    /// only when the answer changed.
    pub fn take_cmds(&mut self) -> Vec<AppCmd> {
        self.refresh_secure_screen();
        self.cmds.drain(..).collect()
    }

    pub fn refresh_secure_screen(&mut self) {
        let now = self.should_secure_screen();
        if now != self.last_secure_screen {
            self.last_secure_screen = now;
            self.cmds.push(AppCmd::SetSecureScreen(now));
        }
    }

    pub fn request_private_unlock(&mut self, action: PendingPrivateAction) {
        if self.private_unlocked {
            self.pending_private_action = Some(action);
            return;
        }
        self.pending_private_action = Some(action);
        if !self.private_vault_exists {
            self.cmds.push(AppCmd::PromptPrivateSetup { error: String::new() });
        } else if self.private_has_bio {
            if !self.private_bio_busy {
                self.private_bio_busy = true;
                self.cmds.push(AppCmd::UnlockPrivateBiometric);
            }
        } else {
            self.cmds.push(AppCmd::PromptPrivateUnlock {
                has_bio: false,
                error: String::new(),
            });
        }
    }

    pub fn on_private_password_submit(&mut self, kind: i32, p1: String, p2: String, db: &MangaDb) {
        match kind {
            1 => {
                // Setup new password
                match security::setup_vault(db, &p1) {
                    Ok(mk) => {
                        let enroll_bytes = if self.private_can_bio {
                            Some(mk.as_bytes().to_vec())
                        } else {
                            None
                        };
                        self.private_vault_exists = true;
                        self.private_unlocked = true;
                        self.private_has_bio = false;
                        self.private_bio_busy = false;
                        self.private_master_key = Some(mk);
                        self.reload_private_library(db);
                        self.private_count = self.private_library.len();
                        self.toast(self.tr("Private Library password created"));
                        self.cmds.push(AppCmd::ClearPrivateBiometric);
                        if let Some(bytes) = enroll_bytes {
                            self.private_bio_busy = true;
                            self.cmds.push(AppCmd::EnrollPrivateBiometric { master_key: bytes });
                        }
                        self.execute_pending_private_action(db);
                    }
                    Err(err) => {
                        self.cmds.push(AppCmd::PromptPrivateSetup { error: err });
                    }
                }
            }
            2 => {
                // Unlock with password
                match security::unlock_with_password(db, &p1) {
                    Ok(mk) => {
                        self.private_unlocked = true;
                        self.private_bio_busy = false;
                        self.private_master_key = Some(mk);
                        self.reload_private_library(db);
                        self.private_count = self.private_library.len();
                        self.execute_pending_private_action(db);
                    }
                    Err(err) => {
                        self.cmds.push(AppCmd::PromptPrivateUnlock {
                            has_bio: self.private_has_bio,
                            error: err,
                        });
                    }
                }
            }
            3 => {
                // Change password
                match security::change_password(db, &p1, &p2) {
                    Ok(mk) => {
                        let enroll_bytes = if self.private_has_bio && self.private_can_bio {
                            Some(mk.as_bytes().to_vec())
                        } else {
                            None
                        };
                        self.private_master_key = Some(mk);
                        self.toast(self.tr("Private Library password updated"));
                        if let Some(bytes) = enroll_bytes {
                            self.private_bio_busy = true;
                            self.cmds.push(AppCmd::EnrollPrivateBiometric { master_key: bytes });
                        }
                    }
                    Err(err) => {
                        self.cmds.push(AppCmd::PromptPrivateChangePwd { error: err });
                    }
                }
            }
            _ => {}
        }
    }

    pub fn on_private_bio_result(&mut self, kind: i32, key32: Option<Vec<u8>>, err: String, db: &MangaDb) {
        self.private_bio_busy = false;
        match kind {
            1 => {
                self.private_has_bio = true;
                self.toast(self.tr("Biometric unlock enabled for Private Library"));
            }
            2 => {
                if let Some(raw) = key32.filter(|v| v.len() == 32) {
                    let mut arr = [0u8; 32];
                    arr.copy_from_slice(&raw);
                    match security::unlock_with_master_key(db, &arr) {
                        Ok(mk) => {
                            self.private_unlocked = true;
                            self.private_master_key = Some(mk);
                            self.reload_private_library(db);
                            self.private_count = self.private_library.len();
                            self.execute_pending_private_action(db);
                            return;
                        }
                        Err(e) => {
                            // Self-heal stale or mismatched keychain entries (e.g. surviving iOS app reinstall).
                            self.private_has_bio = false;
                            self.cmds.push(AppCmd::ClearPrivateBiometric);
                            self.cmds.push(AppCmd::PromptPrivateUnlock {
                                has_bio: false,
                                error: e,
                            });
                            return;
                        }
                    }
                }
                self.cmds.push(AppCmd::PromptPrivateUnlock {
                    has_bio: self.private_has_bio,
                    error: self.tr("Biometric unlock failed").into(),
                });
            }
            3 => {
                self.cmds.push(AppCmd::PromptPrivateUnlock {
                    has_bio: self.private_has_bio,
                    error: err,
                });
            }
            4 => {
                // Keychain entry missing or invalidated by system biometry change.
                self.private_has_bio = false;
                self.cmds.push(AppCmd::ClearPrivateBiometric);
                self.cmds.push(AppCmd::PromptPrivateUnlock {
                    has_bio: false,
                    error: err,
                });
            }
            _ => {
                self.pending_private_action = None;
                if !err.is_empty() {
                    self.toast(err);
                }
            }
        }
    }

    pub fn execute_pending_private_action(&mut self, db: &MangaDb) {
        let Some(action) = self.pending_private_action.take() else {
            return;
        };
        if !self.private_unlocked {
            self.request_private_unlock(action);
            return;
        }
        match action {
            PendingPrivateAction::OpenPrivateLibrary => {
                self.reload_private_library(db);
                self.private_count = self.private_library.len();
                self.open_in_more_col(|st| st.push_screen(Screen::PrivateLibrary));
            }
            PendingPrivateAction::ChoosePrivateChip => {
                // Only if the Library is still what is showing: the person may have gone on.
                if self.screen == Screen::Main(MainTab::Library) {
                    self.enter_private_chip();
                }
            }
            PendingPrivateAction::ToggleMangaPrivate(manga_id) => {
                if self.detail_manga.as_ref().is_some_and(|m| m.id == manga_id) {
                    self.apply_toggle_detail_private(db);
                }
            }
            PendingPrivateAction::MoveTitlesPrivate { ids, to_private } => {
                self.move_titles_private(&ids, to_private, db);
            }
            PendingPrivateAction::PickPrivateBackupCreate => {
                self.cmds.push(AppCmd::PickBackupToCreate { is_private: true });
            }
            PendingPrivateAction::PickPrivateBackupRestore => {
                self.cmds.push(AppCmd::PickBackupToRestore { preset_private: true });
            }
            PendingPrivateAction::ClearPrivateLibrary => {
                self.apply_clear_private_library(db);
            }
            PendingPrivateAction::RestoreBackup(_) | PendingPrivateAction::CreateBackup(_) => {
                // Handled in crates/app/src/lib.rs where backup I/O runs
                self.pending_private_action = Some(action);
            }
        }
    }

    pub fn click_word(&self) -> &'static str {
        if self.big_on() {
            "Press A on"
        } else if self.desktop {
            "Click"
        } else {
            "Tap"
        }
    }

    /// Words written for a finger or a mouse, said for the pad when big-screen mode is on:
    /// "Tap to retry" becomes "Press A to retry", "tap the bin" becomes "press A on the bin".
    /// With the mode off the words come back as they were.
    pub fn neutral_words(&self, s: &str) -> String {
        if !self.big_on() {
            return s.to_string();
        }
        let mut t = s.replace("right-click", "\u{1}");
        for (from, to) in [
            ("Tap to ", "Press A to "),
            ("tap to ", "press A to "),
            ("Click to ", "Press A to "),
            ("click to ", "press A to "),
            ("Tap again", "Press A again"),
            ("tap again", "press A again"),
            ("Click here and ", "Press A and "),
            ("Tap here and ", "Press A and "),
            ("Tap ", "Press A on "),
            ("tap ", "press A on "),
            ("Click ", "Press A on "),
            ("click ", "press A on "),
            ("Press A on again", "Press A again"),
            ("Press A on to ", "Press A to "),
        ] {
            t = t.replace(from, to);
        }
        t.replace('\u{1}', "right-click")
    }

    /// Clear on the History tab (`everything` false) empties the history it shows, manga or
    /// anime; the one in Data and storage empties all of it. Both ask first, in the shared
    /// question, and say how many.
    pub fn clear_history_asked(&mut self, db: &MangaDb, everything: bool) {
        let kind = self.kind();
        let n = db.count_history((!everything).then_some(kind)).unwrap_or(0);
        if n == 0 {
            self.toast(if everything { self.tr("History is already empty") } else { self.tr("This history is already empty") });
            return;
        }
        let title = if everything {
            self.tr("Clear all history?").to_string()
        } else {
            match kind {
                1 => self.tr("Clear anime history?").to_string(),
                2 => self.tr("Clear novel history?").to_string(),
                _ => self.tr("Clear manga history?").to_string(),
            }
        };
        let text = if n == 1 { self.tr("This removes 1 entry.").to_string() } else { self.tr("This removes {n} entries.").replace("{n}", &n.to_string()) };
        self.ask_wipe(title, text, self.tr("Clear"), ui_history::Confirm::ClearHistory { everything });
    }

    pub fn clear_downloads_asked(&mut self, _db: &MangaDb) {
        self.ask_wipe(self.tr("Delete every download?").into(), String::new(), self.tr("Delete"), ui_history::Confirm::ClearDownloads);
    }

    /// The red button of a wipe's question.
    pub(crate) fn run_confirmed(&mut self, what: ui_history::Confirm, db: &MangaDb) {
        use ui_history::Confirm;
        match what {
            Confirm::ClearHistory { everything } => {
                let kind = self.kind();
                let n = db.count_history((!everything).then_some(kind)).unwrap_or(0);
                let _ = if everything { db.clear_history() } else { db.clear_history_of_kind(kind) };
                self.reload_history(db, kind);
                self.maybe_auto_sync(db);
                self.toast(self.tr("Deleted {n} history entries").replace("{n}", &n.to_string()));
            }
            Confirm::ClearDownloads => {
                let _ = db.clear_all_downloaded_paths();
                self.downloaded_manga_ids.clear();
                for dc in &mut self.detail_chapters {
                    dc.downloaded_path.clear();
                }
                self.cmds.push(AppCmd::ClearAllDownloads);
                self.toast(self.tr("Downloaded chapters cleared"));
            }
            Confirm::DeleteDownload(id) => {
                if let Some(ch) = self.detail_chapters.iter().find(|c| c.id == id).cloned() {
                    self.delete_chapter_download(&ch, db);
                }
            }
            Confirm::DeleteSelectedDownloads(ids) => self.delete_selected_downloads(&ids, db),
            Confirm::RemoveTitles { ids, picked } => {
                let titles: Vec<MangaItem> = self.library.iter().filter(|m| ids.contains(&m.id)).cloned().collect();
                self.remove_titles(&titles, db);
                self.migrate_selected.retain(|id| !ids.contains(id));
                if picked {
                    self.clear_title_selection();
                }
                self.maybe_auto_sync(db);
                if self.screen == Screen::MigrateSource && self.migrate_source_mangas().is_empty() {
                    self.leave_current_screen(db);
                    self.pop_screen_state(db);
                }
            }
            Confirm::InstallAppUpdate => self.start_app_update_download(),
            Confirm::OpenAppRelease => {
                if let crate::app_update::AppUpdateState::Available(info) = &self.app_update {
                    if !info.html_url.is_empty() {
                        self.cmds.push(AppCmd::OpenInBrowser { url: Secret(info.html_url.clone()) });
                    }
                }
            }
            Confirm::RestartApp => {
                self.cmds.push(AppCmd::RestartForAppUpdate);
            }
            Confirm::AddDeepLinkRepo { repo_url, name } => {
                self.run_confirm_add_deeplink_repo(repo_url, name, db);
            }
            Confirm::InstallDeepLinkExtension { repo_url, pkg, display } => {
                self.run_confirm_install_deeplink_extension(repo_url, pkg, display, db);
            }
            Confirm::ResetStatistics => {
                let now = ui_player::wall_ms();
                self.usage_tracker.pause_reader(now, self.tz_offset_ms, db, true);
                self.usage_tracker.pause_player(now, self.tz_offset_ms, db, true);
                let _ = db.reset_statistics(now, true);
                self.stats_ui.selected_bar = None;
                self.stats_ui.selected_heatmap = None;
                self.stats_ui.filter.dev_id = None;
                self.stats_ui.user_picked_sort = false;
                self.reload_statistics(db);
                self.maybe_auto_sync(db);
                self.toast(self.tr("Statistics reset"));
            }
            Confirm::LeaveBulkMigrate => {
                self.bulk = None;
                self.cmds.retain(|c| !matches!(c, AppCmd::FetchMigrateMatch { .. }));
                self.cmds.push(AppCmd::CancelMigrateSearch);
                if self.screen == Screen::BulkMigrate {
                    self.page_back_hint = true;
                    self.leave_current_screen(db);
                    self.pop_screen_state(db);
                }
            }
        }
    }

    pub fn apply_clear_private_library(&mut self, db: &MangaDb) {
        self.clear_private_armed = false;
        let removed = db.clear_private_library().unwrap_or(0);
        self.private_library.clear();
        self.private_count = db.count_private_library(self.kind());
        self.scroll_y = 0.0;
        let titles = self.titles_label_tr(removed);
        self.maybe_auto_sync(db);
        self.toast(crate::i18n::interpolate(self.tr("Removed {titles} from the private library"), &[("titles", &titles)]));
    }

    pub fn lock_private_library(&mut self, db: &MangaDb) {
        self.private_master_key = None;
        self.private_unlocked = false;
        self.private_bio_busy = false;
        self.private_library.clear();
        // The worked-out list of private titles goes with them.
        *self.private_list_cache.borrow_mut() = None;
        *self.private_search_index.borrow_mut() = None;
        if self.private_chip {
            // The Private chip was chosen: the Library goes back to its first chip, and what was
            // typed in its search (it may be a private title's name) goes too.
            self.private_chip = false;
            self.active_category = None;
            self.library_query.clear();
            self.close_inline_search();
            self.lib_sheet_open = false;
            if self.screen == Screen::Main(MainTab::Library) {
                self.scroll_y = 0.0;
            }
        }
        self.pending_private_action = None;
        self.clear_private_armed = false;
        self.private_count = db.count_private_library(self.kind());

        let playing_private = self.player.as_ref().is_some_and(|p| p.manga.is_private);
        if playing_private {
            self.player = None;
            self.cmds.push(AppCmd::StopPlayer);
            self.cmds.push(AppCmd::PlayerScreen { on: false });
        }
        let reading_private = self.reader.as_ref().is_some_and(|r| r.manga.is_private);
        if reading_private {
            self.reader = None;
            self.cmds.push(AppCmd::CancelReaderPages);
            self.cmds.push(AppCmd::SetKeepScreenOn(false));
        }
        let detail_private = self.detail_manga.as_ref().is_some_and(|m| m.is_private);
        if detail_private {
            self.detail_manga = None;
            self.detail_chapters.clear();
        }
        if detail_private {
            // Its words are the private title's own (a name, a tag).
            self.close_title_menu();
        }
        self.forget_private_titles_in_back_list(detail_private, db);
        if self.screen == Screen::PrivateLibrary
            || (playing_private && self.screen == Screen::Player)
            || (reading_private && self.screen == Screen::Reader)
            || (detail_private && self.screen == Screen::MangaDetail)
        {
            self.close_inline_search();
            self.lib_sheet_open = false;
            let return_to_more = self.screen == Screen::PrivateLibrary
                && matches!(self.back_stack.first(), Some((Screen::Main(MainTab::More), _)));
            let more_scroll = if return_to_more { self.back_stack[0].1 } else { 0.0 };
            self.back_stack.clear();
            self.detail_return.clear();
            self.screen = if return_to_more { Screen::Main(MainTab::More) } else { Screen::Main(MainTab::Library) };
            self.scroll_y = more_scroll;
        }
        self.refresh_secure_screen();
    }

    /// Takes every way Back could show a private title out of the back list: the private
    /// library's own page, the pages of titles that are private (the open one too, when
    /// `drop_all_title_pages`), and the remembered titles that point at them. The places the
    /// other remembered titles point at move up with the entries in front of them.
    fn forget_private_titles_in_back_list(&mut self, drop_all_title_pages: bool, db: &MangaDb) {
        let returns = std::mem::take(&mut self.detail_return);
        let is_private = |m: &MangaItem| m.is_private || db.get_manga_by_id(m.id).ok().flatten().is_some_and(|f| f.is_private);
        let private_places: Vec<usize> = returns.iter().filter(|(_, m)| is_private(m)).map(|(i, _)| *i).collect();
        let mut kept_before = Vec::with_capacity(self.back_stack.len());
        let mut kept = 0usize;
        let mut index = 0usize;
        self.back_stack.retain(|(s, _)| {
            let keep = !matches!(s, Screen::PrivateLibrary)
                && !(drop_all_title_pages && matches!(s, Screen::MangaDetail))
                && !private_places.contains(&index);
            kept_before.push(if keep { Some(kept) } else { None });
            kept += usize::from(keep);
            index += 1;
            keep
        });
        self.detail_return = returns
            .into_iter()
            .filter(|(_, m)| !is_private(m))
            .filter_map(|(i, m)| kept_before.get(i).copied().flatten().map(|n| (n, m)))
            .collect();
    }

    pub(super) fn apply_toggle_detail_private(&mut self, db: &MangaDb) {
        let Some(m) = self.detail_manga.as_mut() else { return };
        let next_private = !(m.in_library && m.is_private);
        if db.set_manga_private(m.id, true, next_private).is_ok() {
            m.in_library = true;
            m.is_private = next_private;
            self.reload_library(db);
            self.reload_history(db, self.kind());
            self.updates = db.list_updates(120, self.kind()).unwrap_or_default();
            self.updates_generation += 1;
            self.private_count = db.count_private_library(self.kind());
            if self.private_unlocked {
                self.reload_private_library(db);
            }
            self.refresh_secure_screen();
            self.toast(if next_private {
                "Moved to the private library. It stays out of your history"
            } else {
                "Moved back to your library"
            });
        }
    }
}
