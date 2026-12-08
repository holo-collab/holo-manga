//! The iOS window and loop. See the crate's `main.rs` for the launch arguments.

use manga_core::db::MangaDb;
use manga_core::ui::{AppState, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_platform::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};
use manga_ui::draw_ui;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

const RENDERER: RendererConfig = RendererConfig { image_atlas: (3200, 1280), image_atlas_max_h: 8192, glyph_atlas: (2048, 1024) };

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

struct Logger;

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) && !r.target().starts_with("wgpu") && !r.target().starts_with("naga") {
            eprintln!("[{}] {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

/// The system's dark setting, from the main screen's trait collection (winit reports none on iOS).
fn system_dark() -> Option<bool> {
    use objc2::rc::Retained;
    use objc2_foundation::MainThreadMarker;
    use objc2_ui_kit::{UIScreen, UITraitEnvironment};
    let mtm = MainThreadMarker::new()?;
    #[allow(deprecated)]
    let screen: Retained<UIScreen> = UIScreen::mainScreen(mtm);
    // UIUserInterfaceStyle: 0 unspecified, 1 light, 2 dark.
    // Safety: plain getters, called on the main thread (the marker above).
    Some(unsafe { screen.traitCollection().userInterfaceStyle().0 } == 2)
}

fn data_dir() -> PathBuf {
    // The app's own folder: HOME is its sandbox on a device and in the simulator.
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Documents")).unwrap_or_else(|| PathBuf::from("."))
}

/// One finger's speed from its last tenth of a second, as the desktop app does for a mouse drag.
#[derive(Default)]
struct Velocity {
    samples: VecDeque<(u64, f32, f32)>,
}

impl Velocity {
    fn clear(&mut self) {
        self.samples.clear();
    }
    fn add(&mut self, now: u64, x: f32, y: f32) {
        self.samples.push_back((now, x, y));
        while self.samples.front().is_some_and(|s| now.saturating_sub(s.0) > 100) {
            self.samples.pop_front();
        }
    }
    fn get(&self, now: u64) -> (f32, f32) {
        let (Some(a), Some(b)) = (self.samples.front(), self.samples.back()) else { return (0.0, 0.0) };
        if now.saturating_sub(b.0) > 50 || a.0 == b.0 {
            return (0.0, 0.0);
        }
        let s = (b.0 - a.0) as f32 / 1000.0;
        ((b.1 - a.1) / s, (b.2 - a.2) / s)
    }
}

/// Drawing times, printed every few seconds while frames are drawn (`--frame-log`).
struct FrameStats {
    on: bool,
    /// The script's first drag has started: the numbers are from there on.
    measuring: bool,
    window_start: Option<Instant>,
    last_start: Option<Instant>,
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
        let (gap_over_20, gap_over_34) = (over(&self.gap_ms, 20.0), over(&self.gap_ms, 34.0));
        let on_time = self.gap_ms.iter().filter(|g| **g <= 20.0).count();
        let (wa, wp, wm) = stats(&mut self.work_ms);
        let (ga, gp, gm) = stats(&mut self.gap_ms);
        let median = self.gap_ms.get(self.gap_ms.len() / 2).copied().unwrap_or(0.0);
        eprintln!(
            "FRAMES n={n} work_ms avg={wa:.2} p95={wp:.2} max={wm:.2} | start_gap_ms avg={ga:.2} p95={gp:.2} max={gm:.2} median={median:.2} gaps<=20ms={on_time} gaps>20ms={gap_over_20} gaps>34ms={gap_over_34}"
        );
        self.work_ms.clear();
        self.gap_ms.clear();
    }
}

#[derive(Debug, Clone)]
enum Step {
    Wait(u64),
    Tap(f32, f32),
    Tab(usize),
    Drag { from: (f32, f32), to: (f32, f32), ms: u64 },
}

fn parse_script(s: &str) -> Vec<Step> {
    let nums = |a: &str| a.split(',').filter_map(|n| n.trim().parse::<f32>().ok()).collect::<Vec<_>>();
    s.split(';')
        .filter_map(|part| {
            let (name, arg) = part.split_once(':')?;
            let n = nums(arg);
            Some(match (name.trim(), n.as_slice()) {
                ("wait", [ms]) => Step::Wait(*ms as u64),
                ("tap", [x, y]) => Step::Tap(*x, *y),
                ("tab", [i]) => Step::Tab(*i as usize),
                ("drag", [x1, y1, x2, y2, ms]) => Step::Drag { from: (*x1, *y1), to: (*x2, *y2), ms: *ms as u64 },
                _ => return None,
            })
        })
        .collect()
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
    window: Arc<Window>,
}

impl Gfx {
    fn new(el: &ActiveEventLoop) -> Result<Gfx, String> {
        let window = Arc::new(el.create_window(Window::default_attributes().with_title("Holo Manga")).map_err(|e| format!("the window wasn't made: {e}"))?);
        let mut desc = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(el.owned_display_handle()));
        desc.backends = wgpu::Backends::METAL;
        let instance = wgpu::Instance::new(desc);
        let surface = instance.create_surface(window.clone()).map_err(|e| format!("can't draw into the window: {e}"))?;
        let (adapter, device, queue) = pollster::block_on(manga_platform::gpu::adapter(&instance, Some(&surface)))?;
        let info = adapter.get_info();
        log::info!("drawing with {} on {:?}", info.name, info.backend);
        let size = window.outer_size();
        let mut config = surface.get_default_config(&adapter, size.width.max(1), size.height.max(1)).ok_or("this graphics chip can't draw into the window")?;
        let formats = surface.get_capabilities(&adapter).formats;
        // Plain 8-bit colour, not the sRGB kind: the app's colours are already final.
        config.format = [wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureFormat::Rgba8Unorm].into_iter().find(|f| formats.contains(f)).unwrap_or(config.format.remove_srgb_suffix());
        config.present_mode = wgpu::PresentMode::Fifo;
        config.alpha_mode = wgpu::CompositeAlphaMode::Opaque;
        config.desired_maximum_frame_latency = 2;
        surface.configure(&device, &config);
        let gl = Gl::new(device, queue, config.format);
        let renderer = Renderer::new(&gl, RENDERER);
        let pages = PagePass::new(&gl);
        Ok(Gfx { renderer, pages, gl, surface, config, window })
    }

    /// The whole view in pixels (under the notch and the home bar too).
    fn size(&self) -> (u32, u32) {
        let s = self.window.outer_size();
        (s.width.max(1), s.height.max(1))
    }

    /// The part of the view the system keeps clear (notch, Dynamic Island, home indicator), in
    /// pixels: (top, bottom). Winit's inner size on iOS is the safe area.
    fn insets(&self) -> (f32, f32) {
        let full = self.window.outer_size();
        let safe = self.window.inner_size();
        let at: PhysicalPosition<i32> = self.window.inner_position().unwrap_or_default();
        let top = at.y.max(0) as f32;
        let bottom = (full.height as f32 - top - safe.height as f32).max(0.0);
        (top, bottom)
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
    state: AppState,
    db: MangaDb,
    gfx: Option<Gfx>,
    batch: Batch,
    dirty: bool,
    /// The finger being followed (a second finger is ignored for now).
    finger: Option<u64>,
    last_pos: (f32, f32),
    vel: Velocity,
    stepped: bool,
    clock0: Instant,
    scale_override: Option<f32>,
    dp_width: Option<f32>,
    dark_read: Option<Instant>,
    stats: FrameStats,
    script: VecDeque<Step>,
    next_step: Instant,
    drag: Option<Dragging>,
    end_at: Option<Instant>,
    #[cfg(feature = "samples")]
    covers_painted: bool,
}

impl App {
    // The one entrance for finger events. Real touches (`WindowEvent::Touch`) and the script's
    // made-up ones both come through these three.
    fn touch_down(&mut self, x: f32, y: f32) {
        self.vel.clear();
        self.vel.add(now_ms(), x, y);
        self.last_pos = (x, y);
        self.state.on_touch(0, x, y, now_ms(), &self.db);
        self.dirty = true;
    }

    fn touch_move(&mut self, x: f32, y: f32) {
        self.vel.add(now_ms(), x, y);
        self.last_pos = (x, y);
        self.state.on_touch(1, x, y, now_ms(), &self.db);
        self.dirty = true;
    }

    fn touch_up(&mut self, x: f32, y: f32) {
        let now = now_ms();
        let (vx, vy) = self.vel.get(now);
        self.state.on_touch_up_with_vel(x, y, vx, vy, now, &self.db);
        self.state.hover = None;
        self.dirty = true;
    }

    fn touch_cancel(&mut self) {
        let (x, y) = self.last_pos;
        self.state.on_touch(3, x, y, now_ms(), &self.db);
        self.dirty = true;
    }

    fn touch_event(&mut self, t: winit::event::Touch) {
        let (x, y) = (t.location.x as f32, t.location.y as f32);
        match t.phase {
            TouchPhase::Started if self.finger.is_none() => {
                self.finger = Some(t.id);
                self.touch_down(x, y);
            }
            TouchPhase::Moved if self.finger == Some(t.id) => self.touch_move(x, y),
            TouchPhase::Ended if self.finger == Some(t.id) => {
                self.finger = None;
                self.touch_up(x, y);
            }
            TouchPhase::Cancelled if self.finger == Some(t.id) => {
                self.finger = None;
                self.touch_cancel();
            }
            _ => {}
        }
    }

    fn set_density(&mut self) {
        let Some(g) = self.gfx.as_ref() else { return };
        let d = match self.dp_width {
            Some(dp) => g.size().0 as f32 / dp,
            None => g.window.scale_factor() as f32 * self.scale_override.unwrap_or(1.0),
        };
        self.state.set_base_density(d.max(0.5));
        log::info!("density {d:.3} on a view of {:?} px", g.size());
        self.dirty = true;
    }

    fn read_look(&mut self) {
        if let Some(dark) = system_dark()
            && (dark != self.state.system_dark || self.dark_read.is_none())
        {
            self.state.on_system_look(dark, "en");
            self.dirty = true;
        }
        self.dark_read = Some(Instant::now());
    }

    fn draw(&mut self) {
        let started = Instant::now();
        let Some(g) = self.gfx.as_mut() else { return };
        let (w, h) = g.size();
        g.resize((w, h));
        let (top, bottom) = g.insets();
        self.state.top_ins = top;
        self.state.bot_ins = bottom;
        self.state.set_window_width(w as f32);
        self.state.height = h as f32;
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
        g.gl.begin_frame();
        #[cfg(feature = "samples")]
        if !self.covers_painted {
            paint_sample_covers(&g.gl, &mut g.renderer, &self.state);
            self.covers_painted = true;
        }
        draw_ui::draw_app(&g.gl, &mut g.renderer, &mut g.pages, &mut self.batch, &mut self.state);
        let view = frame.texture.create_view(&Default::default());
        g.gl.finish(&view, (w, h));
        let _ = g.pages.hdr_shown();
        g.gl.queue.present(frame);
        self.dirty = g.renderer.wants_redraw();
        self.stats.record(started, started.elapsed());
    }

    /// The screen-fraction point as pixels of the whole view.
    fn at(&self, fx: f32, fy: f32) -> (f32, f32) {
        let (w, h) = self.gfx.as_ref().map_or((1, 1), |g| g.size());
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
        }
        if self.script.is_empty() && self.drag.is_none() {
            // Let the last step's drawing finish before saying so.
            self.end_at = Some(Instant::now() + Duration::from_millis(1200));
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

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        match Gfx::new(el) {
            Ok(g) => {
                self.gfx = Some(g);
                self.set_density();
                self.read_look();
                self.clock0 = Instant::now();
                self.dirty = true;
            }
            Err(e) => {
                log::error!("Holo Manga couldn't open its window: {e}");
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) => {
                self.set_density();
                self.dirty = true;
            }
            WindowEvent::ScaleFactorChanged { .. } => self.set_density(),
            WindowEvent::RedrawRequested => {
                self.draw();
                self.stepped = false;
            }
            WindowEvent::Touch(t) => self.touch_event(t),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = now_ms();
        self.state.clock_ms = now;
        // Winit gives iOS no word of the dark switch: look again once a second.
        if self.dark_read.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.read_look();
        }
        if self.gfx.is_some() {
            self.run_script();
            if self.end_at.is_some_and(|t| Instant::now() >= t) {
                if self.stats.on {
                    self.stats.report();
                }
                eprintln!("END script finished");
                self.end_at = None;
            }
        }
        if self.state.pending_center_tap.is_some() {
            self.state.tick_taps(now);
            self.dirty = true;
        }
        if self.state.needs_scroll_frame() && !self.stepped {
            self.state.step_scroll_locked(self.clock0.elapsed().as_nanos() as i64);
            self.stepped = true;
            self.dirty = true;
        }
        if self.state.tick_indicator(now) {
            self.dirty = true;
        }
        // Requests the app made of the host (covers to fetch, bar colours, ...): nothing on iOS
        // answers them yet.
        let _ = self.state.take_cmds();
        let animating = self.state.spinner_drawn || self.state.pending_center_tap.is_some() || self.state.active_toast().is_some();
        if (self.dirty || animating)
            && let Some(g) = self.gfx.as_ref()
        {
            g.window.request_redraw();
        }
        let moving = animating || self.state.needs_scroll_frame() || self.drag.is_some() || !self.script.is_empty() || self.end_at.is_some();
        el.set_control_flow(if moving { ControlFlow::Poll } else { ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(500)) });
    }
}

pub fn run() {
    let _ = log::set_logger(&Logger).map(|_| log::set_max_level(log::LevelFilter::Info));
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().find_map(|a| a.strip_prefix(name)).map(str::to_string);
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);

    #[cfg(feature = "samples")]
    let (db, mut state) = {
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
        (db, st)
    };
    #[cfg(not(feature = "samples"))]
    let (db, mut state) = {
        let db = MangaDb::open(&dir.join("manga.db")).unwrap_or_else(|e| {
            eprintln!("Holo Manga couldn't open its library ({e}); nothing will be saved this time");
            MangaDb::open_in_memory().expect("a library in memory")
        });
        let mut st = AppState::new(3.0);
        st.load_from_db(&db);
        st.show_setup_if_needed();
        (db, st)
    };
    state.screen = Screen::Main(MainTab::Library);
    state.cmds.clear();

    let event_loop = match EventLoop::new() {
        Ok(el) => el,
        Err(e) => {
            eprintln!("Holo Manga couldn't start its window system: {e}");
            std::process::exit(1);
        }
    };
    let mut app = App {
        state,
        db,
        gfx: None,
        batch: Batch::new(),
        dirty: true,
        finger: None,
        last_pos: (0.0, 0.0),
        vel: Velocity::default(),
        stepped: false,
        clock0: Instant::now(),
        scale_override: arg("--scale=").and_then(|s| s.parse().ok()),
        dp_width: arg("--dp-width=").and_then(|s| s.parse().ok()),
        dark_read: None,
        stats: FrameStats { measuring: false, on: args.iter().any(|a| a == "--frame-log"), window_start: None, last_start: None, work_ms: Vec::new(), gap_ms: Vec::new() },
        script: arg("--script=").map(|s| parse_script(&s).into()).unwrap_or_default(),
        next_step: Instant::now() + Duration::from_millis(1500),
        drag: None,
        end_at: None,
        #[cfg(feature = "samples")]
        covers_painted: false,
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("Holo Manga stopped: {e}");
    }
}
