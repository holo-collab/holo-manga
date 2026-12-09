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
            self.toast("Private library is empty");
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
                self.toast("Private backup");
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
        // A first start has saved nothing yet: its look (Modern) and its guide state exist only in
        // memory. Once titles are in the database it reads as an old library and loads as Classic,
        // so they are written first. A backup carries no look, so the look stays as it was.
        if !self.settings.setup_done {
            let _ = db.save_settings(&self.settings);
        }
        match backup::restore_tachibk_file_to(db, path, to_private) {
            Ok(mut stats) => {
                if !to_private {
                    stats.sign_ins = self.take_backup_sign_ins(db, path);
                }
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
                    self.cmds.push(AppCmd::FetchRepoIndex { repo_url: repo.url });
                }
                if to_private {
                    // The titles show under the Library's Private chip (or on its empty page).
                    if self.screen == Screen::Main(MainTab::Library) {
                        self.scroll_y = 0.0;
                    }
                    self.toast(format!("Restored {} into the private library", stats.titles_label()));
                } else {
                    self.toast(if stats.sign_ins > 0 {
                        format!("Restored {} and your list sign-ins", stats.titles_label())
                    } else {
                        format!("Restored {}. Install their sites in Browse > Extensions", stats.titles_label())
                    });
                }
            }
            Err(e) => {
                self.toast(format!("Restore failed: {e}"));
            }
        }
    }

    /// Writes a backup of the library (or the private one); true if it was written.
    pub fn create_backup(&mut self, db: &MangaDb, path: &Path, is_private: bool) -> bool {
        let sign_ins = self.sign_ins_for_backup(is_private);
        match backup::create_tachibk_file_with(db, path, is_private, &sign_ins) {
            Ok(stats) => {
                self.toast(if is_private {
                    format!("Private backup created ({})", stats.titles_label())
                } else if stats.sign_ins > 0 {
                    format!("Backup created ({}) with your list sign-ins", stats.titles_label())
                } else {
                    format!("Backup created ({})", stats.titles_label())
                });
                true
            }
            Err(e) => {
                self.toast(format!("Backup failed: {e}"));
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
