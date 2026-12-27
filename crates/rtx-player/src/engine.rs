//! The app's video engine: mpv's engine plays a video on its own thread, drawing each
//! frame off screen with OpenGL, and hands the finished pictures to the app, which shows
//! them inside its own window under the player's controls. With an RTX card and NVIDIA's
//! libraries, mpv draws at the video's own size, RTX Video Super Resolution enlarges each
//! frame on the card, and RTX Video Frame Generation can add frames between.

use crate::cuda::{Cuda, DevPtr, Resource};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use crate::mpv::{Event, Kind, Mpv, Value};
use crate::vfx::{Effect, NVCV_CHUNKY, NVCV_RGBA, NVCV_U8, NvCVImage, Vfx};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use glow::HasContext;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use std::ffi::{CStr, c_char, c_void};
use std::path::PathBuf;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What to play and how.
pub struct Options {
    pub url: String,
    pub title: String,
    pub start_ms: i64,
    /// mpv options, in order, set before it starts.
    pub set: Vec<(String, String)>,
    /// List options changed after it starts: (option, how, value), e.g. ("glsl-shaders", "append", ..).
    pub lists: Vec<(String, String, String)>,
    /// NVIDIA's libraries; none plays without RTX.
    pub rtx: Option<PathBuf>,
    /// RTX Video Super Resolution's quality, 0-4.
    pub quality: u32,
    /// Enlarge with RTX Video Super Resolution (RTX may be on only for HDR or frames).
    pub vsr: bool,
    /// Turn the picture into HDR10 with RTX Video HDR, aiming at this peak brightness in
    /// nits (400-2000); none for a normal picture.
    pub hdr: Option<u32>,
    /// Pictures for each video frame, 2-5, made by RTX Video Frame Generation; 0 for none.
    pub frames: u32,
    /// mpv's library to use instead of the system's.
    pub mpv_lib: Option<PathBuf>,
    /// Slim LGPL FFmpeg DLL on Windows (`holo-ffmpeg.dll`), used with `holo-player`.
    pub holo_ffmpeg_lib: Option<PathBuf>,
    /// The size of the picture wanted, in pixels: the app's video area.
    pub size: (u32, u32),
    /// The app enlarges the frames itself (FSR and NIS): mpv hands them over at
    /// the video's own size.
    pub app_scales: bool,
    /// What gives way when the card is out of time.
    pub give_way: GiveWay,
    pub host: GlHost,
    /// Shared `wgpu` graphics device from the app window, allowing zero-copy video rendering.
    pub wgpu: Option<WgpuHost>,
    /// Optional Android `android.view.Surface` JNI `jobject` pointer (GlobalRef kept alive by caller)
    /// for direct zero-copy `MediaCodec -> SurfaceView` hardware DPU output.
    pub android_surface: Option<usize>,
    /// Optional native display presenter (iOS `AVSampleBufferDisplayLayer`) for direct zero-GPU
    /// `VideoToolbox CVPixelBuffer -> Display Engine` playback.
    pub direct_presenter: Option<Arc<dyn DirectVideoPresenter>>,
}

/// Platform native video display layer (iOS `AVSampleBufferDisplayLayer`) that accepts
/// hardware `CVPixelBufferRef` frames directly, bypassing GPU shaders and display-link draws.
pub trait DirectVideoPresenter: Send + Sync {
    /// Enqueues a hardware pixel buffer (`CVPixelBufferRef`) for display. Returns `true` if
    /// accepted by the native display layer, or `false` to fall back to GPU rendering.
    fn enqueue_cv_pixel_buffer(&self, pixbuf: *mut std::ffi::c_void, pts_ms: i64, dur_ms: i64) -> bool;
    /// Flushes queued frames (on seek or stop); `remove_image` clears the currently shown image.
    fn flush(&self, remove_image: bool);
    /// Updates active state, video display dimensions, and source FPS.
    fn set_active(&self, active: bool, w: u32, h: u32, fps: f32);
}

/// Tightly-cropped straight-RGBA subtitle image for compositing over a native
/// hardware video overlay (`SurfaceView` / `AVSampleBufferDisplayLayer`).
#[derive(Debug, Clone, PartialEq)]
pub struct SubOverlayFrame {
    pub w: u32,
    pub h: u32,
    /// Straight (unpremultiplied) RGBA pixels (`w * h * 4`), ready for `PagePass`.
    pub rgba: Vec<u8>,
    /// Normalized `[x, y, w, h]` placement inside the fitted video rect.
    pub norm_rect: [f32; 4],
}

/// Shared `wgpu` graphics device from the app window, allowing zero-copy video rendering.
#[derive(Clone)]
pub struct WgpuHost {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub backend: wgpu::Backend,
}

/// What OpenGL needs to start off screen. Linux picks a graphics chip itself; Windows
/// needs a window to set OpenGL up with, which the app keeps (hidden) for it.
#[derive(Clone, Copy)]
pub struct GlHost {
    #[cfg(windows)]
    pub window: raw_window_handle::RawWindowHandle,
}

// SAFETY: a window handle is only passed to OpenGL, which may use it from any thread.
unsafe impl Send for GlHost {}

/// News for the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Note {
    /// Where playback is. Sent when something changes, the position at most four times a second.
    State { playing: bool, buffering: bool, pos_ms: i64, dur_ms: i64, w: u32, h: u32 },
    /// A new picture is waiting in `take_frame`.
    Frame,
    /// Native hardware video overlay (`SurfaceView` / `AVSampleBufferDisplayLayer`) became active
    /// or inactive, with display aspect dimensions `(w, h)` and effective playback `fps`.
    DirectOverlay { active: bool, w: u32, h: u32, fps: f32 },
    /// Subtitle bitmap changed while `DirectOverlay` is active (`None` clears subtitles).
    SubOverlay(Option<SubOverlayFrame>),
    /// The card couldn't keep up and something was lowered: the person is told, in these words.
    Lowered(String),
    /// The video played to its end.
    Ended,
    /// It couldn't play, and why.
    Failed(String),
    /// Something worth a line in the log.
    Said(String),
    /// The subtitle and sound tracks inside the file, and which of them play now. Sent when the
    /// list or the choice changes.
    Tracks(Vec<TrackInfo>),
}

/// What kind of track inside the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Sub,
    Audio,
}

/// One subtitle or sound track inside the playing file, from mpv's `track-list`.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackInfo {
    /// mpv's own number for it (counted per kind, from 1).
    pub id: i64,
    pub kind: TrackKind,
    /// The language tag the file gives it ("jpn"); empty when it has none.
    pub lang: String,
    /// The title the file gives it; empty when it has none.
    pub title: String,
    pub selected: bool,
    /// A track the app added next to the picture (a separate sound playlist the source lists), not one inside the file.
    pub external: bool,
}

/// The file's own subtitle and sound tracks from mpv's `track-list` (as JSON text). The video
/// track and subtitles the app added itself (`external`) are left out; the separate sound playlists
/// the app added are kept (marked `external`: the source's list says what each one is). Empty for
/// anything that is not a track list.
pub fn parse_track_list(json: &str) -> Vec<TrackInfo> {
    let Ok(serde_json::Value::Array(all)) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    all.iter()
        .filter_map(|t| {
            let kind = match t.get("type")?.as_str()? {
                "sub" => TrackKind::Sub,
                "audio" => TrackKind::Audio,
                _ => return None,
            };
            let external = t.get("external").and_then(|v| v.as_bool()).unwrap_or(false);
            if external && kind == TrackKind::Sub {
                return None;
            }
            let text = |k: &str| t.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            Some(TrackInfo { id: t.get("id")?.as_i64()?, kind, lang: text("lang"), title: text("title"), selected: t.get("selected").and_then(|v| v.as_bool()).unwrap_or(false), external })
        })
        .collect()
}

/// What the person is told when the file has a picture this computer's player cannot decode.
pub const CANT_SHOW: &str = "This computer's video player can't show this video's format.";

/// The file has a video track, mpv dropped it (no decoder could open it: its `selected` is false
/// although the sound plays) and the window would stay black. Gives the track's format name.
/// Cover pictures and subtitles the app added are not video; a file with no video track, or one
/// whose video plays, gives None. From mpv's `track-list` as JSON text.
pub fn dropped_video(json: &str) -> Option<String> {
    let Ok(serde_json::Value::Array(all)) = serde_json::from_str::<serde_json::Value>(json) else { return None };
    let flag = |t: &serde_json::Value, k: &str| t.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
    let video: Vec<&serde_json::Value> =
        all.iter().filter(|t| t.get("type").and_then(|v| v.as_str()) == Some("video") && !flag(t, "image") && !flag(t, "albumart") && !flag(t, "external")).collect();
    if video.is_empty() || video.iter().any(|t| flag(t, "selected")) {
        return None;
    }
    Some(video[0].get("codec").and_then(|v| v.as_str()).unwrap_or("unknown").to_string())
}

/// Requests from the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Ctl {
    Pause(bool),
    Seek(i64),
    Speed(f32),
    /// 0 to 1.
    Volume(f32),
    /// A subtitle file to show, or none.
    Subtitle(Option<PathBuf>),
    /// Show (or, with None, turn off) one of the file's own subtitle tracks, or play one of its
    /// sound tracks; the number is `TrackInfo::id`.
    Track(TrackKind, Option<i64>),
    /// The video area's new size in pixels.
    Size(u32, u32),
    /// The picture settings changed while it plays.
    Look(LookCtl),
    /// The person changed what gives way when the card is out of time.
    GiveWay(GiveWay),
    /// Mobile lifecycle: suspend all GPU submissions while the app is in the background.
    Background(bool),
    Stop,
}

/// New picture settings for a running video, the same parts [`Options`] starts with. The
/// NVIDIA stages (`vsr`, `frames`, `hdr`) switch on only if the player started with NVIDIA's
/// libraries; without them they stay off, and the app starts the video again to get them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LookCtl {
    /// mpv properties to set now, in order (`interpolation`, `video-sync`, ...).
    pub set: Vec<(String, String)>,
    /// mpv list options to change now (`glsl-shaders`).
    pub lists: Vec<(String, String, String)>,
    pub vsr: bool,
    pub frames: u32,
    pub hdr: Option<u32>,
    pub app_scales: bool,
}

/// A finished picture, top row first.
/// Raw 8-bit planar YUV video frame (`NV12` when `semiplanar`, else `I420`) for GPU shader upload.
pub struct YuvFrame {
    pub w: u32,
    pub h: u32,
    pub uv_w: u32,
    pub uv_h: u32,
    pub y_stride: u32,
    pub uv_stride: u32,
    pub color_space: u8,
    pub full_range: bool,
    pub semiplanar: bool,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
}

pub struct Frame {
    pub w: u32,
    pub h: u32,
    /// Four bytes a pixel: RGBA, or with `hdr` one little-endian word a pixel holding
    /// 10-bit HDR10 red, green and blue from the lowest bits up (BT.2020 colours, PQ
    /// brightness), then 2 bits of alpha.
    pub rgba: Vec<u8>,
    pub hdr: bool,
    /// Zero-copy rendered GPU texture when produced by the native `wgpu` backend.
    pub texture: Option<wgpu::Texture>,
    /// Raw 8-bit YUV planes for zero-CPU-conversion GPU shader upload on Direct GLES3.
    pub yuv: Option<Arc<YuvFrame>>,
}

pub(crate) enum In {
    Ctl(Ctl),
    Mpv,
    Draw,
}

#[derive(Default)]
pub(crate) struct Shared {
    pub(crate) frames: Mutex<VecDeque<Frame>>,
    pub(crate) overwrites: AtomicU64,
    pub(crate) spare: Mutex<Vec<Vec<u8>>>,
    pub(crate) yuv_spare: Mutex<Vec<Vec<u8>>>,
    pub(crate) fps_bits: std::sync::atomic::AtomicU32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ThreadQos {
    /// Real-time frame-pacing thread (`"video"`): ultra-lightweight (`~0.3 ms`/frame) but needs
    /// sub-millisecond timer precision so Apple XNU `QOS_CLASS_UTILITY` timer coalescing (10–50 ms
    /// slack) never drops or halves 24p/60p video playback cadence during GPU shader rendering.
    Pacing,
    /// Frame-pacing thread when a native hardware display layer (`AVSampleBufferDisplayLayer` or
    /// Android `MediaCodec -> SurfaceView`) owns presentation with zero GPU work: E-core QoS so
    /// P-core clusters stay completely asleep.
    DirectPacing,
    /// Bulk demux/decode/network I/O workers buffered several frames ahead: E-core energy-efficient.
    Worker,
    /// Deferred thread reaping / cleanup.
    Background,
}

pub(crate) fn set_thread_qos(tier: ThreadQos) {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        }
        // Apple Darwin <sys/qos.h>: USER_INITIATED = 0x19, UTILITY = 0x11, BACKGROUND = 0x09.
        let qos = match tier {
            ThreadQos::Pacing => 0x19,
            ThreadQos::DirectPacing | ThreadQos::Worker => 0x11,
            ThreadQos::Background => 0x09,
        };
        unsafe {
            let _ = pthread_set_qos_class_self_np(qos, 0);
        }
    }
    #[cfg(target_os = "android")]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        let nice = match tier {
            ThreadQos::Pacing => 0,
            ThreadQos::DirectPacing => 6,
            ThreadQos::Worker => 8,
            ThreadQos::Background => 10,
        };
        unsafe {
            let _ = setpriority(0, 0, nice);
        }
    }
    #[cfg(windows)]
    {
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32;
        }
        let prio = match tier {
            ThreadQos::Pacing | ThreadQos::DirectPacing => 0,
            ThreadQos::Worker => -1,
            ThreadQos::Background => -2,
        };
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), prio);
        }
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android", windows)))]
    let _ = tier;
}

/// A video playing. Dropping it stops the video.
pub struct Engine {
    tx: Sender<In>,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Engine {
    /// Starts playing on a thread of its own; `note` hears what happens, from that thread.
    pub fn start(opts: Options, note: impl Fn(Note) + Send + 'static) -> Engine {
        let (tx, rx) = channel();
        let shared = Arc::new(Shared::default());
        let (tx2, shared2) = (tx.clone(), shared.clone());
        let thread = std::thread::Builder::new()
            .name("video".into())
            .spawn(move || {
                let direct = opts.direct_presenter.is_some() || opts.android_surface.is_some();
                set_thread_qos(if direct { ThreadQos::DirectPacing } else { ThreadQos::Pacing });
                let backend_env = std::env::var("HOLO_PLAYER_BACKEND").ok();
                let force_mpv = backend_env.as_deref() == Some("mpv");
                let force_gl = backend_env.as_deref() == Some("gl");
                if !force_mpv && crate::ff::available(opts.holo_ffmpeg_lib.as_deref()) {
                    if !force_gl && opts.wgpu.is_some() {
                        if let Err(e) = crate::holo_wgpu_backend::run(opts, rx, shared2, &note) {
                            note(Note::Failed(e));
                        }
                        return;
                    }
                    #[cfg(windows)]
                    {
                        if let Err(e) = crate::holo_backend::run(opts, rx, shared2, &note) {
                            note(Note::Failed(e));
                        }
                        return;
                    }
                    #[cfg(not(windows))]
                    {
                        if let Err(e) = crate::holo_sw_backend::run(opts, rx, shared2, &note) {
                            note(Note::Failed(e));
                        }
                        return;
                    }
                }
                #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
                {
                    if let Err(e) = run(opts, tx2, rx, shared2, &note) {
                        note(Note::Failed(e));
                    }
                }
                #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
                {
                    let _ = (tx2, rx, shared2, opts);
                    note(Note::Failed("holo-player wgpu backend could not start (FFmpeg or wgpu host unavailable)".into()));
                }
            })
            .ok();
        Engine { tx, shared, thread }
    }

    pub fn send(&self, c: Ctl) {
        let _ = self.tx.send(In::Ctl(c));
    }

    /// Reported source video frame rate in Hz (e.g. 23.976, 30.0, 60.0), or 0.0 until known.
    pub fn fps(&self) -> f32 {
        f32::from_bits(self.shared.fps_bits.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// True when at least one finished video frame is waiting to be presented.
    pub fn has_frame(&self) -> bool {
        !self.shared.frames.lock().unwrap().is_empty()
    }

    /// Number of published frames dropped because the UI did not consume them in time.
    pub fn overwritten_frames(&self) -> u64 {
        self.shared.overwrites.load(AtomicOrdering::Relaxed)
    }

    /// The oldest unread finished picture, if one came since the last call. Hand its memory back
    /// with `give_back` once it's shown.
    pub fn take_frame(&self) -> Option<Frame> {
        self.shared.frames.lock().unwrap().pop_front()
    }

    pub fn give_back(&self, rgba: Vec<u8>) {
        if rgba.is_empty() {
            return;
        }
        let mut spare = self.shared.spare.lock().unwrap();
        if spare.len() < 3 {
            spare.push(rgba);
        }
    }

    pub fn give_back_yuv(&self, yuv: Arc<YuvFrame>) {
        if let Ok(owned) = Arc::try_unwrap(yuv) {
            let mut spare = self.shared.yuv_spare.lock().unwrap();
            for buf in [owned.y, owned.u, owned.v] {
                if buf.capacity() > 0 && spare.len() < 12 {
                    spare.push(buf);
                }
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.tx.send(In::Ctl(Ctl::Stop));
        if let Some(t) = self.thread.take() {
            // Reap off-thread so Back / server switch never blocks the UI thread if FFmpeg is mid-connect.
            let _ = std::thread::Builder::new().name("video-reap".into()).spawn(move || {
                set_thread_qos(ThreadQos::Background);
                let _ = t.join();
            });
        }
    }
}

/// The size to enlarge a `vw` x `vh` video to for a `ww` x `wh` area: the largest that
/// fits, at most four times, even sides. None when the video already fills the area.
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

/// The peak brightness RTX Video HDR aims at: the screen's own peak when Windows tells
/// it, kept to the 400-2000 nits NVIDIA's effect takes.
pub fn hdr_peak(screen_max_nits: Option<f32>) -> u32 {
    match screen_max_nits {
        Some(n) if n > 0.0 => (n.round() as u32).clamp(400, 2000),
        _ => 1000,
    }
}

/// The size RTX Video Super Resolution enlarges to: only when it was chosen, since RTX
/// can also be on just for HDR or the frames between.
fn rtx_upscale_size(vsr: bool, (vw, vh): (u32, u32), (aw, ah): (u32, u32)) -> Option<(u32, u32)> {
    if vsr { upscale_size(vw, vh, aw, ah) } else { None }
}

/// Where a `w` x `h` picture goes in a `ww` x `wh` area, kept in shape and centred:
/// (x, y, width, height).
pub fn letterbox(w: u32, h: u32, ww: f32, wh: f32) -> (f32, f32, f32, f32) {
    if w == 0 || h == 0 {
        return (0.0, 0.0, ww, wh);
    }
    let s = (ww / w as f32).min(wh / h as f32);
    let (dw, dh) = ((w as f32 * s).round(), (h as f32 * s).round());
    (((ww - dw) / 2.0).floor(), ((wh - dh) / 2.0).floor(), dw, dh)
}

/// How many pictures to show for each video frame: the wanted number, but no more than
/// the screen shows in that time.
pub fn frames_for(wanted: u32, fps: f64, refresh: Option<f64>) -> u32 {
    match refresh {
        Some(r) if fps > 0.0 && r > 0.0 => wanted.min(((r * 1.05) / fps).floor() as u32).max(1),
        _ => wanted,
    }
}

/// The area made no taller than `lines`, in the same shape.
fn area_of_height((aw, ah): (u32, u32), lines: u32) -> (u32, u32) {
    if ah <= lines || ah == 0 {
        return (aw, ah);
    }
    (((aw as u64 * lines as u64) / ah as u64) as u32, lines)
}

/// When the card is out of time for a video frame's slot: how many pictures for each video
/// frame it can do instead, worked out from what the `live` pictures just cost. `work` is the
/// time they took to make (time spent waiting for their slots left out) and `period` the slot,
/// both in milliseconds. `None` when it kept up, or is down to two already (fewer is no
/// smooth motion at all).
pub fn pictures_that_fit(live: u32, work: f64, period: f64) -> Option<u32> {
    let room = period * 0.95;
    if work <= room || live <= 2 {
        return None;
    }
    let each = work / live as f64;
    Some(((room / each).floor() as u32).clamp(2, live - 1))
}

/// What gives way when the graphics card is out of time (the person's choice in Settings).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GiveWay {
    /// The upscaler keeps its size; smooth motion steps down to the pictures that fit.
    #[default]
    Sharpness,
    /// The chosen smooth motion stays; the upscaler enlarges to a smaller size.
    SmoothMotion,
}

/// How far the RTX upscaler enlarges: to the screen, to 1440 lines, or not at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpSize {
    Screen,
    P1440,
    Video,
}

/// The sizes the upscaler could output, in pixels, for the video and screen at hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UpSizes {
    pub screen: f64,
    pub p1440: f64,
    pub video: f64,
}

impl UpSizes {
    fn pixels(&self, s: UpSize) -> f64 {
        match s {
            UpSize::Screen => self.screen,
            UpSize::P1440 => self.p1440,
            UpSize::Video => self.video,
        }
    }
}

/// What to do about a card that is out of time: how many pictures for each video frame, and
/// how far to enlarge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub pictures: u32,
    pub size: UpSize,
}

/// How much one picture costs at an output of `px` pixels, against the screen's size: from
/// the measured cost of a picture on an RTX 4090 laptop with HDR at 4K (about 13 ms), 1440
/// lines (about 6.6) and as the video is (about 3), with straight lines between them.
fn relative_cost(px: f64) -> f64 {
    const POINTS: [(f64, f64); 3] = [(1920.0 * 1080.0, 0.23), (2560.0 * 1440.0, 0.51), (3840.0 * 2160.0, 1.0)];
    if px <= POINTS[0].0 {
        return POINTS[0].1;
    }
    for w in POINTS.windows(2) {
        if px <= w[1].0 {
            return w[0].1 + (w[1].1 - w[0].1) * (px - w[0].0) / (w[1].0 - w[0].0);
        }
    }
    px / POINTS[2].0
}

/// What to do when the card is out of time, by the person's choice. `size` is what the `live`
/// pictures were just made at; `work` and `period` are as for [`pictures_that_fit`]. Keeping
/// the sharpness lowers the pictures; keeping the smooth motion lowers the enlargement first
/// (what each size costs is worked out from what this one just cost), and the pictures only
/// when even no enlargement is too much. `None` when the card kept up or there is nothing
/// left to lower. It never goes back up: that only happens when something real changes.
pub fn plan_when_late(way: GiveWay, live: u32, size: UpSize, sizes: UpSizes, work: f64, period: f64) -> Option<Plan> {
    let room = period * 0.95;
    if work <= room {
        return None;
    }
    if way == GiveWay::Sharpness {
        return pictures_that_fit(live, work, period).map(|pictures| Plan { pictures, size });
    }
    let each = work / live as f64;
    let now = relative_cost(sizes.pixels(size));
    let smaller: &[UpSize] = match size {
        UpSize::Screen => &[UpSize::P1440, UpSize::Video],
        UpSize::P1440 => &[UpSize::Video],
        UpSize::Video => &[],
    };
    let mut last = (size, sizes.pixels(size));
    for &s in smaller {
        let px = sizes.pixels(s);
        if px >= last.1 {
            continue; // the screen is no bigger than this size: nothing to gain
        }
        last = (s, px);
        if each * relative_cost(px) / now * live as f64 <= room {
            return Some(Plan { pictures: live, size: s });
        }
    }
    // Even the smallest size is too much for this strength: fewer pictures, at that size.
    let (s, px) = last;
    let each = each * relative_cost(px) / now;
    let fit = ((room / each).floor() as u32).clamp(2, live);
    (s != size || fit < live).then_some(Plan { pictures: fit, size: s })
}

/// Whether a lowered state is worth telling: only when it is lower than what the person was
/// last told (a window going full screen and back asks the card again, and lands in the same
/// place: no second note for that).
pub fn note_due(told: Option<(u32, UpSize)>, now: (u32, UpSize)) -> bool {
    let rank = |s: UpSize| match s {
        UpSize::Screen => 2,
        UpSize::P1440 => 1,
        UpSize::Video => 0,
    };
    match told {
        None => true,
        Some(t) => now.0 < t.0 || rank(now.1) < rank(t.1),
    }
}

/// What the person is told, in everyday words, when the plan changed something.
pub fn lowered_note(was: (u32, UpSize), plan: Plan) -> String {
    let size = match plan.size {
        UpSize::P1440 => Some("lowered to 1440p"),
        UpSize::Video => Some("turned off"),
        UpSize::Screen => None,
    }
    .filter(|_| plan.size != was.1);
    let pictures = plan.pictures < was.0;
    match (size, pictures) {
        (Some(s), false) => format!("Upscaling {s} to keep {}x smooth motion.", plan.pictures),
        (Some(s), true) => format!("Upscaling {s} and smooth motion lowered to {}x: the graphics card can't keep up.", plan.pictures),
        (None, _) => format!("Smooth motion lowered to {}x: the graphics card can't keep up at this size.", plan.pictures),
    }
}

const LIST_ACTIONS: [&str; 8] = ["append", "add", "pre", "set", "clr", "remove", "del", "toggle"];

/// Reads mpv command-line style options (`--name=value`, `--name`, `--no-name`, list
/// suffixes such as `--glsl-shaders-append=`) into options set before start and lists
/// changed after.
#[allow(clippy::type_complexity)]
pub fn mpv_options(args: &[String]) -> (Vec<(String, String)>, Vec<(String, String, String)>) {
    let (mut set, mut lists) = (vec![], vec![]);
    for a in args {
        let Some(opt) = a.strip_prefix("--").filter(|o| !o.is_empty()) else { continue };
        let (name, value) = match opt.split_once('=') {
            Some((n, v)) => (n.to_string(), v.to_string()),
            None => match opt.strip_prefix("no-") {
                Some(n) => (n.to_string(), "no".to_string()),
                None => (opt.to_string(), "yes".to_string()),
            },
        };
        match name.rsplit_once('-').filter(|(_, how)| LIST_ACTIONS.contains(how)) {
            Some((base, how)) => lists.push((base.to_string(), how.to_string(), value)),
            None => set.push((name, value)),
        }
    }
    (set, lists)
}

// ---- OpenGL off screen ----

#[cfg(target_os = "linux")]
pub(crate) type VideoDisplay = glutin::api::egl::display::Display;
#[cfg(windows)]
pub(crate) type VideoDisplay = glutin::api::wgl::display::Display;
#[cfg(target_os = "linux")]
pub(crate) type GlContext = glutin::api::egl::context::PossiblyCurrentContext;
/// Windows: the context with the hidden window's surface it is current on (dropped after it).
#[cfg(windows)]
pub(crate) type GlContext = (glutin::api::wgl::context::PossiblyCurrentContext, glutin::api::wgl::surface::Surface<glutin::surface::WindowSurface>);
#[cfg(target_os = "macos")]
pub(crate) type VideoDisplay = glutin::api::cgl::display::Display;
#[cfg(target_os = "macos")]
pub(crate) type GlContext = glutin::api::cgl::context::PossiblyCurrentContext;

/// The Mac: OpenGL (Apple's, which mpv draws with) current with no window, drawing only
/// into its own textures.
#[cfg(target_os = "macos")]
pub(crate) fn open_gl(_host: &GlHost, _nvidia: bool) -> Result<(Box<VideoDisplay>, GlContext), String> {
    use glutin::config::ConfigTemplateBuilder;
    use glutin::context::{ContextApi, ContextAttributesBuilder, Version};
    use glutin::prelude::*;
    use raw_window_handle::{AppKitDisplayHandle, RawDisplayHandle};
    let display = Box::new(unsafe { VideoDisplay::new(RawDisplayHandle::AppKit(AppKitDisplayHandle::new())) }.map_err(|e| format!("no OpenGL: {e}"))?);
    let template = ConfigTemplateBuilder::new().build();
    let config = unsafe { display.find_configs(template) }.map_err(|e| e.to_string())?.next().ok_or("no OpenGL setup")?;
    // The newest OpenGL the Mac has (4.1, core); mpv's shaders need more than the old 2.1.
    let attrs = ContextAttributesBuilder::new().with_context_api(ContextApi::OpenGl(Some(Version::new(4, 1)))).build(None);
    let ctx = unsafe { display.create_context(&config, &attrs) }.map_err(|e| format!("no OpenGL: {e}"))?;
    let ctx = ctx.make_current_surfaceless().map_err(|e| format!("OpenGL won't start: {e}"))?;
    Ok((display, ctx))
}

/// An OpenGL context current on this thread, drawing nowhere but into its own textures.
/// Linux: on the NVIDIA card when `nvidia`, else the first real (not software) chip.
#[cfg(target_os = "linux")]
pub(crate) fn open_gl(_host: &GlHost, nvidia: bool) -> Result<(Box<VideoDisplay>, GlContext), String> {
    use glutin::api::egl::device::Device;
    use glutin::config::{ConfigSurfaceTypes, ConfigTemplateBuilder};
    use glutin::context::ContextAttributesBuilder;
    use glutin::prelude::*;
    let devices: Vec<Device> = Device::query_devices().map_err(|e| format!("no graphics chips: {e}"))?.collect();
    let real: Vec<&Device> = devices.iter().filter(|d| !d.extensions().contains("EGL_MESA_device_software")).collect();
    let is_nvidia = |d: &Device| d.vendor().or(d.name()).is_some_and(|v| v.contains("NVIDIA"));
    let dev = if nvidia { real.iter().copied().find(|d| is_nvidia(d)).or(real.first().copied()) } else { real.first().copied() };
    let dev = dev.ok_or("no graphics chip for video")?;
    let display = Box::new(unsafe { VideoDisplay::with_device(dev, None) }.map_err(|e| format!("no OpenGL: {e}"))?);
    let template = ConfigTemplateBuilder::new().with_surface_type(ConfigSurfaceTypes::empty()).build();
    let config = unsafe { display.find_configs(template) }.map_err(|e| e.to_string())?.next().ok_or("no OpenGL setup")?;
    let ctx = unsafe { display.create_context(&config, &ContextAttributesBuilder::new().build(None)) }.map_err(|e| format!("no OpenGL: {e}"))?;
    let ctx = ctx.make_current_surfaceless().map_err(|e| format!("OpenGL won't start: {e}"))?;
    Ok((display, ctx))
}

#[cfg(windows)]
pub(crate) fn open_gl(host: &GlHost, _nvidia: bool) -> Result<(Box<VideoDisplay>, GlContext), String> {
    use glutin::config::ConfigTemplateBuilder;
    use glutin::context::ContextAttributesBuilder;
    use glutin::prelude::*;
    use glutin::surface::{SurfaceAttributesBuilder, WindowSurface};
    use raw_window_handle::{RawDisplayHandle, WindowsDisplayHandle};
    let display = Box::new(
        unsafe { VideoDisplay::new(RawDisplayHandle::Windows(WindowsDisplayHandle::new()), Some(host.window)) }.map_err(|e| format!("no OpenGL: {e}"))?,
    );
    let template = ConfigTemplateBuilder::new().compatible_with_native_window(host.window).build();
    let config = unsafe { display.find_configs(template) }.map_err(|e| e.to_string())?.next().ok_or("no OpenGL setup")?;
    let ctx = unsafe { display.create_context(&config, &ContextAttributesBuilder::new().build(Some(host.window))) }.map_err(|e| format!("no OpenGL: {e}"))?;
    // NVIDIA's Windows driver won't make a context current without a window's surface,
    // so the hidden window lends one. Nothing is drawn to it; mpv draws into textures.
    let one = std::num::NonZeroU32::MIN;
    let attrs = SurfaceAttributesBuilder::<WindowSurface>::new().build(host.window, one, one);
    let surface = unsafe { display.create_window_surface(&config, &attrs) }.map_err(|e| format!("no OpenGL surface: {e}"))?;
    let ctx = ctx.make_current(&surface).map_err(|e| format!("OpenGL won't start: {e}"))?;
    Ok((display, (ctx, surface)))
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
unsafe extern "C" fn get_proc(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    use glutin::prelude::GlDisplay as _;
    let d = unsafe { &*(ctx as *const VideoDisplay) };
    d.get_proc_address(unsafe { CStr::from_ptr(name) }) as *mut c_void
}

/// A texture with a framebuffer around it.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub(crate) struct Target {
    pub(crate) tex: glow::Texture,
    pub(crate) fbo: glow::Framebuffer,
    pub(crate) w: u32,
    pub(crate) h: u32,
    /// Shared with CUDA, for RTX.
    pub(crate) shared: Option<Resource>,
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub(crate) fn target(gl: &glow::Context, cuda: Option<&Cuda>, w: u32, h: u32) -> Result<Target, String> {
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
        // Black until mpv draws: a new texture holds whatever was in memory (magenta on a Mac).
        gl.clear_color(0.0, 0.0, 0.0, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        let shared = match cuda {
            Some(c) => Some(c.register_texture(tex.0.get(), false)?),
            None => None,
        };
        Ok(Target { tex, fbo, w, h, shared })
    }
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub(crate) fn drop_target(gl: &glow::Context, cuda: Option<&Cuda>, t: Target) {
    if let (Some(c), Some(r)) = (cuda, t.shared) {
        c.unregister(r);
    }
    unsafe {
        gl.delete_framebuffer(t.fbo);
        gl.delete_texture(t.tex);
    }
}

// ---- RTX ----

/// The NVIDIA side: the card's CUDA and the video effects.
pub(crate) struct Rtx {
    pub(crate) cuda: Cuda,
    pub(crate) vfx: Arc<Vfx>,
}

pub(crate) fn init_rtx_only(libs: Option<&std::path::Path>, note: &dyn Fn(Note)) -> Option<Rtx> {
    libs.and_then(|libs| match Vfx::open(libs).and_then(|v| Ok(Rtx { cuda: Cuda::new()?, vfx: Arc::new(v) })) {
        Ok(r) => Some(r),
        Err(e) => {
            note(Note::Said(format!("{e}, so this plays without RTX")));
            None
        }
    })
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub(crate) fn init_rtx_and_gl(host: &GlHost, libs: Option<&std::path::Path>, note: &dyn Fn(Note)) -> Result<(Box<VideoDisplay>, GlContext, glow::Context, Option<Rtx>), String> {
    let rtx = init_rtx_only(libs, note);
    let (display, ctx) = open_gl(host, rtx.is_some())?;
    use glutin::prelude::GlDisplay as _;
    let gl = unsafe { glow::Context::from_loader_function_cstr(|s| display.get_proc_address(s)) };
    let renderer = unsafe { gl.get_parameter_string(glow::RENDERER) };
    note(Note::Said(format!("video drawn by {renderer}")));
    let rtx = match rtx {
        Some(_) if !renderer.contains("NVIDIA") => {
            note(Note::Said(format!("video is drawn by {renderer}, not the NVIDIA card, so this plays without RTX")));
            None
        }
        r => r,
    };
    Ok((display, ctx, gl, rtx))
}

pub(crate) struct Upscaler {
    pub(crate) effect: Effect,
    pub(crate) input: DevPtr,
    pub(crate) output: DevPtr,
    _images: Box<[NvCVImage; 2]>,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

/// RTX Video Frame Generation at the video's own size: the frame before, the frame now,
/// and the one made between them.
pub(crate) struct FrameGen {
    pub(crate) effect: Effect,
    pub(crate) prev: DevPtr,
    pub(crate) cur: DevPtr,
    pub(crate) mid: DevPtr,
    _images: Box<[NvCVImage; 3]>,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) have_prev: bool,
}

/// RTX Video HDR: an ordinary picture in, packed HDR10 words out, both `w` x `h`.
pub(crate) struct TrueHdr {
    pub(crate) effect: Effect,
    pub(crate) input: DevPtr,
    pub(crate) output: DevPtr,
    _images: Box<[NvCVImage; 2]>,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

/// NvCVImage's packed 10:10:10:2 layout and its 32-bit word type.
const NVCV_RGB10A2: i32 = 13;
const NVCV_P32: i32 = 11;

fn make_hdr(r: &Rtx, nits: u32, w: u32, h: u32) -> Result<TrueHdr, String> {
    let bytes = (w * h * 4) as usize;
    let input = r.cuda.alloc(bytes)?;
    let output = match r.cuda.alloc(bytes) {
        Ok(o) => o,
        Err(e) => {
            r.cuda.free(input);
            return Err(e);
        }
    };
    let made = (|| {
        let effect = Effect::new(&r.vfx, "TrueHDR")?;
        let mut images = Box::new([
            r.vfx.image(w, h, (w * 4) as i32, input, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
            r.vfx.image(w, h, (w * 4) as i32, output, NVCV_RGB10A2, NVCV_P32, NVCV_CHUNKY)?,
        ]);
        effect.set_image("SrcImage0", &mut images[0])?;
        effect.set_image("DstImage0", &mut images[1])?;
        effect.set_u32("Luminance", nits)?;
        effect.load()?;
        Ok((effect, images))
    })();
    match made {
        Ok((effect, images)) => Ok(TrueHdr { effect, input, output, _images: images, w, h }),
        Err(e) => {
            r.cuda.free(input);
            r.cuda.free(output);
            Err(e)
        }
    }
}

fn make_upscaler(r: &Rtx, quality: u32, (vw, vh): (u32, u32), (ow, oh): (u32, u32)) -> Result<Upscaler, String> {
    let effect = Effect::new(&r.vfx, "VideoSuperRes")?;
    effect.set_u32("QualityLevel", quality)?;
    let input = r.cuda.alloc((vw * vh * 4) as usize)?;
    let output = match r.cuda.alloc((ow * oh * 4) as usize) {
        Ok(o) => o,
        Err(e) => {
            r.cuda.free(input);
            return Err(e);
        }
    };
    let made = (|| {
        let mut images = Box::new([
            r.vfx.image(vw, vh, (vw * 4) as i32, input, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
            r.vfx.image(ow, oh, (ow * 4) as i32, output, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
        ]);
        effect.set_image("SrcImage0", &mut images[0])?;
        effect.set_image("DstImage0", &mut images[1])?;
        effect.load()?;
        Ok(images)
    })();
    match made {
        Ok(images) => Ok(Upscaler { effect, input, output, _images: images, w: ow, h: oh }),
        Err(e) => {
            r.cuda.free(input);
            r.cuda.free(output);
            Err(e)
        }
    }
}

/// RTX Video Frame Generation for `w` x `h` frames, with its card memory; none is kept if
/// it can't be made.
fn make_frames(r: &Rtx, w: u32, h: u32) -> Result<FrameGen, String> {
    let bytes = (w * h * 4) as usize;
    let mut mem = vec![];
    let made = (|| {
        for _ in 0..3 {
            mem.push(r.cuda.alloc(bytes)?);
        }
        let (prev, cur, mid) = (mem[0], mem[1], mem[2]);
        let effect = Effect::new(&r.vfx, "VideoFrameGeneration")?;
        effect.set_u32("InputWidth", w)?;
        effect.set_u32("InputHeight", h)?;
        effect.set_u32("Mode", 1)?;
        effect.set_u32("AutomaticShotChangeDetectionEnabled", 1)?;
        let pitch = (w * 4) as i32;
        let mut images = Box::new([
            r.vfx.image(w, h, pitch, prev, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
            r.vfx.image(w, h, pitch, cur, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
            r.vfx.image(w, h, pitch, mid, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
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
            r.cuda.free(p);
        }
    }
    made
}

// ---- The thread ----

#[derive(Default, Clone, Copy, PartialEq)]
pub(crate) struct PlaybackState {
    pub(crate) playing: bool,
    pub(crate) buffering: bool,
    pub(crate) pos_ms: i64,
    pub(crate) dur_ms: i64,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

/// Emits `Note::State` immediately when anything other than `pos_ms` changes,
/// or at most 4x/sec (every 250 ms) when only `pos_ms` moves.
pub(crate) struct StateNotifier {
    told: PlaybackState,
    told_at: Instant,
}

impl StateNotifier {
    pub(crate) fn new() -> Self {
        Self { told: PlaybackState::default(), told_at: Instant::now() }
    }

    pub(crate) fn notify(&mut self, s: PlaybackState, note: &dyn Fn(Note)) {
        let moved_only = PlaybackState { pos_ms: self.told.pos_ms, ..s } == self.told;
        if s == self.told || (moved_only && self.told_at.elapsed() < Duration::from_millis(250)) {
            return;
        }
        self.told = s;
        self.told_at = Instant::now();
        note(Note::State { playing: s.playing, buffering: s.buffering, pos_ms: s.pos_ms, dur_ms: s.dur_ms, w: s.w, h: s.h });
    }
}

/// Is the person waiting for the picture? From the pick until the first frame, after a seek
/// until the new picture, and whenever mpv waits for the network. A paused video is not waiting
/// (mpv's `core-idle` is true then too). Without this a window that has the address but no
/// frame yet is plain black, with no spinner and no add-on numbers.
pub fn is_waiting(paused: bool, cache_wait: bool, core_idle: bool) -> bool {
    cache_wait || (core_idle && !paused)
}

/// Video formats this computer's player library can't decode, from mpv's "decoder-list".
/// OpenH264 alone doesn't count: it can't play the H.264 that streams use. Fedora's own
/// library ships without H.264 and HEVC, and lists only OpenH264.
pub fn unplayable_formats(decoder_list: &str) -> Vec<&'static str> {
    if decoder_list.trim().is_empty() {
        return Vec::new();
    }
    ["h264", "hevc"]
        .into_iter()
        .filter(|codec| {
            let tag = format!("\"codec\":\"{codec}\",\"driver\":\"");
            !decoder_list.match_indices(&tag).any(|(i, _)| !decoder_list[i + tag.len()..].starts_with("libopenh264\""))
        })
        .collect()
}

/// What to tell someone whose episode is in a format their computer can't decode.
pub fn format_advice(codec: &str, missing: &[&str]) -> Option<String> {
    let name = match codec {
        "h264" => "H.264",
        "hevc" => "HEVC",
        _ => return None,
    };
    missing.contains(&codec).then(|| {
        format!(
            "This episode is {name} video, and this computer's video library can't play {name}. On Fedora, \
             swap in the full library from RPM Fusion: sudo dnf swap ffmpeg-free ffmpeg --allowerasing"
        )
    })
}

/// What the picture path cost over the last few seconds, written to the log.
#[derive(Default)]
pub(crate) struct Stats {
    since: Option<Instant>,
    pub(crate) draws: u32,
    pub(crate) fresh: u32,
    shown: u32,
    late: u32,
    copy: Duration,
    gen_t: Duration,
    up: Duration,
    hdr: Duration,
    dl: Duration,
    pub(crate) swap: Duration,
    pub(crate) total: Duration,
    pub(crate) worst: Duration,
}

impl Stats {
    /// Whether the line is due: only with the frame-log switch on (`HOLO_FRAME_LOG`), and then
    /// once five seconds of playing have passed.
    fn line_due(&self, switch_on: bool, now: Instant) -> bool {
        switch_on && self.since.is_some_and(|s| now.duration_since(s).as_secs_f64() >= 5.0)
    }
}

pub(crate) struct OutputStage {
    pub(crate) rtx: Option<Rtx>,
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub(crate) target: Option<Target>,
    pub(crate) up: Option<Upscaler>,
    pub(crate) frames: Option<FrameGen>,
    pub(crate) hdr: Option<TrueHdr>,
    pub(crate) live_frames: u32,
    pub(crate) late_streak: u32,
    pub(crate) up_size: UpSize,
    pub(crate) chain: Option<((u32, UpSize), Instant)>,
    pub(crate) told_lowered: Option<(u32, UpSize)>,
    pub(crate) stats: std::cell::RefCell<Stats>,
    pub(crate) log_stats: bool,
    pub(crate) told_stages: Option<(Option<(u32, u32)>, u32, bool)>,
    pub(crate) last_swap: Option<Instant>,
}

impl OutputStage {
    pub(crate) fn new(rtx: Option<Rtx>, live_frames: u32) -> Self {
        Self {
            rtx,
            #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
            target: None,
            up: None,
            frames: None,
            hdr: None,
            live_frames,
            late_streak: 0,
            up_size: UpSize::Screen,
            chain: None,
            told_lowered: None,
            stats: Default::default(),
            log_stats: std::env::var_os("HOLO_FRAME_LOG").is_some(),
            told_stages: None,
            last_swap: None,
        }
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub(crate) fn target_info(&self) -> Option<(glow::Framebuffer, u32, u32)> {
        self.target.as_ref().map(|t| (t.fbo, t.w, t.h))
    }

    pub(crate) fn reset_adaptive(&mut self, frames: u32) {
        self.live_frames = frames;
        self.late_streak = 0;
        self.up_size = UpSize::Screen;
    }

    pub(crate) fn reset_look_adaptive(&mut self, frames: u32) {
        self.live_frames = frames;
        self.late_streak = 0;
        self.up_size = UpSize::Screen;
        self.told_lowered = None;
        self.last_swap = None;
    }

    pub(crate) fn fit_rtx_stages(&mut self, opts: &mut Options, video: (u32, u32), note: &dyn Fn(Note)) {
        let (vw, vh) = video;
        let (aw, ah) = opts.size;
        let Some(r) = &self.rtx else { return };
        let want_frames = opts.frames >= 2 && r.vfx.can_generate_frames() && vw > 0;
        if self.frames.as_ref().is_some_and(|f| !want_frames || (f.w, f.h) != (vw, vh)) {
            let f = self.frames.take().unwrap();
            for p in [f.prev, f.cur, f.mid] {
                r.cuda.free(p);
            }
        }
        if want_frames && self.frames.is_none() {
            match make_frames(r, vw, vh) {
                Ok(f) => self.frames = Some(f),
                Err(e) => {
                    note(Note::Said(format!(
                        "NVIDIA's frame generation won't run on this card ({e}), so this plays without the extra frames"
                    )));
                    opts.frames = 0;
                }
            }
        }
        let want_up = match self.up_size {
            UpSize::Screen => rtx_upscale_size(opts.vsr, (vw, vh), (aw, ah)),
            UpSize::P1440 => rtx_upscale_size(opts.vsr, (vw, vh), area_of_height((aw, ah), 1440)),
            UpSize::Video => None,
        };
        if self.up.as_ref().map(|u| (u.w, u.h)) != want_up {
            if let Some(u) = self.up.take() {
                r.cuda.free(u.input);
                r.cuda.free(u.output);
            }
            if let Some(out) = want_up {
                match make_upscaler(r, opts.quality, (vw, vh), out) {
                    Ok(u) => self.up = Some(u),
                    Err(e) => note(Note::Said(format!("RTX Video Super Resolution won't run ({e})"))),
                }
            }
        }
        let out = self.up.as_ref().map(|u| (u.w, u.h)).unwrap_or((vw, vh));
        let want_hdr = opts.hdr.filter(|_| vw > 0 && vh > 0);
        if self.hdr.as_ref().is_some_and(|t| want_hdr.is_none() || (t.w, t.h) != out) {
            let t = self.hdr.take().unwrap();
            r.cuda.free(t.input);
            r.cuda.free(t.output);
        }
        if let (Some(nits), None) = (want_hdr, &self.hdr) {
            match make_hdr(r, nits, out.0, out.1) {
                Ok(t) => self.hdr = Some(t),
                Err(e) => {
                    note(Note::Said(format!("RTX Video HDR won't run ({e}), so this plays without HDR")));
                    opts.hdr = None;
                }
            }
        }
    }

    pub(crate) fn has_active_rtx(&self) -> bool {
        self.rtx.is_some() && (self.frames.is_some() || self.up.is_some() || self.hdr.is_some())
    }

    fn rtx_input_ptr(&self) -> Option<DevPtr> {
        match &self.frames {
            Some(f) => Some(f.cur),
            None => match (&self.up, &self.hdr) {
                (Some(u), _) => Some(u.input),
                (None, Some(th)) => Some(th.input),
                (None, None) => None,
            },
        }
    }

    /// Runs RTX FrameGen (if active), VSR/HDR download & publish, and adaptive step-down
    /// when the card misses its frame budget three frames in a row.
    #[allow(clippy::too_many_arguments)]
    fn run_rtx_pipeline(
        &mut self,
        now: DevPtr,
        w: u32,
        h: u32,
        shared: &Shared,
        start: Instant,
        begin: Instant,
        fresh: bool,
        opts: &mut Options,
        video: (u32, u32),
        fps: f64,
        speed: f64,
        paused: bool,
        note: &dyn Fn(Note),
        refit: impl FnOnce(&mut Self, &mut Options) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut late_plan = None;
        if let Some(f) = &self.frames {
            let period = if fps > 0.0 { 1.0 / (fps * speed.max(0.01)) } else { 0.0 };
            let mut made = 0;
            let mut waited = Duration::ZERO;
            if fresh && f.have_prev && !paused && period > 0.0 {
                let n = frames_for(self.live_frames, fps * speed, None);
                let step = Duration::from_secs_f64(period / n as f64);
                made = n;
                for k in 1..n {
                    let t_gen = Instant::now();
                    f.effect.set_f32("Timestep", k as f32 / n as f32)?;
                    f.effect.run()?;
                    self.stats.borrow_mut().gen_t += t_gen.elapsed();
                    self.publish_mem(shared, f.mid, w, h, note)?;
                    let t_wait = Instant::now();
                    if !wait_until(start + step * k) {
                        self.stats.borrow_mut().late += 1;
                    }
                    waited += t_wait.elapsed();
                }
            }
            self.publish_mem(shared, f.cur, w, h, note)?;
            if made > 0 {
                let work = (begin.elapsed().saturating_sub(waited)).as_secs_f64() * 1000.0;
                let slot = period * 1000.0;
                self.late_streak = if work > slot * 0.95 { self.late_streak + 1 } else { 0 };
                if self.late_streak >= 3 {
                    let sizes = Self::up_sizes(video, opts.size);
                    if let Some(plan) = plan_when_late(opts.give_way, self.live_frames, self.up_size, sizes, work, slot) {
                        late_plan = Some((plan, (self.live_frames, self.up_size)));
                    }
                }
            }
            if fresh {
                let r = self.rtx.as_ref().ok_or("no RTX")?;
                r.cuda.copy(f.prev, f.cur, (w * h * 4) as usize)?;
                self.frames.as_mut().unwrap().have_prev = true;
            }
        } else {
            self.publish_mem(shared, now, w, h, note)?;
        }
        if let Some((plan, was)) = late_plan {
            self.live_frames = plan.pictures;
            self.late_streak = 0;
            if plan.size != was.1 {
                self.up_size = plan.size;
                refit(self, opts)?;
            }
            note(Note::Said(format!(
                "the card can't keep up: {} pictures for each video frame, enlarging {:?}",
                plan.pictures, plan.size
            )));
            let first = self.chain.map_or(was, |(c, _)| c);
            self.chain = Some((first, Instant::now()));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn process_rgba(
        &mut self,
        rgba: &[u8],
        w: u32,
        h: u32,
        shared: &Shared,
        begin: Instant,
        fresh: bool,
        opts: &mut Options,
        video: (u32, u32),
        fps: f64,
        speed: f64,
        paused: bool,
        note: &dyn Fn(Note),
    ) -> Result<bool, String> {
        let Some(r) = &self.rtx else {
            return Ok(false);
        };
        let Some(now) = self.rtx_input_ptr() else {
            return Ok(false);
        };
        {
            let mut st = self.stats.borrow_mut();
            st.draws += 1;
            st.fresh += u32::from(fresh);
        }
        let start = Instant::now();
        let t_copy = Instant::now();
        r.cuda.upload(now, rgba)?;
        self.stats.borrow_mut().copy += t_copy.elapsed();

        self.run_rtx_pipeline(now, w, h, shared, start, begin, fresh, opts, video, fps, speed, paused, note, |s, opts| {
            s.fit_rtx_stages(opts, video, note);
            Ok(())
        })?;
        Ok(true)
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub(crate) fn fit(
        &mut self,
        gl: &glow::Context,
        opts: &mut Options,
        video: (u32, u32),
        note: &dyn Fn(Note),
    ) -> Result<bool, String> {
        let mut target_changed = false;
        let (vw, vh) = video;
        let (aw, ah) = opts.size;
        let cuda = self.rtx.as_ref().map(|r| &r.cuda);
        let want = draw_size(self.rtx.is_some(), opts.app_scales, (vw, vh), (aw, ah));
        if self.target.as_ref().map(|t| (t.w, t.h)) != want {
            if let Some(t) = self.target.take() {
                drop_target(gl, cuda, t);
            }
            if let Some((w, h)) = want {
                self.target = Some(target(gl, cuda, w, h)?);
                target_changed = true;
            }
        }
        if self.rtx.is_none() {
            return Ok(target_changed);
        }
        self.fit_rtx_stages(opts, video, note);
        let now = (
            self.up.as_ref().map(|u| (u.w, u.h)),
            if self.frames.is_some() { self.live_frames } else { 0 },
            self.hdr.is_some(),
        );
        if self.told_stages != Some(now) && vw > 0 {
            self.told_stages = Some(now);
            let up = now.0.map_or("off".to_string(), |(w, h)| format!("on, {vw}x{vh} to {w}x{h}"));
            let fr = if now.1 > 0 { format!("on, {}x", now.1) } else { "off".into() };
            note(Note::Said(format!(
                "stages: RTX upscale {up}; RTX frames {fr}; RTX HDR {}; player draws {}x{}{}",
                if now.2 { "on" } else { "off" },
                self.target.as_ref().map_or(0, |t| t.w),
                self.target.as_ref().map_or(0, |t| t.h),
                if self.rtx.is_some() { " (NVIDIA libraries loaded)" } else { " (no NVIDIA libraries)" }
            )));
        }
        Ok(target_changed)
    }

    pub(crate) fn report_stats(&mut self, note: &dyn Fn(Note)) {
        let mut st = self.stats.borrow_mut();
        if !self.log_stats {
            *st = Stats::default();
            return;
        }
        let since = *st.since.get_or_insert_with(Instant::now);
        if !st.line_due(true, Instant::now()) {
            return;
        }
        let secs = since.elapsed().as_secs_f64();
        let per = |d: Duration| if st.draws > 0 { d.as_secs_f64() * 1000.0 / st.draws as f64 } else { 0.0 };
        if st.draws > 0 {
            #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
            let out = self.up.as_ref().map(|u| (u.w, u.h)).or(self.target.as_ref().map(|t| (t.w, t.h))).unwrap_or((0, 0));
            #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
            let out = self.up.as_ref().map(|u| (u.w, u.h)).unwrap_or((0, 0));
            note(Note::Said(format!(
                "stats {secs:.1}s: draws {:.1}/s ({:.1}/s new), pictures shown {:.1}/s; ms per draw: copy {:.2} frames {:.2} upscale {:.2} hdr {:.2} download {:.2} pace-wait {:.2} total {:.2} (worst {:.1}); late slots {}; {}x per frame; output {}x{}{}",
                st.draws as f64 / secs,
                st.fresh as f64 / secs,
                st.shown as f64 / secs,
                per(st.copy),
                per(st.gen_t),
                per(st.up),
                per(st.hdr),
                per(st.dl),
                per(st.swap),
                per(st.total),
                st.worst.as_secs_f64() * 1000.0,
                st.late,
                self.live_frames.max(1),
                out.0,
                out.1,
                if self.hdr.is_some() { " HDR" } else { "" }
            )));
        }
        *st = Stats { since: Some(Instant::now()), ..Default::default() };
    }

    pub(crate) fn check_chain(&mut self, note: &dyn Fn(Note)) {
        if let Some((from, at)) = self.chain
            && at.elapsed() > Duration::from_millis(1500)
        {
            self.chain = None;
            let now = (self.live_frames, self.up_size);
            if now != from && note_due(self.told_lowered, now) {
                self.told_lowered = Some(self.told_lowered.map_or(now, |t| {
                    (t.0.min(now.0), if now.1 == UpSize::Screen { t.1 } else { now.1 })
                }));
                note(Note::Lowered(lowered_note(from, Plan { pictures: now.0, size: now.1 })));
            }
        }
    }

    pub(crate) fn up_sizes(video: (u32, u32), area: (u32, u32)) -> UpSizes {
        let (vw, vh) = video;
        let px = |a: (u32, u32)| rtx_upscale_size(true, (vw, vh), a).map_or((vw * vh) as f64, |(w, h)| w as f64 * h as f64);
        UpSizes { screen: px(area), p1440: px(area_of_height(area, 1440)), video: (vw * vh) as f64 }
    }

    /// Consumes the frame already drawn into `self.target`, applying RTX FrameGen / VSR / HDR
    /// (or direct `glReadPixels`) and publishing `Note::Frame`.
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn process_target(
        &mut self,
        gl: &glow::Context,
        shared: &Shared,
        begin: Instant,
        fresh: bool,
        opts: &mut Options,
        video: (u32, u32),
        fps: f64,
        speed: f64,
        paused: bool,
        note: &dyn Fn(Note),
    ) -> Result<(), String> {
        let Some(t) = &self.target else {
            return Ok(());
        };
        {
            let mut st = self.stats.borrow_mut();
            st.draws += 1;
            st.fresh += u32::from(fresh);
        }
        let Some(r) = &self.rtx else {
            self.publish_fbo(gl, shared, t.fbo, t.w, t.h, note);
            return Ok(());
        };
        let start = Instant::now();
        let shared_res = t.shared.ok_or("no RTX texture")?;
        let (w, h) = (t.w, t.h);
        let Some(now) = self.rtx_input_ptr() else {
            self.publish_fbo(gl, shared, t.fbo, t.w, t.h, note);
            return Ok(());
        };
        let t_copy = Instant::now();
        let mut res = [shared_res];
        r.cuda.map(&mut res)?;
        let copied = r.cuda.array(shared_res).and_then(|a| r.cuda.texture_to_memory(a, now, (w * 4) as usize, (w * 4) as usize, h as usize));
        r.cuda.unmap(&mut res)?;
        copied?;
        self.stats.borrow_mut().copy += t_copy.elapsed();

        self.run_rtx_pipeline(now, w, h, shared, start, begin, fresh, opts, video, fps, speed, paused, note, |s, opts| {
            s.fit(gl, opts, video, note)?;
            Ok(())
        })
    }

    fn publish_mem(&self, shared: &Shared, from: DevPtr, w: u32, h: u32, note: &dyn Fn(Note)) -> Result<(), String> {
        let r = self.rtx.as_ref().ok_or("no RTX")?;
        let (src, ow, oh) = match &self.up {
            Some(u) => {
                let t_up = Instant::now();
                if from != u.input {
                    r.cuda.copy(u.input, from, (w * h * 4) as usize)?;
                }
                u.effect.run()?;
                self.stats.borrow_mut().up += t_up.elapsed();
                (u.output, u.w, u.h)
            }
            None => (from, w, h),
        };
        let (src, hdr) = match &self.hdr {
            Some(t) if (t.w, t.h) == (ow, oh) => {
                let t_hdr = Instant::now();
                if src != t.input {
                    r.cuda.copy(t.input, src, (ow * oh * 4) as usize)?;
                }
                t.effect.run()?;
                self.stats.borrow_mut().hdr += t_hdr.elapsed();
                (t.output, true)
            }
            _ => (src, false),
        };
        let mut buf = Self::buffer(shared, ow, oh);
        let t_dl = Instant::now();
        r.cuda.download(&mut buf, src)?;
        self.stats.borrow_mut().dl += t_dl.elapsed();
        self.publish(shared, Frame { w: ow, h: oh, rgba: buf, hdr, texture: None, yuv: None }, note);
        Ok(())
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    fn publish_fbo(&self, gl: &glow::Context, shared: &Shared, fbo: glow::Framebuffer, w: u32, h: u32, note: &dyn Fn(Note)) {
        let mut buf = Self::buffer(shared, w, h);
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(fbo));
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            gl.read_pixels(0, 0, w as i32, h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut buf)));
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
        }
        self.publish(shared, Frame { w, h, rgba: buf, hdr: false, texture: None, yuv: None }, note);
    }

    fn buffer(shared: &Shared, w: u32, h: u32) -> Vec<u8> {
        let n = (w * h * 4) as usize;
        let mut b = shared.spare.lock().unwrap().pop().unwrap_or_default();
        b.resize(n, 0);
        b
    }

    pub(crate) fn publish(&self, shared: &Shared, f: Frame, note: &dyn Fn(Note)) {
        self.stats.borrow_mut().shown += 1;
        // 2-slot FIFO prevents phase-boundary overwrites when a display-paced UI (24/60 Hz
        // CADisplayLink / Choreographer) ticks slightly out of phase with the audio-clock
        // video thread, while capping queue depth at 2 so A/V latency never drifts.
        let dropped = {
            let mut q = shared.frames.lock().unwrap();
            let old = if q.len() >= 2 {
                shared.overwrites.fetch_add(1, AtomicOrdering::Relaxed);
                q.pop_front()
            } else {
                None
            };
            q.push_back(f);
            old
        };
        if let Some(o) = dropped && !o.rgba.is_empty() {
            let mut spare = shared.spare.lock().unwrap();
            if spare.len() < 3 {
                spare.push(o.rgba);
            }
        }
        note(Note::Frame);
    }

    pub(crate) fn pace_swap(&mut self, pace: Duration) {
        let now = Instant::now();
        let next = match self.last_swap {
            Some(last) if now < last + pace * 2 => last + pace,
            _ => now,
        };
        let t = Instant::now();
        wait_until(next);
        self.stats.borrow_mut().swap += t.elapsed();
        self.last_swap = Some(next);
    }

    pub(crate) fn record_frame(&mut self, begin: Instant, note: &dyn Fn(Note)) {
        {
            let mut st = self.stats.borrow_mut();
            let took = begin.elapsed();
            st.total += took;
            st.worst = st.worst.max(took);
        }
        self.report_stats(note);
    }

    /// Waits for the screen refresh pace (if active), records frame time, and emits periodic stats.
    /// Returns `true` if a pace sleep occurred.
    pub(crate) fn pace_and_record(&mut self, pace: Option<Duration>, begin: Instant, note: &dyn Fn(Note)) -> bool {
        let slept = if let Some(p) = pace {
            self.pace_swap(p);
            true
        } else {
            false
        };
        self.record_frame(begin, note);
        slept
    }

    pub(crate) fn release_rtx(&mut self) {
        if let Some(r) = &self.rtx {
            if let Some(f) = self.frames.take() {
                for p in [f.prev, f.cur, f.mid] {
                    r.cuda.free(p);
                }
            }
            if let Some(u) = self.up.take() {
                r.cuda.free(u.input);
                r.cuda.free(u.output);
            }
            if let Some(t) = self.hdr.take() {
                r.cuda.free(t.input);
                r.cuda.free(t.output);
            }
        }
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub(crate) fn release(&mut self, gl: &glow::Context) {
        let cuda = self.rtx.as_ref().map(|r| &r.cuda);
        if let Some(t) = self.target.take() {
            drop_target(gl, cuda, t);
        }
        self.release_rtx();
    }
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
struct Player<'a> {
    /// The picture's size or stages changed: draw the current frame again (a paused video would stay black).
    redraw: bool,
    /// The file's tracks as last told to the app.
    tracks: Vec<TrackInfo>,
    /// The subtitle the app wants, held until mpv has the file open (see `subqueue`).
    subs: crate::subqueue::SubQueue,
    /// Formats the player library can't decode (see unplayable_formats).
    missing: Vec<&'static str>,
    /// Smooth motion: how often the screen refreshes.
    pace: Option<Duration>,
    gl: glow::Context,
    mpv: Mpv,
    stage: OutputStage,
    opts: Options,
    shared: Arc<Shared>,
    note: &'a dyn Fn(Note),
    video: (u32, u32),
    fps: f64,
    speed: f64,
    paused: bool,
    /// mpv's last track list (text) and whether the first start of playback was checked against it.
    track_json: String,
    video_checked: bool,
    /// mpv says it waits for the network cache.
    cache_wait: bool,
    /// mpv's `core-idle`: nothing is being shown or played yet (at the start, after a seek, or
    /// while it waits). True before the first property arrives.
    core_idle: bool,
    state: PlaybackState,
    notifier: StateNotifier,
    ended: bool,
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn run(opts: Options, tx: Sender<In>, rx: Receiver<In>, shared: Arc<Shared>, note: &dyn Fn(Note)) -> Result<(), String> {
    let (display, _ctx, gl, rtx) = init_rtx_and_gl(&opts.host, opts.rtx.as_deref(), note)?;
    let mut mpv = Mpv::new(opts.mpv_lib.as_deref())?;
    let has = |n: &str| opts.set.iter().any(|(k, _)| k == n);
    // The app draws the controls and takes the keys; mpv only plays.
    for (k, v) in [
        ("vo", "libmpv"),
        ("idle", "once"),
        ("keep-open", "no"),
        ("osc", "no"),
        ("osd-level", "0"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("hwdec", "auto-safe"),
        ("terminal", "no"),
    ] {
        if k == "vo" {
            mpv.set_option(k, v)?;
        } else if !has(k) && let Err(e) = mpv.set_option(k, v) {
            // A build without that part (the Mac's has no on-screen controls to turn off)
            // still plays.
            note(Note::Said(format!("skipped: {e}")));
        }
    }
    // HOLO_MPV_LOG=<file>: mpv's own log, for finding out why a video won't play;
    // HOLO_MPV_OPTS="--a=b --c": more mpv options, for trying things.
    if let Some(f) = std::env::var_os("HOLO_MPV_LOG") {
        let _ = mpv.set_option("log-file", &f.to_string_lossy());
    }
    let mut extra_lists = vec![];
    if let Some(extra) = std::env::var_os("HOLO_MPV_OPTS") {
        let args: Vec<String> = extra.to_string_lossy().split_whitespace().map(String::from).collect();
        let (set, lists) = mpv_options(&args);
        extra_lists = lists;
        for (k, v) in set {
            if let Err(e) = mpv.set_option(&k, &v) {
                note(Note::Said(e));
            }
        }
    }
    if opts.start_ms > 0 {
        mpv.set_option("start", &format!("{}", opts.start_ms as f64 / 1000.0))?;
    }
    if !opts.title.is_empty() {
        mpv.set_option("force-media-title", &opts.title)?;
    }
    for (k, v) in &opts.set {
        if !matches!(k.as_str(), "vo" | "force-window" | "input-ipc-server" | "osc") && mpv.set_option(k, v).is_err() {
            note(Note::Said(format!("mpv refused --{k}={v}")));
        }
    }
    mpv.initialize()?;
    for (k, how, v) in opts.lists.iter().chain(&extra_lists) {
        if let Err(e) = mpv.command(&["change-list", k, how, v]) {
            note(Note::Said(e));
        }
    }
    for (name, kind) in [
        ("dwidth", Kind::Int),
        ("dheight", Kind::Int),
        ("time-pos", Kind::Double),
        ("duration", Kind::Double),
        ("pause", Kind::Flag),
        ("paused-for-cache", Kind::Flag),
        ("core-idle", Kind::Flag),
        ("seeking", Kind::Flag),
        ("container-fps", Kind::Double),
        ("estimated-vf-fps", Kind::Double),
        ("speed", Kind::Double),
        ("current-tracks/video/codec", Kind::Str),
        ("track-list", Kind::Str),
    ] {
        mpv.observe(name, kind);
    }
    let t = tx.clone();
    mpv.on_wakeup(move || {
        let _ = t.send(In::Mpv);
    });
    let t = tx.clone();
    mpv.start_drawing(get_proc, &*display as *const VideoDisplay as *mut c_void, move || {
        let _ = t.send(In::Draw);
    })?;
    mpv.command(&["loadfile", &opts.url])?;
    let live_frames = opts.frames;
    let missing = unplayable_formats(&mpv.get_string("decoder-list").unwrap_or_default());
    if !missing.is_empty() {
        note(Note::Said(format!("the player library can't decode {missing:?}")));
    }
    let mut p = Player {
        missing,
        gl,
        mpv,
        stage: OutputStage::new(rtx, live_frames),
        opts,
        shared,
        note,
        video: (0, 0),
        fps: 0.0,
        speed: 1.0,
        paused: false,
        track_json: String::new(),
        video_checked: false,
        cache_wait: false,
        core_idle: true,
        state: PlaybackState::default(),
        notifier: StateNotifier::new(),
        ended: false,
        pace: None,
        tracks: Vec::new(),
        subs: Default::default(),
        redraw: false,
    };
    p.pace = screen_pace(&p.opts.set);
    let result = p.serve(&rx);
    p.release();
    result
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
impl Player<'_> {
    fn serve(&mut self, rx: &Receiver<In>) -> Result<(), String> {
        while let Ok(msg) = rx.recv() {
            match msg {
                In::Ctl(Ctl::Stop) => break,
                In::Ctl(c) => self.control(c)?,
                In::Mpv => {
                    if self.events()? {
                        break;
                    }
                }
                In::Draw => {
                    if self.mpv.frame_waiting() {
                        self.render()?;
                    }
                }
            }
        }
        Ok(())
    }

    fn control(&mut self, c: Ctl) -> Result<(), String> {
        if let Ctl::Look(l) = c {
            return self.change_look(l);
        }
        let m = &self.mpv;
        let r = match c {
            Ctl::Pause(p) => m.command(&["set", "pause", if p { "yes" } else { "no" }]),
            Ctl::Seek(ms) => m.command(&["seek", &format!("{}", ms as f64 / 1000.0), "absolute"]),
            Ctl::Speed(s) => m.command(&["set", "speed", &format!("{s}")]),
            Ctl::Volume(v) => m.command(&["set", "volume", &format!("{}", (v.clamp(0.0, 1.0) * 100.0).round())]),
            // A subtitle asked for before the file is open waits for it (mpv refuses it until then).
            Ctl::Subtitle(w) => match self.subs.ask(w) {
                Some(w) => self.show_subtitle(w),
                None => Ok(()),
            },
            Ctl::Track(kind, id) => {
                let (prop, value) = (if kind == TrackKind::Sub { "sid" } else { "aid" }, id.map_or("no".to_string(), |i| i.to_string()));
                (self.note)(Note::Said(format!("track: set {prop} {value}")));
                m.command(&["set", prop, &value])
            }
            Ctl::Size(w, h) => {
                // A different size is a real change: the card gets another try at the full set.
                if self.opts.size != (w.max(2), h.max(2)) {
                    self.stage.reset_adaptive(self.opts.frames);
                }
                self.opts.size = (w.max(2), h.max(2));
                self.fit()?;
                // Redraw at the new size even while paused.
                self.render()
            }
            Ctl::Background(_) => Ok(()),
            Ctl::GiveWay(w) => {
                if self.opts.give_way != w {
                    self.opts.give_way = w;
                    self.stage.told_lowered = None;
                    self.stage.reset_adaptive(self.opts.frames);
                    self.fit()?;
                }
                Ok(())
            }
            Ctl::Stop | Ctl::Look(_) => Ok(()),
        };
        if let Err(e) = r {
            (self.note)(Note::Said(e));
        }
        Ok(())
    }

    /// Asks mpv to show `wish` (a file, or none). A refusal is kept for the next restart of playback.
    fn show_subtitle(&mut self, wish: crate::subqueue::Wish) -> Result<(), String> {
        let r = match &wish {
            Some(f) => self.mpv.command(&["sub-add", &f.to_string_lossy(), "select"]),
            None => self.mpv.command(&["set", "sid", "no"]),
        };
        if r.is_err() {
            self.subs.refused(wish);
        }
        r
    }

    /// Applies new picture settings to the video playing: mpv's own options now, the NVIDIA
    /// stages built or freed by `fit`, and the picture drawn again so a paused video shows it.
    fn change_look(&mut self, l: LookCtl) -> Result<(), String> {
        for (k, v) in &l.set {
            if let Err(e) = self.mpv.command(&["set", k, v]) {
                (self.note)(Note::Said(e));
            }
            match self.opts.set.iter_mut().find(|(n, _)| n == k) {
                Some(slot) => slot.1 = v.clone(),
                None => self.opts.set.push((k.clone(), v.clone())),
            }
        }
        for (k, how, v) in &l.lists {
            if let Err(e) = self.mpv.command(&["change-list", k, how, v]) {
                (self.note)(Note::Said(e));
            }
        }
        (self.note)(Note::Said(format!(
            "look changed while playing: mpv set {:?}, lists {:?}, RTX upscale {}, frames {}, HDR {:?}, app scales {}",
            l.set, l.lists, l.vsr, l.frames, l.hdr, l.app_scales
        )));
        for name in ["glsl-shaders", "interpolation", "video-sync"] {
            let now = self.mpv.get_string(name).unwrap_or_default();
            (self.note)(Note::Said(format!("mpv now has {name} = {now:?}")));
        }
        let has_rtx = self.stage.rtx.is_some();
        self.opts.vsr = l.vsr && has_rtx;
        self.opts.frames = if has_rtx { l.frames } else { 0 };
        self.opts.hdr = l.hdr.filter(|_| has_rtx);
        self.opts.app_scales = l.app_scales;
        self.stage.reset_look_adaptive(self.opts.frames);
        self.pace = screen_pace(&self.opts.set);
        self.fit()?;
        self.render()
    }

    /// Reads mpv's news; true when the video is over.
    fn events(&mut self) -> Result<bool, String> {
        while let Some(e) = self.mpv.next_event() {
            match e {
                Event::Shutdown => return Ok(true),
                Event::Ended(None) => {
                    self.ended = true;
                    (self.note)(Note::Ended);
                    return Ok(true);
                }
                Event::Ended(Some(why)) => {
                    // Nothing to play because the only picture is one it cannot decode: say that.
                    let why = if dropped_video(&self.track_json).is_some() { CANT_SHOW.to_string() } else { why };
                    (self.note)(Note::Failed(why));
                    return Ok(true);
                }
                Event::Property(name, v) => match (name.as_str(), v) {
                    ("current-tracks/video/codec", Value::Str(codec)) => {
                        if let Some(why) = format_advice(&codec, &self.missing) {
                            (self.note)(Note::Failed(why));
                            return Ok(true);
                        }
                    }
                    ("dwidth", Value::Int(w)) => self.video.0 = w as u32,
                    ("dheight", Value::Int(h)) => self.video.1 = h as u32,
                    ("dwidth" | "dheight", Value::None) => self.video = (0, 0),
                    ("time-pos", Value::Double(t)) => self.state.pos_ms = (t * 1000.0) as i64,
                    ("duration", Value::Double(t)) => self.state.dur_ms = (t * 1000.0) as i64,
                    ("pause", Value::Flag(p)) => self.paused = p,
                    ("paused-for-cache", Value::Flag(b)) => self.cache_wait = b,
                    ("core-idle", Value::Flag(b)) => self.core_idle = b,
                    ("container-fps", Value::Double(f)) if f > 0.0 => self.fps = f,
                    ("estimated-vf-fps", Value::Double(f)) if self.fps <= 0.0 => self.fps = f,
                    ("speed", Value::Double(s)) => self.speed = s,
                    ("track-list", Value::Str(json)) => {
                        self.track_json = json.clone();
                        let tracks = parse_track_list(&json);
                        if tracks != self.tracks {
                            (self.note)(Note::Said(format!("tracks in the file: {tracks:?}")));
                            self.tracks = tracks.clone();
                            (self.note)(Note::Tracks(tracks));
                        }
                    }
                    _ => {}
                },
                Event::FileLoaded => {
                    if let Some(w) = self.subs.file_loaded() {
                        if let Err(e) = self.show_subtitle(w) {
                            (self.note)(Note::Said(e));
                        }
                    }
                }
                Event::Seek | Event::Restart => {
                    if let Some(f) = &mut self.stage.frames {
                        f.have_prev = false;
                    }
                    if matches!(e, Event::Restart) {
                        if let Some(w) = self.subs.retry() {
                            if let Err(e) = self.show_subtitle(w) {
                                (self.note)(Note::Said(e));
                            }
                        }
                    }
                    // The first time playback has really started the decoders are up: a picture
                    // track that is still not in use is one this computer cannot decode. (Asked at
                    // the start of the file it would be a false alarm: nothing is selected yet.)
                    if matches!(e, Event::Restart) && !std::mem::replace(&mut self.video_checked, true) {
                        let now = self.mpv.get_string("track-list").unwrap_or_else(|| self.track_json.clone());
                        if let Some(codec) = dropped_video(&now) {
                            (self.note)(Note::Said(format!("the player library could not open the {codec} picture; the window would stay black")));
                            (self.note)(Note::Failed(CANT_SHOW.to_string()));
                            return Ok(true);
                        }
                    }
                }
                Event::Other => {}
            }
        }
        self.state.playing = !self.paused;
        self.state.buffering = is_waiting(self.paused, self.cache_wait, self.core_idle);
        self.state.w = self.video.0;
        self.state.h = self.video.1;
        self.tell();
        self.fit()?;
        if std::mem::take(&mut self.redraw) {
            self.render()?;
        }
        Ok(false)
    }

    /// Tells the app where playback is: at once when it starts, stops or changes size,
    /// the position at most four times a second.
    fn tell(&mut self) {
        self.notifier.notify(self.state, self.note);
    }

    /// Makes the textures and effects match the video and the area.
    fn fit(&mut self) -> Result<(), String> {
        if self.stage.fit(&self.gl, &mut self.opts, self.video, self.note)? {
            self.redraw = true;
        }
        Ok(())
    }

    /// Tells mpv the picture is on screen. With smooth motion mpv keeps time by these, one
    /// per screen refresh, so they wait for the next refresh; drawing off screen, nothing
    /// else would hold them back and the video would race.
    fn swap(&mut self) {
        if let Some(pace) = self.pace {
            self.stage.pace_swap(pace);
        }
        self.mpv.swapped();
    }

    /// Draws mpv's frame and hands it (enlarged, and with the frames between) to the app.
    fn render(&mut self) -> Result<(), String> {
        let start = Instant::now();
        let r = self.render_inner();
        self.stage.record_frame(start, self.note);
        r
    }

    fn render_inner(&mut self) -> Result<(), String> {
        let begin = Instant::now();
        self.stage.check_chain(self.note);
        let Some((fbo, w, h)) = self.stage.target_info() else {
            return Ok(());
        };
        let fresh = self.mpv.next_is_new();
        self.mpv.draw(fbo.0.get(), w as i32, h as i32, false)?;
        self.stage.process_target(
            &self.gl,
            &self.shared,
            begin,
            fresh,
            &mut self.opts,
            self.video,
            self.fps,
            self.speed,
            self.paused,
            self.note,
        )?;
        self.swap();
        Ok(())
    }

    /// Lets go of everything on the card, with OpenGL still current.
    fn release(&mut self) {
        self.mpv.stop_drawing();
        self.stage.release(&self.gl);
        let _ = self.ended;
    }
}

/// How often to hand pictures over when mpv paces the video to the screen (smooth motion,
/// `video-sync=display-...`): the screen's rate from `display-fps-override`, else 60.
/// The size mpv draws at: the video's own when RTX or the app enlarges it afterwards
/// (none until the video's size is known), else the area's, with the video fitted in.
pub(crate) fn draw_size(rtx: bool, app_scales: bool, video: (u32, u32), area: (u32, u32)) -> Option<(u32, u32)> {
    if rtx || app_scales {
        (video.0 > 0 && video.1 > 0).then_some(video)
    } else {
        Some(area)
    }
}

pub fn screen_pace(set: &[(String, String)]) -> Option<Duration> {
    let get = |k: &str| set.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    if !get("video-sync").is_some_and(|v| v.starts_with("display-")) {
        return None;
    }
    let hz = get("display-fps-override").and_then(|v| v.parse::<f64>().ok()).filter(|h| *h >= 1.0).unwrap_or(60.0);
    Some(Duration::from_secs_f64(1.0 / hz))
}

/// Waits for `t`; false when it had already passed (the picture was late).
pub(crate) fn wait_until(t: Instant) -> bool {
    let now = Instant::now();
    if t > now {
        std::thread::sleep(t - now);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    /// What mpv said for `tracks.mkv` (one video, two sound tracks, one ASS subtitle track).
    const TRACKS_MKV: &str = r#"[{"id":1,"type":"video","src-id":1,"image":false,"albumart":false,"default":false,"forced":false,"dependent":false,"visual-impaired":false,"hearing-impaired":false,"external":false,"selected":true,"main-selection":0,"ff-index":0,"decoder":"h264","decoder-desc":"H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10","codec":"h264","codec-desc":"H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10","codec-profile":"High","demux-w":1280,"demux-h":720,"demux-fps":24.000000,"demux-par":1.000000,"metadata":{"ENCODER":"Lavc61.19.101 libx264","DURATION":"00:00:10.000000000"}},{"id":1,"type":"audio","src-id":2,"lang":"jpn","audio-channels":1,"image":false,"albumart":false,"default":true,"forced":false,"dependent":false,"visual-impaired":false,"hearing-impaired":false,"external":false,"selected":true,"main-selection":0,"ff-index":1,"decoder":"aac","decoder-desc":"AAC (Advanced Audio Coding)","codec":"aac","codec-desc":"AAC (Advanced Audio Coding)","codec-profile":"LC","demux-channel-count":1,"demux-channels":"mono","demux-samplerate":48000,"metadata":{"ENCODER":"Lavc61.19.101 aac","DURATION":"00:00:10.021000000"}},{"id":2,"type":"audio","src-id":3,"lang":"eng","audio-channels":1,"image":false,"albumart":false,"default":false,"forced":false,"dependent":false,"visual-impaired":false,"hearing-impaired":false,"external":false,"selected":false,"ff-index":2,"codec":"aac","demux-channel-count":1,"demux-channels":"unknown1","demux-samplerate":48000,"metadata":{"ENCODER":"Lavc61.19.101 aac","DURATION":"00:00:10.021000000"}},{"id":1,"type":"sub","src-id":4,"lang":"eng","image":false,"albumart":false,"default":false,"forced":false,"dependent":false,"visual-impaired":false,"hearing-impaired":false,"external":false,"selected":false,"ff-index":3,"codec":"ass","metadata":{"ENCODER":"Lavc61.19.101 ass","DURATION":"00:00:09.000000000"}}]"#;

    #[test]
    fn separate_sound_playlists_the_app_added_are_listed_and_its_own_subtitles_are_not() {
        use super::{TrackInfo, TrackKind, parse_track_list};
        // A picture with muxed-in nothing, two sound playlists added by the app (mpv: external, no tags) and a subtitle file added by the app.
        let json = r#"[{"id":1,"type":"video","external":false,"selected":true},
            {"id":1,"type":"audio","external":true,"selected":true,"external-filename":"http://127.0.0.1:1/a/b/index.m3u8"},
            {"id":2,"type":"audio","external":true,"selected":false,"external-filename":"http://127.0.0.1:1/c/d/index.m3u8"},
            {"id":1,"type":"sub","external":true,"selected":true}]"#;
        let t = parse_track_list(json);
        assert_eq!(
            t,
            vec![
                TrackInfo { id: 1, kind: TrackKind::Audio, lang: String::new(), title: String::new(), selected: true, external: true },
                TrackInfo { id: 2, kind: TrackKind::Audio, lang: String::new(), title: String::new(), selected: false, external: true },
            ]
        );
    }

    #[test]
    fn mpvs_track_list_gives_the_files_sound_and_subtitle_tracks() {
        use super::{TrackInfo, TrackKind, parse_track_list};
        let t = parse_track_list(TRACKS_MKV);
        assert_eq!(
            t,
            vec![
                TrackInfo { id: 1, kind: TrackKind::Audio, lang: "jpn".into(), title: String::new(), selected: true, external: false },
                TrackInfo { id: 2, kind: TrackKind::Audio, lang: "eng".into(), title: String::new(), selected: false, external: false },
                TrackInfo { id: 1, kind: TrackKind::Sub, lang: "eng".into(), title: String::new(), selected: false, external: false },
            ],
            "the video track is not one of them"
        );
    }

    #[test]
    fn a_subtitle_the_app_added_is_not_one_of_the_files_tracks() {
        use super::{TrackKind, parse_track_list};
        let json = r#"[{"id":1,"type":"sub","lang":"fre","title":"Signs","external":false,"selected":false},
            {"id":2,"type":"sub","external":true,"selected":true,"title":"x.srt"},
            {"id":3,"type":"sub","external":false,"selected":true}]"#;
        let t = parse_track_list(json);
        assert_eq!(t.iter().map(|t| t.id).collect::<Vec<_>>(), vec![1, 3]);
        assert_eq!((t[0].kind, t[0].title.as_str(), t[0].lang.as_str()), (TrackKind::Sub, "Signs", "fre"));
        assert!(t[1].lang.is_empty() && t[1].selected, "a track with no tag has no language");
    }

    #[test]
    fn nothing_or_nonsense_gives_no_tracks() {
        use super::parse_track_list;
        assert!(parse_track_list("[]").is_empty());
        assert!(parse_track_list("").is_empty());
        assert!(parse_track_list("not json").is_empty());
        assert!(parse_track_list(r#"{"a":1}"#).is_empty());
    }
    #[test]
    fn the_stats_line_waits_for_the_frame_log_switch_and_five_seconds() {
        use super::Stats;
        use std::time::{Duration, Instant};
        let started = Instant::now();
        let st = Stats { since: Some(started), ..Default::default() };
        let later = started + Duration::from_secs(6);
        assert!(!st.line_due(false, later), "no line without the switch");
        assert!(!st.line_due(true, started + Duration::from_secs(2)), "not before five seconds");
        assert!(st.line_due(true, later));
    }

    const FEDORA: &str = r#"[{"codec":"vp9","driver":"vp9","description":"Google VP9"},{"codec":"av1","driver":"libdav1d","description":"dav1d"},{"codec":"h264","driver":"libopenh264","description":"OpenH264"}]"#;
    const FULL: &str = r#"[{"codec":"h264","driver":"h264","description":"H.264"},{"codec":"hevc","driver":"hevc","description":"HEVC"},{"codec":"h264","driver":"libopenh264","description":"OpenH264"}]"#;

    #[test]
    fn a_library_without_h264_and_hevc_is_noticed() {
        use super::unplayable_formats;
        assert_eq!(unplayable_formats(FEDORA), vec!["h264", "hevc"], "OpenH264 can't play what streams use");
        assert!(unplayable_formats(FULL).is_empty());
        assert!(unplayable_formats("").is_empty(), "no list: don't guess");
    }

    /// mpv's real track list for a file whose H.264 picture the Fedora library cannot open
    /// (recorded on the test machine): the video track is there and not selected, sound plays.
    const DROPPED: &str = r#"[{"id":1,"type":"video","src-id":1,"image":false,"albumart":false,"default":false,"external":false,"selected":false,"ff-index":0,"codec":"h264","demux-w":1280,"demux-h":720},{"id":1,"type":"audio","src-id":2,"lang":"jpn","image":false,"albumart":false,"default":true,"external":false,"selected":true,"decoder":"aac","codec":"aac"},{"id":1,"type":"sub","src-id":4,"lang":"eng","image":false,"albumart":false,"external":false,"selected":false,"codec":"ass"}]"#;

    #[test]
    fn a_picture_the_library_cannot_open_is_told_not_left_black() {
        use super::dropped_video;
        assert_eq!(dropped_video(DROPPED).as_deref(), Some("h264"));
        // The same file with its picture playing is left alone.
        assert_eq!(dropped_video(&DROPPED.replacen("\"selected\":false", "\"selected\":true", 1)), None);
        // Sound only, a cover picture, a subtitle the app added, nothing yet, nonsense: no video lost.
        assert_eq!(dropped_video(r#"[{"id":1,"type":"audio","selected":true}]"#), None);
        assert_eq!(dropped_video(r#"[{"id":1,"type":"video","image":true,"albumart":true,"selected":false,"codec":"mjpeg"}]"#), None);
        assert_eq!(dropped_video("[]"), None);
        assert_eq!(dropped_video("not a list"), None);
        assert_eq!(super::CANT_SHOW, "This computer's video player can't show this video's format.");
    }

    #[test]
    fn the_window_waits_from_the_start_until_the_first_picture() {
        use super::is_waiting;
        // The address is known, no frame yet (mpv: core-idle, not paused, no cache wait): waiting.
        assert!(is_waiting(false, false, true), "the black window before the first frame is a wait");
        // Playing: not waiting. Paused by the person: not waiting either.
        assert!(!is_waiting(false, false, false));
        assert!(!is_waiting(true, false, true));
        // The network cache ran dry: waiting, as before.
        assert!(is_waiting(false, true, true));
        assert!(is_waiting(true, true, true));
    }

    #[test]
    fn an_episode_in_a_missing_format_gets_the_fix_in_plain_words() {
        use super::{format_advice, unplayable_formats};
        let missing = unplayable_formats(FEDORA);
        let why = format_advice("h264", &missing).unwrap();
        assert!(why.contains("H.264") && why.contains("sudo dnf swap ffmpeg-free ffmpeg --allowerasing"), "{why}");
        assert_eq!(format_advice("vp9", &missing), None, "formats it can play are left alone");
        assert_eq!(format_advice("h264", &unplayable_formats(FULL)), None);
    }

    #[test]
    fn a_card_out_of_time_drops_straight_to_the_pictures_that_fit() {
        use super::pictures_that_fit;
        // 4K with HDR: about 13 ms for each picture, in a 41.7 ms slot (24 frames a second).
        assert_eq!(pictures_that_fit(2, 27.0, 41.7), None, "two pictures fit with room to spare");
        assert_eq!(pictures_that_fit(3, 38.0, 41.7), None, "just in time is fine");
        assert_eq!(pictures_that_fit(3, 43.0, 41.7), Some(2), "three that take 43 ms don't fit; two do");
        assert_eq!(pictures_that_fit(4, 52.0, 41.7), Some(3), "four at 13 ms each: three fit");
        assert_eq!(pictures_that_fit(5, 75.0, 41.7), Some(2), "five at 15 ms each: only two fit, not four");
        assert_eq!(pictures_that_fit(2, 60.0, 41.7), None, "two is the lowest: below that it is just the video");
    }

    #[test]
    fn the_choice_of_what_gives_way_follows_the_persons_setting() {
        use super::{plan_when_late, GiveWay, Plan, UpSize, UpSizes};
        // A 1080p video on a 4K screen: 8.3 million pixels at full size, 3.7 million at 1440
        // lines, 2.1 million as it is. Measured: about 13-14 ms a picture at 4K with HDR, 6.6 at 1440, 3 as is.
        let sizes = UpSizes { screen: 3840.0 * 2160.0, p1440: 2560.0 * 1440.0, video: 1920.0 * 1080.0 };
        let slot = 41.7;
        // Keep sharpness: four pictures at 14 ms (56) don't fit; two do, at the same size.
        assert_eq!(plan_when_late(GiveWay::Sharpness, 4, UpSize::Screen, sizes, 56.0, slot), Some(Plan { pictures: 2, size: UpSize::Screen }));
        // Keep smooth motion: all four stay, the upscaler goes down to 1440 lines.
        assert_eq!(plan_when_late(GiveWay::SmoothMotion, 4, UpSize::Screen, sizes, 56.0, slot), Some(Plan { pictures: 4, size: UpSize::P1440 }));
        // The card keeps up: nothing changes, either way.
        assert_eq!(plan_when_late(GiveWay::Sharpness, 2, UpSize::Screen, sizes, 27.0, slot), None);
        assert_eq!(plan_when_late(GiveWay::SmoothMotion, 4, UpSize::P1440, sizes, 27.0, slot), None, "after stepping down, fast frames do not step it back up");
        // A 60 a second video leaves 16.7 ms: sharpness can only go to two; smooth motion has to give up the enlargement altogether.
        assert_eq!(plan_when_late(GiveWay::Sharpness, 4, UpSize::Screen, sizes, 56.0, 16.7), Some(Plan { pictures: 2, size: UpSize::Screen }));
        assert_eq!(plan_when_late(GiveWay::SmoothMotion, 4, UpSize::Screen, sizes, 56.0, 16.7), Some(Plan { pictures: 4, size: UpSize::Video }));
        // Even with no enlargement the strength does not fit: smooth motion steps down too.
        assert_eq!(plan_when_late(GiveWay::SmoothMotion, 5, UpSize::Screen, sizes, 80.0, 16.7), Some(Plan { pictures: 4, size: UpSize::Video }));
        // Already at the smallest size and two pictures: nothing left to give.
        assert_eq!(plan_when_late(GiveWay::SmoothMotion, 2, UpSize::Video, sizes, 60.0, 16.7), None);
    }

    #[test]
    fn a_step_down_is_told_once_and_not_again_for_the_same_state() {
        use super::{note_due, UpSize};
        assert!(note_due(None, (2, UpSize::Screen)), "the first time");
        assert!(!note_due(Some((2, UpSize::Screen)), (2, UpSize::Screen)), "the same place again: nothing to say");
        assert!(note_due(Some((3, UpSize::Screen)), (2, UpSize::Screen)), "lower than last told: say it");
        assert!(!note_due(Some((2, UpSize::Screen)), (3, UpSize::Screen)), "higher than last told: nothing lowered");
        assert!(note_due(Some((4, UpSize::Screen)), (4, UpSize::P1440)), "the enlargement went down");
        assert!(!note_due(Some((4, UpSize::P1440)), (4, UpSize::Screen)), "up again is not a lowering");
    }

    #[test]
    fn the_note_names_what_really_changed() {
        use super::{lowered_note, Plan, UpSize};
        let note = |was: (u32, UpSize), pictures, size| lowered_note(was, Plan { pictures, size });
        assert_eq!(note((4, UpSize::Screen), 2, UpSize::Screen), "Smooth motion lowered to 2x: the graphics card can't keep up at this size.");
        assert_eq!(note((4, UpSize::Screen), 4, UpSize::P1440), "Upscaling lowered to 1440p to keep 4x smooth motion.");
        assert_eq!(note((4, UpSize::Screen), 4, UpSize::Video), "Upscaling turned off to keep 4x smooth motion.");
        assert_eq!(note((4, UpSize::Screen), 3, UpSize::Video), "Upscaling turned off and smooth motion lowered to 3x: the graphics card can't keep up.");
        assert_eq!(note((4, UpSize::Screen), 3, UpSize::P1440), "Upscaling lowered to 1440p and smooth motion lowered to 3x: the graphics card can't keep up.");
    }

    #[test]
    fn hdr_aims_at_the_screens_peak_within_what_nvidia_allows() {
        use super::hdr_peak;
        assert_eq!(hdr_peak(None), 1000, "screen unknown: a common HDR peak");
        assert_eq!(hdr_peak(Some(650.6)), 651);
        assert_eq!(hdr_peak(Some(3000.0)), 2000, "TrueHDR goes no higher");
        assert_eq!(hdr_peak(Some(250.0)), 400, "nor lower");
        assert_eq!(hdr_peak(Some(0.0)), 1000, "a zero from Windows means it doesn't know");
    }

    #[test]
    fn rtx_upscales_only_when_it_was_chosen() {
        use super::rtx_upscale_size;
        // RTX chosen: enlarged towards the area, as before.
        assert_eq!(rtx_upscale_size(true, (640, 360), (1920, 1080)), Some((1920, 1080)));
        // On only for HDR: the frames stay the video's size.
        assert_eq!(rtx_upscale_size(false, (640, 360), (1920, 1080)), None);
    }

    #[test]
    fn mpv_draws_at_the_video_size_when_the_app_enlarges_it() {
        use super::draw_size;
        // Plain: the area's size, mpv fits the video into it.
        assert_eq!(draw_size(false, false, (854, 480), (2560, 1440)), Some((2560, 1440)));
        // The app's own upscaler or RTX: the video's size, once it's known.
        assert_eq!(draw_size(false, true, (854, 480), (2560, 1440)), Some((854, 480)));
        assert_eq!(draw_size(true, false, (854, 480), (2560, 1440)), Some((854, 480)));
        assert_eq!(draw_size(false, true, (0, 0), (2560, 1440)), None);
        assert_eq!(draw_size(true, false, (0, 0), (2560, 1440)), None);
    }

    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn reads_mpv_options_and_list_changes() {
        let (set, lists) = mpv_options(&s(&["--interpolation", "--no-osc", "--tscale=oversample", "--glsl-shaders-append=/d/a.glsl", "not-an-option"]));
        assert_eq!(set, [("interpolation", "yes"), ("osc", "no"), ("tscale", "oversample")].map(|(a, b)| (a.to_string(), b.to_string())));
        assert_eq!(lists, [("glsl-shaders".to_string(), "append".to_string(), "/d/a.glsl".to_string())]);
    }

    #[test]
    fn enlarges_to_fill_the_area_at_most_four_times() {
        assert_eq!(upscale_size(1280, 720, 3840, 2160), Some((3840, 2160)));
        assert_eq!(upscale_size(1920, 1080, 1920, 1080), None, "already fills it");
        assert_eq!(upscale_size(1920, 1080, 1280, 720), None, "the area is smaller");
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
    fn smooth_motion_hands_pictures_over_at_the_screens_pace() {
        let set = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        let smooth = set(&[("video-sync", "display-resample"), ("interpolation", "yes"), ("display-fps-override", "144")]);
        assert_eq!(screen_pace(&smooth), Some(Duration::from_secs_f64(1.0 / 144.0)));
        assert_eq!(screen_pace(&set(&[("video-sync", "display-resample")])), Some(Duration::from_secs_f64(1.0 / 60.0)), "60 when the screen's rate is unknown");
        assert_eq!(screen_pace(&set(&[("display-fps-override", "144")])), None, "without smooth motion mpv keeps its own time");
    }

    #[test]
    fn keeps_the_picture_in_shape() {
        assert_eq!(letterbox(1920, 1080, 1920.0, 1200.0), (0.0, 60.0, 1920.0, 1080.0));
        assert_eq!(letterbox(1440, 1080, 1920.0, 1080.0), (240.0, 0.0, 1440.0, 1080.0));
        assert_eq!(letterbox(3840, 2160, 1920.0, 1080.0), (0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(letterbox(0, 0, 800.0, 600.0), (0.0, 0.0, 800.0, 600.0), "nothing yet: the whole area");
    }
}
