//! What the running app can say about itself (see `csrc/probe.m`): memory, heat, device, MetalFX,
//! and a picture of the screen. Used by the self-test flags `--bench` and `--shot`.

use std::ffi::{CStr, CString, c_char, c_int};

unsafe extern "C" {
    fn hp_footprint() -> u64;
    fn hp_available() -> u64;
    fn hp_thermal() -> c_int;
    fn hp_low_power_mode() -> c_int;
    fn hp_age_s() -> f64;
    fn hp_info(dst: *mut c_char, cap: usize);
    fn hp_device_name(dst: *mut c_char, cap: usize);
    fn hp_sys_font_path(query: *const c_char, dst: *mut c_char, cap: usize) -> c_int;
    fn hp_metalfx_supported() -> c_int;
    fn hp_bg_begin(on_expire: Option<extern "C" fn()>);
    fn hp_bg_end();
    fn hp_screenshot(path: *const c_char) -> c_int;
    fn hp_brightness(f: f32);
    fn hp_brightness_now() -> f32;
    fn hp_brightness_restore_saved() -> f32;
    fn hp_https_get(url: *const c_char, accept: *const c_char, out: *mut u8, cap: isize) -> isize;
    fn hp_show_text(title: *const c_char, body: *const c_char);
}

/// What the app holds, in megabytes, as the system counts it against the limit.
pub fn footprint_mb() -> f64 {
    unsafe { hp_footprint() as f64 / 1048576.0 }
}

/// Megabytes the app may still take before the system ends it.
pub fn available_mb() -> f64 {
    unsafe { hp_available() as f64 / 1048576.0 }
}

pub fn thermal() -> &'static str {
    match unsafe { hp_thermal() } {
        0 => "nominal",
        1 => "fair",
        2 => "serious",
        _ => "critical",
    }
}

/// Raw iOS thermal state: 0=nominal, 1=fair, 2=serious, 3=critical.
pub fn thermal_level() -> i32 {
    unsafe { hp_thermal() }
}

/// True when iOS Low Power Mode is enabled.
pub fn low_power_mode() -> bool {
    unsafe { hp_low_power_mode() != 0 }
}

pub fn age_s() -> f64 {
    unsafe { hp_age_s() }
}

pub fn info() -> String {
    let mut b = vec![0 as c_char; 256];
    unsafe { hp_info(b.as_mut_ptr(), b.len()) };
    unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned()
}

pub fn device_name() -> String {
    let mut b = vec![0 as c_char; 128];
    unsafe { hp_device_name(b.as_mut_ptr(), b.len()) };
    let s = unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().trim().to_string();
    if s.is_empty() { "iPhone".into() } else { s }
}

/// Resolves an Apple system font path on disk via CoreText (`"__system__"` for SF Pro,
/// or a PostScript name like `"HiraginoSans-W3"`).
pub fn sys_font_path(query: &str) -> Option<std::path::PathBuf> {
    let q = CString::new(query).ok()?;
    let mut b = vec![0 as c_char; 512];
    if unsafe { hp_sys_font_path(q.as_ptr(), b.as_mut_ptr(), b.len()) } == 0 {
        return None;
    }
    let s = unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned();
    (!s.is_empty()).then(|| std::path::PathBuf::from(s))
}

/// Some(true/false) when MetalFX answers, None when the system has none.
pub fn metalfx_supported() -> Option<bool> {
    match unsafe { hp_metalfx_supported() } {
        -1 => None,
        0 => Some(false),
        _ => Some(true),
    }
}

/// Saves the screen as a PNG (main thread).
pub fn screenshot(path: &std::path::Path) -> bool {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    CString::new(path.to_string_lossy().as_bytes()).map(|p| unsafe { hp_screenshot(p.as_ptr()) } != 0).unwrap_or(false)
}

/// Asks the system for extra time to finish what runs (downloads, a library check) after the app left the front.
pub fn background_time(on: bool) {
    background_time_with_expire(on, None);
}

/// Like [`background_time`], invoking `on_expire` on the main thread right before iOS ends the
/// background grace window so the app can flush progress and hand unfinished updates off to `BGProcessingTask`.
pub fn background_time_with_expire(on: bool, on_expire: Option<extern "C" fn()>) {
    unsafe { if on { hp_bg_begin(on_expire) } else { hp_bg_end() } }
}

/// Sets the screen's brightness (0..1) for the player; a negative number gives back the person's own.
pub fn brightness(frac: f32) {
    unsafe { hp_brightness(frac) }
}

/// Shows a sheet with text to select and copy.
pub fn show_text(title: &str, body: &str) {
    let c = |s: &str| std::ffi::CString::new(s.replace('\0', "")).unwrap_or_default();
    unsafe { hp_show_text(c(title).as_ptr(), c(body).as_ptr()) }
}

/// One HTTPS fetch with the system's own client (HTTP/2), for the secure address lookup.
pub fn https_get_dns(url: &str) -> Result<Vec<u8>, String> {
    let u = std::ffi::CString::new(url).map_err(|e| e.to_string())?;
    let a = std::ffi::CString::new("application/dns-message").unwrap();
    let mut buf = vec![0u8; 8192];
    let n = unsafe { hp_https_get(u.as_ptr(), a.as_ptr(), buf.as_mut_ptr(), buf.len() as isize) };
    if n < 0 {
        return Err("the system's web client got no answer".into());
    }
    buf.truncate(n as usize);
    Ok(buf)
}

/// The screen's brightness now, for the log.
pub fn brightness_now() -> f32 {
    unsafe { hp_brightness_now() }
}

/// Puts back a brightness level an earlier run saved and was ended before restoring (none: nothing is touched).
pub fn restore_saved_brightness() -> Option<f32> {
    let v = unsafe { hp_brightness_restore_saved() };
    (v > 0.0).then_some(v)
}
