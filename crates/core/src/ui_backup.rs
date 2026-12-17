//! Restoring and creating backups (`.tachibk`, Mihon's format), once the person has picked
//! the file. The phone and the desktop pick files differently; this part is shared.

use super::*;
use crate::backup;
use std::path::Path;

impl AppState {
    /// "Create private backup": unlock first, unless there is nothing in the private
    /// library to save.
    pub fn ask_to_create_private_backup(&mut self, db: &MangaDb) {
        if db.count_private_library(0) + db.count_private_library(1) == 0 {
            self.toast(self.tr("Private library is empty"));
        } else if self.private_unlocked {
            self.cmds.push(AppCmd::PickBackupToCreate { is_private: true });
        } else {
            self.request_private_unlock(PendingPrivateAction::PickPrivateBackupCreate);
        }
    }

    /// The person picked a file to save a backup to, or one to restore. A backup made from
    /// the private library goes back behind the lock even when picked from the plain
    /// "Restore backup", so its titles never show in the open library.
    pub fn on_backup_picked(&mut self, db: &mut MangaDb, path: &Path, create: bool, private: bool) {
        let marked = !create && !private && backup::backup_file_is_private(path);
        let private = private || marked;
        let shown = path.display().to_string();
        if private && !self.private_unlocked {
            if marked {
                self.toast(self.tr("Private backup"));
            }
            let action = if create { PendingPrivateAction::CreateBackup(shown) } else { PendingPrivateAction::RestoreBackup(shown) };
            self.request_private_unlock(action);
        } else if create {
            self.create_backup(db, path, private);
        } else {
            self.restore_backup(db, path, private);
        }
    }

    /// Restores a backup into the library (or the private one).
    pub fn restore_backup(&mut self, db: &mut MangaDb, path: &Path, to_private: bool) {
        if !self.settings.setup_done {
            let _ = db.save_settings(&self.settings);
        }
        match backup::restore_tachibk_file_to(db, path, to_private) {
            Ok(mut stats) => {
                if !to_private {
                    stats.sign_ins = self.take_backup_sign_ins(db, path);
                }
                self.finish_backup_restore(db, stats, to_private);
            }
            Err(e) => {
                self.toast(crate::i18n::interpolate(self.tr("Restore failed: {error}"), &[("error", &e.to_string())]));
            }
        }
    }

    /// Restores in-memory `.tachibk` backup bytes (used by offline animated QR transfer).
    pub fn restore_backup_bytes(&mut self, db: &mut MangaDb, raw: &[u8], to_private: bool) -> Result<crate::model::BackupStats, String> {
        if !self.settings.setup_done {
            let _ = db.save_settings(&self.settings);
        }
        match backup::restore_tachibk_bytes_to(db, raw, to_private) {
            Ok(stats) => {
                self.finish_backup_restore(db, stats.clone(), to_private);
                Ok(stats)
            }
            Err(e) => {
                let err = e.to_string();
                self.toast(crate::i18n::interpolate(self.tr("Restore failed: {error}"), &[("error", &err)]));
                Err(err)
            }
        }
    }

    fn finish_backup_restore(&mut self, db: &MangaDb, stats: crate::model::BackupStats, to_private: bool) {
        if stats.manga_count + stats.anime_count > 0 && self.settings.downloaded_only {
            self.settings.downloaded_only = false;
            let _ = db.save_settings(&self.settings);
        }
        // Show the side that got the titles: a manga backup restored from the Anime
        // side would otherwise leave "No anime in your Library" on screen.
        if stats.anime_count == 0 && stats.manga_count > 0 && self.kind() != 0 {
            self.set_media_kind(MediaKind::Manga, db);
        } else if stats.manga_count == 0 && stats.anime_count > 0 && self.kind() != 1 {
            self.set_media_kind(MediaKind::Anime, db);
        }
        self.load_from_db(db);
        self.setup_after_restore(&stats, db);
        self.requested_covers.clear();
        self.repo_extensions.clear();
        for repo in self.repos.clone() {
            self.request_repo_list(repo.url);
        }
        let titles = match (stats.manga_count, stats.anime_count) {
            (m, 0) => crate::i18n::interpolate(self.tr("{m} manga"), &[("m", &m.to_string())]),
            (0, a) => crate::i18n::interpolate(self.tr("{a} anime"), &[("a", &a.to_string())]),
            (m, a) => crate::i18n::interpolate(self.tr("{m} manga and {a} anime"), &[("m", &m.to_string()), ("a", &a.to_string())]),
        };
        if to_private {
            // The titles show under the Library's Private chip (or on its empty page).
            if self.screen == Screen::Main(MainTab::Library) {
                self.scroll_y = 0.0;
            }
            self.toast(crate::i18n::interpolate(self.tr("Restored {titles} into the private library"), &[("titles", &titles)]));
        } else {
            let msg = if stats.sign_ins > 0 {
                crate::i18n::interpolate(self.tr("Restored {titles} and your list sign-ins"), &[("titles", &titles)])
            } else {
                crate::i18n::interpolate(self.tr("Restored {titles}. Install their sites in Browse > Extensions"), &[("titles", &titles)])
            };
            self.toast(msg);
        }
    }

    /// Writes a backup of the library (or the private one); true if it was written.
    pub fn create_backup(&mut self, db: &MangaDb, path: &Path, is_private: bool) -> bool {
        let sign_ins = self.sign_ins_for_backup(is_private);
        match backup::create_tachibk_file_with(db, path, is_private, &sign_ins) {
            Ok(stats) => {
                let titles = match (stats.manga_count, stats.anime_count) {
                    (m, 0) => crate::i18n::interpolate(self.tr("{m} manga"), &[("m", &m.to_string())]),
                    (0, a) => crate::i18n::interpolate(self.tr("{a} anime"), &[("a", &a.to_string())]),
                    (m, a) => crate::i18n::interpolate(self.tr("{m} manga and {a} anime"), &[("m", &m.to_string()), ("a", &a.to_string())]),
                };
                let msg = if is_private {
                    crate::i18n::interpolate(self.tr("Private backup created ({titles})"), &[("titles", &titles)])
                } else if stats.sign_ins > 0 {
                    crate::i18n::interpolate(self.tr("Backup created ({titles}) with your list sign-ins"), &[("titles", &titles)])
                } else {
                    crate::i18n::interpolate(self.tr("Backup created ({titles})"), &[("titles", &titles)])
                };
                self.toast(msg);
                true
            }
            Err(e) => {
                self.toast(crate::i18n::interpolate(self.tr("Backup failed: {error}"), &[("error", &e.to_string())]));
                false
            }
        }
    }

    /// The sign-ins a backup made now should carry: none unless the person turned that on, never
    /// for the private library, and none when nobody is signed in. The tokens live only in
    /// the returned values and the file.
    pub(super) fn sign_ins_for_backup(&self, is_private: bool) -> Vec<holo_track::accounts::Account> {
        if is_private || !self.settings.tracking_backup_sign_ins || !self.tracking_on() {
            return Vec::new();
        }
        self.tracking.data_dir.as_deref().map(holo_track::accounts::load_accounts).unwrap_or_default()
    }

    /// Puts the sign-ins a restored file carries in place (one for the same site is replaced), and
    /// says how many. A file with none leaves what is signed in alone.
    fn take_backup_sign_ins(&mut self, db: &MangaDb, path: &Path) -> usize {
        let Some(dir) = self.tracking.data_dir.clone() else { return 0 };
        let found = backup::backup_sign_ins(path);
        let mut taken = 0;
        let mut checks = Vec::new();
        for a in &found {
            if holo_track::accounts::save_account(&dir, a).is_ok() {
                taken += 1;
                checks.push(a.tracker);
            }
        }
        if taken > 0 {
            let usable = self.tracking.usable.clone();
            self.on_tracking_start(&dir, usable, db);
            // Each site is asked once who the sign-in belongs to, so its name fills in.
            for tracker in checks {
                self.cmds.push(AppCmd::Tracking(holo_track::Job::CheckAccount { tracker }));
            }
        }
        taken
    }
}
