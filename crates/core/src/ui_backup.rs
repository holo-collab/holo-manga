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
            self.toast("Your private library is empty, so there's nothing to back up");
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
                self.toast("That's a private backup: it goes into the private library, behind its password");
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
        match backup::restore_tachibk_file_to(db, path, to_private) {
            Ok(stats) => {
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
                    self.toast(format!("Restored {}. Install their sites in Browse > Extensions", stats.titles_label()));
                }
            }
            Err(e) => {
                self.toast(format!("Restore failed: {e}"));
            }
        }
    }

    /// Writes a backup of the library (or the private one); true if it was written.
    pub fn create_backup(&mut self, db: &MangaDb, path: &Path, is_private: bool) -> bool {
        match backup::create_tachibk_file_filtered(db, path, is_private) {
            Ok(stats) => {
                self.toast(if is_private {
                    format!("Private backup created ({})", stats.titles_label())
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
}
