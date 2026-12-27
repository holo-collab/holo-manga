//! The video player of the iPhone: primarily `holo-player` (`wgpu` Metal zero-copy with
//! VideoToolbox IOSurface import, CoreAudio AudioQueue, dav1d NEON AV1, and libass CoreText),
//! with Apple's AVPlayer (`csrc/video.m`) kept as an optional fallback (`--no-fallback` or builds
//! without static FFmpeg).

use holo_rtx_player::engine::{Ctl, DirectVideoPresenter, Engine as HoloEngine, GiveWay, GlHost, Note, Options, SubOverlayFrame, TrackInfo, TrackKind, WgpuHost};
use serde_json::{Value, json};
use std::ffi::{CString, c_char, c_int, c_void};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[repr(C)]
#[derive(Clone, Copy)]
struct HvState {
    playing: c_int,
    buffering: c_int,
    pos_ms: i64,
    dur_ms: i64,
    w: c_int,
    h: c_int,
    ended: c_int,
    failed: c_int,
    // 0 not known yet, 1 the stream holds a sound track, 2 it holds none
    sound: c_int,
    err: [c_char; 320],
}

unsafe extern "C" {
    fn hv_open(url: *const c_char, headers: *const c_char, resume_ms: i64, master: *const c_char) -> *mut c_void;
    fn hv_open_ex(
        url: *const c_char,
        headers: *const c_char,
        resume_ms: i64,
        master: *const c_char,
        direct_layer: c_int,
        wake_cb: Option<extern "C" fn()>,
    ) -> *mut c_void;
    fn hv_close(h: *mut c_void);
    fn hv_is_direct(h: *mut c_void) -> c_int;
    fn hv_peek_dirty(h: *mut c_void) -> c_int;
    fn hv_take_tracks_dirty(h: *mut c_void) -> c_int;
    fn hv_set_osd_visible(h: *mut c_void, visible: c_int);
    fn hv_play(h: *mut c_void, play: c_int);
    fn hv_seek(h: *mut c_void, ms: i64);
    fn hv_speed(h: *mut c_void, speed: f32);
    fn hv_volume(h: *mut c_void, vol: f32);
    fn hv_state(h: *mut c_void, out: *mut HvState);
    fn hv_audio_session(active: c_int);
    fn hm_available() -> c_int;
    fn hm_open(url: *const c_char, headers: *const c_char, resume_ms: i64, audio: *const c_char) -> *mut c_void;
    fn hm_tracks_raw(h: *mut c_void, dst: *mut c_char, cap: usize) -> c_int;
    fn hm_set_track(h: *mut c_void, kind: c_int, mpv_id: c_int);
    fn hm_set_ext_sub(h: *mut c_void, path: *const c_char);
    fn hm_stats(h: *mut c_void, dst: *mut c_char, cap: usize) -> c_int;
    fn hv_tracks(h: *mut c_void, dst: *mut c_char, cap: usize) -> c_int;
    fn hv_select(h: *mut c_void, kind: c_int, id: c_int);
    fn hv_cue(h: *mut c_void, dst: *mut c_char, cap: usize) -> c_int;
    fn hv_caption(text: *const c_char, bottom: f64, width: f64);
    fn hv_frame(h: *mut c_void, dst: *mut u8, cap: usize, w: *mut c_int, h: *mut c_int) -> c_int;
    fn hv_set_background(h: *mut c_void, bg: c_int);
    fn hv_register_interruptions(cb: extern "C" fn(c_int, c_int));
    fn holo_ios_video_layer_set_active(active: c_int);
    fn holo_ios_video_layer_flush(remove_image: c_int);
    fn holo_ios_video_layer_enqueue(cv_pixel_buffer: *mut c_void, pts_ms: i64, dur_ms: i64) -> c_int;
}

struct AppleDisplayLayerPresenter;

impl DirectVideoPresenter for AppleDisplayLayerPresenter {
    fn enqueue_cv_pixel_buffer(&self, pixbuf: *mut c_void, pts_ms: i64, dur_ms: i64) -> bool {
        unsafe { holo_ios_video_layer_enqueue(pixbuf, pts_ms, dur_ms) != 0 }
    }

    fn flush(&self, remove_image: bool) {
        unsafe { holo_ios_video_layer_flush(remove_image as c_int) };
    }

    fn set_active(&self, active: bool, _w: u32, _h: u32, _fps: f32) {
        unsafe { holo_ios_video_layer_set_active(active as c_int) };
    }
}

pub use crate::playback::State;

/// One picture, as RGBA (fallback CPU path).
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// One finished picture: zero-copy Metal `wgpu::Texture` (from `holo-player`) or CPU RGBA (AVPlayer).
pub enum VideoOutput {
    Texture { w: u32, h: u32, tex: wgpu::Texture },
    Rgba(Frame),
}

struct HoloShared {
    state: State,
    state_dirty: bool,
    tracks: Vec<TrackInfo>,
    tracks_ready: bool,
    tracks_dirty: bool,
    pending_output: bool,
    direct_overlay: bool,
    pending_direct_overlay: Option<(bool, u32, u32, f32)>,
    pending_sub_overlay: Option<Option<SubOverlayFrame>>,
    osd_visible: bool,
    frames_shown: u64,
    backend_note: String,
}

struct HoloVideo {
    engine: HoloEngine,
    shared: Arc<Mutex<HoloShared>>,
    audio_names: Vec<String>,
}

impl Drop for HoloVideo {
    fn drop(&mut self) {
        self.engine.send(Ctl::Stop);
        unsafe { hv_audio_session(0) };
    }
}

struct LegacyVideo {
    h: *mut c_void,
    mpv: bool,
    direct: bool,
    audio_names: Vec<String>,
    buf: Vec<u8>,
}

extern "C" fn avplayer_wake_trampoline() {
    crate::uikit::wake();
}

impl Drop for LegacyVideo {
    fn drop(&mut self) {
        unsafe { hv_close(self.h) };
    }
}

enum Inner {
    Holo(HoloVideo),
    Legacy(LegacyVideo),
}

pub struct Video {
    inner: Inner,
}

/// The most a CPU-copied picture may be: 4K, in bytes.
const MAX_FRAME: usize = 3840 * 2160 * 4;

fn language_name(code: &str) -> Option<&'static str> {
    Some(match code.to_lowercase().as_str() {
        "ja" | "jpn" | "jp" => "Japanese",
        "en" | "eng" => "English",
        "it" | "ita" => "Italian",
        "es" | "spa" => "Spanish",
        "fr" | "fre" | "fra" => "French",
        "de" | "ger" | "deu" => "German",
        "pt" | "por" => "Portuguese",
        "id" | "ind" => "Indonesian",
        "ru" | "rus" => "Russian",
        "ko" | "kor" => "Korean",
        "zh" | "chi" | "zho" => "Chinese",
        "ar" | "ara" => "Arabic",
        _ => return None,
    })
}

fn code_for_name(name: &str) -> &'static str {
    ["ja", "en", "es", "pt", "fr", "de", "it", "ru", "ar", "ko", "zh", "id", "th", "vi", "tr", "pl"]
        .into_iter()
        .find(|c| language_name(c).is_some_and(|n| n.eq_ignore_ascii_case(name)))
        .unwrap_or("")
}

fn holo_tracks_json(list: &[TrackInfo], external_names: &[String]) -> String {
    let (mut tracks, mut audio, mut sub) = (Vec::new(), Value::Null, Value::Null);
    let (mut ai, mut si, mut ext) = (0i64, 0i64, 0usize);
    for t in list {
        let (id, k) = match t.kind {
            TrackKind::Audio => {
                ai += 1;
                (1000 + ai - 1, "audio")
            }
            TrackKind::Sub => {
                if t.external {
                    continue;
                }
                si += 1;
                (2000 + si - 1, "sub")
            }
        };
        let mut lang = t.lang.clone();
        let named = (k == "audio" && t.external).then(|| {
            ext += 1;
            external_names.get(ext - 1).filter(|n| !n.is_empty()).cloned()
        });
        let label = if let Some(Some(n)) = named {
            if lang.is_empty() {
                lang = code_for_name(&n).to_string();
            }
            n
        } else {
            match (
                (!t.title.is_empty()).then_some(t.title.as_str()),
                language_name(&lang),
            ) {
                (Some(title), _) => title.to_string(),
                (None, Some(name)) => name.to_string(),
                (None, None) => format!("Track {}", if k == "audio" { ai } else { si }),
            }
        };
        if t.selected {
            if k == "audio" {
                audio = json!(id);
            } else {
                sub = json!(id);
            }
        }
        tracks.push(json!({"id": id, "kind": k, "lang": lang, "label": label}));
    }
    json!({"sub": sub, "audio": audio, "tracks": tracks}).to_string()
}

fn holo_engine_track_id(list: &[TrackInfo], subtitles: bool, app_id: i64) -> Option<i64> {
    let want = if subtitles { TrackKind::Sub } else { TrackKind::Audio };
    let base = if subtitles { 2000 } else { 1000 };
    if app_id < base {
        return None;
    }
    let pos = (app_id - base) as usize;
    list.iter()
        .filter(|t| t.kind == want && !(subtitles && t.external))
        .nth(pos)
        .map(|t| t.id)
}

impl Video {
    /// True when the native `holo-player` (`wgpu` Metal zero-copy + static FFmpeg/libass) is linked in.
    pub fn holo_built() -> bool {
        holo_rtx_player::ff::available(None)
    }

    /// Starts the primary `holo-player` (`wgpu` Metal zero-copy) engine on `url`.
    /// `wake` is called from the video thread whenever a new frame or state change arrives so the
    /// UI loop draws at exact native video FPS (and 0 FPS when paused) instead of 120 Hz polling.
    #[allow(clippy::too_many_arguments)]
    pub fn open_holo(
        wgpu: WgpuHost,
        url: &str,
        headers: &[(String, String)],
        resume_ms: i64,
        audio: &[String],
        audio_names: &[String],
        size: (u32, u32),
        allow_direct_overlay: bool,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Video> {
        if url.trim().is_empty() {
            return None;
        }
        unsafe { hv_audio_session(1) };

        let mut set: Vec<(String, String)> = Vec::new();
        let mut lists: Vec<(String, String, String)> = Vec::new();
        for (k, v) in headers {
            let clean_k = k.replace(['\n', '\r', '\0'], " ");
            let clean_v = v.replace(['\n', '\r', '\0'], " ");
            if clean_k.eq_ignore_ascii_case("user-agent") {
                set.push(("user-agent".into(), clean_v));
            } else if clean_k.eq_ignore_ascii_case("referer") || clean_k.eq_ignore_ascii_case("referrer") {
                set.push(("referrer".into(), clean_v));
            } else if !clean_k.is_empty() {
                lists.push(("http-header-fields".into(), "append".into(), format!("{clean_k}: {clean_v}")));
            }
        }
        for a in audio {
            let clean = a.replace(['\n', '\r', '\0'], "");
            if !clean.is_empty() {
                lists.push(("audio-files".into(), "append".into(), clean));
            }
        }

        let shared = Arc::new(Mutex::new(HoloShared {
            state: State {
                playing: true,
                buffering: true,
                pos_ms: resume_ms.max(0),
                ..State::default()
            },
            state_dirty: false,
            tracks: Vec::new(),
            tracks_ready: false,
            tracks_dirty: false,
            pending_output: false,
            direct_overlay: false,
            pending_direct_overlay: None,
            pending_sub_overlay: None,
            osd_visible: true,
            frames_shown: 0,
            backend_note: String::new(),
        }));
        let shared_cb = shared.clone();

        let opts = Options {
            url: url.to_string(),
            title: String::new(),
            start_ms: resume_ms.max(0),
            set,
            lists,
            rtx: None,
            quality: 0,
            vsr: false,
            hdr: None,
            frames: 0,
            mpv_lib: None,
            holo_ffmpeg_lib: None,
            size: (size.0.max(1), size.1.max(1)),
            app_scales: true,
            give_way: GiveWay::default(),
            host: GlHost {},
            wgpu: Some(wgpu),
            android_surface: None,
            direct_presenter: allow_direct_overlay
                .then(|| Arc::new(AppleDisplayLayerPresenter) as Arc<dyn DirectVideoPresenter>),
        };

        let engine = HoloEngine::start(opts, move |note| match note {
            Note::State { playing, buffering, pos_ms, dur_ms, w, h } => {
                let should_wake = {
                    let mut g = shared_cb.lock().unwrap();
                    let status_changed = g.state.playing != playing
                        || g.state.buffering != buffering
                        || g.state.dur_ms != dur_ms
                        || g.state.w != w as i32
                        || g.state.h != h as i32;
                    // While actively playing in GPU mode, `Note::Frame` already wakes UIKit at native video FPS.
                    // In DirectOverlay mode, keep `CADisplayLink` completely paused (0 Hz / 0 Metal draws)
                    // unless paused/buffering or OSD is visible (updating the seekbar every 1s).
                    let pos_wake = if g.direct_overlay {
                        (!playing || buffering || g.osd_visible) && (g.state.pos_ms / 1000 != pos_ms / 1000)
                    } else {
                        (!playing || buffering) && (g.state.pos_ms / 500 != pos_ms / 500)
                    };
                    g.state.playing = playing;
                    g.state.buffering = buffering;
                    g.state.pos_ms = pos_ms;
                    g.state.dur_ms = dur_ms;
                    g.state.w = w as i32;
                    g.state.h = h as i32;
                    if status_changed || pos_wake {
                        g.state_dirty = true;
                        true
                    } else {
                        false
                    }
                };
                if should_wake {
                    wake();
                }
            }
            Note::Frame => {
                {
                    let mut g = shared_cb.lock().unwrap();
                    g.frames_shown = g.frames_shown.saturating_add(1);
                    g.pending_output = true;
                }
                wake();
            }
            Note::DirectOverlay { active, w, h, fps } => {
                {
                    let mut g = shared_cb.lock().unwrap();
                    g.direct_overlay = active;
                    g.pending_direct_overlay = Some((active, w, h, fps));
                    if !active {
                        g.pending_sub_overlay = Some(None);
                    }
                }
                wake();
            }
            Note::SubOverlay(sub) => {
                {
                    let mut g = shared_cb.lock().unwrap();
                    g.pending_sub_overlay = Some(sub);
                }
                wake();
            }
            Note::Tracks(t) => {
                let has_audio = t.iter().any(|x| x.kind == TrackKind::Audio);
                {
                    let mut g = shared_cb.lock().unwrap();
                    g.state.sound = Some(has_audio);
                    g.tracks = t;
                    g.tracks_ready = true;
                    g.tracks_dirty = true;
                }
                wake();
            }
            Note::Ended => {
                {
                    let mut g = shared_cb.lock().unwrap();
                    g.state.ended = true;
                    g.state.playing = false;
                    g.state.buffering = false;
                    g.state_dirty = true;
                }
                wake();
            }
            Note::Failed(msg) => {
                log::warn!("video: holo-player failed: {msg}");
                {
                    let mut g = shared_cb.lock().unwrap();
                    g.state.failed = Some(msg);
                    g.state.playing = false;
                    g.state.buffering = false;
                    g.state_dirty = true;
                }
                wake();
            }
            Note::Said(msg) => {
                log::info!("video: holo-player: {msg}");
                let mut g = shared_cb.lock().unwrap();
                g.state.note = msg.clone();
                if msg.contains("wgpu zero-copy") || msg.contains("wgpu video ready") {
                    g.backend_note = msg;
                }
            }
            Note::Lowered(msg) => {
                log::info!("video: holo-player lowered: {msg}");
                wake();
            }
        });

        Some(Video {
            inner: Inner::Holo(HoloVideo {
                engine,
                shared,
                audio_names: audio_names.to_vec(),
            }),
        })
    }

    /// Starts Apple's AVPlayer on `url` with request headers (CPU frame-copy path).
    #[allow(dead_code)]
    pub fn open(url: &str, headers: &[(String, String)], resume_ms: i64) -> Option<Video> {
        Self::open_with(url, headers, resume_ms, None, false)
    }

    /// Starts Apple's AVPlayer rendered directly into hardware `AVPlayerLayer` (zero-copy, Audio DSP offload).
    pub fn open_direct(url: &str, headers: &[(String, String)], resume_ms: i64) -> Option<Video> {
        Self::open_with(url, headers, resume_ms, None, true)
    }

    /// Starts Apple's AVPlayer on a synthesized HLS master playlist (CPU frame-copy path).
    #[allow(dead_code)]
    pub fn open_master(master: &str, headers: &[(String, String)], resume_ms: i64) -> Option<Video> {
        Self::open_with("holo-master://stream/master.m3u8", headers, resume_ms, Some(master), false)
    }

    /// Starts Apple's AVPlayer on a synthesized HLS master playlist via direct hardware `AVPlayerLayer`.
    pub fn open_master_direct(master: &str, headers: &[(String, String)], resume_ms: i64) -> Option<Video> {
        Self::open_with("holo-master://stream/master.m3u8", headers, resume_ms, Some(master), true)
    }

    fn open_with(url: &str, headers: &[(String, String)], resume_ms: i64, master: Option<&str>, direct: bool) -> Option<Video> {
        let m = CString::new(master.unwrap_or("").replace('\0', "")).ok()?;
        let u = CString::new(url.replace('\0', "")).ok()?;
        let hs = CString::new(crate::playback::header_lines(headers)).ok()?;
        let h = if direct {
            unsafe { hv_open_ex(u.as_ptr(), hs.as_ptr(), resume_ms, m.as_ptr(), 1, Some(avplayer_wake_trampoline)) }
        } else {
            unsafe { hv_open(u.as_ptr(), hs.as_ptr(), resume_ms, m.as_ptr()) }
        };
        (!h.is_null()).then_some(Video {
            inner: Inner::Legacy(LegacyVideo {
                h,
                mpv: false,
                direct: direct && unsafe { hv_is_direct(h) != 0 },
                buf: Vec::new(),
                audio_names: Vec::new(),
            }),
        })
    }

    /// True when either `holo-player` or legacy `libmpv` fallback is linked into this build.
    pub fn fallback_built() -> bool {
        Self::holo_built() || unsafe { hm_available() != 0 }
    }

    /// Starts the legacy libmpv fallback player on `url` (only when `HOLO_MPV_DIR` was linked).
    pub fn open_fallback(url: &str, headers: &[(String, String)], resume_ms: i64, audio: &[String]) -> Option<Video> {
        let u = CString::new(url.replace('\0', "")).ok()?;
        let hs = CString::new(crate::playback::header_lines(headers)).ok()?;
        let au = CString::new(audio.iter().map(|a| a.replace(['\n', '\r', '\0'], "")).collect::<Vec<_>>().join("\n")).ok()?;
        let h = unsafe { hm_open(u.as_ptr(), hs.as_ptr(), resume_ms, au.as_ptr()) };
        (!h.is_null()).then_some(Video {
            inner: Inner::Legacy(LegacyVideo {
                h,
                mpv: true,
                direct: false,
                buf: Vec::new(),
                audio_names: Vec::new(),
            }),
        })
    }

    pub fn set_audio_names(&mut self, names: Vec<String>) {
        match &mut self.inner {
            Inner::Holo(h) => h.audio_names = names,
            Inner::Legacy(l) => l.audio_names = names,
        }
    }

    /// True when backed by `holo-player` (`wgpu` Metal zero-copy / `AVSampleBufferDisplayLayer`).
    pub fn is_holo(&self) -> bool {
        matches!(self.inner, Inner::Holo(_))
    }

    /// True when backed by Apple's direct hardware `AVPlayerLayer` (zero-copy, Audio DSP offload).
    pub fn is_direct_avplayer(&self) -> bool {
        matches!(&self.inner, Inner::Legacy(l) if l.direct)
    }

    /// Source video frame rate in Hz (e.g. 23.976, 30.0, 60.0), or 0.0 when unknown.
    pub fn fps(&self) -> f32 {
        match &self.inner {
            Inner::Holo(h) => h.engine.fps(),
            Inner::Legacy(_) => 0.0,
        }
    }

    /// True when the engine renders ASS/SRT/VTT subtitles natively (either `holo-player` or legacy `libmpv`).
    pub fn is_fallback(&self) -> bool {
        match &self.inner {
            Inner::Holo(_) => true,
            Inner::Legacy(l) => l.mpv,
        }
    }

    pub fn engine_name(&self) -> &'static str {
        match &self.inner {
            Inner::Holo(_) => "holo-player Metal zero-copy",
            Inner::Legacy(l) if l.mpv => "fallback player (libmpv)",
            Inner::Legacy(l) if l.direct => "Apple AVPlayerLayer zero-copy",
            Inner::Legacy(_) => "Apple's player",
        }
    }

    pub fn stats(&self) -> Option<String> {
        match &self.inner {
            Inner::Holo(h) => {
                let g = h.shared.lock().unwrap();
                let info = if g.backend_note.is_empty() { "holo-player Metal" } else { g.backend_note.as_str() };
                Some(format!("{info}, frames={}, overwrites={}", g.frames_shown, h.engine.overwritten_frames()))
            }
            Inner::Legacy(l) => {
                if !l.mpv {
                    return None;
                }
                let mut b = vec![0 as c_char; 512];
                let got = unsafe { hm_stats(l.h, b.as_mut_ptr(), b.len()) };
                (got != 0).then(|| unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned())
            }
        }
    }

    fn raw_tracks(&self) -> Option<String> {
        let Inner::Legacy(l) = &self.inner else { return None };
        let mut b = vec![0 as c_char; 64 * 1024];
        let got = unsafe { hm_tracks_raw(l.h, b.as_mut_ptr(), b.len()) };
        (got != 0).then(|| unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned())
    }

    pub fn play(&self, on: bool) {
        match &self.inner {
            Inner::Holo(h) => {
                if on {
                    unsafe { hv_audio_session(1) };
                }
                h.engine.send(Ctl::Pause(!on));
            }
            Inner::Legacy(l) => unsafe { hv_play(l.h, on as c_int) },
        }
    }

    pub fn set_background(&self, bg: bool) {
        match &self.inner {
            Inner::Holo(h) => h.engine.send(Ctl::Background(bg)),
            Inner::Legacy(l) => unsafe { hv_set_background(l.h, bg as c_int) },
        }
    }

    pub fn set_size(&self, w: u32, h: u32) {
        if let Inner::Holo(hv) = &self.inner {
            hv.engine.send(Ctl::Size(w.max(1), h.max(1)));
        }
    }

    pub fn seek(&self, ms: i64) {
        match &self.inner {
            Inner::Holo(h) => h.engine.send(Ctl::Seek(ms.max(0))),
            Inner::Legacy(l) => unsafe { hv_seek(l.h, ms) },
        }
    }

    pub fn speed(&self, s: f32) {
        match &self.inner {
            Inner::Holo(h) => h.engine.send(Ctl::Speed(s)),
            Inner::Legacy(l) => unsafe { hv_speed(l.h, s) },
        }
    }

    pub fn volume(&self, v: f32) {
        match &self.inner {
            Inner::Holo(h) => h.engine.send(Ctl::Volume(v)),
            Inner::Legacy(l) => unsafe { hv_volume(l.h, v) },
        }
    }

    pub fn state(&self) -> State {
        match &self.inner {
            Inner::Holo(h) => {
                let mut g = h.shared.lock().unwrap();
                g.state_dirty = false;
                g.state.clone()
            }
            Inner::Legacy(l) => {
                let mut o = std::mem::MaybeUninit::<HvState>::zeroed();
                let o = unsafe {
                    hv_state(l.h, o.as_mut_ptr());
                    o.assume_init()
                };
                let err = unsafe { std::ffi::CStr::from_ptr(o.err.as_ptr()) }.to_string_lossy().into_owned();
                State {
                    playing: o.playing != 0,
                    buffering: o.buffering != 0,
                    pos_ms: o.pos_ms,
                    dur_ms: o.dur_ms,
                    w: o.w,
                    h: o.h,
                    ended: o.ended != 0,
                    failed: (o.failed != 0).then(|| err.clone()),
                    note: if o.failed == 0 { err } else { String::new() },
                    sound: match o.sound {
                        1 => Some(true),
                        2 => Some(false),
                        _ => None,
                    },
                }
            }
        }
    }

    /// True when a newly decoded frame, direct-overlay state change, subtitle bitmap, or track update is waiting.
    pub fn has_pending_output(&self) -> bool {
        match &self.inner {
            Inner::Holo(h) => {
                let g = h.shared.lock().unwrap();
                g.pending_output
                    || g.state_dirty
                    || g.tracks_dirty
                    || g.pending_direct_overlay.is_some()
                    || g.pending_sub_overlay.is_some()
                    || h.engine.has_frame()
            }
            Inner::Legacy(l) => {
                if l.direct {
                    unsafe { hv_peek_dirty(l.h) != 0 }
                } else {
                    true
                }
            }
        }
    }

    pub fn set_osd_visible(&self, visible: bool) {
        match &self.inner {
            Inner::Holo(h) => {
                h.shared.lock().unwrap().osd_visible = visible;
            }
            Inner::Legacy(l) if l.direct => unsafe { hv_set_osd_visible(l.h, visible as c_int) },
            Inner::Legacy(_) => {}
        }
    }

    pub fn take_direct_overlay(&self) -> Option<(bool, u32, u32, f32)> {
        match &self.inner {
            Inner::Holo(h) => h.shared.lock().unwrap().pending_direct_overlay.take(),
            Inner::Legacy(_) => None,
        }
    }

    pub fn take_sub_overlay(&self) -> Option<Option<SubOverlayFrame>> {
        match &self.inner {
            Inner::Holo(h) => h.shared.lock().unwrap().pending_sub_overlay.take(),
            Inner::Legacy(_) => None,
        }
    }

    /// Event-driven tracks JSON: for `holo-player`, returns `Some` ONLY when `Note::Tracks` arrived
    /// or changed instead of re-serializing JSON every 500 ms for the entire episode.
    pub fn take_tracks_json(&self) -> Option<String> {
        match &self.inner {
            Inner::Holo(h) => {
                let mut g = h.shared.lock().unwrap();
                if !g.tracks_dirty {
                    return None;
                }
                g.tracks_dirty = false;
                g.tracks_ready.then(|| holo_tracks_json(&g.tracks, &h.audio_names))
            }
            Inner::Legacy(l) if l.direct => {
                if unsafe { hv_take_tracks_dirty(l.h) == 0 } {
                    return None;
                }
                self.tracks_json()
            }
            Inner::Legacy(_) => self.tracks_json(),
        }
    }

    pub fn tracks_json(&self) -> Option<String> {
        match &self.inner {
            Inner::Holo(h) => {
                let g = h.shared.lock().unwrap();
                g.tracks_ready.then(|| holo_tracks_json(&g.tracks, &h.audio_names))
            }
            Inner::Legacy(l) => {
                if l.mpv {
                    return self.raw_tracks().and_then(|r| crate::fallback::tracks_json(&r, &l.audio_names));
                }
                let mut b = vec![0 as c_char; 16 * 1024];
                let got = unsafe { hv_tracks(l.h, b.as_mut_ptr(), b.len()) };
                (got != 0).then(|| unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned())
            }
        }
    }

    pub fn select_track(&self, subtitles: bool, id: Option<i64>) {
        match &self.inner {
            Inner::Holo(h) => {
                let kind = if subtitles { TrackKind::Sub } else { TrackKind::Audio };
                let eng_id = id.and_then(|app_id| {
                    let g = h.shared.lock().unwrap();
                    holo_engine_track_id(&g.tracks, subtitles, app_id)
                });
                h.engine.send(Ctl::Track(kind, eng_id));
            }
            Inner::Legacy(l) => {
                if l.mpv {
                    let mpv_id = id.and_then(|i| self.raw_tracks().and_then(|r| crate::fallback::mpv_track_id(&r, i))).unwrap_or(-1);
                    unsafe { hm_set_track(l.h, subtitles as c_int, mpv_id as c_int) };
                    return;
                }
                unsafe { hv_select(l.h, subtitles as c_int, id.map_or(-1, |i| i as c_int)) }
            }
        }
    }

    pub fn set_ext_sub(&self, path: Option<&str>) {
        match &self.inner {
            Inner::Holo(h) => {
                h.engine.send(Ctl::Subtitle(path.map(PathBuf::from)));
            }
            Inner::Legacy(l) => {
                if !l.mpv {
                    return;
                }
                match path.and_then(|p| CString::new(p.replace('\0', "")).ok()) {
                    Some(c) => unsafe { hm_set_ext_sub(l.h, c.as_ptr()) },
                    None => unsafe { hm_set_ext_sub(l.h, std::ptr::null()) },
                }
            }
        }
    }

    pub fn cue(&self) -> Option<String> {
        let Inner::Legacy(l) = &self.inner else { return None };
        let mut b = vec![0 as c_char; 4096];
        let got = unsafe { hv_cue(l.h, b.as_mut_ptr(), b.len()) };
        (got != 0).then(|| unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned())
    }

    /// Takes the newest finished picture (zero-copy Metal `wgpu::Texture` for `holo-player`,
    /// or CPU RGBA for `AVPlayer`).
    pub fn take_output(&mut self) -> Option<VideoOutput> {
        match &mut self.inner {
            Inner::Holo(h) => {
                let f = h.engine.take_frame();
                h.shared.lock().unwrap().pending_output = h.engine.has_frame();
                let f = f?;
                if let Some(tex) = f.texture {
                    Some(VideoOutput::Texture { w: f.w, h: f.h, tex })
                } else if !f.rgba.is_empty() && f.w > 0 && f.h > 0 {
                    Some(VideoOutput::Rgba(Frame { w: f.w, h: f.h, rgba: f.rgba }))
                } else {
                    None
                }
            }
            Inner::Legacy(l) => {
                if l.buf.len() < MAX_FRAME {
                    l.buf.resize(MAX_FRAME, 0);
                }
                let (mut w, mut h) = (0, 0);
                let got = unsafe { hv_frame(l.h, l.buf.as_mut_ptr(), l.buf.len(), &mut w, &mut h) };
                (got != 0 && w > 0 && h > 0).then(|| {
                    VideoOutput::Rgba(Frame {
                        w: w as u32,
                        h: h as u32,
                        rgba: l.buf[..(w as usize * h as usize * 4)].to_vec(),
                    })
                })
            }
        }
    }
}

/// Shows the subtitle line with its bottom edge `bottom` points from the top of the screen (empty takes it away).
pub fn caption(text: &str, bottom: f64, width: f64) {
    if let Ok(t) = CString::new(text.replace('\0', "")) {
        unsafe { hv_caption(t.as_ptr(), bottom, width) }
    }
}

impl crate::playback::Engine for Video {
    fn snapshot(&self) -> State {
        self.state()
    }
}

impl crate::playback::PlayerOps for Video {
    fn play(&mut self, play: bool) {
        Video::play(self, play);
    }
    fn seek(&mut self, ms: i64) {
        if let Inner::Holo(h) = &self.inner {
            // holo-player keeps its paused clock and decoded queue across background/interruption;
            // skip redundant network seeks when already within 1s of the saved position.
            let g = h.shared.lock().unwrap();
            if !g.state.ended && (g.state.pos_ms - ms).abs() <= 1_000 {
                return;
            }
        }
        Video::seek(self, ms);
    }
    fn set_background(&mut self, bg: bool) {
        Video::set_background(self, bg);
    }
}

pub fn register_interruptions(cb: extern "C" fn(c_int, c_int)) {
    unsafe { hv_register_interruptions(cb) }
}
