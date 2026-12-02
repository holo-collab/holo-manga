//! Holo Manga on Windows and Linux: the phone app's screens in a window, answered by
//! Mihon and Aniyomi extensions through `manga-ext-host`.

// A window program on Windows: no console window opens beside it.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod awake;
mod browser;
mod bundle;
mod convert;
mod icon;
mod tl_pack;
mod translator;
#[cfg(target_os = "linux")]
mod menu_entry;
mod host;
mod input;
mod memos;
mod pickers;
#[cfg(any(target_os = "linux", windows))]
mod rtx_files;
mod player;
mod prompt;
mod script;
mod settings_panel;
mod sharpen;
mod source_list;

use host::{Host, Msg};
use input::{Touch, Velocity, Wheel};
use manga_core::db::MangaDb;
use manga_core::model::MangaItem;
use manga_core::ui::{AppCmd, AppState, PendingPrivateAction};
use manga_draw::batch::Batch;
use manga_ext_host::helper::{Handlers, Launch};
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
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

/// The picture store: 40 cover slots to start (10 a row), growing to 100 when a big window
/// shows more; older covers make way after that. Kept small to keep memory low.
const RENDERER: RendererConfig = RendererConfig { image_atlas: (3200, 1280), image_atlas_max_h: 3200, glyph_atlas: (2048, 1024) };

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[cfg(unix)]
fn local_utc_offset_ms() -> i64 {
    unsafe {
        let t: libc::time_t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff as i64 * 1000
    }
}

#[cfg(windows)]
fn local_utc_offset_ms() -> i64 {
    #[repr(C)]
    struct TimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: [u16; 8],
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: [u16; 8],
        daylight_bias: i32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTimeZoneInformation(info: *mut TimeZoneInformation) -> u32;
    }
    unsafe {
        let mut info: TimeZoneInformation = std::mem::zeroed();
        let mode = GetTimeZoneInformation(&mut info);
        offset_from_windows_bias(info.bias, info.standard_bias, info.daylight_bias, mode)
    }
}

#[cfg(not(any(unix, windows)))]
fn local_utc_offset_ms() -> i64 {
    0
}

/// Windows counts minutes to add to local time to reach UTC, with a summer change on top
/// when it answers 2 (daylight time) and a winter one when it answers 1.
#[cfg_attr(not(windows), allow(dead_code))]
fn offset_from_windows_bias(bias: i32, standard: i32, daylight: i32, mode: u32) -> i64 {
    let extra = match mode {
        1 => standard,
        2 => daylight,
        _ => 0,
    };
    -((bias + extra) as i64) * 60_000
}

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
    let _ = st;
    if realesrgan { sharpen::Model::RealEsrgan } else { sharpen::Model::Xlsr }
}

fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("HOLO_DATA") {
        return d.into();
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(home).join("Holo Manga")
    } else if cfg!(target_os = "macos") {
        home().join("Library/Application Support/Holo Manga")
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share")).join("holo-manga")
    }
}

/// How to start the extension helper: Java and the helper's jars, looked for beside the
/// program first, then where a source checkout builds them.
fn helper_launch(data: &Path, parts: Option<&Path>) -> Launch {
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let libs = std::env::var_os("HOLO_HELPER_DIR")
        .map(PathBuf::from)
        .or_else(|| parts.map(|p| p.join("helper")))
        .or_else(|| Some(exe_dir.join("helper")).filter(|d| d.is_dir()))
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../desktop/ext-helper/build/dist"));
    let java_name = if cfg!(windows) { "java.exe" } else { "java" };
    let java = std::env::var_os("HOLO_JAVA")
        .map(PathBuf::from)
        .or_else(|| parts.map(|p| p.join("jre/bin").join(java_name)))
        .or_else(|| Some(exe_dir.join("jre/bin").join(java_name)).filter(|p| p.is_file()))
        .or_else(|| std::env::var_os("JAVA_HOME").map(|h| PathBuf::from(h).join("bin").join(java_name)).filter(|p| p.is_file()))
        .unwrap_or_else(|| java_name.into());
    Launch::java(&java, &libs, &data.join("helper"))
}

/// The bot-check window program: unpacked with the other parts, or beside this one, unless
/// HOLO_BROWSER names another.
fn browser_program(parts: Option<&Path>) -> PathBuf {
    if let Some(p) = std::env::var_os("HOLO_BROWSER") {
        return p.into();
    }
    let name = if cfg!(windows) { "holo-browser.exe" } else { "holo-browser" };
    if let Some(p) = parts {
        return p.join(name);
    }
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name))).unwrap_or_else(|| name.into())
}

/// mpv's engine for the app's own player: HOLO_MPV_LIB if set; on Windows the LGPL build
/// that comes with the app, unpacked with the other parts or beside the program. None
/// uses the system's (Linux).
fn mpv_library(parts: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("HOLO_MPV_LIB") {
        return Some(p.into());
    }
    if !cfg!(windows) {
        return None;
    }
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("libmpv-2.dll")));
    parts.map(|p| p.join("libmpv-2.dll")).into_iter().chain(beside).find(|p| p.is_file())
}

/// Opens an address in the computer's own browser.
/// Private manga stay out of screenshots and screen sharing, as the phone keeps them out of
/// its screenshots. Windows can do this for a window; Linux desktops have no such request.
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
    #[cfg(not(windows))]
    let _ = (window, on);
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

fn open_in_browser(url: &str) {
    let r = if cfg!(windows) {
        std::process::Command::new("cmd").args(["/c", "start", "", url]).spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if let Err(e) = r {
        log::warn!("couldn't open {url}: {e}");
    }
}

/// The window and its drawing. Fields go in this order on purpose: the drawing is let go
/// before the surface, and the surface before the window.
struct Gfx {
    renderer: Renderer,
    pages: PagePass,
    gl: Gl,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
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

#[cfg(test)]
mod window_tests {
    #[test]
    fn the_first_window_fits_the_screen() {
        assert_eq!(super::window_size(None), (1280.0, 820.0), "screen unknown (Wayland)");
        assert_eq!(super::window_size(Some((2560.0, 1440.0))), (1280.0, 820.0));
        let (w, h) = super::window_size(Some((1280.0, 800.0)));
        assert!(w <= 1280.0 * 0.92 && h <= 800.0 * 0.85, "{w} x {h}");
        assert!(w >= 900.0, "still wide enough for the sidebar layout");
    }
}

impl Gfx {
    fn new(el: &ActiveEventLoop) -> Result<Gfx, String> {
        let icon = winit::window::Icon::from_rgba(icon::rgba(64), 64, 64).ok();
        let attrs = Window::default_attributes()
            .with_title("Holo Manga")
            .with_inner_size({
                let screen = el.primary_monitor().map(|m| m.size().to_logical::<f64>(m.scale_factor())).map(|s| (s.width, s.height));
                let (w, h) = window_size(screen);
                LogicalSize::new(w, h)
            })
            .with_window_icon(icon);
        // Wayland names the app (for the task bar and a .desktop file) instead of taking an icon.
        #[cfg(target_os = "linux")]
        let attrs = winit::platform::wayland::WindowAttributesExtWayland::with_name(attrs, "holo-manga", "holo-manga");
        let window = Arc::new(el.create_window(attrs).map_err(|e| format!("the window wasn't made: {e}"))?);
        // WGPU_BACKEND=vulkan|dx12|metal|gl picks the graphics system when the default misbehaves.
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(el.owned_display_handle())));
        let surface = instance.create_surface(window.clone()).map_err(|e| format!("can't draw into the window: {e}"))?;
        let (adapter, device, queue) = pollster::block_on(manga_platform::gpu::adapter(&instance, Some(&surface)))?;
        let info = adapter.get_info();
        log::info!("drawing with {} on {:?}", info.name, info.backend);
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("this graphics chip can't draw into the window")?;
        // Plain 8-bit colour, not the sRGB kind: the app's colours are already final.
        let formats = surface.get_capabilities(&adapter).formats;
        config.format = [wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureFormat::Rgba8Unorm]
            .into_iter()
            .find(|f| formats.contains(f))
            .unwrap_or(config.format.remove_srgb_suffix());
        config.present_mode = wgpu::PresentMode::Fifo;
        config.alpha_mode = wgpu::CompositeAlphaMode::Opaque;
        config.desired_maximum_frame_latency = 2;
        surface.configure(&device, &config);
        let gl = Gl::new(device, queue, config.format);
        let renderer = Renderer::new(&gl, RENDERER);
        let pages = PagePass::new(&gl);
        Ok(Gfx { renderer, pages, gl, surface, config, window })
    }

    fn size(&self) -> (u32, u32) {
        let s = self.window.inner_size();
        (s.width.max(1), s.height.max(1))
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
    translator: translator::Translator,
    sharpen: sharpen::Worker,
    awake: awake::Awake,
    state: AppState,
    db: MangaDb,
    gfx: Option<Gfx>,
    batch: Batch,
    dirty: bool,
    cursor: (f32, f32),
    pressed: bool,
    vel: Velocity,
    wheel: Wheel,
    prompt: Option<Prompt>,
    /// The person's own size setting on top of the screen's.
    scale: f32,
    quit: bool,
    /// A test script's steps still to run, and when the next may run.
    script: VecDeque<Step>,
    next_step_ms: u64,
    /// Save the next frame here.
    shot: Option<PathBuf>,
    /// For answers from threads the window starts (file choosers).
    send: host::Sender,
    clipboard: Option<arboard::Clipboard>,
    /// A video playing, in the app's own player or mpv or VLC.
    playing: Option<player::Playing>,
    /// mpv's engine that came with the app (Windows), for the app's own player.
    mpv_lib: Option<PathBuf>,
    /// NVIDIA's RTX video files are being downloaded.
    rtx_getting: bool,
    /// A source's settings, open over the app; and the setting being typed, if any.
    settings: Option<SettingsPanel>,
    editing_setting: Option<String>,
}

impl App {
    fn touch(&mut self, t: Touch) {
        let now = now_ms();
        match t {
            Touch::Down(x, y) => self.state.on_touch(0, x, y, now, &self.db),
            Touch::Move(x, y) => self.state.on_touch(1, x, y, now, &self.db),
            Touch::Up { x, y, vx, vy } => self.state.on_touch_up_with_vel(x, y, vx, vy, now, &self.db),
        }
        self.dirty = true;
    }

    /// A key press: the open prompt takes it first, then going back, full screen and the reader.
    fn key(&mut self, key: &Key, text: Option<&str>) {
        if self.prompt_key(key, text) {
            return;
        }
        match key {
            Key::Named(NamedKey::Escape | NamedKey::BrowserBack) => match self.settings.as_mut() {
                Some(p) => {
                    if p.back() {
                        self.settings = None;
                    }
                    self.dirty = true;
                }
                None => self.back(),
            },
            Key::Named(NamedKey::F11) => {
                if let Some(g) = self.gfx.as_ref() {
                    let full = g.window.fullscreen().is_some();
                    g.window.set_fullscreen((!full).then_some(winit::window::Fullscreen::Borderless(None)));
                }
            }
            _ if self.settings.is_none() => {
                if let Some(k) = input::reader_key_for(key)
                    && self.state.reader_key(k, now_ms() as i64, &self.db)
                {
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    /// mpv options for the player settings: upscaler, smooth motion, skip and subtitles.
    /// `outside`: for mpv outside the app, which does RTX through Windows' video processor.
    fn look(st: &manga_core::ui::AppState, outside: bool) -> Vec<String> {
        let s = &st.settings;
        let dir = data_dir().join("shaders");
        if s.player_upscaler != "off" && !s.player_upscaler.is_empty() && let Err(e) = player::write_shaders(&dir) {
            log::warn!("couldn't write the player's shaders: {e}");
            return Vec::new();
        }
        let mut a = player::look_args(&s.player_upscaler, s.player_smooth, &dir);
        if outside {
            a.extend(player::rtx_args(st.rtx_video && s.player_upscaler == "rtx", st.rtx_hdr && s.player_rtx_hdr));
        }
        match player::control_args(s.player_skip_s, s.player_subs_on, &data_dir().join("mpv")) {
            Ok(c) => a.extend(c),
            Err(e) => log::warn!("couldn't write the player's keys: {e}"),
        }
        a
    }

    /// The app's own player, unless mpv or VLC is chosen or mpv's engine isn't here.
    /// Returns the program, NVIDIA's libraries when RTX plays, and where it writes errors.
    #[cfg(any(target_os = "linux", windows))]
    fn own_player(&mut self) -> Option<(PathBuf, Option<PathBuf>, PathBuf)> {
        if self.state.settings.player_external {
            return None;
        }
        // The engine that came with the app is checked by name, not loaded into the app.
        if !self.mpv_lib.as_ref().is_some_and(|p| p.is_file()) && !holo_rtx_player::mpv::available(None) {
            log::info!("mpv's engine (libmpv) isn't here, so videos open in mpv or VLC");
            return None;
        }
        let exe = std::env::current_exe().ok()?;
        Some((exe, self.rtx_libs(), data_dir().join("player.log")))
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn own_player(&mut self) -> Option<(PathBuf, Option<PathBuf>, PathBuf)> {
        None
    }

    /// NVIDIA's libraries for the player when RTX is chosen and they're here; fetches them
    /// if missing (this video then plays without RTX).
    #[cfg(any(target_os = "linux", windows))]
    fn rtx_libs(&mut self) -> Option<PathBuf> {
        let st = &self.state;
        if !(st.rtx_video && st.settings.player_upscaler == "rtx") {
            return None;
        }
        let data = data_dir();
        if !rtx_files::ready(&data) {
            let getting = self.rtx_getting;
            self.get_rtx_files();
            self.state.toast(if getting {
                "NVIDIA's RTX video files are still downloading, so this plays without RTX"
            } else {
                "Getting NVIDIA's RTX video files first, so this plays without RTX"
            });
            return None;
        }
        Some(rtx_files::libs(&data))
    }

    /// Downloads NVIDIA's RTX video files once, from NVIDIA.
    fn get_rtx_files(&mut self) {
        #[cfg(any(target_os = "linux", windows))]
        {
            if self.rtx_getting || rtx_files::ready(&data_dir()) {
                return;
            }
            self.rtx_getting = true;
            self.state.toast(format!("Getting NVIDIA's RTX video files ({} MB, once)", rtx_files::PACKAGE_MB));
            let send = self.send.clone();
            std::thread::spawn(move || {
                let r = (|| {
                    let resp = ureq::get(rtx_files::PACKAGE).call().map_err(|e| e.to_string())?;
                    let size = resp.body().content_length();
                    let say = |t: String| send(Msg::Toast(t));
                    rtx_files::install(&rtx_files::dir(&data_dir()), resp.into_body().into_reader(), size, rtx_files::PACKAGE_SHA256, &say)
                })();
                send(Msg::RtxFiles(r));
            });
        }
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

    fn set_density(&mut self) {
        if let Some(g) = self.gfx.as_ref() {
            self.state.density = (g.window.scale_factor() as f32 * self.scale).max(0.5);
            self.wheel = Wheel::new(10.0 * self.state.density);
        }
    }

    /// Hands the app's requests to the extension host; the rest are the window's.
    fn flush(&mut self) {
        let cmds: Vec<AppCmd> = self.state.cmds.drain(..).collect();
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
            match cmd {
                AppCmd::ShowTextPrompt { kind, title, hint, initial } => self.prompt = Some(Prompt::dialog(kind, title, hint, initial)),
                AppCmd::ShowInlineSearch { show, focus, initial, hint, top_px, height_px, left_px, right_px } => {
                    self.prompt = show.then(|| Prompt::inline(initial, hint, focus, (left_px, top_px, right_px, height_px)));
                }
                AppCmd::OpenWebView { url, .. } => {
                    open_in_browser(&desktop_page(&url, &data_dir()));
                    self.state.on_webview_closed();
                }
                AppCmd::ExitApp => self.quit = true,
                AppCmd::GetRtxFiles => self.get_rtx_files(),
                AppCmd::SetKeepScreenOn(on) => self.awake.set(on),
                AppCmd::SetSecureScreen(on) => {
                    if let Some(g) = self.gfx.as_ref() {
                        hide_from_capture(&g.window, on);
                    }
                }
                AppCmd::CopyToClipboard { text, .. } => self.copy(&text),
                AppCmd::ShowSelectableText { body, .. } => self.copy(&body),
                AppCmd::PickBackupToCreate { is_private } => pickers::save_backup(self.send.clone(), is_private, pickers::backup_name(is_private, local_time())),
                AppCmd::PickBackupToRestore { preset_private } => pickers::open_backup(self.send.clone(), preset_private),
                AppCmd::PickLocalFolder => pickers::choose_folder(self.send.clone()),
                AppCmd::StopPlayer => {
                    if let Some(p) = self.playing.take() {
                        p.stop();
                    }
                }
                AppCmd::PausePlayer => self.playing.iter().for_each(|p| p.pause(true)),
                AppCmd::ResumePlayer => self.playing.iter().for_each(|p| p.pause(false)),
                AppCmd::SeekPlayer { ms } => self.playing.iter().for_each(|p| p.seek(ms)),
                AppCmd::SetPlayerSpeed { speed } => self.playing.iter().for_each(|p| p.speed(speed)),
                AppCmd::FetchSubtitle { url, .. } => self.playing.iter().for_each(|p| p.subtitle(&url)),
                AppCmd::PromptPrivateSetup { error } => self.prompt = Some(Prompt::password(1, &error)),
                AppCmd::PromptPrivateUnlock { error, .. } => self.prompt = Some(Prompt::password(2, &error)),
                AppCmd::PromptPrivateChangePwd { error } => self.prompt = Some(Prompt::password(3, &error)),
                _ => {}
            }
            self.dirty = true;
        }
    }

    /// A click meant for the settings panel; true if it took it.
    fn settings_click(&mut self, x: f32, y: f32) -> bool {
        let (w, h, d) = (self.state.width, self.state.height, self.state.density);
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
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().map_err(|e| log::warn!("no clipboard: {e}")).ok();
        }
        match self.clipboard.as_mut().map(|c| c.set_text(text.to_string())) {
            Some(Ok(())) => self.state.toast("Copied"),
            _ => self.state.toast("Couldn't copy"),
        }
    }

    fn answer(&mut self, msg: Msg) {
        let now = now_ms();
        let db = &self.db;
        let st = &mut self.state;
        match msg {
            Msg::Sources(list) => {
                st.sources = list;
                st.sync_installed_flags();
            }
            Msg::Feed { source_id, page, items, more, err } => st.on_source_feed_loaded(source_id, page, items, more, err, db),
            Msg::GlobalSearch { source_id, query, items, err } => st.on_global_search_loaded(source_id, &query, items, err),
            Msg::Details { item, err } => st.on_manga_details_loaded(if err.is_some() { MangaItem::default() } else { *item }, err, db),
            Msg::Chapters { source_id, url, chapters, err } => st.on_chapters_loaded(source_id, &url, chapters, err, now as i64, db),
            Msg::PageList { source_id, url, pages, err } => st.on_page_list_loaded(source_id, &url, pages, err, now as i64, db),
            Msg::Page { key, index, w, h, rgba } => {
                st.on_page_arrived(&key, index);
                match self.gfx.as_mut() {
                    Some(g) => g.pages.upload_rgba(&g.gl, key.clone(), w, h, &rgba),
                    None => {
                        if let Some(r) = st.reader.as_mut() {
                            r.requested_pages.remove(&key);
                        }
                    }
                }
                st.on_page_size(&key, index, w, h, db);
                // Sharpening while reading, pages near the one shown first.
                if st.settings.npu_upscale && w > 0 && h > 0 && w.max(h) < 2600 && !st.reader_chapter_presharpened() {
                    let near = st.reader.as_ref().is_some_and(|r| (index - r.current_page as i32).abs() <= 2);
                    let model = sharpen_model(st, st.settings.npu_model_realesrgan);
                    self.sharpen.add(sharpen::Job::Page { key, index, w, h, rgba, model }, near);
                }
            }
            Msg::Sharpened(sharpen::Done::Page { key, index, w, h, rgba }) => {
                let wanted = st.settings.npu_upscale && st.reader.as_ref().is_some_and(|r| r.requested_pages.contains(&key));
                if wanted {
                    if let Some(g) = self.gfx.as_mut() {
                        g.pages.upload_rgba(&g.gl, key, w, h, &rgba);
                    }
                    if let Some(r) = st.reader.as_mut() {
                        r.page_sizes.insert(index as usize, (w, h));
                    }
                }
            }
            Msg::Sharpened(sharpen::Done::Device(name)) => st.sharpen_device = Some(name),
            Msg::Sharpened(sharpen::Done::Chapter { chapter_id, result }) => match result {
                Ok(pages) => st.on_chapter_sharpened(chapter_id, pages, None),
                Err(e) => st.on_chapter_sharpened(chapter_id, 0, Some(e)),
            },
            Msg::PageFailed { key, index, err } => st.on_page_failed(&key, index, err),
            Msg::DownloadProgress { chapter_id, done, total } => st.on_chapter_download_progress(chapter_id, done, total),
            Msg::DownloadDone { chapter_id, dir, err } => st.on_chapter_download_done(chapter_id, dir, err, db),
            Msg::Cover { key, w, h, rgba } => {
                let ok = w > 0 && h > 0;
                if ok && let Some(g) = self.gfx.as_mut() {
                    g.renderer.icon(&g.gl, &key, &rgba, w, h);
                }
                st.on_cover_result(&key, ok);
            }
            Msg::Repo(Ok(list)) => st.merge_repo_extensions(list),
            Msg::Repo(Err(e)) => st.toast(format!("Repo error: {e}")),
            Msg::Installed { pkg, ok, msg } => st.on_extension_installed(&pkg, ok, &msg),
            Msg::Filters { source_id, json } => st.on_source_filters_loaded(source_id, &json),
            Msg::Videos { json, err } => st.on_videos_loaded(&json, &err),
            Msg::Toast(t) => st.toast(t),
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
                if st.rtx_files_wanted() {
                    st.cmds.push(AppCmd::GetRtxFiles);
                }
            }
            Msg::RtxFiles(r) => {
                self.rtx_getting = false;
                match r {
                    Ok(()) => {
                        st.rtx_files_needed = false;
                        st.toast("NVIDIA's RTX video files are ready");
                    }
                    Err(e) => st.toast(format!("Couldn't get NVIDIA's RTX video files: {e}")),
                }
            }
            Msg::Translate(e) => {
                use holo_translate::worker::Event;
                match e {
                    Event::Progress { chapter_id, done, total } => st.on_chapter_translate_progress(chapter_id, done, total),
                    Event::Translated { chapter_id, error, translated } => st.on_chapter_translated(chapter_id, error, translated, db),
                    Event::Log { chapter_id, line } => st.on_chapter_translate_log(chapter_id, line, db),
                    Event::Checked { ok, message } => st.on_translate_checked(ok, message, db),
                    Event::Models { models } => st.on_translate_models(models),
                    Event::Pack { installed, key_set } => st.on_translate_pack(installed, key_set),
                }
            }
            Msg::BackupPicked { path, create, private } => {
                let action = if create { PendingPrivateAction::CreateBackup(path.clone()) } else { PendingPrivateAction::RestoreBackup(path.clone()) };
                if private && !st.private_unlocked {
                    st.request_private_unlock(action);
                } else if create {
                    st.create_backup(&self.db, Path::new(&path), private);
                } else {
                    st.restore_backup(&mut self.db, Path::new(&path), private);
                }
            }
            Msg::FolderPicked(path) => st.set_local_dir(path, db),
            Msg::Settings { source, json, err } => match self.settings.as_mut() {
                Some(p) if p.source == source => p.refresh(&json, err),
                _ => {
                    let name = st.sources.iter().find(|s| s.id == source).map(|s| s.name.clone()).unwrap_or_else(|| "Source".into());
                    self.settings = Some(SettingsPanel::new(source, name, &json, err));
                }
            },
            Msg::Hoster { token, json, err } => st.on_hoster_loaded(&token, &json, &err),
            Msg::Resolved { json, err } => st.on_video_resolved(&json, &err),
            Msg::PlayAt { url, title, resume_ms, hold } => {
                let smooth = st.settings.player_smooth;
                let own = self.own_player();
                let mut look = App::look(&self.state, own.is_none());
                let mut errors = None;
                let found = match own {
                    Some((program, rtx, log)) => {
                        look = player::own_player_args(&look, rtx.as_deref(), smooth, self.mpv_lib.as_deref());
                        errors = Some(log);
                        Some((player::Kind::Mpv, program))
                    }
                    None => player::find(),
                };
                let st = &mut self.state;
                match found {
                    None => st.on_playback_error("To play videos, install mpv (mpv.io) or VLC (videolan.org), then try again."),
                    Some((kind, program)) => match player::Playing::start(kind, &program, &url, &title, resume_ms, &look, errors, hold, self.send.clone()) {
                        Ok(p) => self.playing = Some(p),
                        Err(e) => st.on_playback_error(&e),
                    },
                }
            }
            Msg::PlayFailed(e) => st.on_playback_error(&e),
            Msg::Playback { playing, pos_ms, dur_ms } => st.on_playback_state(playing, false, pos_ms, dur_ms, 0, 0, db),
            Msg::PlayerClosed => {
                self.playing = None;
                if st.player.is_some() {
                    st.close_player(db);
                }
            }
        }
        self.dirty = true;
    }

    fn draw(&mut self) {
        let Some(g) = self.gfx.as_mut() else { return };
        let (w, h) = g.size();
        g.resize((w, h));
        self.state.width = w as f32;
        self.state.height = h as f32;
        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                g.surface.configure(&g.gl.device, &g.config);
                self.dirty = true;
                return;
            }
            other => {
                log::debug!("no frame to draw into: {}", match other { wgpu::CurrentSurfaceTexture::Timeout => "timed out", wgpu::CurrentSurfaceTexture::Occluded => "window hidden", _ => "other" });
                self.dirty = true;
                return;
            }
        };
        g.gl.begin_frame();
        draw_ui::draw_app(&g.gl, &mut g.renderer, &mut g.pages, &mut self.batch, &mut self.state);
        if let Some(p) = self.settings.as_ref() {
            p.draw(&g.gl, &mut g.renderer, &mut self.batch, &self.state);
        }
        if let Some(p) = self.prompt.as_ref() {
            p.draw(&g.gl, &mut g.renderer, &mut self.batch, &self.state);
        }
        let view = frame.texture.create_view(&Default::default());
        g.gl.finish(&view, (w, h));
        g.gl.queue.present(frame);
        if let Some(file) = self.shot.take() {
            let px = g.gl.capture((w, h));
            match image::save_buffer(&file, &px, w, h, image::ColorType::Rgba8) {
                Ok(()) => log::info!("saved {}", file.display()),
                Err(e) => log::warn!("couldn't save {}: {e}", file.display()),
            }
        }
        self.dirty = g.renderer.wants_redraw();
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
                    if self.settings_click(x * d, y * d) {
                        continue;
                    }
                    self.touch(Touch::Down(x * d, y * d));
                    self.touch(Touch::Up { x: x * d, y: y * d, vx: 0.0, vy: 0.0 });
                }
                Step::Move(x, y) => self.cursor = (x * d, y * d),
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
                Step::Key(k) => {
                    let named = match k {
                        ScriptKey::Enter => NamedKey::Enter,
                        ScriptKey::Escape => NamedKey::Escape,
                        ScriptKey::Backspace => NamedKey::Backspace,
                        ScriptKey::Right => NamedKey::ArrowRight,
                        ScriptKey::Left => NamedKey::ArrowLeft,
                        ScriptKey::Space => NamedKey::Space,
                        ScriptKey::F11 => NamedKey::F11,
                    };
                    self.key(&Key::Named(named), None);
                }
                Step::Shot(file) => {
                    self.shot = Some(file.into());
                    self.dirty = true;
                }
                Step::Quit => self.quit = true,
            }
        }
    }

    /// Keys while a text box is open; false when the box doesn't want them.
    fn prompt_key(&mut self, key: &Key, text: Option<&str>) -> bool {
        let Some(p) = self.prompt.as_mut().filter(|p| p.focused) else { return false };
        match key {
            Key::Named(NamedKey::Enter) => {
                if p.inline.is_some() {
                    p.focused = false;
                    let text = p.text.clone();
                    self.state.on_inline_search_submit(text);
                } else {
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
                        Some(Answer::Password { kind, p1, p2 }) => {
                            self.prompt = None;
                            self.state.on_private_password_submit(kind, p1, p2, &self.db);
                            self.run_pending_private_backup();
                        }
                    }
                }
            }
            Key::Named(NamedKey::Escape) => {
                if p.inline.is_some() {
                    p.focused = false;
                } else {
                    self.prompt = None;
                }
            }
            Key::Named(NamedKey::Backspace) => {
                p.text.pop();
                if p.inline.is_some() {
                    let t = p.text.clone();
                    self.state.on_inline_search_changed(t);
                }
            }
            _ => {
                let Some(t) = text.filter(|t| !t.chars().any(char::is_control)) else { return true };
                p.text.push_str(t);
                if p.inline.is_some() {
                    let t = p.text.clone();
                    self.state.on_inline_search_changed(t);
                }
            }
        }
        self.dirty = true;
        true
    }
}

impl ApplicationHandler<Msg> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        match Gfx::new(el) {
            Ok(g) => {
                self.gfx = Some(g);
                self.set_density();
                self.state.queue_reader_preloads();
                self.dirty = true;
            }
            Err(e) => {
                eprintln!("Holo Manga couldn't open its window: {e}");
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => {
                if let Some(g) = self.gfx.as_mut() {
                    g.resize((s.width.max(1), s.height.max(1)));
                }
                self.dirty = true;
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                self.set_density();
                self.dirty = true;
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                if self.pressed {
                    self.vel.add(now_ms(), self.cursor.0, self.cursor.1);
                    self.touch(Touch::Move(self.cursor.0, self.cursor.1));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => match (button, state) {
                (MouseButton::Left, ElementState::Pressed) => {
                    let (x, y) = self.cursor;
                    if let Some(p) = self.prompt.as_mut() {
                        match p.inline_rect(self.state.width) {
                            // A click in the search box types into it.
                            Some(r) if r.contains(x, y) => {
                                p.focused = true;
                                self.dirty = true;
                                return;
                            }
                            Some(_) => p.focused = false,
                            // A dialog box keeps the clicks to itself.
                            None => return,
                        }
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
                (MouseButton::Back, ElementState::Pressed) => self.back(),
                _ => {}
            },
            WindowEvent::MouseWheel { delta, .. } => {
                if self.pressed {
                    return;
                }
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 60.0 * self.state.density, y * 60.0 * self.state.density),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32),
                };
                if let Some(p) = self.settings.as_mut() {
                    p.scroll_by(-dy, self.state.width, self.state.height, self.state.density);
                    self.dirty = true;
                    return;
                }
                let (x, y) = self.cursor;
                for t in self.wheel.scroll(x, y, dx, dy, now_ms()) {
                    self.touch(t);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(&event.logical_key, event.text.as_deref());
            }
            _ => {}
        }
        if self.quit {
            el.exit();
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        self.gfx = None;
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, msg: Msg) {
        self.answer(msg);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = now_ms();
        self.state.clock_ms = now;
        self.state.tz_offset_ms = local_utc_offset_ms();
        for t in self.wheel.tick(now) {
            self.touch(t);
        }
        if self.gfx.is_some() {
            self.run_script(now);
        }
        if self.state.pending_center_tap.is_some() {
            self.state.tick_taps(now);
            self.dirty = true;
        }
        if self.state.needs_scroll_frame() {
            self.state.step_scroll();
            self.dirty = true;
        }
        self.flush();
        if self.quit {
            return el.exit();
        }
        let animating = self.state.spinner_drawn || self.state.pending_center_tap.is_some() || self.state.active_toast().is_some();
        if (self.dirty || animating)
            && let Some(g) = self.gfx.as_ref()
        {
            g.window.request_redraw();
        }
        let waiting_on_time = animating || self.wheel.active() || self.state.needs_scroll_frame() || !self.script.is_empty();
        el.set_control_flow(if waiting_on_time { ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(16)) } else { ControlFlow::Wait });
    }
}

/// Prints the app's log to the terminal (`HOLO_LOG=debug` for more). On Windows, where a
/// window program has no terminal, it goes to `log.txt` in the data folder instead.
struct Logger {
    level: log::LevelFilter,
    file: Option<Mutex<std::fs::File>>,
}

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= self.level
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            match &self.file {
                Some(f) => {
                    use std::io::Write;
                    let _ = writeln!(f.lock().unwrap(), "{} {}: {}", r.level(), r.target(), r.args());
                }
                None => eprintln!("{} {}: {}", r.level(), r.target(), r.args()),
            }
        }
    }
    fn flush(&self) {}
}

fn main() {
    // The app starts itself as its video player, with mpv's command line.
    #[cfg(any(target_os = "linux", windows))]
    if std::env::args().nth(1).as_deref() == Some("--holo-player") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        if let Err(e) = holo_rtx_player::play::play(&args) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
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
    let file = if cfg!(windows) {
        let dir = data_dir();
        let _ = std::fs::create_dir_all(&dir);
        std::fs::File::create(dir.join("log.txt")).ok().map(Mutex::new)
    } else {
        None
    };
    let _ = log::set_logger(Box::leak(Box::new(Logger { level, file }))).map(|_| log::set_max_level(level));

    let data = data_dir();
    if let Err(e) = std::fs::create_dir_all(&data) {
        eprintln!("Holo Manga couldn't make its folder {}: {e}", data.display());
        std::process::exit(1);
    }
    let event_loop = match EventLoop::<Msg>::with_user_event().build() {
        Ok(el) => el,
        Err(e) => {
            eprintln!("Holo Manga couldn't start its window system: {e}");
            std::process::exit(1);
        }
    };
    let proxy = Mutex::new(event_loop.create_proxy());
    let send: host::Sender = Arc::new(move |m| {
        let _ = proxy.lock().unwrap().send_event(m);
    });
    let notices = send.clone();
    let window_send = send.clone();
    // The Java runtime, helper and bot-check window, from inside this program (first start
    // unpacks them).
    let parts = bundle::ready(&data, bundle::PARTS, bundle::PARTS_ID);
    // The single-file build adds itself to the app menu, so it shows its name and icon.
    #[cfg(target_os = "linux")]
    if parts.is_some() {
        let share = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
        if let (Some(share), Ok(exe)) = (share, std::env::current_exe()) {
            menu_entry::install(&share, &exe);
        }
    }
    let browser = Arc::new(browser::Browser::new(browser_program(parts.as_deref()), Vec::new()));
    // HOLO_IDLE=<seconds> changes how long Java and the bot-check window stay up unused.
    let idle = std::env::var("HOLO_IDLE").ok().and_then(|v| v.parse().ok()).map(Duration::from_secs).unwrap_or(host::IDLE_LIMIT);
    browser.watch(idle);
    let handlers = Handlers {
        on_call: Arc::new(move |kind, msg| match kind {
            "page" => browser.open(msg),
            _ => serde_json::json!({"err": format!("{kind} isn't on desktop yet")}),
        }),
        on_event: Arc::new(move |e| {
            if e["event"] == "notice"
                && let Some(t) = e["text"].as_str()
            {
                notices(Msg::Toast(t.to_string()));
            } else if e["event"] == "episode_progress" {
                // An episode saving inside the helper; a negative total is an estimate.
                let n = |k: &str| e[k].as_i64().unwrap_or(0);
                notices(Msg::DownloadProgress { chapter_id: n("chapter"), done: n("done") as i32, total: n("total") as i32 });
            }
        }),
        on_log: Arc::new(|l| {
            if l.starts_with("E/") || l.starts_with("W/") {
                log::warn!(target: "extensions", "{l}");
            }
        })
    };
    let host = Host::start(helper_launch(&data, parts.as_deref()), handlers, &data, send);
    host.set_idle_limit(idle);

    let db = MangaDb::open(&data.join("manga.db")).unwrap_or_else(|e| {
        eprintln!("Holo Manga couldn't open its library ({e}); nothing will be saved this time");
        MangaDb::open_in_memory().expect("a library in memory")
    });
    let scale = std::env::var("HOLO_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0f32);
    let mut state = AppState::new(scale);
    state.desktop = true;
    state.load_from_db(&db);
    state.cmds.push(AppCmd::ReloadExtensions);
    if !state.library.is_empty() {
        for repo in state.repos.clone() {
            state.cmds.push(AppCmd::FetchRepoIndex { repo_url: repo.url });
        }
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
    let translator = translator::Translator::start(&data, &state, window_send.clone());
    let rtx_send = window_send.clone();
    std::thread::spawn(move || {
        let (video, hdr, card) = player::rtx_check();
        rtx_send(Msg::Rtx { video, hdr, card });
    });
    let sharpen_send = window_send.clone();
    let sharpen = sharpen::Worker::start(move |d| sharpen_send(Msg::Sharpened(d)));
    let mut app = App {
        host,
        translator,
        sharpen,
        awake: awake::Awake::new(),
        state,
        db,
        gfx: None,
        batch: Batch::new(),
        dirty: true,
        cursor: (0.0, 0.0),
        pressed: false,
        vel: Velocity::default(),
        wheel: Wheel::new(10.0),
        prompt: None,
        scale,
        quit: false,
        script,
        next_step_ms: 0,
        shot: None,
        send: window_send,
        clipboard: None,
        playing: None,
        mpv_lib: mpv_library(parts.as_deref()),
        rtx_getting: false,
        settings: None,
        editing_setting: None,
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("Holo Manga stopped: {e}");
    }
}

#[cfg(test)]
mod tests {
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
