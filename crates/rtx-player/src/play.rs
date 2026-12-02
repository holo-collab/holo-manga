//! The app's video player, with mpv's engine inside. On any graphics card mpv draws each
//! frame straight into the window. With an RTX card and NVIDIA's libraries, mpv draws
//! at the video's own size instead, RTX Video Super Resolution enlarges it on the card to
//! the window's size, and RTX Video Frame Generation can add frames between. It takes
//! mpv's own command line, so the app starts it the way it starts mpv.

use crate::cuda::{Cuda, DevPtr, Resource};
use crate::mpv::{Event, Kind, Mpv, Value};
use crate::vfx::{Effect, NVCV_CHUNKY, NVCV_RGBA, NVCV_U8, NvCVImage, Vfx};
use glow::HasContext;
use glutin::config::{ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext};
use glutin::display::{Display, GetGlDisplay, GlDisplay};
use glutin::surface::{GlSurface, Surface, SwapInterval, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use raw_window_handle::HasWindowHandle;
use std::ffi::{CStr, c_char, c_void};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

/// What the command line asks for.
#[derive(Debug, Default, PartialEq)]
pub struct Options {
    /// mpv options, in order.
    pub set: Vec<(String, String)>,
    /// List options changed after mpv starts: (option, how, value), e.g. ("vf", "append", ..).
    pub lists: Vec<(String, String, String)>,
    pub files: Vec<String>,
    /// Where NVIDIA's libraries are (`--rtx-libs=`); none plays without RTX.
    pub libs: Option<PathBuf>,
    /// mpv's library to use instead of the system's (`--holo-mpv=`).
    pub mpv_lib: Option<PathBuf>,
    /// RTX Video Super Resolution's quality, 0-4 (`--rtx-quality=`).
    pub quality: u32,
    /// Frames shown for each frame of the video, 2-5, made by RTX Video Frame Generation;
    /// 0 for none (`--rtx-frames=`).
    pub frames: u32,
}

const LIST_ACTIONS: [&str; 8] = ["append", "add", "pre", "set", "clr", "remove", "del", "toggle"];

/// Reads mpv's command line: `--name=value`, `--name`, `--no-name`, list suffixes such as
/// `--vf-append=`, and file names. Our own options start with `--rtx-`.
pub fn parse(args: &[String]) -> Options {
    let mut o = Options { quality: 4, ..Default::default() };
    let mut only_files = false;
    for a in args {
        let Some(opt) = a.strip_prefix("--").filter(|_| !only_files) else {
            o.files.push(a.clone());
            continue;
        };
        if opt.is_empty() {
            only_files = true;
            continue;
        }
        let (name, value) = match opt.split_once('=') {
            Some((n, v)) => (n.to_string(), v.to_string()),
            None => match opt.strip_prefix("no-") {
                Some(n) => (n.to_string(), "no".to_string()),
                None => (opt.to_string(), "yes".to_string()),
            },
        };
        match name.as_str() {
            "rtx-libs" => o.libs = Some(PathBuf::from(value)),
            "holo-mpv" => o.mpv_lib = Some(PathBuf::from(value)),
            "rtx-quality" => o.quality = value.parse().unwrap_or(4).min(4),
            "rtx-frames" => o.frames = value.parse().ok().filter(|n| (2..=5).contains(n)).unwrap_or(0),
            _ => match name.rsplit_once('-').filter(|(_, how)| LIST_ACTIONS.contains(how)) {
                Some((base, how)) => o.lists.push((base.to_string(), how.to_string(), value)),
                None => o.set.push((name, value)),
            },
        }
    }
    o
}

/// The size to enlarge a `vw` x `vh` video to for a `ww` x `wh` window: the largest that
/// fits, at most four times, even sides. None when the video already fills the window.
pub fn upscale_size(vw: u32, vh: u32, ww: u32, wh: u32) -> Option<(u32, u32)> {
    if vw == 0 || vh == 0 {
        return None;
    }
    let s = (ww as f64 / vw as f64).min(wh as f64 / vh as f64).min(4.0);
    if s <= 1.0 {
        return None;
    }
    let even = |x: f64| ((x.round() as u32) & !1).max(2);
    Some((even(vw as f64 * s), even(vh as f64 * s)))
}

/// Where a `w` x `h` picture goes in a `ww` x `wh` window, kept in shape and centred:
/// (x, y, width, height).
pub fn letterbox(w: u32, h: u32, ww: u32, wh: u32) -> (i32, i32, i32, i32) {
    if w == 0 || h == 0 {
        return (0, 0, ww as i32, wh as i32);
    }
    let s = (ww as f64 / w as f64).min(wh as f64 / h as f64);
    let (dw, dh) = ((w as f64 * s).round() as i32, (h as f64 * s).round() as i32);
    ((ww as i32 - dw) / 2, (wh as i32 - dh) / 2, dw, dh)
}

/// mpv's name for a key press, such as "SPACE", "Ctrl+s" or "Shift+LEFT".
pub fn key_name(key: &Key, mods: ModifiersState) -> Option<String> {
    let (base, typed) = match key {
        Key::Character(c) => (
            match c.as_str() {
                " " => "SPACE".to_string(),
                "#" => "SHARP".to_string(),
                s => s.to_string(),
            },
            true,
        ),
        Key::Named(n) => (
            match n {
                NamedKey::Space => "SPACE",
                NamedKey::Enter => "ENTER",
                NamedKey::Escape => "ESC",
                NamedKey::Tab => "TAB",
                NamedKey::Backspace => "BS",
                NamedKey::Delete => "DEL",
                NamedKey::Insert => "INS",
                NamedKey::Home => "HOME",
                NamedKey::End => "END",
                NamedKey::PageUp => "PGUP",
                NamedKey::PageDown => "PGDWN",
                NamedKey::ArrowLeft => "LEFT",
                NamedKey::ArrowRight => "RIGHT",
                NamedKey::ArrowUp => "UP",
                NamedKey::ArrowDown => "DOWN",
                NamedKey::MediaPlayPause => "PLAYPAUSE",
                NamedKey::MediaStop => "STOP",
                NamedKey::MediaTrackNext => "NEXT",
                NamedKey::MediaTrackPrevious => "PREV",
                NamedKey::AudioVolumeUp => "VOLUME_UP",
                NamedKey::AudioVolumeDown => "VOLUME_DOWN",
                NamedKey::AudioVolumeMute => "MUTE",
                NamedKey::F1 => "F1",
                NamedKey::F2 => "F2",
                NamedKey::F3 => "F3",
                NamedKey::F4 => "F4",
                NamedKey::F5 => "F5",
                NamedKey::F6 => "F6",
                NamedKey::F7 => "F7",
                NamedKey::F8 => "F8",
                NamedKey::F9 => "F9",
                NamedKey::F10 => "F10",
                NamedKey::F11 => "F11",
                NamedKey::F12 => "F12",
                _ => return None,
            }
            .to_string(),
            false,
        ),
        _ => return None,
    };
    let mut name = String::new();
    if mods.control_key() {
        name.push_str("Ctrl+");
    }
    if mods.alt_key() {
        name.push_str("Alt+");
    }
    if mods.super_key() {
        name.push_str("Meta+");
    }
    // A typed character already carries Shift (A, ?, ...); named keys need it spelled out.
    if mods.shift_key() && (!typed || base == "SPACE") {
        name.push_str("Shift+");
    }
    name.push_str(&base);
    Some(name)
}

/// mpv's command to let go of every key held: `keyup` with an empty name. Without the
/// name, mpv crashes.
const RELEASE_ALL_KEYS: [&str; 2] = ["keyup", ""];

#[derive(Debug)]
enum Wake {
    Events,
    Frame,
}

/// A texture with a framebuffer around it, shared with CUDA.
struct Target {
    tex: glow::Texture,
    fbo: glow::Framebuffer,
    w: u32,
    h: u32,
    shared: Resource,
}

struct Upscaler {
    effect: Effect,
    input: DevPtr,
    output: DevPtr,
    _images: Box<[NvCVImage; 2]>,
    big: Target,
}

/// RTX Video Frame Generation at the video's own size: the frame before, the frame now,
/// and the one made between them.
struct FrameGen {
    effect: Effect,
    prev: DevPtr,
    cur: DevPtr,
    mid: DevPtr,
    _images: Box<[NvCVImage; 3]>,
    w: u32,
    h: u32,
    have_prev: bool,
}

struct Gfx {
    window: Arc<Window>,
    surface: Surface<WindowSurface>,
    ctx: PossiblyCurrentContext,
    display: Box<Display>,
    gl: glow::Context,
    small: Option<Target>,
    up: Option<Upscaler>,
}

struct Stats {
    frames: u64,
    generated: u64,
    generate_time: Duration,
    upscaled: u64,
    upscale_time: Duration,
    dropped: i64,
    late: i64,
    timed: bool,
    dump: Option<PathBuf>,
}

/// The NVIDIA side: the card's CUDA and the video effects.
struct Rtx {
    cuda: Cuda,
    vfx: Arc<Vfx>,
}

impl Rtx {
    fn open(libs: &std::path::Path) -> Result<Rtx, String> {
        // The effects first: a missing folder shouldn't wake the card.
        let vfx = Arc::new(Vfx::open(libs)?);
        Ok(Rtx { cuda: Cuda::new()?, vfx })
    }
}

struct App {
    opts: Options,
    mpv: Mpv,
    /// None plays without RTX: mpv draws straight into the window.
    rtx: Option<Rtx>,
    proxy: EventLoopProxy<Wake>,
    gfx: Option<Gfx>,
    frames: Option<FrameGen>,
    video: (u32, u32),
    /// The video's frames a second, and the playback speed.
    fps: f64,
    speed: f64,
    paused: bool,
    /// Frames shown for each video frame right now: the setting, less what the screen or
    /// the card can't keep up with.
    live_frames: u32,
    /// Video frames in a row whose in-betweens ran late.
    late_streak: u32,
    fullscreen: bool,
    resized_at: Instant,
    mods: ModifiersState,
    held: Vec<(PhysicalKey, String)>,
    cursor: (f64, f64),
    moved_at: Instant,
    cursor_hidden: bool,
    scroll: f64,
    stats: Stats,
    error: Option<String>,
    done: bool,
}

unsafe extern "C" fn get_proc(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    let d = unsafe { &*(ctx as *const Display) };
    d.get_proc_address(unsafe { CStr::from_ptr(name) }) as *mut c_void
}

impl Gfx {
    fn target(&self, cuda: &Cuda, w: u32, h: u32, write: bool) -> Result<Target, String> {
        let gl = &self.gl;
        unsafe {
            let tex = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.bind_texture(glow::TEXTURE_2D, None);
            let fbo = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            let shared = cuda.register_texture(tex.0.get(), write)?;
            Ok(Target { tex, fbo, w, h, shared })
        }
    }

    fn drop_target(&self, cuda: &Cuda, t: Target) {
        cuda.unregister(t.shared);
        unsafe {
            self.gl.delete_framebuffer(t.fbo);
            self.gl.delete_texture(t.tex);
        }
    }

    fn size(&self) -> (u32, u32) {
        let s = self.window.inner_size();
        (s.width.max(1), s.height.max(1))
    }

    /// Reads a framebuffer back as a PPM picture, top row first.
    fn dump(&self, fbo: Option<glow::Framebuffer>, w: u32, h: u32, to: &std::path::Path) {
        let mut px = vec![0u8; (w * h * 4) as usize];
        unsafe {
            self.gl.bind_framebuffer(glow::READ_FRAMEBUFFER, fbo);
            self.gl.read_pixels(0, 0, w as i32, h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
        }
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for row in (0..h as usize).rev() {
            for p in px[row * w as usize * 4..(row + 1) * w as usize * 4].chunks(4) {
                out.extend_from_slice(&p[..3]);
            }
        }
        let _ = std::fs::write(to, out);
    }
}

impl App {
    fn open_window(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let attrs = Window::default_attributes().with_title("Holo").with_inner_size(PhysicalSize::new(1280, 720));
        let template = ConfigTemplateBuilder::new();
        let (window, config) = DisplayBuilder::new()
            .with_window_attributes(Some(attrs))
            .build(el, template, |configs| configs.min_by_key(|c| c.num_samples()).unwrap())
            .map_err(|e| format!("no OpenGL window: {e}"))?;
        let window = Arc::new(window.ok_or("no window")?);
        let display = Box::new(config.display());
        let handle = window.window_handle().map_err(|e| e.to_string())?.as_raw();
        let attrs = ContextAttributesBuilder::new().build(Some(handle));
        let ctx = unsafe { display.create_context(&config, &attrs) }.map_err(|e| format!("no OpenGL: {e}"))?;
        let surface_attrs = window.build_surface_attributes(Default::default()).map_err(|e| e.to_string())?;
        let surface = unsafe { display.create_window_surface(&config, &surface_attrs) }.map_err(|e| e.to_string())?;
        let ctx = ctx.make_current(&surface).map_err(|e| e.to_string())?;
        // No waiting in the swap: mpv already holds each frame until its moment.
        let _ = surface.set_swap_interval(&ctx, SwapInterval::DontWait);
        let gl = unsafe { glow::Context::from_loader_function_cstr(|s| display.get_proc_address(s)) };
        let renderer = unsafe { gl.get_parameter_string(glow::RENDERER) };
        if self.rtx.is_some() && !renderer.contains("NVIDIA") {
            eprintln!("the window is drawn by {renderer}, not the NVIDIA card, so this plays without RTX");
            self.rtx = None;
        }
        let gfx = Gfx { window, surface, ctx, display, gl, small: None, up: None };
        let proxy = self.proxy.clone();
        let ctx_ptr = &*gfx.display as *const Display as *mut c_void;
        self.mpv.start_drawing(get_proc, ctx_ptr, move || {
            let _ = proxy.send_event(Wake::Frame);
        })?;
        self.gfx = Some(gfx);
        for f in self.opts.files.clone() {
            self.mpv.command(&["loadfile", &f, "append-play"])?;
        }
        Ok(())
    }

    /// Makes the textures match the video and window sizes.
    fn fit(&mut self, settled: bool) -> Result<(), String> {
        let (Some(g), Some(rtx)) = (&mut self.gfx, &self.rtx) else { return Ok(()) };
        let (cuda, vfx) = (&rtx.cuda, &rtx.vfx);
        let (vw, vh) = self.video;
        if g.small.as_ref().is_some_and(|t| (t.w, t.h) != (vw, vh)) {
            let t = g.small.take().unwrap();
            g.drop_target(cuda, t);
        }
        if g.small.is_none() && vw > 0 {
            g.small = Some(g.target(cuda, vw, vh, false)?);
        }
        let want_frames = self.opts.frames >= 2 && vfx.can_generate_frames() && vw > 0;
        if self.frames.as_ref().is_some_and(|f| !want_frames || (f.w, f.h) != (vw, vh)) {
            let f = self.frames.take().unwrap();
            for p in [f.prev, f.cur, f.mid] {
                cuda.free(p);
            }
        }
        if want_frames && self.frames.is_none() {
            match make_frames(cuda, vfx, vw, vh) {
                Ok(f) => self.frames = Some(f),
                Err(e) => {
                    // NVIDIA's library refuses some RTX cards; the video plays on, enlarged.
                    eprintln!("NVIDIA's frame generation won't run on this card ({e}), so this plays without the extra frames");
                    self.opts.frames = 0;
                }
            }
        }
        let (ww, wh) = g.size();
        let want = upscale_size(vw, vh, ww, wh);
        let have = g.up.as_ref().map(|u| (u.big.w, u.big.h));
        if want == have || (!settled && have.is_some() && want.is_some()) {
            return Ok(());
        }
        if let Some(u) = g.up.take() {
            cuda.free(u.input);
            cuda.free(u.output);
            g.drop_target(cuda, u.big);
        }
        let Some((ow, oh)) = want else { return Ok(()) };
        let effect = Effect::new(vfx, "VideoSuperRes")?;
        effect.set_u32("QualityLevel", self.opts.quality)?;
        let input = cuda.alloc((vw * vh * 4) as usize)?;
        let output = cuda.alloc((ow * oh * 4) as usize)?;
        let mut images = Box::new([
            vfx.image(vw, vh, (vw * 4) as i32, input, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
            vfx.image(ow, oh, (ow * 4) as i32, output, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
        ]);
        effect.set_image("SrcImage0", &mut images[0])?;
        effect.set_image("DstImage0", &mut images[1])?;
        effect.load()?;
        let big = g.target(cuda, ow, oh, true)?;
        g.up = Some(Upscaler { effect, input, output, _images: images, big });
        Ok(())
    }

    /// Draws mpv's new frame, makes the frames between it and the one before, and shows
    /// each in turn, enlarged.
    fn render(&mut self) -> Result<(), String> {
        let Some(g) = &self.gfx else { return Ok(()) };
        let Some(small) = &g.small else {
            let (ww, wh) = g.size();
            self.mpv.draw(0, ww as i32, wh as i32)?;
            self.stats.frames += 1;
            return self.present();
        };
        let cuda = &self.rtx.as_ref().ok_or("no RTX")?.cuda;
        let fresh = self.mpv.next_is_new();
        self.mpv.draw(small.fbo.0.get(), small.w as i32, small.h as i32)?;
        self.stats.frames += 1;
        let t = Instant::now();
        if self.frames.is_none() {
            if let Some(u) = &g.up {
                let mut both = [small.shared, u.big.shared];
                cuda.map(&mut both)?;
                let run = (|| {
                    let a = cuda.array(small.shared)?;
                    cuda.texture_to_memory(a, u.input, (small.w * 4) as usize, (small.w * 4) as usize, small.h as usize)?;
                    u.effect.run()?;
                    let b = cuda.array(u.big.shared)?;
                    cuda.memory_to_texture(u.output, (u.big.w * 4) as usize, b, (u.big.w * 4) as usize, u.big.h as usize)
                })();
                cuda.unmap(&mut both)?;
                run?;
                self.timed(t)?;
            }
            self.dump();
            return self.present();
        }
        let f = self.frames.as_ref().unwrap();
        self.grab(f.cur)?;
        let period = if self.fps > 0.0 { 1.0 / (self.fps * self.speed.max(0.01)) } else { 0.0 };
        let mut made = 0;
        if fresh && f.have_prev && !self.paused && period > 0.0 {
            // The frames between are shown first and this one after them, so the picture
            // runs a fraction of a frame behind the sound.
            let n = frames_for(self.live_frames, self.fps * self.speed, self.refresh());
            let step = Duration::from_secs_f64(period / n as f64);
            for k in 1..n {
                let g0 = Instant::now();
                f.effect.set_f32("Timestep", k as f32 / n as f32)?;
                f.effect.run()?;
                self.show(f.mid)?;
                self.stats.generate_time += g0.elapsed();
                if k == 1 {
                    self.dump_target("rtx-between.ppm");
                }
                wait_until(t + step * (k - 1));
                self.present()?;
                made += 1;
            }
            wait_until(t + step * (n - 1));
            // Running late three frames in a row: one fewer in-between from now on.
            self.late_streak = if t.elapsed().as_secs_f64() > period * 0.95 { self.late_streak + 1 } else { 0 };
            if self.late_streak >= 3 && self.live_frames > 2 {
                self.live_frames -= 1;
                self.late_streak = 0;
                eprintln!("the card can't keep up: {} frames for each video frame now", self.live_frames);
            }
        }
        self.show(f.cur)?;
        self.dump_target("rtx-after.ppm");
        if fresh {
            cuda.copy(f.prev, f.cur, (f.w * f.h * 4) as usize)?;
        }
        let f = self.frames.as_mut().unwrap();
        if fresh {
            f.have_prev = true;
        }
        self.stats.generated += made;
        self.dump();
        self.present()
    }

    /// The screen's pictures a second, if known.
    fn refresh(&self) -> Option<f64> {
        let g = self.gfx.as_ref()?;
        let mhz = g.window.current_monitor()?.refresh_rate_millihertz()?;
        Some(mhz as f64 / 1000.0)
    }

    /// Counts an enlarged frame, waiting for the card when timing.
    fn timed(&mut self, since: Instant) -> Result<(), String> {
        if self.stats.timed
            && let Some(r) = &self.rtx
        {
            r.cuda.synchronize()?;
        }
        self.stats.upscaled += 1;
        self.stats.upscale_time += since.elapsed();
        Ok(())
    }

    /// Copies mpv's frame into card memory.
    fn grab(&self, to: DevPtr) -> Result<(), String> {
        let small = self.gfx.as_ref().and_then(|g| g.small.as_ref()).ok_or("no frame")?;
        let cuda = &self.rtx.as_ref().ok_or("no RTX")?.cuda;
        let mut r = [small.shared];
        cuda.map(&mut r)?;
        let run = cuda.array(small.shared).and_then(|a| cuda.texture_to_memory(a, to, (small.w * 4) as usize, (small.w * 4) as usize, small.h as usize));
        cuda.unmap(&mut r)?;
        run
    }

    /// Puts a frame from card memory where `present` shows it, enlarged if the window is bigger.
    fn show(&self, from: DevPtr) -> Result<(), String> {
        let g = self.gfx.as_ref().ok_or("no window")?;
        let small = g.small.as_ref().ok_or("no frame")?;
        let cuda = &self.rtx.as_ref().ok_or("no RTX")?.cuda;
        let (target, source) = match &g.up {
            Some(u) => {
                cuda.copy(u.input, from, (small.w * small.h * 4) as usize)?;
                u.effect.run()?;
                (&u.big, u.output)
            }
            None => (small, from),
        };
        let mut r = [target.shared];
        cuda.map(&mut r)?;
        let run = cuda.array(target.shared).and_then(|a| cuda.memory_to_texture(source, (target.w * 4) as usize, a, (target.w * 4) as usize, target.h as usize));
        cuda.unmap(&mut r)?;
        run
    }

    /// Saves what the window shows next, at the 120th video frame and the one before it.
    fn dump_target(&self, name: &str) {
        let (Some(dir), Some(g)) = (&self.stats.dump, &self.gfx) else { return };
        if !(119..=120).contains(&self.stats.frames) {
            return;
        }
        let name = format!("{}-{name}", self.stats.frames);
        match (&g.up, &g.small) {
            (Some(u), _) => g.dump(Some(u.big.fbo), u.big.w, u.big.h, &dir.join(name)),
            (None, Some(s)) => g.dump(Some(s.fbo), s.w, s.h, &dir.join(name)),
            _ => {}
        }
    }

    /// Saves the 120th frame before and after enlarging, for checking by eye.
    fn dump(&self) {
        let (Some(dir), Some(g)) = (&self.stats.dump, &self.gfx) else { return };
        if self.stats.frames != 120 {
            return;
        }
        if let Some(small) = &g.small {
            g.dump(Some(small.fbo), small.w, small.h, &dir.join("mpv-frame.ppm"));
        }
        if let Some(u) = &g.up {
            g.dump(Some(u.big.fbo), u.big.w, u.big.h, &dir.join("rtx-frame.ppm"));
        }
    }

    /// Puts the latest picture in the window.
    fn present(&self) -> Result<(), String> {
        let Some(g) = &self.gfx else { return Ok(()) };
        let (ww, wh) = g.size();
        let source = match (&g.up, &g.small) {
            (Some(u), _) => Some(&u.big),
            (None, Some(s)) => Some(s),
            _ => None,
        };
        if let Some(src) = source {
            let (x, y, w, h) = letterbox(src.w, src.h, ww, wh);
            unsafe {
                g.gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, None);
                g.gl.viewport(0, 0, ww as i32, wh as i32);
                g.gl.clear_color(0.0, 0.0, 0.0, 1.0);
                g.gl.clear(glow::COLOR_BUFFER_BIT);
                g.gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(src.fbo));
                g.gl.blit_framebuffer(0, 0, src.w as i32, src.h as i32, x, y, x + w, y + h, glow::COLOR_BUFFER_BIT, glow::LINEAR);
                g.gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
            }
        }
        g.window.pre_present_notify();
        g.surface.swap_buffers(&g.ctx).map_err(|e| e.to_string())?;
        self.mpv.swapped();
        Ok(())
    }

    fn events(&mut self, el: &ActiveEventLoop) {
        while let Some(e) = self.mpv.next_event() {
            match e {
                Event::Shutdown => {
                    self.done = true;
                    el.exit();
                }
                Event::Property(name, v) => match (name.as_str(), v) {
                    ("dwidth", Value::Int(w)) => self.video.0 = w as u32,
                    ("dheight", Value::Int(h)) => self.video.1 = h as u32,
                    ("dwidth" | "dheight", Value::None) => self.video = (0, 0),
                    ("fullscreen", Value::Flag(f)) => {
                        self.fullscreen = f;
                        if let Some(g) = &self.gfx {
                            g.window.set_fullscreen(f.then_some(Fullscreen::Borderless(None)));
                        }
                    }
                    ("frame-drop-count", Value::Int(n)) => self.stats.dropped = n,
                    ("container-fps", Value::Double(f)) if f > 0.0 => self.fps = f,
                    ("estimated-vf-fps", Value::Double(f)) if self.fps <= 0.0 => self.fps = f,
                    ("speed", Value::Double(s)) => self.speed = s,
                    ("pause", Value::Flag(p)) => self.paused = p,
                    ("vo-delayed-frame-count", Value::Int(n)) => self.stats.late = n,
                    ("media-title", Value::Str(t)) => {
                        if let Some(g) = &self.gfx {
                            g.window.set_title(&t);
                        }
                    }
                    _ => {}
                },
                Event::Seek => {
                    if let Some(f) = &mut self.frames {
                        f.have_prev = false;
                    }
                }
                Event::Other => {}
            }
        }
        if let Err(e) = self.fit(true) {
            self.fail(el, e);
        }
        if let Some(g) = &self.gfx {
            g.window.request_redraw();
        }
    }

    fn fail(&mut self, el: &ActiveEventLoop, e: String) {
        self.error = Some(e);
        let _ = self.mpv.command(&["quit"]);
        el.exit();
    }

    /// Where a window position lands on mpv's frame (its on-screen controls live there).
    fn to_frame(&self, x: f64, y: f64) -> (i32, i32) {
        let Some(g) = self.gfx.as_ref().filter(|g| g.small.is_some()) else { return (x as i32, y as i32) };
        let (ww, wh) = g.size();
        let (vw, vh) = if self.video.0 > 0 { self.video } else { (ww, wh) };
        let (bx, by, bw, bh) = letterbox(vw, vh, ww, wh);
        (((x - bx as f64) * vw as f64 / bw.max(1) as f64) as i32, ((y - by as f64) * vh as f64 / bh.max(1) as f64) as i32)
    }

    fn show_cursor(&mut self) {
        self.moved_at = Instant::now();
        if self.cursor_hidden
            && let Some(g) = &self.gfx
        {
            g.window.set_cursor_visible(true);
            self.cursor_hidden = false;
        }
    }
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_none()
            && let Err(e) = self.open_window(el)
        {
            self.fail(el, e);
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, w: Wake) {
        match w {
            Wake::Events => self.events(el),
            Wake::Frame => {
                // Drawn straight away: mpv times the frames itself, and waiting for the
                // desktop to ask for a picture stalls when the window is covered.
                let r = (|| {
                    if self.mpv.frame_waiting() {
                        self.render()?;
                    }
                    Ok::<(), String>(())
                })();
                if let Err(e) = r {
                    self.fail(el, e);
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        match e {
            WindowEvent::CloseRequested => {
                let _ = self.mpv.command(&["quit"]);
            }
            WindowEvent::Resized(_) => {
                self.resized_at = Instant::now();
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                // Without RTX, mpv draws at the window's size, so a new size needs a new drawing.
                let r = if self.rtx.is_some() { self.present() } else { self.render() };
                if let Err(e) = r {
                    self.fail(el, e);
                }
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::Focused(false) => {
                let _ = self.mpv.command(&RELEASE_ALL_KEYS);
                self.held.clear();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    if event.repeat {
                        return;
                    }
                    if let Some(name) = key_name(&event.logical_key, self.mods) {
                        let _ = self.mpv.command(&["keydown", &name]);
                        self.held.push((event.physical_key, name));
                    }
                } else if let Some(i) = self.held.iter().position(|(k, _)| *k == event.physical_key) {
                    let (_, name) = self.held.remove(i);
                    let _ = self.mpv.command(&["keyup", &name]);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x, position.y);
                let (x, y) = self.to_frame(position.x, position.y);
                let _ = self.mpv.command(&["mouse", &x.to_string(), &y.to_string()]);
                self.show_cursor();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let name = match button {
                    MouseButton::Left => "MBTN_LEFT",
                    MouseButton::Right => "MBTN_RIGHT",
                    MouseButton::Middle => "MBTN_MID",
                    MouseButton::Back => "MBTN_BACK",
                    MouseButton::Forward => "MBTN_FORWARD",
                    _ => return,
                };
                let (x, y) = self.to_frame(self.cursor.0, self.cursor.1);
                let _ = self.mpv.command(&["mouse", &x.to_string(), &y.to_string()]);
                let _ = self.mpv.command(&[if state == ElementState::Pressed { "keydown" } else { "keyup" }, name]);
                self.show_cursor();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y / 50.0,
                };
                self.scroll += lines;
                while self.scroll.abs() >= 1.0 {
                    let up = self.scroll > 0.0;
                    let _ = self.mpv.command(&["keypress", if up { "WHEEL_UP" } else { "WHEEL_DOWN" }]);
                    self.scroll -= if up { 1.0 } else { -1.0 };
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let mut next = None;
        // Window resizes settle before the upscaler is rebuilt for the new size.
        let settle = self.resized_at + Duration::from_millis(300);
        if let Some(g) = self.gfx.as_ref().filter(|_| self.rtx.is_some()) {
            let (ww, wh) = g.size();
            let want = upscale_size(self.video.0, self.video.1, ww, wh);
            if want != g.up.as_ref().map(|u| (u.big.w, u.big.h)) {
                if Instant::now() >= settle {
                    if let Err(e) = self.fit(true) {
                        return self.fail(el, e);
                    }
                    if let Some(g) = &self.gfx {
                        g.window.request_redraw();
                    }
                } else {
                    next = Some(settle);
                }
            }
        }
        let hide = self.moved_at + Duration::from_secs(1);
        if !self.cursor_hidden {
            if Instant::now() >= hide {
                if let Some(g) = &self.gfx {
                    g.window.set_cursor_visible(false);
                }
                self.cursor_hidden = true;
            } else {
                next = Some(next.map_or(hide, |n: Instant| n.min(hide)));
            }
        }
        el.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        let (frames, gfx) = (self.frames.take(), self.gfx.take());
        if gfx.is_some() {
            self.mpv.stop_drawing();
        }
        let Some(r) = &self.rtx else { return };
        if let Some(f) = frames {
            for p in [f.prev, f.cur, f.mid] {
                r.cuda.free(p);
            }
        }
        if let Some(g) = gfx {
            if let Some(u) = g.up {
                r.cuda.free(u.input);
                r.cuda.free(u.output);
                r.cuda.unregister(u.big.shared);
            }
            if let Some(s) = g.small {
                r.cuda.unregister(s.shared);
            }
        }
    }
}

/// RTX Video Frame Generation for `w` x `h` frames, with its card memory; none is kept if
/// it can't be made.
fn make_frames(cuda: &Cuda, vfx: &Arc<Vfx>, w: u32, h: u32) -> Result<FrameGen, String> {
    let bytes = (w * h * 4) as usize;
    let mut mem = vec![];
    let made = (|| {
        for _ in 0..3 {
            mem.push(cuda.alloc(bytes)?);
        }
        let (prev, cur, mid) = (mem[0], mem[1], mem[2]);
        let effect = Effect::new(vfx, "VideoFrameGeneration")?;
        effect.set_u32("InputWidth", w)?;
        effect.set_u32("InputHeight", h)?;
        effect.set_u32("Mode", 1)?;
        effect.set_u32("AutomaticShotChangeDetectionEnabled", 1)?;
        let pitch = (w * 4) as i32;
        let mut images = Box::new([
            vfx.image(w, h, pitch, prev, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
            vfx.image(w, h, pitch, cur, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
            vfx.image(w, h, pitch, mid, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
        ]);
        effect.set_image("SrcImage0", &mut images[0])?;
        effect.set_image("SrcImage1", &mut images[1])?;
        effect.set_image("DstImage0", &mut images[2])?;
        effect.load()?;
        // Made at a chosen moment between the two frames, not a fixed share.
        effect.set_u32("FrameMultiplier", 0)?;
        Ok(FrameGen { effect, prev, cur, mid, _images: images, w, h, have_prev: false })
    })();
    if made.is_err() {
        for p in mem {
            cuda.free(p);
        }
    }
    made
}

/// How many frames to show for each video frame: the wanted number, but no more than the
/// screen shows in that time.
pub fn frames_for(wanted: u32, fps: f64, refresh: Option<f64>) -> u32 {
    match refresh {
        Some(r) if fps > 0.0 && r > 0.0 => wanted.min(((r * 1.05) / fps).floor() as u32).max(1),
        _ => wanted,
    }
}

fn wait_until(t: Instant) {
    let now = Instant::now();
    if t > now {
        std::thread::sleep(t - now);
    }
}

/// Points OpenGL at the NVIDIA card on computers with two graphics chips.
#[cfg(target_os = "linux")]
fn prefer_nvidia() {
    let set = |k: &str, v: &str| {
        if std::env::var_os(k).is_none() {
            // SAFETY: called first thing, before any other thread exists.
            unsafe { std::env::set_var(k, v) };
        }
    };
    set("__NV_PRIME_RENDER_OFFLOAD", "1");
    set("__GLX_VENDOR_LIBRARY_NAME", "nvidia");
    for f in ["/usr/share/glvnd/egl_vendor.d/10_nvidia.json", "/etc/glvnd/egl_vendor.d/10_nvidia.json"] {
        if std::path::Path::new(f).exists() {
            set("__EGL_VENDOR_LIBRARY_FILENAMES", f);
            break;
        }
    }
}

/// Plays what the command line names. Returns mpv's way of ending: Ok, or why it couldn't.
pub fn play(args: &[String]) -> Result<(), String> {
    let opts = parse(args);
    // OpenGL is pointed at the NVIDIA card only when RTX will use it and its driver is here.
    #[cfg(target_os = "linux")]
    if opts.libs.as_ref().is_some_and(|l| l.is_dir()) && unsafe { libloading::Library::new("libcuda.so.1") }.is_ok() {
        prefer_nvidia();
    }
    let rtx = opts.libs.as_deref().and_then(|libs| match Rtx::open(libs) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("{e}, so this plays without RTX");
            None
        }
    });
    let el = EventLoop::<Wake>::with_user_event().build().map_err(|e| e.to_string())?;
    let proxy = el.create_proxy();
    let mut mpv = Mpv::new(opts.mpv_lib.as_deref())?;
    let has = |n: &str| opts.set.iter().any(|(k, _)| k == n);
    for (k, v) in [("vo", "libmpv"), ("idle", "once"), ("input-default-bindings", "yes"), ("osc", "yes"), ("hwdec", "auto-safe")] {
        if k == "vo" || !has(k) {
            mpv.set_option(k, v)?;
        }
    }
    if std::env::var_os("HOLO_RTX_VERBOSE").is_some() {
        mpv.set_option("terminal", "yes")?;
    }
    for (k, v) in &opts.set {
        // The player is the window, so mpv must not try to open one of its own.
        if k == "vo" || k == "force-window" {
            continue;
        }
        if let Err(e) = mpv.set_option(k, v) {
            eprintln!("{e}");
        }
    }
    mpv.initialize()?;
    for (k, how, v) in &opts.lists {
        if let Err(e) = mpv.command(&["change-list", k, how, v]) {
            eprintln!("{e}");
        }
    }
    for (name, kind) in [("dwidth", Kind::Int), ("dheight", Kind::Int), ("fullscreen", Kind::Flag), ("media-title", Kind::Str), ("frame-drop-count", Kind::Int), ("vo-delayed-frame-count", Kind::Int), ("container-fps", Kind::Double), ("estimated-vf-fps", Kind::Double), ("speed", Kind::Double), ("pause", Kind::Flag)] {
        mpv.observe(name, kind);
    }
    let p = proxy.clone();
    mpv.on_wakeup(move || {
        let _ = p.send_event(Wake::Events);
    });
    let now = Instant::now();
    let live_frames = opts.frames;
    let mut app = App {
        opts,
        mpv,
        rtx,
        proxy,
        gfx: None,
        frames: None,
        video: (0, 0),
        fps: 0.0,
        speed: 1.0,
        paused: false,
        live_frames,
        late_streak: 0,
        fullscreen: false,
        resized_at: now,
        mods: ModifiersState::empty(),
        held: vec![],
        cursor: (0.0, 0.0),
        moved_at: now,
        cursor_hidden: false,
        scroll: 0.0,
        stats: Stats { frames: 0, generated: 0, generate_time: Duration::ZERO, upscaled: 0, upscale_time: Duration::ZERO, dropped: 0, late: 0, timed: std::env::var_os("HOLO_RTX_STATS").is_some(), dump: std::env::var_os("HOLO_RTX_DUMP").map(PathBuf::from) },
        error: None,
        done: false,
    };
    el.run_app(&mut app).map_err(|e| e.to_string())?;
    if std::env::var_os("HOLO_RTX_STATS").is_some() {
        let s = &app.stats;
        let (dropped, late) = (s.dropped, s.late);
        let each = s.upscale_time.as_secs_f64() * 1e3 / s.upscaled.max(1) as f64;
        let made = s.generate_time.as_secs_f64() * 1e3 / s.generated.max(1) as f64;
        eprintln!("frames {} upscaled {} ({each:.2} ms each) made between {} ({made:.2} ms each) dropped {dropped} late {late}", s.frames, s.upscaled, s.generated);
    }
    let _ = app.done;
    match app.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn reads_mpvs_command_line() {
        let o = parse(&s(&[
            "--start=83.5",
            "--force-media-title=Show · Episode 3",
            "--fullscreen",
            "--no-osc",
            "--glsl-shaders-append=/d/a.glsl",
            "--input-ipc-server=/tmp/holo-mpv",
            "--rtx-libs=/opt/vfx",
            "--rtx-quality=2",
            "--rtx-frames=3",
            "--holo-mpv=/app/libmpv-2.dll",
            "http://127.0.0.1:5000/v",
            "--",
            "--odd-name.mkv",
        ]));
        assert_eq!(
            o.set,
            [("start", "83.5"), ("force-media-title", "Show · Episode 3"), ("fullscreen", "yes"), ("osc", "no"), ("input-ipc-server", "/tmp/holo-mpv")]
                .map(|(a, b)| (a.to_string(), b.to_string()))
        );
        assert_eq!(o.lists, [("glsl-shaders".to_string(), "append".to_string(), "/d/a.glsl".to_string())]);
        assert_eq!(o.files, ["http://127.0.0.1:5000/v", "--odd-name.mkv"]);
        assert_eq!(o.libs, Some(PathBuf::from("/opt/vfx")));
        assert_eq!(o.quality, 2);
        assert_eq!(o.frames, 3);
        assert_eq!(o.mpv_lib, Some(PathBuf::from("/app/libmpv-2.dll")));
        assert_eq!(parse(&[]).libs, None, "no NVIDIA libraries: plays without RTX");
        assert_eq!(parse(&["--rtx-frames=9".to_string()]).frames, 0, "2 to 5 only");
        assert_eq!(parse(&[]).quality, 4, "best quality unless asked");
    }

    #[test]
    fn enlarges_to_fill_the_window_at_most_four_times() {
        assert_eq!(upscale_size(1280, 720, 3840, 2160), Some((3840, 2160)));
        assert_eq!(upscale_size(1920, 1080, 1920, 1080), None, "already fills it");
        assert_eq!(upscale_size(1920, 1080, 1280, 720), None, "the window is smaller");
        assert_eq!(upscale_size(640, 480, 3840, 2160), Some((2560, 1920)), "four times at most");
        assert_eq!(upscale_size(1280, 720, 2000, 2000), Some((2000, 1124)), "sides stay even");
        assert_eq!(upscale_size(0, 0, 3840, 2160), None, "no video yet");
    }

    #[test]
    fn makes_no_more_frames_than_the_screen_shows() {
        assert_eq!(frames_for(5, 24.0, Some(144.0)), 5);
        assert_eq!(frames_for(5, 24.0, Some(60.0)), 2, "60 a second: 48 fit, 72 don't");
        assert_eq!(frames_for(3, 23.976, Some(72.0)), 3, "a hair over the screen still counts");
        assert_eq!(frames_for(2, 60.0, Some(60.0)), 1, "60 a second on a 60 screen: nothing to add");
        assert_eq!(frames_for(4, 24.0, None), 4, "screen unknown: as asked");
    }

    #[test]
    fn keeps_the_picture_in_shape() {
        assert_eq!(letterbox(1920, 1080, 1920, 1200), (0, 60, 1920, 1080));
        assert_eq!(letterbox(1440, 1080, 1920, 1080), (240, 0, 1440, 1080));
        assert_eq!(letterbox(3840, 2160, 1920, 1080), (0, 0, 1920, 1080));
    }

    #[test]
    fn names_keys_the_way_mpv_does() {
        let none = ModifiersState::empty();
        let k = |c: &str| Key::Character(c.into());
        assert_eq!(key_name(&k("a"), none).as_deref(), Some("a"));
        assert_eq!(key_name(&k("A"), ModifiersState::SHIFT).as_deref(), Some("A"), "Shift is in the letter");
        assert_eq!(key_name(&k(" "), none).as_deref(), Some("SPACE"));
        assert_eq!(key_name(&k("#"), none).as_deref(), Some("SHARP"));
        assert_eq!(key_name(&k("s"), ModifiersState::CONTROL).as_deref(), Some("Ctrl+s"));
        assert_eq!(key_name(&Key::Named(NamedKey::ArrowLeft), ModifiersState::SHIFT).as_deref(), Some("Shift+LEFT"));
        assert_eq!(key_name(&Key::Named(NamedKey::Space), none).as_deref(), Some("SPACE"));
        assert_eq!(key_name(&Key::Named(NamedKey::Escape), none).as_deref(), Some("ESC"));
        assert_eq!(key_name(&Key::Named(NamedKey::Shift), ModifiersState::SHIFT), None, "a modifier alone is no key");
    }
}
