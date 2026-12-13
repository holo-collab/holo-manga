//! The computer's own "save as", "open" and "choose folder" windows, for backups and the
//! local manga folder. Each runs on its own thread so the app keeps drawing meanwhile; the
//! choice comes back as a message.

use std::path::PathBuf;
use crate::host::{Msg, Sender};

/// The name a new backup is offered under, like the phone's: holo_manga_2026-12-02_19-30.tachibk
pub fn backup_name(private: bool, local_time: (i32, u32, u32, u32, u32)) -> String {
    let (y, mo, d, h, mi) = local_time;
    let prefix = if private { "holo_manga_private_" } else { "holo_manga_" };
    format!("{prefix}{y:04}-{mo:02}-{d:02}_{h:02}-{mi:02}.tachibk")
}

/// HOLO_PICK_BACKUP_SAVE_DIR answers "save a backup" with a file of the offered name in that
/// folder, and HOLO_PICK_BACKUP_RESTORE answers "restore a backup" with that file: no dialog,
/// for test scripts on unattended machines.
pub fn save_backup(title: &'static str, filter: &'static str, send: Sender, private: bool, name: String) {
    if let Some(dir) = std::env::var_os("HOLO_PICK_BACKUP_SAVE_DIR") {
        send(Msg::BackupPicked { path: PathBuf::from(dir).join(&name).display().to_string(), create: true, private });
        return;
    }
    std::thread::spawn(move || {
        let file = rfd::FileDialog::new().set_title(title).set_file_name(&name).add_filter(filter, &["tachibk"]).save_file();
        if let Some(path) = file {
            send(Msg::BackupPicked { path: path.display().to_string(), create: true, private });
        }
    });
}

pub fn open_backup(title: &'static str, filter: &'static str, send: Sender, private: bool) {
    if let Some(file) = std::env::var_os("HOLO_PICK_BACKUP_RESTORE") {
        send(Msg::BackupPicked { path: PathBuf::from(file).display().to_string(), create: false, private });
        return;
    }
    std::thread::spawn(move || {
        let file = rfd::FileDialog::new().set_title(title).add_filter(filter, &["tachibk", "proto.gz"]).pick_file();
        if let Some(path) = file {
            send(Msg::BackupPicked { path: path.display().to_string(), create: false, private });
        }
    });
}

/// HOLO_PICK_FOLDER answers without a dialog, for test scripts on unattended machines.
pub fn choose_folder(title: &'static str, send: Sender) {
    if let Some(path) = std::env::var_os("HOLO_PICK_FOLDER") {
        send(Msg::FolderPicked(PathBuf::from(path).display().to_string()));
        return;
    }
    std::thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new().set_title(title).pick_folder() {
            send(Msg::FolderPicked(path.display().to_string()));
        }
    });
}

/// HOLO_PICK_BACKUP_FOLDER answers without a dialog, for test scripts.
pub fn choose_backup_folder(title: &'static str, send: Sender) {
    if let Some(path) = std::env::var_os("HOLO_PICK_BACKUP_FOLDER") {
        send(Msg::BackupFolderPicked(PathBuf::from(path).display().to_string()));
        return;
    }
    std::thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new().set_title(title).pick_folder() {
            send(Msg::BackupFolderPicked(path.display().to_string()));
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn backups_are_named_like_the_phone_names_them() {
        assert_eq!(super::backup_name(false, (2026, 12, 2, 9, 5)), "holo_manga_2026-12-02_09-05.tachibk");
        assert_eq!(super::backup_name(true, (2026, 1, 30, 23, 59)), "holo_manga_private_2026-01-30_23-59.tachibk");
    }
}
