//! Windows/Desktop playback engine backed by `holo-player` (`holo-media`, `holo-video-gl`,
//! `holo-av1`), slim LGPL `holo-ffmpeg.dll`, and native Windows WASAPI audio.

#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use crate::engine::{GlContext, OutputStage, VideoDisplay, init_rtx_and_gl, letterbox, screen_pace, wait_until};
use crate::engine::{Ctl, In, LookCtl, Note, Options, Shared, TrackInfo, TrackKind};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use crate::ff::FfD3D11Blitter;
use crate::ff::{
    BufferPool, FfAbortHandle, FfAttachment, FfEvent, FfHwFrame, FfInfo, FfLibrary, FfStream, FfTrack, HOLO_FF_TRACK_AUDIO,
    HOLO_FF_TRACK_SUB,
};
use crate::libass_win::BitmapSubCue;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use crate::wasapi::AudioOutput;
use crate::wasapi::AudioClock;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use crate::wgl_dx::{WglDxInterop, WglDxProcs};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use glow::HasContext;
#[cfg(not(target_arch = "arm"))]
use holo_av1::{Av1Decoder, Av1Frame};
#[cfg(target_arch = "arm")]
pub struct Av1Frame;
#[cfg(target_arch = "arm")]
impl Av1Frame {
    pub fn width(&self) -> u32 { 0 }
    pub fn height(&self) -> u32 { 0 }
    pub fn bpc(&self) -> u8 { 8 }
    pub fn pts_us(&self) -> i64 { 0 }
}
#[cfg(target_arch = "arm")]
pub struct Av1Decoder;
#[cfg(target_arch = "arm")]
impl Av1Decoder {
    pub fn open(_w: u32, _h: u32, _cdef: bool, _delay: u32, _threads: u32) -> Result<Self, String> {
        Err("SW AV1 (rav1d) is not bundled on 32-bit ARMv7".into())
    }
    pub fn decode_packet(&mut self, _data: &[u8], _pts_us: i64, _out: &mut Vec<Av1Frame>) {}
    pub fn drain_eof(&mut self, _out: &mut Vec<Av1Frame>) {}
    pub fn flush(&mut self) {}
}
use holo_media::ass::SubtitleDoc;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use holo_media::ass_render::AssCompositor;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use holo_video_gl::anime4k::{Anime4k, Source};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use holo_video_gl::smooth::Smooth;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use holo_video_gl::video_pass::VideoPass;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MAX_VIDEO_QUEUE: usize = 6;
const MAX_VIDEO_QUEUE_HARD: usize = 12;
const MAX_AUDIO_QUEUE_MS: i64 = 2000;

/// Resolution- and platform-aware decoded video queue caps `(soft, hard)`.
/// Caps 4K+ frame buffering tightly on mobile (especially 4 GB iPhones where Jetsam limits
/// app memory and each 4K 10-bit `IOSurface` holds ~25 MB).
pub(crate) fn video_queue_limits(w: u32, h: u32) -> (usize, usize) {
    let pixels = u64::from(w) * u64::from(h);
    let is_uhd = pixels > 2_500_000;
    if cfg!(target_os = "ios") {
        if is_uhd { (2, 4) } else { (4, 8) }
    } else if cfg!(target_os = "android") {
        if is_uhd { (3, 6) } else { (MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD) }
    } else {
        (MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD)
    }
}

pub(crate) struct ParsedOpts {
    pub user_agent: String,
    pub referer: String,
    pub headers_crlf: String,
    pub audio_files: Vec<String>,
    pub subs_on: bool,
    pub sub_scale_pct: u32,
    pub sub_delay_ms: i64,
    pub anime4k: bool,
    pub smooth: bool,
    pub display_fps: Option<f64>,
}

pub(crate) fn parse_opts(set: &[(String, String)], lists: &[(String, String, String)], rtx_frames: u32) -> ParsedOpts {
    let mut user_agent = String::new();
    let mut referer = String::new();
    let mut subs_on = true;
    let mut sub_scale_pct = 100u32;
    let mut sub_delay_ms = 0i64;
    let mut smooth = false;
    let mut display_fps = None;
    for (k, v) in set {
        match k.as_str() {
            "user-agent" => user_agent = v.clone(),
            "referrer" => referer = v.clone(),
            "sid" if v == "no" => subs_on = false,
            "sub-scale" => {
                if let Ok(f) = v.parse::<f64>() {
                    sub_scale_pct = (f * 100.0).round().clamp(25.0, 400.0) as u32;
                }
            }
            "sub-delay" => {
                if let Ok(s) = v.parse::<f64>() {
                    sub_delay_ms = (s * 1000.0).round() as i64;
                }
            }
            "interpolation" => smooth = v == "yes",
            "display-fps-override" => {
                if let Ok(f) = v.parse::<f64>() && f > 1.0 && f <= 480.0 {
                    display_fps = Some(f);
                }
            }
            _ => {}
        }
    }
    let mut headers = Vec::new();
    let mut audio_files = Vec::new();
    let mut anime4k = false;
    for (k, how, v) in lists {
        match k.as_str() {
            "http-header-fields" => {
                if how == "clr" {
                    headers.clear();
                } else if !v.is_empty() {
                    headers.push(v.clone());
                }
            }
            "audio-files" => {
                if how == "clr" {
                    audio_files.clear();
                } else if !v.is_empty() {
                    audio_files.push(v.clone());
                }
            }
            "glsl-shaders" => {
                if how == "clr" {
                    anime4k = false;
                } else if v.to_ascii_lowercase().contains("anime4k") {
                    anime4k = true;
                }
            }
            _ => {}
        }
    }
    let headers_crlf = if headers.is_empty() {
        String::new()
    } else {
        format!("{}\r\n", headers.join("\r\n"))
    };
    ParsedOpts {
        user_agent,
        referer,
        headers_crlf,
        audio_files,
        subs_on,
        sub_scale_pct,
        sub_delay_ms,
        anime4k,
        smooth: smooth && rtx_frames == 0,
        display_fps,
    }
}

pub(crate) fn apply_look_opts(look: &LookCtl, anime4k: &mut bool, smooth: &mut bool) {
    for (k, how, v) in &look.lists {
        if k == "glsl-shaders" {
            if how == "clr" {
                *anime4k = false;
            }
            if v.to_ascii_lowercase().contains("anime4k") {
                *anime4k = true;
            }
        }
    }
    for (k, v) in &look.set {
        if k == "interpolation" {
            *smooth = v == "yes";
        }
    }
    if look.frames > 0 {
        *smooth = false;
    }
}

pub enum DecodedVideo {
    Yuv {
        pts_ms: i64,
        w: u32,
        h: u32,
        uv_w: u32,
        uv_h: u32,
        bpc: u8,
        bt2020: bool,
        full_range: bool,
        color_space: u8,
        color_trc: u8,
        semiplanar: bool,
        y_stride_px: i32,
        uv_stride_px: i32,
        y: Vec<u8>,
        u: Vec<u8>,
        v: Vec<u8>,
    },
    Av1 {
        pts_ms: i64,
        color_trc: u8,
        frame: Av1Frame,
    },
    D3D11 {
        pts_ms: i64,
        w: u32,
        h: u32,
        bt2020: bool,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        frame: FfHwFrame,
    },
    Cuda {
        pts_ms: i64,
        w: u32,
        h: u32,
        bpc: u8,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        frame: FfHwFrame,
    },
    DmaBuf {
        pts_ms: i64,
        w: u32,
        h: u32,
        bpc: u8,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        frame: FfHwFrame,
    },
    IoSurface {
        pts_ms: i64,
        w: u32,
        h: u32,
        bpc: u8,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        frame: FfHwFrame,
    },
}

impl DecodedVideo {
    pub fn pts_ms(&self) -> i64 {
        match self {
            DecodedVideo::Yuv { pts_ms, .. }
            | DecodedVideo::Av1 { pts_ms, .. }
            | DecodedVideo::D3D11 { pts_ms, .. }
            | DecodedVideo::Cuda { pts_ms, .. }
            | DecodedVideo::DmaBuf { pts_ms, .. }
            | DecodedVideo::IoSurface { pts_ms, .. } => *pts_ms,
        }
    }

    pub fn dims(&self) -> (u32, u32) {
        match self {
            DecodedVideo::Yuv { w, h, .. }
            | DecodedVideo::D3D11 { w, h, .. }
            | DecodedVideo::Cuda { w, h, .. }
            | DecodedVideo::DmaBuf { w, h, .. }
            | DecodedVideo::IoSurface { w, h, .. } => (*w, *h),
            DecodedVideo::Av1 { frame, .. } => (frame.width(), frame.height()),
        }
    }

    pub fn recycle(self, pool: &BufferPool) {
        if let DecodedVideo::Yuv { y, u, v, .. } = self {
            pool.put(y);
            pool.put(u);
            pool.put(v);
        }
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub fn upload_yuv_to(&self, pass: &mut VideoPass, gl: &glow::Context) -> bool {
        match self {
            DecodedVideo::Yuv {
                w,
                h,
                uv_w,
                uv_h,
                bpc,
                bt2020,
                full_range,
                semiplanar,
                y_stride_px,
                uv_stride_px,
                y,
                u,
                v,
                ..
            } => {
                if *semiplanar {
                    pass.upload_nv12_p010(
                        gl,
                        (*w, *h),
                        (*uv_w, *uv_h),
                        *bpc,
                        *y_stride_px,
                        *uv_stride_px,
                        y,
                        u,
                        *bt2020,
                        *full_range,
                    );
                } else {
                    pass.upload_yuv_planes(
                        gl,
                        (*w, *h),
                        (*uv_w, *uv_h),
                        *bpc,
                        *y_stride_px,
                        *uv_stride_px,
                        y,
                        u,
                        v,
                        *bt2020,
                        *full_range,
                        None,
                        (0, 0.0),
                    );
                }
                true
            }
            DecodedVideo::Av1 { frame, .. } => {
                let Some((y, u, v, ys, uvs)) = frame.planes() else {
                    return false;
                };
                pass.upload_yuv_planes(
                    gl,
                    (frame.width(), frame.height()),
                    frame.uv_size(),
                    frame.bpc(),
                    ys,
                    uvs,
                    y,
                    u,
                    v,
                    frame.is_bt2020(),
                    frame.is_full_range(),
                    frame.cdef_meta(),
                    frame.grain(),
                );
                true
            }
            DecodedVideo::D3D11 { .. } | DecodedVideo::Cuda { .. } | DecodedVideo::DmaBuf { .. } | DecodedVideo::IoSurface { .. } => false,
        }
    }
}

pub(crate) fn drain_to_pool(q: &mut SharedQueue, pool: &BufferPool) {
    while let Some(f) = q.frames.pop_front() {
        f.recycle(pool);
    }
}

pub(crate) struct SharedQueue {
    pub(crate) frames: VecDeque<DecodedVideo>,
    pub(crate) eof: bool,
    pub(crate) error: Option<String>,
}

pub(crate) struct DemuxPipe {
    pub(crate) queue: Mutex<SharedQueue>,
    pub(crate) cv: Condvar,
    pub(crate) stop: AtomicBool,
    pub(crate) video_gen: AtomicU64,
    pub(crate) aborts: Mutex<(Option<FfAbortHandle>, Option<FfAbortHandle>)>,
}

impl DemuxPipe {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::new(SharedQueue {
                frames: VecDeque::new(),
                eof: false,
                error: None,
            }),
            cv: Condvar::new(),
            stop: AtomicBool::new(false),
            video_gen: AtomicU64::new(1),
            aborts: Mutex::new((None, None)),
        })
    }

    pub(crate) fn set_aborts(&self, primary: Option<FfAbortHandle>, external: Option<FfAbortHandle>) {
        *self.aborts.lock().unwrap() = (primary, external);
    }

    pub(crate) fn set_external_abort(&self, external: Option<FfAbortHandle>) {
        self.aborts.lock().unwrap().1 = external;
    }

    pub(crate) fn abort_all(&self) {
        self.stop.store(true, Ordering::Release);
        let (a, b) = {
            let g = self.aborts.lock().unwrap();
            (g.0.clone(), g.1.clone())
        };
        if let Some(h) = a {
            h.abort();
        }
        if let Some(h) = b {
            h.abort();
        }
        self.cv.notify_all();
    }
}

pub(crate) enum DemuxCmd {
    Seek(i64, u64),
    SelectAudio(Option<i32>, i64, u64),
}

pub(crate) enum DemuxMeta {
    Ready {
        info: FfInfo,
        audio: Vec<FfTrack>,
        subs: Vec<FfTrack>,
        attachments: Vec<FfAttachment>,
        selected_audio: i32,
        selected_sub: i32,
    },
    AudioChanged(i32),
}

pub(crate) struct SubStore {
    pub(crate) docs: HashMap<i32, SubtitleDoc>,
    pub(crate) seen: HashSet<(i32, i64, u64)>,
    pub(crate) ext: Option<SubtitleDoc>,
    pub(crate) ext_raw: Option<(u64, String)>,
    pub(crate) ext_gen: u64,
    pub(crate) raw_headers: HashMap<i32, Vec<u8>>,
    pub(crate) raw_chunks: HashMap<i32, Vec<(i64, i64, bool, Vec<u8>)>>,
    pub(crate) bitmaps: HashMap<i32, Vec<BitmapSubCue>>,
    pub(crate) is_bitmap_track: HashSet<i32>,
    pub(crate) raw_gen: u64,
    pub(crate) read_order_seq: u64,
}

impl SubStore {
    pub(crate) fn new() -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            docs: HashMap::new(),
            seen: HashSet::new(),
            ext: None,
            ext_raw: None,
            ext_gen: 0,
            raw_headers: HashMap::new(),
            raw_chunks: HashMap::new(),
            bitmaps: HashMap::new(),
            is_bitmap_track: HashSet::new(),
            raw_gen: 0,
            read_order_seq: 0,
        }))
    }

    pub(crate) fn set_ext(&mut self, txt: Option<String>) {
        self.ext_gen = self.ext_gen.wrapping_add(1).max(1);
        match txt {
            Some(s) => {
                self.ext = Some(SubtitleDoc::parse_auto(&s));
                self.ext_raw = Some((self.ext_gen, s));
            }
            None => {
                self.ext = None;
                self.ext_raw = None;
            }
        }
        self.raw_gen = self.raw_gen.wrapping_add(1);
    }

    fn init_tracks(&mut self, tracks: &[FfTrack]) {
        self.docs.clear();
        self.seen.clear();
        self.raw_headers.clear();
        self.raw_chunks.clear();
        self.bitmaps.clear();
        self.is_bitmap_track.clear();
        for t in tracks {
            if t.is_bitmap {
                self.is_bitmap_track.insert(t.id);
                self.bitmaps.insert(t.id, Vec::new());
            } else {
                let doc = if t.is_ass && !t.extradata.is_empty() {
                    let hdr = String::from_utf8_lossy(&t.extradata);
                    SubtitleDoc::parse_ass(&hdr)
                } else {
                    SubtitleDoc::default()
                };
                self.docs.insert(t.id, doc);
                self.raw_headers.insert(t.id, t.extradata.clone());
                self.raw_chunks.insert(t.id, Vec::new());
            }
        }
        self.raw_gen = self.raw_gen.wrapping_add(1);
    }

    fn push_pkt(&mut self, track_id: i32, pts_ms: i64, dur_ms: i64, is_ass: bool, data: &[u8]) {
        if self.is_bitmap_track.contains(&track_id) {
            return;
        }
        let mut h = 0xcbf29ce484222325u64;
        for &b in data {
            h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
        }
        if !self.seen.insert((track_id, pts_ms, h)) {
            return;
        }
        // Keep exact duration for frame-tracked ASS signs (no 400ms ghosting clamp!).
        let chunk_dur = if dur_ms > 0 { dur_ms } else if is_ass { 42 } else { 3000 };
        let chunk_bytes = if is_ass {
            let s = String::from_utf8_lossy(data);
            let trimmed = s.trim_start();
            if let Some(rest) = trimmed.strip_prefix("Dialogue:") {
                let mut fields = rest.splitn(4, ',');
                let layer = fields.next().unwrap_or("0").trim();
                let _s = fields.next();
                let _e = fields.next();
                let tail = fields.next().unwrap_or("");
                self.read_order_seq = self.read_order_seq.wrapping_add(1);
                format!("{},{layer},{tail}", self.read_order_seq).into_bytes()
            } else {
                data.to_vec()
            }
        } else {
            data.to_vec()
        };
        self.raw_chunks
            .entry(track_id)
            .or_default()
            .push((pts_ms, chunk_dur, is_ass, chunk_bytes.clone()));
        self.raw_gen = self.raw_gen.wrapping_add(1);

        let doc = self.docs.entry(track_id).or_default();
        let text = String::from_utf8_lossy(&chunk_bytes);
        let end_ms = pts_ms + chunk_dur;
        if is_ass {
            doc.push_mkv_ass_packet(pts_ms, end_ms, &text);
        } else {
            doc.push_plain_cue(pts_ms, end_ms, &text);
        }
    }

    fn push_bitmap(&mut self, track_id: i32, cue: BitmapSubCue) {
        let list = self.bitmaps.entry(track_id).or_default();
        // PGS clear display sets cap the previous cue's end_ms at `cue.start_ms`.
        if let Some(prev) = list.last_mut() && prev.end_ms > cue.start_ms {
            prev.end_ms = cue.start_ms;
        }
        if !cue.rgba.is_empty() {
            if list.len() > 256 {
                list.drain(0..64);
            }
            list.push(cue);
        }
        self.raw_gen = self.raw_gen.wrapping_add(1);
    }
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
struct ScratchTex {
    tex: glow::Texture,
    fbo: glow::Framebuffer,
    w: u32,
    h: u32,
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
impl ScratchTex {
    unsafe fn ensure<'a>(slot: &'a mut Option<Self>, gl: &glow::Context, w: u32, h: u32) -> Result<&'a Self, String> {
        let needs = slot.as_ref().is_none_or(|s| s.w != w || s.h != h);
        if needs {
            if let Some(old) = slot.take() {
                unsafe { old.delete(gl) };
            }
            unsafe {
                let tex = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    w as i32,
                    h as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                gl.bind_texture(glow::TEXTURE_2D, None);
                let fbo = gl.create_framebuffer()?;
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                *slot = Some(Self { tex, fbo, w, h });
            }
        }
        Ok(slot.as_ref().unwrap())
    }

    unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.tex);
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
pub(crate) struct ToldState {
    pub(crate) playing: bool,
    pub(crate) buffering: bool,
    pub(crate) pos_ms: i64,
    pub(crate) dur_ms: i64,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

pub(crate) fn fnv1a_bytes(b: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &x in b {
        h = (h ^ u64::from(x)).wrapping_mul(0x100000001b3);
    }
    h
}

pub(crate) fn build_track_list(
    audio: &[FfTrack],
    audio_files: &[String],
    subs: &[FfTrack],
    selected_audio: i32,
    selected_sub: i32,
) -> Vec<TrackInfo> {
    let mut out = Vec::new();
    for a in audio {
        out.push(TrackInfo {
            id: i64::from(a.id),
            kind: TrackKind::Audio,
            lang: a.lang.clone(),
            title: a.title.clone(),
            selected: a.id == selected_audio,
            external: false,
        });
    }
    let base = i64::from(audio.len() as i32);
    for (idx, _) in audio_files.iter().enumerate() {
        let id = base + 1 + idx as i64;
        out.push(TrackInfo {
            id,
            kind: TrackKind::Audio,
            lang: String::new(),
            title: String::new(),
            selected: id == i64::from(selected_audio),
            external: true,
        });
    }
    for s in subs {
        out.push(TrackInfo {
            id: i64::from(s.id),
            kind: TrackKind::Sub,
            lang: s.lang.clone(),
            title: s.title.clone(),
            selected: s.id == selected_sub,
            external: false,
        });
    }
    out
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub(crate) fn run(
    mut opts: Options,
    _tx: Sender<In>,
    rx: Receiver<In>,
    shared: Arc<Shared>,
    note: &dyn Fn(Note),
) -> Result<(), String> {
    let (display, _ctx, gl, rtx): (Box<VideoDisplay>, GlContext, glow::Context, _) =
        init_rtx_and_gl(&opts.host, opts.rtx.as_deref(), note)?;
    let ff_lib = FfLibrary::load(opts.holo_ffmpeg_lib.as_deref())?;
    note(Note::Said(format!("holo-player engine started ({})", ff_lib.version())));

    let mut parsed = parse_opts(&opts.set, &opts.lists, opts.frames);
    let mut stage = OutputStage::new(rtx, opts.frames);
    let mut pace = screen_pace(&opts.set);

    let mut video_pass = VideoPass::new(&gl);
    let mut compositor = AssCompositor::new();
    let mut anime4k: Option<Anime4k> = None;
    let mut anime4k_failed = false;
    let mut smooth: Option<Smooth> = None;
    let mut smooth_failed = false;
    let mut rgb_scratch: Option<ScratchTex> = None;
    let mut smooth_scratch: Option<ScratchTex> = None;

    let mut wgl_interop: Option<WglDxInterop> = WglDxProcs::probe(&display).and_then(|p| WglDxInterop::new(&gl, p).ok());
    let mut d3d11_blitter: Option<FfD3D11Blitter> = None;
    let zero_copy_flag = Arc::new(AtomicBool::new(wgl_interop.is_some()));
    let pool = BufferPool::default();
    let mut zero_copy_rgba_ready = false;

    let subs_store = SubStore::new();
    let pipe = DemuxPipe::new();
    let audio_out = AudioOutput::start(opts.start_ms, true);
    let clock = audio_out.clock();

    let (cmd_tx, cmd_rx) = channel::<DemuxCmd>();
    let (meta_tx, meta_rx) = channel::<DemuxMeta>();

    let d_lib = ff_lib.clone();
    let d_url = opts.url.clone();
    let d_hdr = parsed.headers_crlf.clone();
    let d_ua = parsed.user_agent.clone();
    let d_ref = parsed.referer.clone();
    let d_audio_files = parsed.audio_files.clone();
    let d_start = opts.start_ms;
    let d_pipe = pipe.clone();
    let d_clock = clock.clone();
    let d_subs = subs_store.clone();
    let d_zero_copy = zero_copy_flag.clone();
    let d_pool = pool.clone();
    let d_meta = meta_tx;

    let demux_thread = std::thread::Builder::new()
        .name("holo-demux".into())
        .spawn(move || {
            demux_main(
                d_lib,
                d_url,
                d_hdr,
                d_ua,
                d_ref,
                d_audio_files,
                d_start,
                d_pipe,
                d_clock,
                d_subs,
                d_zero_copy,
                d_pool,
                cmd_rx,
                d_meta,
            );
        })
        .map_err(|e| format!("demux thread: {e}"))?;

    let mut video_size = (0u32, 0u32);
    let mut dur_ms = 0i64;
    let mut fps = 0.0f64;
    let mut speed = 1.0f32;
    let mut paused = false;
    let mut buffering = true;
    let mut has_first_frame = false;
    let mut have_uploaded_frame = false;
    let mut frame_seq = 0u64;
    let mut drawn_frame_seq = u64::MAX;
    let mut needs_redraw = false;

    let mut internal_audio_tracks: Vec<FfTrack> = Vec::new();
    let mut internal_sub_tracks: Vec<FfTrack> = Vec::new();
    let mut selected_audio_id: i32 = 0;
    let mut selected_sub_id: i32 = if parsed.subs_on { 1 } else { 0 };
    let mut has_audio_stream = true;
    let mut last_sub_key: (u32, u32, u64) = (0, 0, 0);
    let mut has_ext_sub = false;

    let mut told = ToldState::default();
    let mut told_at = Instant::now();
    let start_wall = Instant::now();

    let res = loop {
        // 1. Drain control commands from app.
        let mut should_stop = false;
        while let Ok(msg) = rx.try_recv() {
            if let In::Ctl(c) = msg {
                match c {
                    Ctl::Stop => {
                        should_stop = true;
                        break;
                    }
                    Ctl::Pause(p) => {
                        paused = p;
                        clock.set_paused(p);
                    }
                    Ctl::Seek(ms) => {
                        let target = ms.max(0);
                        let sgen = clock.clear(target);
                        {
                            let mut q = pipe.queue.lock().unwrap();
                            pipe.video_gen.store(sgen, Ordering::Release);
                            drain_to_pool(&mut q, &pool);
                            q.eof = false;
                        }
                        pipe.cv.notify_all();
                        if let Some(sm) = smooth.as_mut() {
                            sm.reset();
                        }
                        buffering = true;
                        clock.set_buffering(true);
                        let _ = cmd_tx.send(DemuxCmd::Seek(target, sgen));
                    }
                    Ctl::Speed(s) => {
                        speed = s.clamp(0.25, 4.0);
                        clock.set_speed(speed);
                    }
                    Ctl::Volume(v) => {
                        clock.set_volume(v);
                    }
                    Ctl::Subtitle(wish) => {
                        match wish {
                            Some(path) => match std::fs::read_to_string(&path) {
                                Ok(txt) => {
                                    subs_store.lock().unwrap().set_ext(Some(txt));
                                    has_ext_sub = true;
                                    parsed.subs_on = true;
                                }
                                Err(e) => note(Note::Said(format!("couldn't read subtitle {}: {e}", path.display()))),
                            },
                            None => {
                                subs_store.lock().unwrap().set_ext(None);
                                has_ext_sub = false;
                                parsed.subs_on = false;
                                selected_sub_id = 0;
                            }
                        }
                        needs_redraw = true;
                    }
                    Ctl::Track(TrackKind::Sub, id) => {
                        let sid = id.unwrap_or(0) as i32;
                        selected_sub_id = sid;
                        parsed.subs_on = sid > 0;
                        if sid > 0 {
                            subs_store.lock().unwrap().ext = None;
                            has_ext_sub = false;
                        }
                        let list = build_track_list(
                            &internal_audio_tracks,
                            &parsed.audio_files,
                            &internal_sub_tracks,
                            selected_audio_id,
                            selected_sub_id,
                        );
                        note(Note::Tracks(list));
                        needs_redraw = true;
                    }
                    Ctl::Track(TrackKind::Audio, id) => {
                        let pos = clock.clock_ms();
                        let aid = id.map(|x| x as i32);
                        selected_audio_id = aid.unwrap_or(0);
                        has_audio_stream = aid.is_some();
                        clock.set_has_audio(has_audio_stream);
                        let sgen = clock.clear(pos);
                        let _ = cmd_tx.send(DemuxCmd::SelectAudio(aid, pos, sgen));
                        let list = build_track_list(
                            &internal_audio_tracks,
                            &parsed.audio_files,
                            &internal_sub_tracks,
                            selected_audio_id,
                            selected_sub_id,
                        );
                        note(Note::Tracks(list));
                    }
                    Ctl::Size(w, h) => {
                        let nw = (w.max(2), h.max(2));
                        if opts.size != nw {
                            stage.reset_adaptive(opts.frames);
                        }
                        opts.size = nw;
                        if stage.fit(&gl, &mut opts, video_size, note)? {
                            needs_redraw = true;
                        } else if opts.size != (0, 0) {
                            needs_redraw = true;
                        }
                    }
                    Ctl::Background(_) => {}
                    Ctl::GiveWay(w) => {
                        if opts.give_way != w {
                            opts.give_way = w;
                            stage.told_lowered = None;
                            stage.reset_adaptive(opts.frames);
                            stage.fit(&gl, &mut opts, video_size, note)?;
                            needs_redraw = true;
                        }
                    }
                    Ctl::Look(look) => {
                        apply_look_opts(&look, &mut parsed.anime4k, &mut parsed.smooth);
                        let has_rtx = stage.rtx.is_some();
                        opts.vsr = look.vsr && has_rtx;
                        opts.frames = if has_rtx { look.frames } else { 0 };
                        opts.hdr = look.hdr.filter(|_| has_rtx);
                        opts.app_scales = look.app_scales;
                        if opts.frames > 0 {
                            parsed.smooth = false;
                        }
                        stage.reset_look_adaptive(opts.frames);
                        for (k, v) in &look.set {
                            match opts.set.iter_mut().find(|(n, _)| n == k) {
                                Some(slot) => slot.1 = v.clone(),
                                None => opts.set.push((k.clone(), v.clone())),
                            }
                        }
                        pace = screen_pace(&opts.set);
                        stage.fit(&gl, &mut opts, video_size, note)?;
                        needs_redraw = true;
                    }
                }
            }
        }
        if should_stop {
            break Ok(());
        }

        // 2. Receive stream metadata / track updates from demuxer.
        while let Ok(m) = meta_rx.try_recv() {
            match m {
                DemuxMeta::Ready {
                    info,
                    audio,
                    subs,
                    attachments,
                    selected_audio,
                    selected_sub,
                } => {
                    dur_ms = info.dur_ms;
                    fps = info.fps;
                    log::info!(
                        "holo-player stream ready: {}x{} codec={} av1_sw={} hwaccel={} zero_copy_probe={}",
                        info.w, info.h, info.video_codec, info.video_is_av1, info.hwaccel,
                        info.hwaccel && zero_copy_flag.load(Ordering::Acquire)
                    );
                    if info.w > 0 && info.h > 0 {
                        video_size = (info.w, info.h);
                        stage.fit(&gl, &mut opts, video_size, note)?;
                    }
                    for att in attachments {
                        compositor.add_embedded_font(&att.name, att.data);
                    }
                    internal_audio_tracks = audio;
                    internal_sub_tracks = subs;
                    selected_audio_id = selected_audio;
                    selected_sub_id = if parsed.subs_on { selected_sub } else { 0 };
                    has_audio_stream = selected_audio_id > 0;
                    clock.set_has_audio(has_audio_stream);
                    let list = build_track_list(
                        &internal_audio_tracks,
                        &parsed.audio_files,
                        &internal_sub_tracks,
                        selected_audio_id,
                        selected_sub_id,
                    );
                    note(Note::Tracks(list));
                }
                DemuxMeta::AudioChanged(aid) => {
                    selected_audio_id = aid;
                    has_audio_stream = aid > 0;
                    clock.set_has_audio(has_audio_stream);
                }
            }
        }

        // 3. Check demuxer errors or queue status.
        let (demux_eof, demux_err, next_pts_ms, q_empty) = {
            let q = pipe.queue.lock().unwrap();
            (
                q.eof,
                q.error.clone(),
                q.frames.front().map(DecodedVideo::pts_ms),
                q.frames.is_empty(),
            )
        };
        if let Some(err) = demux_err {
            break Err(err);
        }

        if !has_first_frame {
            buffering = true;
        } else if q_empty && !demux_eof {
            buffering = true;
        } else if !q_empty || demux_eof {
            buffering = false;
        }
        clock.set_buffering(buffering);

        // 4. Consume next video frame whose PTS has arrived.
        let now_ms = clock.clock_ms();
        let should_pop = match next_pts_ms {
            Some(pts) => !has_first_frame || pts <= now_ms + 4,
            None => false,
        };

        let popped = if should_pop {
            let f = pipe.queue.lock().unwrap().frames.pop_front();
            pipe.cv.notify_all();
            f
        } else {
            None
        };

        let mut fresh_frame = false;
        if let Some(frame) = popped {
            let (fw, fh) = frame.dims();
            let frame_pts_ms = frame.pts_ms();
            if fw > 0 && fh > 0 {
                if video_size != (fw, fh) {
                    video_size = (fw, fh);
                    stage.fit(&gl, &mut opts, video_size, note)?;
                }
                let uploaded = match frame {
                    DecodedVideo::Cuda { frame: hw_frame, .. }
                    | DecodedVideo::DmaBuf { frame: hw_frame, .. }
                    | DecodedVideo::IoSurface { frame: hw_frame, .. } => {
                        zero_copy_flag.store(false, Ordering::Release);
                        zero_copy_rgba_ready = false;
                        match hw_frame.copy_to_yuv(frame_pts_ms, &pool) {
                            Ok(FfEvent::VideoYuv {
                                w,
                                h,
                                uv_w,
                                uv_h,
                                bpc,
                                bt2020,
                                full_range,
                                semiplanar,
                                y_stride_px,
                                uv_stride_px,
                                y,
                                u,
                                v,
                                ..
                            }) => {
                                if semiplanar {
                                    video_pass.upload_nv12_p010(&gl, (w, h), (uv_w, uv_h), bpc, y_stride_px, uv_stride_px, &y, &u, bt2020, full_range);
                                } else {
                                    video_pass.upload_yuv_planes(&gl, (w, h), (uv_w, uv_h), bpc, y_stride_px, uv_stride_px, &y, &u, &v, bt2020, full_range, None, (0, 0.0));
                                }
                                pool.put(y);
                                pool.put(u);
                                pool.put(v);
                                true
                            }
                            _ => false,
                        }
                    }
                    DecodedVideo::D3D11 {
                        w,
                        h,
                        bt2020,
                        full_range,
                        frame: hw_frame,
                        ..
                    } => {
                        let mut interop_ok = false;
                        if let Some(interop) = wgl_interop.as_mut() {
                            if d3d11_blitter.is_none() {
                                d3d11_blitter = FfD3D11Blitter::new(&ff_lib).ok();
                            }
                            if let Some(blitter) = d3d11_blitter.as_mut() {
                                interop.prepare_for_size(w, h);
                                match blitter.blit(&hw_frame, bt2020, full_range) {
                                    Ok((dev, tex, bw, bh)) => {
                                        let rgb = unsafe { ScratchTex::ensure(&mut rgb_scratch, &gl, bw, bh)? };
                                        let draw_res = interop.with_locked_texture(&gl, dev, tex, bw, bh, |gl_tex| {
                                            unsafe {
                                                gl.disable(glow::CULL_FACE);
                                                gl.disable(glow::DEPTH_TEST);
                                                gl.disable(glow::SCISSOR_TEST);
                                                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(rgb.fbo));
                                            }
                                            video_pass.draw_rgba_tex(&gl, gl_tex, (0.0, bh as f32, bw as f32, -(bh as f32)), (bw, bh));
                                            unsafe {
                                                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                                            }
                                        });
                                        if let Err(e) = draw_res {
                                            log::warn!("WGL_NV_DX_interop2 draw failed ({e}), falling back to d3d11va-copy");
                                        } else {
                                            zero_copy_rgba_ready = true;
                                            interop_ok = true;
                                        }
                                    }
                                    Err(e) => {
                                        log::warn!("D3D11 VideoProcessorBlt failed ({e}), falling back to d3d11va-copy");
                                    }
                                }
                            }
                        }
                        if interop_ok {
                            true
                        } else {
                            // Runtime fallback to d3d11va-copy + pooled PBO upload (order: WGL first, D3D11 second).
                            zero_copy_flag.store(false, Ordering::Release);
                            if let Some(wgl) = wgl_interop.take() {
                                wgl.delete(&gl);
                            }
                            drop(d3d11_blitter.take());
                            zero_copy_rgba_ready = false;
                            match hw_frame.copy_to_yuv(frame_pts_ms, &pool) {
                                Ok(FfEvent::VideoYuv {
                                    w,
                                    h,
                                    uv_w,
                                    uv_h,
                                    bpc,
                                    bt2020,
                                    full_range,
                                    semiplanar,
                                    y_stride_px,
                                    uv_stride_px,
                                    y,
                                    u,
                                    v,
                                    ..
                                }) => {
                                    if semiplanar {
                                        video_pass.upload_nv12_p010(&gl, (w, h), (uv_w, uv_h), bpc, y_stride_px, uv_stride_px, &y, &u, bt2020, full_range);
                                    } else {
                                        video_pass.upload_yuv_planes(&gl, (w, h), (uv_w, uv_h), bpc, y_stride_px, uv_stride_px, &y, &u, &v, bt2020, full_range, None, (0, 0.0));
                                    }
                                    pool.put(y);
                                    pool.put(u);
                                    pool.put(v);
                                    true
                                }
                                Ok(_) => false,
                                Err(e) => {
                                    log::warn!("{e}");
                                    false
                                }
                            }
                        }
                    }
                    other => {
                        zero_copy_rgba_ready = false;
                        let ok = other.upload_yuv_to(&mut video_pass, &gl);
                        other.recycle(&pool);
                        ok
                    }
                };
                if uploaded {
                    if !has_first_frame {
                        has_first_frame = true;
                        buffering = false;
                        clock.set_buffering(false);
                        clock.snap_ms(frame_pts_ms);
                    }
                    have_uploaded_frame = true;
                    fresh_frame = true;
                    frame_seq = frame_seq.wrapping_add(1);
                }
            } else {
                frame.recycle(&pool);
            }
        }

        // 5. Render video + upscaler + smooth motion + subtitles into Target -> OutputStage -> Note::Frame.
        let use_smooth = parsed.smooth && !smooth_failed && stage.frames.is_none();
        let wall_ms = start_wall.elapsed().as_secs_f64() * 1000.0;
        let smooth_tick = use_smooth && smooth.as_ref().is_some_and(|s| s.moving(wall_ms));

        if stage.target_info().is_none() && video_size.0 > 0 && video_size.1 > 0 {
            stage.fit(&gl, &mut opts, video_size, note)?;
        }

        // Check whether subtitle raster changed at current timestamp.
        let sub_time_ms = clock.clock_ms();
        let (sub_changed, active_sub_dims) = {
            let store = subs_store.lock().unwrap();
            let doc_opt = if has_ext_sub {
                store.ext.as_ref()
            } else if parsed.subs_on && selected_sub_id > 0 {
                store.docs.get(&selected_sub_id)
            } else {
                None
            };
            if let (Some(doc), true) = (doc_opt, have_uploaded_frame) {
                match compositor.render(doc, sub_time_ms, 0, video_size.0, video_size.1, 100) {
                    Some((sw, sh, rgba, changed)) => {
                        if sw == 0 || sh == 0 {
                            video_pass.clear_subtitle();
                            let key = (0, 0, 0);
                            let c = key != last_sub_key;
                            last_sub_key = key;
                            (c, None)
                        } else {
                            let key = (sw, sh, fnv1a_bytes(rgba));
                            if changed || key != last_sub_key {
                                video_pass.upload_subtitle(&gl, sw, sh, rgba);
                                last_sub_key = key;
                                (true, Some((sw, sh)))
                            } else {
                                (false, Some((sw, sh)))
                            }
                        }
                    }
                    None => {
                        video_pass.clear_subtitle();
                        let c = last_sub_key != (0, 0, 0);
                        last_sub_key = (0, 0, 0);
                        (c, None)
                    }
                }
            } else {
                video_pass.clear_subtitle();
                let c = last_sub_key != (0, 0, 0);
                last_sub_key = (0, 0, 0);
                (c, None)
            }
        };
        let _ = active_sub_dims;

        if have_uploaded_frame && (fresh_frame || needs_redraw || sub_changed || smooth_tick || drawn_frame_seq != frame_seq) {
            if let Some((t_fbo, tw, th)) = stage.target_info() {
                let begin = Instant::now();
                stage.check_chain(note);
                let (vw, vh) = video_size;
                let (lx, ly, lw, lh) = letterbox(vw, vh, tw as f32, th as f32);
                let flipped_rect = (lx, th as f32 - ly, lw, -lh);

                let use_anime4k = parsed.anime4k && !anime4k_failed && !opts.app_scales && stage.rtx.is_none();
                if use_anime4k && anime4k.is_none() {
                    match Anime4k::new(&gl) {
                        Ok(a) => anime4k = Some(a),
                        Err(e) => {
                            note(Note::Said(format!("Anime4K shaders unavailable ({e}), playing without Anime4K")));
                            anime4k_failed = true;
                        }
                    }
                }
                if use_smooth && smooth.is_none() {
                    match Smooth::new(&gl) {
                        Ok(mut s) => {
                            s.given_fps = (fps > 0.0).then_some(fps);
                            s.rate = 2;
                            smooth = Some(s);
                        }
                        Err(e) => {
                            note(Note::Said(format!("Smooth motion unavailable ({e}), playing without frame blending")));
                            smooth_failed = true;
                        }
                    }
                }

                unsafe {
                    gl.disable(glow::CULL_FACE);
                    gl.disable(glow::DEPTH_TEST);
                    gl.disable(glow::SCISSOR_TEST);
                }

                if use_anime4k || use_smooth {
                    let rgb = unsafe { ScratchTex::ensure(&mut rgb_scratch, &gl, vw, vh)? };
                    if !zero_copy_rgba_ready && (fresh_frame || !use_smooth) {
                        unsafe {
                            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(rgb.fbo));
                            gl.viewport(0, 0, vw as i32, vh as i32);
                            gl.clear_color(0.0, 0.0, 0.0, 1.0);
                            gl.clear(glow::COLOR_BUFFER_BIT);
                        }
                        video_pass.draw_yuv(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));
                    }

                    if use_smooth && let Some(sm) = smooth.as_mut() {
                        sm.given_fps = (fps > 0.0).then_some(fps);
                        if fresh_frame {
                            if let Err(e) = sm.push(&gl, Source::Texture(rgb.tex), vw, vh, wall_ms) {
                                log::warn!("smooth push: {e}");
                            }
                        }
                        sm.advance(&gl, wall_ms);
                        if use_anime4k && let Some(a4k) = anime4k.as_mut() {
                            let sm_out = unsafe { ScratchTex::ensure(&mut smooth_scratch, &gl, vw, vh)? };
                            unsafe {
                                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(sm_out.fbo));
                                gl.viewport(0, 0, vw as i32, vh as i32);
                                gl.clear_color(0.0, 0.0, 0.0, 1.0);
                                gl.clear(glow::COLOR_BUFFER_BIT);
                            }
                            if sm.has_output() {
                                sm.draw(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh), wall_ms);
                            }
                            let _ = a4k.process(&gl, Source::Texture(sm_out.tex), vw, vh);
                            unsafe {
                                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t_fbo));
                                gl.viewport(0, 0, tw as i32, th as i32);
                                gl.clear_color(0.0, 0.0, 0.0, 1.0);
                                gl.clear(glow::COLOR_BUFFER_BIT);
                            }
                            if a4k.has_output() {
                                a4k.draw(&gl, flipped_rect, (tw, th));
                            } else if zero_copy_rgba_ready {
                                video_pass.draw_rgba_tex(&gl, rgb.tex, flipped_rect, (tw, th));
                            } else {
                                video_pass.draw_yuv(&gl, flipped_rect, (tw, th));
                            }
                        } else {
                            unsafe {
                                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t_fbo));
                                gl.viewport(0, 0, tw as i32, th as i32);
                                gl.clear_color(0.0, 0.0, 0.0, 1.0);
                                gl.clear(glow::COLOR_BUFFER_BIT);
                            }
                            if sm.has_output() {
                                sm.draw(&gl, flipped_rect, (tw, th), wall_ms);
                            } else if zero_copy_rgba_ready {
                                video_pass.draw_rgba_tex(&gl, rgb.tex, flipped_rect, (tw, th));
                            } else {
                                video_pass.draw_yuv(&gl, flipped_rect, (tw, th));
                            }
                        }
                    } else if use_anime4k && let Some(a4k) = anime4k.as_mut() {
                        if fresh_frame || !a4k.has_output() {
                            if let Err(e) = a4k.process(&gl, Source::Texture(rgb.tex), vw, vh) {
                                log::warn!("anime4k process: {e}");
                            }
                        }
                        unsafe {
                            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t_fbo));
                            gl.viewport(0, 0, tw as i32, th as i32);
                            gl.clear_color(0.0, 0.0, 0.0, 1.0);
                            gl.clear(glow::COLOR_BUFFER_BIT);
                        }
                        if a4k.has_output() {
                            a4k.draw(&gl, flipped_rect, (tw, th));
                        } else if zero_copy_rgba_ready {
                            video_pass.draw_rgba_tex(&gl, rgb.tex, flipped_rect, (tw, th));
                        } else {
                            video_pass.draw_yuv(&gl, flipped_rect, (tw, th));
                        }
                    }
                } else {
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t_fbo));
                        gl.viewport(0, 0, tw as i32, th as i32);
                        gl.clear_color(0.0, 0.0, 0.0, 1.0);
                        gl.clear(glow::COLOR_BUFFER_BIT);
                    }
                    if zero_copy_rgba_ready && let Some(rgb) = rgb_scratch.as_ref() {
                        video_pass.draw_rgba_tex(&gl, rgb.tex, flipped_rect, (tw, th));
                    } else {
                        video_pass.draw_yuv(&gl, flipped_rect, (tw, th));
                    }
                }

                // Draw active subtitle RGBA overlay into Target.
                unsafe {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t_fbo));
                }
                video_pass.draw_subtitle(&gl, flipped_rect, (tw, th));
                unsafe {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                }

                stage.process_target(&gl, &shared, begin, fresh_frame, &mut opts, video_size, fps, f64::from(speed), paused, note)?;
                if let Some(p) = pace {
                    let now = Instant::now();
                    let next = match stage.last_swap {
                        Some(last) if now < last + p * 2 => last + p,
                        _ => now,
                    };
                    let t = Instant::now();
                    wait_until(next);
                    stage.stats.borrow_mut().swap += t.elapsed();
                    stage.last_swap = Some(next);
                }
                {
                    let mut st = stage.stats.borrow_mut();
                    let took = begin.elapsed();
                    st.total += took;
                    st.worst = st.worst.max(took);
                }
                stage.report_stats(note);
                drawn_frame_seq = frame_seq;
                needs_redraw = false;
            }
        }

        // 6. Emit State notifications cleanly (immediate on change, throttled 4x/sec for pos_ms).
        let now_state = ToldState {
            playing: !paused,
            buffering,
            pos_ms: if dur_ms > 0 { clock.clock_ms().clamp(0, dur_ms) } else { clock.clock_ms().max(0) },
            dur_ms,
            w: video_size.0,
            h: video_size.1,
        };
        let moved_only = ToldState { pos_ms: told.pos_ms, ..now_state } == told;
        if now_state != told && (!moved_only || told_at.elapsed() >= Duration::from_millis(250)) {
            told = now_state;
            told_at = Instant::now();
            note(Note::State {
                playing: now_state.playing,
                buffering: now_state.buffering,
                pos_ms: now_state.pos_ms,
                dur_ms: now_state.dur_ms,
                w: now_state.w,
                h: now_state.h,
            });
        }

        // 7. End playback cleanly after queued frames & audio drain.
        if demux_eof && q_empty && (!has_audio_stream || clock.queued_ms() <= 15) {
            note(Note::Ended);
            break Ok(());
        }

        // 8. Sleep briefly until next frame PTS, control message, or smooth-motion tick.
        let wait_ms = if smooth_tick {
            pace.map_or(8, |p| p.as_millis().clamp(2, 16) as u64)
        } else if let Some(pts) = next_pts_ms && !paused && !buffering {
            let delta = pts - clock.clock_ms();
            delta.clamp(2, 16) as u64
        } else {
            16
        };
        if let Ok(In::Ctl(c)) = rx.recv_timeout(Duration::from_millis(wait_ms)) {
            match c {
                Ctl::Stop => break Ok(()),
                other => {
                    // Re-handle immediately next loop iteration by handling common simple ctls or looping:
                    match other {
                        Ctl::Pause(p) => {
                            paused = p;
                            clock.set_paused(p);
                        }
                        Ctl::Speed(s) => {
                            speed = s.clamp(0.25, 4.0);
                            clock.set_speed(speed);
                        }
                        Ctl::Volume(v) => clock.set_volume(v),
                        Ctl::Seek(ms) => {
                            let target = ms.max(0);
                            {
                                let mut q = pipe.queue.lock().unwrap();
                                drain_to_pool(&mut q, &pool);
                                q.eof = false;
                            }
                            pipe.cv.notify_all();
                            let sgen = clock.clear(target);
                            if let Some(sm) = smooth.as_mut() {
                                sm.reset();
                            }
                            buffering = true;
                            clock.set_buffering(true);
                            let _ = cmd_tx.send(DemuxCmd::Seek(target, sgen));
                        }
                        other => {
                            // Uncommon Ctl while waking: handle via self-loop by forwarding through a tiny helper next or handling inline
                            // Push through Ctl::Size / Track / Subtitle / Look / GiveWay seamlessly:
                            let _ = _tx.send(In::Ctl(other));
                        }
                    }
                }
            }
        }
    };

    pipe.abort_all();
    drop(demux_thread.join());
    drain_to_pool(&mut pipe.queue.lock().unwrap(), &pool);
    drop(audio_out);

    // Shutdown order matters: unregister WGL handles before releasing the D3D11 device/blitter.
    if let Some(w) = wgl_interop.take() {
        w.delete(&gl);
    }
    drop(d3d11_blitter.take());

    unsafe {
        if let Some(s) = rgb_scratch.take() {
            s.delete(&gl);
        }
        if let Some(s) = smooth_scratch.take() {
            s.delete(&gl);
        }
    }
    if let Some(a) = anime4k.take() {
        a.delete(&gl);
    }
    if let Some(s) = smooth.take() {
        s.delete(&gl);
    }
    video_pass.delete(&gl);
    stage.release(&gl);

    res
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn demux_main(
    lib: FfLibrary,
    url: String,
    headers_crlf: String,
    user_agent: String,
    referer: String,
    audio_files: Vec<String>,
    start_ms: i64,
    pipe: Arc<DemuxPipe>,
    clock: AudioClock,
    subs_store: Arc<Mutex<SubStore>>,
    zero_copy_flag: Arc<AtomicBool>,
    pool: BufferPool,
    cmd_rx: Receiver<DemuxCmd>,
    meta_tx: Sender<DemuxMeta>,
) {
    let fail = |msg: String| {
        let mut q = pipe.queue.lock().unwrap();
        q.error = Some(msg);
        pipe.cv.notify_all();
    };

    // Open external audio (e.g. VOE separate audio HLS) in parallel with primary video so slow CDNs don't double open latency.
    let ext_open_thread = (!audio_files.is_empty()).then(|| {
        let lib_c = lib.clone();
        let url_c = audio_files[0].clone();
        let hdr_c = headers_crlf.clone();
        let ua_c = user_agent.clone();
        let ref_c = referer.clone();
        std::thread::Builder::new()
            .name("holo-ext-audio-open".into())
            .spawn(move || FfStream::open(&lib_c, &url_c, &hdr_c, &ua_c, &ref_c, start_ms, true))
            .ok()
    }).flatten();

    let ff = match FfStream::open(&lib, &url, &headers_crlf, &user_agent, &referer, start_ms, false) {
        Ok(s) => s,
        Err(e) => {
            if let Some(h) = ext_open_thread {
                std::thread::spawn(move || drop(h.join()));
            }
            fail(e);
            return;
        }
    };
    if pipe.stop.load(Ordering::Acquire) {
        if let Some(h) = ext_open_thread {
            std::thread::spawn(move || drop(h.join()));
        }
        return;
    }
    let info = match ff.info() {
        Ok(i) => i,
        Err(e) => {
            if let Some(h) = ext_open_thread {
                std::thread::spawn(move || drop(h.join()));
            }
            fail(e);
            return;
        }
    };
    if info.w == 0 && info.num_audio == 0 && audio_files.is_empty() {
        if let Some(h) = ext_open_thread {
            std::thread::spawn(move || drop(h.join()));
        }
        fail("no playable video or audio track found".into());
        return;
    }

    let audio_tracks = ff.tracks(HOLO_FF_TRACK_AUDIO, info.num_audio);
    let sub_tracks = ff.tracks(HOLO_FF_TRACK_SUB, info.num_sub);
    let attachments = ff.attachments(info.num_attachments);

    {
        subs_store.lock().unwrap().init_tracks(&sub_tracks);
    }

    let mut initial_ext_audio: Option<FfStream> = None;
    let mut selected_audio = info.selected_audio_id;
    let mut has_ext_audio = false;
    if let Some(h) = ext_open_thread {
        if selected_audio == 0 {
            match h.join() {
                Ok(Ok(es)) => {
                    selected_audio = info.num_audio + 1;
                    has_ext_audio = true;
                    initial_ext_audio = Some(es);
                }
                Ok(Err(e)) => {
                    log::warn!("external audio open failed ({}): {e}", audio_files[0]);
                }
                Err(_) => {
                    log::warn!("external audio open thread panicked");
                }
            }
        } else {
            std::thread::spawn(move || drop(h.join()));
        }
    }

    pipe.set_aborts(Some(ff.abort_handle()), initial_ext_audio.as_ref().map(FfStream::abort_handle));
    let mut zero_copy_active = info.hwaccel && zero_copy_flag.load(Ordering::Acquire);
    if zero_copy_active {
        ff.set_d3d11_zero_copy(true);
    }
    let _ = meta_tx.send(DemuxMeta::Ready {
        info: info.clone(),
        audio: audio_tracks.clone(),
        subs: sub_tracks.clone(),
        attachments,
        selected_audio,
        selected_sub: info.selected_sub_id,
    });

    enum ExtAudioCmd {
        Attach(FfStream, i64, u64),
        Seek(i64, u64),
        Switch(String, i64, i32, u64, Sender<DemuxMeta>),
        Detach,
        Stop,
    }

    let initial_gen = clock.generation();
    let ext_eof_flag = Arc::new(AtomicBool::new(false));
    let (ext_tx, ext_rx) = channel::<ExtAudioCmd>();
    if let Some(es) = initial_ext_audio.take() {
        let _ = ext_tx.send(ExtAudioCmd::Attach(es, start_ms, initial_gen));
    }
    let ext_audio_thread = if !audio_files.is_empty() {
        let e_lib = lib.clone();
        let e_hdr = headers_crlf.clone();
        let e_ua = user_agent.clone();
        let e_ref = referer.clone();
        let e_pipe = pipe.clone();
        let e_clock = clock.clone();
        let e_eof = ext_eof_flag.clone();
        std::thread::Builder::new()
            .name("holo-ext-audio".into())
            .spawn(move || {
                let mut stream: Option<FfStream> = None;
                let mut eof = false;
                let mut active_gen: u64 = initial_gen;
                let mut discard_until: Option<i64> = if start_ms > 50 { Some(start_ms) } else { None };
                let handle_cmd = |cmd: ExtAudioCmd,
                                  stream: &mut Option<FfStream>,
                                  eof: &mut bool,
                                  active_gen: &mut u64,
                                  discard_until: &mut Option<i64>|
                 -> bool {
                    match cmd {
                        ExtAudioCmd::Attach(es, ms, sgen) => {
                            *stream = Some(es);
                            *eof = false;
                            *active_gen = sgen;
                            e_eof.store(false, Ordering::Release);
                            *discard_until = if ms > 50 { Some(ms) } else { None };
                        }
                        ExtAudioCmd::Seek(target_ms, sgen) => {
                            *active_gen = sgen;
                            *discard_until = Some(target_ms);
                            if let Some(es) = stream.as_ref() {
                                let _ = es.seek(target_ms);
                                *eof = false;
                                e_eof.store(false, Ordering::Release);
                            }
                        }
                        ExtAudioCmd::Switch(ext_url, cur_pos_ms, ext_id, sgen, m_tx) => {
                            *stream = None;
                            *eof = false;
                            *active_gen = sgen;
                            e_eof.store(false, Ordering::Release);
                            e_pipe.set_external_abort(None);
                            *discard_until = Some(cur_pos_ms);
                            match FfStream::open(&e_lib, &ext_url, &e_hdr, &e_ua, &e_ref, cur_pos_ms, true) {
                                Ok(es) => {
                                    e_pipe.set_external_abort(Some(es.abort_handle()));
                                    *stream = Some(es);
                                    let _ = m_tx.send(DemuxMeta::AudioChanged(ext_id));
                                }
                                Err(e) => {
                                    log::warn!("external audio switch failed ({ext_url}): {e}");
                                    let _ = m_tx.send(DemuxMeta::AudioChanged(0));
                                }
                            }
                        }
                        ExtAudioCmd::Detach => {
                            *stream = None;
                            *eof = false;
                            e_eof.store(false, Ordering::Release);
                            e_pipe.set_external_abort(None);
                        }
                        ExtAudioCmd::Stop => return true,
                    }
                    false
                };
                loop {
                    if e_pipe.stop.load(Ordering::Acquire) {
                        break;
                    }
                    let mut stop = false;
                    while let Ok(cmd) = ext_rx.try_recv() {
                        if handle_cmd(cmd, &mut stream, &mut eof, &mut active_gen, &mut discard_until) {
                            stop = true;
                            break;
                        }
                    }
                    if stop || e_pipe.stop.load(Ordering::Acquire) {
                        break;
                    }
                    if stream.is_none() || eof || e_clock.queued_ms() >= MAX_AUDIO_QUEUE_MS {
                        if let Ok(cmd) = ext_rx.recv_timeout(Duration::from_millis(16)) {
                            if handle_cmd(cmd, &mut stream, &mut eof, &mut active_gen, &mut discard_until) {
                                break;
                            }
                        }
                        continue;
                    }
                    if let Some(es) = stream.as_ref() {
                        match es.read_event() {
                            Ok(crate::ff::FfEvent::AudioPcm { pts_ms, samples }) => {
                                if discard_until.is_none_or(|t| pts_ms + 40 >= t) {
                                    let _ = e_clock.push_gen(active_gen, pts_ms, samples);
                                    e_pipe.cv.notify_all();
                                }
                            }
                            Ok(crate::ff::FfEvent::Eof) => {
                                eof = true;
                                e_eof.store(true, Ordering::Release);
                                e_pipe.cv.notify_all();
                            }
                            Ok(_) => {}
                            Err(e) => {
                                log::warn!("external audio error: {e}");
                                eof = true;
                                e_eof.store(true, Ordering::Release);
                                e_pipe.cv.notify_all();
                            }
                        }
                    }
                }
                e_pipe.set_external_abort(None);
            })
            .ok()
    } else {
        None
    };

    let mut av1_dec: Option<Av1Decoder> = if info.video_is_av1 && info.w > 0 && info.h > 0 {
        Av1Decoder::open(info.w, info.h, true, 7, 4).ok()
    } else {
        None
    };
    let mut av1_out: Vec<Av1Frame> = Vec::new();
    let mut seek_discard_until: Option<i64> = if start_ms > 50 { Some(start_ms) } else { None };
    let mut pre_seek_frame: Option<DecodedVideo> = None;
    let mut last_video_pts = start_ms;
    let mut active_gen = initial_gen;

    #[allow(clippy::too_many_arguments)]
    let apply_demux_cmd = |cmd: DemuxCmd,
                           ff: &FfStream,
                           info: &FfInfo,
                           audio_files: &[String],
                           pipe: &Arc<DemuxPipe>,
                           pool: &BufferPool,
                           meta_tx: &Sender<DemuxMeta>,
                           av1_dec: &mut Option<Av1Decoder>,
                           ext_tx: &Sender<ExtAudioCmd>,
                           ext_eof_flag: &Arc<AtomicBool>,
                           has_ext_audio: &mut bool,
                           selected_audio: &mut i32,
                           seek_discard_until: &mut Option<i64>,
                           pre_seek_frame: &mut Option<DecodedVideo>,
                           last_video_pts: &mut i64,
                           active_gen: &mut u64| {
        match cmd {
            DemuxCmd::Seek(target_ms, sgen) => {
                *active_gen = sgen;
                pipe.queue.lock().unwrap().eof = false;
                if *has_ext_audio {
                    ext_eof_flag.store(false, Ordering::Release);
                    let _ = ext_tx.send(ExtAudioCmd::Seek(target_ms, sgen));
                }
                if let Err(e) = ff.seek(target_ms) {
                    log::warn!("seek error: {e}");
                }
                if let Some(dec) = av1_dec.as_mut() {
                    dec.flush();
                }
                *seek_discard_until = Some(target_ms);
                if let Some(old) = pre_seek_frame.take() {
                    old.recycle(pool);
                }
                *last_video_pts = target_ms;
            }
            DemuxCmd::SelectAudio(opt_id, cur_pos_ms, sgen) => {
                *active_gen = sgen;
                pipe.queue.lock().unwrap().eof = false;
                *has_ext_audio = false;
                ext_eof_flag.store(false, Ordering::Release);
                match opt_id {
                    None => {
                        let _ = ext_tx.send(ExtAudioCmd::Detach);
                        let _ = ff.select_audio(0);
                        *selected_audio = 0;
                        pipe.set_external_abort(None);
                        let _ = meta_tx.send(DemuxMeta::AudioChanged(0));
                    }
                    Some(id) if id <= info.num_audio => {
                        let _ = ext_tx.send(ExtAudioCmd::Detach);
                        let _ = ff.select_audio(id);
                        let _ = ff.seek(cur_pos_ms);
                        if let Some(dec) = av1_dec.as_mut() {
                            dec.flush();
                        }
                        *seek_discard_until = Some(cur_pos_ms);
                        if let Some(old) = pre_seek_frame.take() {
                            old.recycle(pool);
                        }
                        *selected_audio = id;
                        pipe.set_external_abort(None);
                        let _ = meta_tx.send(DemuxMeta::AudioChanged(id));
                    }
                    Some(ext_id) => {
                        let _ = ff.select_audio(0);
                        let idx = (ext_id - info.num_audio - 1).max(0) as usize;
                        if let Some(ext_url) = audio_files.get(idx) {
                            *has_ext_audio = true;
                            *selected_audio = ext_id;
                            let _ = ext_tx.send(ExtAudioCmd::Switch(ext_url.clone(), cur_pos_ms, ext_id, sgen, meta_tx.clone()));
                        } else {
                            let _ = ext_tx.send(ExtAudioCmd::Detach);
                            *selected_audio = 0;
                            let _ = meta_tx.send(DemuxMeta::AudioChanged(0));
                        }
                    }
                }
            }
        }
    };

    let (max_q, max_q_hard) = video_queue_limits(info.w, info.h);
    let mut av1_color_trc = 0u8;
    while !pipe.stop.load(Ordering::Acquire) {
        while let Ok(cmd) = cmd_rx.try_recv() {
            apply_demux_cmd(
                cmd,
                &ff,
                &info,
                &audio_files,
                &pipe,
                &pool,
                &meta_tx,
                &mut av1_dec,
                &ext_tx,
                &ext_eof_flag,
                &mut has_ext_audio,
                &mut selected_audio,
                &mut seek_discard_until,
                &mut pre_seek_frame,
                &mut last_video_pts,
                &mut active_gen,
            );
        }

        if pipe.stop.load(Ordering::Acquire) {
            break;
        }

        // Backpressure when both video queue & audio clock buffer are full (or video queue hits hard cap).
        {
            let mut q = pipe.queue.lock().unwrap();
            while !pipe.stop.load(Ordering::Acquire)
                && should_wait_backpressure(
                    q.eof,
                    q.frames.len(),
                    max_q,
                    max_q_hard,
                    clock.queued_ms(),
                    selected_audio > 0,
                    ext_eof_flag.load(Ordering::Acquire),
                    has_ext_audio,
                )
            {
                let (guard, _) = pipe.cv.wait_timeout(q, Duration::from_millis(12)).unwrap();
                q = guard;
                if let Ok(cmd) = cmd_rx.try_recv() {
                    drop(q);
                    apply_demux_cmd(
                        cmd,
                        &ff,
                        &info,
                        &audio_files,
                        &pipe,
                        &pool,
                        &meta_tx,
                        &mut av1_dec,
                        &ext_tx,
                        &ext_eof_flag,
                        &mut has_ext_audio,
                        &mut selected_audio,
                        &mut seek_discard_until,
                        &mut pre_seek_frame,
                        &mut last_video_pts,
                        &mut active_gen,
                    );
                    break;
                }
                if !pipe.stop.load(Ordering::Acquire) {
                    continue;
                }
            }
        }

        if zero_copy_active && !zero_copy_flag.load(Ordering::Acquire) {
            ff.set_d3d11_zero_copy(false);
            zero_copy_active = false;
        }

        let q_len = pipe.queue.lock().unwrap().frames.len();
        if !should_read_primary_video(q_len, max_q, max_q_hard, has_ext_audio) {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }

        match ff.read_event_pooled(&pool) {
            Ok(crate::ff::FfEvent::VideoYuv {
                pts_ms,
                w,
                h,
                uv_w,
                uv_h,
                bpc,
                bt2020,
                full_range,
                color_space,
                color_trc,
                semiplanar,
                y_stride_px,
                uv_stride_px,
                y,
                u,
                v,
            }) => {
                last_video_pts = pts_ms;
                let frame = DecodedVideo::Yuv {
                    pts_ms,
                    w,
                    h,
                    uv_w,
                    uv_h,
                    bpc,
                    bt2020,
                    full_range,
                    color_space,
                    color_trc,
                    semiplanar,
                    y_stride_px,
                    uv_stride_px,
                    y,
                    u,
                    v,
                };
                push_decoded_frame(&pipe, &pool, frame, active_gen, &mut seek_discard_until, &mut pre_seek_frame);
            }
            Ok(crate::ff::FfEvent::VideoD3D11 {
                pts_ms,
                w,
                h,
                bt2020,
                color_space,
                color_trc,
                full_range,
                frame,
                ..
            }) => {
                last_video_pts = pts_ms;
                let d3d_frame = DecodedVideo::D3D11 {
                    pts_ms,
                    w,
                    h,
                    bt2020,
                    color_space,
                    color_trc,
                    full_range,
                    frame,
                };
                push_decoded_frame(&pipe, &pool, d3d_frame, active_gen, &mut seek_discard_until, &mut pre_seek_frame);
            }
            Ok(crate::ff::FfEvent::VideoCuda {
                pts_ms,
                w,
                h,
                bpc,
                color_space,
                color_trc,
                full_range,
                frame,
            }) => {
                last_video_pts = pts_ms;
                let cuda_frame = DecodedVideo::Cuda {
                    pts_ms,
                    w,
                    h,
                    bpc,
                    color_space,
                    color_trc,
                    full_range,
                    frame,
                };
                push_decoded_frame(&pipe, &pool, cuda_frame, active_gen, &mut seek_discard_until, &mut pre_seek_frame);
            }
            Ok(crate::ff::FfEvent::VideoDmaBuf {
                pts_ms,
                w,
                h,
                bpc,
                color_space,
                color_trc,
                full_range,
                frame,
            }) => {
                last_video_pts = pts_ms;
                let dmabuf_frame = DecodedVideo::DmaBuf {
                    pts_ms,
                    w,
                    h,
                    bpc,
                    color_space,
                    color_trc,
                    full_range,
                    frame,
                };
                push_decoded_frame(&pipe, &pool, dmabuf_frame, active_gen, &mut seek_discard_until, &mut pre_seek_frame);
            }
            Ok(crate::ff::FfEvent::VideoIoSurface {
                pts_ms,
                w,
                h,
                bpc,
                color_space,
                color_trc,
                full_range,
                frame,
            }) => {
                last_video_pts = pts_ms;
                let iosurf_frame = DecodedVideo::IoSurface {
                    pts_ms,
                    w,
                    h,
                    bpc,
                    color_space,
                    color_trc,
                    full_range,
                    frame,
                };
                push_decoded_frame(&pipe, &pool, iosurf_frame, active_gen, &mut seek_discard_until, &mut pre_seek_frame);
            }
            Ok(crate::ff::FfEvent::VideoAv1 { pts_ms, color_trc, data }) => {
                last_video_pts = pts_ms;
                if color_trc > 0 {
                    av1_color_trc = color_trc;
                }
                if av1_dec.is_none() {
                    let w = info.w.max(1280);
                    let h = info.h.max(720);
                    match Av1Decoder::open(w, h, true, 7, 4) {
                        Ok(d) => av1_dec = Some(d),
                        Err(e) => {
                            fail(format!("AV1 decoder failed: {e}"));
                            break;
                        }
                    }
                }
                if let Some(dec) = av1_dec.as_mut() {
                    av1_out.clear();
                    dec.decode_packet(&data, pts_ms * 1000, &mut av1_out);
                    for f in av1_out.drain(..) {
                        let f_pts = f.pts_us() / 1000;
                        push_decoded_frame(&pipe, &pool, DecodedVideo::Av1 { pts_ms: f_pts, color_trc: av1_color_trc, frame: f }, active_gen, &mut seek_discard_until, &mut pre_seek_frame);
                    }
                }
            }
            Ok(crate::ff::FfEvent::AudioPcm { pts_ms, samples }) => {
                if seek_discard_until.is_none_or(|t| pts_ms + 40 >= t) {
                    let _ = clock.push_gen(active_gen, pts_ms, samples);
                }
            }
            Ok(crate::ff::FfEvent::SubPkt {
                track_id,
                pts_ms,
                dur_ms,
                is_ass,
                data,
            }) => {
                subs_store.lock().unwrap().push_pkt(track_id, pts_ms, dur_ms, is_ass, &data);
            }
            Ok(crate::ff::FfEvent::SubBitmap {
                track_id,
                pts_ms,
                dur_ms,
                x,
                y,
                w,
                h,
                canvas_w,
                canvas_h,
                rgba,
            }) => {
                subs_store.lock().unwrap().push_bitmap(
                    track_id,
                    BitmapSubCue {
                        start_ms: pts_ms,
                        end_ms: pts_ms + dur_ms.max(1),
                        x,
                        y,
                        w,
                        h,
                        canvas_w,
                        canvas_h,
                        rgba,
                    },
                );
            }
            Ok(crate::ff::FfEvent::Eof) => {
                if let Some(dec) = av1_dec.as_mut() {
                    av1_out.clear();
                    dec.drain_eof(&mut av1_out);
                    for f in av1_out.drain(..) {
                        let f_pts = f.pts_us() / 1000;
                        push_decoded_frame(&pipe, &pool, DecodedVideo::Av1 { pts_ms: f_pts, color_trc: av1_color_trc, frame: f }, active_gen, &mut seek_discard_until, &mut pre_seek_frame);
                    }
                }
                {
                    let mut q = pipe.queue.lock().unwrap();
                    if pipe.video_gen.load(Ordering::Acquire) == active_gen {
                        if let Some(prev) = pre_seek_frame.take() {
                            q.frames.push_back(prev);
                        }
                        q.eof = true;
                    } else if let Some(prev) = pre_seek_frame.take() {
                        drop(q);
                        prev.recycle(&pool);
                    }
                }
                pipe.cv.notify_all();
                // Stay alive until Stop or a Seek/SelectAudio command arrives so user can seek back
                // during the final seconds and external audio finishes draining cleanly!
                let mut resumed = false;
                while !pipe.stop.load(Ordering::Acquire) {
                    match cmd_rx.recv_timeout(Duration::from_millis(20)) {
                        Ok(cmd) => {
                            apply_demux_cmd(
                                cmd,
                                &ff,
                                &info,
                                &audio_files,
                                &pipe,
                                &pool,
                                &meta_tx,
                                &mut av1_dec,
                                &ext_tx,
                                &ext_eof_flag,
                                &mut has_ext_audio,
                                &mut selected_audio,
                                &mut seek_discard_until,
                                &mut pre_seek_frame,
                                &mut last_video_pts,
                                &mut active_gen,
                            );
                            resumed = true;
                            break;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                if !resumed {
                    break;
                }
            }
            Err(e) => {
                if !pipe.stop.load(Ordering::Acquire) {
                    fail(e);
                }
                break;
            }
        }
        let _ = last_video_pts;
    }

    pipe.abort_all();
    let _ = ext_tx.send(ExtAudioCmd::Stop);
    if let Some(h) = ext_audio_thread {
        let _ = h.join();
    }
    pipe.set_aborts(None, None);
}

fn should_wait_backpressure(
    q_eof: bool,
    q_len: usize,
    max_q: usize,
    max_q_hard: usize,
    audio_queued_ms: i64,
    need_audio: bool,
    ext_audio_eof: bool,
    has_ext_audio: bool,
) -> bool {
    if q_eof {
        return false;
    }
    if has_ext_audio {
        q_len >= max_q && (!need_audio || ext_audio_eof || audio_queued_ms >= MAX_AUDIO_QUEUE_MS)
    } else {
        (q_len >= max_q && (!need_audio || audio_queued_ms >= MAX_AUDIO_QUEUE_MS)) || q_len >= max_q_hard
    }
}

fn should_read_primary_video(q_len: usize, max_q: usize, max_q_hard: usize, has_ext_audio: bool) -> bool {
    if has_ext_audio { q_len < max_q } else { q_len < max_q_hard }
}

fn push_decoded_frame(
    pipe: &Arc<DemuxPipe>,
    pool: &BufferPool,
    frame: DecodedVideo,
    active_gen: u64,
    seek_discard_until: &mut Option<i64>,
    pre_seek_frame: &mut Option<DecodedVideo>,
) {
    if pipe.video_gen.load(Ordering::Acquire) != active_gen {
        frame.recycle(pool);
        return;
    }
    if let Some(target) = *seek_discard_until {
        if frame.pts_ms() + 40 < target {
            if let Some(old) = pre_seek_frame.replace(frame) {
                old.recycle(pool);
            }
            return;
        }
        *seek_discard_until = None;
        if let Some(prev) = pre_seek_frame.take() {
            prev.recycle(pool);
        }
    }
    let mut q = pipe.queue.lock().unwrap();
    if pipe.video_gen.load(Ordering::Acquire) != active_gen {
        drop(q);
        frame.recycle(pool);
        return;
    }
    q.frames.push_back(frame);
    drop(q);
    pipe.cv.notify_all();
}

#[cfg(all(test, any(target_os = "linux", windows, target_os = "macos")))]
mod tests {
    use super::*;
    use holo_video_gl::video_pass::VideoPass;

    #[test]
    fn parses_desktop_player_options_and_look_changes() {
        let set = vec![
            ("user-agent".into(), "Holo/1.0".into()),
            ("referrer".into(), "https://ex.com/".into()),
            ("sid".into(), "no".into()),
            ("interpolation".into(), "yes".into()),
        ];
        let lists = vec![
            ("http-header-fields".into(), "append".into(), "Origin: https://ex.com".into()),
            ("audio-files".into(), "append".into(), "http://127.0.0.1/a.m3u8".into()),
            ("glsl-shaders".into(), "append".into(), "/d/Anime4K_Restore_CNN_S.glsl".into()),
        ];
        let p = parse_opts(&set, &lists, 0);
        assert_eq!(p.user_agent, "Holo/1.0");
        assert_eq!(p.referer, "https://ex.com/");
        assert_eq!(p.headers_crlf, "Origin: https://ex.com\r\n");
        assert_eq!(p.audio_files, ["http://127.0.0.1/a.m3u8"]);
        assert!(!p.subs_on);
        assert!(p.anime4k);
        assert!(p.smooth);

        let mut a4k = p.anime4k;
        let mut smooth = p.smooth;
        apply_look_opts(
            &LookCtl {
                set: vec![("interpolation".into(), "no".into())],
                lists: vec![("glsl-shaders".into(), "clr".into(), "".into())],
                vsr: false,
                frames: 0,
                hdr: None,
                app_scales: false,
            },
            &mut a4k,
            &mut smooth,
        );
        assert!(!a4k && !smooth);
    }

    #[test]
    fn ext_audio_caps_primary_video_reads_without_deadlocking_audio() {
        // When external audio is active and still filling (< MAX_AUDIO_QUEUE_MS),
        // demux_main must NOT wait on cv, yet MUST refuse unbounded primary video reads.
        assert!(!should_wait_backpressure(false, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, 0, true, false, true));
        assert!(!should_read_primary_video(MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, true));
        assert!(should_read_primary_video(MAX_VIDEO_QUEUE - 1, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, true));
        // Once external audio hits EOF or fills up, wait cleanly.
        assert!(should_wait_backpressure(false, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, 0, true, true, true));
        assert!(should_wait_backpressure(false, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, MAX_AUDIO_QUEUE_MS, true, false, true));
        // Interleaved audio keeps reading until MAX_VIDEO_QUEUE_HARD, then stops.
        assert!(should_read_primary_video(MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, false));
        assert!(!should_read_primary_video(MAX_VIDEO_QUEUE_HARD, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, false));
        assert!(should_wait_backpressure(false, MAX_VIDEO_QUEUE_HARD, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, 0, true, false, false));
    }

    #[test]
    fn sub_store_deduplicates_mkv_ass_cues_across_seeks() {
        let store = SubStore::new();
        {
            let mut s = store.lock().unwrap();
            s.init_tracks(&[FfTrack {
                id: 1,
                is_default: true,
                is_ass: true,
                is_bitmap: false,
                extradata: b"[Script Info]\nPlayResX: 1280\nPlayResY: 720\n".to_vec(),
                lang: "eng".into(),
                title: "Main".into(),
                codec: "ass".into(),
            }]);
            s.push_pkt(1, 1000, 2000, true, b"0,0,Default,,0,0,0,,Hello Holo");
            s.push_pkt(1, 1000, 2000, true, b"0,0,Default,,0,0,0,,Hello Holo");
        }
        let s = store.lock().unwrap();
        assert_eq!(s.docs.get(&1).unwrap().cues.len(), 1);
    }

    /// Runs `holo-video-gl` (`VideoPass`, `AssCompositor`, `Anime4k`, `Smooth`) on a real
    /// off-screen OpenGL context (if available on host) and verifies top-row-first orientation
    /// and ASS subtitle compositing with zero upside-down flip.
    #[cfg(target_os = "linux")]
    #[test]
    fn desktop_gl_yuv_anime4k_smooth_and_ass_composite_upright() {
        use glutin::config::{ConfigSurfaceTypes, ConfigTemplateBuilder};
        use glutin::context::ContextAttributesBuilder;
        use glutin::prelude::*;

        let Ok(devs) = glutin::api::egl::device::Device::query_devices() else {
            return;
        };
        let Some(dev) = devs
            .filter(|d| !d.extensions().contains("EGL_MESA_device_software"))
            .next()
            .or_else(|| glutin::api::egl::device::Device::query_devices().ok().and_then(|mut it| it.next()))
        else {
            return;
        };
        let Ok(display) = (unsafe { glutin::api::egl::display::Display::with_device(&dev, None) }) else {
            return;
        };
        let template = ConfigTemplateBuilder::new().with_surface_type(ConfigSurfaceTypes::empty()).build();
        let Ok(mut configs) = (unsafe { display.find_configs(template) }) else {
            return;
        };
        let Some(config) = configs.next() else {
            return;
        };
        let Ok(ctx) = (unsafe { display.create_context(&config, &ContextAttributesBuilder::new().build(None)) }) else {
            return;
        };
        let Ok(_cur) = ctx.make_current_surfaceless() else {
            return;
        };
        let gl = unsafe { glow::Context::from_loader_function_cstr(|s| display.get_proc_address(s)) };
        let renderer = unsafe { gl.get_parameter_string(glow::RENDERER) };
        let version = unsafe { gl.get_parameter_string(glow::VERSION) };
        println!("GL test running on: {renderer} ({version})");

        // 256x128 YUV420P frame: top half solid red (BT.709 Y=63,U=102,V=240), bottom half blue (Y=32,U=240,V=118)
        let (vw, vh) = (256u32, 128u32);
        let (uvw, uvh) = (vw / 2, vh / 2);
        let mut y = vec![0u8; (vw * vh) as usize];
        let mut u = vec![0u8; (uvw * uvh) as usize];
        let mut v = vec![0u8; (uvw * uvh) as usize];
        for row in 0..vh as usize {
            let top = row < (vh as usize / 2);
            let yv = if top { 63u8 } else { 32u8 };
            y[row * vw as usize..(row + 1) * vw as usize].fill(yv);
        }
        for row in 0..uvh as usize {
            let top = row < (uvh as usize / 2);
            let (uv_v, vv) = if top { (102u8, 240u8) } else { (240u8, 118u8) };
            u[row * uvw as usize..(row + 1) * uvw as usize].fill(uv_v);
            v[row * uvw as usize..(row + 1) * uvw as usize].fill(vv);
        }

        let mut pass = VideoPass::new(&gl);
        pass.upload_yuv_planes(&gl, (vw, vh), (uvw, uvh), 8, vw as i32, uvw as i32, &y, &u, &v, false, false, None, (0, 0.0));

        // Ensure Anime4k and Smooth shaders both compile & run cleanly on desktop GL too!
        let mut a4k = Anime4k::new(&gl).expect("Anime4k compiles on desktop GL");
        let smooth = Smooth::new(&gl).expect("Smooth compiles on desktop GL");

        // Render top-red / bottom-blue frame into intermediate texture, run Anime4k, draw upright into target FBO
        let mut rgb_slot = None;
        let mut out_slot = None;
        let rgb = unsafe { ScratchTex::ensure(&mut rgb_slot, &gl, vw, vh) }.unwrap();
        let out = unsafe { ScratchTex::ensure(&mut out_slot, &gl, vw, vh) }.unwrap();
        unsafe {
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::SCISSOR_TEST);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(rgb.fbo));
            gl.viewport(0, 0, vw as i32, vh as i32);
        }
        pass.draw_yuv(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));
        a4k.process(&gl, Source::Texture(rgb.tex), vw, vh).expect("Anime4k process");
        assert!(a4k.has_output(), "Anime4k should produce output texture");

        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out.fbo));
            gl.viewport(0, 0, vw as i32, vh as i32);
        }
        a4k.draw(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));

        let mut comp = AssCompositor::new();
        let doc = SubtitleDoc::parse_ass(
            "[Script Info]\nPlayResX: 256\nPlayResY: 128\n\n[V4+ Styles]\n\
             Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
             Style: Default,Sans,40,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,1,0,0,0,100,100,0,0,1,1,0,2,8,8,8,1\n\n\
             [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
             Dialogue: 0,0:00:00.00,0:00:05.00,Default,,0,0,0,,HELLO\n",
        );
        let (sw, sh, rgba, _) = comp.render(&doc, 1000, 0, vw, vh, 100).expect("ASS compositor renders HELLO");
        assert!(sw > 0 && sh > 0, "expected non-empty subtitle bitmap");
        pass.upload_subtitle(&gl, sw, sh, rgba);
        pass.draw_subtitle(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));

        let mut px = vec![0u8; (vw * vh * 4) as usize];
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(out.fbo));
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            gl.read_pixels(0, 0, vw as i32, vh as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
        }

        // Row 4 (top band): red (through VideoPass -> Anime4k -> out FBO!)
        let top_idx = (4 * vw as usize + (vw as usize / 2)) * 4;
        assert!(px[top_idx] > 180 && px[top_idx + 2] < 60, "expected top red pixel, got {:?}", &px[top_idx..top_idx + 4]);
        // Row vh - 4, col 4 (bottom-left edge away from centered text): blue
        let bot_idx = ((vh as usize - 4) * vw as usize + 4) * 4;
        assert!(px[bot_idx + 2] > 180 && px[bot_idx] < 60, "expected bottom blue pixel, got {:?}", &px[bot_idx..bot_idx + 4]);
        // Lower-center subtitle band must contain bright white ASS glyphs over blue background
        let mut white_sub_px = 0usize;
        for row in (vh as usize / 2)..(vh as usize) {
            for col in (vw as usize / 4)..(3 * vw as usize / 4) {
                let idx = (row * vw as usize + col) * 4;
                if px[idx] > 180 && px[idx + 1] > 180 && px[idx + 2] > 180 {
                    white_sub_px += 1;
                }
            }
        }
        assert!(white_sub_px >= 20, "expected white ASS subtitle pixels in bottom center, got {white_sub_px}");
        println!("GL test verified: top={:?} bot={:?} white_sub_px={white_sub_px}", &px[top_idx..top_idx + 4], &px[bot_idx..bot_idx + 4]);

        unsafe {
            if let Some(s) = rgb_scratch_drop(rgb_slot) {
                s.delete(&gl);
            }
            if let Some(s) = rgb_scratch_drop(out_slot) {
                s.delete(&gl);
            }
        }
        a4k.delete(&gl);
        smooth.delete(&gl);
        pass.delete(&gl);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn desktop_gl_nv12_and_p010_render_accurate_colors_upright() {
        use glutin::config::{ConfigSurfaceTypes, ConfigTemplateBuilder};
        use glutin::context::ContextAttributesBuilder;
        use glutin::prelude::*;

        let Ok(devs) = glutin::api::egl::device::Device::query_devices() else {
            return;
        };
        let Some(dev) = devs
            .filter(|d| !d.extensions().contains("EGL_MESA_device_software"))
            .next()
            .or_else(|| glutin::api::egl::device::Device::query_devices().ok().and_then(|mut it| it.next()))
        else {
            return;
        };
        let Ok(display) = (unsafe { glutin::api::egl::display::Display::with_device(&dev, None) }) else {
            return;
        };
        let template = ConfigTemplateBuilder::new().with_surface_type(ConfigSurfaceTypes::empty()).build();
        let Ok(mut configs) = (unsafe { display.find_configs(template) }) else {
            return;
        };
        let Some(config) = configs.next() else {
            return;
        };
        let Ok(ctx) = (unsafe { display.create_context(&config, &ContextAttributesBuilder::new().build(None)) }) else {
            return;
        };
        let Ok(_cur) = ctx.make_current_surfaceless() else {
            return;
        };
        let gl = unsafe { glow::Context::from_loader_function_cstr(|s| display.get_proc_address(s)) };

        let (vw, vh) = (128u32, 64u32);
        let (uvw, uvh) = (vw / 2, vh / 2);
        let mut out_slot = None;
        let out = unsafe { ScratchTex::ensure(&mut out_slot, &gl, vw, vh) }.unwrap();
        let mut pass = VideoPass::new(&gl);

        unsafe {
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::SCISSOR_TEST);
        }

        // 1. 8-bit NV12: upload 2 frames so frame #2 exercises the PBO async DMA path
        let mut nv12_y = vec![0u8; (vw * vh) as usize];
        let mut nv12_uv = vec![0u8; (uvw * uvh * 2) as usize];
        for row in 0..vh as usize {
            nv12_y[row * vw as usize..(row + 1) * vw as usize].fill(if row < vh as usize / 2 { 63 } else { 32 });
        }
        for row in 0..uvh as usize {
            let (uv, vv) = if row < uvh as usize / 2 { (102u8, 240u8) } else { (240u8, 118u8) };
            for col in 0..uvw as usize {
                let i = (row * uvw as usize + col) * 2;
                nv12_uv[i] = uv;
                nv12_uv[i + 1] = vv;
            }
        }
        pass.upload_nv12_p010(&gl, (vw, vh), (uvw, uvh), 8, vw as i32, uvw as i32, &nv12_y, &nv12_uv, false, false);
        pass.upload_nv12_p010(&gl, (vw, vh), (uvw, uvh), 8, vw as i32, uvw as i32, &nv12_y, &nv12_uv, false, false);
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out.fbo));
            gl.viewport(0, 0, vw as i32, vh as i32);
        }
        pass.draw_yuv(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));
        let mut px = vec![0u8; (vw * vh * 4) as usize];
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(out.fbo));
            gl.read_pixels(0, 0, vw as i32, vh as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
        }
        let top_idx = (4 * vw as usize + vw as usize / 2) * 4;
        let bot_idx = ((vh as usize - 4) * vw as usize + vw as usize / 2) * 4;
        assert!(px[top_idx] > 180 && px[top_idx + 2] < 60, "NV12 PBO expected top red, got {:?}", &px[top_idx..top_idx + 4]);
        assert!(px[bot_idx + 2] > 180 && px[bot_idx] < 60, "NV12 PBO expected bottom blue, got {:?}", &px[bot_idx..bot_idx + 4]);

        // 2. 10-bit P010LE: upload 2 frames so frame #2 exercises the 16-bit PBO async DMA path
        let mut p010_y = vec![0u8; (vw * vh * 2) as usize];
        let mut p010_uv = vec![0u8; (uvw * uvh * 4) as usize];
        for row in 0..vh as usize {
            let y10 = if row < vh as usize / 2 { 63u16 * 4 } else { 32u16 * 4 };
            let bytes = (y10 << 6).to_le_bytes();
            for col in 0..vw as usize {
                let i = (row * vw as usize + col) * 2;
                p010_y[i..i + 2].copy_from_slice(&bytes);
            }
        }
        for row in 0..uvh as usize {
            let (u10, v10) = if row < uvh as usize / 2 { (102u16 * 4, 240u16 * 4) } else { (240u16 * 4, 118u16 * 4) };
            let ub = (u10 << 6).to_le_bytes();
            let vb = (v10 << 6).to_le_bytes();
            for col in 0..uvw as usize {
                let i = (row * uvw as usize + col) * 4;
                p010_uv[i..i + 2].copy_from_slice(&ub);
                p010_uv[i + 2..i + 4].copy_from_slice(&vb);
            }
        }
        pass.upload_nv12_p010(&gl, (vw, vh), (uvw, uvh), 10, vw as i32, uvw as i32, &p010_y, &p010_uv, false, false);
        pass.upload_nv12_p010(&gl, (vw, vh), (uvw, uvh), 10, vw as i32, uvw as i32, &p010_y, &p010_uv, false, false);
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out.fbo));
            gl.viewport(0, 0, vw as i32, vh as i32);
        }
        pass.draw_yuv(&gl, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(out.fbo));
            gl.read_pixels(0, 0, vw as i32, vh as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
        }
        assert!(px[top_idx] > 180 && px[top_idx + 2] < 60, "P010 PBO expected top red, got {:?}", &px[top_idx..top_idx + 4]);
        assert!(px[bot_idx + 2] > 180 && px[bot_idx] < 60, "P010 PBO expected bottom blue, got {:?}", &px[bot_idx..bot_idx + 4]);

        // 3. draw_rgba_tex (used by WGL_NV_DX_interop2): verify alpha=0 input outputs opaque alpha=255 and upright colors
        let mut rgba_in = vec![0u8; (vw * vh * 4) as usize];
        for row in 0..vh as usize {
            let (r, b) = if row < vh as usize / 2 { (250u8, 5u8) } else { (5u8, 250u8) };
            for col in 0..vw as usize {
                let i = (row * vw as usize + col) * 4;
                rgba_in[i] = r;
                rgba_in[i + 1] = 0;
                rgba_in[i + 2] = b;
                rgba_in[i + 3] = 0;
            }
        }
        let rgba_tex = unsafe { gl.create_texture().unwrap() };
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(rgba_tex));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                vw as i32,
                vh as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&rgba_in)),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out.fbo));
            gl.viewport(0, 0, vw as i32, vh as i32);
        }
        pass.draw_rgba_tex(&gl, rgba_tex, (0.0, vh as f32, vw as f32, -(vh as f32)), (vw, vh));
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(out.fbo));
            gl.read_pixels(0, 0, vw as i32, vh as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
            gl.delete_texture(rgba_tex);
        }
        assert_eq!(px[top_idx + 3], 255, "draw_rgba_tex must force alpha=255");
        assert!(px[top_idx] > 240 && px[top_idx + 2] < 15, "draw_rgba_tex expected top red, got {:?}", &px[top_idx..top_idx + 4]);
        assert!(px[bot_idx + 2] > 240 && px[bot_idx] < 15, "draw_rgba_tex expected bottom blue, got {:?}", &px[bot_idx..bot_idx + 4]);
        println!("NV12/P010 PBO + draw_rgba_tex GL test verified: top={:?} bot={:?}", &px[top_idx..top_idx + 4], &px[bot_idx..bot_idx + 4]);

        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if let Some(s) = rgb_scratch_drop(out_slot) {
                s.delete(&gl);
            }
        }
        pass.delete(&gl);
    }

    fn rgb_scratch_drop<T>(o: Option<T>) -> Option<T> {
        o
    }
}
