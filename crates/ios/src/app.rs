//! The app's loop: state, the drawing engine, and one `tick` per frame.

use crate::host::{Host, Msg};
use crate::paths::Paths;
use crate::pacing::Velocity;
use crate::runner::{Act, Runner};
use crate::script::{self, Step};
use crate::uikit::{self, Ev, Geometry, Phase, Ui};
use manga_core::db::MangaDb;
use manga_core::ui::ui_script::Shown;
use manga_core::ui::{AppCmd, AppState};
use manga_core::ui::Screen;
#[cfg(feature = "samples")]
use manga_core::ui::MainTab;
use manga_draw::batch::Batch;
use manga_platform::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};
use manga_ui::draw_ui;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn renderer_config(gl: &Gl) -> RendererConfig {
    let max_tex = manga_platform::gpu::max_texture_size(gl).max(2048);
    RendererConfig {
        // Start at 4096×1024 (16 MiB, ~105 covers) and grow dynamically up to 8192 for large
        // libraries instead of pinning 96 MiB upfront on iOS.
        image_atlas: (4096.min(max_tex), 1024.min(max_tex)),
        image_atlas_max_h: 8192.min(max_tex),
        glyph_atlas: (2048, 1024),
    }
}

pub(crate) use manga_core::time::now_ms_u64 as now_ms;

struct Logger;

static SCRUBBED: holo_logsafe::Scrubbed<Logger> = holo_logsafe::Scrubbed(Logger);

/// Test aid: `--log-file=PATH` also appends the log there, with the time since start.
static LOG_FILE: std::sync::Mutex<Option<(std::fs::File, Instant)>> = std::sync::Mutex::new(None);

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        if m.level() > log::Level::Info && (m.target().starts_with("html5ever") || m.target().starts_with("markup5ever")) {
            return false;
        }
        m.level() <= log::max_level().min(log::LevelFilter::Debug)
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) && !r.target().starts_with("wgpu") && !r.target().starts_with("naga") {
            eprintln!("[{}] {}", r.level(), r.args());
            if let Some((f, t0)) = LOG_FILE.lock().unwrap().as_mut() {
                use std::io::Write;
                let _ = writeln!(f, "{:>9.3} [{}] {}", t0.elapsed().as_secs_f64(), r.level(), r.args());
            }
        }
    }
    fn flush(&self) {}
}

/// Drawing times, printed every few seconds while frames are drawn (`--frame-log`).
struct FrameStats {
    on: bool,
    /// The script's first drag has started: the numbers are from there on.
    measuring: bool,
    window_start: Option<Instant>,
    last_start: Option<Instant>,
    ticks: usize,
    work_ms: Vec<f32>,
    gap_ms: Vec<f32>,
}

impl FrameStats {
    fn record(&mut self, started: Instant, work: Duration) {
        if !self.on {
            return;
        }
        if let Some(l) = self.last_start {
            let gap = started.duration_since(l);
            // A pause between touches is not a frame gap.
            if gap < Duration::from_millis(200) {
                self.gap_ms.push(gap.as_secs_f32() * 1000.0);
            }
        }
        self.last_start = Some(started);
        self.work_ms.push(work.as_secs_f32() * 1000.0);
        let w0 = *self.window_start.get_or_insert(started);
        if started.duration_since(w0) >= Duration::from_secs(3) {
            self.report();
            self.window_start = Some(started);
        }
    }

    fn clear(&mut self) {
        self.window_start = None;
        self.last_start = None;
        self.ticks = 0;
        self.work_ms.clear();
        self.gap_ms.clear();
    }

    fn report(&mut self) {
        fn stats(v: &mut Vec<f32>) -> (f32, f32, f32) {
            if v.is_empty() {
                return (0.0, 0.0, 0.0);
            }
            v.sort_by(|a, b| a.total_cmp(b));
            let avg = v.iter().sum::<f32>() / v.len() as f32;
            (avg, v[(v.len() * 95 / 100).min(v.len() - 1)], v[v.len() - 1])
        }
        let n = self.work_ms.len();
        let over = |v: &[f32], t: f32| v.iter().filter(|x| **x > t).count();
        let over_budget = over(&self.work_ms, 1000.0 / 120.0);
        let (gap_over_20, gap_over_34) = (over(&self.gap_ms, 20.0), over(&self.gap_ms, 34.0));
        let on_time = self.gap_ms.iter().filter(|g| **g <= 20.0).count();
        let (wa, wp, wm) = stats(&mut self.work_ms);
        let (ga, gp, gm) = stats(&mut self.gap_ms);
        let median = self.gap_ms.get(self.gap_ms.len() / 2).copied().unwrap_or(0.0);
        let ticks = std::mem::take(&mut self.ticks);
        log::info!(
            "FRAMES n={n} ticks={ticks} work_ms avg={wa:.2} p95={wp:.2} max={wm:.2} work>8.33ms={over_budget} | start_gap_ms avg={ga:.2} p95={gp:.2} max={gm:.2} median={median:.2} gaps<=20ms={on_time} gaps>20ms={gap_over_20} gaps>34ms={gap_over_34}"
        );
        self.work_ms.clear();
        self.gap_ms.clear();
    }
}

/// A drag the script is in the middle of.
struct Dragging {
    from: (f32, f32),
    to: (f32, f32),
    started: Instant,
    ms: u64,
}

struct Gfx {
    renderer: Renderer,
    pages: PagePass,
    gl: Gl,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    supported_alpha_modes: Vec<wgpu::CompositeAlphaMode>,
    adapter_name: String,
    gpu_tier: manga_platform::GlassTier,
}

impl Gfx {
    fn new(layer: *mut std::ffi::c_void, (w, h): (u32, u32)) -> Result<Gfx, String> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::METAL;
        desc.flags |= wgpu::InstanceFlags::DISCARD_HAL_LABELS;
        let instance = wgpu::Instance::new(desc);
        // Safety: the layer belongs to the app's one view, which lives as long as the process.
        let surface = unsafe { instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer)) }.map_err(|e| format!("can't draw into the view: {e}"))?;
        let (adapter, device, queue) = pollster::block_on(manga_platform::gpu::adapter(&instance, Some(&surface)))?;
        let info = adapter.get_info();
        let adapter_name = info.name.clone();
        let gpu_tier = manga_platform::classify_gpu(
            &adapter_name,
            info.device_type == wgpu::DeviceType::Cpu,
            info.device_type == wgpu::DeviceType::DiscreteGpu,
        );
        log::info!("drawing with {} on {:?} (glass_tier={:?})", adapter_name, info.backend, gpu_tier);
        let supported_alpha_modes = surface.get_capabilities(&adapter).alpha_modes;
        let (config, _) = manga_platform::gpu::unorm_surface_config(&adapter, &surface, w, h)
            .ok_or("this graphics chip can't draw into the view")?;
        surface.configure(&device, &config);
        log::info!("SURFACE present_mode={:?} frame_latency={} alpha={:?} pacing=display_link", config.present_mode, config.desired_maximum_frame_latency, config.alpha_mode);
        let gl = Gl::new(device, queue, config.format);
        let renderer = Renderer::new(&gl, renderer_config(&gl));
        let pages = PagePass::new(&gl);
        Ok(Gfx { renderer, pages, gl, surface, config, supported_alpha_modes, adapter_name, gpu_tier })
    }

    fn set_transparent(&mut self, transparent: bool) {
        let want = if transparent {
            if self.supported_alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
                wgpu::CompositeAlphaMode::PreMultiplied
            } else if self.supported_alpha_modes.contains(&wgpu::CompositeAlphaMode::PostMultiplied) {
                wgpu::CompositeAlphaMode::PostMultiplied
            } else if self.supported_alpha_modes.contains(&wgpu::CompositeAlphaMode::Inherit) {
                wgpu::CompositeAlphaMode::Inherit
            } else {
                wgpu::CompositeAlphaMode::Auto
            }
        } else if self.supported_alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            wgpu::CompositeAlphaMode::Opaque
        } else {
            wgpu::CompositeAlphaMode::Auto
        };
        if self.config.alpha_mode != want {
            self.config.alpha_mode = want;
            self.surface.configure(&self.gl.device, &self.config);
            log::info!("SURFACE alpha_mode={want:?} (transparent={transparent})");
        }
    }

    fn resize(&mut self, (w, h): (u32, u32)) {
        if (self.config.width, self.config.height) != (w, h) {
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.gl.device, &self.config);
        }
    }
}

/// What the player screens were last told about the video (so each is said once).
#[derive(Default)]
struct VideoSaid {
    events: crate::playback::Events,
    tracks_at_ms: u64,
    /// Whether a sound track was last logged for this video.
    sound: Option<bool>,
    /// The last system error-log line logged for this video.
    note: String,
    stats_at_ms: u64,
    /// When the video was opened (this player), and whether its first picture was logged.
    opened_ms: u64,
    first_picture: bool,
    /// The track list last handed to the shared player (JSON).
    tracks: Option<String>,
    /// Last sampled `pos_ms` and wall instant for waking external `.srt`/`.vtt` cues while `CADisplayLink` is paused.
    pos_sample_ms: i64,
    pos_sample_at: Option<Instant>,
    /// The subtitle document the cues below were read from, and the ASS compositor state.
    sub_doc: Option<String>,
    sub_gen: u64,
    ext_sub_path: Option<std::path::PathBuf>,
    ass_doc: Option<holo_media::ass::SubtitleDoc>,
    ass_comp: Option<holo_media::ass_render::AssCompositor>,
    ass_has_font: bool,
    cues: Vec<crate::subs::Cue>,
    caption: String,
}

struct App {
    state: AppState,
    db: MangaDb,
    host: Host,
    gfx: Option<Gfx>,
    tier_guard: Option<manga_platform::AutoTierGuard>,
    gpu_key: String,
    last_present: Option<Instant>,
    last_sync_draw: Option<Instant>,
    pending_pages: VecDeque<(String, i32, u32, u32, Vec<u8>)>,
    last_reader_chapter: Option<(i64, usize)>,
    pending_covers: VecDeque<(String, u32, u32, Vec<u8>)>,
    last_system_poll: Option<Instant>,
    geo: Option<Geometry>,
    batch: Batch,
    dirty: bool,
    /// The finger being followed (a second finger is ignored).
    finger: Option<usize>,
    /// Last touch-move instant while `finger.is_some()` so `CADisplayLink` doesn't pause/unpause 120x/s mid-drag.
    last_drag_at: Option<Instant>,
    /// Cached iOS Low Power Mode & thermal level (`0=nominal, 1=fair, 2=serious, 3=critical`), refreshed in `follow_system`.
    low_power_mode: bool,
    thermal_level: i32,
    last_pos: (f32, f32),
    vel: Velocity,
    stepped: bool,
    clock0: Instant,
    scale_override: Option<f32>,
    dp_width: Option<f32>,
    reduced: Option<bool>,
    /// Where backups are written (in Documents, so they show in the Files app).
    backups: std::path::PathBuf,
    /// Where the person's own manga archives are kept.
    local: std::path::PathBuf,
    /// The restore asked for was the private kind.
    restore_private: bool,
    /// The drawn look is dark (from the app's last `SystemBars`), and what the status bar was last given.
    bars_dark: bool,
    status: Option<(bool, bool)>,
    look_read: bool,
    frames: u64,
    /// Say so when the first picture after coming back is drawn.
    log_next_draw: bool,
    stats: FrameStats,
    /// A flick being watched: where the list was at the release and the release speed.
    flick: Option<(f32, f32)>,
    script: VecDeque<Step>,
    /// `--script-file=`: steps that act by name (runner.rs), what the page drew last, and where the results go.
    runner: Option<Runner>,
    shown: Vec<Shown>,
    /// Words under the open sheet or the tab bar: not reachable by name, but shown in a dump.
    covered: Vec<Shown>,
    drawn: bool,
    /// Which typing line is open now: Some(true) the question box, Some(false) the search line.
    field_prompt: Option<bool>,
    docs: std::path::PathBuf,
    next_step: Instant,
    drag: Option<Dragging>,
    end_at: Option<Instant>,
    /// The screen is kept awake now (for long work, a video or a test run), and a test run always wants it.
    awake_set: bool,
    /// Test aid `--queue-translate`: a chapter to queue once the pack and the key are known.
    queue_after: Option<(manga_core::model::ChapterItem, manga_core::model::MangaItem)>,
    always_awake: bool,
    /// `catch_up()` ran on cold launch before installed extensions finished loading; retry once `Msg::Sources` arrives.
    pending_catch_up: bool,
    /// A stream being made ready for its separate sound (its address), and the result once it is.
    play_pending: Option<String>,
    /// Test aid (`--no-fallback`): Apple's player only, to see what it says about a file.
    no_fallback: bool,
    /// Test aid (`--force-fallback`): the fallback player plays everything.
    force_fallback: bool,
    /// Test aid (`--landscape`): locks orientation to landscape for standalone `--play-url` benchmarks.
    force_landscape: bool,
    /// Test aids (`--test-bri=0..1`, `--test-vol=0..1`): override playback brightness/volume for calibrated benchmarks (restored on exit).
    test_bri: Option<f32>,
    test_vol: Option<f32>,
    /// The separate sound the video being played lists, and the address and headers it was opened with (so the
    /// fallback player can start the same video again), and the last position known.
    play_audio: Vec<String>,
    play_audio_names: Vec<String>,
    play_open: Option<(String, Vec<(String, String)>)>,
    play_pos: i64,
    play_ready: Option<(String, Option<String>, Vec<(String, String)>, i64)>,
    /// Test aid (`--awake-until-video`): the blanket keep-awake ends once a video
    /// opens, so only the player's own request is in force.
    awake_until_video: bool,
    /// Test aid `--shot=3,9`: seconds after the first frame at which the screen is saved to Documents/shots, and where.
    shots: Vec<(u64, bool)>,
    shots_dir: std::path::PathBuf,
    /// The video that is playing, and what was last said about it to the screens.
    video: Option<crate::video::Video>,
    video_direct_overlay: bool,
    video_direct_allowed: bool,
    video_said: VideoSaid,
    housekeeping: crate::playback::Housekeeping,
    /// The system's background task being run now (`bg::UPDATE`, `bg::BACKUP`, `bg::REFRESH`, or `HLS_EVENTS`).
    bg_running: Option<i32>,
    /// True while pumping long work (library update / download) during iOS's ~30s `beginBackgroundTask` grace window.
    bg_grace: bool,
    /// True while an iOS 26+ `BGContinuedProcessingTask` is actively keeping a foreground-started update alive.
    bg_continued: bool,
    /// True while a `BGContinuedProcessingTask` request has been submitted and is awaiting launch/completion.
    bg_continued_requested: bool,
    /// True once iOS expired the background window (so pooled HTTP/2 sockets must be reset on resume).
    bg_suspended: bool,
    /// Background wake arrived for an interrupted manual update before installed extensions finished loading.
    pending_bg_manual_resume: bool,
    /// When the system's notification question may come (see `bg::AskGate`).
    ask_gate: crate::bg::AskGate,
    /// Throttle for in-place progress notifications so iOS Notification Center updates smoothly.
    last_progress_note: Option<Instant>,
    /// Throttle for iOS 26+ `BGContinuedProcessingTask` progress/title IPC updates.
    last_continued_note: Option<Instant>,
    secure_test: bool,
    bio_test: u8,
    /// True when SQLite opened on disk (false if fell back to in-memory DB); never wipe
    /// Keychain biometric items unless the real on-disk DB confirmed no vault exists.
    db_on_file: bool,
    /// True once an active foreground check confirmed orphan-keychain cleanup ran.
    bio_orphan_checked: bool,
    /// The library file (the backup job reads it on its own).
    db_path: std::path::PathBuf,
    /// The keyboard's letters go to the app's own question box or the search line.
    #[cfg(feature = "samples")]
    covers_painted: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app(f: impl FnOnce(&mut App)) {
    APP.with(|a| {
        // Not while the app is already inside a frame.
        if let Ok(mut a) = a.try_borrow_mut()
            && let Some(app) = a.as_mut()
        {
            f(app);
        }
    });
}

/// One frame (from the display link or the timer that looks in while it is stopped).
pub fn tick() {
    with_app(|app| {
        uikit::with_ui(|ui| app.tick(ui, None));
    });
}

/// A display-paced frame; target time is the deadline for this picture, not callback wall time.
pub fn tick_frame(target_ns: i64, period: f32) {
    with_app(|app| { uikit::with_ui(|ui| app.tick(ui, Some((target_ns, period)))); });
}

/// Coalesced background-thread wake on the main queue while `CADisplayLink` is paused.
/// Drains worker messages & commands cleanly and ONLY unpauses `CADisplayLink` when an actual
/// visual change or frame needs presenting (preventing non-visual DB/sync/update messages from
/// spiking ProMotion to 120 Hz while stationary).
pub fn on_background_wake(ui: &Ui) {
    with_app(|app| {
        if !uikit::is_active() {
            return;
        }
        app.deliver();
        app.run_cmds(ui);
        app.follow_status_bar(ui);
        let want_awake = app.housekeeping.want_awake(app.always_awake, app.state.long_work_running());
        if want_awake != app.awake_set {
            app.awake_set = want_awake;
            ui.keep_awake(want_awake);
        }
        let video_needs_tick = app.video.as_ref().is_some_and(|v| v.has_pending_output());
        let now = now_ms();
        let now_inst = Instant::now();
        let runner_wait_ms = app.runner.as_ref().and_then(|r| r.wake_in_ms(now_inst));
        let runner_active = app.runner.is_some() && runner_wait_ms.is_none();
        let need_draw = app.dirty
            || video_needs_tick
            || uikit::has_queued_events()
            || app.state.spinner_drawn
            || !app.pending_pages.is_empty()
            || (!app.pending_covers.is_empty() && !app.state.is_actively_scrolling())
            || app.state.needs_scroll_frame()
            || app.drag.is_some()
            || !app.script.is_empty()
            || runner_active
            || app.end_at.is_some();
        if need_draw {
            ui.kick();
        } else {
            let next_deadline = [
                app.state.tap_wake_ms(),
                app.state.indicator_wake_ms(),
                app.state.player_tick_wake_ms(),
                app.state.auto_sync_wake_ms(),
                runner_wait_ms.map(|d| now.saturating_add(d)),
            ]
            .into_iter()
            .flatten()
            .min();
            ui.schedule_deadline_ms(next_deadline, now);
            let need_fast_idle = app.state.indicator_drawn;
            ui.set_idle_timer(need_fast_idle);
        }
    });
}

/// Releases transient GPU page textures and offscreen frost targets on iOS memory pressure.
pub fn memory_warning() {
    with_app(|app| {
        let before = crate::probe::footprint_mb();
        // While backgrounded (or outside Reader), drop all GPU page textures to prevent Jetsam kills.
        // While actively reading in the foreground, keep the currently visible page(s) so memory
        // trimming doesn't blank the screen mid-read.
        let keep = if !app.housekeeping.in_background() && app.state.reader.is_some() {
            app.state.protected_page_keys()
        } else {
            Vec::new()
        };
        if keep.is_empty() {
            app.pending_pages.clear();
        } else {
            app.pending_pages.retain(|(k, _, _, _, _)| keep.iter().any(|w| w == k));
        }
        app.pending_covers.clear();
        if let Some(g) = app.gfx.as_mut() {
            if keep.is_empty() {
                g.pages.clear_all(&g.gl);
            } else {
                g.pages.retain_pages(&g.gl, &keep);
            }
            g.gl.clear_frost_targets();
        }
        app.dirty = true;
        log::warn!(
            "memory warning: released transient GPU textures & frost targets (kept={}, footprint {:.1} -> {:.1} MB)",
            keep.len(),
            before,
            crate::probe::footprint_mb()
        );
    });
}

extern "C" fn on_audio_interruption(began: std::ffi::c_int, should_resume: std::ffi::c_int) {
    with_app(|app| {
        if began != 0 {
            let st = app.video.as_ref().map(|v| crate::playback::Engine::snapshot(v));
            let saved = uikit::with_ui(|ui| {
                app.housekeeping.on_interruption_began(
                    st.as_ref(),
                    app.video.as_mut().map(|v| v as &mut dyn crate::playback::PlayerOps),
                    ui,
                )
            })
            .flatten();
            if let (Some(st), Some(pos_ms)) = (st, saved) {
                app.state.on_playback_state(false, st.buffering, pos_ms, st.dur_ms, st.w, st.h, &app.db);
                app.state.on_closing(&app.db);
                app.awake_set = false;
            }
            log::info!("video: audio interruption began (saved pos={saved:?})");
        } else {
            let resumed = app.housekeeping.on_interruption_ended(
                should_resume != 0,
                app.video.as_mut().map(|v| v as &mut dyn crate::playback::PlayerOps),
            );
            log::info!("video: audio interruption ended (should_resume={}, resumed={resumed})", should_resume != 0);
        }
        app.dirty = true;
    });
}

/// The scene became active (`true`) or is about to stop being (`false`).
pub fn activity(on: bool) {
    with_app(|app| {
        log::info!("{} frames={}", if on { "ACTIVE" } else { "INACTIVE" }, app.frames);
        // The graphics chip is not the app's once it is not in front: translation and sharpening wait.
        holo_infer::pause(!on);
        if on {
            if app.housekeeping.in_background() || app.housekeeping.in_inactive() {
                let resumed = app.housekeeping.on_active(
                    app.video.as_mut().map(|v| v as &mut dyn crate::playback::PlayerOps),
                );
                if resumed {
                    log::info!("video: active resumed playback");
                }
            }
            app.refresh_biometrics(true);
            app.dirty = true;
            app.catch_up();
            // If an auto-update started silently in background (`BGProcessingTask` / `BGAppRefreshTask`)
            // and is still running when the user opens the app, promote it to iOS 26's Dynamic Island
            // (`BGContinuedProcessingTask`) immediately so progress shows live if they switch away.
            app.promote_sync_to_continued();
        } else {
            // Cancel any half-started touch (e.g. pulling down Notification Center / Control Center
            // from the top status bar) so stale drags never linger or trigger stray taps on return.
            if app.finger.take().is_some() {
                app.last_drag_at = None;
                app.touch_cancel();
            } else {
                app.last_drag_at = None;
            }
            // Pause video & set Background(true) while inactive/covered (Control Center,
            // Notification Center, private cover) so VideoToolbox/Metal never submit GPU work
            // while obscured or advance episodes behind the cover.
            let st = app.video.as_ref().map(|v| crate::playback::Engine::snapshot(v));
            let saved = app.housekeeping.on_inactive(
                st.as_ref(),
                app.video.as_mut().map(|v| v as &mut dyn crate::playback::PlayerOps),
            );
            if let (Some(st), Some(pos_ms)) = (st, saved) {
                app.state.on_playback_state(false, st.buffering, pos_ms, st.dur_ms, st.w, st.h, &app.db);
            }
        }
    });
}

pub fn background() {
    with_app(|app| {
        log::info!("BACKGROUND frames={}", app.frames);
        let st = app.video.as_ref().map(|v| crate::playback::Engine::snapshot(v));
        let saved = uikit::with_ui(|ui| {
            app.housekeeping.on_background(
                st.as_ref(),
                app.video.as_mut().map(|v| v as &mut dyn crate::playback::PlayerOps),
                ui,
            )
        })
        .flatten();
        if let (Some(st), Some(pos_ms)) = (st, saved) {
            app.state.on_playback_state(false, st.buffering, pos_ms, st.dur_ms, st.w, st.h, &app.db);
        }
        app.state.on_closing(&app.db);
        app.state.on_app_background();
        app.state.cmds.retain(|c| !crate::sync::handle(c));
        app.awake_set = false;
        log::info!("video: background progress saved and brightness restored");
        // As on Android, leaving the app locks the private library again and closes any open Wi-Fi import port.
        if app.state.private_unlocked && !app.state.private_bio_busy {
            app.state.lock_private_library(&app.db);
            if app.state.player.is_none() && app.video.is_some() {
                // Immediately release the private video engine so returning to foreground can never
                // briefly resume private audio before `tick()` drains `AppCmd::StopPlayer`.
                uikit::with_ui(|ui| app.stop_video(ui));
                if app.video.is_some() {
                    app.video = None;
                }
            }
        }
        if app.state.close_lan_qr_if_listening(&app.db) {
            app.state.cmds.retain(|c| !crate::sync::handle(c));
        }
        // Trim off-screen lookahead/history Metal page textures & offscreen frost scratch targets
        // while backgrounded so iOS Jetsam keeps the app alive, while keeping the currently visible
        // reader page(s) resident so returning from another app renders immediately without reloading.
        // Note: Private Vault readers were already closed above by `lock_private_library`, so
        // private pages always hit `clear_all`.
        let keep = if app.state.reader.is_some() { app.state.protected_page_keys() } else { Vec::new() };
        if keep.is_empty() {
            app.pending_pages.clear();
        } else {
            app.pending_pages.retain(|(k, _, _, _, _)| keep.iter().any(|w| w == k));
        }
        app.pending_covers.clear();
        if let Some(g) = app.gfx.as_mut() {
            if keep.is_empty() {
                g.pages.clear_all(&g.gl);
            } else {
                g.pages.retain_pages(&g.gl, &keep);
            }
            g.gl.clear_frost_targets();
        }
        app.host.set_lan_background(true);
        // Downloads and a library check go on for the ~30s grace window iOS allows: pump
        // `headless_step()` so completed chapters save immediately and hand unfinished updates
        // off to `BGProcessingTask` when iOS expires the grace window.
        if app.state.long_work_running() || app.state.sync_busy {
            app.bg_grace = true;
            app.sync_bg_pump();
            crate::probe::background_time_with_expire(true, Some(on_bg_grace_expired));
            start_headless_loop();
            log::info!("background: pumping pending work/sync during iOS background grace window");
        }
    });
}

pub fn foreground() {
    with_app(|app| {
        log::info!("FOREGROUND frames={}", app.frames);
        app.bg_grace = false;
        app.sync_bg_pump();
        app.host.set_lan_background(false);
        crate::probe::background_time(false);
        holo_securedns::shared().clear();
        crate::web::ensure_lookup_proxy_alive();
        if std::mem::take(&mut app.bg_suspended) {
            // Invalidate stale pre-suspend HTTP/2 sockets so any in-flight update unblocks instantly.
            crate::native_net::reset_sessions();
            log::info!("foreground: reset pooled NSURLSession connections after background suspension");
        }
        app.state.touch_sync_progress(now_ms());
        if app.state.on_app_foreground(now_ms(), &app.db) {
            app.state.cmds.retain(|c| !crate::sync::handle(c));
        }
        // Re-warm lookahead pages from local disk cache that were trimmed on backgrounding so
        // turning to the next page after returning from another app is instant too.
        if app.state.reader.is_some()
            && let Some(g) = app.gfx.as_ref()
        {
            let pending = &app.pending_pages;
            app.state.warm_reader_next_pages(|k| g.pages.has(k) || pending.iter().any(|(pk, _, _, _, _)| pk == k));
        }
        app.refresh_biometrics(false);
        app.log_next_draw = true;
        app.dirty = true;
    });
}

impl App {
    // The one entrance for finger events. Real touches and the script's made-up ones both come
    // through these four.
    fn touch_down(&mut self, x: f32, y: f32) {
        self.touch_down_at(x, y, now_ms());
    }

    fn touch_down_at(&mut self, x: f32, y: f32, now: u64) {
        self.vel.clear();
        self.vel.add(now, x, y);
        self.last_pos = (x, y);
        self.state.on_touch(0, x, y, now, &self.db);
        self.dirty = true;
    }

    fn touch_move(&mut self, x: f32, y: f32) {
        self.touch_move_at(x, y, now_ms());
    }

    fn touch_move_at(&mut self, x: f32, y: f32, now: u64) {
        self.vel.add(now, x, y);
        self.last_pos = (x, y);
        self.last_drag_at = Some(Instant::now());
        self.state.on_touch(1, x, y, now, &self.db);
        self.dirty = true;
    }

    fn touch_up(&mut self, x: f32, y: f32) {
        self.touch_up_at(x, y, now_ms());
    }

    fn touch_up_at(&mut self, x: f32, y: f32, now: u64) {
        self.last_drag_at = None;
        // Sync live UITextField text right before tapping OK so paste / AutoFill / IME text
        // never submits a stale buffer on iOS.
        if self.state.phone_prompt.is_some() && self.field_prompt == Some(true) {
            if let Some(live) = uikit::with_ui(|ui| ui.prompt_text()) {
                self.state.on_prompt_text(live);
            }
        }
        let (vx, vy) = self.vel.get(now);
        let before = self.state.scroll_y;
        self.state.on_touch_up_with_vel(x, y, vx, vy, now, &self.db);
        // The flick's release speed (pixels a second, the unit Android hands over too) and, when the glide
        // is over, how far it went.
        if vy.abs() > 100.0 || vx.abs() > 100.0 {
            log::info!("flick: release speed vx={vx:.0} vy={vy:.0} px/s (density {:.2})", self.scale());
            if vy.abs() > 100.0 {
                self.flick = Some((before, vy));
            }
        }
        self.state.hover = None;
        self.dirty = true;
    }

    fn touch_cancel(&mut self) {
        self.last_drag_at = None;
        let (x, y) = self.last_pos;
        self.state.on_touch(3, x, y, now_ms(), &self.db);
        self.dirty = true;
    }

    fn scale(&self) -> f32 {
        self.geo.map_or(1.0, |g| g.scale)
    }

    fn event(&mut self, e: Ev) {
        let s = self.scale();
        match e {
            Ev::Touch { phase, id, x, y, ms } => {
                let (x, y) = (x * s, y * s);
                match phase {
                    Phase::Down if self.finger.is_none() => {
                        self.finger = Some(id);
                        self.touch_down_at(x, y, ms);
                    }
                    Phase::Move if self.finger == Some(id) => self.touch_move_at(x, y, ms),
                    Phase::Up if self.finger == Some(id) => {
                        self.finger = None;
                        self.touch_up_at(x, y, ms);
                    }
                    Phase::Cancel if self.finger == Some(id) => {
                        self.finger = None;
                        self.touch_cancel();
                    }
                    _ => {}
                }
            }
            Ev::Keyboard(h) => {
                log::info!("keyboard {h:.0} pt");
                self.state.set_keyboard_height(h * s);
                self.dirty = true;
            }
            Ev::Field { prompt: false, text, submit } => {
                if submit {
                    self.state.on_inline_search_submit(text);
                } else {
                    self.state.on_inline_search_changed(text);
                }
                self.dirty = true;
            }
            Ev::Field { prompt: true, text, submit } => {
                self.state.on_prompt_text(text);
                if submit {
                    self.state.prompt_confirm(&self.db);
                }
                self.dirty = true;
            }
            Ev::Pinch { phase, scale, x, y } => {
                self.state.on_pinch(phase, scale, x * s, y * s);
                self.dirty = true;
            }
            Ev::EdgeBack => {
                self.state.handle_back(&self.db);
                self.dirty = true;
            }
            Ev::Picked { purpose, paths } => {
                let files: Vec<std::path::PathBuf> = paths.into_iter().map(Into::into).collect();
                match purpose {
                    crate::picker::Purpose::Restore => {
                        if let Some(file) = files.first() {
                            self.state.on_backup_picked_for_restore(&mut self.db, file, self.restore_private);
                        }
                    }
                    crate::picker::Purpose::Local => {
                        let n = crate::local_files::import(&files, &self.local);
                        let message = if n == 0 { self.state.tr("No .cbz or .zip files").to_string() } else { self.state.tr("Added {count} files").replace("{count}", &n.to_string()) };
                        self.state.toast(message);
                    }
                }
                self.dirty = true;
            }
            Ev::Url(url) => {
                // Website deep link (`holomanga://add-repo` or `holomanga://add-extension`).
                if self.state.on_deep_link(&url, false, &self.db) {
                    log::info!("a deep link arrived: {}", url.split('?').next().unwrap_or(""));
                    self.dirty = true;
                } else if crate::tracking::is_return(&url) {
                    // A sign-in coming back (taken only while one is going on).
                    log::info!("a sign-in return arrived: {}", url.split('?').next().unwrap_or(""));
                    self.state.on_tracking_return(crate::tracking::normalize_return(&url));
                    self.dirty = true;
                }
            }
            Ev::WebClosed(json) => {
                // The person pressed Done: what the view holds for that site goes to the extension's requests.
                if let Some(c) = crate::web::read_closed(&json) {
                    let closed_url = c.url.clone();
                    match crate::web::handover(c, &self.host.site_cookies(), &mut self.state) {
                        Ok(true) => {
                            self.host.reset_extensions_for_url(&closed_url);
                            self.dirty = true;
                            return;
                        }
                        Ok(false) => log::info!("web view closed: {} site(s) with cookies kept", self.host.site_cookies().sites()),
                        Err(why) => { let message = self.state.tr(why).to_string(); self.state.toast(message); self.dirty = true; return; }
                    }
                }
                self.state.on_webview_closed();
                self.dirty = true;
            }
            Ev::QrScanned(code) => {
                self.state.on_qr_scanned(code, &self.db);
                self.dirty = true;
            }
            Ev::OfflineQrBackup(bytes) => {
                self.state.begin_offline_qr_restore(bytes);
                self.dirty = true;
                let _ = std::thread::Builder::new().name("offline-qr-delay".into()).spawn(|| {
                    holo_ext_js::stream::set_thread_qos(true);
                    std::thread::sleep(std::time::Duration::from_millis(90));
                    crate::uikit::post(crate::uikit::Ev::RunOfflineQrRestore);
                    crate::uikit::wake();
                });
            }
            Ev::RunOfflineQrRestore => {
                self.state.run_offline_qr_restore(&mut self.db);
                self.dirty = true;
            }
            Ev::QrManual => {
                self.state.open_lan_code_prompt();
                self.dirty = true;
            }
            Ev::Wake => {}
        }
    }

    fn px(&self) -> (u32, u32) {
        self.geo.map_or((1, 1), |g| (((g.w * g.scale).round() as u32).max(1), ((g.h * g.scale).round() as u32).max(1)))
    }

    fn set_density(&mut self) {
        let Some(g) = self.geo else { return };
        let d = match self.dp_width {
            Some(dp) => self.px().0 as f32 / dp,
            None => g.scale * self.scale_override.unwrap_or(1.0),
        };
        self.state.set_base_density(d.max(0.5));
        log::info!("density {d:.3} on a view of {:?} px", self.px());
        self.dirty = true;
    }

    /// Follows the view's size, scale and safe area, and the system's look and motion settings.
    /// Runs immediately on UIKit layout/trait/foreground notifications and at most once every 2s
    /// otherwise so 120 Hz scrolling and video playback never spam ObjC/Mach IPC every frame.
    fn follow_system(&mut self, ui: &Ui) -> bool {
        let dirty = uikit::take_system_dirty();
        let periodic = self.last_system_poll.is_none_or(|t| t.elapsed() >= Duration::from_secs(2));
        if !dirty && self.geo.is_some() && !periodic {
            return false;
        }
        self.last_system_poll = Some(Instant::now());
        let g = ui.geometry();
        if self.geo != Some(g) {
            let scale_changed = self.geo.is_none_or(|o| o.scale != g.scale || o.w != g.w);
            self.geo = Some(g);
            log::info!(
                "geometry {:.1}x{:.1} pt @{:.0}x safe=(t={:.1},b={:.1},l={:.1},r={:.1}) vbar={} hinge={:?}",
                g.w, g.h, g.scale, g.top, g.bottom, g.left, g.right, g.vertical_bar_edge, g.hinge
            );
            let unfolded = g.hinge.unfolded() || g.w.min(g.h) >= 580.0;
            ui.set_unfolded_rotation(unfolded, self.state.screen == Screen::Player);
            if ui.is_pad() || g.hinge.present() || g.vertical_bar_edge != 0 || unfolded {
                self.state.platform_lacks.retain(|l| *l != manga_core::ui::Lacks::Unfolding);
            }
            self.state.vertical_bar_edge = g.vertical_bar_edge;
            ui.set_scale(g.scale as f64);
            let px = self.px();
            if let Some(gfx) = self.gfx.as_mut() {
                gfx.resize(px);
            }
            if let Some(v) = self.video.as_ref() {
                v.set_size(px.0, px.1);
            }
            if scale_changed {
                self.set_density();
            }
            self.dirty = true;
        }
        let ts = ui.text_scale();
        if (ts - self.state.system_text_scale).abs() > 0.001 {
            self.state.set_system_text_scale(ts);
            self.dirty = true;
        }
        let dark = ui.dark();
        if !self.look_read || dark != self.state.system_dark {
            self.look_read = true;
            log::info!("system look: dark={dark}");
            self.state.on_system_look(dark, &ui.language());
            self.dirty = true;
        }
        // Times are shown in the phone's own zone (it can change while the app runs).
        let off = ui.utc_offset_ms();
        if self.state.tz_offset_ms != off {
            self.state.tz_offset_ms = off;
            self.dirty = true;
        }
        let rm = ui.reduce_motion();
        if self.reduced != Some(rm) {
            self.reduced = Some(rm);
            log::info!("system reduce motion: {rm}");
            self.state.set_system_reduced(rm);
            self.dirty = true;
        }
        let lpm = crate::probe::low_power_mode();
        let thermal = crate::probe::thermal_level();
        if lpm != self.low_power_mode || thermal != self.thermal_level {
            log::info!("system power/thermal: low_power_mode={lpm} thermal={} ({thermal})", crate::probe::thermal());
            self.low_power_mode = lpm;
            self.thermal_level = thermal;
        }
        true
    }

    /// The status bar's writing and whether it shows, for the screen now.
    fn follow_status_bar(&mut self, ui: &Ui) {
        let reader = (self.state.screen == Screen::Reader && self.state.reader.is_some())
            || (self.state.screen == Screen::NovelReader && self.state.novel_reader.is_some());
        let shown = self.state.reader.as_ref().is_some_and(|r| r.hud_visible)
            || self.state.novel_reader.as_ref().is_some_and(|r| r.hud_visible);
        let want = crate::bars::status(reader, shown, self.bars_dark);
        if self.status != Some(want) {
            self.status = Some(want);
            ui.set_status_bar(want.0, want.1);
        }
        ui.set_vertical_bar_disabled(self.state.screen == Screen::Player);
    }

    /// The requests the app made of the phone.
    fn run_cmds(&mut self, ui: &Ui) {
        let s = self.scale();
        // A password answered in the in-app prompt box goes to the private library vault.
        if let Some((kind, p1, p2)) = self.state.private_submit.take() {
            self.state.on_private_password_submit(kind, p1, p2, &self.db);
            self.run_pending_private_backup();
            self.dirty = true;
        }
        // The phone asks its questions itself: this turns them into the typing line below.
        self.state.sync_prompt();
        // The bars' and typing lines' colours for the drawn look, sent when they change (as
        // Android's loop does; without it the search line kept the system's ink).
        self.state.note_bars();
        self.state.note_search_ink();
        if let Some((url, master, headers, resume_ms)) = self.play_ready.take() {
            self.start_video(ui, &url, master.as_deref(), &headers, resume_ms);
        }
        let cmds = self.state.take_cmds();
        for cmd in cmds {
            self.note_cmd(&cmd);
            if crate::tracking::handle(&cmd) || crate::sync::handle(&cmd) || crate::ble::handle(&cmd) {
                continue;
            }
            if self.host.translate(&cmd, &self.state) {
                continue;
            }
            if let AppCmd::SharpenChapter { chapter_id, downloaded_path, realesrgan } = cmd {
                let model = self.sharpen_model(realesrgan);
                self.host.sharpen(holo_sharpen::Job::Chapter { chapter_id, dir: downloaded_path, model }, false);
                continue;
            }
            match &cmd {
                AppCmd::PlayVideo { url, headers, resume_ms, audio, .. } if !audio.is_empty() && url.starts_with("http") => {
                    self.play_audio = audio.iter().map(|t| t.url.clone()).collect();
                    self.play_audio_names = audio.iter().map(|t| t.lang.clone()).collect();
                    // Direct `AVPlayerLayer` plays separate audio tracks via a synthesized `holo-master://`
                    // playlist (0.12% CPU + Audio DSP offload); otherwise `holo-player` opens them directly.
                    if !self.should_use_direct_avplayer(url)
                        && !self.no_fallback
                        && crate::video::Video::holo_built()
                        && self.gfx.is_some()
                    {
                        self.play_pending = None;
                        let url = url.clone();
                        let headers = headers.clone();
                        let resume_ms = *resume_ms;
                        self.start_video(ui, &url, None, &headers, resume_ms);
                        self.dirty = true;
                        continue;
                    }
                    self.play_pending = Some(url.clone());
                }
                AppCmd::PlayVideo { .. } => {
                    self.play_pending = None;
                    self.play_audio.clear();
                    self.play_audio_names.clear();
                }
                AppCmd::StopPlayer => self.play_pending = None,
                _ => {}
            }
            let Some(cmd) = self.host.handle(cmd) else { continue };
            match cmd {
                AppCmd::ShowInlineSearch { show: false, .. } => {
                    ui.hide_search();
                    if self.field_prompt == Some(false) {
                        self.field_prompt = None;
                    }
                }
                AppCmd::ShowInlineSearch { focus, initial, hint, top_px, height_px, left_px, right_px, .. } => {
                    self.field_prompt = Some(false);
                    ui.show_search(s, (left_px, top_px, right_px, height_px), &initial, &hint, focus);
                }
                AppCmd::ShowPromptInput { show: false, .. } => {
                    ui.hide_prompt();
                    if self.field_prompt == Some(true) {
                        self.field_prompt = None;
                    }
                }
                AppCmd::ShowPromptInput { focus, reset, class, initial, hint, x, y, w, h, text, .. } => {
                    self.field_prompt = Some(true);
                    ui.show_prompt(s, (x, y, w, h), class, reset, &initial, &hint, focus);
                    ui.set_prompt_ink(text);
                }
                AppCmd::SearchBoxInk { text, hint } => ui.set_ink(text, hint),
                AppCmd::SystemBars { dark } => self.bars_dark = dark,
                AppCmd::SetKeepScreenOn(on) => self.housekeeping.on_reader_awake(on),
                AppCmd::CopyToClipboard { text, .. } => {
                    ui.copy(&text);
                    self.state.toast(self.state.tr("Copied").to_string());
                }
                AppCmd::OpenInBrowser { url } => ui.open_url(&url.0),
                // The app's own web view: a sign-in or a browser check is done there, by the person.
                AppCmd::OpenWebView { url, title } => {
                    let res = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
                    match crate::web::page_for(&url, &res) {
                        Some(page) if crate::web::open(&page, &title, self.state.ui_language()) => {}
                        _ => {
                            self.state.browser_check_open_failed();
                            self.state.toast(self.state.tr("Can't open this page").to_string());
                        }
                    }
                }
                // The person's own manga: archives picked in the Files sheet are kept in the app's folder.
                AppCmd::PickLocalFolder => crate::picker::pick(crate::picker::Purpose::Local),
                // Automatic backups go to the app's own backups folder (seen in the Files app); nothing to pick.
                AppCmd::PickAutoBackupFolder => self.state.on_auto_backup_folder(AUTO_BACKUP_FOLDER.to_string(), &self.db),
                AppCmd::LibraryUpdateProgress { .. } | AppCmd::LibraryUpdateDone { .. } | AppCmd::AutoUpdateFinished { .. } | AppCmd::ScheduleAutoUpdate { .. } | AppCmd::ScheduleAutoBackup { .. } | AppCmd::SetSecureDns { .. } | AppCmd::SyncAiringAlerts(_) => self.bg_cmd(cmd),
                AppCmd::DesktopServer(_) => {}
                AppCmd::Haptic => ui.haptic(),
                // The private library's lock: Face ID, and the cover in the task switcher (privacy.rs).
                AppCmd::EnrollPrivateBiometric { master_key } => crate::privacy::enroll(&master_key, self.state.tr("Turn on unlock for your private library")),
                AppCmd::UnlockPrivateBiometric => crate::privacy::unlock(self.state.tr("Unlock your private library")),
                AppCmd::ClearPrivateBiometric => crate::privacy::clear(),
                AppCmd::SetSecureScreen(on) => crate::privacy::secure(on),
                AppCmd::PlayVideo { url, headers, resume_ms, .. } => self.start_video(ui, &url, None, &headers, resume_ms),
                AppCmd::StopPlayer => {
                    crate::probe::brightness(-1.0);
                    self.stop_video(ui)
                }
                AppCmd::PausePlayer => {
                    if let Some(v) = self.video.as_mut() {
                        self.housekeeping.on_user_play(false, v);
                    }
                }
                AppCmd::ResumePlayer => {
                    if let Some(v) = self.video.as_mut() {
                        self.housekeeping.on_user_play(true, v);
                    }
                }
                AppCmd::SetFileTrack { kind, id } => {
                    if let Some(v) = self.video.as_ref() {
                        v.select_track(kind == manga_core::player::TrackKind::Sub, id);
                    }
                }
                AppCmd::SeekPlayer { ms } => self.video.as_ref().iter().for_each(|v| v.seek(ms)),
                AppCmd::SetPlayerSpeed { speed } => self.video.as_ref().iter().for_each(|v| v.speed(speed)),
                AppCmd::SetVolume { frac } => self.video.as_ref().iter().for_each(|v| v.volume(frac)),
                // The player turns sideways on a phone, as on Android; the rotate button holds it either way.
                AppCmd::PlayerScreen { on } => {
                    if !on {
                        crate::probe::brightness(-1.0);
                    } else {
                        // The brightness drag starts from where the screen is, not from a guess.
                        self.state.on_player_levels(1.0, crate::probe::brightness_now());
                    }
                    ui.turn_for_player(on.then_some(true), false)
                }
                AppCmd::PlayerOrientation { upright } => ui.turn_for_player(Some(!upright), true),
                AppCmd::SetBrightness { frac } => {
                    crate::probe::brightness(frac);
                }
                AppCmd::ShowSelectableText { title, body } => crate::probe::show_text(&title, &body),
                // If user toggled GPU upscaler / Smooth Motion mid-playback, switch seamlessly
                // between direct `AVPlayerLayer` / `AVSampleBufferDisplayLayer` and Metal shaders.
                AppCmd::PlayerLookChanged => {
                    let want_direct = self.allow_direct_video_overlay();
                    if self.video.as_ref().is_some_and(|v| v.is_holo() || v.is_direct_avplayer())
                        && want_direct != self.video_direct_allowed
                        && let Some((url, headers)) = self.play_open.clone()
                    {
                        log::info!("video: look changed (allow_direct={want_direct}), reopening at {} ms", self.play_pos);
                        self.start_video(ui, &url, None, &headers, self.play_pos);
                    }
                }
                AppCmd::PickBackupToCreate { is_private } => {
                    let _ = std::fs::create_dir_all(&self.backups);
                    let file = self.backups.join(crate::backups::name(is_private, now_ms() as i64, self.state.tz_offset_ms));
                    self.state.on_backup_picked(&mut self.db, &file, true, is_private);
                }
                // Any backup file, from anywhere the Files sheet reaches.
                AppCmd::PickBackupToRestore { preset_private } => {
                    self.restore_private = preset_private;
                    crate::picker::pick(crate::picker::Purpose::Restore);
                }
                AppCmd::RestoreBackupFile { path, to_private } => {
                    self.state.on_backup_picked(&mut self.db, std::path::Path::new(&path), false, to_private);
                }
                AppCmd::ScanQrCode => {
                    let opened = crate::qr::open(
                        self.state.tr("Scan QR code"),
                        self.state.tr("Cancel"),
                        self.state.tr("Enter code manually"),
                        self.state.tr("No camera found. Use manual code below."),
                        self.state.tr("Camera permission denied. Use manual code below."),
                    );
                    if !opened {
                        self.state.open_lan_code_prompt();
                    }
                }
                other => {
                    debug_assert!(!crate::cmds::handled(&other), "cmds::handled lists a request that run_cmds drops: {other:?}");
                    log::info!("not handled on iOS yet: {}", format!("{other:?}").chars().take(60).collect::<String>())
                }
            }
            self.dirty = true;
        }
    }

    /// A private backup create/restore that waited for the private library to unlock.
    fn run_pending_private_backup(&mut self) {
        if !self.state.private_unlocked {
            return;
        }
        match self.state.pending_private_action.clone() {
            Some(manga_core::ui::PendingPrivateAction::RestoreBackup(path)) => {
                self.state.pending_private_action = None;
                self.state.restore_backup(&mut self.db, std::path::Path::new(&path), true);
            }
            Some(manga_core::ui::PendingPrivateAction::CreateBackup(path)) => {
                self.state.pending_private_action = None;
                self.state.create_backup(&self.db, std::path::Path::new(&path), true);
            }
            _ => {}
        }
    }

    /// Which page upscaler sharpens (`Apple AI`, `Real-ESRGAN`, or `XLSR`).
    fn sharpen_model(&self, realesrgan: bool) -> holo_sharpen::Model {
        if self.state.sharpen_with_apple() {
            holo_sharpen::Model::AppleAi
        } else if realesrgan {
            holo_sharpen::Model::RealEsrgan
        } else {
            holo_sharpen::Model::Xlsr
        }
    }

    fn allow_direct_video_overlay(&self) -> bool {
        matches!(self.state.settings.player_upscaler.as_str(), "" | "off" | "none")
            && self.state.settings.player_smooth == 0
    }

    fn should_use_direct_avplayer(&self, url: &str) -> bool {
        let has_ext_ass = self
            .state
            .player
            .as_ref()
            .and_then(|p| p.sub_text.as_deref())
            .is_some_and(crate::fallback::is_ass_subtitle);
        !self.force_fallback
            && self.allow_direct_video_overlay()
            && !has_ext_ass
            && !crate::fallback::needs_fallback_from_start(url)
    }

    fn set_direct_overlay(&mut self, ui: &Ui, active: bool, is_sample_layer: bool, w: u32, h: u32) {
        self.video_direct_overlay = active;
        self.state.video_as_pictures = !active;
        self.state.hw_video_size = if active { (w, h) } else { (0, 0) };
        if !active {
            self.state.sub_overlay_rect = None;
        }
        if let Some(g) = self.gfx.as_mut() {
            g.set_transparent(active);
            if active {
                g.pages.remove(&g.gl, draw_ui::VIDEO_FRAME);
            } else {
                g.pages.remove(&g.gl, draw_ui::SUBTITLE_FRAME);
            }
        }
        if is_sample_layer || !active {
            ui.set_video_overlay_active(active);
        }
        self.dirty = true;
    }

    /// Opens the video the shared player asked for (the one before it is let go).
    fn start_video(&mut self, ui: &Ui, url: &str, master: Option<&str>, headers: &[(String, String)], resume_ms: i64) {
        self.video = None;
        self.set_direct_overlay(ui, false, false, 0, 0);
        if let Some(old) = self.video_said.ext_sub_path.take() {
            let _ = std::fs::remove_file(old);
        }
        self.video_said = VideoSaid::default();
        let allow_direct = self.allow_direct_video_overlay();
        self.video_direct_allowed = allow_direct;
        let use_direct_avplayer = self.should_use_direct_avplayer(url);
        let wgpu_host = self.gfx.as_ref().map(|g| {
            (
                holo_rtx_player::engine::WgpuHost {
                    device: g.gl.device.clone(),
                    queue: g.gl.queue.clone(),
                    backend: wgpu::Backend::Metal,
                },
                (g.config.width, g.config.height),
            )
        });
        let opened = if use_direct_avplayer {
            let (play_url, play_headers, _) = if headers.is_empty() || master.is_some() {
                (url.to_string(), Vec::new(), Vec::new())
            } else {
                self.host.wrap_video(url, headers, &[])
            };
            log::info!("video: starting direct hardware AVPlayerLayer zero-copy (master={}, relayed={})", master.is_some(), play_url != url);
            match master {
                Some(m) => crate::video::Video::open_master_direct(m, &play_headers, resume_ms),
                None => crate::video::Video::open_direct(&play_url, &play_headers, resume_ms),
            }
        } else if !self.no_fallback
            && crate::video::Video::holo_built()
            && let Some((wgpu, size)) = wgpu_host
        {
            let (play_url, play_headers, play_audio) = self.host.wrap_video(url, headers, &self.play_audio);
            log::info!("video: starting holo-player (wgpu Metal zero-copy, direct_overlay={allow_direct}, relayed={})", play_url != url);
            crate::video::Video::open_holo(wgpu, &play_url, &play_headers, resume_ms, &play_audio, &self.play_audio_names, size, allow_direct, Arc::new(uikit::wake))
        } else {
            let has_ext_ass = self
                .state
                .player
                .as_ref()
                .and_then(|p| p.sub_text.as_deref())
                .is_some_and(crate::fallback::is_ass_subtitle);
            let first_fallback = !self.no_fallback
                && crate::video::Video::fallback_built()
                && (self.force_fallback || has_ext_ass || crate::fallback::needs_fallback_from_start(url));
            if first_fallback {
                let (play_url, play_headers, play_audio) = self.host.wrap_video(url, headers, &self.play_audio);
                log::info!("video: the fallback player starts it ({})", if has_ext_ass { "external ASS subtitle" } else { "a container Apple's player can't open" });
                crate::video::Video::open_fallback(&play_url, &play_headers, resume_ms, &play_audio).map(|mut v| {
                    v.set_audio_names(self.play_audio_names.clone());
                    v
                })
            } else {
                let (play_url, play_headers, _) = if headers.is_empty() {
                    (url.to_string(), Vec::new(), Vec::new())
                } else {
                    self.host.wrap_video(url, headers, &[])
                };
                match master {
                    Some(m) => crate::video::Video::open_master(m, &play_headers, resume_ms),
                    None => crate::video::Video::open(&play_url, &play_headers, resume_ms),
                }
            }
        };
        self.play_open = Some((url.to_string(), headers.to_vec()));
        self.play_pos = resume_ms;
        match opened {
            Some(v) => {
                if v.is_direct_avplayer() {
                    self.set_direct_overlay(ui, true, false, 0, 0);
                }
                log::info!("video: opened {} via {} (headers: {})", url.chars().take(160).collect::<String>(), v.engine_name(), headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(", "));
                if let Some(p) = self.state.player.as_ref()
                    && (p.speed - 1.0).abs() > 0.01
                {
                    v.speed(p.speed);
                }
                if let Some(b) = self.test_bri {
                    crate::probe::brightness(b.clamp(0.0, 1.0));
                }
                if let Some(vol) = self.test_vol {
                    v.volume(vol.clamp(0.0, 1.0));
                }
                self.video = Some(v);
                self.video_said.opened_ms = now_ms();
                self.housekeeping.on_opened(ui);
            }
            None => {
                self.housekeeping.on_exited(ui);
                self.state.on_playback_error("The video address isn't valid");
            }
        }
        self.dirty = true;
    }

    fn stop_video(&mut self, ui: &Ui) {
        self.housekeeping.on_exited(ui);
        if let Some(old) = self.video_said.ext_sub_path.take() {
            let _ = std::fs::remove_file(old);
        }
        if self.video.take().is_some() {
            log::info!("video: closed");
            crate::video::caption("", 0.0, 0.0);
            if let Some(g) = self.gfx.as_mut() {
                g.pages.remove(&g.gl, draw_ui::VIDEO_FRAME);
                g.pages.remove(&g.gl, draw_ui::SUBTITLE_FRAME);
            }
        }
        self.set_direct_overlay(ui, false, false, 0, 0);
        self.dirty = true;
    }

    fn reopen_with_holo_or_fallback(&mut self, ui: &Ui, url: &str, headers: &[(String, String)], resume_ms: i64, now: u64) {
        self.video = None;
        self.set_direct_overlay(ui, false, false, 0, 0);
        let (play_url, play_headers, play_audio) = self.host.wrap_video(url, headers, &self.play_audio);
        let allow_direct = self.allow_direct_video_overlay();
        let wgpu_host = self.gfx.as_ref().map(|g| {
            (
                holo_rtx_player::engine::WgpuHost {
                    device: g.gl.device.clone(),
                    queue: g.gl.queue.clone(),
                    backend: wgpu::Backend::Metal,
                },
                (g.config.width, g.config.height),
            )
        });
        let replacement = if crate::video::Video::holo_built()
            && let Some((wgpu, size)) = wgpu_host
        {
            crate::video::Video::open_holo(wgpu, &play_url, &play_headers, resume_ms, &play_audio, &self.play_audio_names, size, allow_direct, Arc::new(uikit::wake))
        } else {
            crate::video::Video::open_fallback(&play_url, &play_headers, resume_ms, &play_audio).map(|mut nv| {
                nv.set_audio_names(self.play_audio_names.clone());
                nv
            })
        };
        if let Some(nv) = replacement {
            log::info!("video: switched to {} at {} ms", nv.engine_name(), resume_ms);
            self.video = Some(nv);
            self.video_said = VideoSaid { opened_ms: now, ..VideoSaid::default() };
            self.housekeeping.on_opened(ui);
        } else {
            self.housekeeping.on_exited(ui);
            self.state.on_playback_error("The fallback player couldn't start this video");
        }
        self.dirty = true;
    }

    /// Tells the player screens where the video is, and draws its newest picture under them.
    fn poll_video(&mut self, ui: &Ui) {
        let Some(v) = self.video.as_mut() else { return };
        v.set_osd_visible(self.state.player_osd_visible());
        let now = now_ms();
        let direct_overlay_ev = v.take_direct_overlay();
        let sub_overlay_ev = v.take_sub_overlay();
        if let Some((active, w, h, fps)) = direct_overlay_ev {
            log::info!("video: direct display-layer overlay active={active} {}x{} @{fps:.2}fps", w, h);
            self.set_direct_overlay(ui, active, true, w, h);
            if active && !self.video_said.first_picture {
                self.video_said.first_picture = true;
                log::info!(
                    "video: first picture {}x{} after {} ms (AVSampleBufferDisplayLayer zero-copy)",
                    w,
                    h,
                    now.saturating_sub(self.video_said.opened_ms)
                );
            }
        }
        if let Some(opt_sub) = sub_overlay_ev {
            if let Some(g) = self.gfx.as_mut() {
                match opt_sub {
                    Some(sub) if sub.w > 0 && sub.h > 0 && !sub.rgba.is_empty() => {
                        g.pages.video_frame(&g.gl, draw_ui::SUBTITLE_FRAME, sub.w, sub.h, &sub.rgba);
                        self.state.sub_overlay_rect = Some(sub.norm_rect);
                    }
                    _ => {
                        g.pages.remove(&g.gl, draw_ui::SUBTITLE_FRAME);
                        self.state.sub_overlay_rect = None;
                    }
                }
            }
            self.dirty = true;
        }
        let Some(v) = self.video.as_mut() else { return };
        let st = crate::playback::Engine::snapshot(v);
        if st.pos_ms > 0 {
            self.play_pos = st.pos_ms;
        }
        self.video_said.pos_sample_ms = st.pos_ms;
        self.video_said.pos_sample_at = Some(Instant::now());
        if v.is_direct_avplayer() && st.w > 0 && st.h > 0 {
            let sz = (st.w as u32, st.h as u32);
            if self.state.hw_video_size != sz {
                self.state.hw_video_size = sz;
                self.dirty = true;
            }
            if !self.video_said.first_picture {
                self.video_said.first_picture = true;
                log::info!(
                    "video: first picture {}x{} after {} ms (Apple AVPlayerLayer zero-copy)",
                    st.w,
                    st.h,
                    now.saturating_sub(self.video_said.opened_ms)
                );
            }
        }
        // Apple's player said it can't play this (AV1 with no decoder, a container it can't open): `holo-player`
        // (with fallback to libmpv if unbuilt) takes the same video from where it was.
        if let Some(why) = st.failed.as_deref()
            && !v.is_fallback()
            && !self.no_fallback
            && crate::video::Video::fallback_built()
            && crate::fallback::retry_with_fallback(why)
            && let Some((url, headers)) = self.play_open.clone()
        {
            log::info!("video: Apple's player said '{why}'; switching engine at {} ms", self.play_pos);
            self.reopen_with_holo_or_fallback(ui, &url, &headers, self.play_pos, now);
            return;
        }
        self.housekeeping.on_state(&st);
        if self.video_said.events.report_state(&st, now, &mut self.state, &self.db) {
            self.dirty = true;
        }
        if now >= self.video_said.stats_at_ms + 10_000
            && let Some(line) = v.stats()
        {
            self.video_said.stats_at_ms = now;
            log::info!("video: fallback stats: {line}, memory {:.0} MB, heat {}", crate::probe::footprint_mb(), crate::probe::thermal());
        }
        if !st.note.is_empty() && self.video_said.note != st.note {
            log::info!("video: player log: {}", st.note);
            self.video_said.note = st.note.clone();
        }
        if st.sound.is_some() && self.video_said.sound != st.sound {
            self.video_said.sound = st.sound;
            log::info!("video: {}", if st.sound == Some(true) { "sound: present" } else { "sound: absent" });
        }
        // Track list: event-driven for `holo-player` and direct `AVPlayerLayer` (zero 500ms JSON spam);
        // 500ms fallback poll only for legacy CPU-copy AVPlayer/mpv.
        let tracks_opt = if v.is_holo() || v.is_direct_avplayer() {
            v.take_tracks_json()
        } else if now >= self.video_said.tracks_at_ms + 500 {
            self.video_said.tracks_at_ms = now;
            v.tracks_json()
        } else {
            None
        };
        if let Some(j) = tracks_opt
            && self.video_said.tracks.as_deref() != Some(j.as_str())
        {
            log::info!("video: tracks {j}");
            self.state.on_file_tracks_json(&j);
            self.video_said.tracks = Some(j);
            self.dirty = true;
        }
        // External subtitles: gate strictly on `sub_gen` so we never clone/diff a 100KB–2MB external
        // `.ass` string 24–120x/sec on the main thread.
        let cur_sub_gen = self.state.player.as_ref().map_or(0, |p| p.sub_gen);
        let sub_changed = cur_sub_gen != self.video_said.sub_gen;
        let sub_doc_opt = if sub_changed {
            self.state.player.as_ref().and_then(|p| p.sub_text.clone())
        } else {
            None
        };
        if sub_changed
            && !v.is_fallback()
            && !self.no_fallback
            && crate::video::Video::fallback_built()
            && sub_doc_opt.as_deref().is_some_and(crate::fallback::is_ass_subtitle)
            && let Some((url, headers)) = self.play_open.clone()
        {
            log::info!("video: external ASS subtitle; switching to holo-player at {} ms", self.play_pos);
            crate::video::caption("", 0.0, 0.0);
            if let Some(g) = self.gfx.as_mut() {
                g.pages.remove(&g.gl, draw_ui::SUBTITLE_FRAME);
            }
            self.reopen_with_holo_or_fallback(ui, &url, &headers, self.play_pos, now);
            return;
        }
        if v.is_fallback() {
            if sub_changed {
                let had_ext = self.video_said.sub_doc.is_some();
                self.video_said.sub_doc = sub_doc_opt.clone();
                self.video_said.sub_gen = cur_sub_gen;
                if let Some(old) = self.video_said.ext_sub_path.take() {
                    let _ = std::fs::remove_file(old);
                }
                if let Some(text) = sub_doc_opt.as_deref() {
                    let ext = if crate::fallback::is_ass_subtitle(text) {
                        "ass"
                    } else if text.trim_start_matches('\u{feff}').starts_with("WEBVTT") {
                        "vtt"
                    } else {
                        "srt"
                    };
                    let path = std::env::temp_dir().join(format!("holo-ext-sub-{cur_sub_gen}.{ext}"));
                    match std::fs::write(&path, text.as_bytes()) {
                        Ok(()) => {
                            log::info!("video: external subtitle handed to {} ({} bytes, .{ext})", v.engine_name(), text.len());
                            v.set_ext_sub(path.to_str());
                            self.video_said.ext_sub_path = Some(path);
                        }
                        Err(e) => log::warn!("video: failed to write external subtitle: {e}"),
                    }
                } else if had_ext {
                    v.set_ext_sub(None);
                }
                if !self.video_said.caption.is_empty() {
                    crate::video::caption("", 0.0, 0.0);
                    self.video_said.caption.clear();
                }
                if let Some(g) = self.gfx.as_mut() {
                    g.pages.remove(&g.gl, draw_ui::SUBTITLE_FRAME);
                }
            }
        } else {
            if sub_changed {
                self.video_said.ass_doc = sub_doc_opt.as_deref().map(holo_media::ass::SubtitleDoc::parse_auto);
                self.video_said.cues = sub_doc_opt.as_deref().map(crate::subs::parse).unwrap_or_default();
                self.video_said.sub_doc = sub_doc_opt;
                self.video_said.sub_gen = cur_sub_gen;
                self.video_said.caption = String::from("\u{0}");
                if let Some(c) = self.video_said.ass_comp.as_mut() {
                    c.clear_embedded_fonts();
                    self.video_said.ass_has_font = load_ios_ass_fonts(c);
                }
                if let Some(g) = self.gfx.as_mut() {
                    g.pages.remove(&g.gl, draw_ui::SUBTITLE_FRAME);
                }
            }
            let comp = self.video_said.ass_comp.get_or_insert_with(|| {
                let mut c = holo_media::ass_render::AssCompositor::new();
                self.video_said.ass_has_font = load_ios_ass_fonts(&mut c);
                c
            });
            if self.video_said.ass_has_font
                && let (Some(doc), Some(g)) = (self.video_said.ass_doc.as_ref(), self.gfx.as_mut())
            {
                if !self.video_said.caption.is_empty() {
                    crate::video::caption("", 0.0, 0.0);
                    self.video_said.caption.clear();
                }
                let rw = if st.w > 0 { (st.w as u32).min(1920) } else { 1280 };
                let rh = if st.h > 0 { (st.h as u32).min(1080) } else { 720 };
                if let Some((sw, sh, rgba, changed)) = comp.render(doc, st.pos_ms, 0, rw, rh, 100)
                    && changed
                {
                    if sw == 0 {
                        g.pages.remove(&g.gl, draw_ui::SUBTITLE_FRAME);
                    } else {
                        g.pages.video_frame(&g.gl, draw_ui::SUBTITLE_FRAME, sw, sh, rgba);
                    }
                    self.dirty = true;
                }
            } else {
                let line = crate::subs::at(&self.video_said.cues, st.pos_ms);
                if let Some(g) = crate::uikit::with_ui(|ui| ui.geometry()) {
                    let (w, h) = (g.w as f64, g.h as f64);
                    let shown_h = if st.w > 0 && st.h > 0 { (st.h as f64 * (w / st.w as f64).min(h / st.h as f64)).min(h) } else { h };
                    let bottom = (h + shown_h) / 2.0 - 12.0;
                    let bar_top = self.state.player_seekbar_rect().y as f64 / g.scale as f64;
                    let bottom = crate::subs::caption_bottom(bottom, self.state.player_osd_visible(), bar_top);
                    let key = format!("{line}|{bottom:.0}|{w:.0}");
                    if key != self.video_said.caption {
                        crate::video::caption(&line, bottom, w);
                        self.video_said.caption = key;
                    }
                }
            }
        }
        if let Some(line) = v.cue() {
            if !v.is_fallback() {
                log::info!("video: subtitle line {} characters", line.chars().count());
                self.state.on_cue_text((!line.is_empty()).then_some(line));
                self.dirty = true;
            }
        }
        if let Some(g) = self.gfx.as_mut() {
            g.pages.set_video_upscaler(manga_platform::gpu::Upscaler::from_setting(&self.state.settings.player_upscaler));
        }
        if let (Some(out), Some(g)) = (v.take_output(), self.gfx.as_mut()) {
            let (fw, fh) = match out {
                crate::video::VideoOutput::Texture { w, h, tex } => {
                    g.pages.video_texture(&g.gl, draw_ui::VIDEO_FRAME, w, h, tex);
                    (w, h)
                }
                crate::video::VideoOutput::Rgba(f) => {
                    g.pages.video_frame(&g.gl, draw_ui::VIDEO_FRAME, f.w, f.h, &f.rgba);
                    (f.w, f.h)
                }
            };
            self.dirty = true;
            if !self.video_said.first_picture {
                self.video_said.first_picture = true;
                log::info!("video: first picture {}x{} after {} ms ({})", fw, fh, now.saturating_sub(self.video_said.opened_ms), v.engine_name());
            }
        }
    }

    /// Answers from the web and the extensions.
    fn deliver(&mut self) {
        for ev in crate::tracking::reports() {
            let no_redraw = matches!(ev, holo_track::Event::Idle);
            self.state.on_tracking_event(ev, &self.db);
            if !no_redraw {
                self.dirty = true;
            }
        }
        for ev in crate::sync::reports() {
            let is_auto_noop_candidate = matches!(
                ev,
                holo_sync_client::Event::Synced { manual: false, is_restore: false, .. }
            );
            self.state.needs_redraw = false;
            self.state.on_sync_event(ev, &self.db);
            if !is_auto_noop_candidate || self.state.needs_redraw {
                self.dirty = true;
            }
        }
        for ev in crate::ble::reports() {
            use holo_sync_client::ble_apple::BleAppleEvent;
            match ev {
                BleAppleEvent::PeerFound { id, name, rssi } => self.state.on_ble_peer_found(id, name, rssi),
                BleAppleEvent::Connected { mtu } => self.state.on_ble_connected(mtu),
                BleAppleEvent::Rx(data) => self.state.on_ble_rx(&data, now_ms(), &self.db),
                BleAppleEvent::Error(msg) => self.state.on_ble_error(msg),
                BleAppleEvent::Disconnected => self.state.on_ble_disconnected(),
            }
            self.dirty = true;
        }
        if self.state.ble_nearby.is_some() {
            self.state.on_ble_tick(now_ms(), &self.db);
            self.dirty |= self.state.needs_redraw;
        }
        for (kind, key, err) in crate::privacy::take() {
            // Test aid (`--bio-selftest`): keep a test key behind the face, then ask for it back.
            if self.bio_test > 0 {
                log::info!("face id self-test: answer {kind} {}", if key.is_some() { "with a key".to_string() } else { err.clone() });
                match (self.bio_test, kind) {
                    (1, 1) => {
                        self.bio_test = 2;
                        crate::privacy::unlock(self.state.tr("Unlock your private library"));
                    }
                    (2, 2) => {
                        log::info!("face id self-test: the key came back {}", if key.as_deref() == Some(&[7u8; 32][..]) { "unchanged" } else { "DIFFERENT" });
                        crate::privacy::clear();
                        log::info!("face id self-test: key removed, kept now {}", crate::privacy::has());
                        self.bio_test = 0;
                    }
                    _ => self.bio_test = 0,
                }
                continue;
            }
            self.state.on_private_bio_result(kind, key, err, &self.db);
            self.run_pending_private_backup();
            self.dirty = true;
        }
        for m in self.host.poll() {
            match m {
                Msg::Cover { key, w, h, .. } if key == "probe" => log::info!("COVER PROBE {w}x{h}"),
                Msg::Cover { key, w, h, rgba } => {
                    if w == 0 || h == 0 {
                        self.state.on_cover_result(&key, false);
                        continue;
                    }
                    if self.state.is_cover_prefetch_only(&key) {
                        self.state.on_cover_result(&key, true);
                        continue;
                    }
                    self.pending_covers.push_back((key, w, h, rgba));
                }
                Msg::Repo(url, res) => {
                    match &res {
                        Ok(_) if url == manga_core::ui::OFFICIAL_LIST => log::info!("extensions: published list loaded"),
                        Err(e) => log::info!("repo {url}: {e}"),
                        _ => {}
                    }
                    self.state.on_repo_result(&url, res, &self.db);
                }
                Msg::RepoMeta(url, text) => self.state.on_repo_meta(&url, &text, &self.db),
                Msg::Sources(list) => {
                    self.state.on_sources_loaded(list);
                    self.state.save_settings_if_changed(&self.db);
                    if self.state.pending_auto_update {
                        let n = self.state.flush_pending_auto_update(crate::bg::now_s(), &self.db);
                        if n > 0 {
                            self.ask_gate.check_by_itself();
                        }
                        log::info!("deferred background update started once sources loaded: {n} titles queued");
                    }
                    if self.pending_bg_manual_resume {
                        self.pending_bg_manual_resume = false;
                        let n = self.state.resume_interrupted_manual_sync(crate::bg::now_s(), &self.db);
                        log::info!("deferred background manual-update resume started once sources loaded: {n} titles queued");
                        if n == 0 && matches!(self.bg_running, Some(crate::bg::UPDATE | crate::bg::REFRESH)) && self.state.lib_sync.is_none() {
                            self.bg_end(true);
                        }
                    }
                    if self.pending_catch_up {
                        self.pending_catch_up = false;
                        self.catch_up();
                    }
                }
                Msg::Versions(codes, names, checksums) => {
                    self.state.on_installed_versions(codes);
                    self.state.on_installed_version_names(names);
                    self.state.on_installed_checksums(checksums);
                }
                Msg::Installed { pkg, ok, msg } => self.state.on_extension_installed(&pkg, ok, &msg),
                Msg::Removed { pkg, ok, msg } => self.state.on_extension_removed(&pkg, ok, &msg),
                Msg::Feed { source_id, page, items, more, err } => self.state.on_source_feed_loaded(source_id, page, items, more, err, &self.db),
                Msg::GlobalSearch { source_id, query, items, err } => self.state.on_global_search_loaded(source_id, &query, items, err),
                Msg::OpenPage { url, title } => self.state.cmds.push(AppCmd::OpenWebView { url, title }),
                Msg::CacheStatus { used_bytes, files, lan_key_set, lan, cloud } => {
                    self.state.on_cache_status(used_bytes, files, lan_key_set, lan, cloud);
                    if !matches!(
                        self.state.screen,
                        Screen::Settings | Screen::SettingsSub(manga_core::ui::SettingsSection::DataStorage)
                    ) {
                        continue;
                    }
                }
                Msg::Details { item, err } => self.state.on_manga_details_loaded(*item, err, &self.db),
                Msg::Chapters { source_id, url, chapters, err } => {
                    let was_sync = self.state.lib_sync.is_some();
                    self.state.on_chapters_loaded(source_id, &url, chapters, err, now_ms() as i64, &self.db);
                    if matches!(self.state.screen, Screen::Reader | Screen::NovelReader | Screen::Player) {
                        continue;
                    }
                    // Coalesce full-screen Liquid Glass redraws during background library checks to <= 2 Hz.
                    if was_sync && self.state.lib_sync.is_some() && self.state.screen != Screen::MangaDetail {
                        let now_i = Instant::now();
                        if self.last_sync_draw.is_some_and(|t| now_i.duration_since(t) < Duration::from_millis(500)) {
                            continue;
                        }
                        self.last_sync_draw = Some(now_i);
                    }
                }
                Msg::PageList { source_id, url, pages, err } => self.state.on_page_list_loaded(source_id, &url, pages, err, now_ms() as i64, &self.db),
                Msg::NovelChapter { source_id, url, doc, err } => self.state.on_novel_chapter_loaded(source_id, url, doc, err),
                Msg::Page { key, index, w, h, rgba } => {
                    self.state.on_page_arrived(&key, index);
                    self.state.on_page_size(&key, index, w, h, &self.db);
                    // Sharpening while reading: accept ahead preloads (`cur - 1 ..= cur + 5`) and
                    // prune pages scrolled past (`< cur - 1`) so scrolling never sharpens stale pages.
                    if self.state.reader.is_some() && self.state.settings.npu_upscale && w > 0 && h > 0 && w.max(h) < 2600 && !self.state.reader_chapter_presharpened() {
                        if let Some(cur) = self.state.reader.as_ref().map(|r| r.current_page as i32) {
                            self.host.retain_sharpen_window(cur - 1, cur + 5);
                            let dist = index - cur;
                            if (-1..=5).contains(&dist) {
                                let near = (-1..=1).contains(&dist);
                                log::info!("sharpening page {index} ({w}x{h}){}", if near { ", near the one shown" } else { "" });
                                let model = self.sharpen_model(self.state.settings.npu_model_realesrgan);
                                self.host.sharpen(holo_sharpen::Job::Page { key: key.clone(), index, w, h, rgba: rgba.clone(), model }, near);
                            }
                        }
                    }
                    self.pending_pages.push_back((key, index, w, h, rgba));
                    self.dirty = true;
                }
                Msg::Sharpened(holo_sharpen::Done::Page { key, index, w, h, rgba }) => {
                    let wanted = self.state.settings.npu_upscale && self.state.reader.as_ref().is_some_and(|r| r.wants_page_key(&key));
                    log::info!("sharpened page {index}: {w}x{h}{}", if wanted { "" } else { " (not used: the page is no longer wanted)" });
                    if wanted {
                        // Queue through `pending_pages` so sharpened textures respect the 1-page/frame
                        // scroll upload budget instead of stalling a 120 Hz ProMotion glide frame.
                        self.pending_pages.retain(|(k, _, _, _, _)| k != &key);
                        self.pending_pages.push_back((key.clone(), index, w, h, rgba));
                        if let Some(r) = self.state.reader.as_mut() {
                            r.record_page_size(&key, index as usize, w, h);
                        }
                        self.dirty = true;
                    }
                }
                Msg::Sharpened(holo_sharpen::Done::Device(name)) => self.state.sharpen_device = Some(name),
                Msg::Sharpened(holo_sharpen::Done::Chapter { chapter_id, result }) => match result {
                    Ok(pages) => self.state.on_chapter_sharpened(chapter_id, pages, None),
                    Err(e) => self.state.on_chapter_sharpened(chapter_id, 0, Some(e)),
                },
                Msg::PageFailed { key, index, err } => self.state.on_page_failed(&key, index, err),
                Msg::PageSaved { place, err } => self.state.on_page_saved(place.as_deref(), err.as_deref()),
                Msg::ClipSaved { place, err } => self.state.on_video_clip_saved(place.as_deref(), err.as_deref()),
                Msg::Filters { source_id, json } => self.state.on_source_filters_loaded(source_id, &json),
                Msg::Settings { source_id, json, err } => {
                    if err.is_empty() {
                        let name = self.state.sources.iter().find(|s| s.id == source_id).map(|s| s.name.clone()).unwrap_or_else(|| "Settings".into());
                        self.state.on_source_settings(source_id, &name, &json);
                    } else {
                        self.state.toast(err);
                    }
                }
                Msg::Videos { json, err } => self.state.on_videos_loaded(&json, &err),
                Msg::Hoster { token, json, err } => self.state.on_hoster_loaded(&token, &json, &err),
                Msg::Resolved { token, json, err } => self.state.on_video_resolved_for(&token, &json, &err),
                Msg::StreamReady { url, master, headers, resume_ms } => {
                    if self.play_pending.as_deref() == Some(url.as_str()) {
                        self.play_pending = None;
                        self.play_ready = Some((url, master, headers, resume_ms));
                        self.dirty = true;
                    }
                }
                Msg::Subtitle { url, text, err } => self.state.on_subtitle_loaded(&url, &text, &err),
                Msg::Toast(t) => self.state.toast(t),
                Msg::TranslatePackChanged => self.host.pack_changed(),
                Msg::Addon(news) => {
                    use crate::host::AddonNews::*;
                    match news {
                        Progress { addon, done, total } => {
                            self.dirty |= self.state.on_addon_progress(addon, done, total);
                        }
                        Failed(a, why) => self.state.on_addon_failed(a, why),
                        Cancelled(a) => self.state.on_addon_cancelled(a),
                        Done(a) => self.state.on_addon_done(a),
                        Deleted(a) => self.state.on_addon_deleted(a),
                        Disk(a, bytes) => self.state.on_addon_disk(a, bytes),
                    }
                    self.dirty = true;
                }
                Msg::Translate(e) => {
                    match &e {
                        holo_translate::worker::Event::Progress { done, total, .. } => log::info!("translate: page {done} of {total}"),
                        holo_translate::worker::Event::Translated { error, translated, .. } => {
                            log::info!("translate: finished, {translated} lettered, {}", if error.is_some() { "with an error" } else { "no error" });
                        }
                        _ => {}
                    }
                    self.state.on_translate_event(e, &self.db);
                    self.dirty = true;
                }
                Msg::DownloadProgress { chapter_id, done, total } => {
                    if !self.state.on_chapter_download_progress(chapter_id, done, total)
                        || matches!(self.state.screen, Screen::Reader | Screen::NovelReader | Screen::Player)
                    {
                        continue;
                    }
                }
                Msg::DownloadDone { chapter_id, dir, err } => {
                    if err.is_none() {
                        crate::bg::post(
                            &format!("download-{chapter_id}"),
                            self.state.tr("Download finished"),
                            self.state.tr("It is saved for offline reading or watching."),
                        );
                    }
                    let _ = self.state.on_chapter_download_done(chapter_id, dir, err, &self.db);
                }
                Msg::AppUpdateChecked { quiet, result } => {
                    self.state.on_app_update_checked(quiet, manga_core::ui::AppState::repo_now(), result, &self.db);
                }
                Msg::Db(reply) => {
                    let was_sync = self.state.lib_sync.is_some();
                    self.state.on_db_reply(reply, &self.db);
                    if matches!(self.state.screen, Screen::Reader | Screen::NovelReader | Screen::Player) {
                        continue;
                    }
                    if was_sync && self.state.lib_sync.is_some() && self.state.screen != Screen::MangaDetail {
                        let now_i = Instant::now();
                        if self.last_sync_draw.is_some_and(|t| now_i.duration_since(t) < Duration::from_millis(500)) {
                            continue;
                        }
                        self.last_sync_draw = Some(now_i);
                    }
                }
            }
            self.dirty = true;
        }
    }

    fn draw(&mut self) {
        if !uikit::is_active() {
            log::error!("a frame was asked for while the app is not active");
            return;
        }
        let started = Instant::now();
        let (w, h) = self.px();
        let (top, bottom, left, right) = self.geo.map_or((0.0, 0.0, 0.0, 0.0), |g| {
            // When iPhone Duo moves the status bar to the vertical-bar edge, safeAreaInsets.top
            // drops to 0; keep a gentle 12 pt cushion so headers sit cleanly inside the curved bezel.
            let top_pt = if g.vertical_bar_edge != 0 { g.top.max(12.0) } else { g.top };
            (top_pt * g.scale, g.bottom * g.scale, g.left * g.scale, g.right * g.scale)
        });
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
            if !self.pending_pages.is_empty() {
                g.pages.set_pending_upload_keys(self.pending_pages.iter().map(|(k, _, _, _, _)| k.as_str()));
                self.dirty = true;
            } else {
                g.pages.clear_pending_upload_keys();
            }
        } else {
            g.pages.clear_pending_upload_keys();
        }
        let cur_reader_chapter = self.state.reader.as_ref().map(|r| (r.manga.id, r.chapter_idx));
        if cur_reader_chapter != self.last_reader_chapter {
            if self.last_reader_chapter.is_some() {
                self.host.clear_sharpen_pages();
            }
            self.last_reader_chapter = cur_reader_chapter;
        } else if self.state.settings.npu_upscale
            && let Some(cur) = self.state.reader.as_ref().map(|r| r.current_page as i32)
        {
            self.host.retain_sharpen_window(cur - 1, cur + 5);
        }
        if self.state.reader.is_none() && self.state.novel_reader.is_none() && self.state.player.is_none() && !g.pages.is_empty() {
            g.pages.clear_all(&g.gl);
        }
        g.resize((w, h));
        self.state.top_ins = top;
        self.state.bot_ins = bottom;
        self.state.left_ins = left;
        self.state.right_ins = right;
        self.state.vertical_bar_edge = self.geo.map_or(0, |g| g.vertical_bar_edge);
        self.state.set_window_width(w as f32);
        self.state.height = h as f32;
        g.gl.begin_frame();
        #[cfg(feature = "samples")]
        if !self.covers_painted {
            paint_sample_covers(&g.gl, &mut g.renderer, &self.state);
            self.covers_painted = true;
        }
        g.renderer.set_glyph_budget(if self.state.is_actively_scrolling() || self.state.needs_scroll_frame() {
            Duration::from_millis(3)
        } else {
            Duration::from_millis(12)
        });
        draw_ui::draw_app(&g.gl, &mut g.renderer, &mut g.pages, &mut self.batch, &mut self.state);
        let drawn = Instant::now();
        // Acquire CAMetalDrawable as late as possible (after CPU layout, glyph prep & UI encoding)
        // per Apple Metal Best Practices so CoreAnimation drawable locks stay sub-millisecond.
        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                g.surface.configure(&g.gl.device, &g.config);
                self.dirty = true;
                return;
            }
            _ => {
                self.dirty = true;
                return;
            }
        };
        let acquired = Instant::now();
        let view = frame.texture.create_view(&Default::default());
        g.gl.finish(&view, (w, h));
        let _ = g.pages.hdr_shown();
        g.gl.queue.present(frame);
        let now_p = Instant::now();
        let frame_ms = self.last_present.replace(now_p).map(|p| now_p.duration_since(p).as_secs_f32() * 1000.0);
        if self.runner.is_none()
            && self.script.is_empty()
            && !self.low_power_mode
            && self.thermal_level < 2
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
        let work = started.elapsed();
        if self.stats.on && work.as_secs_f64() > 1.0 / 120.0 {
            log::info!("FRAME_OVER_BUDGET screen={:?} work_ms={:.3} draw_ms={:.3} acquire_ms={:.3} submit_ms={:.3} glyph_ms={:.3} font_ms={:.3}", self.state.screen,
                work.as_secs_f64() * 1000.0, (drawn - started).as_secs_f64() * 1000.0,
                (acquired - drawn).as_secs_f64() * 1000.0, acquired.elapsed().as_secs_f64() * 1000.0,
                g.renderer.spent_glyphs.as_secs_f64() * 1000.0, g.renderer.spent_fonts.as_secs_f64() * 1000.0);
        }
        self.frames += 1;
        if std::mem::take(&mut self.log_next_draw) {
            log::info!("DRAWN after return, frames={}", self.frames);
        }
        // The first pictures after start-up are drawn again: layout and fonts settle in them.
        self.dirty = g.renderer.wants_redraw()
            || self.frames < 4
            || !self.pending_pages.is_empty()
            || (!self.pending_covers.is_empty() && !self.state.is_actively_scrolling());
        self.stats.record(started, work);
        if self.runner.is_some() {
            self.collect_shown();
        }
    }

    /// The words the last picture drew (and the fixed names of controls without words), for the script runner.
    fn collect_shown(&mut self) {
        let from = manga_platform::render::text_log_overlay_from();
        let (w, h) = self.px();
        let mut v: Vec<Shown> = Vec::new();
        let mut overlay_from = None;
        for (i, t) in manga_platform::render::text_log_take().into_iter().enumerate() {
            if overlay_from.is_none() && from.is_some_and(|f| i >= f) {
                overlay_from = Some(v.len());
            }
            let sh = Shown { text: t.text, x: t.x, y: t.baseline - t.em_px * 0.8, w: t.width, h: t.em_px };
            let (cx, cy) = sh.centre();
            if !sh.text.trim().is_empty() && cx >= 0.0 && cx <= w as f32 && cy >= 0.0 && cy <= h as f32 {
                v.push(sh);
            }
        }
        // (A mark with no line after it counts as the end.)
        let overlay_from = overlay_from.or(from.map(|_| v.len()));
        v.extend(self.state.script_targets());
        let (reach, covered) = self.state.script_split(v, overlay_from);
        self.shown = reach;
        self.covered = covered;
        self.drawn = true;
    }

    fn write_result(&self, lines: &[String]) {
        if lines.is_empty() {
            return;
        }
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.docs.join("script-result.txt")) {
            for l in lines {
                let _ = writeln!(f, "{l}");
            }
        }
    }

    /// One step of the script file: reads what is on screen and does the next thing by name.
    fn run_runner(&mut self) {
        let (w, h) = self.px();
        let Some(r) = self.runner.as_mut() else { return };
        let act = r.next(Instant::now(), &self.shown, (w as f32, h as f32), self.drawn);
        let lines = std::mem::take(&mut r.out);
        let done = r.finished;
        self.write_result(&lines);
        if let Some(a) = act {
            self.drawn = false;
            self.dirty = true;
            match a {
                Act::Tap(x, y) => {
                    self.touch_down(x, y);
                    self.touch_up(x, y);
                }
                Act::Long(x, y) => {
                    self.touch_down(x, y);
                    self.drag = Some(Dragging { from: (x, y), to: (x, y), started: Instant::now(), ms: 1300 });
                }
                Act::Swipe { from, to } => {
                    self.touch_down(from.0, from.1);
                    self.drag = Some(Dragging { from, to, started: Instant::now(), ms: 350 });
                }
                Act::Type { text, submit } => match self.field_prompt {
                    Some(prompt) => {
                        self.event(Ev::Field { prompt, text: text.clone(), submit: false });
                        if submit {
                            self.event(Ev::Field { prompt, text, submit: true });
                        }
                    }
                    None => self.write_result(&["FAIL type: no typing line is open".to_string()]),
                },
                Act::Back => {
                    self.state.handle_back(&self.db);
                }
                Act::Shot(name) => {
                    let ok = crate::probe::screenshot(&self.docs.join("shots").join(format!("{name}.png")));
                    if !ok {
                        self.write_result(&[format!("FAIL shot {name}: the screen could not be saved")]);
                    }
                }
                Act::Dump(name, listing) => {
                    let _ = std::fs::create_dir_all(self.docs.join("script"));
                    let _ = std::fs::write(self.docs.join("script").join(format!("{name}.txt")), format!("screen {:?}\n{listing}", self.state.screen));
                }
                Act::Restore(name) => {
                    let found = [self.docs.join(&name), self.backups.join(&name)].into_iter().find(|p| p.exists());
                    match found {
                        Some(p) => self.event(Ev::Picked { purpose: crate::picker::Purpose::Restore, paths: vec![p.to_string_lossy().into_owned()] }),
                        None => self.write_result(&[format!("FAIL restore-file {name}: no such file in Documents")]),
                    }
                }
            }
        }
        if done {
            eprintln!("END script finished");
            self.runner = None;
        }
    }

    /// The screen-fraction point as pixels of the whole view.
    fn at(&self, fx: f32, fy: f32) -> (f32, f32) {
        let (w, h) = self.px();
        (fx * w as f32, fy * h as f32)
    }

    fn run_script(&mut self) {
        if let Some(d) = self.drag.as_ref() {
            let t = (d.started.elapsed().as_millis() as f32 / d.ms.max(1) as f32).min(1.0);
            let (x, y) = (d.from.0 + (d.to.0 - d.from.0) * t, d.from.1 + (d.to.1 - d.from.1) * t);
            if t >= 1.0 {
                self.drag = None;
                self.touch_up(x, y);
            } else {
                self.touch_move(x, y);
            }
            return;
        }
        if self.runner.is_some() && self.gfx.is_some() {
            self.run_runner();
            return;
        }
        if Instant::now() < self.next_step || self.gfx.is_none() {
            return;
        }
        let Some(step) = self.script.pop_front() else { return };
        match step {
            Step::Wait(ms) => self.next_step = Instant::now() + Duration::from_millis(ms),
            Step::Tap(fx, fy) => {
                let (x, y) = self.at(fx, fy);
                self.touch_down(x, y);
                self.touch_up(x, y);
                self.next_step = Instant::now() + Duration::from_millis(80);
            }
            Step::Tab(i) => {
                self.state.fit_frame();
                let r = self.state.nav_bar_rect();
                let (x, y) = (r.x + r.w * (i as f32 + 0.5) / 5.0, r.y + r.h * 0.5);
                log::info!("script: tap tab {i} at {x:.0},{y:.0}");
                self.touch_down(x, y);
                self.touch_up(x, y);
                self.next_step = Instant::now() + Duration::from_millis(80);
            }
            Step::Drag { from, to, ms } => {
                if self.stats.on && !self.stats.measuring {
                    self.stats.measuring = true;
                    self.stats.clear();
                }
                let (x, y) = self.at(from.0, from.1);
                let to = self.at(to.0, to.1);
                self.touch_down(x, y);
                self.drag = Some(Dragging { from: (x, y), to, started: Instant::now(), ms });
            }
            // The file runner's steps are carried out by `run_runner`, not here.
            _ => {}
        }
        if self.script.is_empty() && self.drag.is_none() {
            // Let the last step's drawing finish before saying so.
            self.end_at = Some(Instant::now() + Duration::from_millis(1200));
        }
    }

    fn tick(&mut self, ui: &Ui, frame_time: Option<(i64, f32)>) {
        if !uikit::is_active() {
            return;
        }
        let tick_started = Instant::now();
        if self.stats.on && frame_time.is_some() {
            self.stats.ticks += 1;
        }
        let frames_before = self.frames;
        for e in uikit::drain() {
            self.event(e);
        }
        let system_polled = self.follow_system(ui);
        if self.queue_after.is_some() && !self.state.translate_pack.is_empty() && self.state.translate_key_set && self.state.settings.translate_checked {
            if let Some((ch, m)) = self.queue_after.take() {
                log::info!("queue test: queued");
                self.state.queue_translation(&ch, &m, &self.db, now_ms());
            }
        }
        // Long work (downloads, sharpening, translation, a library check) keeps the screen awake: a locked screen
        // sends the app to the background, where it may not use the graphics chip. A test run, or a video, too.
        if self.awake_until_video && self.video.is_some() {
            self.always_awake = false;
        }
        let want_awake = self.housekeeping.want_awake(self.always_awake, self.state.long_work_running());
        // The request is made again whenever the system's own flag does not match it (checked on
        // state transitions or periodic/foreground system polls, never 120x/sec during scrolling).
        if want_awake != self.awake_set || (system_polled && ui.keeps_awake() != want_awake) {
            self.awake_set = want_awake;
            ui.keep_awake(want_awake);
            log::info!("screen kept awake: {want_awake} (system flag now {})", ui.keeps_awake());
        }
        if self.force_landscape {
            self.force_landscape = false;
            ui.turn_for_player(Some(true), false);
        }
        if self.gfx.is_none() {
            match Gfx::new(ui.layer(), self.px()) {
                Ok(g) => {
                    self.state.graphics_name = "Metal".to_string();
                    let hz = ui.max_refresh_hz();
                    self.gpu_key = format!("{}@{}Hz", g.adapter_name, hz as u32);
                    let static_q = draw_ui::tier_to_quality(g.gpu_tier);
                    let chosen_q = self.state.apply_gpu_auto_tier(&self.gpu_key, static_q);
                    self.tier_guard = Some(manga_platform::AutoTierGuard::new(draw_ui::quality_to_tier(chosen_q), hz));
                    log::info!("Glass Auto GPU tier: gpu='{}' static={:?} effective={:?}", g.adapter_name, static_q, chosen_q);
                    self.gfx = Some(g);
                    self.clock0 = Instant::now();
                    log::info!("first frame: process age {:.2} s, memory {:.0} MB, heat {}", crate::probe::age_s(), crate::probe::footprint_mb(), crate::probe::thermal());
                    self.dirty = true;
                }
                Err(e) => {
                    log::error!("Holo Manga couldn't start drawing: {e}");
                    ui.stop();
                    return;
                }
            }
        }
        let now = now_ms();
        self.state.clock_ms = now;
        self.run_script();
        // Test aid (`--secure-test`): puts the task switcher's cover on, takes a picture of it, takes it off.
        if self.secure_test && self.gfx.is_some() && self.clock0.elapsed().as_secs() >= 4 {
            self.secure_test = false;
            crate::privacy::secure(true);
            let on = crate::privacy::test_cover(true);
            let ok = crate::probe::screenshot(&self.shots_dir.join("secure-cover.png"));
            crate::privacy::test_cover(false);
            crate::privacy::secure(false);
            log::info!("secure cover: put on {on}, picture {}", if ok { "saved" } else { "failed" });
        }
        if !self.shots.is_empty() && self.gfx.is_some() {
            let secs = self.clock0.elapsed().as_secs();
            for (at, done) in self.shots.iter_mut() {
                if !*done && secs >= *at {
                    *done = true;
                    let ok = crate::probe::screenshot(&self.shots_dir.join(format!("shot-{at:03}s.png")));
                    log::info!("screenshot at {at} s: {}", if ok { "saved" } else { "failed" });
                }
            }
        }
        if self.end_at.is_some_and(|t| Instant::now() >= t) {
            if self.stats.on {
                self.stats.report();
            }
            eprintln!("END script finished");
            self.end_at = None;
        }
        // A finger resting on a row becomes a hold here, without redrawing static frames while waiting.
        if self.state.tick_taps(now) {
            self.dirty = true;
        }
        if let Some((target_ns, period)) = frame_time {
            self.state.frame_clock.set_period(period);
            if self.state.needs_scroll_frame() && !self.stepped {
                self.state.step_frame(target_ns);
                self.state.flush_reader_progress(now as i64, &self.db);
                self.stepped = true;
                self.dirty = true;
            } else if !self.state.needs_scroll_frame() {
                self.state.frame_clock.note_idle();
                self.state.flush_reader_progress(now as i64, &self.db);
            }
        } else if !self.state.needs_scroll_frame() {
            self.state.frame_clock.note_idle();
            self.state.flush_reader_progress(now as i64, &self.db);
        }
        if self.state.tick_indicator(now) {
            self.dirty = true;
        }
        if self.state.check_sync_stall(now, &self.db) {
            self.dirty = true;
        }
        if uikit::is_active() {
            self.state.tick_auto_sync(now, &self.db);
        }
        // The player's own clock: its bars and labels go away when their time is up, a held
        // finger turns into the fast-forward hold.
        if self.state.player_wants_tick() {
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
        self.run_cmds(ui);
        self.follow_status_bar(ui);
        self.deliver();
        self.poll_video(ui);
        if !self.pending_covers.is_empty() && !self.state.is_actively_scrolling() {
            let mut uploaded = false;
            manga_core::budget::drain_within(&mut self.pending_covers, Duration::from_micros(4000), |(key, w, h, rgba)| {
                match self.gfx.as_mut() {
                    Some(g) => {
                        manga_ui::covers::deliver_cover(&g.gl, &mut g.renderer, &mut self.state, &key, w, h, &rgba, true);
                        uploaded = true;
                    }
                    None => self.state.on_cover_result(&key, true),
                }
            });
            if uploaded || !self.pending_covers.is_empty() {
                self.dirty = true;
            }
        }
        let animating = self.state.spinner_drawn || !self.pending_pages.is_empty() || (!self.pending_covers.is_empty() && !self.state.is_actively_scrolling());
        if self.dirty || animating {
            self.draw();
            self.stepped = false;
            self.run_cmds(ui);
        }
        if let Some((from, vy)) = self.flick
            && !self.state.needs_scroll_frame()
            && self.finger.is_none()
        {
            self.flick = None;
            log::info!("flick: speed {vy:.0}, travelled {:.0} px", (self.state.scroll_y - from).abs());
        }
        if !self.state.needs_scroll_frame() {
            self.state.frame_clock.note_idle();
        }
        // Keep `CADisplayLink` alive for a brief 150ms grace window while a finger is actively
        // dragging so it doesn't pause/unpause 120x/sec between consecutive `touchesMoved` events.
        let drag_grace = self.finger.is_some()
            && self.last_drag_at.is_some_and(|t| t.elapsed() < Duration::from_millis(150));
        // Keep `CADisplayLink` running steadily at exact native video cadence (24/30/48/60 Hz)
        // ONLY when Metal is presenting video frames (`!video_direct_overlay`). When Apple's
        // hardware `AVSampleBufferDisplayLayer` owns video presentation, `CADisplayLink` pauses
        // completely (`0 Hz`, `0` Metal passes/sec) whenever OSD/subtitles are stationary!
        let video_playing_steady = self.video.is_some()
            && !self.video_direct_overlay
            && self.state.player.as_ref().is_some_and(|p| p.playing && !p.buffering);
        let legacy_video_active = self.video.as_ref().is_some_and(|v| {
            !v.is_holo() && !v.is_direct_avplayer() && self.state.player.as_ref().is_some_and(|p| p.playing || p.buffering)
        });
        let player_hold_active = self.finger.is_some() && self.state.player_wants_tick();
        let now_inst = Instant::now();
        let runner_wait_ms = self.runner.as_ref().and_then(|r| r.wake_in_ms(now_inst));
        let runner_active = self.runner.is_some() && runner_wait_ms.is_none();
        let cue_wake_ms = if self.video.as_ref().is_some_and(|v| v.is_direct_avplayer())
            && !self.video_said.cues.is_empty()
            && self.state.player.as_ref().is_some_and(|p| p.playing && !p.buffering)
        {
            let speed = self.state.player.as_ref().map_or(1.0, |p| p.speed.max(0.25)) as f64;
            let elapsed_ms = self
                .video_said
                .pos_sample_at
                .map_or(0.0, |t| now_inst.duration_since(t).as_secs_f64() * 1000.0 * speed);
            let est_pos = self.video_said.pos_sample_ms + elapsed_ms as i64;
            crate::subs::next_change_ms(&self.video_said.cues, est_pos).map(|target_pos| {
                let delta_wall_ms = ((target_pos - est_pos).max(1) as f64 / speed).ceil() as u64;
                now.saturating_add(delta_wall_ms)
            })
        } else {
            None
        };
        let moving = self.dirty
            || animating
            || self.state.needs_scroll_frame()
            || drag_grace
            || self.drag.is_some()
            || !self.script.is_empty()
            || runner_active
            || self.end_at.is_some()
            || video_playing_steady
            || legacy_video_active
            || player_hold_active;
        let video_passive = self.state.screen == Screen::Player
            && self.video.is_some()
            && self
                .state
                .player
                .as_ref()
                .is_some_and(|p| p.playing && !p.buffering && !p.osd_visible && !p.drawer_open)
            && !self.state.jump_open
            && self.finger.is_none()
            && self.drag.is_none()
            && !self.state.needs_scroll_frame()
            && !self.state.motion.moving()
            && !animating;
        let video_fps = if video_passive {
            let speed = self.state.player.as_ref().map_or(1.0, |p| p.speed.max(0.25));
            let base = self.video.as_ref().map_or(0.0, |v| v.fps());
            Some(if base > 0.0 { base * speed } else { 0.0 })
        } else {
            None
        };
        let cap_max_hz = if self.low_power_mode || self.thermal_level >= 2 {
            60.0
        } else {
            ui.max_refresh_hz()
        };
        ui.set_pacing(video_fps, cap_max_hz);
        let next_deadline = [
            self.state.tap_wake_ms(),
            self.state.indicator_wake_ms(),
            self.state.player_tick_wake_ms(),
            self.state.auto_sync_wake_ms(),
            cue_wake_ms,
            runner_wait_ms.map(|d| now.saturating_add(d)),
        ]
        .into_iter()
        .flatten()
        .min();
        ui.schedule_deadline_ms(if moving { None } else { next_deadline }, now);
        let need_fast_idle = !moving && self.state.indicator_drawn;
        ui.set_idle_timer(need_fast_idle);
        ui.set_running(moving);
        if self.stats.on && self.frames != frames_before && tick_started.elapsed().as_secs_f64() > 1.0 / 120.0 {
            log::info!("FRAME_TICK_OVER_BUDGET screen={:?} total_ms={:.3} budget_ms=8.333", self.state.screen, tick_started.elapsed().as_secs_f64() * 1000.0);
        }
    }
}

/// Where automatic backups go: the app's backups folder, seen in the Files app (the app's own, nothing to pick).
const AUTO_BACKUP_FOLDER: &str = "Documents/backups";

/// The headless run's clock: while a background task or the ~30s background grace window runs with
/// no screen, `tick()` is paused, so this thread asks the main thread to drain workers every 400ms.
static HEADLESS_LOOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Process-wide atomic mirror of `app.bg_running.is_some() || app.bg_grace` (readable from `"bg-loop"`
/// unlike `thread_local! APP`, which is only populated on the main thread).
static BG_PUMP_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn headless_step() {
    with_app(|app| app.headless_step());
}

extern "C" fn on_bg_grace_expired() {
    with_app(|app| app.bg_grace_expired());
}

fn start_headless_loop() {
    use std::sync::atomic::Ordering;
    if HEADLESS_LOOP.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("bg-loop".into()).spawn(|| {
        holo_ext_js::stream::set_thread_qos(true);
        loop {
            while bg_active() {
                crate::bg::main_async(headless_step);
                std::thread::sleep(Duration::from_millis(400));
            }
            HEADLESS_LOOP.store(false, Ordering::SeqCst);
            if !bg_active() || HEADLESS_LOOP.swap(true, Ordering::SeqCst) {
                break;
            }
        }
    });
}

/// The system started a background task (`kind` 0=UPDATE, 1=BACKUP, 2=REFRESH, 3=CONTINUED),
/// or is about to end it (10..=13). On the main thread.
pub fn background_task(kind: i32) {
    if kind == crate::bg::CONTINUED {
        with_app(|a| {
            a.bg_continued = true;
            a.bg_continued_requested = false;
            a.sync_bg_pump();
            crate::bg::remove("library-update-progress-manga");
            crate::bg::remove("library-update-progress-anime");
            start_headless_loop();
            log::info!("iOS 26 BGContinuedProcessingTask active for library update");
        });
        return;
    }
    if kind == 14 {
        with_app(|a| {
            a.bg_continued_requested = false;
            a.bg_continued = false;
            a.sync_bg_pump();
            log::warn!("iOS 27 BGContinuedProcessingTask async submission declined");
        });
        return;
    }
    if kind == crate::bg::CONTINUED + 10 {
        with_app(|a| a.bg_continued_expired());
        return;
    }
    if kind >= 10 {
        with_app(|a| a.bg_expired(kind - 10));
        return;
    }
    ensure_app(kind);
    with_app(|a| a.bg_begin(kind));
}

/// The app made with no screen, when the system started it for background work.
fn ensure_app(why: i32) {
    let has = APP.with(|a| a.try_borrow().map(|a| a.is_some()).unwrap_or(true));
    if !has {
        let paths = Paths::from_env(&|k| std::env::var_os(k));
        paths.create();
        let _ = log::set_logger(&SCRUBBED).map(|_| log::set_max_level(log::LevelFilter::Info));
        let (db, open_failed) = crate::start::open_library(&paths.db());
        let mut st = crate::start::new_state(&db, &paths.data, &paths.downloads(), &paths.local());
        st.cmds.clear();
        crate::tracking::init(&paths.data, Arc::new(uikit::wake));
        crate::sync::init(&paths.data, Arc::new(uikit::wake));
    crate::ble::init(Arc::new(uikit::wake));
        let mut app = App::new(st, db, &paths, &[]);
        app.db_on_file = open_failed.is_none();
        if open_failed.is_none() {
            app.state.check_writes_elsewhere = app.host.start_db(&paths.db());
        }
        app.state.cmds.push(AppCmd::ReloadExtensions);
        crate::video::register_interruptions(on_audio_interruption);
    APP.with(|a| *a.borrow_mut() = Some(app));
        log::info!("background task {why}: the app started with no screen");
    }
}

/// The system relaunched the app for a download that went on while it was closed. `done` is its completion block.
pub fn hls_relaunch(done: *mut std::ffi::c_void) {
    log::info!("background session: the system woke the app for a download");
    ensure_app(2);
    crate::hls::handle_events(done);
    with_app(|a| {
        a.host.watch_hls();
        a.bg_running = Some(HLS_EVENTS);
        a.sync_bg_pump();
    });
    start_headless_loop();
}

/// The "task" number of serving the system's relaunch for the stream downloads (not a scheduled task).
const HLS_EVENTS: i32 = 4;

/// A background task or foreground-to-background grace window is active (safe to call from any thread).
fn bg_active() -> bool {
    BG_PUMP_ACTIVE.load(std::sync::atomic::Ordering::Acquire)
}

impl App {
    /// Tells the system the automatic schedules the person set (at start, like the other platforms).
    fn announce_schedules(&mut self) {
        let s = &self.state.settings;
        let (uh, uw, uc) = (s.auto_update_hours, s.auto_update_wifi_only, s.auto_update_charging);
        self.ask_gate.announcing();
        self.state.cmds.push(AppCmd::ScheduleAutoUpdate { hours: uh, wifi_only: uw, charging: uc });
        self.state.announce_auto_backup();
    }

    /// Asks to show notifications the first time something worth one starts.
    fn note_cmd(&mut self, cmd: &AppCmd) {
        if self.ask_gate.wants(cmd) && crate::bg::ask_once() {
            log::info!("asked to show notifications, because of {}", format!("{cmd:?}").split([' ', '{', '(']).next().unwrap_or(""));
        }
        match cmd {
            // A translation's result is a notification of its own; the running one is the progress on screen.
            AppCmd::TranslateNotice { chapter_id, title, text, active: false, .. } => crate::bg::post(&format!("translate-{chapter_id}"), title, text),
            AppCmd::TranslateNoticeGone { chapter_id } => crate::bg::remove(&format!("translate-{chapter_id}")),
            _ => {}
        }
    }

    /// Requests iOS 26's `BGContinuedProcessingTask` (Dynamic Island / Live Activity progress)
    /// for an in-progress library update whenever the app is active in the foreground — including
    /// auto-updates that began silently in background and are still running when the user opens the app.
    fn promote_sync_to_continued(&mut self) {
        if self.bg_continued || self.bg_continued_requested || !uikit::is_active() {
            return;
        }
        let Some(sync) = self.state.lib_sync.as_ref() else {
            return;
        };
        if sync.total == 0 {
            return;
        }
        let (done, total, title, anime) = (sync.done, sync.total, sync.last_title.clone(), sync.anime);
        let (head, body) = crate::bg::update_progress_text(&self.state, done, total, &title, anime);
        let rc = crate::bg::continue_begin(&head, &body, total);
        self.bg_continued_requested = rc == 0;
        if rc == 0 && done > 0 {
            crate::bg::continue_progress(done, total, &head, &body);
        }
        log::info!(
            "BGContinuedProcessingTask request ({done}/{total} titles, bg_running={:?}): {}",
            self.bg_running,
            match rc {
                0 => "submitted".to_string(),
                -1 => "unavailable (iOS < 26)".to_string(),
                other => format!("declined ({other})"),
            }
        );
    }

    /// What the library check and the schedules ask of the host.
    fn bg_cmd(&mut self, cmd: AppCmd) {
        match cmd {
            AppCmd::LibraryUpdateProgress { done, total, title, anime } => {
                let (head, body) = crate::bg::update_progress_text(&self.state, done, total, &title, anime);
                if !self.bg_continued
                    && !self.bg_continued_requested
                    && total > 0
                    && uikit::is_active()
                {
                    let rc = crate::bg::continue_begin(&head, &body, total);
                    self.bg_continued_requested = rc == 0;
                    log::info!(
                        "BGContinuedProcessingTask request ({total} titles, bg_running={:?}): {}",
                        self.bg_running,
                        match rc {
                            0 => "submitted".to_string(),
                            -1 => "unavailable (iOS < 26)".to_string(),
                            other => format!("declined ({other})"),
                        }
                    );
                }
                let cont_due = done == 0
                    || (total > 0 && done >= total)
                    || self.last_continued_note.is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
                if cont_due {
                    self.last_continued_note = Some(Instant::now());
                    crate::bg::continue_progress(done, total, &head, &body);
                }
                if !self.bg_continued {
                    let due = done == 0
                        || (total > 0 && done >= total)
                        || self.last_progress_note.is_none_or(|t| t.elapsed() >= Duration::from_secs(2));
                    if due {
                        self.last_progress_note = Some(Instant::now());
                        let id = if anime { "library-update-progress-anime" } else { "library-update-progress-manga" };
                        crate::bg::post_quiet(id, &head, &body);
                    }
                }
            }
            AppCmd::LibraryUpdateDone { new_chapters, updated_manga, failed, titles, anime, no_connection, unreached, total, stopped, checked } => {
                self.last_progress_note = None;
                self.last_continued_note = None;
                let clean = !stopped && !no_connection && unreached == 0;
                // Keep the Dynamic Island / BGContinuedProcessingTask alive seamlessly when an
                // auto-update immediately transitions from Phase 1 (Manga/Novels) to Phase 2 (Anime).
                let continuing_next_phase = self.state.lib_sync.is_some() || self.state.auto_update.is_some();
                if !continuing_next_phase {
                    crate::bg::continue_end(clean);
                    self.bg_continued = false;
                    self.bg_continued_requested = false;
                    self.sync_bg_pump();
                }
                crate::bg::remove(if anime { "library-update-progress-anime" } else { "library-update-progress-manga" });
                if let Some((head, body)) = crate::bg::update_text(&self.state, new_chapters, updated_manga, failed, &titles, anime, no_connection, unreached, total, stopped, checked) {
                    crate::bg::post(if anime { "library-update-anime" } else { "library-update-manga" }, &head, &body);
                }
                // Refresh background schedules now that this side finished (clears short resume timers).
                self.reschedule(crate::bg::UPDATE);
                // If BGProcessingTask/BGAppRefreshTask resumed an interrupted manual update (where
                // `auto_update` is None), finish the background task cleanly as soon as it completes.
                if matches!(self.bg_running, Some(crate::bg::UPDATE | crate::bg::REFRESH))
                    && self.state.auto_update.is_none()
                    && self.state.lib_sync.is_none()
                {
                    self.bg_end(clean);
                }
            }
            AppCmd::AutoUpdateFinished { retry } => {
                if (self.bg_continued || self.bg_continued_requested) && self.state.lib_sync.is_none() {
                    crate::bg::continue_end(!retry);
                    self.bg_continued = false;
                    self.bg_continued_requested = false;
                    self.sync_bg_pump();
                }
                if matches!(self.bg_running, Some(crate::bg::UPDATE | crate::bg::REFRESH)) {
                    self.bg_end(!retry);
                } else if retry {
                    // No network when it came due: asked again later.
                    self.reschedule(crate::bg::UPDATE);
                }
            }
            AppCmd::SetSecureDns { mode, provider } => {
                let _ = holo_securedns::GET.set(crate::probe::https_get_dns);
                holo_securedns::set(mode, provider);
            }
            AppCmd::ScheduleAutoUpdate { .. } => self.reschedule(crate::bg::UPDATE),
            AppCmd::ScheduleAutoBackup { .. } => self.reschedule(crate::bg::BACKUP),
            AppCmd::SyncAiringAlerts(alerts) => {
                let json = serde_json::to_string(&alerts).unwrap_or_else(|_| "[]".into());
                crate::bg::sync_airing_alerts(&json);
            }
            _ => {}
        }
    }

    /// Asks the system for the next run of a task (or takes the request back when the setting is off).
    /// For library updates, schedules BOTH `BGProcessingTask` (long idle/charging sweep) AND
    /// `BGAppRefreshTask` (frequent daytime chunks on battery), using a short continuation cadence
    /// whenever an interrupted update cycle still has unchecked titles.
    fn reschedule(&mut self, kind: i32) {
        let now = crate::bg::now_s();
        let s = &self.state.settings;
        if kind == crate::bg::UPDATE || kind == crate::bg::REFRESH {
            let needs_resume = self.state.has_pending_update_resume(now) || self.state.lib_sync.is_some();
            if s.auto_update_hours == 0 && !needs_resume {
                crate::bg::cancel(crate::bg::UPDATE);
                crate::bg::cancel(crate::bg::REFRESH);
                return;
            }
            let charging = s.auto_update_charging;
            let (proc_secs, refresh_secs) = if needs_resume {
                (60.0, 15.0 * 60.0)
            } else {
                let period = s.auto_update_hours as i64 * 3600;
                let rem = if s.last_auto_update > 0 {
                    (s.last_auto_update + period - now).max(60) as f64
                } else {
                    period as f64
                };
                (rem, rem.max(15.0 * 60.0))
            };
            let r_proc = crate::bg::schedule_in_secs(crate::bg::UPDATE, proc_secs, charging);
            let r_ref = if charging {
                crate::bg::cancel(crate::bg::REFRESH);
                0
            } else {
                crate::bg::schedule_in_secs(crate::bg::REFRESH, refresh_secs, false)
            };
            log::info!(
                "background update scheduled (resume={needs_resume}, charging={charging}): processing in {:.0}s ({}), refresh {}",
                proc_secs,
                if r_proc == 0 { "taken".to_string() } else { format!("refused ({r_proc})") },
                if charging {
                    "cancelled (charging-only)".to_string()
                } else {
                    format!("in {:.0}s ({})", refresh_secs, if r_ref == 0 { "taken".to_string() } else { format!("refused ({r_ref})") })
                },
            );
            return;
        }
        let (hours, last, on) = (s.auto_backup_hours, s.last_auto_backup, s.auto_backup_hours > 0 && !s.auto_backup_folder.is_empty());
        if !on {
            crate::bg::cancel(kind);
            return;
        }
        let period = hours as i64 * 3600;
        let secs = if last > 0 { (last + period - now).max(60) as f64 } else { period as f64 };
        let r = crate::bg::schedule_in_secs(kind, secs, false);
        log::info!(
            "background task {kind}: asked to run in {:.0}s (interval {hours}h): {}",
            secs,
            if r == 0 { "taken".to_string() } else { format!("refused ({r})") }
        );
    }

    /// Updates the cross-thread atomic flag polled by `"bg-loop"`.
    fn sync_bg_pump(&self) {
        BG_PUMP_ACTIVE.store(
            self.bg_running.is_some() || self.bg_grace || self.bg_continued,
            std::sync::atomic::Ordering::Release,
        );
    }

    /// Called on the main thread right before iOS ends the ~30s `beginBackgroundTask` grace window.
    /// If iOS 26's `BGContinuedProcessingTask` is active, keeps pumping cleanly; otherwise flushes
    /// progress to SQLite, marks sockets for reset on next foreground, and schedules both
    /// `BGAppRefreshTask` + `BGProcessingTask` handoffs to finish the remaining unchecked titles.
    fn bg_grace_expired(&mut self) {
        self.headless_step();
        self.bg_grace = false;
        if self.bg_continued || crate::bg::continue_active() {
            self.bg_continued = true;
            self.sync_bg_pump();
            log::info!("background grace ended; iOS 26 BGContinuedProcessingTask keeps library update running");
            return;
        }
        self.bg_suspended = true;
        self.sync_bg_pump();
        if let Some(sync) = self.state.lib_sync.as_ref() {
            let remaining = sync.pending.len();
            self.state.on_closing(&self.db);
            self.reschedule(crate::bg::UPDATE);
            log::info!(
                "background grace expired with library update still running ({remaining} remaining); saved resume checkpoint and scheduled BGProcessingTask + BGAppRefreshTask"
            );
        }
    }

    /// Called when iOS 26 expires (or the user cancels from Live Activity) a `BGContinuedProcessingTask`.
    fn bg_continued_expired(&mut self) {
        self.headless_step();
        self.bg_continued = false;
        self.bg_continued_requested = false;
        self.last_continued_note = None;
        self.last_progress_note = None;
        self.bg_grace = false;
        self.bg_suspended = true;
        self.sync_bg_pump();
        let remaining = self.state.pause_library_sync_for_background(now_ms() as i64, &self.db);
        self.headless_step();
        crate::native_net::reset_sessions();
        self.reschedule(crate::bg::UPDATE);
        crate::bg::continue_end(false);
        log::info!("BGContinuedProcessingTask expired ({remaining} titles remaining); checkpointed and rescheduled");
    }

    /// Called when iOS expires a `BGProcessingTask` (`UPDATE`/`BACKUP`) or `BGAppRefreshTask` (`REFRESH`).
    fn bg_expired(&mut self, kind: i32) {
        self.headless_step();
        if kind == crate::bg::UPDATE || kind == crate::bg::REFRESH {
            let remaining = self.state.pause_library_sync_for_background(now_ms() as i64, &self.db);
            self.headless_step();
            crate::native_net::reset_sessions();
            log::info!("background task {kind} expired ({remaining} titles remaining); saved resumable checkpoint");
        }
        self.bg_suspended = true;
        self.bg_end(false);
    }

    /// A background task starts (the system's, or a test's).
    fn bg_begin(&mut self, kind: i32) {
        log::info!("background task {kind}: begins");
        self.bg_running = Some(kind);
        self.sync_bg_pump();
        if kind == crate::bg::UPDATE || kind == crate::bg::REFRESH {
            if std::mem::take(&mut self.bg_suspended) {
                crate::native_net::reset_sessions();
            }
            if self.state.settings.auto_update_wifi_only && crate::bg::metered() == 1 {
                log::info!("background update: skipped (mobile data)");
                self.bg_end(true);
                return;
            }
            // If a manual or earlier library update is already in progress in memory, keep pumping it.
            if let Some(sync) = self.state.lib_sync.as_ref() {
                log::info!("background update: resuming in-memory library update ({} remaining)", sync.pending.len());
                self.state.touch_sync_progress(now_ms());
                start_headless_loop();
                self.headless_step();
                return;
            }
            let now = crate::bg::now_s();
            // First check if a foreground manual update was interrupted by OS suspend/kill.
            if self.state.settings.manual_sync_resume_ms > 0 {
                if !self.state.sources_loaded && self.state.sources.is_empty() {
                    self.pending_bg_manual_resume = true;
                    if !self.state.cmds.iter().any(|c| matches!(c, AppCmd::ReloadExtensions)) {
                        self.state.cmds.push(AppCmd::ReloadExtensions);
                    }
                    log::info!("background update: waiting for extensions to resume interrupted manual update");
                    start_headless_loop();
                    self.headless_step();
                    return;
                }
                let n = self.state.resume_interrupted_manual_sync(now, &self.db);
                if n > 0 {
                    log::info!("background update: resumed interrupted manual update ({n} remaining titles)");
                    start_headless_loop();
                    self.headless_step();
                    return;
                }
            }
            if self.state.settings.auto_update_hours == 0 || !self.state.auto_update_due(now) {
                log::info!("background update: skipped (off or not due yet)");
                self.bg_end(true);
                return;
            }
            if kind == crate::bg::REFRESH && self.state.settings.auto_update_charging {
                log::info!("background refresh: skipped (charging-only enabled)");
                self.bg_end(true);
                return;
            }
            let n = self.state.start_auto_update(now, &self.db);
            if self.state.pending_auto_update
                && !self.state.cmds.iter().any(|c| matches!(c, AppCmd::ReloadExtensions))
            {
                self.state.cmds.push(AppCmd::ReloadExtensions);
            }
            if n > 0 {
                self.ask_gate.check_by_itself();
            }
            log::info!("background update (kind={kind}): {n} titles queued (pending={})", self.state.pending_auto_update);
            start_headless_loop();
            // Nothing to wait for (an empty library): the answer is already in the queue.
            self.headless_step();
        } else {
            let now = crate::bg::now_s();
            let s = &self.state.settings;
            let due = s.auto_backup_hours > 0
                && !s.auto_backup_folder.is_empty()
                && now - s.last_auto_backup >= s.auto_backup_hours as i64 * 3600;
            let ok = if due { self.auto_backup_now() } else { true };
            self.bg_end(ok);
        }
    }

    /// The task is over: ask for the next one, then tell the system.
    fn bg_end(&mut self, ok: bool) {
        if let Some(kind) = self.bg_running.take() {
            self.sync_bg_pump();
            if kind == HLS_EVENTS {
                return;
            }
            self.reschedule(kind);
            crate::bg::finish(kind, ok);
            log::info!("background task {kind}: ends ({})", if ok { "done" } else { "not finished" });
        }
    }

    /// One round of work with no screen: the workers' answers go in, the requests go out.
    fn headless_step(&mut self) {
        self.deliver();
        // The system's relaunch for stream downloads: once everything is taken in, say so.
        if self.bg_running == Some(HLS_EVENTS) && crate::hls::events_ready() && crate::hls::parse_list(&crate::hls::list()).is_empty() {
            log::info!("background session: everything taken in");
            crate::hls::events_finish();
            self.bg_running = None;
            self.sync_bg_pump();
        }
        for cmd in self.state.take_cmds() {
            self.note_cmd(&cmd);
            if crate::tracking::handle(&cmd) || crate::sync::handle(&cmd) || crate::ble::handle(&cmd) || self.host.translate(&cmd, &self.state) {
                continue;
            }
            if let Some(cmd) = self.host.handle(cmd) {
                self.bg_cmd(cmd);
            }
        }
        // If foreground-initiated work finished within iOS's ~30s grace window, release the
        // background assertion immediately instead of holding it until expiration.
        if self.bg_grace && !self.state.long_work_running() && !self.state.sync_busy {
            self.bg_grace = false;
            self.sync_bg_pump();
            crate::probe::background_time(false);
            log::info!("background grace: pending work/sync finished cleanly in background");
        }
    }

    /// The app came to the front: a check or a backup that came due while it was away runs now (the system
    /// may not have woken the app for it).
    fn catch_up(&mut self) {
        if self.always_awake || !self.state.settings.setup_done {
            return;
        }
        if !self.state.sources_loaded {
            self.pending_catch_up = true;
            return;
        }
        let now = crate::bg::now_s();
        // Never unexpectedly resume an abandoned manual update when the user opens the app fresh;
        // manual continuation is only for active OS background grace windows.
        self.state.clear_abandoned_manual_sync_resume(&self.db);
        let s = &self.state.settings;
        if self.state.foreground_auto_update_due(now)
            && self.state.lib_sync.is_none()
            && !s.auto_update_charging
            && !(s.auto_update_wifi_only && crate::bg::metered() == 1)
        {
            let n = self.state.start_auto_update(now, &self.db);
            if n > 0 {
                self.ask_gate.check_by_itself();
            }
            self.reschedule(crate::bg::UPDATE);
            log::info!("automatic update came due: {n} titles queued");
        }
        let s = &self.state.settings;
        if s.auto_backup_hours > 0 && !s.auto_backup_folder.is_empty() && now - s.last_auto_backup >= s.auto_backup_hours as i64 * 3600 {
            self.auto_backup_now();
            self.reschedule(crate::bg::BACKUP);
        }
    }

    /// Writes one automatic backup into the backups folder and removes the oldest beyond the limit.
    fn auto_backup_now(&mut self) -> bool {
        let now = crate::bg::now_s();
        let keep = self.state.settings.auto_backup_keep.max(1) as usize;
        let _ = std::fs::create_dir_all(&self.backups);
        let out = self.backups.join(manga_core::ui::auto_backup_name(crate::bg::local_time(now)));
        match manga_core::backup::write_auto_backup(&self.db_path, &out) {
            Ok(stats) => {
                let names: Vec<String> = std::fs::read_dir(&self.backups).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
                for old in manga_core::ui::old_auto_backups(&names, keep) {
                    let _ = std::fs::remove_file(self.backups.join(old));
                }
                self.state.settings.last_auto_backup = now;
                let _ = self.db.save_settings(&self.state.settings);
                log::info!("automatic backup: {} titles saved", stats.manga_count + stats.anime_count);
                true
            }
            Err(e) => {
                // Avoid hammering disk on every foreground resume if the backup folder is temporarily
                // unwritable; back off for 1 hour before trying again.
                let period = (self.state.settings.auto_backup_hours.max(1) as i64) * 3600;
                self.state.settings.last_auto_backup = now.saturating_sub(period.saturating_sub(3600));
                let _ = self.db.save_settings(&self.state.settings);
                log::info!("automatic backup failed: {e}");
                false
            }
        }
    }
}

#[cfg(feature = "samples")]
fn paint_sample_covers(gl: &Gl, r: &mut Renderer, st: &AppState) {
    const COLS: [(u32, u32, u32); 6] = [(0x2F5F6F, 0x24495A, 0x6FA8B8), (0x7A5A4A, 0x5E4538, 0xC9A48C), (0x4A5A8A, 0x3A476E, 0x9AA8D8), (0x6A3A3A, 0x522D2D, 0xC98A7A), (0x3F6A4A, 0x30523A, 0x94C4A0), (0x6B5A2E, 0x524523, 0xD2B872)];
    for (i, m) in st.library.iter().enumerate() {
        let (w, h) = (256usize, 256usize);
        let (base, band, block) = COLS[i % COLS.len()];
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let in_block = x >= w * 9 / 100 && x < w * 91 / 100 && y >= h * 9 / 100 && y < h * 43 / 100;
                let c = if in_block { block } else if y >= h * 65 / 100 { band } else { base };
                px[(y * w + x) * 4..][..4].copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
            }
        }
        r.icon(gl, &m.cover_key(), &px, 256, 256);
    }
}

/// Called once the scene has connected.
impl App {
    /// The app around an opened library. `args` are the launch flags (test aids read them).
    fn new(state: AppState, db: MangaDb, paths: &Paths, args: &[String]) -> App {
        let arg = |name: &str| args.iter().find_map(|a| a.strip_prefix(name)).map(str::to_string);
        App {
            state,
            db,
            host: Host::new(&paths, Arc::new(uikit::wake)),
            gfx: None,
            tier_guard: None,
            gpu_key: String::new(),
            last_present: None,
            last_sync_draw: None,
            pending_pages: VecDeque::new(),
            last_reader_chapter: None,
            pending_covers: VecDeque::new(),
            last_system_poll: None,
            geo: None,
            batch: Batch::new(),
            dirty: true,
            finger: None,
            last_drag_at: None,
            low_power_mode: false,
            thermal_level: 0,
            last_pos: (0.0, 0.0),
            vel: Velocity::default(),
            stepped: false,
            clock0: Instant::now(),
            scale_override: if cfg!(feature = "appstore") { None } else { arg("--scale=").and_then(|s| s.parse().ok()) },
            dp_width: if cfg!(feature = "appstore") { None } else { arg("--dp-width=").and_then(|s| s.parse().ok()) },
            reduced: None,
            backups: paths.backups(),
            local: paths.local(),
            restore_private: false,
            bars_dark: true,
            status: None,
            look_read: false,
            frames: 0,
            log_next_draw: false,
            flick: None,
            stats: FrameStats { measuring: false, on: !cfg!(feature = "appstore") && args.iter().any(|a| a == "--frame-log" || a == "--bench"), window_start: None, last_start: None, ticks: 0, work_ms: Vec::new(), gap_ms: Vec::new() },
            script: if cfg!(feature = "appstore") { VecDeque::new() } else { arg("--script=").map(|s| script::parse(&s).into()).unwrap_or_default() },
            runner: if cfg!(feature = "appstore") {
                None
            } else {
                arg("--script-file=").map(|p| match p.strip_prefix("@docs/") {
                    Some(n) => paths.documents.join(n).to_string_lossy().into_owned(),
                    None => p,
                }).and_then(|p| match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| script::parse_file(&t)) {
                    Ok(steps) => {
                        manga_platform::render::text_log_start();
                        let _ = std::fs::remove_file(paths.documents.join("script-result.txt"));
                        Some(Runner::new(steps, Instant::now()))
                    }
                    Err(e) => {
                        log::error!("script file {p}: {e}");
                        let _ = std::fs::write(paths.documents.join("script-result.txt"), format!("FAIL script file {p}: {e}\nSCRIPT DONE pass=0 fail=1\n"));
                        None
                    }
                })
            },
            shown: Vec::new(),
            covered: Vec::new(),
            drawn: false,
            field_prompt: None,
            docs: paths.documents.clone(),
            next_step: Instant::now() + Duration::from_millis(1500),
            drag: None,
            end_at: None,
            awake_set: false,
            queue_after: None,
            play_pending: None,
            no_fallback: !cfg!(feature = "appstore") && args.iter().any(|a| a == "--no-fallback"),
            force_fallback: !cfg!(feature = "appstore") && args.iter().any(|a| a == "--force-fallback"),
            force_landscape: !cfg!(feature = "appstore") && args.iter().any(|a| a == "--landscape"),
            test_bri: if cfg!(feature = "appstore") { None } else { arg("--test-bri=").and_then(|v| v.parse().ok()) },
            test_vol: if cfg!(feature = "appstore") { None } else { arg("--test-vol=").and_then(|v| v.parse().ok()) },
            play_audio: Vec::new(),
            play_audio_names: Vec::new(),
            play_open: None,
            play_pos: 0,
            play_ready: None,
            awake_until_video: !cfg!(feature = "appstore") && args.iter().any(|a| a == "--awake-until-video"),
            always_awake: !cfg!(feature = "appstore") && args.iter().any(|a| a == "--bench" || a.starts_with("--shot=") || a.starts_with("--play-url=") || a.starts_with("--serve=") || a.starts_with("--script-file=")) && !args.iter().any(|a| a == "--no-keep-awake"),
            pending_catch_up: false,
            shots: if cfg!(feature = "appstore") { Vec::new() } else { arg("--shot=").map(|v| v.split(',').filter_map(|n| n.parse().ok()).map(|n| (n, false)).collect()).unwrap_or_default() },
            shots_dir: paths.documents.join("shots"),
            video: None,
            video_direct_overlay: false,
            video_direct_allowed: true,
            video_said: VideoSaid::default(),
            housekeeping: crate::playback::Housekeeping::default(),
            bg_running: None,
            bg_grace: false,
            bg_continued: false,
            bg_continued_requested: false,
            bg_suspended: false,
            pending_bg_manual_resume: false,
            ask_gate: Default::default(),
            last_progress_note: None,
            last_continued_note: None,
            secure_test: !cfg!(feature = "appstore") && args.iter().any(|a| a == "--secure-test"),
            bio_test: u8::from(!cfg!(feature = "appstore") && args.iter().any(|a| a == "--bio-selftest")),
            db_on_file: false,
            bio_orphan_checked: false,
            db_path: paths.db(),
            #[cfg(feature = "samples")]
            covers_painted: false,
        }
    }
    /// Refreshes Face ID / Touch ID capability and enrolled-key status. Called both at startup
    /// and on foreground/active transitions so iOS app prewarming or locked-device launches
    /// (such as right after a TestFlight update) never latch `private_has_bio = false`, and
    /// orphaned keychain keys are only cleared once the real on-disk DB is active in foreground.
    fn refresh_biometrics(&mut self, allow_orphan_clear: bool) {
        if self.state.private_bio_busy {
            return;
        }
        let (can, why) = crate::privacy::can();
        self.state.private_can_bio = can;
        if !self.state.private_vault_exists {
            if allow_orphan_clear && self.db_on_file && !self.bio_orphan_checked && uikit::is_active() {
                self.bio_orphan_checked = true;
                let (has, status) = crate::privacy::has_status();
                if has {
                    log::info!("face id: clearing orphaned keychain key (no local private vault, status={status})");
                    crate::privacy::clear();
                }
            }
            self.state.private_has_bio = false;
        } else {
            let (has, status) = crate::privacy::has_status();
            let prev = self.state.private_has_bio;
            self.state.private_has_bio = has;
            if prev != has || (!has && status != -25300) {
                log::info!("face id: can={can} ({why}), key_kept={has}, keychain_status={status}");
            }
        }
    }
}

pub fn start() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().find_map(|a| a.strip_prefix(name)).map(str::to_string);
    let paths = Paths::from_env(&|k| std::env::var_os(k));
    paths.create();
    // `@docs/name` is a file in the app's Documents folder (the real path moves with each install).
    let docs_path = |p: String| match p.strip_prefix("@docs/") {
        Some(n) => paths.documents.join(n).to_string_lossy().into_owned(),
        None => p,
    };
    // Test aid: `--remove-docs=@docs/a,@docs/b` deletes those files or folders of the app's own Documents
    // (a phone has no other way to clean up test leftovers); other paths are ignored.
    #[cfg(not(feature = "appstore"))]
    if let Some(list) = arg("--remove-docs=") {
        for p in list.split(',').filter(|p| p.starts_with("@docs/") && !p.contains("..")) {
            let full = std::path::PathBuf::from(docs_path(p.to_string()));
            let _ = if full.is_dir() { std::fs::remove_dir_all(&full) } else { std::fs::remove_file(&full) };
        }
    }
    #[cfg(not(feature = "appstore"))]
    if let Some(f) = arg("--log-file=").map(docs_path).and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()) {
        *LOG_FILE.lock().unwrap() = Some((f, Instant::now()));
    }
    // Test aid: `--debug-log` also writes the debug lines (kept out of the file otherwise).
    let level = if !cfg!(feature = "appstore") && args.iter().any(|a| a == "--debug-log") { log::LevelFilter::Debug } else { log::LevelFilter::Info };
    let _ = log::set_logger(&SCRUBBED).map(|_| log::set_max_level(level));
    log::info!("process age at start: {:.2} s", crate::probe::age_s());
    // Test aid: `--bench` runs the heavy jobs once and writes Documents/bench.txt (see bench.rs).
    #[cfg(not(feature = "appstore"))]
    if args.iter().any(|a| a == "--bench") {
        crate::bench::start(paths.documents.clone(), paths.data.clone(), crate::probe::age_s());
    }
    log::info!("data {} | caches {} | files {}", paths.data.display(), paths.caches.display(), paths.documents.display());
    setup_ios_system_fonts(&paths.caches);

    #[cfg(feature = "samples")]
    let (db, mut state, on_file) = {
        use manga_core::model::Look;
        use manga_core::ui::modal_samples::{SampleSetup, library};
        // The size is set again from the real screen before the first frame.
        let (db, mut st) = library(SampleSetup { look: Look::Modern, frosted: true, width: 1206.0, height: 2622.0, density: 3.0, desktop: false }, 40);
        // `library` read the saved (default) settings after setting these: set them again.
        st.settings.look = Look::Modern;
        st.settings.frosted_glass = true;
        st.settings.setup_done = true;
        st.settings.reader_hint_seen = true;
        st.settings.select_tip_seen = true;
        st.settings.theme_mode = manga_core::model::ThemeMode::System;
        // The same platform switches as a real start.
        crate::start::apply_platform(&mut st);
        (db, st, false)
    };
    #[cfg(not(feature = "samples"))]
    let (db, mut state, on_file) = {
        let (db, open_failed) = crate::start::open_library(&paths.db());
        let mut st = crate::start::new_state(&db, &paths.data, &paths.downloads(), &paths.local());
        let on_file = open_failed.is_none();
        if let Some(why) = open_failed {
            log::warn!("library not opened: {why}");
            let message = st.tr("Your library couldn't be opened, so nothing will be kept this time").to_string();
            st.toast(message);
        }
        // Test aid: `--skip-setup=modern|classic` answers the first-run guide.
        #[cfg(not(feature = "appstore"))]
        if let Some(look) = arg("--skip-setup=") {
            st.settings.look = if look == "classic" { manga_core::model::Look::Classic } else { manga_core::model::Look::Modern };
            st.settings.frosted_glass = true;
            st.settings.setup_done = true;
            st.screen = manga_core::ui::Screen::Main(manga_core::ui::MainTab::Library);
            st.save_settings_if_changed(&db);
        }
        st.show_setup_if_needed();
        (db, st, on_file)
    };
    // The sample Library skips the first-run guide; a real start goes through it.
    #[cfg(feature = "samples")]
    {
        state.screen = Screen::Main(MainTab::Library);
    }
    state.cmds.clear();

    crate::tracking::init(&paths.data, Arc::new(uikit::wake));
    crate::sync::init(&paths.data, Arc::new(uikit::wake));
    crate::ble::init(Arc::new(uikit::wake));
    let mut app = App::new(state, db, &paths, &args);
    app.db_on_file = on_file;
    let _ = app.db.set_local_device_name(&crate::probe::device_name());
    app.state.sync_startup_probe(&app.db);
    app.state.emit_lan_cache_config(None);
    app.state.cmds.push(AppCmd::UpdateCachePolicy {
        pool_mb: app.state.settings.cache_pool_mb,
        ttl_days: app.state.settings.cache_ttl_days,
    });
    app.state.cmds.push(AppCmd::RefreshCacheStatus);
    if on_file {
        app.state.check_writes_elsewhere = app.host.start_db(&paths.db());
    }
    // Test aids: `--auto-update-hours=N` and `--auto-backup-hours=N` set the schedules for this and later runs.
    if let Some(h) = arg("--auto-update-hours=").and_then(|v| v.parse().ok()) {
        app.state.settings.auto_update_hours = h;
        app.state.save_settings_if_changed(&app.db);
    }
    if let Some(h) = arg("--auto-backup-hours=").and_then(|v| v.parse().ok()) {
        app.state.settings.auto_backup_hours = h;
        app.state.save_settings_if_changed(&app.db);
    }
    app.announce_schedules();
    #[cfg(not(feature = "appstore"))]
    if !cfg!(feature = "samples")
        && arg("--script=").is_none()
        && arg("--script-file=").is_none()
        && arg("--shot=").is_none()
        && !args.iter().any(|a| a == "--bench")
    {
        app.state.maybe_auto_check_app_update(manga_core::ui::AppState::repo_now());
    }
    // A brightness level an earlier run saved and could not put back (it was ended mid-gesture) goes back now.
    if let Some(v) = crate::probe::restore_saved_brightness() {
        log::info!("brightness put back to the saved level {v:.2}");
    }
    // Test aid: `--serve=@docs/folder:PORT` serves a folder on the device's own loopback (see testserve.rs).
    #[cfg(not(feature = "appstore"))]
    if let Some(v) = arg("--serve=") {
        if let Some((d, port)) = v.rsplit_once(':').and_then(|(d, p)| Some((d.to_string(), p.parse::<u16>().ok()?))) {
            let dir = match d.strip_prefix("@docs/") { Some(n) => paths.documents.join(n), None => std::path::PathBuf::from(d) };
            crate::testserve::start(dir, port);
        }
    }
    // Test aid: `--langs=en,it` sets the source languages shown.
    #[cfg(not(feature = "appstore"))]
    if let Some(l) = arg("--langs=") {
        app.state.settings.source_langs = l.split(',').map(str::to_string).collect();
        app.state.save_settings_if_changed(&app.db);
    }
    // Test aid: `--net-probe=host:port` says which addresses the name gives and how a connection to each goes.
    #[cfg(not(feature = "appstore"))]
    if let Some(hp) = arg("--net-probe=") {
        let _ = std::thread::spawn(move || {
            use std::net::ToSocketAddrs;
            match hp.to_socket_addrs() {
                Ok(it) => {
                    for a in it {
                        let t = Instant::now();
                        let r = std::net::TcpStream::connect_timeout(&a, Duration::from_secs(6));
                        log::info!("net-probe {a}: {} in {} ms", match &r { Ok(_) => "connected".to_string(), Err(e) => e.to_string() }, t.elapsed().as_millis());
                    }
                }
                Err(e) => log::info!("net-probe {hp}: lookup failed: {e}"),
            }
        });
    }
    // Face ID: check capability and enrolled key status. Never clear keychain items during
    // prewarm/background launch or when the on-disk library failed to open; `activity(true)`
    // refreshes again once active and unlocked.
    app.refresh_biometrics(true);
    if args.iter().any(|a| a == "--bio-status") {
        let (can, why) = crate::privacy::can();
        let (has, status) = crate::privacy::has_status();
        log::info!("face id: can {can} ({why}), key kept {has} (status {status})");
    }
    // Test aids: `--bg-run=update|backup` runs what the system's background task would run (the system's own timing cannot be tried here).
    match arg("--bg-run=").as_deref() {
        Some("update") => app.bg_begin(crate::bg::UPDATE),
        Some("backup") => app.bg_begin(crate::bg::BACKUP),
        _ => {}
    }
    if app.bio_test == 1 {
        crate::privacy::enroll(&[7u8; 32], app.state.tr("Turn on unlock for your private library"));
    }
    if args.iter().any(|a| a == "--notify-test") {
        log::info!("notifications: status {}", crate::bg::status());
        crate::bg::post("test", "Holo Manga", "A test notification");
    }
    if args.iter().any(|a| a == "--bg-status") {
        log::info!("notifications: status {}, background requests pending {}", crate::bg::status(), crate::bg::pending());
    }
    #[cfg(not(feature = "appstore"))]
    if args.iter().any(|a| a == "--bg-continue-test") {
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(1500));
            extern "C" fn start_test() {
                let rc = crate::bg::continue_begin("Updating library", "0 of 10 · Probe test", 10);
                log::info!("bg-continue-test: begin rc={rc}, is_active={}", uikit::is_active());
            }
            crate::bg::main_async(start_test);
            for i in 1..=10usize {
                std::thread::sleep(Duration::from_secs(1));
                static STEP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                STEP.store(i, std::sync::atomic::Ordering::SeqCst);
                extern "C" fn step_test() {
                    let i = STEP.load(std::sync::atomic::Ordering::SeqCst);
                    let sub = format!("{i} of 10 · Probe test");
                    crate::bg::continue_progress(i, 10, "Updating library", &sub);
                    log::info!("bg-continue-test: progress {i}/10 active={}", crate::bg::continue_active());
                }
                crate::bg::main_async(step_test);
            }
            std::thread::sleep(Duration::from_secs(1));
            extern "C" fn end_test() {
                crate::bg::continue_end(true);
                log::info!("bg-continue-test: ended cleanly active={}", crate::bg::continue_active());
            }
            crate::bg::main_async(end_test);
        });
    }
    #[cfg(not(feature = "appstore"))]
    if args.iter().any(|a| a == "--airing-test") {
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(1500));
            extern "C" fn start_airing() {
                let now_s = crate::bg::now_s();
                let json = format!(
                    r#"[{{"manga_id":1,"anilist_id":154587,"title":"Frieren: Beyond Journey's End","episode":7,"airing_at":{},"lead_mins":30}}]"#,
                    now_s + 15 * 60
                );
                crate::bg::sync_airing_alerts(&json);
                log::info!("airing-test: synced sample Live Activity for +15m");
            }
            crate::bg::main_async(start_airing);
        });
    }
    // Test aid: `--probe-cover=URL` fetches one picture through the cover path and says what came.
    if let Some(url) = arg("--probe-cover=") {
        app.state.cmds.push(AppCmd::FetchCoverImage { source_id: 0, cover_key: "probe".into(), url, prefetch_only: false });
    }
    // Test aid: `--tl-env` takes the translation service from the environment (HOLO_TL_ADDR, HOLO_TL_KEY,
    // HOLO_TL_MODEL) and keeps it; `--tl-forget` takes it away again (key file and settings).
    if args.iter().any(|a| a == "--tl-env") {
        let get = |k: &str| std::env::var(k).unwrap_or_default();
        let (addr, key, model) = (get("HOLO_TL_ADDR"), get("HOLO_TL_KEY"), get("HOLO_TL_MODEL"));
        if !addr.is_empty() && !key.is_empty() {
            app.state.settings.translate_kind = "openai".into();
            app.state.settings.translate_address = addr;
            app.state.settings.translate_model = model;
            let _ = holo_translate::worker::save_key(&paths.data, &key);
            app.state.save_settings_if_changed(&app.db);
            app.host.start_translation(&app.state);
            app.state.settings.translate_checked = false;
            app.state.cmds.push(AppCmd::CheckTranslateProvider);
            log::info!("translation service set from the environment");
        }
    }
    if args.iter().any(|a| a == "--tl-forget") {
        let _ = std::fs::remove_file(holo_translate::worker::key_path(&paths.data));
        app.state.settings.translate_kind = String::new();
        app.state.settings.translate_address = String::new();
        app.state.settings.translate_model = String::new();
        app.state.save_settings_if_changed(&app.db);
        log::info!("translation service forgotten");
    }
    // Test aid: `--queue-translate` puts the first chapter of the first Local manga in the translation queue.
    if args.iter().any(|a| a == "--queue-translate") {
        let mut local = manga_core::local::scan_local_manga(&paths.local());
        if let Some(m) = local.drain(..).next() {
            match app.db.upsert_manga(&m) {
                Ok(m) => {
                    let chs = manga_core::local::scan_local_chapters(std::path::Path::new(&m.url));
                    let _ = app.db.sync_chapters(m.id, &chs, 0);
                    if let Some(ch) = app.db.list_chapters(m.id).ok().and_then(|v| v.into_iter().next()) {
                        log::info!("queue test: {} pages folder, waiting for the pack and the key to be known", ch.downloaded_path.rsplit('/').next().unwrap_or(""));
                        app.queue_after = Some((ch, m));
                    }
                }
                Err(e) => log::info!("queue test: {e}"),
            }
        } else {
            log::info!("queue test: no Local manga");
        }
    }
    // Test aid: `--mem-log` writes the app's memory to the log every 2 seconds.
    if args.iter().any(|a| a == "--mem-log") {
        let _ = std::thread::spawn(|| loop {
            log::info!("mem: {:.0} MB", crate::probe::footprint_mb());
            std::thread::sleep(Duration::from_secs(2));
        });
    }
    // Test aid: `--player-upscaler=metalfx|fsr|nis` picks the video upscaler for this run (not saved).
    if let Some(u) = arg("--player-upscaler=") {
        app.state.settings.player_upscaler = u;
    }
    // Test aid: `--open-web=URL` opens the web view on that address (as a source's page would be).
    if let Some(url) = arg("--open-web=") {
        app.state.cmds.push(AppCmd::OpenWebView { url, title: "Test site".into() });
    }
    // Test aid: `--play-url=URL` opens the player on one video address (no extension involved).
    if let Some(raw_url) = arg("--play-url=") {
        let url = match raw_url.strip_prefix("@docs/") {
            Some(n) => format!("file://{}", paths.documents.join(n).display()),
            None => raw_url,
        };
        let manga = manga_core::model::MangaItem { title: "Test video".into(), ..Default::default() };
        // `--play-episodes=N` gives the title N episodes (each plays the same address), to reach "next episode".
        let count = arg("--play-episodes=").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
        let episodes: Vec<_> = (1..=count).map(|n| manga_core::model::ChapterItem { name: format!("Episode {n}"), url: format!("test{n}"), chapter_number: n as f32, ..Default::default() }).collect();
        app.state.open_player(manga, episodes, 0);
        app.state.cmds.clear();
        // `--play-resume=MS` starts where an earlier watching stopped.
        if let (Some(p), Some(ms)) = (app.state.player.as_mut(), arg("--play-resume=").and_then(|v| v.parse::<i64>().ok())) {
            p.resume_ms = ms;
        }
        // `--play-header=Name:value` is sent with the video's requests, as a source's headers would be.
        let mut headers = serde_json::Map::new();
        if let Some(h) = arg("--play-header=")
            && let Some((k, v)) = h.split_once(':')
        {
            headers.insert(k.trim().to_string(), v.trim().into());
        }
        let subs = match arg("--play-sub=") {
            Some(sub_url) => serde_json::json!([{"url": sub_url, "lang": "English"}]),
            None => serde_json::json!([]),
        };
        let json = serde_json::json!([{"name": "Test", "lazy": false, "token": "", "videos": [{"token": format!("{}0|0", manga_core::player::LOCAL_TOKEN), "title": "Test", "url": url, "preferred": true, "headers": headers, "subtitles": subs, "audio": []}]}]);
        app.state.on_videos_loaded(&json.to_string(), "");
    }
    // Test aid: `--native-probe=URL` sends one GET through the phone's own client and logs what came back (never contents);
    // `--probe-dns=N` first sets the secure lookup to mode N for this run only (nothing is saved).
    if let Some(url) = arg("--native-probe=") {
        if let Some(m) = arg("--probe-dns=").and_then(|v| v.parse::<u8>().ok()) {
            holo_securedns::set(m, 0);
        }
        std::thread::spawn(move || {
            use holo_ext_js::net::Net;
            let n = crate::native_net::Native { proxy_port: crate::web::lookup_proxy_port };
            let t = std::time::Instant::now();
            let r = holo_ext_js::net::Request { method: "GET".into(), url: url.clone(), headers: vec![("X-Test".into(), "abc".into())], body: vec![] };
            match n.send(&r) {
                Ok(x) => log::info!("native probe: {} headers {} set-cookie lines {} body {} bytes in {} ms (lookup proxy port {})", x.status, x.headers.len(), x.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")).count(), x.body.len(), t.elapsed().as_millis(), crate::web::lookup_proxy_port()),
                Err(e) => log::info!("native probe: failed after {} ms: {e}", t.elapsed().as_millis()),
            }
        });
    }
    // Test aids: `--hls-save=URL` (with `--hls-quality=480p`) saves a stream with the system's downloader; `--hls-play` plays what it saved.
    #[cfg(not(feature = "appstore"))]
    {
        if let Some(url) = arg("--hls-save=") {
            log::info!("hls-save started: {}", app.host.test_hls_save(&url, &arg("--hls-quality=").unwrap_or_default()));
        }
        if let Some(url) = arg("--plain-save=") {
            app.host.test_plain_save(&url);
        }
        if args.iter().any(|a| a == "--plain-play") {
            let manga = manga_core::model::MangaItem { title: "Saved file".into(), ..Default::default() };
            let episode = manga_core::model::ChapterItem { name: "Episode 1".into(), url: "test".into(), ..Default::default() };
            app.state.open_player(manga, vec![episode], 0);
            app.state.cmds.clear();
            app.state.cmds.push(AppCmd::LoadDownloadedEpisode { path: paths.downloads().join("s0/m0/plain1").display().to_string() });
        }
        if args.iter().any(|a| a == "--hls-play") {
            let manga = manga_core::model::MangaItem { title: "Saved stream".into(), ..Default::default() };
            let episode = manga_core::model::ChapterItem { name: "Episode 1".into(), url: "test".into(), ..Default::default() };
            app.state.open_player(manga, vec![episode], 0);
            app.state.cmds.clear();
            // The same command a downloaded episode's play button sends.
            app.state.cmds.push(AppCmd::LoadDownloadedEpisode { path: paths.downloads().join("test/hls/c1").display().to_string() });
        }
    }
    // `--hls-cancel` stops the test stream's download after a few seconds; `--hls-delete` deletes what it saved.
    if args.iter().any(|a| a == "--hls-cancel") {
        let _ = std::thread::Builder::new().name("hls-test-cancel".into()).spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(8));
            log::info!("hls-cancel: asked");
            crate::hls::cancel(1);
        });
    }
    // `--hls-cancel-all` stops every stream download the system has running for the app, and forgets them.
    if args.iter().any(|a| a == "--hls-cancel-all") {
        // The system reports its tasks a moment after the app starts: asked again a few times.
        let _ = std::thread::Builder::new().name("hls-cancel-all".into()).spawn(|| {
            for _ in 0..6 {
                std::thread::sleep(std::time::Duration::from_secs(3));
                for j in crate::hls::parse_list(&crate::hls::list()).into_iter().filter(|j| !j.done) {
                    crate::hls::cancel(j.n);
                    log::info!("hls-cancel-all: job {} cancelled", j.n);
                }
            }
        });
    }
    if args.iter().any(|a| a == "--hls-delete") {
        app.state.cmds.push(AppCmd::DeleteDownloadedChapter { downloaded_path: paths.downloads().join("test/hls/c1").display().to_string() });
    }
    // The installed extensions' sources, from what was kept at install (no extension starts).
    app.state.cmds.push(AppCmd::ReloadExtensions);
    app.host.start_translation(&app.state);
    crate::video::register_interruptions(on_audio_interruption);
    APP.with(|a| *a.borrow_mut() = Some(app));
    uikit::with_ui(|ui| ui.kick());
}

impl crate::playback::Screen for Ui {
    fn awake(&self, on: bool) { self.keep_awake(on); }
    fn restore_brightness(&self) {
        crate::probe::brightness(-1.0);
        log::info!("video: brightness restored");
    }
}

/// Links Apple's built-in system fonts (resolved via CoreText) into `<caches>/sysfonts` and
/// points `HOLO_FONT_DIR` at it so `holo-glass-platform` memory-maps iOS's native San Francisco
/// and CJK fonts directly without bundling multi-megabyte `.ttf` files inside `HoloManga.app`.
fn setup_ios_system_fonts(caches: &std::path::Path) {
    if std::env::var_os("HOLO_FONT_DIR").is_some() {
        return;
    }
    let dir = caches.join("sysfonts");
    let _ = std::fs::remove_dir_all(&dir);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let queries: &[(&str, &str)] = &[
        ("__system__", "SFNS.ttf"),
        ("HiraginoSans-W3", "ヒラギノ角ゴシック W3.ttc"),
        ("AppleSDGothicNeo-Regular", "AppleSDGothicNeo.ttc"),
        ("PingFangSC-Regular", "Hiragino Sans GB.ttc"),
        ("KohinoorDevanagari-Regular", "Kohinoor.ttc"),
        ("ArialUnicodeMS", "Arial Unicode.ttf"),
        // Light Novel Reader book-serif & monospace faces resolved via CoreText so both
        // real iOS devices (App Sandbox / Cryptex) and iOS Simulator find Charter & Georgia.
        ("Charter-Roman", "Charter.ttc"),
        ("Georgia", "Georgia.ttf"),
        ("Georgia-Bold", "GeorgiaBold.ttf"),
        ("Georgia-Italic", "GeorgiaItalic.ttf"),
        ("Georgia-BoldItalic", "GeorgiaBoldItalic.ttf"),
        ("IowanOldStyle-Roman", "IowanOldStyle.ttc"),
        ("Menlo-Regular", "Menlo.ttc"),
        ("CourierNewPSMT", "CourierNew.ttf"),
        ("CourierNewPS-BoldMT", "CourierNewBold.ttf"),
    ];
    let mut linked_any = false;
    for &(query, target_name) in queries {
        let Some(src) = crate::probe::sys_font_path(query) else {
            continue;
        };
        let Ok(meta) = std::fs::metadata(&src) else {
            log::warn!("sysfonts: {query} -> {} not readable", src.display());
            continue;
        };
        if meta.len() == 0 || std::fs::File::open(&src).is_err() {
            log::warn!("sysfonts: {query} -> {} failed open", src.display());
            continue;
        }
        let dst = dir.join(target_name);
        if std::os::unix::fs::symlink(&src, &dst).is_ok() {
            log::info!("sysfonts: {} -> {} ({} KB)", target_name, src.display(), meta.len() / 1024);
            linked_any = true;
        }
    }
    if linked_any {
        // Safety: called single-threaded during startup before any worker thread reads env vars.
        unsafe { std::env::set_var("HOLO_FONT_DIR", &dir) };
    }
}

fn load_ios_ass_fonts(comp: &mut holo_media::ass_render::AssCompositor) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let Some(dir) = exe.parent() else { return false };
    let fonts_dir = dir.join("fonts");
    let Ok(rd) = std::fs::read_dir(&fonts_dir) else { return false };
    let mut loaded = false;
    for entry in rd.flatten() {
        let p = entry.path();
        let is_font = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf"));
        if !is_font {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&p) {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("Roboto.ttf");
            comp.add_embedded_font(name, bytes.clone());
            if !loaded {
                comp.add_embedded_font("Roboto.ttf", bytes);
            }
            loaded = true;
        }
    }
    loaded
}
