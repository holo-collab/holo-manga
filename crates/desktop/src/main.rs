//! Holo Manga on Windows, Linux and macOS: the shared app in a desktop window,
//! running converted Mihon and Aniyomi extensions in-process via JavaScript (QuickJS / JavaScriptCore).

// A window program on Windows: no console window opens beside it.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod addons;
#[cfg(not(feature = "appstore"))]
mod app_update;
#[cfg(feature = "appstore")]
mod app_update {
    use std::path::{Path, PathBuf};
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct AppliedUpdate {
        pub restart_needed: bool,
        pub exit_immediately: bool,
        pub relaunch_path: Option<PathBuf>,
        pub note: String,
    }
    pub fn wait_for_relaunch_parent() {}
    pub fn cleanup_old_binary(_data: &Path) {}
    pub fn relaunch_at(_path: Option<&Path>) -> Result<(), String> {
        Err("Updates are managed by the App Store.".into())
    }
}
mod awake;
mod bookmarks;
mod browser;
mod bundle;
mod episodes;
mod hdr_window;
mod icon;
mod mac_icon;
mod native_net;
use holo_js_host::relay;
mod tl_pack;
#[cfg(not(feature = "appstore"))]
mod torrentio;
mod tracking;
mod tracking_gate;
mod sync;
mod translator;
#[cfg(target_os = "linux")]
mod menu_entry;
mod big_host_focus;
mod big_start;
mod logfile;
mod pad;
mod host;
mod clipboard;
mod input;
mod pickers;
#[cfg(any(target_os = "linux", windows))]
mod rtx_files;
mod player;
#[cfg(video)]
mod video;
mod prompt;
mod reduce_motion;
mod single_instance;
mod ble;
mod local_server;
mod script;
mod settings_panel;
use holo_sharpen as sharpen;

/// Asks NVIDIA's Windows driver for the NVIDIA card on laptops with two graphics chips
/// (exported by build.rs).
#[cfg(windows)]
#[unsafe(no_mangle)]
#[used]
pub static NvOptimusEnablement: u32 = 1;
/// The same for AMD's driver.
#[cfg(windows)]
#[unsafe(no_mangle)]
#[used]
pub static AmdPowerXpressRequestHighPerformance: u32 = 1;

use host::{Host, Msg};
use input::{TextKey, Touch, Velocity, Wheel};
use manga_core::db::MangaDb;
use manga_core::model::MangaItem;
use manga_core::ui::{AppCmd, AppState, PendingPrivateAction};
use manga_draw::batch::Batch;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};
use manga_ui::draw_ui;
use prompt::{Answer, Prompt};
use settings_panel::{Action, Hit, SettingsPanel};

/// The dialog that types a source setting's text.
const SETTING_TEXT: i32 = 9001;
use script::{ScriptKey, Step};
use std::collections::VecDeque;
use manga_platform::Gl;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

/// The picture store: 80 cover slots to start (10 a row), growing up to 510 slots when a big
/// library or window needs more; older covers make way after that.
fn renderer_config(gl: &Gl) -> RendererConfig {
    let max_tex = manga_platform::gpu::max_texture_size(gl).max(2048);
    RendererConfig {
        image_atlas: (3200.min(max_tex), 2560.min(max_tex)),
        image_atlas_max_h: 16384.min(max_tex),
        glyph_atlas: (2048, 1024),
    }
}

use manga_core::time::{local_utc_offset_ms, now_ms_u64 as now_ms};
#[cfg(test)]
use manga_core::time::offset_from_windows_bias;

/// The local date and time now: (year, month, day, hour, minute).
fn local_time() -> (i32, u32, u32, u32, u32) {
    date_of(now_ms() as i64 + local_utc_offset_ms())
}

/// Milliseconds since 1970 to (year, month, day, hour, minute).
fn date_of(ms: i64) -> (i32, u32, u32, u32, u32) {
    let days = ms.div_euclid(86_400_000);
    let mins = ms.rem_euclid(86_400_000) / 60_000;
    // Days since 1970 to a calendar date (Howard Hinnant's method).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = (yoe + era * 400 + if m <= 2 { 1 } else { 0 }) as i32;
    (y, m, d, (mins / 60) as u32, (mins % 60) as u32)
}

/// Where the app keeps its library, extensions and covers.
/// The page upscaler the settings ask for: NVIDIA RTX once its files are here (until then,
/// Real-ESRGAN), else the chosen model.
fn sharpen_model(st: &manga_core::ui::AppState, realesrgan: bool) -> sharpen::Model {
    #[cfg(any(target_os = "linux", windows))]
    if st.sharpen_with_rtx() {
        let data = data_dir();
        return if rtx_files::ready(&data) { sharpen::Model::Rtx(rtx_files::libs(&data)) } else { sharpen::Model::RealEsrgan };
    }
    if st.sharpen_with_apple() {
        return sharpen::Model::AppleAi;
    }
    if realesrgan { sharpen::Model::RealEsrgan } else { sharpen::Model::Xlsr }
}

fn data_dir() -> PathBuf {
    data_dir_from(&|k| std::env::var_os(k))
}

/// The data folder, from these environment settings. On Linux (including inside a Flatpak
/// sandbox), follows `XDG_DATA_HOME`, falling back to `~/.local/share`.
fn data_dir_from(env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> PathBuf {
    if let Some(d) = env("HOLO_DATA") {
        return d.into();
    }
    let home = || env("HOME").map(PathBuf::from).unwrap_or_default();
    if cfg!(windows) {
        env("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(home).join("Holo Manga")
    } else if cfg!(target_os = "macos") {
        home().join("Library/Application Support/Holo Manga")
    } else {
        env("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share")).join("holo-manga")
    }
}

/// What the window calls itself, so the task bar matches it to its menu entry: the
/// Flatpak's name inside a Flatpak, whose entry is named after it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn window_app_id(env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> String {
    env("FLATPAK_ID").map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "holo-manga".into())
}

/// The frame-time line for the log: with the switch (`HOLO_FRAME_LOG`, read once at start) on,
/// the mean of every 30 frames; with it off, nothing is kept and nothing asked of the system.
struct FrameLog {
    on: bool,
    ms: Vec<f64>,
}

impl FrameLog {
    fn new(on: bool) -> Self {
        FrameLog { on, ms: Vec::new() }
    }

    fn record(&mut self, took_ms: f64) -> Option<String> {
        if !self.on {
            return None;
        }
        self.ms.push(took_ms);
        if self.ms.len() < 30 {
            return None;
        }
        let mean = self.ms.iter().sum::<f64>() / self.ms.len() as f64;
        let max = self.ms.iter().cloned().fold(0.0, f64::max);
        let line = format!("frame time: mean {mean:.1} ms, max {max:.1} ms over {} frames", self.ms.len());
        self.ms.clear();
        Some(line)
    }
}

/// Whether HOLO_HDR_STAGE makes the window count as HDR-capable: never in a release build.
#[cfg_attr(not(video), allow(dead_code))]
fn hdr_stage_forced(debug: bool, switch_set: bool) -> bool {
    debug && switch_set
}

/// What the person is told when no graphics system could open the window.
fn startup_failure_message(reason: &str, log: Option<&Path>) -> String {
    let no_system = ["Failed to create surface", "can't draw into the window", "graphics chip", "no graphics system", "adapter"];
    let why = if no_system.iter().any(|k| reason.contains(k)) {
        "No graphics system on this computer could draw the window. Updating the graphics driver usually fixes this.".to_string()
    } else {
        reason.to_string()
    };
    let details = match log {
        Some(p) => format!("The details are in {}.", p.display()),
        None => "The details are in the program's log.".to_string(),
    };
    format!("Holo Manga couldn't open its window.\n\n{why}\n\n{details}")
}

/// Tells the person with the system's own message box (Windows and the Mac, where a program
/// started from the desktop has no terminal); Linux prints it to the terminal.
fn show_startup_failure(text: &str) {
    #[cfg(target_os = "macos")]
    {
        // On the main thread, as the Mac needs; a plain alert with one OK button.
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Holo Manga").set_description(text).set_buttons(rfd::MessageButtons::Ok).show();
    }
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
        }
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        const MB_OK_ICONERROR: u32 = 0x10;
        // SAFETY: two NUL-ended strings that outlive the call; no owner window.
        unsafe {
            MessageBoxW(0, wide(text).as_ptr(), wide("Holo Manga").as_ptr(), MB_OK_ICONERROR);
        }
    }
    eprintln!("{text}");
}

/// The program's exit code when it could not open its window (not 0, which means all went well).
const STARTUP_FAILED_CODE: i32 = 1;

/// The graphics systems to try, in order, one at a time (`None` = whatever wgpu picks, or what
/// `WGPU_BACKEND` names). On Windows, with nothing forced: Vulkan, then DX12, then OpenGL.
fn graphics_tries(windows: bool, forced: bool) -> Vec<Option<wgpu::Backends>> {
    if windows && !forced {
        vec![Some(wgpu::Backends::VULKAN), Some(wgpu::Backends::DX12), Some(wgpu::Backends::GL)]
    } else {
        vec![None]
    }
}

/// Runs `start` for each system in turn and keeps the first that works. A system fails when it
/// has no graphics chip to offer or the window can't be drawn into; either way the next one
/// gets its turn, and the one before it is gone (dropped) by then.
fn first_graphics_that_works<T>(tries: &[Option<wgpu::Backends>], mut start: impl FnMut(Option<wgpu::Backends>) -> Result<T, String>) -> Result<T, String> {
    let mut last = Err("no graphics system".to_string());
    for t in tries {
        last = start(*t);
        if last.is_ok() {
            break;
        }
    }
    last
}

/// The bot-check window program: inside macOS `Contents/Helpers/holo-browser` when bundled,
/// unpacked with the other parts, or beside this one, unless HOLO_BROWSER names another.
fn browser_program(parts: Option<&Path>) -> PathBuf {
    if !cfg!(all(target_os = "macos", feature = "appstore"))
        && let Some(p) = std::env::var_os("HOLO_BROWSER")
    {
        return p.into();
    }
    let name = if cfg!(windows) { "holo-browser.exe" } else { "holo-browser" };
    if cfg!(target_os = "macos")
        && let Some(helper) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("../Helpers").join(name)))
            .filter(|p| p.is_file())
    {
        return helper;
    }
    if let Some(p) = parts {
        return p.join(name);
    }
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name))).unwrap_or_else(|| name.into())
}

/// mpv's engine for the app's own player: HOLO_MPV_LIB if set; on Windows the LGPL build
/// that comes with the app, unpacked with the other parts or beside the program; on the Mac
/// the LGPL build in the app's Frameworks folder. None uses the system's (Linux).
fn mpv_library(parts: Option<&Path>) -> Option<PathBuf> {
    if cfg!(all(target_os = "macos", feature = "appstore")) {
        return None;
    }
    if let Some(p) = std::env::var_os("HOLO_MPV_LIB") {
        return Some(p.into());
    }
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    if cfg!(target_os = "macos") {
        // Inside the app: Contents/Frameworks, beside Contents/MacOS.
        return exe_dir.map(|d| d.join("../Frameworks/libmpv.dylib")).filter(|p| p.is_file());
    }
    if !cfg!(windows) {
        return None;
    }
    let beside = exe_dir.map(|d| d.join("libmpv-2.dll"));
    parts.map(|p| p.join("libmpv-2.dll")).into_iter().chain(beside).find(|p| p.is_file())
}

/// Slim LGPL FFmpeg helper (`holo-ffmpeg.dll` / `libholo_ffmpeg.so` / `libholo_ffmpeg.dylib`),
/// unpacked beside the parts, in macOS `Contents/Frameworks`, next to the program, or in the
/// local dev bundle cache.
fn holo_ffmpeg_library(parts: Option<&Path>) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "holo-ffmpeg.dll"
    } else if cfg!(target_os = "macos") {
        "libholo_ffmpeg.dylib"
    } else {
        "libholo_ffmpeg.so"
    };
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    if cfg!(all(target_os = "macos", feature = "appstore")) {
        // Mac App Store sandbox: strictly load only the signed framework inside our own bundle.
        return exe_dir.map(|d| d.join("../Frameworks").join(name)).filter(|p| p.is_file());
    }
    if let Some(p) = std::env::var_os("HOLO_FFMPEG_LIB") {
        return Some(p.into());
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos")
        && let Some(d) = exe_dir.as_ref()
    {
        candidates.push(d.join("../Frameworks").join(name));
    }
    if let Some(p) = parts {
        candidates.push(p.join(name));
    }
    if let Some(d) = exe_dir.as_ref() {
        candidates.push(d.join(name));
    }
    if cfg!(target_os = "linux") {
        candidates.push(PathBuf::from("/usr/lib/holo-manga").join(name));
    }
    if !cfg!(windows) {
        let cache = std::env::var_os("HOLO_BUNDLE_CACHE")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/holo-bundle")));
        if let Some(c) = cache {
            candidates.push(c.join(name));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Saves this frame's picture for a test script.
fn save_shot(gl: &Gl, (w, h): (u32, u32), file: &Path) {
    let px = gl.capture((w, h));
    match image::save_buffer(file, &px, w, h, image::ColorType::Rgba8) {
        Ok(()) => log::info!("saved {}", file.display()),
        Err(e) => log::warn!("couldn't save {}: {e}", file.display()),
    }
}

/// Opens an address in the computer's own browser.
/// Private manga stay out of screenshots and screen sharing, as the phone keeps them out of
/// its screenshots. Windows and the Mac can do this for a window; Linux desktops have no
/// such request.
fn hide_from_capture(window: &Window, on: bool) {
    #[cfg(windows)]
    {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        #[link(name = "user32")]
        unsafe extern "system" {
            fn SetWindowDisplayAffinity(hwnd: isize, affinity: u32) -> i32;
        }
        const WDA_NONE: u32 = 0;
        const WDA_MONITOR: u32 = 1; // older Windows: shows black instead of leaving the window out
        const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;
        if let Ok(h) = window.window_handle()
            && let RawWindowHandle::Win32(w) = h.as_raw()
        {
            let hwnd = w.hwnd.get();
            unsafe {
                if !on {
                    SetWindowDisplayAffinity(hwnd, WDA_NONE);
                } else if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0 {
                    SetWindowDisplayAffinity(hwnd, WDA_MONITOR);
                }
            }
        }
    }
    // The Mac leaves a window out of screenshots and screen sharing when asked.
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSView, NSWindowSharingType};
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(h) = window.window_handle()
            && let RawWindowHandle::AppKit(a) = h.as_raw()
        {
            // SAFETY: winit's view, used on the window's own (main) thread.
            let view: &NSView = unsafe { a.ns_view.cast().as_ref() };
            if let Some(w) = view.window() {
                w.setSharingType(if on { NSWindowSharingType::None } else { NSWindowSharingType::ReadOnly });
            }
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (window, on);
}

/// The window's small and big pictures for the given system theme (`dark`).
#[cfg(windows)]
fn windows_icons(dark: bool) -> (Option<winit::window::Icon>, Option<winit::window::Icon>) {
    let small = winit::window::Icon::from_rgba(icon::rgba_themed(dark, 24), 24, 24).ok();
    let big = winit::window::Icon::from_rgba(icon::rgba_themed(dark, 48), 48, 48).ok();
    (small, big)
}

/// Gives the window its themed pictures again, which makes the task bar look at them again.
#[cfg(windows)]
fn set_window_pictures_again(window: &Window, dark: bool) {
    use winit::platform::windows::WindowExtWindows;
    let (small, big) = windows_icons(dark);
    window.set_window_icon(small);
    window.set_taskbar_icon(big);
}

/// Updates the running window (and taskbar on Windows) icon when the system light/dark theme is known.
fn apply_themed_window_icons(window: &Window, dark: bool) {
    #[cfg(windows)]
    set_window_pictures_again(window, dark);
    #[cfg(target_os = "linux")]
    window.set_window_icon(winit::window::Icon::from_rgba(icon::rgba_themed(dark, 64), 64, 64).ok());
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = (window, dark);
}

/// The desktop's open-source licenses page, made by `tools/gen-licenses.py --desktop`.
static LICENSES: &str = include_str!("../assets/licenses.html");

/// What the browser opens for a page the app asks for: the phone's built-in licenses page
/// becomes the desktop's, written into the data folder; other pages stay as they are.
fn desktop_page(url: &str, data: &Path) -> String {
    if url != "file:///android_asset/licenses.html" {
        return url.to_string();
    }
    let out = data.join("licenses.html");
    let write = std::fs::create_dir_all(data).and_then(|_| std::fs::write(&out, LICENSES));
    if let Err(e) = write {
        log::warn!("couldn't write the licenses page: {e}");
    }
    out.display().to_string()
}

/// What opens an address in the browser: the program and its arguments. On Windows the one
/// argument is the whole text after `cmd`, passed as it is (see `windows_start_args`).
fn browser_command(url: &str) -> (String, Vec<String>) {
    if cfg!(windows) {
        ("cmd".to_string(), vec![windows_start_args(url)])
    } else if cfg!(target_os = "macos") {
        ("open".to_string(), vec![url.to_string()])
    } else {
        ("xdg-open".to_string(), vec![url.to_string()])
    }
}

/// Windows' `cmd /c start "" "<address>"`: the address stays inside quotes, so `cmd` does not
/// read its `&` as the start of another command (a sign-in address has several).
fn windows_start_args(url: &str) -> String {
    // A quote would end the quoted address early and let the rest run as a command.
    format!("/c start \"\" \"{}\"", url.replace('"', "%22"))
}

/// The one line the log gets when the browser cannot be opened: the site's name and nothing
/// of the address (a sign-in address carries the sign-in's secrets).
fn open_failure_line(url: &str, _err: &std::io::Error) -> String {
    let host = url.split_once("://").map_or(url, |(_, rest)| rest).split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("");
    format!("could not open the browser for {host}")
}

/// Opens `url` with `spawn` (the program and its arguments); a failure is logged by name only.
fn open_with(url: &str, spawn: impl FnOnce(&str, &[String]) -> std::io::Result<()>) {
    let (program, args) = browser_command(url);
    if let Err(e) = spawn(&program, &args) {
        log::warn!("{}", open_failure_line(url, &e));
    }
}

fn open_in_browser(url: &str) {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn hm_mac_open_url(raw: *const std::ffi::c_char) -> std::ffi::c_int;
        }
        if let Ok(c) = std::ffi::CString::new(url) {
            if unsafe { hm_mac_open_url(c.as_ptr()) } == 0 {
                log::warn!("{}", open_failure_line(url, &std::io::Error::other("NSWorkspace openURL failed")));
            }
        }
        return;
    }
    #[cfg(not(target_os = "macos"))]
    open_with(url, |program, args| {
        let mut cmd = std::process::Command::new(program);
        #[cfg(windows)]
        {
            // The whole text after `cmd`, as it is: `&` stays inside the quotes.
            use std::os::windows::process::CommandExt;
            cmd.raw_arg(&args[0]);
        }
        #[cfg(not(windows))]
        cmd.args(args);
        cmd.spawn().map(|_| ())
    });
}

/// The window and its drawing. Fields go in this order on purpose: the drawing is let go
/// before the surface, and the surface before the window.
struct Gfx {
    renderer: Renderer,
    pages: PagePass,
    /// Copies the app and the HDR video into the window while it is in HDR10.
    hdr: Option<manga_platform::gpu::HdrOut>,
    gl: Gl,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    adapter: wgpu::Adapter,
    adapter_name: String,
    gpu_tier: manga_platform::GlassTier,
    /// The window's ordinary format, and its HDR10 one if the screen takes it.
    sdr_format: wgpu::TextureFormat,
    hdr_format: Option<wgpu::TextureFormat>,
    window: Arc<Window>,
}

/// The first window: 1280 x 820, made smaller to leave room for the task bar and the title
/// on a smaller screen.
fn window_size(screen: Option<(f64, f64)>) -> (f64, f64) {
    match screen {
        Some((w, h)) => ((w * 0.9).min(1280.0), (h * 0.82).min(820.0)),
        None => (1280.0, 820.0),
    }
}

/// The setting's choice of what gives way, as the player knows it.
#[cfg(video)]
fn engine_give_way(g: manga_core::model::GiveWay) -> holo_rtx_player::engine::GiveWay {
    match g {
        manga_core::model::GiveWay::Sharpness => holo_rtx_player::engine::GiveWay::Sharpness,
        manga_core::model::GiveWay::SmoothMotion => holo_rtx_player::engine::GiveWay::SmoothMotion,
    }
}

/// The window's size (in points) and whether it was maximised, kept in `window.txt` in
/// the data folder when the app closes, for the next start.
#[derive(Debug, Clone, Copy, PartialEq)]
struct WindowPlace {
    w: f64,
    h: f64,
    maximised: bool,
}

impl WindowPlace {
    fn to_text(self) -> String {
        format!("{} {} {}", self.w.round(), self.h.round(), self.maximised as u8)
    }

    fn read(text: &str) -> Option<WindowPlace> {
        let mut it = text.split_whitespace();
        let (w, h): (f64, f64) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?);
        let maximised = it.next()? == "1";
        (w >= 320.0 && h >= 240.0).then_some(WindowPlace { w, h, maximised })
    }

    /// No bigger than the screen, when the screen's size is known.
    fn fitted(self, screen: Option<(f64, f64)>) -> WindowPlace {
        match screen {
            Some((sw, sh)) => WindowPlace { w: self.w.min(sw), h: self.h.min(sh), ..self },
            None => self,
        }
    }

    fn file() -> PathBuf {
        data_dir().join("window.txt")
    }
}

#[cfg(test)]
mod graphics_start_tests {
    use super::{first_graphics_that_works, graphics_tries, hdr_stage_forced, FrameLog};

    #[test]
    fn the_frame_log_says_nothing_unless_it_was_switched_on_at_start() {
        let mut off = FrameLog::new(false);
        assert!((0..100).all(|_| off.record(4.0).is_none()));
        assert!(off.ms.is_empty(), "nothing is kept when it is off");
        let mut on = FrameLog::new(true);
        assert!((0..29).all(|_| on.record(4.0).is_none()));
        let line = on.record(10.0).expect("a line after 30 frames");
        assert!(line.contains("max 10.0 ms") && line.contains("30 frames"), "{line}");
        assert!(on.ms.is_empty());
    }
    use wgpu::Backends;

    #[test]
    fn the_hdr_stage_switch_works_in_debug_builds_only() {
        assert!(hdr_stage_forced(true, true));
        assert!(!hdr_stage_forced(true, false));
        assert!(!hdr_stage_forced(false, true), "a release build ignores the switch");
    }

    #[test]
    fn windows_tries_vulkan_then_dx12_then_opengl_and_a_forced_choice_is_left_alone() {
        assert_eq!(graphics_tries(true, false), vec![Some(Backends::VULKAN), Some(Backends::DX12), Some(Backends::GL)]);
        assert_eq!(graphics_tries(true, true), vec![None]);
        assert_eq!(graphics_tries(false, false), vec![None]);
    }

    #[test]
    fn when_nothing_can_draw_the_window_the_person_is_told_in_everyday_words_and_the_exit_is_not_zero() {
        let log = std::path::Path::new("C:\\Users\\a\\AppData\\Local\\Holo Manga\\log.txt");
        let m = super::startup_failure_message("can't draw into the window: Failed to create surface for any enabled backend: {}", Some(log));
        assert!(m.starts_with("Holo Manga couldn't open its window."), "{m}");
        assert!(m.contains("No graphics system on this computer could draw the window"), "plain reason: {m}");
        assert!(m.contains("log.txt"), "says where the details are: {m}");
        assert!(!m.contains("{}") && !m.contains("backend:"), "no raw error text in the words: {m}");
        let plain = super::startup_failure_message("the window wasn't made: os error 5", None);
        assert!(plain.contains("the window wasn't made: os error 5"), "{plain}");
        assert_ne!(super::STARTUP_FAILED_CODE, 0);
    }

    #[test]
    fn a_system_that_cannot_draw_into_the_window_hands_over_to_the_next_one_at_a_time() {
        let tries = graphics_tries(true, false);
        let mut seen = Vec::new();
        let got = first_graphics_that_works(&tries, |b| {
            seen.push(b);
            if b == Some(Backends::GL) { Ok("gl") } else { Err("can't draw into the window".to_string()) }
        });
        assert_eq!(got, Ok("gl"));
        assert_eq!(seen, tries);
        let mut calls = 0;
        let first = first_graphics_that_works(&tries, |_| {
            calls += 1;
            Ok(calls)
        });
        assert_eq!(first, Ok(1));
        assert_eq!(first_graphics_that_works::<()>(&tries, |_| Err("none".into())), Err("none".to_string()));
    }
}

#[cfg(test)]
mod window_tests {
    #[test]
    fn the_window_comes_back_the_size_it_was_closed_at_and_maximised_if_it_was() {
        let saved = super::WindowPlace { w: 1500.0, h: 900.0, maximised: true };
        assert_eq!(super::WindowPlace::read(&saved.to_text()), Some(saved));
        assert_eq!(super::WindowPlace::read("nonsense"), None);
        assert_eq!(super::WindowPlace::read("10 10 0"), None, "too small to be a real window");
        let fits = super::WindowPlace { w: 5000.0, h: 3000.0, maximised: false }.fitted(Some((1920.0, 1080.0)));
        assert!(fits.w <= 1920.0 && fits.h <= 1080.0, "never bigger than the screen: {fits:?}");
    }

    #[test]
    fn the_first_window_fits_the_screen() {
        assert_eq!(super::window_size(None), (1280.0, 820.0), "screen unknown (Wayland)");
        assert_eq!(super::window_size(Some((2560.0, 1440.0))), (1280.0, 820.0));
        let (w, h) = super::window_size(Some((1280.0, 800.0)));
        assert!(w <= 1280.0 * 0.92 && h <= 800.0 * 0.85, "{w} x {h}");
        assert!(w >= 900.0, "still wide enough for the sidebar layout");
    }
}

/// Picks the desktop graphics adapter cleanly (matching `manga_platform::gpu::adapter`) while
/// requesting `VULKAN_EXTERNAL_MEMORY_WIN32` on Windows when supported for zero-copy D3D11VA -> Vulkan video.
async fn request_desktop_adapter(instance: &wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: surface,
            apply_limit_buckets: false,
        })
        .await
        .map_err(|e| format!("no graphics chip found: {e}"))?;
    let mut required_features = wgpu::Features::empty();
    if cfg!(windows) && adapter.features().contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_WIN32) {
        required_features |= wgpu::Features::VULKAN_EXTERNAL_MEMORY_WIN32;
        log::info!("enabled Vulkan Win32 external memory sharing for zero-copy hardware video");
    }
    if cfg!(target_os = "linux") && adapter.features().contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF) {
        required_features |= wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
        log::info!("enabled Vulkan DMA-BUF external memory sharing for zero-copy VAAPI video");
    }
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features,
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            experimental_features: Default::default(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: Default::default(),
        })
        .await
        .map_err(|e| format!("the graphics chip wouldn't start: {e}"))?;
    Ok((adapter, device, queue))
}

impl Gfx {
    fn new(el: &ActiveEventLoop) -> Result<Gfx, String> {
        let icon = winit::window::Icon::from_rgba(icon::rgba(64), 64, 64).ok();
        let saved = std::fs::read_to_string(WindowPlace::file()).ok().and_then(|t| WindowPlace::read(&t));
        let attrs = Window::default_attributes()
            .with_title("Holo Manga")
            .with_inner_size({
                let screen = el.primary_monitor().map(|m| m.size().to_logical::<f64>(m.scale_factor())).map(|s| (s.width, s.height));
                let (w, h) = match saved {
                    Some(p) => (p.fitted(screen).w, p.fitted(screen).h),
                    None => window_size(screen),
                };
                LogicalSize::new(w, h)
            })
            .with_maximized(saved.is_some_and(|p| p.maximised))
            // Smaller than this, the screens have no room for their buttons.
            .with_min_inner_size(LogicalSize::new(480.0, 360.0))
            .with_window_icon(icon);
        // Windows takes the task bar's larger picture separately; without it the task bar shows
        // its plain program picture.
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            let (small, big) = windows_icons(true);
            WindowAttributesExtWindows::with_taskbar_icon(attrs.with_window_icon(small), big)
        };
        // Wayland names the app (for the task bar and a .desktop file) instead of taking an icon.
        #[cfg(target_os = "linux")]
        let attrs = {
            let app_id = window_app_id(&|k| std::env::var_os(k));
            winit::platform::wayland::WindowAttributesExtWayland::with_name(attrs, &app_id, &app_id)
        };
        let window = Arc::new(el.create_window(attrs).map_err(|e| format!("the window wasn't made: {e}"))?);
        let window_made = Instant::now();
        // WGPU_BACKEND=vulkan|dx12|metal|gl picks the graphics system when the default misbehaves.
        // On Windows one system at a time (Vulkan, DX12, then OpenGL): with both started together the
        // task bar shows Windows' plain program picture instead of ours.
        let handle = || Box::new(el.owned_display_handle());
        let tries = graphics_tries(cfg!(windows), std::env::var_os("WGPU_BACKEND").is_some());
        let found = first_graphics_that_works(&tries, |backends| {
            let mut desc = wgpu::InstanceDescriptor::new_with_display_handle(handle());
            if let Some(b) = backends {
                desc.backends = b;
            }
            desc.flags |= wgpu::InstanceFlags::DISCARD_HAL_LABELS;
            desc.backend_options.gl.debug_fns = wgpu::GlDebugFns::Disabled;
            let instance = wgpu::Instance::new(desc.with_env());
            let surface = instance.create_surface(window.clone()).map_err(|e| format!("can't draw into the window: {e}"))?;
            let (a, d, q) = pollster::block_on(request_desktop_adapter(&instance, Some(&surface)))?;
            let size = window.inner_size();
            if surface.get_default_config(&a, size.width.max(1), size.height.max(1)).is_none() {
                return Err("this graphics chip can't draw into the window".to_string());
            }
            Ok((instance, surface, a, d, q))
        });
        let (_instance, surface, adapter, device, queue) = found?;
        let info = adapter.get_info();
        let adapter_name = info.name.clone();
        let gpu_tier = manga_platform::classify_gpu(
            &adapter_name,
            info.device_type == wgpu::DeviceType::Cpu,
            info.device_type == wgpu::DeviceType::DiscreteGpu,
        );
        log::info!("drawing with {} on {:?} (glass_tier={:?}, waited {} ms)", adapter_name, info.backend, gpu_tier, window_made.elapsed().as_millis());
        GRAPHICS_NAME.with(|n| *n.borrow_mut() = graphics_system_name(info.backend).to_string());
        let size = window.inner_size();
        let (config, caps) = manga_platform::gpu::unorm_surface_config(&adapter, &surface, size.width, size.height)
            .ok_or("this graphics chip can't draw into the window")?;
        let hdr_format = hdr_window::hdr_format(&caps.format_capabilities);
        surface.configure(&device, &config);
        let gl = Gl::new(device, queue, config.format);
        let renderer = Renderer::new(&gl, renderer_config(&gl));
        let pages = PagePass::new(&gl);
        let sdr_format = config.format;
        Ok(Gfx { renderer, pages, hdr: None, gl, surface, config, adapter, adapter_name, gpu_tier, sdr_format, hdr_format, window })
    }

    fn size(&self) -> (u32, u32) {
        let s = self.window.inner_size();
        (s.width.max(1), s.height.max(1))
    }

    /// Puts the window in HDR10 while an HDR video shows, and back in ordinary colour after.
    fn set_hdr(&mut self, on: bool) {
        let (format, space) = match self.hdr_format {
            Some(f) if on => (f, wgpu::SurfaceColorSpace::Bt2100Pq),
            _ => (self.sdr_format, wgpu::SurfaceColorSpace::Auto),
        };
        if self.config.format != format {
            log::info!("the window now shows {}", if format == self.sdr_format { "ordinary colour" } else { "HDR10" });
            self.config.format = format;
            self.config.color_space = space;
            self.surface.configure(&self.gl.device, &self.config);
            if format != self.sdr_format && self.hdr.is_none() {
                self.hdr = Some(manga_platform::gpu::HdrOut::new(&self.gl, format));
            }
        }
    }

    /// What the screen says about HDR now.
    fn screen(&self) -> hdr_window::Screen {
        hdr_window::screen(&self.surface.display_hdr_info(&self.adapter))
    }

    fn resize(&mut self, (w, h): (u32, u32)) {
        if (self.config.width, self.config.height) != (w, h) {
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.gl.device, &self.config);
        }
    }
}

struct App {
    host: Host,
    browser: Arc<browser::Browser>,
    translator: translator::Translator,
    /// The list-site worker; made on the first tracking command, never before.
    tracking: tracking::Tracking,
    sync: sync::SyncWorker,
    local_server: local_server::Manager,
    ble: ble::BleWorker,
    sharpen: sharpen::Worker,
    awake: awake::Awake,
    /// The player's volume, kept from one episode to the next.
    video_volume: f32,
    /// Wheel travel over the video not yet turned into a volume step.
    player_wheel: f32,
    /// Set when the window was hidden at the last draw: the next try waits until then.
    redraw_after: Option<Instant>,
    state: AppState,
    db: MangaDb,
    gfx: Option<Gfx>,
    tier_guard: Option<manga_platform::AutoTierGuard>,
    gpu_key: String,
    last_present: Option<Instant>,
    pending_pages: VecDeque<(String, i32, u32, u32, Vec<u8>)>,
    pending_covers: VecDeque<(String, u32, u32, Vec<u8>)>,
    /// No graphics system could open the window: the program ends with a failure code.
    failed_to_start: bool,
    /// The window's pictures were said again after the first frame (Windows).
    #[cfg(windows)]
    pictures_resent: bool,
    batch: Batch,
    dirty: bool,
    cursor: (f32, f32),
    /// The mouse is over the window (it has moved in and not left).
    cursor_in: bool,
    pressed: bool,
    vel: Velocity,
    wheel: Wheel,
    prompt: Option<Prompt>,
    /// The person's own size setting on top of the screen's.
    scale: f32,
    quit: bool,
    /// Saved pre-swap binary/bundle path for 1-click self-update relaunch.
    update_relaunch_path: Option<PathBuf>,
    /// A test script's steps still to run, and when the next may run.
    script: VecDeque<Step>,
    next_step_ms: u64,
    /// Testing: the time the script's `tick` steps have moved on, for a held press.
    script_skew_ms: u64,
    /// When the system's Reduce motion was last looked at.
    reduce_checked: Instant,
    /// Whether the window has the keyboard focus (controller events only count then).
    focused: bool,
    /// A glide was stepped since the last picture was drawn (one step per picture, however many events come between).
    stepped: bool,
    /// When the monitor's rate was last read for the glide's time step.
    rate_read: Option<Instant>,
    /// The start of the clock the glide's time step is phase-locked on.
    clock0: Instant,
    /// Save the next frame here.
    shot: Option<PathBuf>,
    /// For answers from threads the window starts (file choosers).
    send: host::Sender,
    clipboard: Option<clipboard::Clipboard>,
    /// Ctrl, Shift, Alt and the logo key, as held now.
    mods: winit::keyboard::ModifiersState,
    /// The input method is switched on, and where its word list was last placed.
    ime_on: bool,
    ime_area: Option<(i32, i32)>,
    /// The video playing in the window.
    #[cfg(video)]
    video: Option<holo_rtx_player::engine::Engine>,
    /// The subtitle version last handed to the video.
    video_subs: u64,
    /// The video playing: where it came from (address, title), the picture settings it was
    /// set up with, and whether its player has NVIDIA's libraries.
    video_src: Option<(String, String)>,
    /// The HTTP headers (and cookies) of the video playing (given again when the player restarts).
    video_headers: Vec<(String, String)>,
    /// Hands web video to the player over the system's HTTP/2 stack (started with the first video).
    video_relay: Option<std::sync::Arc<relay::Relay>>,
    /// The separate sound tracks of the video playing (given again when the player restarts).
    video_audio: Vec<(String, String)>,
    video_look: Option<manga_core::model::VideoLook>,
    video_rtx: bool,
    /// NVIDIA's files just arrived: a video waiting for them starts again.
    rtx_files_arrived: bool,
    /// Cancel for NVIDIA's download going now.
    rtx_stop: Arc<addons::Stop>,
    /// The window went full screen for the player, and goes back when it closes.
    player_fullscreen: bool,
    /// Big-screen mode: whether the window was full screen before the mode came on.
    big_was_full: bool,
    /// Big-screen mode: the window is to fill the screen as soon as it exists.
    big_fill_pending: Option<bool>,
    /// The minute (since 1970) the battery and Wi-Fi were last read in big-screen mode.
    big_status_minute: u64,
    /// The pointer is hidden after a controller or key press in big-screen mode.
    pad_hides_pointer: bool,
    /// The block on screenshots the app last asked for (a new window gets it again).
    secure_on: bool,
    frame_log: FrameLog,
    /// The pointer is hidden over the playing video.
    cursor_hidden: bool,
    /// Windows: a hidden window OpenGL sets up on, for the video engine.
    #[cfg(windows)]
    gl_host: Option<Arc<Window>>,
    /// The video's frames are HDR10: the window shows them in HDR.
    hdr_video: bool,
    /// Ordinary white on the HDR screen, in nits (Windows' "SDR content brightness").
    sdr_white: f32,
    /// mpv's engine that came with the app (Windows), for the video.
    mpv_lib: Option<PathBuf>,
    holo_ffmpeg_lib: Option<PathBuf>,
    /// NVIDIA's RTX video files are being downloaded.
    rtx_getting: bool,
    /// A source's settings, open over the app; and the setting being typed, if any.
    settings: Option<SettingsPanel>,
    editing_setting: Option<String>,
    /// The lit target of the window's own dialog or settings panel in big-screen mode, and what
    /// it was lit on (a new dialog, panel or choice list starts at its first target).
    host_focus: big_host_focus::HostFocus,
    host_seen: Option<(big_host_focus::Owner, Option<usize>)>,
}

/// Whether the page under a resting mouse may light up.
/// Applies one edit from the big-screen on-screen keyboard to the open text field (see
/// `big_keyboard.rs`): a letter at the cursor, Backspace, the cursor a letter left or right.
/// Submit gives the field's answer (a dialog's text or password); Close lets an open search
/// box go without searching.
pub fn apply_keyboard_edit(p: &mut Prompt, e: manga_core::ui::KeyboardEdit) -> Option<Answer> {
    use manga_core::ui::KeyboardEdit as E;
    match e {
        E::Insert(s) => p.insert(&s),
        E::Backspace => p.backspace(),
        E::Left => p.edit(prompt::Edit::Left),
        E::Right => p.edit(prompt::Edit::Right),
        E::Submit => return p.submit(),
        // A search box lets typing go back to the page; a dialog is left as it is.
        E::Close => {
            if p.inline.is_some() {
                p.focused = false;
            }
        }
    }
    None
}

/// A real keyboard's Enter in a text field submits it, unless a dialog's Cancel or OK is the lit
/// thing (then Enter presses that button, as the twin does everywhere else). `lit` is the lit
/// target's index in the dialog (the text line is 0); `dialog` is false for a search box.
fn enter_submits(dialog: bool, lit: usize) -> bool {
    !dialog || lit == 0
}

/// While the on-screen keyboard is open the text field still takes a real keyboard's letters,
/// digits, space and Backspace; the keys that would move or press on the keyboard (arrows,
/// Enter, Escape, Tab, Page Up and Down) are left for the big-screen twin instead.
fn field_leaves_to_keyboard(keyboard_open: bool, key: &Key) -> bool {
    keyboard_open
        && matches!(
            key,
            Key::Named(
                NamedKey::ArrowUp
                    | NamedKey::ArrowDown
                    | NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::Enter
                    | NamedKey::Escape
                    | NamedKey::Tab
                    | NamedKey::PageUp
                    | NamedKey::PageDown
            )
        )
}

fn hover_free(prompt: Option<&prompt::Prompt>, settings_open: bool) -> bool {
    prompt.is_none_or(|p| p.inline.is_some()) && !settings_open
}

impl App {
    fn touch(&mut self, t: Touch) {
        let now = now_ms();
        match t {
            Touch::Down(x, y) => self.state.on_touch(0, x, y, now, &self.db),
            Touch::Move(x, y) => self.state.on_touch(1, x, y, now, &self.db),
            Touch::Up { x, y, vx, vy } => {
                self.state.on_touch_up_with_vel(x, y, vx, vy, now, &self.db);
                // The click may have changed the screen under the pointer.
                self.state.hover = None;
                self.hover_at(Some((x, y)));
            }
        }
        self.dirty = true;
    }

    /// The button under the mouse: a hand pointer over it, an arrow elsewhere. None when
    /// the pointer left the window.
    fn hover_at(&mut self, at: Option<(f32, f32)>) {
        let changed = match at {
            Some((x, y)) => self.state.on_pointer_hover(x, y, now_ms()),
            None => self.state.hover.take().is_some(),
        };
        if !changed {
            return;
        }
        self.dirty = true;
        if let Some(g) = self.gfx.as_ref() {
            let icon = if self.state.hover.is_some() { winit::window::CursorIcon::Pointer } else { winit::window::CursorIcon::Default };
            g.window.set_cursor(icon);
        }
    }

    /// A key press: the open prompt takes it first, then going back, full screen and the reader.
    /// With `HOLO_LOG=debug`, says what the controller reader acted on.
    fn log_pad(&mut self) {
        for a in std::mem::take(&mut self.state.big.input.seen) {
            log::debug!("pad: {a:?}");
        }
    }

    fn key(&mut self, key: &Key, text: Option<&str>) {
        self.note_first_input();
        self.key_inner(key, text);
        // A key may have changed the screen under a resting pointer: look again.
        if self.state.hover.take().is_some() {
            self.dirty = true;
        }
        if !self.pressed && self.hover_free() {
            let (x, y) = self.cursor;
            self.state.on_pointer_hover(x, y, now_ms());
        }
        if let Some(g) = self.gfx.as_ref() {
            let icon = if self.state.hover.is_some() { winit::window::CursorIcon::Pointer } else { winit::window::CursorIcon::Default };
            g.window.set_cursor(icon);
        }
    }

    fn key_inner(&mut self, key: &Key, text: Option<&str>) {
        if self.prompt.as_ref().is_some_and(|p| p.focused) {
            self.state.clear_source_feed_focus();
        }
        if self.settings.is_none() && self.prompt.as_ref().is_none_or(|p| p.inline.is_some()) {
            use manga_core::ui::FeedRowKey;
            let row_key = match key {
                Key::Named(NamedKey::Tab) => Some(if self.mods.shift_key() { FeedRowKey::Previous } else { FeedRowKey::Next }),
                Key::Named(NamedKey::Enter | NamedKey::Space) if self.state.source_feed_focus_rect().is_some() => Some(FeedRowKey::Activate),
                Key::Character(c) if c.as_str() == " " && self.state.source_feed_focus_rect().is_some() => Some(FeedRowKey::Activate),
                _ => None,
            };
            if row_key.is_some_and(|k| self.state.source_feed_key(k, &self.db)) {
                if let Some(p) = self.prompt.as_mut().filter(|p| p.inline.is_some()) {
                    p.focused = self.state.screen == manga_core::ui::Screen::SourceBrowse && self.state.source_feed_focus_rect().is_none();
                }
                self.dirty = true;
                return;
            }
        }
        if self.prompt_key(key, text) {
            return;
        }
        // Big-screen mode: the keys are the controller's twin (F10 leaves the mode, Cmd+Esc too on a Mac).
        match input::big_key_route(self.state.big_on(), key, self.mods.shift_key(), cfg!(target_os = "macos") && self.mods.super_key()) {
            input::BigKey::Pass => {}
            input::BigKey::Leave => {
                self.state.set_big_screen(false, true, &self.db);
                self.dirty = true;
                return;
            }
            input::BigKey::Press(b) => {
                use manga_core::ui::PadEvent;
                // The press is a key's, so a field it opens takes the real keyboard.
                self.state.big.from_key = true;
                self.pad_event(PadEvent::Down(b));
                self.pad_event(PadEvent::Up(b));
                self.state.big.from_key = false;
                self.state.big.last_input = manga_core::ui::BigInput::Key;
                self.pad_hides_pointer = true;
                self.log_pad();
                return;
            }
        }
        #[cfg(target_os = "macos")]
        match input::mac_window_key(key, self.mods.super_key(), self.mods.control_key()) {
            Some(input::WindowKey::Close) => {
                self.quit = true;
                return;
            }
            Some(input::WindowKey::Fullscreen) => return self.toggle_fullscreen(),
            _ => {}
        }
        if self.settings.is_none() {
            match input::window_key_for(key, self.ctrl(), self.mods.alt_key()) {
                Some(input::WindowKey::Back) => return self.back(),
                Some(input::WindowKey::Close | input::WindowKey::Fullscreen) => {}
                Some(input::WindowKey::Shortcut(s)) => {
                    if self.state.shortcut(s, &self.db) {
                        self.dirty = true;
                    }
                    return;
                }
                None => {}
            }
            if self.state.screen == manga_core::ui::Screen::Player
                && !self.ctrl()
                && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("m"))
            {
                self.dirty |= self.state.player_toggle_mute(now_ms());
                return;
            }
            // U: the upscaler off and on; I: smooth motion off and on.
            if self.state.screen == manga_core::ui::Screen::Player
                && !self.ctrl()
                && let Key::Character(c) = key
            {
                let now = now_ms();
                if c.eq_ignore_ascii_case("u") {
                    self.dirty |= self.state.player_toggle_upscaler(now, &self.db);
                    return;
                }
                if c.eq_ignore_ascii_case("i") {
                    self.dirty |= self.state.player_toggle_smooth(now, &self.db);
                    return;
                }
            }
            if self.state.screen == manga_core::ui::Screen::Reader
                && self.ctrl()
                && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("s"))
            {
                self.state.save_current_reader_page();
                self.dirty = true;
                return;
            }
        }
        match key {
            Key::Named(NamedKey::Escape) if self.settings.is_none() && self.leave_fullscreen() => {}
            Key::Named(NamedKey::Escape | NamedKey::BrowserBack) => match self.settings.as_mut() {
                Some(p) => {
                    if p.back() {
                        self.settings = None;
                    }
                    self.dirty = true;
                }
                None => self.back(),
            },
            Key::Named(NamedKey::F11) => self.toggle_fullscreen(),
            _ if self.settings.is_some() => {
                // The source settings panel scrolls with the keys too.
                let (w, h, d) = (self.state.window_w(), settings_panel::room_h(&self.state), self.state.density);
                if let (Some(dy), Some(p)) = (input::reader_key_for(key).and_then(|k| input::scroll_for(k, h, d)), self.settings.as_mut()) {
                    p.scroll_by(-dy, w, h, d);
                    self.dirty = true;
                }
            }
            _ => {
                if let Some(k) = input::reader_key_for(key)
                    && (self.state.pick_key(k) || self.state.player_key(k, now_ms()) || self.state.reader_key(k, now_ms() as i64, &self.db))
                {
                    self.dirty = true;
                } else if let Some(dy) = input::reader_key_for(key).and_then(|k| input::scroll_for(k, self.state.height, self.state.density))
                    && self.state.title_info_modal.is_some()
                {
                    if self.state.title_info_scroll_by(-dy) {
                        self.dirty = true;
                    }
                } else if let Some(dy) = input::reader_key_for(key).and_then(|k| input::scroll_for(k, self.state.height, self.state.density))
                    && !matches!(self.state.screen, manga_core::ui::Screen::Player | manga_core::ui::Screen::Reader | manga_core::ui::Screen::NovelReader)
                    && !self.state.modal_open()
                {
                    // Elsewhere the keys scroll the list under the pointer, as the wheel does.
                    let (x, y) = self.cursor;
                    for t in self.wheel.scroll(x, y, 0.0, dy, now_ms()) {
                        self.touch(t);
                    }
                } else if self.state.screen == manga_core::ui::Screen::Player
                    && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("f"))
                {
                    // F, as in most video players: full screen on and off.
                    self.toggle_fullscreen();
                }
            }
        }
    }

    /// The address, headers and sound tracks to give the player: web video through the relay (which asks
    /// the server with the headers), anything else as it is, and also when no HTTP/2 stack is there.
    #[cfg(video)]
    fn through_relay(
        &mut self,
        url: &str,
        headers: Vec<(String, String)>,
        audio: &[(String, String)],
    ) -> (String, Vec<(String, String)>, Vec<(String, String)>) {
        let as_is = |headers| (url.to_string(), headers, audio.to_vec());
        if !relay::is_relayable(url) {
            return as_is(headers);
        }
        if self.video_relay.as_ref().is_none_or(|r| !r.is_alive()) {
            match relay::Relay::start_with_cache(self.host.relay_net(), Some(self.host.cloud_cache())) {
                Ok(r) => {
                    log::info!("video: web video goes to the player through the system's HTTP/2 stack and shared cookie jar");
                    self.video_relay = Some(std::sync::Arc::new(r));
                }
                Err(e) => {
                    log::warn!("video: the relay couldn't start ({e}); the player asks the server itself");
                    return as_is(headers);
                }
            }
        }
        let Some(r) = self.video_relay.as_ref() else { return as_is(headers) };
        let sound = audio.iter().map(|(a, label)| (if relay::is_relayable(a) { r.wrap(a, &headers) } else { a.clone() }, label.clone())).collect();
        (r.wrap(url, &headers), Vec::new(), sound)
    }

    /// Plays a video in the window, replacing any playing.
    #[cfg(video)]
    fn play(&mut self, url: String, title: String, resume_ms: i64, headers: Vec<(String, String)>, audio: Vec<(String, String)>) {
        use holo_rtx_player::engine::{Engine, GlHost, Options};
        self.stop_video();
        let headers_for_restart = headers.clone();
        // What the player is asked to open, for when a site turns it away (cookies and signed query strings stay out).
        log::info!(
            "video: opening {} with headers {:?}",
            url.split('?').next().unwrap_or(""),
            headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("cookie")).collect::<Vec<_>>()
        );
        // Some video servers turn the player library's HTTP/1.1 away: web video goes through the relay.
        let (play_url, headers, play_audio) = self.through_relay(&url, headers, &audio);
        let Some(g) = self.gfx.as_ref() else { return };
        let (w, h) = g.size();
        let wgpu_host = Some(holo_rtx_player::engine::WgpuHost {
            device: g.gl.device.clone(),
            queue: g.gl.queue.clone(),
            backend: g.adapter.get_info().backend,
        });
        let refresh = g.window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).map(|mhz| mhz as f64 / 1000.0);
        #[cfg(windows)]
        let host = {
            use winit::raw_window_handle::HasWindowHandle;
            let Some(window) = self
                .gl_host
                .as_ref()
                .or(Some(&g.window))
                .and_then(|w| w.window_handle().ok())
                .map(|h| h.as_raw())
            else {
                self.state.on_playback_error("The video can't start: no window handle available");
                return;
            };
            GlHost { window }
        };
        #[cfg(not(windows))]
        let host = GlHost {};
        let rtx = self.rtx_libs();
        let s = &self.state.settings;
        let frames = if s.player_smooth_method.rtx_frames(s.player_smooth, rtx.is_some()) { s.player_smooth } else { 0 };
        let dir = data_dir().join("shaders");
        // HDR: NVIDIA's effect runs in the player; the window's HDR format was found at start.
        let screen = self.gfx.as_ref().map(|g| g.screen());
        let hdr = (rtx.is_some() && self.state.rtx_hdr_on() && self.hdr_capable())
            .then(|| holo_rtx_player::engine::hdr_peak(screen.and_then(|s| s.peak)));
        if let Some(sc) = screen {
            self.sdr_white = sc.sdr_white;
            self.state.hdr_screen = sc.hdr_on;
        }
        let s = &self.state.settings;
        // The app's own FSR and NIS work on ordinary frames, not HDR ones.
        let app_up = if hdr.is_some() { None } else { player::app_upscaler(&s.player_upscaler) };
        let mpv_up = player::mpv_upscaler(&s.player_upscaler);
        if mpv_up != "off" && !mpv_up.is_empty() && let Err(e) = player::write_shaders(&dir) {
            log::warn!("couldn't write the player's shaders: {e}");
        }
        let look = player::look_args(mpv_up, s.player_smooth, &dir, frames > 0, refresh, s.player_subs_on);
        let (mut set, mut lists) = holo_rtx_player::engine::mpv_options(&look);
        for (k, v) in headers {
            if k.eq_ignore_ascii_case("user-agent") {
                set.push(("user-agent".into(), v));
            } else if k.eq_ignore_ascii_case("referer") || k.eq_ignore_ascii_case("referrer") {
                set.push(("referrer".into(), v));
            } else if !["host", "accept-encoding", "connection", "content-length"].iter().any(|n| k.eq_ignore_ascii_case(n)) {
                lists.push(("http-header-fields".into(), "append".into(), format!("{k}: {v}")));
            }
        }
        // Separate sound the source lists: mpv plays it next to the picture and lists each as an audio track.
        let audio_for_restart = audio.clone();
        lists.extend(play_audio.into_iter().map(|(a, _)| ("audio-files".to_string(), "append".to_string(), a)));
        let send = self.send.clone();
        let app_scales = app_up.is_some();
        log::info!("video: upscaler {:?} in the app, {mpv_up:?} in mpv, HDR {hdr:?}", app_up);
        let vsr = s.player_upscaler == "rtx";
        self.video_src = Some((url.clone(), title.clone()));
        self.video_headers = headers_for_restart;
        self.video_audio = audio_for_restart;
        self.video_look = Some(self.current_look());
        self.video_rtx = rtx.is_some();
        let opts = Options { url: play_url, title, start_ms: resume_ms, set, lists, rtx, quality: 4, vsr, hdr, frames, mpv_lib: self.mpv_lib.clone(), holo_ffmpeg_lib: self.holo_ffmpeg_lib.clone(), size: (w, h), app_scales, give_way: engine_give_way(s.player_gives_way), host, wgpu: wgpu_host, android_surface: None, direct_presenter: None };
        if let Some(g) = self.gfx.as_mut() {
            g.pages.set_video_upscaler(app_up);
        }
        let engine = Engine::start(opts, move |n| send(Msg::Video(n)));
        self.video = Some(engine);
        self.video_subs = 0;
        // The volume carries over from the last episode, and the screen stays on while it plays.
        self.state.on_player_levels(self.video_volume, 1.0);
        if self.video_volume < 1.0 {
            self.video_ctl(holo_rtx_player::engine::Ctl::Volume(self.video_volume));
        }
        self.awake.set(true);
    }

    /// The mouse moved to (x, y) in window pixels: drags follow it, and over a video it
    /// brings the controls back. Test scripts move it the same way.
    fn pointer_moved(&mut self, x: f32, y: f32) {
        self.cursor = (x, y);
        self.cursor_in = true;
        self.pad_hides_pointer = false;
        if !self.pressed && self.hover_free() {
            self.hover_at(Some((x, y)));
        }
        if !self.pressed && self.state.player_pointer_moved(now_ms()) {
            self.dirty = true;
        }
        // Over the reader the bars show while the mouse moves and hide when it rests.
        if !self.pressed && self.hover_free() && self.state.reader_pointer_moved(x, y, now_ms()) {
            self.dirty = true;
        }
        if self.pressed {
            self.vel.add(now_ms(), x, y);
            self.touch(Touch::Move(x, y));
        }
    }

    /// The window can show HDR pictures. In a debug build HOLO_HDR_STAGE says yes anyway, to
    /// measure what the RTX HDR stage costs on a screen that isn't in HDR (the picture then
    /// looks wrong).
    #[cfg(video)]
    fn hdr_capable(&self) -> bool {
        self.gfx.as_ref().is_some_and(|g| g.hdr_format.is_some()) || hdr_stage_forced(cfg!(debug_assertions), std::env::var_os("HOLO_HDR_STAGE").is_some())
    }

    /// The picture settings as the player uses them: RTX HDR counts only where the window shows HDR.
    #[cfg(video)]
    fn current_look(&self) -> manga_core::model::VideoLook {
        let s = &self.state.settings;
        manga_core::model::VideoLook {
            upscaler: s.player_upscaler.clone(),
            smooth: s.player_smooth,
            method: s.player_smooth_method,
            hdr: self.state.rtx_hdr_on() && self.hdr_capable(),
        }
    }

    /// NVIDIA's libraries could be loaded now: a card that can use them, and the files here.
    #[cfg(video)]
    fn rtx_ready(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.state.rtx_video && rtx_files::ready(&data_dir())
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            false
        }
    }

    /// The picture settings changed while a video plays: applied to it now where the player
    /// can, or the video starts again at the same place where it can't.
    #[cfg(video)]
    fn apply_look(&mut self) {
        use manga_core::model::{LookChange, look_change};
        let (Some(old), true) = (self.video_look.clone(), self.video.is_some()) else { return };
        self.video_ctl(holo_rtx_player::engine::Ctl::GiveWay(engine_give_way(self.state.settings.player_gives_way)));
        let new = self.current_look();
        let ready = self.rtx_ready();
        let verdict = look_change(&old, &new, self.video_rtx, ready);
        log::info!("video: picture settings {old:?} -> {new:?}: {verdict:?} (NVIDIA libraries in the player: {}, ready: {ready})", self.video_rtx);
        match verdict {
            LookChange::Nothing => return,
            LookChange::Reopen => {
                self.reopen_video();
                return;
            }
            LookChange::Live => {}
        }
        self.video_look = Some(new.clone());
        // Without NVIDIA's files the picture goes on without RTX; they come from Add-ons, and the
        // video then starts again (see `rtx_files_arrived`).
        let ctl = self.look_ctl(&new);
        self.video_ctl(holo_rtx_player::engine::Ctl::Look(ctl));
        self.dirty = true;
    }

    /// What the running player is told for look `l`: the same parts `play` starts with.
    #[cfg(video)]
    fn look_ctl(&mut self, l: &manga_core::model::VideoLook) -> holo_rtx_player::engine::LookCtl {
        let refresh = self.gfx.as_ref().and_then(|g| g.window.current_monitor()).and_then(|m| m.refresh_rate_millihertz()).map(|mhz| mhz as f64 / 1000.0);
        let screen = self.gfx.as_ref().map(|g| g.screen());
        let hdr = (self.video_rtx && l.hdr).then(|| holo_rtx_player::engine::hdr_peak(screen.and_then(|s| s.peak)));
        let frames = if self.video_rtx && l.method.rtx_frames(l.smooth, true) { l.smooth } else { 0 };
        let app_up = if hdr.is_some() { None } else { player::app_upscaler(&l.upscaler) };
        let mpv_up = player::mpv_upscaler(&l.upscaler);
        let dir = data_dir().join("shaders");
        if mpv_up != "off" && !mpv_up.is_empty() && let Err(e) = player::write_shaders(&dir) {
            log::warn!("couldn't write the player's shaders: {e}");
        }
        let args = player::live_look_args(mpv_up, l.smooth, &dir, frames > 0, refresh);
        let (set, lists) = holo_rtx_player::engine::mpv_options(&args);
        if let Some(g) = self.gfx.as_mut() {
            g.pages.set_video_upscaler(app_up);
        }
        holo_rtx_player::engine::LookCtl { set, lists, vsr: l.upscaler == "rtx", frames, hdr, app_scales: app_up.is_some() }
    }

    /// Starts the playing video again at the same place, paused or not, at the same speed,
    /// with the same subtitles and volume, and the same quality (the same address).
    #[cfg(video)]
    fn reopen_video(&mut self) {
        let Some((url, title)) = self.video_src.clone() else { return };
        let Some(p) = self.state.player.as_ref() else { return };
        let (pos, playing, speed) = (p.position_ms, p.playing, p.speed);
        log::info!("video: starting again at {pos} ms, playing {playing}, speed {speed}, subtitles {:?}", p.sub_track);
        if let Some(engine) = self.video.take() {
            std::thread::spawn(move || drop(engine));
        }
        let headers = self.video_headers.clone();
        let audio = self.video_audio.clone();
        self.play(url, title, pos, headers, audio);
        if !playing {
            self.video_ctl(holo_rtx_player::engine::Ctl::Pause(true));
        }
        if (speed - 1.0).abs() > 0.01 {
            self.video_ctl(holo_rtx_player::engine::Ctl::Speed(speed));
        }
        self.dirty = true;
    }

    fn sync_awake(&mut self) {
        let reader_on = matches!(self.state.screen, manga_core::ui::Screen::Reader | manga_core::ui::Screen::NovelReader) && self.state.settings.keep_screen_on;
        let video_on = self.video.is_some() && self.state.player.as_ref().is_some_and(|p| p.playing);
        self.awake.set(reader_on || video_on);
    }

    /// Stops the video, if one plays; mpv shuts down on its own thread.
    #[cfg(video)]
    fn stop_video(&mut self) {
        if let Some(v) = self.video.take() {
            std::thread::spawn(move || drop(v));
        }
        self.sync_awake();
        if let Some(g) = self.gfx.as_mut() {
            g.pages.remove(&g.gl, draw_ui::VIDEO_FRAME);
        }
        self.hdr_video = false;
    }

    #[cfg(video)]
    fn video_ctl(&self, c: holo_rtx_player::engine::Ctl) {
        if let Some(v) = &self.video {
            v.send(c);
        }
    }

    /// Puts the video's newest picture where the player screen draws it.
    #[cfg(video)]
    fn show_frame(&mut self) {
        let (Some(v), Some(g)) = (self.video.as_ref(), self.gfx.as_mut()) else { return };
        if let Some(f) = v.take_frame() {
            if let Some(tex) = f.texture {
                g.pages.video_texture(&g.gl, draw_ui::VIDEO_FRAME, f.w, f.h, tex);
                self.hdr_video = false;
            } else if f.hdr {
                g.pages.hdr_frame(&g.gl, draw_ui::VIDEO_FRAME, f.w, f.h, &f.rgba);
                self.hdr_video = true;
            } else {
                g.pages.video_frame(&g.gl, draw_ui::VIDEO_FRAME, f.w, f.h, &f.rgba);
                self.hdr_video = false;
            }
            if !f.rgba.is_empty() {
                v.give_back(f.rgba);
            }
            self.dirty = true;
        }
    }

    /// Hands the player's chosen subtitles to the video when they change.
    #[cfg(video)]
    fn sync_subtitles(&mut self) {
        use holo_rtx_player::engine::Ctl;
        let Some(p) = self.state.player.as_ref() else { return };
        if self.video.is_none() || p.sub_gen == self.video_subs {
            return;
        }
        let prev_gen = self.video_subs;
        self.video_subs = p.sub_gen;
        if prev_gen == 0 && p.sub_text.is_none() {
            // No external subtitle has been loaded yet; keep any embedded MKV subtitle track active.
            return;
        }
        let c = match p.sub_text.as_deref() {
            Some(text) => match video::subtitle_file(&data_dir().join("subtitles"), text, p.sub_gen) {
                Ok(f) => Ctl::Subtitle(Some(f)),
                Err(e) => {
                    log::warn!("couldn't write the subtitles: {e}");
                    return;
                }
            },
            None => Ctl::Subtitle(None),
        };
        self.video_ctl(c);
    }

    /// Full screen on or off (F11, F in the player, a double click on a video). Turned on
    /// in the player, it ends when the player closes.
    fn toggle_fullscreen(&mut self) {
        let Some(g) = self.gfx.as_ref() else { return };
        let full = g.window.fullscreen().is_some();
        g.window.set_fullscreen((!full).then_some(winit::window::Fullscreen::Borderless(None)));
        self.player_fullscreen = !full && self.state.screen == manga_core::ui::Screen::Player;
        self.dirty = true;
    }

    /// Big-screen mode on fills the screen; off puts the window back as it was. Asked before
    /// the window exists, it waits for it.
    fn big_fill(&mut self, on: bool) {
        let Some(g) = self.gfx.as_ref() else {
            self.big_fill_pending = Some(on);
            return;
        };
        if on {
            self.big_was_full = g.window.fullscreen().is_some();
        }
        let full = big_start::window_after(on, self.big_was_full);
        g.window.set_fullscreen(full.then_some(winit::window::Fullscreen::Borderless(None)));
        self.dirty = true;
    }

    /// The window gained or lost the keyboard: losing it lets every held button go.
    fn focus_changed(&mut self, focused: bool) {
        self.focused = focused;
        if !focused {
            self.state.on_usage_pause_now(&self.db);
        }
        self.sync_pad_reader();
        if let Some(ev) = big_start::on_focus(focused) {
            self.dirty |= self.state.big_input(ev, now_ms(), &self.db);
        }
    }

    /// Tells the controller reader whether sticks matter now and whether the window is in front.
    fn sync_pad_reader(&self) {
        let waiting = self.state.big.first_start && !self.state.big.input_seen && !self.state.big_on();
        pad::set_state(self.state.big_on(), waiting, self.focused);
    }

    /// The first mouse press or key of a run (a controller's is noted by the core itself).
    fn note_first_input(&mut self) {
        if !self.state.big.input_seen {
            self.dirty |= self.state.big_note_input(false, &self.db);
        }
    }

    /// Esc in full screen: back to the window, before Esc goes back a screen.
    fn leave_fullscreen(&mut self) -> bool {
        let Some(g) = self.gfx.as_ref() else { return false };
        if g.window.fullscreen().is_none() {
            return false;
        }
        g.window.set_fullscreen(None);
        self.player_fullscreen = false;
        self.dirty = true;
        true
    }

    /// The window goes back to its size when the player closes, if the player made it full.
    fn leave_player_fullscreen(&mut self) {
        if std::mem::take(&mut self.player_fullscreen)
            && let Some(g) = self.gfx.as_ref()
        {
            g.window.set_fullscreen(None);
        }
    }

    /// The Mac has no NVIDIA card: videos play without RTX.
    #[cfg(target_os = "macos")]
    fn rtx_libs(&mut self) -> Option<PathBuf> {
        None
    }

    /// NVIDIA's libraries for the player when RTX is chosen and they're here; fetches them
    /// if missing (this video then plays without RTX).
    #[cfg(any(target_os = "linux", windows))]
    fn rtx_libs(&mut self) -> Option<PathBuf> {
        let st = &self.state;
        let hdr = st.rtx_hdr_on() && self.hdr_capable();
        let other = st.settings.player_upscaler == "rtx" || hdr;
        if !(st.rtx_video && st.settings.player_smooth_method.wants_rtx_libs(st.settings.player_smooth, other)) {
            return None;
        }
        let data = data_dir();
        if !rtx_files::ready(&data) {
            // Nothing is downloaded behind the person's back: the video plays without RTX.
            let message = if self.rtx_getting {
                self.state.tr("NVIDIA's RTX video files are still downloading, so this plays without RTX").to_string()
            } else {
                let addon = manga_core::addons::Addon::NvidiaRtx.needs_line();
                self.state.tr("{addon} This plays without RTX").replace("{addon}", &addon)
            };
            self.state.toast(message);
            return None;
        }
        Some(rtx_files::libs(&data))
    }

    /// Downloads NVIDIA's RTX video files once, from NVIDIA. Only the Add-ons page asks for it.
    /// Bytes are reported as they arrive; Cancel stops it and removes the partial file.
    fn get_rtx_files(&mut self) {
        #[cfg(any(target_os = "linux", windows))]
        {
            use host::AddonNews;
            use manga_core::addons::Addon;
            if self.rtx_getting || rtx_files::ready(&data_dir()) {
                return;
            }
            self.rtx_getting = true;
            self.rtx_stop.clear();
            let (send, stop) = (self.send.clone(), self.rtx_stop.clone());
            std::thread::spawn(move || {
                let r = (|| {
                    let resp = ureq::get(rtx_files::PACKAGE).call().map_err(|e| format!("couldn't reach NVIDIA: {e}"))?;
                    let size = resp.body().content_length().unwrap_or(rtx_files::PACKAGE_MB as u64 * 1_000_000);
                    let say = |done: u64, total: u64| send(Msg::Addon(AddonNews::Progress { addon: Addon::NvidiaRtx, done, total }));
                    rtx_files::install(&rtx_files::dir(&data_dir()), resp.into_body().into_reader(), Some(size), rtx_files::PACKAGE_SHA256, &say, &stop)
                })();
                send(Msg::Addon(match r {
                    Ok(()) => AddonNews::Done(Addon::NvidiaRtx),
                    Err(e) if e == addons::CANCELLED => AddonNews::Cancelled(Addon::NvidiaRtx),
                    Err(e) => AddonNews::Failed(Addon::NvidiaRtx, e),
                }));
                addons::report_disk(&data_dir(), &send);
            });
        }
    }

    /// Takes NVIDIA's RTX video files off the disk.
    #[cfg(any(target_os = "linux", windows))]
    fn delete_rtx_files(&mut self) {
        use host::AddonNews;
        use manga_core::addons::Addon;
        let (send, dir) = (self.send.clone(), rtx_files::dir(&data_dir()));
        std::thread::spawn(move || {
            if !dir.exists() {
                return send(Msg::Addon(AddonNews::Deleted(Addon::NvidiaRtx)));
            }
            // Moved aside first: Windows refuses to move a folder whose files a video has loaded,
            // and then nothing is left half deleted.
            let aside = dir.with_extension("deleting");
            let _ = std::fs::remove_dir_all(&aside);
            if std::fs::rename(&dir, &aside).is_err() {
                return send(Msg::Toast("NVIDIA's RTX files are in use by the video player. Close Holo Manga, open it again, then delete them from Add-ons.".into()));
            }
            let _ = std::fs::remove_dir_all(&aside);
            send(Msg::Addon(AddonNews::Deleted(Addon::NvidiaRtx)));
        });
    }

    fn back(&mut self) {
        self.state.handle_back(&self.db);
        if self.state.reader.is_none()
            && let Some(g) = self.gfx.as_mut()
        {
            g.pages.clear_all(&g.gl);
        }
        self.dirty = true;
    }

    /// Tells the app whether the computer is in dark mode and which language it speaks.
    /// `theme` is a change just reported by the window; `None` reads it from the window.
    fn push_system_look(&mut self, theme: Option<winit::window::Theme>) {
        let theme = theme.or_else(|| self.gfx.as_ref().and_then(|g| g.window.theme()));
        // When the system gives no answer, keep the dark look the app started with.
        let dark = theme.map(|t| t == winit::window::Theme::Dark).unwrap_or(self.state.system_dark);
        let lang = sys_locale::get_locale().unwrap_or_else(|| "en".into());
        self.state.on_system_look(dark, &lang);
        if let Some(g) = self.gfx.as_ref() {
            apply_themed_window_icons(&g.window, dark);
        }
        self.dirty = true;
    }

    fn set_density(&mut self) {
        if let Some(g) = self.gfx.as_ref() {
            self.state.set_base_density((g.window.scale_factor() as f32 * self.scale).max(0.5));
            self.wheel = Wheel::new(10.0 * self.state.density);
        }
    }

    /// Hands the app's requests to the extension host; the rest are the window's.
    fn flush(&mut self) {
        let cmds: Vec<AppCmd> = self.state.take_cmds();
        for cmd in cmds {
            let Some(cmd) = self.host.handle_local(cmd, &self.state.settings.local_dir) else { continue };
            let Some(cmd) = self.host.handle(cmd) else { continue };
            if let AppCmd::SharpenChapter { chapter_id, downloaded_path, realesrgan } = cmd {
                let model = sharpen_model(&self.state, realesrgan);
                self.sharpen.add(sharpen::Job::Chapter { chapter_id, dir: downloaded_path, model }, false);
                continue;
            }
            if self.translator.handle(&cmd, &self.state) {
                self.dirty = true;
                continue;
            }
            if self.tracking.handle(&cmd)
                || self.sync.handle(&cmd)
                || self.local_server.handle(&cmd)
                || self.ble.handle(&cmd)
            {
                continue;
            }
            match cmd {
                AppCmd::ShowTextPrompt { kind, title, hint, initial } => self.prompt = Some(Prompt::dialog(kind, title, hint, initial)),
                AppCmd::ScanQrCode => {
                    self.prompt = Some(Prompt::dialog(
                        manga_core::ui::PROMPT_LAN_CODE,
                        self.state.tr("Export with Code").into(),
                        "192.168.1.50:48213-ABCD1234".into(),
                        String::new(),
                    ));
                }
                AppCmd::KeyboardEdit(e) => self.keyboard_edit(e),
                AppCmd::ShowInlineSearch { show, focus, initial, hint, top_px, height_px, left_px, right_px } => {
                    self.prompt = show.then(|| Prompt::inline(initial, hint, focus, (left_px, top_px, right_px, height_px)));
                }
                // A sign-in address or an entry on a list site: the real browser, never logged.
                AppCmd::OpenInBrowser { url } => open_in_browser(&url.0),
                AppCmd::OpenWebView { url, .. } => {
                    if url.starts_with("http://") || url.starts_with("https://") {
                        let browser = self.browser.clone();
                        let jar = self.host.site_cookies();
                        let send = self.send.clone();
                        let _ = std::thread::Builder::new().name("browser-check".into()).spawn(move || {
                            let answer = browser.open(&serde_json::json!({"url": url, "headers": {}}));
                            let err = match browser::parse_answer(&answer, holo_ext_js::net::now_ms()) {
                                Ok(closed) => {
                                    if closed.ua.trim().is_empty() {
                                        Some("Couldn't read the browser identity. Open the site again".into())
                                    } else {
                                        let site = if closed.url.is_empty() { &url } else { &closed.url };
                                        jar.replace_for_site(site, &closed.ua, closed.cookies);
                                        log::info!("browser check: imported site cookies and browser identity");
                                        None
                                    }
                                }
                                Err(e) => Some(e),
                            };
                            send(Msg::WebClosed { url, err });
                        });
                    } else {
                        open_in_browser(&desktop_page(&url, &data_dir()));
                        self.state.on_webview_closed();
                    }
                }
                AppCmd::ExitApp => self.quit = true,
                AppCmd::RestartForAppUpdate => match app_update::relaunch_at(self.update_relaunch_path.as_deref()) {
                    Ok(()) => self.quit = true,
                    Err(e) => self.state.on_app_update_failed(e),
                },
                AppCmd::GetRtxFiles => self.get_rtx_files(),
                AppCmd::CancelAddon(manga_core::addons::Addon::NvidiaRtx) => self.rtx_stop.press(),
                #[cfg(any(target_os = "linux", windows))]
                AppCmd::DeleteAddon(manga_core::addons::Addon::NvidiaRtx) => self.delete_rtx_files(),
                AppCmd::CancelAddon(_) | AppCmd::DeleteAddon(_) => {}
                AppCmd::SetKeepScreenOn(on) => {
                    #[cfg(video)]
                    let video_on = self.video.is_some() && self.state.player.as_ref().is_some_and(|p| p.playing);
                    #[cfg(not(video))]
                    let video_on = false;
                    self.awake.set(on || video_on);
                }
                AppCmd::SetSecureScreen(on) => {
                    log::info!("screenshots blocked: {}, because {}", if on { "on" } else { "off" }, self.state.secure_reason());
                    self.secure_on = on;
                    if let Some(g) = self.gfx.as_ref() {
                        hide_from_capture(&g.window, on);
                    }
                }
                AppCmd::CopyToClipboard { text, .. } => self.copy(&text),
                AppCmd::ShowSelectableText { body, .. } => self.copy(&body),
                AppCmd::PickBackupToCreate { is_private } => pickers::save_backup(self.state.tr("Save a backup"), self.state.tr("Backup"), self.send.clone(), is_private, pickers::backup_name(is_private, local_time())),
                AppCmd::SavePageImage { source_id, page_index, page_url, image_url, suggested_name, crop } => self.host.save_page_image(
                    source_id,
                    page_index,
                    page_url,
                    image_url,
                    suggested_name,
                    crop,
                    self.state.big_on(),
                    self.state.tr("Save page image").into(),
                    self.state.tr("Image").into(),
                ),
                AppCmd::ExportVideoClip { url, audio_url, headers, start_ms, end_ms, suggested_name } => {
                    #[cfg(video)]
                    let (clip_url, clip_headers, clip_audio) = {
                        let aud: Vec<(String, String)> = audio_url.into_iter().map(|a| (a, String::new())).collect();
                        let (u, h, mut a) = self.through_relay(&url, headers, &aud);
                        (u, h, a.pop().map(|(x, _)| x))
                    };
                    #[cfg(not(video))]
                    let (clip_url, clip_headers, clip_audio) = (url, headers, audio_url);
                    self.host.export_video_clip(
                        self.holo_ffmpeg_lib.clone(),
                        clip_url,
                        clip_audio,
                        clip_headers,
                        start_ms,
                        end_ms,
                        suggested_name,
                    );
                }
                AppCmd::PickBackupToRestore { preset_private } => pickers::open_backup(self.state.tr("Restore a backup"), self.state.tr("Backup"), self.send.clone(), preset_private),
                AppCmd::RestoreBackupFile { path, to_private } => self.state.on_backup_picked(&mut self.db, Path::new(&path), false, to_private),
                AppCmd::PickLocalFolder => pickers::choose_folder(self.state.tr("Your local manga folder"), self.send.clone()),
                AppCmd::PickAutoBackupFolder => pickers::choose_backup_folder(self.state.tr("Folder for automatic backups"), self.send.clone()),
                #[cfg(video)]
                AppCmd::StopPlayer => {
                    self.stop_video();
                    self.leave_player_fullscreen();
                }
                #[cfg(video)]
                AppCmd::PausePlayer => {
                    self.video_ctl(holo_rtx_player::engine::Ctl::Pause(true));
                    let reader_on = matches!(self.state.screen, manga_core::ui::Screen::Reader | manga_core::ui::Screen::NovelReader) && self.state.settings.keep_screen_on;
                    self.awake.set(reader_on);
                }
                #[cfg(video)]
                AppCmd::ResumePlayer => {
                    self.video_ctl(holo_rtx_player::engine::Ctl::Pause(false));
                    if self.video.is_some() {
                        self.awake.set(true);
                    }
                }
                #[cfg(video)]
                AppCmd::SeekPlayer { ms } => self.video_ctl(holo_rtx_player::engine::Ctl::Seek(ms)),
                #[cfg(video)]
                AppCmd::PlayerLookChanged => self.apply_look(),
                #[cfg(video)]
                AppCmd::SetPlayerSpeed { speed } => self.video_ctl(holo_rtx_player::engine::Ctl::Speed(speed)),
                #[cfg(video)]
                AppCmd::SetVolume { frac } => {
                    self.video_volume = frac.clamp(0.0, 1.0);
                    self.video_ctl(holo_rtx_player::engine::Ctl::Volume(frac));
                }
                #[cfg(video)]
                AppCmd::SetFileTrack { kind, id } => {
                    use holo_rtx_player::engine::{Ctl, TrackKind as Kind};
                    // A fetched subtitle taken off the picture goes first, so it cannot undo this.
                    self.sync_subtitles();
                    self.video_ctl(Ctl::Track(if kind == manga_core::player::TrackKind::Sub { Kind::Sub } else { Kind::Audio }, id));
                }
                AppCmd::ToggleFullscreen => self.toggle_fullscreen(),
                AppCmd::BigScreen { on } => {
                    self.big_fill(on);
                    big_start::refit(&mut self.state);
                }
                AppCmd::Haptic => {}
                AppCmd::PromptPrivateSetup { error } => self.prompt = Some(Prompt::password_for(&self.state, 1, &error)),
                AppCmd::PromptPrivateUnlock { error, .. } => self.prompt = Some(Prompt::password_for(&self.state, 2, &error)),
                AppCmd::PromptPrivateChangePwd { error } => self.prompt = Some(Prompt::password_for(&self.state, 3, &error)),
                AppCmd::PromptTrackerSignIn { tracker, name, user_hint, error } => self.prompt = Some(Prompt::sign_in(manga_core::ui::PROMPT_TRACK_SIGN_IN, tracker, &name, &user_hint, &error).with_password_hint(self.state.tr("Password"))),
                _ => {}
            }
            self.dirty = true;
        }
    }

    /// A click meant for the settings panel; true if it took it.
    fn settings_click(&mut self, x: f32, y: f32) -> bool {
        let (w, h, d) = (self.state.window_w(), settings_panel::room_h(&self.state), self.state.density);
        let Some(p) = self.settings.as_mut() else { return false };
        self.dirty = true;
        match p.hit(x, y, w, h, d) {
            Hit::Close | Hit::Outside => self.settings = None,
            Hit::Panel => {}
            Hit::Line(i) => match p.click(i) {
                Action::Nothing => {}
                Action::Set { key, value } => self.host.set_setting(p.source, key, value),
                Action::EditText { key, title, current } => {
                    self.editing_setting = Some(key);
                    self.prompt = Some(Prompt::dialog(SETTING_TEXT, title, String::new(), current));
                }
            },
        }
        true
    }

    /// A backup that waited for the private library to unlock.
    fn run_pending_private_backup(&mut self) {
        if !self.state.private_unlocked {
            return;
        }
        match self.state.pending_private_action.clone() {
            Some(PendingPrivateAction::RestoreBackup(path)) => {
                self.state.pending_private_action = None;
                self.state.restore_backup(&mut self.db, Path::new(&path), true);
            }
            Some(PendingPrivateAction::CreateBackup(path)) => {
                self.state.pending_private_action = None;
                self.state.create_backup(&self.db, Path::new(&path), true);
            }
            _ => {}
        }
    }

    /// Puts text on the clipboard. The clipboard is kept open: on Linux the text is only
    /// there while the program that put it there is running.
    fn copy(&mut self, text: &str) {
        match self.clipboard().map(|c| c.set_text(text)) {
            Some(true) => self.state.toast(self.state.tr("Copied")),
            _ => self.state.toast(self.state.tr("Couldn't copy")),
        }
    }

    /// The clipboard, opened once the window exists.
    fn clipboard(&mut self) -> Option<&mut clipboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = Some(clipboard::Clipboard::new(&self.gfx.as_ref()?.window));
        }
        self.clipboard.as_mut()
    }

    /// The clipboard's text, if it holds any.
    fn clipboard_text(&mut self) -> Option<String> {
        self.clipboard()?.text()
    }

    fn answer(&mut self, msg: Msg) {
        let now = now_ms();
        let db = &self.db;
        let st = &mut self.state;
        match msg {
            Msg::BigStatus(s) => {
                if st.big.status != s {
                    st.big.status = s;
                    self.dirty = true;
                }
            }
            Msg::Tracking(ev) => {
                let no_redraw = matches!(ev, holo_track::Event::Idle);
                st.on_tracking_event(ev, db);
                if no_redraw {
                    return;
                }
            }
            Msg::Sync(ev) => {
                let is_auto_noop_candidate = matches!(
                    ev,
                    holo_sync_client::Event::Synced { manual: false, is_restore: false, .. }
                );
                st.needs_redraw = false;
                st.on_sync_event(ev, db);
                if is_auto_noop_candidate && !st.needs_redraw {
                    return;
                }
            }
            Msg::DesktopServer(status) => st.on_desktop_server_status(status, db),
            Msg::Ble(ev) => match ev {
                ble::BleEvent::PeerFound { id, name, rssi } => st.on_ble_peer_found(id, name, rssi),
                ble::BleEvent::Connected { mtu } => st.on_ble_connected(mtu),
                ble::BleEvent::MtuChanged { mtu } => st.on_ble_mtu_changed(mtu),
                ble::BleEvent::Rx(data) => st.on_ble_rx(&data, now, db),
                ble::BleEvent::Error(msg) => st.on_ble_error(msg),
                ble::BleEvent::Disconnected => st.on_ble_disconnected(),
            },
            Msg::Sources(list) => {
                st.on_sources_loaded(list);
                st.flush_pending_auto_update((now / 1000) as i64, db);
                st.save_settings_if_changed(db);
            }
            Msg::Feed { source_id, page, items, more, err } => st.on_source_feed_loaded(source_id, page, items, more, err, db),
            Msg::GlobalSearch { source_id, query, items, err } => st.on_global_search_loaded(source_id, &query, items, err),
            Msg::Details { item, err } => st.on_manga_details_loaded(*item, err, db),
            Msg::Chapters { source_id, url, chapters, err } => {
                st.on_chapters_loaded(source_id, &url, chapters, err, now as i64, db);
                if matches!(st.screen, manga_core::ui::Screen::Reader | manga_core::ui::Screen::NovelReader | manga_core::ui::Screen::Player) {
                    return;
                }
            }
            Msg::PageList { source_id, url, pages, err } => st.on_page_list_loaded(source_id, &url, pages, err, now as i64, db),
            Msg::NovelChapter { source_id, url, doc, err } => st.on_novel_chapter_loaded(source_id, url, doc, err),
            Msg::Page { key, index, w, h, rgba } => {
                st.on_page_arrived(&key, index);
                st.on_page_size(&key, index, w, h, db);
                // Sharpening while reading, pages near the one shown first.
                if st.reader.is_some() && st.settings.npu_upscale && w > 0 && h > 0 && w.max(h) < 2600 && !st.reader_chapter_presharpened() {
                    let near = st.reader.as_ref().is_some_and(|r| (index - r.current_page as i32).abs() <= 2);
                    let model = sharpen_model(st, st.settings.npu_model_realesrgan);
                    self.sharpen.add(sharpen::Job::Page { key: key.clone(), index, w, h, rgba: rgba.clone(), model }, near);
                }
                self.pending_pages.push_back((key, index, w, h, rgba));
                self.dirty = true;
            }
            Msg::Sharpened(sharpen::Done::Page { key, index, w, h, rgba }) => {
                let wanted = st.settings.npu_upscale && st.reader.as_ref().is_some_and(|r| r.wants_page_key(&key));
                if wanted {
                    if let Some(g) = self.gfx.as_mut() {
                        g.pages.set_reader_pages(st.protected_page_keys());
                        g.pages.set_reader_priority_pages(st.priority_page_keys());
                        g.pages.upload_rgba(&g.gl, key.clone(), w, h, &rgba);
                    }
                    if let Some(r) = st.reader.as_mut() {
                        r.record_page_size(&key, index as usize, w, h);
                    }
                }
            }
            Msg::Sharpened(sharpen::Done::Device(name)) => st.sharpen_device = Some(name),
            Msg::Sharpened(sharpen::Done::Chapter { chapter_id, result }) => match result {
                Ok(pages) => st.on_chapter_sharpened(chapter_id, pages, None),
                Err(e) => st.on_chapter_sharpened(chapter_id, 0, Some(e)),
            },
            Msg::PageFailed { key, index, err } => st.on_page_failed(&key, index, err),
            Msg::PageSaved { place, err } => st.on_page_saved(place.as_deref(), err.as_deref()),
            Msg::ClipSaved { place, err } => st.on_video_clip_saved(place.as_deref(), err.as_deref()),
            Msg::DownloadProgress { chapter_id, done, total } => {
                if !st.on_chapter_download_progress(chapter_id, done, total)
                    || matches!(st.screen, manga_core::ui::Screen::Reader | manga_core::ui::Screen::NovelReader | manga_core::ui::Screen::Player)
                {
                    return;
                }
            }
            Msg::DownloadDone { chapter_id, dir, err } => st.on_chapter_download_done(chapter_id, dir, err, db),
            Msg::Cover { key, w, h, rgba } => {
                if w == 0 || h == 0 {
                    st.on_cover_result(&key, false);
                    return;
                }
                if st.is_cover_prefetch_only(&key) {
                    st.on_cover_result(&key, true);
                    return;
                }
                if self.gfx.is_some() {
                    self.pending_covers.push_back((key, w, h, rgba));
                    self.dirty = true;
                } else {
                    st.on_cover_result(&key, true);
                }
            }
            Msg::Repo(url, res) => st.on_repo_result(&url, res, db),
            Msg::RepoMeta(url, text) => st.on_repo_meta(&url, &text, db),
            Msg::Installed { pkg, ok, msg } => st.on_extension_installed(&pkg, ok, &msg),
            Msg::Versions(codes, names, checksums) => {
                st.on_installed_versions(codes);
                st.on_installed_version_names(names);
                st.on_installed_checksums(checksums);
            }
            Msg::Removed { pkg, ok, msg } => st.on_extension_removed(&pkg, ok, &msg),
            Msg::Filters { source_id, json } => st.on_source_filters_loaded(source_id, &json),
            Msg::Videos { json, err } => st.on_videos_loaded(&json, &err),
            Msg::Toast(t) => {
                let t = match t.as_str() {
                    "NVIDIA's RTX files are in use by the video player. Close Holo Manga, open it again, then delete them from Add-ons." =>
                        st.tr("NVIDIA's RTX files are in use by the video player. Close Holo Manga, open it again, then delete them from Add-ons.").to_string(),
                    _ => if let Some(e) = t.strip_prefix("Couldn't change the setting: ") {
                        manga_core::i18n::interpolate(st.tr("Couldn't change the setting: {error}"), &[("error", e)])
                    } else {
                        t
                    },
                };
                st.toast(t)
            },
            Msg::ReduceMotion(on) => st.set_system_reduced(on),
            // Controller events are taken in `user_event` before this.
            Msg::Pad(_) => {}
            Msg::TranslatePackChanged => self.translator.pack_changed(),
            Msg::Rtx { video, hdr, card } => {
                st.rtx_video = video;
                st.rtx_hdr = hdr;
                // Pages use NVIDIA's files wherever there's a card; video does too, through
                // the app's own player with its in-between frames.
                st.rtx_pages = card && cfg!(any(target_os = "linux", windows));
                st.rtx_frames = video && cfg!(any(target_os = "linux", windows));
                #[cfg(any(target_os = "linux", windows))]
                {
                    st.rtx_files_needed = st.rtx_pages && !rtx_files::ready(&data_dir());
                }
            }
            Msg::Addon(news) => {
                use host::AddonNews::*;
                use manga_core::addons::Addon;
                match news {
                    Progress { addon, done, total } => self.dirty |= st.on_addon_progress(addon, done, total),
                    Failed(a, why) => {
                        self.rtx_getting &= a != Addon::NvidiaRtx;
                        st.on_addon_failed(a, why);
                    }
                    Cancelled(a) => {
                        self.rtx_getting &= a != Addon::NvidiaRtx;
                        st.on_addon_cancelled(a);
                    }
                    Done(a) => {
                        if a == Addon::NvidiaRtx {
                            self.rtx_getting = false;
                            self.rtx_files_arrived = true;
                        }
                        st.on_addon_done(a);
                    }
                    Deleted(a) => st.on_addon_deleted(a),
                    Disk(a, bytes) => st.on_addon_disk(a, bytes),
                    SourceKey(src, key) => st.on_addon_source_key(&src, &key, db),
                    UpdateChecked(answer) => st.on_torrentio_update_checked(&answer),
                    Updated(note) => st.on_torrentio_updated(&note),
                    Here(a) => {
                        if a == Addon::Torrentio {
                            st.on_torrentio_present(true);
                        }
                    }
                }
                self.dirty = true;
            }
            Msg::Translate(e) => st.on_translate_event(e, db),
            Msg::AppUpdate(news) => {
                use host::AppUpdateNews;
                match news {
                    AppUpdateNews::Checked { quiet, result } => st.on_app_update_checked(quiet, AppState::repo_now(), result, db),
                    AppUpdateNews::Progress { done, total } => st.on_app_update_progress(done, total),
                    AppUpdateNews::Installing => st.on_app_update_installing(),
                    AppUpdateNews::Ready(applied) => {
                        self.update_relaunch_path = applied.relaunch_path;
                        let exit_now = applied.exit_immediately;
                        st.on_app_update_ready(applied.restart_needed, applied.note);
                        if exit_now {
                            self.quit = true;
                        }
                    }
                    AppUpdateNews::Cancelled => st.on_app_update_cancelled(),
                    AppUpdateNews::Failed(err) => st.on_app_update_failed(err),
                }
                self.dirty = true;
            }
            Msg::DeepLink(url) => {
                if let Some(g) = self.gfx.as_ref() {
                    g.window.set_minimized(false);
                    g.window.focus_window();
                }
                if st.on_deep_link(&url, false, db) {
                    self.dirty = true;
                }
            }
            Msg::Db(reply) => {
                st.on_db_reply(reply, db);
                if matches!(st.screen, manga_core::ui::Screen::Reader | manga_core::ui::Screen::NovelReader | manga_core::ui::Screen::Player) {
                    return;
                }
            }
            Msg::BackupPicked { path, create, private } => {
                if create {
                    st.on_backup_picked(&mut self.db, Path::new(&path), true, private);
                } else {
                    st.on_backup_picked_for_restore(&mut self.db, Path::new(&path), private);
                }
            }
            Msg::FolderPicked(path) => {
                bookmarks::save_folder(&data_dir(), "local_dir", &path);
                st.set_local_dir(path, db);
            }
            Msg::BackupFolderPicked(path) => {
                bookmarks::save_folder(&data_dir(), "backup_dir", &path);
                st.on_auto_backup_folder(path, db);
            }
            Msg::Settings { source, json, err } => match self.settings.as_mut() {
                Some(p) if p.source == source => p.refresh(&json, err),
                _ => {
                    let name = st.sources.iter().find(|s| s.id == source).map(|s| s.name.clone()).unwrap_or_else(|| "Source".into());
                    let mut panel = SettingsPanel::new(source, name, &json, err);
                    panel.place(&self.state);
                    self.settings = Some(panel);
                }
            },
            Msg::Hoster { token, json, err } => st.on_hoster_loaded(&token, &json, &err),
            Msg::Resolved { token, json, err } => st.on_video_resolved_for(&token, &json, &err),
            Msg::TorrentStats { hash, json } => st.on_torrent_stats_for(&hash, &json),
            #[cfg(video)]
            Msg::PlayAt { url, title, resume_ms, headers, audio } => self.play(url, title, resume_ms, headers, audio),
            #[cfg(not(video))]
            Msg::PlayAt { .. } => st.on_playback_error("Videos don't play on this computer yet"),
            Msg::Subtitle { url, text, err } => st.on_subtitle_loaded(&url, &text, &err),
            // A title's page is for reading: the person's own browser, which stays open. The
            // bot-check window would close it the moment it loads without a check.
            Msg::OpenPage { url, .. } => open_in_browser(&url),
            Msg::CacheStatus { used_bytes, files, lan_key_set, lan, cloud } => {
                st.on_cache_status(used_bytes, files, lan_key_set, lan, cloud);
                if !matches!(
                    st.screen,
                    manga_core::ui::Screen::Settings
                        | manga_core::ui::Screen::SettingsSub(manga_core::ui::SettingsSection::DataStorage)
                ) {
                    return;
                }
            }
            Msg::WebClosed { url, err } => match err {
                None => {
                    self.host.reset_extensions_for_url(&url);
                    if !st.on_browser_check_done(&url) {
                        st.on_webview_closed();
                    }
                }
                Some(e) => {
                    st.browser_check_open_failed();
                    if st.browser_check.is_some() {
                        st.toast(e);
                    } else {
                        st.on_webview_closed();
                    }
                }
            },
            #[cfg(video)]
            Msg::Video(n) => {
                use holo_rtx_player::engine::Note;
                match n {
                    Note::State { playing, buffering, pos_ms, dur_ms, w, h } => {
                        let reader_on = matches!(st.screen, manga_core::ui::Screen::Reader | manga_core::ui::Screen::NovelReader) && st.settings.keep_screen_on;
                        self.awake.set(playing || reader_on);
                        if !st.on_playback_state(playing, buffering, pos_ms, dur_ms, w as i32, h as i32, db) {
                            return;
                        }
                    }
                    Note::Frame => self.show_frame(),
                    Note::DirectOverlay { .. } | Note::SubOverlay(_) => return,
                    Note::Ended => {
                        st.on_playback_completed(db);
                        let reader_on = matches!(st.screen, manga_core::ui::Screen::Reader | manga_core::ui::Screen::NovelReader) && st.settings.keep_screen_on;
                        self.awake.set(reader_on);
                    }
                    Note::Failed(e) => {
                        st.on_playback_error(&e);
                        let reader_on = matches!(st.screen, manga_core::ui::Screen::Reader | manga_core::ui::Screen::NovelReader) && st.settings.keep_screen_on;
                        self.awake.set(reader_on);
                    }
                    Note::Said(t) => {
                        log::info!("video: {t}");
                        return;
                    }
                    Note::Tracks(list) => {
                        use holo_rtx_player::engine::TrackKind as Kind;
                        let kind = |k| if k == Kind::Sub { manga_core::player::TrackKind::Sub } else { manga_core::player::TrackKind::Audio };
                        let selected = |want| list.iter().find(|t| t.kind == want && t.selected).map(|t| t.id);
                        let (sub, audio) = (selected(Kind::Sub), selected(Kind::Audio));
                        // The separate sound playlists carry no tags in mpv: the source's own list says which language each is.
                        let mut nth_added = 0;
                        let tracks = list
                            .iter()
                            .map(|t| {
                                let mut lang = t.lang.clone();
                                if t.external && t.kind == Kind::Audio {
                                    if lang.is_empty() && let Some((_, l)) = self.video_audio.get(nth_added) {
                                        lang = l.clone();
                                    }
                                    nth_added += 1;
                                }
                                manga_core::player::FileTrack { id: t.id, kind: kind(t.kind), lang, label: t.title.clone(), can_show: true }
                            })
                            .collect();
                        st.on_file_tracks(tracks, sub, audio);
                    }
                    Note::Lowered(t) => {
                        log::info!("video: told the person: {t}");
                        st.on_player_note(&t);
                    }
                }
            }
        }
        self.dirty = true;
    }

    /// Draws a frame. With HOLO_FRAME_LOG set, the log gets the mean time of every 30 frames
    /// (drawing and handing over to the screen), to compare two builds.
    fn draw(&mut self) {
        let t0 = std::time::Instant::now();
        // The window may have been made wide since the history was last read.
        if self.state.screen == manga_core::ui::Screen::Main(manga_core::ui::MainTab::History) {
            self.state.refresh_history_pickups_if_needed(&self.db);
        }
        self.draw_frame();
        if let Some(line) = self.frame_log.record(t0.elapsed().as_secs_f64() * 1000.0) {
            log::info!("{line}");
        }
    }

    fn draw_frame(&mut self) {
        self.sync_host();
        let Some(g) = self.gfx.as_mut() else { return };
        if !self.pending_pages.is_empty() {
            self.pending_pages.retain(|(k, _, _, _, _)| self.state.wants_page_key(k));
            let cur_pg = self.state.reader.as_ref().map(|r| r.current_page as i32).unwrap_or(0);
            let scrolling = self.state.is_actively_scrolling();
            let budget_start = Instant::now();
            let mut uploaded = 0usize;
            while !self.pending_pages.is_empty() {
                if uploaded > 0 && (scrolling || budget_start.elapsed() >= Duration::from_micros(5000)) {
                    break;
                }
                let Some((best_i, _)) = self.pending_pages.iter().enumerate().min_by_key(|(_, (_, idx, _, _, _))| ((idx - cur_pg).abs(), *idx < cur_pg)) else {
                    break;
                };
                if let Some((key, _, pw, ph, rgba)) = self.pending_pages.swap_remove_front(best_i) {
                    g.pages.set_reader_pages(self.state.protected_page_keys());
                    g.pages.set_reader_priority_pages(self.state.priority_page_keys());
                    g.pages.upload_rgba(&g.gl, key, pw, ph, &rgba);
                    uploaded += 1;
                }
            }
            if self.pending_pages.is_empty() {
                g.pages.clear_pending_upload_keys();
            } else {
                g.pages.set_pending_upload_keys(self.pending_pages.iter().map(|(k, _, _, _, _)| k.as_str()));
            }
        } else {
            g.pages.clear_pending_upload_keys();
        }
        if self.state.reader.is_none() && self.state.novel_reader.is_none() && self.state.player.is_none() && !g.pages.is_empty() {
            g.pages.clear_all(&g.gl);
        }
        if !self.pending_covers.is_empty() && !self.state.is_actively_scrolling() {
            manga_core::budget::drain_within(&mut self.pending_covers, Duration::from_micros(4000), |(key, cw, ch, rgba)| {
                manga_ui::covers::deliver_cover(&g.gl, &mut g.renderer, &mut self.state, &key, cw, ch, &rgba, true);
            });
        }
        let (w, h) = g.size();
        let hdr = self.hdr_video && g.hdr_format.is_some();
        g.set_hdr(hdr);
        g.resize((w, h));
        let full_now = g.window.fullscreen().is_some();
        if full_now != self.state.window_full {
            log::info!("full screen is now {} (window {:?})", if full_now { "on" } else { "off" }, g.window.inner_size());
        }
        self.state.window_full = full_now;
        self.state.set_window_width(w as f32);
        self.state.height = h as f32;
        // The page may have changed, scrolled or opened a menu under a resting mouse: the light
        // is on what is under it now, not on what was.
        let look_under_pointer = self.cursor_in && !self.pressed && hover_free(self.prompt.as_ref(), self.settings.is_some());
        if look_under_pointer {
            let (x, y) = self.cursor;
            self.state.fit_frame();
            if self.state.on_pointer_hover(x, y, now_ms()) {
                let icon = if self.state.hover.is_some() { winit::window::CursorIcon::Pointer } else { winit::window::CursorIcon::Default };
                g.window.set_cursor(icon);
            }
        }
        // A pointer that is not known to be over the window (a script's click, a pointer that
        // left) must not leave a light on a spot the page no longer has.
        if !look_under_pointer && {
            self.state.fit_frame();
            self.state.drop_stale_hover()
        } {
            g.window.set_cursor(winit::window::CursorIcon::Default);
        }
        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                g.surface.configure(&g.gl.device, &g.config);
                self.dirty = true;
                return;
            }
            other => {
                log::debug!("no frame to draw into: {}", match other { wgpu::CurrentSurfaceTexture::Timeout => "timed out", wgpu::CurrentSurfaceTexture::Occluded => "window hidden", _ => "other" });
                // A test script's picture is drawn on its own, so a script still runs on a
                // computer whose screen is locked or off (a locked Mac shows the window nothing).
                if let Some(file) = self.shot.take() {
                    // Letters and covers new to a frame show from a later one.
                    manga_platform::render::settle_frames(3, |_| {
                        g.gl.begin_frame();
                        draw_ui::draw_app(&g.gl, &mut g.renderer, &mut g.pages, &mut self.batch, &mut self.state);
                        big_host_focus::draw_over(&g.gl, &mut g.renderer, &mut self.batch, &self.state, self.settings.as_ref(), self.prompt.as_ref(), self.host_focus);
                        let _ = g.gl.capture((1, 1));
 g.renderer.wants_redraw()
});
                    save_shot(&g.gl, (w, h), &file);
                }
                // Try again in a while, not at once: a hidden window would spin the processor.
                self.dirty = true;
                self.redraw_after = Some(Instant::now() + Duration::from_millis(250));
                return;
            }
        };
        g.gl.begin_frame();
        g.renderer.set_glyph_budget(if self.state.is_actively_scrolling() || self.state.needs_scroll_frame() {
            Duration::from_millis(3)
        } else {
            Duration::from_millis(12)
        });
        draw_ui::draw_app(&g.gl, &mut g.renderer, &mut g.pages, &mut self.batch, &mut self.state);
        big_host_focus::draw_over(&g.gl, &mut g.renderer, &mut self.batch, &self.state, self.settings.as_ref(), self.prompt.as_ref(), self.host_focus);
        let view = frame.texture.create_view(&Default::default());
        match g.hdr.as_mut().filter(|_| hdr) {
            Some(out) => {
                let canvas = out.canvas(&g.gl, (w, h));
                g.gl.finish(&canvas, (w, h));
                out.present(&g.gl, &view, (w, h), g.pages.hdr_shown(), self.sdr_white);
            }
            None => {
                g.gl.finish(&view, (w, h));
                let _ = g.pages.hdr_shown();
            }
        }
        g.gl.queue.present(frame);
        let now_p = Instant::now();
        let frame_ms = self.last_present.replace(now_p).map(|p| now_p.duration_since(p).as_secs_f32() * 1000.0);
        if self.script.is_empty()
            && self.state.settings.glass_quality == manga_core::model::GlassQuality::Auto
            && self.state.settings.frosted_glass
            && self.state.modern_look()
        {
            if let (Some(ms), Some(guard)) = (frame_ms, self.tier_guard.as_mut()) {
                if let Some(next_tier) = guard.observe(ms, self.state.is_actively_scrolling()) {
                    let next_q = draw_ui::tier_to_quality(next_tier);
                    log::warn!("Glass Auto runtime step-down: {:?} -> {:?} ({})", self.state.auto_glass_tier, next_q, self.gpu_key);
                    self.state.record_auto_tier_stepdown(&self.gpu_key, next_q, &self.db);
                }
            }
        }
        // The task bar asks a window for its picture just as it appears; while the window is busy
        // starting the graphics it can miss that and keep the plain program picture. Once the
        // first frame is up, say the pictures again.
        #[cfg(windows)]
        if !self.pictures_resent {
            self.pictures_resent = true;
            set_window_pictures_again(&g.window, self.state.system_dark);
        }
        if let Some(file) = self.shot.take() {
            save_shot(&g.gl, (w, h), &file);
        }
        // The drawing may have moved a control (a button as wide as its words): look under the
        // pointer again and, if the light should move, draw once more.
        let mut hover_moved = false;
        if look_under_pointer {
            let (x, y) = self.cursor;
            if self.state.on_pointer_hover(x, y, now_ms()) {
                hover_moved = true;
                let icon = if self.state.hover.is_some() { winit::window::CursorIcon::Pointer } else { winit::window::CursorIcon::Default };
                g.window.set_cursor(icon);
            }
        }
        self.dirty = g.renderer.wants_redraw()
            || hover_moved
            || !self.pending_pages.is_empty()
            || (!self.pending_covers.is_empty() && !self.state.is_actively_scrolling());
    }

    /// Runs the test script's steps that are due.
    fn run_script(&mut self, now: u64) {
        while self.shot.is_none() && now >= self.next_step_ms {
            let Some(step) = self.script.pop_front() else { return };
            let d = self.state.density;
            self.next_step_ms = now + 60;
            match step {
                Step::Wait(ms) => self.next_step_ms = now + ms,
                Step::Click(x, y) => {
                    self.cursor = (x * d, y * d);
                    if self.prompt_click(x * d, y * d) || self.settings_click(x * d, y * d) {
                        continue;
                    }
                    self.touch(Touch::Down(x * d, y * d));
                    self.touch(Touch::Up { x: x * d, y: y * d, vx: 0.0, vy: 0.0 });
                }
                Step::Down(x, y) => {
                    self.cursor = (x * d, y * d);
                    self.touch(Touch::Down(x * d, y * d));
                }
                Step::Up(x, y) => self.touch(Touch::Up { x: x * d, y: y * d, vx: 0.0, vy: 0.0 }),
                Step::Freeze => self.state.motion.frozen = true,
                Step::Tick(ms) => {
                    // A press that is held for these ticks counts as held that long.
                    self.script_skew_ms += ms;
                    // A message's time runs out by the ticks too.
                    if let Some(t) = self.state.toast_until.as_mut() {
                        *t = t.checked_sub(std::time::Duration::from_millis(ms)).unwrap_or(*t);
                    }
                    self.state.advance_motion_ms(ms as f32);
                    self.state.tick_taps(now_ms() + self.script_skew_ms);
                    self.dirty = true;
                }
                Step::Move(x, y) => self.pointer_moved(x * d, y * d),
                Step::Scroll(turns) => {
                    let (x, y) = self.cursor;
                    for t in self.wheel.scroll(x, y, 0.0, turns * 60.0 * d, now) {
                        self.touch(t);
                    }
                }
                Step::Drag(x, y, dx, dy) => {
                    self.touch(Touch::Down(x * d, y * d));
                    for i in 1..=10 {
                        let f = i as f32 / 10.0;
                        self.touch(Touch::Move((x + dx * f) * d, (y + dy * f) * d));
                    }
                    self.touch(Touch::Up { x: (x + dx) * d, y: (y + dy) * d, vx: 0.0, vy: 0.0 });
                }
                Step::Type(t) => {
                    self.prompt_key(&Key::Character(t.as_str().into()), Some(&t));
                }
                Step::Key { ctrl, key } => {
                    // The same path as a real key press, with Ctrl held for the press.
                    let named = |n| Key::Named(n);
                    let (k, text): (Key, Option<String>) = match key {
                        ScriptKey::Enter => (named(NamedKey::Enter), None),
                        ScriptKey::Escape => (named(NamedKey::Escape), None),
                        ScriptKey::Backspace => (named(NamedKey::Backspace), None),
                        ScriptKey::Delete => (named(NamedKey::Delete), None),
                        ScriptKey::Right => (named(NamedKey::ArrowRight), None),
                        ScriptKey::Left => (named(NamedKey::ArrowLeft), None),
                        ScriptKey::Up => (named(NamedKey::ArrowUp), None),
                        ScriptKey::Down => (named(NamedKey::ArrowDown), None),
                        ScriptKey::PageUp => (named(NamedKey::PageUp), None),
                        ScriptKey::PageDown => (named(NamedKey::PageDown), None),
                        ScriptKey::Home => (named(NamedKey::Home), None),
                        ScriptKey::End => (named(NamedKey::End), None),
                        ScriptKey::Space => (named(NamedKey::Space), Some(" ".into())),
                        ScriptKey::F10 => (named(NamedKey::F10), None),
                        ScriptKey::F11 => (named(NamedKey::F11), None),
                        ScriptKey::Char(c) => (Key::Character(c.to_string().into()), Some(c.to_string())),
                    };
                    let held = self.mods;
                    if ctrl {
                        self.mods = if cfg!(target_os = "macos") { winit::keyboard::ModifiersState::SUPER } else { winit::keyboard::ModifiersState::CONTROL };
                    }
                    self.key(&k, text.as_deref());
                    self.mods = held;
                }
                Step::Shot(file) => {
                    self.shot = Some(file.into());
                    self.dirty = true;
                }
                Step::Toast { text, action } => {
                    match action.as_deref() {
                        Some("addons") => self.state.toast_with(text, manga_core::ui::ToastAction::Addons),
                        Some("settings") => self.state.toast_with(text, manga_core::ui::ToastAction::TranslateSettings),
                        Some("undo") => self.state.toast_with(text, manga_core::ui::ToastAction::UndoHistory),
                        _ => self.state.toast(text),
                    }
                    self.dirty = true;
                }
                Step::Quit => self.quit = true,
            }
        }
    }

    fn lock_private(&mut self) {
        if self.state.private_unlocked {
            self.state.lock_private_library(&self.db);
            self.dirty = true;
        }
    }

    /// The mouse lights what is under it: not while a dialog box or the settings panel is open
    /// over the page (the search bar is part of the page and does not stop it).
    fn hover_free(&self) -> bool {
        hover_free(self.prompt.as_ref(), self.settings.is_some())
    }

    /// A click while a text box is open: true when the box took it (a click in the search box,
    /// or anything while a dialog is up: its buttons answer it, the rest of the window is shut).
    fn prompt_click(&mut self, x: f32, y: f32) -> bool {
        let Some(p) = self.prompt.as_mut() else { return false };
        match p.inline_rect(self.state.window_w(), self.state.frame_shift()) {
            // A click in the search box types into it.
            Some(r) if r.contains(x, y) => {
                p.focused = true;
                self.dirty = true;
                true
            }
            Some(_) => {
                p.focused = false;
                false
            }
            // A dialog box keeps the clicks to itself; its buttons answer it.
            None => {
                match p.buttons(&self.state) {
                    Some((ok, _)) if ok.contains(x, y) => self.prompt_confirm(),
                    Some((_, cancel)) if cancel.contains(x, y) => self.prompt_cancel(),
                    _ => {}
                }
                self.dirty = true;
                true
            }
        }
    }

    /// A dialog box (not the search bar) is open over the app.
    fn dialog_open(&self) -> bool {
        self.prompt.as_ref().is_some_and(|p| p.inline.is_none())
    }

    /// Enter, or the dialog's OK: the search runs, or the dialog answers.
    fn prompt_confirm(&mut self) {
        let Some(p) = self.prompt.as_mut() else { return };
        if p.inline.is_some() {
            p.focused = false;
            let text = p.text.clone();
            self.state.on_inline_search_submit(text);
            return;
        }
        match p.submit() {
            None => {}
            Some(Answer::Text { kind: SETTING_TEXT, text }) => {
                self.prompt = None;
                if let (Some(key), Some(panel)) = (self.editing_setting.take(), self.settings.as_ref()) {
                    self.host.set_setting(panel.source, key, serde_json::json!(text));
                }
            }
            Some(Answer::Text { kind, text }) => {
                self.prompt = None;
                self.state.on_prompt_result(kind, text, &self.db);
            }
            Some(Answer::SignIn { tracker, user, password }) => {
                self.prompt = None;
                self.state.on_tracker_sign_in_answer(tracker, user, password);
            }
            Some(Answer::Password { kind, p1, p2 }) => {
                self.prompt = None;
                self.state.on_private_password_submit(kind, p1, p2, &self.db);
                self.run_pending_private_backup();
            }
        }
    }

    /// Esc, or the dialog's Cancel: the search box lets go, a dialog closes unanswered.
    fn prompt_cancel(&mut self) {
        let Some(p) = self.prompt.as_mut() else { return };
        if p.inline.is_some() {
            p.focused = false;
            if self.state.search_active {
                self.back();
            }
            return;
        }
        if p.secret && p.kind != manga_core::ui::PROMPT_TRACK_SIGN_IN {
            // What the password was asked for doesn't happen later by surprise.
            self.state.pending_private_action = None;
        }
        self.editing_setting = None;
        self.prompt = None;
    }

    /// Keys while a text box is open; false when the box doesn't want them.
    fn prompt_key(&mut self, key: &Key, text: Option<&str>) -> bool {
        let ctrl = self.ctrl();
        // With the big-screen keyboard open, or its own dialog up, the arrows, Enter and Escape
        // drive the big-screen screen (the twin), not the text.
        self.sync_host();
        let dialog = big_host_focus::owner(&self.state, self.prompt.as_ref(), self.settings.as_ref()) == Some(big_host_focus::Owner::Dialog);
        let on_screen_keyboard = self.state.big.keyboard.is_some();
        let keyboard_open = on_screen_keyboard || dialog;
        if !self.prompt.as_ref().is_some_and(|p| p.focused) {
            return false;
        }
        // A real Enter submits the field, even with the on-screen keyboard open (it does not
        // press the lit on-screen key; the pad's A does that).
        if keyboard_open && matches!(key, Key::Named(NamedKey::Enter)) && self.state.big_on() && enter_submits(dialog, self.host_focus.index) {
            if on_screen_keyboard {
                self.state.big_close_keyboard();
                self.keyboard_edit(manga_core::ui::KeyboardEdit::Submit);
            } else {
                self.prompt_confirm();
            }
            self.dirty = true;
            return true;
        }
        let Some(p) = self.prompt.as_mut() else { return false };
        if field_leaves_to_keyboard(keyboard_open, key) {
            return false;
        }
        match key {
            Key::Named(NamedKey::Enter) => self.prompt_confirm(),
            Key::Named(NamedKey::Escape) => self.prompt_cancel(),
            _ => match if cfg!(target_os = "macos") {
                input::mac_text_key(key, text, ctrl, self.mods.alt_key())
            } else {
                input::text_key(key, text, ctrl)
            } {
                TextKey::Backspace => {
                    p.backspace();
                    self.prompt_changed();
                }
                TextKey::Edit(e) => {
                    let before = p.text.len();
                    p.edit(e);
                    if p.text.len() != before {
                        self.prompt_changed();
                    }
                }
                TextKey::Type(t) => {
                    p.insert(&t);
                    self.prompt_changed();
                }
                TextKey::Paste => {
                    let Some(t) = self.clipboard_text().map(|t| input::pasted(&t)).filter(|t| !t.is_empty()) else { return true };
                    if let Some(p) = self.prompt.as_mut() {
                        p.insert(&t);
                    }
                    self.prompt_changed();
                }
                TextKey::Copy => {
                    if let Some(t) = p.copyable().map(String::from) {
                        self.copy(&t);
                    }
                }
                TextKey::Cut => {
                    if p.copyable().is_some() {
                        let t = p.take_all();
                        self.copy(&t);
                        self.prompt_changed();
                    }
                }
                TextKey::SelectAll => p.select_all(),
                TextKey::Nothing => {}
            },
        }
        self.dirty = true;
        true
    }

    /// One controller or twin event. The core queues the buttons for the window while one of its
    /// own dialogs or its settings panel is open; they are acted on right after.
    fn pad_event(&mut self, ev: manga_core::ui::PadEvent) {
        self.sync_host();
        self.dirty |= self.state.big_input(ev, now_ms(), &self.db);
        self.run_host_presses();
    }

    /// Tells the core whether the window's own dialog or panel has the buttons, and starts the
    /// highlight at the first target when that screen is new.
    fn sync_host(&mut self) {
        if let Some(p) = self.settings.as_mut() {
            p.place(&self.state);
        }
        let owner = big_host_focus::owner(&self.state, self.prompt.as_ref(), self.settings.as_ref());
        self.state.big.host_owns = owner.is_some();
        if owner.is_none() {
            self.state.big.host_presses.clear();
        }
        let seen = owner.map(|o| (o, self.settings.as_ref().and_then(|p| p.choosing)));
        if seen != self.host_seen {
            self.host_seen = seen;
            self.host_focus = Default::default();
        }
    }

    fn run_host_presses(&mut self) {
        for b in std::mem::take(&mut self.state.big.host_presses) {
            self.host_press(b);
        }
    }

    fn host_press(&mut self, b: manga_core::ui::PadButton) {
        use big_host_focus::HostAct;
        let Some(owner) = big_host_focus::owner(&self.state, self.prompt.as_ref(), self.settings.as_ref()) else { return };
        let targets = big_host_focus::targets(owner, &self.state, self.prompt.as_ref(), self.settings.as_ref());
        let act = big_host_focus::decide(owner, &mut self.host_focus, b, &targets);
        let (w, h, d) = (self.state.window_w(), settings_panel::room_h(&self.state), self.state.density);
        self.dirty = true;
        match act {
            HostAct::Nothing => {}
            HostAct::Moved => {
                if let Some(p) = self.settings.as_mut() {
                    p.reveal(self.host_focus.index, w, h, d);
                }
            }
            HostAct::OpenKeyboard => self.open_dialog_keyboard(),
            HostAct::Confirm => self.prompt_confirm(),
            HostAct::Cancel => self.prompt_cancel(),
            HostAct::Back => {
                if self.settings.as_mut().is_some_and(|p| p.back()) {
                    self.settings = None;
                }
            }
            HostAct::Row(i) => {
                if let Some(p) = self.settings.as_mut() {
                    p.reveal(i, w, h, d);
                }
                let t = big_host_focus::targets(owner, &self.state, self.prompt.as_ref(), self.settings.as_ref());
                if let Some(r) = t.get(i) {
                    self.settings_click(r.x + r.w / 2.0, r.y + r.h / 2.0);
                }
            }
        }
    }

    /// Opens the on-screen keyboard for the open dialog, with its question and dots for a
    /// password.
    fn open_dialog_keyboard(&mut self) {
        self.state.big_open_keyboard(manga_core::ui::KeyboardFor::Dialog);
        if let (Some(k), Some(p)) = (self.state.big.keyboard.as_mut(), self.prompt.as_ref()) {
            k.secret = p.secret;
            k.title = p.title.clone();
        }
    }

    /// An edit from the big-screen on-screen keyboard goes to the open text field, as if typed.
    /// Submit is Enter: the search runs or the dialog answers.
    fn keyboard_edit(&mut self, e: manga_core::ui::KeyboardEdit) {
        if self.prompt.is_none() {
            return;
        }
        if e == manga_core::ui::KeyboardEdit::Submit {
            self.prompt_confirm();
            // A password asked in steps (or tried again) is still open: its keyboard comes back
            // with the next question.
            if self.prompt.as_ref().is_some_and(|p| p.inline.is_none()) && self.state.big_on() {
                self.open_dialog_keyboard();
            }
        } else if let Some(p) = self.prompt.as_mut() {
            apply_keyboard_edit(p, e);
            self.prompt_changed();
        }
        self.dirty = true;
    }

    /// The search bar searches again whenever its text changes.
    fn prompt_changed(&mut self) {
        if let Some(p) = self.prompt.as_ref().filter(|p| p.inline.is_some()) {
            let t = p.text.clone();
            self.state.on_inline_search_changed(t);
        }
    }

    /// The system's input method is on while a text box has the keyboard, with its word
    /// list under the text line; off otherwise, so it doesn't take the reader's keys.
    fn sync_ime(&mut self) {
        let Some(g) = self.gfx.as_ref() else { return };
        let field = self.prompt.as_ref().filter(|p| p.focused).map(|p| p.field_rect(&self.state));
        if field.is_some() != self.ime_on {
            self.ime_on = field.is_some();
            g.window.set_ime_allowed(self.ime_on);
        }
        if let Some(f) = field
            && self.ime_area != Some((f.x as i32, f.y as i32))
        {
            self.ime_area = Some((f.x as i32, f.y as i32));
            g.window.set_ime_cursor_area(winit::dpi::PhysicalPosition::new(f.x, f.y), winit::dpi::PhysicalSize::new(f.w, f.h));
        }
    }

    /// Ctrl is held (Cmd on a Mac).
    fn ctrl(&self) -> bool {
        if cfg!(target_os = "macos") { self.mods.super_key() } else { self.mods.control_key() }
    }
}

thread_local! {
    /// The graphics system the window started with, for Settings > About.
    static GRAPHICS_NAME: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The graphics system's name in everyday words.
fn graphics_system_name(b: wgpu::Backend) -> &'static str {
    match b {
        wgpu::Backend::Vulkan => "Vulkan",
        wgpu::Backend::Dx12 => "DirectX 12",
        wgpu::Backend::Metal => "Metal",
        wgpu::Backend::Gl => "OpenGL",
        _ => "Not known",
    }
}

impl ApplicationHandler<Msg> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        match Gfx::new(el) {
            Ok(g) => {
                // A new window starts with no block: give it the one the app last asked for.
                if self.secure_on {
                    hide_from_capture(&g.window, true);
                }
                let hz = g
                    .window
                    .current_monitor()
                    .and_then(|m| m.refresh_rate_millihertz())
                    .map(|m| m as f32 / 1000.0)
                    .filter(|&h| h >= 24.0)
                    .unwrap_or(60.0);
                self.gpu_key = format!("{}@{}Hz", g.adapter_name, hz.round() as u32);
                let static_q = draw_ui::tier_to_quality(g.gpu_tier);
                let chosen_q = self.state.apply_gpu_auto_tier(&self.gpu_key, static_q);
                self.tier_guard = Some(manga_platform::AutoTierGuard::new(draw_ui::quality_to_tier(chosen_q), hz));
                log::info!("Glass Auto GPU tier: gpu='{}' static={:?} effective={:?} hz={:.0}", g.adapter_name, static_q, chosen_q, hz);
                self.gfx = Some(g);
                bookmarks::setup_macos_menu();
                self.state.graphics_name = GRAPHICS_NAME.with(|n| n.borrow().clone());
                // Opened with the window: on Wayland it starts up in the background and
                // must be ready (and know the window has the keyboard) before the first copy.
                self.clipboard();
                // The video engine sets OpenGL up on a window of its own, never shown.
                #[cfg(windows)]
                {
                    let attrs = Window::default_attributes().with_visible(false).with_title("Holo video");
                    self.gl_host = el.create_window(attrs).ok().map(Arc::new);
                }
                if let Some(on) = self.big_fill_pending.take() {
                    self.big_fill(on);
                }
                self.set_density();
                self.push_system_look(None);
                self.state.queue_reader_preloads();
                self.dirty = true;
            }
            Err(e) => {
                log::error!("Holo Manga couldn't open its window: {e}");
                show_startup_failure(&startup_failure_message(&e, Some(&logfile::path(&data_dir()))));
                self.failed_to_start = true;
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if self.state.can_host_server && self.state.desktop_server.running && !self.state.desktop_server.autostart {
                    self.local_server.stop_if_ephemeral();
                }
                el.exit();
            }
            // Minimised or fully covered: the private library locks, as on the phone when
            // the app goes to the background. Showing again redraws at once.
            WindowEvent::Occluded(hidden) => {
                if hidden {
                    self.lock_private();
                } else {
                    self.redraw_after = None;
                    self.dirty = true;
                }
            }
            // The window lost the mouse mid-press (another window came up, Alt+Tab): the press
            // ends with nothing done, as a touch the system takes away does.
            WindowEvent::Focused(false) if self.pressed => {
                self.focus_changed(false);
                self.pressed = false;
                self.state.on_touch(3, self.cursor.0, self.cursor.1, now_ms(), &self.db);
                self.vel.clear();
                self.dirty = true;
            }
            WindowEvent::Focused(false) if self.gfx.as_ref().and_then(|g| g.window.is_minimized()) == Some(true) => {
                self.focus_changed(false);
                self.state.on_closing(&self.db);
                self.state.on_app_background();
                self.flush();
                self.lock_private()
            }
            // Focus gone while a direction is held (Steam's overlay, Alt+Tab): stop moving.
            WindowEvent::Focused(false) => {
                self.focus_changed(false);
                self.state.on_closing(&self.db);
            }
            WindowEvent::Focused(true) => {
                self.focus_changed(true);
                self.state.on_app_foreground(now_ms(), &self.db);
                // The system's Reduce motion may have been changed while the app was behind.
                if self.reduce_checked.elapsed() > Duration::from_secs(5) {
                    self.reduce_checked = Instant::now();
                    reduce_motion::ask(&self.send);
                }
                self.redraw_after = None;
                self.dirty = true;
            }
            WindowEvent::Resized(s) => {
                if let Some(g) = self.gfx.as_mut() {
                    g.resize((s.width.max(1), s.height.max(1)));
                }
                #[cfg(video)]
                self.video_ctl(holo_rtx_player::engine::Ctl::Size(s.width.max(2), s.height.max(2)));
                self.dirty = true;
            }
            WindowEvent::ThemeChanged(theme) => self.push_system_look(Some(theme)),
            WindowEvent::ScaleFactorChanged { .. } => {
                self.set_density();
                self.dirty = true;
            }
            WindowEvent::RedrawRequested => {
                self.draw();
                self.stepped = false;
            }
            WindowEvent::CursorMoved { position, .. } => self.pointer_moved(position.x as f32, position.y as f32),
            WindowEvent::CursorLeft { .. } => {
                self.cursor_in = false;
                self.hover_at(None)
            }
            WindowEvent::MouseInput { state, button, .. } => match (button, state) {
                (MouseButton::Left, ElementState::Pressed) => {
                    self.note_first_input();
                    let (x, y) = self.cursor;
                    if self.prompt_click(x, y) {
                        return;
                    }
                    if self.settings_click(x, y) {
                        return;
                    }
                    self.pressed = true;
                    self.vel.clear();
                    self.vel.add(now_ms(), x, y);
                    self.touch(Touch::Down(x, y));
                }
                (MouseButton::Left, ElementState::Released) if self.pressed => {
                    self.pressed = false;
                    let (vx, vy) = self.vel.get(now_ms());
                    self.touch(Touch::Up { x: self.cursor.0, y: self.cursor.1, vx, vy });
                }
                (MouseButton::Back, ElementState::Pressed) if !self.dialog_open() => self.back(),
                // Right-click picks a chapter on a title page (then click or Shift+click more).
                (MouseButton::Right, ElementState::Pressed) if !self.dialog_open() && !self.pressed => {
                    let (x, y) = self.cursor;
                    if self.state.on_secondary_click(x, y, &self.db) {
                        self.dirty = true;
                    }
                }
                _ => {}
            },
            WindowEvent::MouseWheel { delta, .. } => {
                if self.pressed || self.dialog_open() {
                    return;
                }
                let (mut dx, mut dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 60.0 * self.state.density, y * 60.0 * self.state.density),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32),
                };
                if self.state.shift_down && dx == 0.0 && dy != 0.0 {
                    dx = dy;
                    dy = 0.0;
                }
                if let Some(p) = self.settings.as_mut() {
                    p.scroll_by(-dy, self.state.window_w(), settings_panel::room_h(&self.state), self.state.density);
                    self.dirty = true;
                    return;
                }
                // Big Picture layers (including BigLayer::Versions) take the wheel before modal/page handlers.
                if dy != 0.0 && self.state.big_owns_input() {
                    if self.state.big_wheel(dy) {
                        self.dirty = true;
                    }
                    return;
                }
                // Scrollable panels (Versions, Chapters, Episodes, Subtitles, Choice menus, Tracking sheets, Title Info modal)
                // take the wheel; any other modal keeps the wheel so nothing under it scrolls or turns.
                let page_x = self.cursor.0 - self.state.frame_shift();
                if self.state.title_info_wheel(page_x, self.cursor.1, dx, dy) {
                    self.dirty = true;
                    return;
                }
                if dy != 0.0 && (self.state.jump_wheel(dy) || self.state.choice_scroll_by(-dy) || self.state.tracking_scroll_by(-dy)) {
                    self.dirty = true;
                    return;
                }
                if self.state.modal_open() {
                    return;
                }
                // Over the video the wheel is the volume.
                // A notch a step: a touchpad's many small steps add up first.
                if self.state.screen == manga_core::ui::Screen::Player {
                    if self.player_wheel.signum() != dy.signum() {
                        self.player_wheel = 0.0;
                    }
                    self.player_wheel += dy;
                    if self.player_wheel.abs() + 0.01 < 60.0 * self.state.density {
                        return;
                    }
                    let k = if self.player_wheel > 0.0 { manga_core::ui::ReaderKey::Up } else { manga_core::ui::ReaderKey::Down };
                    self.player_wheel = 0.0;
                    if self.state.player_key(k, now_ms()) {
                        self.dirty = true;
                    }
                    return;
                }
                // In a page-by-page reader the wheel turns pages.
                if dy != 0.0 && self.state.reader_wheel(dy, now_ms() as i64, &self.db) {
                    self.dirty = true;
                    return;
                }
                let (x, y) = self.cursor;
                for t in self.wheel.scroll(x, y, dx, dy, now_ms()) {
                    self.touch(t);
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                self.state.shift_down = self.mods.shift_key();
            }
            // Japanese, Chinese, Korean and other input methods: the word being composed,
            // then the finished text.
            WindowEvent::Ime(ime) => {
                if let Some(p) = self.prompt.as_mut().filter(|p| p.focused) {
                    match ime {
                        winit::event::Ime::Preedit(word, _) => p.preedit = word,
                        winit::event::Ime::Commit(text) => {
                            p.preedit.clear();
                            p.insert(&text);
                            self.prompt_changed();
                        }
                        winit::event::Ime::Disabled => p.preedit.clear(),
                        winit::event::Ime::Enabled => {}
                    }
                    self.dirty = true;
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.state.cover_room_changed();
                self.key(&event.logical_key, event.text.as_deref());
            }
            _ => {}
        }
        if self.quit {
            if self.state.can_host_server && self.state.desktop_server.running && !self.state.desktop_server.autostart {
                self.local_server.stop_if_ephemeral();
            }
            el.exit();
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        // The page being read and the spot in the episode are kept.
        self.state.on_closing(&self.db);
        // So is the window's size, unless a video had it full screen.
        if let Some(g) = self.gfx.as_ref()
            && g.window.fullscreen().is_none()
        {
            let size = g.window.inner_size().to_logical::<f64>(g.window.scale_factor());
            let place = WindowPlace { w: size.width, h: size.height, maximised: g.window.is_maximized() };
            if place.w >= 320.0 && place.h >= 240.0 {
                let _ = std::fs::write(WindowPlace::file(), place.to_text());
            }
        }
        // The sharpener lets go of the card first; pulling it away mid-page crashed.
        if !self.sharpen.stop(std::time::Duration::from_secs(5)) {
            eprintln!("Holo Manga: the sharpener was still busy when the app closed");
        }
        // The clipboard uses the window's connection, which closes after this.
        self.clipboard = None;
        self.gfx = None;
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, msg: Msg) {
        if let Msg::Pad(ev) = msg {
            if self.focused {
                self.pad_event(ev);
                self.pad_hides_pointer |= matches!(ev, manga_core::ui::PadEvent::Down(_));
                self.log_pad();
            }
            return;
        }
        self.answer(msg);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.sync_pad_reader();
        if let Some(p) = self.settings.as_mut() {
            p.place(&self.state);
        }
        self.sync_ime();
        let now = now_ms();
        self.state.clock_ms = now;
        self.state.tz_offset_ms = local_utc_offset_ms();
        if self.state.ble_nearby.is_some() {
            self.state.on_ble_tick(now, &self.db);
            self.dirty |= self.state.needs_redraw;
        }
        for t in self.wheel.tick(now) {
            self.touch(t);
        }
        if self.gfx.is_some() {
            self.run_script(now);
        }
        self.sync_host();
        self.dirty |= self.state.big_input_tick(now, &self.db);
        self.run_host_presses();
        self.log_pad();
        // The top bar's battery and Wi-Fi are read when the clock's minute turns.
        let minute = now / 60_000;
        // Only a page that draws the top bar needs the clock and the status; they are read on a
        // worker (the Windows Wi-Fi question is not quick).
        if self.state.big_top_bar_shown() {
            if minute != self.big_status_minute {
                self.big_status_minute = minute;
                let send = self.send.clone();
                let _ = std::thread::Builder::new().name("big-status".into()).spawn(move || {
                    send(Msg::BigStatus(manga_core::ui::BigStatus { battery: big_start::battery(), wifi: big_start::wifi() }));
                });
                self.dirty = true;
            }
        } else {
            self.big_status_minute = u64::MAX;
        }
        if self.state.tick_taps(now) {
            self.dirty = true;
        }
        if self.state.needs_scroll_frame() && !self.stepped {
            // The time step is whole refresh periods of the monitor, phase-locked, not the jittery
            // wall time between two runs of this step (a window gets no vsync time from winit).
            if self.rate_read.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
                self.rate_read = Some(Instant::now());
                if let Some(mhz) = self.gfx.as_ref().and_then(|g| g.window.current_monitor()).and_then(|m| m.refresh_rate_millihertz()) {
                    self.state.frame_clock.set_period(1000.0 / mhz as f32);
                }
            }
            self.state.step_scroll_locked(self.clock0.elapsed().as_nanos() as i64);
            self.state.flush_reader_progress(now as i64, &self.db);
            self.stepped = true;
            self.dirty = true;
        } else if !self.state.needs_scroll_frame() {
            self.state.frame_clock.note_idle();
            self.state.flush_reader_progress(now as i64, &self.db);
        }
        // A shown indicator turns a step at a time when nothing else moves.
        if self.state.tick_indicator(now) {
            self.dirty = true;
        }
        if self.state.check_sync_stall(now, &self.db) {
            self.dirty = true;
        }
        // The automatic library check, when due.
        let checking = self.state.lib_sync.is_some();
        self.state.tick_auto_update((now / 1000) as i64, &self.db);
        // And the automatic backup.
        let toasts = self.state.active_toast().is_some();
        self.state.tick_auto_backup((now / 1000) as i64, local_time(), &self.db);
        self.dirty |= toasts != self.state.active_toast().is_some();
        self.dirty |= checking != self.state.lib_sync.is_some();
        // The reader's bars hide when their time is up: one wake-up, not a steady tick.
        self.dirty |= self.state.reader_hud_tick(now);
        let minute_wake = self.state.big_top_bar_shown().then(|| (minute + 1) * 60_000);
        let hud_wake = [self.state.reader_hud_wake(), self.state.big_input_wake(), minute_wake].into_iter().flatten().min();
        let player_ticking = self.state.player_wants_tick();
        if player_ticking {
            let shown = self.state.player_osd_visible();
            let had_hud = self.state.player.as_ref().is_some_and(|p| p.hud.is_some());
            let had_note = self.state.player.as_ref().is_some_and(|p| p.note.is_some());
            let had_lock_hint = self.state.player.as_ref().is_some_and(|p| p.locked && now < p.lock_hint_until);
            self.state.player_tick(now);
            let now_hud = self.state.player.as_ref().is_some_and(|p| p.hud.is_some());
            let now_note = self.state.player.as_ref().is_some_and(|p| p.note.is_some());
            let now_lock_hint = self.state.player.as_ref().is_some_and(|p| p.locked && now < p.lock_hint_until);
            self.dirty |= shown != self.state.player_osd_visible()
                || had_hud != now_hud
                || had_note != now_note
                || had_lock_hint != now_lock_hint;
        }
        #[cfg(video)]
        self.sync_subtitles();
        #[cfg(video)]
        if std::mem::take(&mut self.rtx_files_arrived) && self.video_look.as_ref().is_some_and(|l| l.needs_rtx()) && !self.video_rtx {
            // The picture settings wanted NVIDIA's files, which are here now.
            self.reopen_video();
        }
        // The pointer hides with the player's controls, as nothing on the picture needs it.
        // Never while the browser-check card is up: its buttons need the pointer.
        let hide = (self.state.screen == manga_core::ui::Screen::Player && !self.state.player_osd_visible() && self.state.browser_check_layout().is_none()) || (self.pad_hides_pointer && self.state.big_on());
        if hide != self.cursor_hidden
            && let Some(g) = self.gfx.as_ref()
        {
            g.window.set_cursor_visible(!hide);
            self.cursor_hidden = hide;
        }
        let minimized = self.gfx.as_ref().and_then(|g| g.window.is_minimized()) == Some(true);
        if !minimized {
            self.state.tick_auto_sync(now, &self.db);
        }
        self.flush();
        if self.quit {
            if self.state.can_host_server && self.state.desktop_server.running && !self.state.desktop_server.autostart {
                self.local_server.stop_if_ephemeral();
            }
            return el.exit();
        }
        let animating = self.state.spinner_drawn
            || !self.pending_pages.is_empty()
            || (!self.pending_covers.is_empty() && !self.state.is_actively_scrolling());
        if let Some(at) = self.redraw_after {
            // The window was hidden at the last try: wait, then try again.
            if Instant::now() < at {
                el.set_control_flow(ControlFlow::WaitUntil(at));
                return;
            }
            self.redraw_after = None;
        }
        if (self.dirty || animating)
            && let Some(g) = self.gfx.as_ref()
        {
            g.window.request_redraw();
        }
        let waiting_on_time = animating || self.wheel.active() || self.state.needs_scroll_frame() || !self.script.is_empty();
        let auto_sync_wake = if minimized { None } else { self.state.auto_sync_wake_ms() };
        let next_wake = [hud_wake, self.state.indicator_wake_ms(), self.state.player_tick_wake_ms(), self.state.tap_wake_ms(), auto_sync_wake]
            .into_iter()
            .flatten()
            .min();
        el.set_control_flow(if waiting_on_time {
            ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(16))
        } else if let Some(at) = next_wake {
            ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(at.saturating_sub(now).max(1)))
        } else if self.state.settings.auto_update_hours > 0 || self.state.settings.auto_backup_hours > 0 {
            // Idle, but the automatic check and backup need the clock looked at now and then.
            ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(60))
        } else {
            ControlFlow::Wait
        });
    }
}

/// Writes the app's log (`HOLO_LOG=debug` for more) to `log.txt` in the data folder, and on
/// Linux and the Mac to the terminal as well. Windows, a window program with no terminal, has
/// the file only.
struct Logger {
    level: log::LevelFilter,
    file: Option<Mutex<logfile::Capped<std::fs::File>>>,
    terminal: bool,
}

/// The level a log source may speak at, given the level asked for.
fn level_for(asked: log::LevelFilter, target: &str) -> log::LevelFilter {
    // The HTTP library prints request headers at Trace, and html5ever logs every HTML token at Debug.
    if target.starts_with("ureq") || target.starts_with("html5ever") || target.starts_with("markup5ever") {
        asked.min(log::LevelFilter::Info)
    } else {
        asked
    }
}

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= level_for(self.level, m.target())
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            let line = format!("{} {}: {}", r.level(), r.target(), r.args());
            if let Some(f) = &self.file {
                f.lock().unwrap_or_else(|e| e.into_inner()).line(&line);
            }
            if self.terminal || self.file.is_none() {
                eprintln!("{line}");
            }
        }
    }
    fn flush(&self) {}
}

/// Returns a friendly human-readable device name for Statistics & Holo Sync.
fn detect_device_name() -> String {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn hm_mac_computer_name(buf: *mut std::ffi::c_char, cap: usize) -> std::ffi::c_int;
        }
        let mut buf = [0 as std::ffi::c_char; 256];
        if unsafe { hm_mac_computer_name(buf.as_mut_ptr(), buf.len()) } != 0 {
            let s = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(v) = std::env::var("COMPUTERNAME") {
            let s = v.trim();
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(raw) = std::fs::read_to_string("/etc/hostname") {
            let s = raw.trim();
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    if let Ok(v) = std::env::var("HOSTNAME") {
        let s = v.trim();
        if !s.is_empty() {
            return s.to_string();
        }
    }
    if let Some(prod) = big_start::product_name() {
        let s = prod.trim();
        if !s.is_empty() {
            return s.to_string();
        }
    }
    #[cfg(target_os = "macos")]
    {
        "macOS".into()
    }
    #[cfg(target_os = "windows")]
    {
        "Windows".into()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        "Linux".into()
    }
}

fn main() {
    // Headless embedded Holo Server mode (`holo-desktop --server-only`): zero window/GPU, 0.0% idle CPU.
    if let Some(code) = local_server::maybe_run_server_only() {
        std::process::exit(code);
    }
    // tools/package-linux.sh: the menu entry and icons for a .deb or .rpm, then stop.
    #[cfg(target_os = "linux")]
    if let Some(root) = std::env::args().find_map(|a| a.strip_prefix("--package-files=").map(PathBuf::from)) {
        if let Err(e) = menu_entry::package_files(&root) {
            eprintln!("couldn't write the package files: {e}");
            std::process::exit(1);
        }
        return;
    }
    // tools/bundle-desktop.sh macos: the Mac app's icon file, then stop.
    if let Some(out) = std::env::args().find_map(|a| a.strip_prefix("--write-icns=").map(PathBuf::from)) {
        if let Err(e) = std::fs::write(&out, mac_icon::icns()) {
            eprintln!("couldn't write {}: {e}", out.display());
            std::process::exit(1);
        }
        return;
    }
    app_update::wait_for_relaunch_parent();
    // Two memory pools, not one per busy thread: the picture threads otherwise each keep
    // what they freed, and the app holds far more memory than it uses.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
    let level = match std::env::var("HOLO_LOG").as_deref() {
        Ok("debug") => log::LevelFilter::Debug,
        Ok("trace") => log::LevelFilter::Trace,
        _ => log::LevelFilter::Info,
    };
    let file = logfile::open(&data_dir()).map(Mutex::new);
    let _ = log::set_logger(Box::leak(Box::new(holo_logsafe::Scrubbed(Logger { level, file, terminal: !cfg!(windows) })))).map(|_| log::set_max_level(level));

    let data = data_dir();
    if let Err(e) = std::fs::create_dir_all(&data) {
        show_startup_failure(&format!("Holo Manga couldn't make its folder {}: {e}", data.display()));
        std::process::exit(1);
    }
    let startup_link = single_instance::cli_deep_link();
    if let Some(ref url) = startup_link {
        if single_instance::try_forward(&data, url) {
            return;
        }
    }
    bookmarks::restore_all(&data);
    let event_loop = match EventLoop::<Msg>::with_user_event().build() {
        Ok(el) => el,
        Err(e) => {
            show_startup_failure(&format!("Holo Manga couldn't start its window system: {e}"));
            std::process::exit(1);
        }
    };
    let proxy = Mutex::new(event_loop.create_proxy());
    let send: host::Sender = Arc::new(move |m| {
        let _ = proxy.lock().unwrap().send_event(m);
    });
    let window_send = send.clone();
    bookmarks::install_macos_url_handler(window_send.clone());
    if !std::env::args().any(|a| a.starts_with("--shot") || a.starts_with("--bench")) {
        single_instance::start_listener(&data, window_send.clone());
    }
    #[cfg(windows)]
    {
        let is_automated_run = std::env::var_os("HOLO_SHOT").is_some()
            || std::env::var_os("HOLO_SCRIPT").is_some()
            || std::env::args().any(|a| a.starts_with("--shot") || a.starts_with("--bench"));
        if !is_automated_run {
            if let Ok(exe) = std::env::current_exe() {
                single_instance::register_windows_protocol(&exe);
            }
        }
    }
    // The bot-check window (and libmpv on Windows), unpacked from inside this program on first start.
    let parts = bundle::ready(&data, bundle::PARTS, bundle::PARTS_ID);
    // The single-file build adds itself to the app menu, so it shows its name and icon.
    // Installed from a package, the package's entry is used and the loose file's goes.
    #[cfg(target_os = "linux")]
    if parts.is_some() {
        let share = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
        if let (Some(share), Ok(exe)) = (share, std::env::current_exe()) {
            if menu_entry::adds_entry(&exe, Path::new("/usr/share")) {
                menu_entry::install(&share, &exe);
            } else {
                menu_entry::remove_own(&share);
            }
        }
    }
    let browser = Arc::new(browser::Browser::new(browser_program(parts.as_deref()), Vec::new()));
    // HOLO_IDLE=<seconds> changes how long idle extension modules stay loaded (and, if set,
    // the bot-check window too); the bot-check window otherwise ends a few seconds after its last page.
    let idle_env = std::env::var("HOLO_IDLE").ok().and_then(|v| v.parse().ok()).map(Duration::from_secs);
    let idle = idle_env.unwrap_or(host::IDLE_LIMIT);
    browser.watch(idle_env.unwrap_or(browser::LINGER));
    let mut host = Host::start(&data, idle, send);
    let app_gate = host.gate();

    let db_path = data.join("manga.db");
    let (db, on_file) = match MangaDb::open(&db_path) {
        Ok(db) => (db, true),
        Err(e) => {
            eprintln!("Holo Manga couldn't open its library ({e}); nothing will be saved this time");
            (MangaDb::open_in_memory().expect("a library in memory"), false)
        }
    };
    let scale = std::env::var("HOLO_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0f32);
    let mut state = AppState::new(scale);
    state.check_writes_elsewhere = on_file && host.start_db(&db_path);
    state.big.input.trace = log::log_enabled!(log::Level::Debug);
    state.desktop = true;
    state.can_host_server = !cfg!(feature = "appstore");
    state.converted_extensions = true;
    state.metalfx = cfg!(target_os = "macos");
    state.apple_ai_video = manga_platform::gpu::apple_ai_video_supported();
    state.apple_ai_pages = sharpen::apple_ai_image_supported();
    state.big_leave_key = input::leave_key_label(cfg!(target_os = "macos"));
    reduce_motion::ask(&window_send);
    pad::start(window_send.clone());
    state.addons.pack_parts = addons::pack_parts();
    #[cfg(not(feature = "appstore"))]
    state.on_addon_size(manga_core::addons::Addon::Torrentio, torrentio::pinned().size as u64);
    // A first start is told before anything is saved.
    let fresh = db.is_fresh();
    state.load_from_db(&db);
    let _ = db.set_local_device_name(&detect_device_name());
    {
        let args: Vec<String> = std::env::args().collect();
        let game = big_start::deck_game_mode(&|k| std::env::var(k).ok(), big_start::product_name().as_deref());
        state.big_start_choice(big_start::arg_choice(&args), game, fresh, &db);
        big_start::refit(&mut state);
    }
    tracking::start_up(&mut state, &data, &db);
    sync::start_up(&mut state, &db);
    state.clear_abandoned_manual_sync_resume(&db);
    state.show_setup_if_needed();
    if let Some(url) = startup_link {
        state.on_deep_link(&url, false, &db);
    }
    // Test aid, only when asked for: the update errors page with sample causes (nothing saved).
    if std::env::var_os("HOLO_DEBUG_ERRORS").is_some() {
        state.debug_sample_errors(&db);
    }
    state.cmds.push(AppCmd::ReloadExtensions);
    if !state.library.is_empty() {
        state.refresh_repo_lists(AppState::repo_now(), false);
    }
    let script = match std::env::var_os("HOLO_SCRIPT") {
        Some(f) => match std::fs::read_to_string(&f).map_err(|e| e.to_string()).and_then(|t| script::parse(&t)) {
            Ok(steps) => steps.into(),
            Err(e) => {
                eprintln!("The test script {} can't be used: {e}", Path::new(&f).display());
                std::process::exit(2);
            }
        },
        None => VecDeque::new(),
    };
    app_update::cleanup_old_binary(&data);
    #[cfg(not(feature = "appstore"))]
    if script.is_empty()
        && std::env::var_os("HOLO_SHOT").is_none()
        && !std::env::args().any(|a| a.starts_with("--shot") || a.starts_with("--bench"))
    {
        state.maybe_auto_check_app_update(AppState::repo_now());
    }
    let translator = translator::Translator::start(&data, &state, window_send.clone());
    addons::report_disk(&data, &window_send);
    let rtx_send = window_send.clone();
    std::thread::spawn(move || {
        let (video, hdr, card) = player::rtx_check();
        rtx_send(Msg::Rtx { video, hdr, card });
    });
    let sharpen_send = window_send.clone();
    let sharpen = sharpen::Worker::start(move |d| sharpen_send(Msg::Sharpened(d)));
    state.emit_lan_cache_config(None);
    state.cmds.push(AppCmd::UpdateCachePolicy {
        pool_mb: state.settings.cache_pool_mb,
        ttl_days: state.settings.cache_ttl_days,
    });
    state.cmds.push(AppCmd::RefreshCacheStatus);
    let local_server = local_server::Manager::new(data.clone(), window_send.clone());
    if state.can_host_server {
        local_server.startup(state.settings.desktop_server_enabled);
    }
    let mut app = App {
        host,
        browser,
        translator,
        tracking: tracking::Tracking::new(&data, window_send.clone(), Some(Arc::new(app_gate))),
        sync: sync::SyncWorker::new(&data, window_send.clone()),
        local_server,
        ble: ble::BleWorker::new(window_send.clone()),
        sharpen,
        awake: awake::Awake::new(),
        video_volume: 1.0,
        player_wheel: 0.0,
        redraw_after: None,
        state,
        db,
        gfx: None,
        tier_guard: None,
        gpu_key: String::new(),
        last_present: None,
        pending_pages: VecDeque::new(),
        pending_covers: VecDeque::new(),
        failed_to_start: false,
        #[cfg(windows)]
        pictures_resent: false,
        batch: Batch::new(),
        dirty: true,
        cursor: (0.0, 0.0),
        cursor_in: false,
        pressed: false,
        vel: Velocity::default(),
        wheel: Wheel::new(10.0),
        prompt: None,
        scale,
        quit: false,
        update_relaunch_path: None,
        script,
        next_step_ms: 0,
        script_skew_ms: 0,
        reduce_checked: Instant::now(),
        focused: true,
        stepped: false,
        rate_read: None,
        clock0: Instant::now(),
        shot: None,
        send: window_send,
        clipboard: None,
        mods: winit::keyboard::ModifiersState::empty(),
        ime_on: false,
        ime_area: None,
        #[cfg(video)]
        video: None,
        video_subs: 0,
        video_src: None,
        video_headers: Vec::new(),
        video_relay: None,
        video_audio: Vec::new(),
        video_look: None,
        video_rtx: false,
        rtx_files_arrived: false,
        rtx_stop: Arc::new(addons::Stop::default()),
        player_fullscreen: false,
        big_was_full: false,
        big_fill_pending: None,
        big_status_minute: u64::MAX,
        pad_hides_pointer: false,
        secure_on: false,
        frame_log: FrameLog::new(std::env::var_os("HOLO_FRAME_LOG").is_some()),
        cursor_hidden: false,
        #[cfg(windows)]
        gl_host: None,
        hdr_video: false,
        sdr_white: 203.0,
        mpv_lib: mpv_library(parts.as_deref()),
        holo_ffmpeg_lib: holo_ffmpeg_library(parts.as_deref()),
        rtx_getting: false,
        settings: None,
        editing_setting: None,
        host_focus: Default::default(),
        host_seen: None,
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("Holo Manga stopped: {e}");
    }
    if app.failed_to_start {
        std::process::exit(STARTUP_FAILED_CODE);
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    use std::path::PathBuf;

    #[test]
    fn keyboard_edits_change_the_prompt() {
        use crate::prompt::{Answer, Prompt};
        use manga_core::ui::KeyboardEdit as E;
        let mut p = Prompt::dialog(7, "Name".into(), String::new(), String::new());
        for e in [E::Insert("h".into()), E::Insert("i".into()), E::Insert("!".into())] {
            assert_eq!(super::apply_keyboard_edit(&mut p, e), None);
        }
        assert_eq!(p.text, "hi!");
        super::apply_keyboard_edit(&mut p, E::Backspace);
        assert_eq!(p.text, "hi");
        // The cursor goes one letter left, so the next letter lands before the last one.
        super::apply_keyboard_edit(&mut p, E::Left);
        super::apply_keyboard_edit(&mut p, E::Insert("o".into()));
        assert_eq!(p.text, "hoi");
        super::apply_keyboard_edit(&mut p, E::Right);
        super::apply_keyboard_edit(&mut p, E::Insert("?".into()));
        assert_eq!(p.text, "hoi?");
        assert_eq!(super::apply_keyboard_edit(&mut p, E::Submit), Some(Answer::Text { kind: 7, text: "hoi?".into() }));
    }

    #[test]
    fn a_password_is_typed_and_answered_without_showing_it() {
        use crate::prompt::{Answer, Prompt};
        use manga_core::ui::KeyboardEdit as E;
        let mut p = Prompt::password(2, "");
        for c in ["s", "e", "c"] {
            super::apply_keyboard_edit(&mut p, E::Insert(c.into()));
        }
        assert!(p.secret, "it keeps drawing dots");
        assert_eq!(super::apply_keyboard_edit(&mut p, E::Submit), Some(Answer::Password { kind: 2, p1: "sec".into(), p2: String::new() }));
    }

    #[test]
    fn closing_lets_a_search_box_go_and_keeps_its_words() {
        use crate::prompt::Prompt;
        use manga_core::ui::KeyboardEdit as E;
        let mut bar = Prompt::inline("moon".into(), "Search".into(), true, (10, 10, 10, 44));
        assert_eq!(super::apply_keyboard_edit(&mut bar, E::Close), None);
        assert!(!bar.focused, "typing goes back to the page's own keys");
        assert_eq!(bar.text, "moon");
        let mut dialog = Prompt::dialog(1, "Name".into(), String::new(), "abc".into());
        assert_eq!(super::apply_keyboard_edit(&mut dialog, E::Close), None);
        assert!(dialog.focused, "a dialog stays as it is");
    }

    #[test]
    fn a_real_keyboard_types_into_the_field_while_the_on_screen_one_is_open() {
        use winit::keyboard::{Key, NamedKey as N};
        // The letters the twin uses for X, Y and the Menu button are letters in the field.
        for c in ["x", "y", "m", "q", "7", " ", "X"] {
            assert!(!super::field_leaves_to_keyboard(true, &Key::Character(c.into())), "{c:?} is typed");
        }
        assert!(!super::field_leaves_to_keyboard(true, &Key::Named(N::Backspace)), "Backspace deletes in the field");
        assert!(!super::field_leaves_to_keyboard(true, &Key::Named(N::Space)));
        // The keys that drive the on-screen keyboard go to the twin.
        for k in [N::ArrowUp, N::ArrowDown, N::ArrowLeft, N::ArrowRight, N::Enter, N::Escape, N::Tab, N::PageUp, N::PageDown] {
            assert!(super::field_leaves_to_keyboard(true, &Key::Named(k)), "{k:?} drives the keyboard");
            assert!(!super::field_leaves_to_keyboard(false, &Key::Named(k)), "{k:?} keeps its old work with no keyboard open");
        }
        for c in ["x", "m"] {
            assert!(!super::field_leaves_to_keyboard(false, &Key::Character(c.into())));
        }
    }

    #[test]
    fn a_real_enter_submits_the_field_but_still_presses_a_lit_dialog_button() {
        // A search box (no dialog), or the on-screen keyboard open: Enter submits.
        assert!(super::enter_submits(false, 0));
        assert!(super::enter_submits(false, 2));
        // A dialog with its text line lit: Enter submits (it does not open the on-screen keyboard).
        assert!(super::enter_submits(true, 0));
        // A dialog with Cancel or OK lit: Enter is A on that button.
        assert!(!super::enter_submits(true, 1));
        assert!(!super::enter_submits(true, 2));
    }

    #[test]
    fn the_search_bar_does_not_stop_the_mouse_lighting_the_page_but_a_dialog_does() {
        use crate::prompt::Prompt;
        let bar = Prompt::inline(String::new(), "Search".into(), false, (10, 10, 10, 44));
        let dialog = Prompt::dialog(1, "Name".into(), "".into(), String::new());
        assert!(super::hover_free(None, false));
        assert!(super::hover_free(Some(&bar), false), "the search bar belongs to the page");
        assert!(!super::hover_free(Some(&dialog), false), "a dialog is over the page");
        assert!(!super::hover_free(None, true), "so is the settings panel");
    }

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<std::ffi::OsString> + 'a {
        move |k| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| v.into())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_flatpak_uses_its_own_sandbox_data_dir() {
        let plain = [("HOME", "/home/a"), ("XDG_DATA_HOME", "/home/a/.local/share")];
        assert_eq!(super::data_dir_from(&env(&plain)), PathBuf::from("/home/a/.local/share/holo-manga"));
        // Inside Flatpak, XDG_DATA_HOME points to the app's own sandbox folder (no host filesystem access needed).
        let flatpak = [("HOME", "/home/a"), ("FLATPAK_ID", "io.github.holo_collab.HoloManga"), ("XDG_DATA_HOME", "/home/a/.var/app/io.github.holo_collab.HoloManga/data")];
        assert_eq!(super::data_dir_from(&env(&flatpak)), PathBuf::from("/home/a/.var/app/io.github.holo_collab.HoloManga/data/holo-manga"));
        assert_eq!(super::data_dir_from(&env(&[("HOLO_DATA", "/t"), ("FLATPAK_ID", "x")])), PathBuf::from("/t"));
    }

    #[test]
    fn the_window_is_named_after_the_flatpak_so_the_task_bar_finds_its_icon() {
        assert_eq!(super::window_app_id(&env(&[])), "holo-manga");
        assert_eq!(super::window_app_id(&env(&[("FLATPAK_ID", "io.github.holo_collab.HoloManga")])), "io.github.holo_collab.HoloManga");
    }

    #[test]
    fn the_licenses_page_is_written_out_for_the_browser() {
        let data = std::env::temp_dir().join(format!("holo-licenses-{}", std::process::id()));
        let opened = super::desktop_page("file:///android_asset/licenses.html", &data);
        assert_eq!(std::path::Path::new(&opened), data.join("licenses.html"));
        let page = std::fs::read_to_string(&opened).unwrap();
        assert!(page.contains("mpv (libmpv)") && page.contains("FFmpeg") && page.contains("GNU LESSER GENERAL PUBLIC LICENSE"));
        assert_eq!(super::desktop_page("https://example.org/help", &data), "https://example.org/help", "other pages are opened as they are");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn dates_come_out_right_including_a_leap_day() {
        assert_eq!(super::date_of(1_796_239_800_000), (2026, 12, 2, 19, 30));
        assert_eq!(super::date_of(1_709_164_860_000), (2024, 2, 29, 0, 1));
    }

    #[test]
    fn windows_time_zone_minutes_become_an_offset_east_of_utc() {
        const HOUR: i64 = 3_600_000;
        // Singapore: 480 minutes ahead, no summer time.
        assert_eq!(super::offset_from_windows_bias(-480, 0, 0, 0), 8 * HOUR);
        // New York in summer: 300 behind, an hour less in daylight time.
        assert_eq!(super::offset_from_windows_bias(300, 0, -60, 2), -4 * HOUR);
        assert_eq!(super::offset_from_windows_bias(300, 0, -60, 1), -5 * HOUR);
        // Unknown answer from Windows: the standard offset.
        assert_eq!(super::offset_from_windows_bias(-420, 0, -60, 0xFFFF_FFFF), 7 * HOUR);
    }
}

#[cfg(test)]
mod browser_tests {
    #[test]
    fn windows_browser_command_keeps_every_part_of_the_address() {
        let url = "https://anilist.co/api/v2/oauth/authorize?client_id=1&response_type=token&state=s";
        assert_eq!(super::windows_start_args(url), format!("/c start \"\" \"{url}\""));
        // A quote cannot end the quoted address early.
        assert!(!super::windows_start_args("https://x/a\"&calc").trim_start_matches("/c start \"\" \"").trim_end_matches('"').contains('"'));
    }

    #[test]
    fn other_systems_pass_the_address_as_one_argument() {
        let url = "https://x/a?b=1&c=2&state=s";
        if cfg!(windows) {
            assert_eq!(super::browser_command(url), ("cmd".to_string(), vec![super::windows_start_args(url)]));
        } else if cfg!(target_os = "macos") {
            assert_eq!(super::browser_command(url), ("open".to_string(), vec![url.to_string()]));
        } else {
            assert_eq!(super::browser_command(url), ("xdg-open".to_string(), vec![url.to_string()]));
        }
    }

    #[test]
    fn the_opener_never_logs_the_address() {
        let url = "https://myanimelist.net/v1/oauth2/authorize?response_type=code&client_id=c&code_challenge=VERIFIER&state=STATE";
        let line = super::open_failure_line(url, &std::io::Error::other("no such program"));
        for secret in ["state=", "STATE", "code_challenge", "VERIFIER", "client_id", "?"] {
            assert!(!line.contains(secret), "{secret} in {line}");
        }
        assert_eq!(line, "could not open the browser for myanimelist.net");
        // Failing for real logs only that line.
        let mut asked = Vec::new();
        super::open_with(url, |program, args| {
            asked.push((program.to_string(), args.to_vec()));
            Err(std::io::Error::other("no such program"))
        });
        assert_eq!(asked.len(), 1);
    }

    #[test]
    fn the_logger_caps_the_http_library_so_a_trace_log_never_prints_a_token() {
        use log::{Level, LevelFilter, Log, Metadata};
        fn at(level: Level, target: &str) -> Metadata<'_> {
            Metadata::builder().level(level).target(target).build()
        }
        let logger = super::Logger { level: LevelFilter::Trace, file: None, terminal: true };
        // The HTTP library prints the bytes of every request at Trace, headers and all.
        for target in ["ureq", "ureq_proto::client::flow", "ureq::unversioned::transport"] {
            assert!(!logger.enabled(&at(Level::Trace, target)), "{target} at Trace");
            assert!(!logger.enabled(&at(Level::Debug, target)), "{target} at Debug");
            assert!(logger.enabled(&at(Level::Info, target)), "{target} at Info still shows");
        }
        // Everything else still follows the level asked for.
        assert!(logger.enabled(&at(Level::Trace, "manga_core")));
        assert!(logger.enabled(&at(Level::Trace, "holo_track::worker")));
        assert_eq!(super::level_for(LevelFilter::Debug, "ureq_proto"), LevelFilter::Info);
        assert_eq!(super::level_for(LevelFilter::Warn, "ureq_proto"), LevelFilter::Warn, "never raised");
    }
}
