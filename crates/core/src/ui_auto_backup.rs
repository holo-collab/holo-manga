//! Saving a backup of the library on a schedule. A phone leaves the timing and the
//! writing to Android (it runs with the app closed and needs only the database); a
//! computer checks the clock while the app is open and writes the file itself.

use super::{AppCmd, AppState, Screen, SetupPage};
use crate::backup;
use crate::db::MangaDb;
use std::path::Path;

/// Intervals a tap steps through, in hours; 0 = off.
pub const AUTO_BACKUP_HOURS: [u32; 5] = [0, 1, 12, 24, 168];
/// How many automatic backups may stay in the folder.
pub const AUTO_BACKUP_KEEP: [u32; 4] = [3, 5, 10, 20];
/// Every automatic backup's name starts with this; nothing else in the folder is touched.
const PREFIX: &str = "holo_manga_auto_";

pub fn auto_backup_label(hours: u32) -> &'static str {
    match hours {
        0 => "Off",
        1 => "Every hour",
        12 => "Every 12 hours",
        24 => "Daily",
        168 => "Weekly",
        _ => "Custom",
    }
}

/// `holo_manga_auto_2026-12-04_09-05.tachibk` for local time (year, month, day, hour, minute).
/// The date leads, so sorting by name sorts by age.
pub fn auto_backup_name(t: (i32, u32, u32, u32, u32)) -> String {
    format!("{PREFIX}{:04}-{:02}-{:02}_{:02}-{:02}.tachibk", t.0, t.1, t.2, t.3, t.4)
}

/// The automatic backups to delete so that only the newest `keep` remain.
pub fn old_auto_backups(names: &[String], keep: usize) -> Vec<String> {
    let mut ours: Vec<&String> = names.iter().filter(|n| n.starts_with(PREFIX) && n.ends_with(".tachibk")).collect();
    ours.sort();
    let extra = ours.len().saturating_sub(keep);
    ours.into_iter().take(extra).cloned().collect()
}

/// The folder as a person would recognise it. A phone's folder arrives as Android's
/// address for it (`.../tree/primary%3ADocuments%2FHolo`): shown as `Documents/Holo`.
pub fn backup_folder_label(folder: &str) -> String {
    if folder.is_empty() {
        return "Not chosen".into();
    }
    let Some(tree) = folder.strip_prefix("content://").and_then(|r| r.split("/tree/").nth(1)) else {
        return folder.to_string();
    };
    let decoded = percent_decode(tree.split('/').next().unwrap_or(tree));
    match decoded.split_once(':') {
        Some((_, path)) if !path.is_empty() => path.to_string(),
        Some((volume, _)) => volume.to_string(),
        None => decoded,
    }
}

pub(super) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl AppState {
    /// Tells the phone the current schedule (at start, and after each change).
    pub fn announce_auto_backup(&mut self) {
        let s = &self.settings;
        self.cmds.push(AppCmd::ScheduleAutoBackup { hours: s.auto_backup_hours, folder: s.auto_backup_folder.clone(), keep: s.auto_backup_keep });
    }

    /// Sets the automatic backup interval. Switching it on with no folder yet asks for one.
    pub fn set_auto_backup_hours(&mut self, hours: u32, db: &MangaDb) {
        self.settings.auto_backup_hours = hours;
        let _ = db.save_settings(&self.settings);
        if self.settings.auto_backup_hours > 0 && self.settings.auto_backup_folder.is_empty() {
            self.toast(self.tr("No backup folder chosen"));
            self.cmds.push(AppCmd::PickAutoBackupFolder);
        }
        self.announce_auto_backup();
    }

    /// The next interval in the list. Switching it on with no folder yet asks for one.
    pub fn cycle_auto_backup(&mut self, db: &MangaDb) {
        let cur = AUTO_BACKUP_HOURS.iter().position(|&h| h == self.settings.auto_backup_hours).unwrap_or(0);
        self.set_auto_backup_hours(AUTO_BACKUP_HOURS[(cur + 1) % AUTO_BACKUP_HOURS.len()], db);
    }

    pub fn set_auto_backup_keep(&mut self, keep: u32, db: &MangaDb) {
        self.settings.auto_backup_keep = keep;
        let _ = db.save_settings(&self.settings);
        self.announce_auto_backup();
    }

    pub fn cycle_auto_backup_keep(&mut self, db: &MangaDb) {
        let cur = AUTO_BACKUP_KEEP.iter().position(|&k| k == self.settings.auto_backup_keep).unwrap_or(1);
        self.set_auto_backup_keep(AUTO_BACKUP_KEEP[(cur + 1) % AUTO_BACKUP_KEEP.len()], db);
    }

    /// The folder picker answered.
    pub fn on_auto_backup_folder(&mut self, folder: String, db: &MangaDb) {
        if folder.is_empty() {
            return;
        }
        // On the setup guide's Storage page the folder also becomes the local manga folder.
        if self.screen == Screen::Setup(SetupPage::Storage) {
            self.on_setup_folder(&folder, db);
            return;
        }
        self.settings.auto_backup_folder = folder;
        let _ = db.save_settings(&self.settings);
        self.toast(crate::i18n::interpolate(self.tr("Backups go to {folder}"), &[("folder", &backup_folder_label(&self.settings.auto_backup_folder))]));
        self.announce_auto_backup();
    }

    /// A computer: once a minute while the app is open. `local` names the file.
    pub fn tick_auto_backup(&mut self, now_s: i64, local: (i32, u32, u32, u32, u32), db: &MangaDb) {
        let s = &self.settings;
        if !self.desktop || s.auto_backup_hours == 0 || s.auto_backup_folder.is_empty() {
            return;
        }
        if now_s - s.last_auto_backup < s.auto_backup_hours as i64 * 3600 {
            return;
        }
        // Counted as done even if it fails, so a broken folder is reported once an
        // interval rather than every minute.
        self.settings.last_auto_backup = now_s;
        let _ = db.save_settings(&self.settings);
        let dir = Path::new(&self.settings.auto_backup_folder).to_path_buf();
        let path = dir.join(auto_backup_name(local));
        let sign_ins = self.sign_ins_for_backup(false);
        match backup::create_tachibk_file_with(db, &path, false, &sign_ins) {
            Ok(_) => {
                let names: Vec<String> = std::fs::read_dir(&dir)
                    .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
                    .unwrap_or_default();
                for old in old_auto_backups(&names, self.settings.auto_backup_keep as usize) {
                    let _ = std::fs::remove_file(dir.join(old));
                }
            }
            Err(e) => self.toast(crate::i18n::interpolate(self.tr("Automatic backup failed: {error}"), &[("error", &e.to_string())])),
        }
    }
}
