//! macOS App Sandbox Security-Scoped Bookmarks for user-chosen folders (Local Library
//! and Auto-Backup). On non-macOS platforms every function is a no-op.

use std::path::Path;

#[cfg(target_os = "macos")]
mod sys {
    use base64::Engine;
    use std::collections::BTreeMap;
    use std::ffi::{CString, c_char};
    use std::path::{Path, PathBuf};

    unsafe extern "C" {
        fn hm_mac_create_bookmark(path: *const c_char, out: *mut u8, cap: usize) -> isize;
        fn hm_mac_start_bookmark(bytes: *const u8, len: usize, out_path: *mut c_char, path_cap: usize) -> i32;
        fn hm_mac_setup_menu();
        fn hm_mac_install_url_handler(cb: extern "C" fn(*const c_char));
    }

    static URL_SENDER: std::sync::OnceLock<crate::host::Sender> = std::sync::OnceLock::new();

    extern "C" fn on_mac_url(raw: *const c_char) {
        if raw.is_null() {
            return;
        }
        let s = unsafe { std::ffi::CStr::from_ptr(raw) }.to_string_lossy().into_owned();
        if let Some(send) = URL_SENDER.get() {
            send(crate::host::Msg::DeepLink(s));
        }
    }

    pub fn install_url_handler(send: crate::host::Sender) {
        let _ = URL_SENDER.set(send);
        unsafe { hm_mac_install_url_handler(on_mac_url) };
    }

    fn store_path(data: &Path) -> PathBuf {
        data.join("macos-bookmarks.json")
    }

    fn load_map(data: &Path) -> BTreeMap<String, String> {
        std::fs::read_to_string(store_path(data))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_folder(data: &Path, key: &str, folder: &str) {
        if folder.trim().is_empty() {
            return;
        }
        let Ok(cpath) = CString::new(folder) else { return };
        let mut buf = vec![0u8; 64 * 1024];
        let n = unsafe { hm_mac_create_bookmark(cpath.as_ptr(), buf.as_mut_ptr(), buf.len()) };
        if n <= 0 {
            log::warn!("macos bookmark: could not create security-scoped bookmark for {key}");
            return;
        }
        buf.truncate(n as usize);
        let b64 = base64::engine::general_purpose::STANDARD.encode(&buf);
        let mut map = load_map(data);
        map.insert(key.to_string(), b64);
        if let Ok(json) = serde_json::to_string_pretty(&map) {
            let _ = std::fs::write(store_path(data), json);
        }
    }

    pub fn restore_all(data: &Path) {
        let map = load_map(data);
        for (key, b64) in map {
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64.as_bytes()) else {
                continue;
            };
            let mut path_buf = vec![0 as c_char; 4096];
            let ok = unsafe { hm_mac_start_bookmark(bytes.as_ptr(), bytes.len(), path_buf.as_mut_ptr(), path_buf.len()) };
            if ok != 0 {
                log::info!("macos bookmark: restored security-scoped access for {key}");
            } else {
                log::warn!("macos bookmark: failed to restore access for {key}");
            }
        }
    }

    pub fn setup_menu() {
        unsafe { hm_mac_setup_menu() };
    }
}

#[cfg(not(target_os = "macos"))]
mod sys {
    use std::path::Path;
    pub fn save_folder(_data: &Path, _key: &str, _folder: &str) {}
    pub fn restore_all(_data: &Path) {}
    pub fn setup_menu() {}
    pub fn install_url_handler(_send: crate::host::Sender) {}
}

pub fn save_folder(data: &Path, key: &str, folder: &str) {
    sys::save_folder(data, key, folder);
}

pub fn restore_all(data: &Path) {
    sys::restore_all(data);
}

pub fn setup_macos_menu() {
    sys::setup_menu();
}

pub fn install_macos_url_handler(send: crate::host::Sender) {
    sys::install_url_handler(send);
}
