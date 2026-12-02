//! The Java runtime, extension helper and bot-check window, carried inside the program so
//! Holo Manga is one file to download. The first start unpacks them into the data folder
//! (`runtime/<version>`); later starts find them there. Builds made without them (while
//! developing) look for the parts beside the program instead.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

/// The packed parts, put in by the build when `HOLO_BUNDLE` names them; empty otherwise.
pub static PARTS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bundle.zip"));
/// Changes whenever the packed parts do.
pub const PARTS_ID: &str = env!("HOLO_BUNDLE_ID");

/// Where the parts are unpacked, unpacking them first if needed; None for a build without
/// them, or if they couldn't be unpacked (then the parts beside the program are used).
pub fn ready(data: &Path, zip: &[u8], id: &str) -> Option<PathBuf> {
    if zip.is_empty() {
        return None;
    }
    match unpack(zip, id, data) {
        Ok(dir) => Some(dir),
        Err(e) => {
            log::warn!("couldn't unpack the program's parts: {e}");
            None
        }
    }
}

/// Unpacks `zip` into `<root>/runtime/<id>` unless it is already there, then removes other
/// versions. An unpack cut short (the app closed, the disk filled) is started over.
pub fn unpack(zip: &[u8], id: &str, root: &Path) -> Result<PathBuf, String> {
    let base = root.join("runtime");
    let done = base.join(id);
    if done.join(".complete").is_file() {
        return Ok(done);
    }
    // Each start unpacks into its own folder, so two at once don't mix their files.
    let part = base.join(format!("{id}.part-{}", std::process::id()));
    let r = extract(zip, &part).and_then(|_| {
        fs::write(part.join(".complete"), id).map_err(|e| e.to_string())?;
        let _ = fs::remove_dir_all(&done);
        fs::rename(&part, &done).map_err(|e| e.to_string())
    });
    if let Err(e) = r {
        let _ = fs::remove_dir_all(&part);
        if !done.join(".complete").is_file() {
            return Err(e);
        }
    }
    if let Ok(entries) = fs::read_dir(&base) {
        for e in entries.flatten() {
            if e.file_name() != std::ffi::OsStr::new(id) {
                // A copy still in use by an older Holo that's open can't go yet; next time.
                let _ = fs::remove_dir_all(e.path());
            }
        }
    }
    Ok(done)
}

fn extract(zip: &[u8], to: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).map_err(|e| e.to_string())?;
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = f.enclosed_name() else {
            return Err(format!("a part has a name that leaves its folder: {}", f.name()));
        };
        let out = to.join(rel);
        if f.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(dir) = out.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let mut w = fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        std::io::copy(&mut f, &mut w).map_err(|e| format!("{}: {e}", out.display()))?;
        #[cfg(unix)]
        if let Some(mode) = f.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&out, fs::Permissions::from_mode(mode & 0o777)).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "bundle_tests.rs"]
mod tests;
