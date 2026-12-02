//! Restoring and creating backups (`.tachibk`, Mihon's format), once the person has picked
//! the file. The phone and the desktop pick files differently; this part is shared.

use super::*;
use crate::backup;
use std::path::Path;

impl AppState {
    /// Restores a backup into the library (or the private one).
    pub fn restore_backup(&mut self, db: &mut MangaDb, path: &Path, to_private: bool) {
        match backup::restore_tachibk_file_to(db, path, to_private) {
            Ok(stats) => {
                if stats.manga_count + stats.anime_count > 0 && self.settings.downloaded_only {
                    self.settings.downloaded_only = false;
                    let _ = db.save_settings(&self.settings);
                }
                self.load_from_db(db);
                self.requested_covers.clear();
                self.repo_extensions.clear();
                for repo in self.repos.clone() {
                    self.cmds.push(AppCmd::FetchRepoIndex { repo_url: repo.url });
                }
                if to_private {
                    if self.private_unlocked && self.screen != Screen::PrivateLibrary {
                        self.push_screen(Screen::PrivateLibrary);
                    }
                    self.scroll_y = 0.0;
                    self.toast(format!("Restored {} into Private Library ({} repos)", stats.titles_label(), stats.repo_count));
                } else {
                    self.toast(format!("Restored {} ({} repos) — check Browse > Extensions", stats.titles_label(), stats.repo_count));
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
