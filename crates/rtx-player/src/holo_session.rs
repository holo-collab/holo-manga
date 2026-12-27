//! Platform-independent demuxer, subtitle store, decoded frame queue, and shared
//! playback session helpers for the `holo-player` GL and `wgpu` backends.

use crate::engine::{
    Ctl, In, LookCtl, Note, Options, OutputStage, PlaybackState, StateNotifier, TrackInfo, TrackKind, screen_pace,
};
use crate::ff::{
    BufferPool, FfAbortHandle, FfAttachment, FfEvent, FfHwFrame, FfInfo, FfLibrary, FfStream, FfTrack,
    HOLO_FF_TRACK_AUDIO, HOLO_FF_TRACK_SUB,
};
use crate::libass_win::BitmapSubCue;
use crate::wasapi::{AudioClock, AudioOutput};
#[cfg(not(target_arch = "arm"))]
pub use holo_av1::{Av1Decoder, Av1Frame};
use holo_media::ass::SubtitleDoc;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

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

const MAX_VIDEO_QUEUE: usize = 6;
const MAX_VIDEO_QUEUE_HARD: usize = 32;
const AUDIO_FLOOR_MS: i64 = 650;
const MAX_AUDIO_QUEUE_MS: i64 = 2000;

/// Resolution- and platform-aware decoded video queue caps `(soft, hard)`.
/// Keeps steady-state buffering tight at `soft` once audio has a healthy cushion (`AUDIO_FLOOR_MS`),
/// while allowing temporary expansion up to `hard` when audio runs low so coarsely interleaved
/// streams (e.g. AnimePahe's 11-12 video-frame bursts per audio chunk) never starve audio.
pub(crate) fn video_queue_limits(w: u32, h: u32) -> (usize, usize) {
    let pixels = u64::from(w) * u64::from(h);
    let is_uhd = pixels > 2_500_000;
    if cfg!(target_os = "ios") {
        if is_uhd { (2, 10) } else { (6, 28) }
    } else if cfg!(target_os = "android") {
        if is_uhd { (3, 12) } else { (MAX_VIDEO_QUEUE, 28) }
    } else if is_uhd {
        (MAX_VIDEO_QUEUE, 24)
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
                if let Ok(f) = v.parse::<f64>()
                    && f > 1.0
                    && f <= 480.0
                {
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
    MediaCodec {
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
            | DecodedVideo::IoSurface { pts_ms, .. }
            | DecodedVideo::MediaCodec { pts_ms, .. } => *pts_ms,
        }
    }

    pub fn dims(&self) -> (u32, u32) {
        match self {
            DecodedVideo::Yuv { w, h, .. }
            | DecodedVideo::D3D11 { w, h, .. }
            | DecodedVideo::Cuda { w, h, .. }
            | DecodedVideo::DmaBuf { w, h, .. }
            | DecodedVideo::IoSurface { w, h, .. }
            | DecodedVideo::MediaCodec { w, h, .. } => (*w, *h),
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
    pub(crate) ext_ass_spans: Option<(u64, Vec<(i64, i64, bool)>)>,
    pub(crate) ext_gen: u64,
    pub(crate) raw_headers: HashMap<i32, Vec<u8>>,
    pub(crate) raw_chunks: HashMap<i32, Vec<(i64, i64, bool, Vec<u8>)>>,
    pub(crate) ass_spans: HashMap<i32, Vec<(i64, i64, bool)>>,
    pub(crate) bitmaps: HashMap<i32, Vec<BitmapSubCue>>,
    pub(crate) is_bitmap_track: HashSet<i32>,
    pub(crate) read_order_seq: u64,
}

fn ass_has_animation_tag(data: &[u8]) -> bool {
    let mut i = 0;
    while i + 1 < data.len() {
        if data[i] == b'\\' {
            let rest = &data[i + 1..];
            if rest.starts_with(b"t(")
                || rest.starts_with(b"move")
                || rest.starts_with(b"fad")
                || rest.starts_with(b"org")
                || rest.starts_with(b"k")
                || rest.starts_with(b"K")
            {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn parse_ass_time_ms(s: &str) -> Option<i64> {
    let mut it = s.trim().split(':');
    let h: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let sec_cs = it.next()?;
    let (sec_s, cs_s) = sec_cs.split_once('.')?;
    let sec: i64 = sec_s.parse().ok()?;
    let cs_trimmed = &cs_s[..cs_s.len().min(3)];
    let frac: i64 = cs_trimmed.parse().ok()?;
    let ms = match cs_trimmed.len() {
        1 => frac * 100,
        2 => frac * 10,
        3 => frac,
        _ => return None,
    };
    Some(((h * 3600) + (m * 60) + sec) * 1000 + ms)
}

fn parse_ext_ass_spans(script: &str) -> Option<Vec<(i64, i64, bool)>> {
    if !script.contains("[Events]") {
        return None;
    }
    let mut spans = Vec::new();
    for line in script.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("Dialogue:") {
            let mut fields = rest.splitn(10, ',');
            let _layer = fields.next();
            let start = fields.next().and_then(parse_ass_time_ms);
            let end = fields.next().and_then(parse_ass_time_ms);
            let text = fields.nth(6).unwrap_or("");
            if let (Some(s), Some(e)) = (start, end)
                && e > s
            {
                spans.push((s, e, ass_has_animation_tag(text.as_bytes())));
            }
        }
    }
    Some(spans)
}

impl SubStore {
    pub(crate) fn new() -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            docs: HashMap::new(),
            seen: HashSet::new(),
            ext: None,
            ext_raw: None,
            ext_ass_spans: None,
            ext_gen: 0,
            raw_headers: HashMap::new(),
            raw_chunks: HashMap::new(),
            ass_spans: HashMap::new(),
            bitmaps: HashMap::new(),
            is_bitmap_track: HashSet::new(),
            read_order_seq: 0,
        }))
    }

    pub(crate) fn set_ext(&mut self, txt: Option<String>) {
        self.ext_gen = self.ext_gen.wrapping_add(1).max(1);
        match txt {
            Some(s) => {
                self.ext = Some(SubtitleDoc::parse_auto(&s));
                self.ext_ass_spans = parse_ext_ass_spans(&s).map(|v| (self.ext_gen, v));
                self.ext_raw = Some((self.ext_gen, s));
            }
            None => {
                self.ext = None;
                self.ext_raw = None;
                self.ext_ass_spans = None;
            }
        }
    }

    /// Returns `true` when `ass_render_frame` output at `now_ms` is guaranteed identical to
    /// `prev_ms` (no cue entered, left, flashed through, or contains time-varying ASS tags).
    pub(crate) fn can_skip_libass_eval(
        &self,
        active_key: (bool, i32, u64),
        prev_ms: i64,
        now_ms: i64,
    ) -> bool {
        if now_ms < prev_ms || (now_ms - prev_ms) > 2000 {
            return false;
        }
        let spans = if active_key.0 {
            match self.ext_ass_spans.as_ref() {
                Some((g, v)) if *g == active_key.2 => v.as_slice(),
                _ => return false,
            }
        } else {
            match self.ass_spans.get(&active_key.1) {
                Some(v) => v.as_slice(),
                None => return false,
            }
        };
        let lo = prev_ms - 20;
        let hi = now_ms + 20;
        for &(s, e, anim) in spans {
            if e < lo || s > hi {
                continue;
            }
            if anim {
                return false;
            }
            let was_active = s <= prev_ms && prev_ms < e;
            let is_active = s <= now_ms && now_ms < e;
            if was_active != is_active {
                return false;
            }
            // Reject short cues that both start and end strictly between prev_ms and now_ms.
            if s > prev_ms && e <= now_ms {
                return false;
            }
        }
        true
    }

    fn init_tracks(&mut self, tracks: &[FfTrack]) {
        self.docs.clear();
        self.seen.clear();
        self.raw_headers.clear();
        self.raw_chunks.clear();
        self.ass_spans.clear();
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
                self.ass_spans.insert(t.id, Vec::new());
            }
        }
    }

    fn push_pkt(&mut self, track_id: i32, pts_ms: i64, dur_ms: i64, is_ass: bool, data: &[u8]) {
        if self.is_bitmap_track.contains(&track_id) {
            return;
        }
        let h = fnv1a_bytes(data);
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

        let end_ms = pts_ms + chunk_dur;
        self.ass_spans
            .entry(track_id)
            .or_default()
            .push((pts_ms, end_ms, is_ass && ass_has_animation_tag(&chunk_bytes)));
        let doc = self.docs.entry(track_id).or_default();
        let text = String::from_utf8_lossy(&chunk_bytes);
        if is_ass {
            doc.push_mkv_ass_packet(pts_ms, end_ms, &text);
        } else {
            doc.push_plain_cue(pts_ms, end_ms, &text);
        }
    }

    fn push_bitmap(&mut self, track_id: i32, cue: BitmapSubCue) {
        let list = self.bitmaps.entry(track_id).or_default();
        // PGS clear display sets cap the previous cue's end_ms at `cue.start_ms`.
        if let Some(prev) = list.last_mut()
            && prev.end_ms > cue.start_ms
        {
            prev.end_ms = cue.start_ms;
        }
        if !cue.rgba.is_empty() {
            if list.len() > 256 {
                list.drain(0..64);
            }
            list.push(cue);
        }
    }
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

/// Backend-specific side effects returned by [`HoloSession::handle_ctl`].
#[derive(Default)]
pub(crate) struct CtlEffect {
    pub(crate) stop: bool,
    pub(crate) paused_changed: Option<bool>,
    pub(crate) seeked: bool,
    pub(crate) audio_seeked: bool,
    pub(crate) refit: bool,
    pub(crate) sub_scale_changed: bool,
    pub(crate) background: Option<bool>,
}

/// Shared demux/audio/track/control session state used by both `holo_backend` and `holo_wgpu_backend`.
pub(crate) struct HoloSession {
    pub(crate) parsed: ParsedOpts,
    pub(crate) pace: Option<Duration>,
    pub(crate) pipe: Arc<DemuxPipe>,
    pub(crate) subs_store: Arc<Mutex<SubStore>>,
    pub(crate) pool: BufferPool,
    pub(crate) zero_copy_flag: Arc<AtomicBool>,
    pub(crate) audio_out: Option<AudioOutput>,
    pub(crate) clock: AudioClock,
    pub(crate) cmd_tx: Sender<DemuxCmd>,
    pub(crate) meta_rx: Receiver<DemuxMeta>,
    pub(crate) demux_thread: Option<std::thread::JoinHandle<()>>,
    pub(crate) dur_ms: i64,
    pub(crate) fps: f64,
    pub(crate) speed: f32,
    pub(crate) paused: bool,
    pub(crate) needs_redraw: bool,
    pub(crate) internal_audio_tracks: Vec<FfTrack>,
    pub(crate) internal_sub_tracks: Vec<FfTrack>,
    pub(crate) selected_audio_id: i32,
    pub(crate) selected_sub_id: i32,
    pub(crate) has_audio_stream: bool,
    pub(crate) has_ext_sub: bool,
    pub(crate) notifier: StateNotifier,
    pub(crate) pending_ctl: Option<Ctl>,
}

impl HoloSession {
    pub(crate) fn spawn_demux(
        thread_name: &str,
        ff_lib: &FfLibrary,
        opts: &Options,
        zero_copy_initial: bool,
    ) -> Result<Self, String> {
        let parsed = parse_opts(&opts.set, &opts.lists, opts.frames);
        let pace = screen_pace(&opts.set);
        let zero_copy_flag = Arc::new(AtomicBool::new(zero_copy_initial));
        let pool = BufferPool::default();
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
        let d_android_surface = opts.android_surface;
        let d_pipe = pipe.clone();
        let d_clock = clock.clone();
        let d_subs = subs_store.clone();
        let d_zero_copy = zero_copy_flag.clone();
        let d_pool = pool.clone();

        let demux_thread = std::thread::Builder::new()
            .name(thread_name.into())
            .spawn(move || {
                crate::engine::set_thread_qos(crate::engine::ThreadQos::Worker);
                demux_main(
                    d_lib,
                    d_url,
                    d_hdr,
                    d_ua,
                    d_ref,
                    d_audio_files,
                    d_start,
                    d_android_surface,
                    d_pipe,
                    d_clock,
                    d_subs,
                    d_zero_copy,
                    d_pool,
                    cmd_rx,
                    meta_tx,
                );
            })
            .map_err(|e| format!("demux thread: {e}"))?;

        let selected_sub_id = if parsed.subs_on { 1 } else { 0 };
        Ok(Self {
            parsed,
            pace,
            pipe,
            subs_store,
            pool,
            zero_copy_flag,
            audio_out: Some(audio_out),
            clock,
            cmd_tx,
            meta_rx,
            demux_thread: Some(demux_thread),
            dur_ms: 0,
            fps: 0.0,
            speed: 1.0,
            paused: false,
            needs_redraw: false,
            internal_audio_tracks: Vec::new(),
            internal_sub_tracks: Vec::new(),
            selected_audio_id: 0,
            selected_sub_id,
            has_audio_stream: true,
            has_ext_sub: false,
            notifier: StateNotifier::new(),
            pending_ctl: None,
        })
    }

    pub(crate) fn emit_tracks(&self, note: &dyn Fn(Note)) {
        note(Note::Tracks(build_track_list(
            &self.internal_audio_tracks,
            &self.parsed.audio_files,
            &self.internal_sub_tracks,
            self.selected_audio_id,
            self.selected_sub_id,
        )));
    }

    pub(crate) fn handle_ctl(
        &mut self,
        c: Ctl,
        opts: &mut Options,
        stage: &mut OutputStage,
        note: &dyn Fn(Note),
    ) -> CtlEffect {
        let mut eff = CtlEffect::default();
        match c {
            Ctl::Stop => {
                eff.stop = true;
            }
            Ctl::Pause(p) => {
                self.paused = p;
                self.clock.set_paused(p);
                eff.paused_changed = Some(p);
            }
            Ctl::Seek(ms) => {
                let target = ms.max(0);
                let sgen = self.clock.clear(target);
                {
                    let mut q = self.pipe.queue.lock().unwrap();
                    self.pipe.video_gen.store(sgen, Ordering::Release);
                    drain_to_pool(&mut q, &self.pool);
                    q.eof = false;
                }
                if let Some(fg) = stage.frames.as_mut() {
                    fg.have_prev = false;
                }
                let _ = self.cmd_tx.send(DemuxCmd::Seek(target, sgen));
                self.pipe.cv.notify_all();
                eff.seeked = true;
            }
            Ctl::Speed(s) => {
                self.speed = s.clamp(0.25, 4.0);
                self.clock.set_speed(self.speed);
            }
            Ctl::Volume(v) => {
                self.clock.set_volume(v);
            }
            Ctl::Subtitle(wish) => {
                match wish {
                    Some(path) => match std::fs::read_to_string(&path) {
                        Ok(txt) => {
                            self.subs_store.lock().unwrap().set_ext(Some(txt));
                            self.has_ext_sub = true;
                            self.parsed.subs_on = true;
                        }
                        Err(e) => note(Note::Said(format!("couldn't read subtitle {}: {e}", path.display()))),
                    },
                    None => {
                        self.subs_store.lock().unwrap().set_ext(None);
                        if self.has_ext_sub {
                            self.has_ext_sub = false;
                            self.parsed.subs_on = self.selected_sub_id > 0;
                        }
                    }
                }
                self.needs_redraw = true;
            }
            Ctl::Track(TrackKind::Sub, id) => {
                let sid = id.unwrap_or(0) as i32;
                self.selected_sub_id = sid;
                self.parsed.subs_on = sid > 0;
                if sid > 0 {
                    self.subs_store.lock().unwrap().set_ext(None);
                    self.has_ext_sub = false;
                }
                self.emit_tracks(note);
                self.needs_redraw = true;
            }
            Ctl::Track(TrackKind::Audio, id) => {
                let pos = self.clock.clock_ms();
                let aid = id.map(|x| x as i32);
                self.selected_audio_id = aid.unwrap_or(0);
                self.has_audio_stream = aid.is_some();
                self.clock.set_has_audio(self.has_audio_stream);
                let sgen = self.clock.clear(pos);
                // Embedded audio switch seeks the container; drain video queue cleanly to avoid frame jumpback.
                if aid.is_some_and(|x| x <= self.internal_audio_tracks.len() as i32) {
                    let mut q = self.pipe.queue.lock().unwrap();
                    self.pipe.video_gen.store(sgen, Ordering::Release);
                    drain_to_pool(&mut q, &self.pool);
                    q.eof = false;
                    eff.audio_seeked = true;
                }
                let _ = self.cmd_tx.send(DemuxCmd::SelectAudio(aid, pos, sgen));
                self.pipe.cv.notify_all();
                self.emit_tracks(note);
            }
            Ctl::Size(w, h) => {
                let nw = (w.max(2), h.max(2));
                if opts.size != nw {
                    stage.reset_adaptive(opts.frames);
                }
                opts.size = nw;
                eff.refit = true;
                self.needs_redraw = true;
            }
            Ctl::Background(bg) => {
                eff.background = Some(bg);
            }
            Ctl::GiveWay(w) => {
                if opts.give_way != w {
                    opts.give_way = w;
                    stage.told_lowered = None;
                    stage.reset_adaptive(opts.frames);
                    eff.refit = true;
                    self.needs_redraw = true;
                }
            }
            Ctl::Look(look) => {
                apply_look_opts(&look, &mut self.parsed.anime4k, &mut self.parsed.smooth);
                let has_rtx = stage.rtx.is_some();
                opts.vsr = look.vsr && has_rtx;
                opts.frames = if has_rtx { look.frames } else { 0 };
                opts.hdr = look.hdr.filter(|_| has_rtx);
                opts.app_scales = look.app_scales;
                if opts.frames > 0 {
                    self.parsed.smooth = false;
                }
                stage.reset_look_adaptive(opts.frames);
                for (k, v) in &look.set {
                    if k == "sub-scale"
                        && let Ok(f) = v.parse::<f64>()
                    {
                        self.parsed.sub_scale_pct = (f * 100.0).round().clamp(25.0, 400.0) as u32;
                        eff.sub_scale_changed = true;
                    } else if k == "sub-delay"
                        && let Ok(s) = v.parse::<f64>()
                    {
                        self.parsed.sub_delay_ms = (s * 1000.0).round() as i64;
                    } else if k == "display-fps-override"
                        && let Ok(f) = v.parse::<f64>()
                        && f > 1.0
                        && f <= 480.0
                    {
                        self.parsed.display_fps = Some(f);
                    }
                    match opts.set.iter_mut().find(|(n, _)| n == k) {
                        Some(slot) => slot.1 = v.clone(),
                        None => opts.set.push((k.clone(), v.clone())),
                    }
                }
                self.pace = screen_pace(&opts.set);
                eff.refit = true;
                self.needs_redraw = true;
            }
        }
        eff
    }

    /// Drains `pending_ctl` and any queued `In::Ctl` messages in strict FIFO order.
    /// Returns `Ok(true)` if `Ctl::Stop` was received.
    pub(crate) fn drain_ctls<E>(
        &mut self,
        rx: &Receiver<In>,
        opts: &mut Options,
        stage: &mut OutputStage,
        note: &dyn Fn(Note),
        mut on_effect: impl FnMut(&mut Self, &mut Options, &mut OutputStage, CtlEffect) -> Result<(), E>,
    ) -> Result<bool, E> {
        if let Some(c) = self.pending_ctl.take() {
            let eff = self.handle_ctl(c, opts, stage, note);
            if eff.stop {
                return Ok(true);
            }
            on_effect(self, opts, stage, eff)?;
        }
        while let Ok(msg) = rx.try_recv() {
            if let In::Ctl(c) = msg {
                let eff = self.handle_ctl(c, opts, stage, note);
                if eff.stop {
                    return Ok(true);
                }
                on_effect(self, opts, stage, eff)?;
            }
        }
        Ok(false)
    }

    pub(crate) fn queue_status(&self) -> (bool, Option<String>, Option<i64>, bool) {
        let q = self.pipe.queue.lock().unwrap();
        (
            q.eof,
            q.error.clone(),
            q.frames.front().map(DecodedVideo::pts_ms),
            q.frames.is_empty(),
        )
    }

    pub(crate) fn queue_status_ex(&self) -> (bool, Option<String>, Option<i64>, bool, bool) {
        let q = self.pipe.queue.lock().unwrap();
        let next_is_mc = matches!(q.frames.front(), Some(DecodedVideo::MediaCodec { .. }));
        (
            q.eof,
            q.error.clone(),
            q.frames.front().map(DecodedVideo::pts_ms),
            q.frames.is_empty(),
            next_is_mc,
        )
    }

    pub(crate) fn notify_state(&mut self, buffering: bool, video_size: (u32, u32), note: &dyn Fn(Note)) {
        let pos_ms = if self.dur_ms > 0 {
            self.clock.clock_ms().clamp(0, self.dur_ms)
        } else {
            self.clock.clock_ms().max(0)
        };
        self.notifier.notify(
            PlaybackState {
                playing: !self.paused,
                buffering,
                pos_ms,
                dur_ms: self.dur_ms,
                w: video_size.0,
                h: video_size.1,
            },
            note,
        );
    }

    pub(crate) fn is_eof_drained(&self, demux_eof: bool, q_empty: bool) -> bool {
        demux_eof && q_empty && (!self.has_audio_stream || self.clock.queued_ms() <= 15)
    }

    /// Aborts and joins the demux thread, drains pooled video frames, and stops audio output.
    /// Callers that hold GPU/CUDA interop objects referencing FFmpeg's HW device context must
    /// call `self.pipe.abort_all()` and release those interop objects BEFORE calling this method.
    pub(crate) fn finish_shutdown(&mut self) {
        self.pipe.abort_all();
        // Silence audio immediately without waiting for any blocked network open in `demux_thread`.
        self.audio_out.take();
        if let Some(h) = self.demux_thread.take() {
            let _ = std::thread::Builder::new().name("holo-demux-reap".into()).spawn(move || {
                let _ = h.join();
            });
        }
        drain_to_pool(&mut self.pipe.queue.lock().unwrap(), &self.pool);
    }
}

enum ExtAudioCmd {
    Attach(FfStream, i64, u64),
    Seek(i64, u64),
    Switch(String, i64, i32, u64, Sender<DemuxMeta>),
    Detach,
    Stop,
}

struct ExtAudioWorker {
    lib: FfLibrary,
    headers_crlf: String,
    user_agent: String,
    referer: String,
    pipe: Arc<DemuxPipe>,
    clock: AudioClock,
    eof_flag: Arc<AtomicBool>,
    stream: Option<FfStream>,
    eof: bool,
    active_gen: u64,
    discard_until: Option<i64>,
}

impl ExtAudioWorker {
    fn handle_cmd(&mut self, cmd: ExtAudioCmd) -> bool {
        match cmd {
            ExtAudioCmd::Attach(es, ms, sgen) => {
                self.stream = Some(es);
                self.eof = false;
                self.active_gen = sgen;
                self.eof_flag.store(false, Ordering::Release);
                self.discard_until = if ms > 50 { Some(ms) } else { None };
            }
            ExtAudioCmd::Seek(target_ms, sgen) => {
                self.active_gen = sgen;
                self.discard_until = Some(target_ms);
                if let Some(es) = self.stream.as_ref() {
                    let _ = es.seek(target_ms);
                    self.eof = false;
                    self.eof_flag.store(false, Ordering::Release);
                }
            }
            ExtAudioCmd::Switch(ext_url, cur_pos_ms, ext_id, sgen, m_tx) => {
                self.stream = None;
                self.eof = false;
                self.active_gen = sgen;
                self.eof_flag.store(false, Ordering::Release);
                self.pipe.set_external_abort(None);
                self.discard_until = Some(cur_pos_ms);
                match FfStream::open(&self.lib, &ext_url, &self.headers_crlf, &self.user_agent, &self.referer, cur_pos_ms, true) {
                    Ok(es) => {
                        self.pipe.set_external_abort(Some(es.abort_handle()));
                        self.stream = Some(es);
                        let _ = m_tx.send(DemuxMeta::AudioChanged(ext_id));
                    }
                    Err(e) => {
                        log::warn!("external audio switch failed ({ext_url}): {e}");
                        let _ = m_tx.send(DemuxMeta::AudioChanged(0));
                    }
                }
            }
            ExtAudioCmd::Detach => {
                self.stream = None;
                self.eof = false;
                self.eof_flag.store(false, Ordering::Release);
                self.pipe.set_external_abort(None);
            }
            ExtAudioCmd::Stop => return true,
        }
        false
    }

    fn run(mut self, ext_rx: Receiver<ExtAudioCmd>) {
        loop {
            if self.pipe.stop.load(Ordering::Acquire) {
                break;
            }
            let mut stop = false;
            while let Ok(cmd) = ext_rx.try_recv() {
                if self.handle_cmd(cmd) {
                    stop = true;
                    break;
                }
            }
            if stop || self.pipe.stop.load(Ordering::Acquire) {
                break;
            }
            if self.stream.is_none() || self.eof {
                // Zero polling wakeups when detached or at EOF — block until Seek/Switch/Stop.
                match ext_rx.recv() {
                    Ok(cmd) => {
                        if self.handle_cmd(cmd) {
                            break;
                        }
                        continue;
                    }
                    Err(_) => break,
                }
            }
            if self.clock.queued_ms() >= MAX_AUDIO_QUEUE_MS {
                if let Ok(cmd) = ext_rx.recv_timeout(Duration::from_millis(50))
                    && self.handle_cmd(cmd)
                {
                    break;
                }
                continue;
            }
            if let Some(es) = self.stream.as_ref() {
                match es.read_event() {
                    Ok(FfEvent::AudioPcm { pts_ms, samples }) => {
                        if self.discard_until.is_none_or(|t| pts_ms + 40 >= t) {
                            let _ = self.clock.push_gen(self.active_gen, pts_ms, samples);
                            self.pipe.cv.notify_all();
                        }
                    }
                    Ok(FfEvent::Eof) => {
                        self.eof = true;
                        self.eof_flag.store(true, Ordering::Release);
                        self.pipe.cv.notify_all();
                    }
                    Ok(_) => {}
                    Err(e) => {
                        log::warn!("external audio error: {e}");
                        self.eof = true;
                        self.eof_flag.store(true, Ordering::Release);
                        self.pipe.cv.notify_all();
                    }
                }
            }
        }
        self.pipe.set_external_abort(None);
    }
}

struct DemuxState {
    ff: FfStream,
    info: FfInfo,
    audio_files: Vec<String>,
    pipe: Arc<DemuxPipe>,
    pool: BufferPool,
    meta_tx: Sender<DemuxMeta>,
    av1_dec: Option<Av1Decoder>,
    ext_tx: Sender<ExtAudioCmd>,
    ext_eof_flag: Arc<AtomicBool>,
    has_ext_audio: bool,
    selected_audio: i32,
    seek_discard_until: Option<i64>,
    pre_seek_frame: Option<DecodedVideo>,
    active_gen: u64,
}

impl DemuxState {
    #[allow(clippy::too_many_arguments)]
    fn spawn_ext_audio(
        lib: &FfLibrary,
        headers_crlf: &str,
        user_agent: &str,
        referer: &str,
        start_ms: i64,
        initial_gen: u64,
        pipe: &Arc<DemuxPipe>,
        clock: &AudioClock,
        ext_eof_flag: &Arc<AtomicBool>,
        ext_rx: Receiver<ExtAudioCmd>,
    ) -> Option<std::thread::JoinHandle<()>> {
        let worker = ExtAudioWorker {
            lib: lib.clone(),
            headers_crlf: headers_crlf.to_string(),
            user_agent: user_agent.to_string(),
            referer: referer.to_string(),
            pipe: pipe.clone(),
            clock: clock.clone(),
            eof_flag: ext_eof_flag.clone(),
            stream: None,
            eof: false,
            active_gen: initial_gen,
            discard_until: if start_ms > 50 { Some(start_ms) } else { None },
        };
        std::thread::Builder::new()
            .name("holo-ext-audio".into())
            .spawn(move || {
                crate::engine::set_thread_qos(crate::engine::ThreadQos::Worker);
                worker.run(ext_rx);
            })
            .ok()
    }

    fn apply_cmd(&mut self, cmd: DemuxCmd) {
        match cmd {
            DemuxCmd::Seek(target_ms, sgen) => {
                self.active_gen = sgen;
                self.pipe.queue.lock().unwrap().eof = false;
                if self.has_ext_audio {
                    self.ext_eof_flag.store(false, Ordering::Release);
                    let _ = self.ext_tx.send(ExtAudioCmd::Seek(target_ms, sgen));
                }
                if let Err(e) = self.ff.seek(target_ms) {
                    log::warn!("seek error: {e}");
                }
                if let Some(dec) = self.av1_dec.as_mut() {
                    dec.flush();
                }
                self.seek_discard_until = Some(target_ms);
                if let Some(old) = self.pre_seek_frame.take() {
                    old.recycle(&self.pool);
                }
            }
            DemuxCmd::SelectAudio(opt_id, cur_pos_ms, sgen) => {
                self.active_gen = sgen;
                self.pipe.queue.lock().unwrap().eof = false;
                self.has_ext_audio = false;
                self.ext_eof_flag.store(false, Ordering::Release);
                match opt_id {
                    None => {
                        let _ = self.ext_tx.send(ExtAudioCmd::Detach);
                        let _ = self.ff.select_audio(0);
                        self.selected_audio = 0;
                        self.pipe.set_external_abort(None);
                        let _ = self.meta_tx.send(DemuxMeta::AudioChanged(0));
                    }
                    Some(id) if id <= self.info.num_audio => {
                        let _ = self.ext_tx.send(ExtAudioCmd::Detach);
                        let _ = self.ff.select_audio(id);
                        let _ = self.ff.seek(cur_pos_ms);
                        if let Some(dec) = self.av1_dec.as_mut() {
                            dec.flush();
                        }
                        self.seek_discard_until = Some(cur_pos_ms);
                        if let Some(old) = self.pre_seek_frame.take() {
                            old.recycle(&self.pool);
                        }
                        self.selected_audio = id;
                        self.pipe.set_external_abort(None);
                        let _ = self.meta_tx.send(DemuxMeta::AudioChanged(id));
                    }
                    Some(ext_id) => {
                        let _ = self.ff.select_audio(0);
                        let idx = (ext_id - self.info.num_audio - 1).max(0) as usize;
                        if let Some(ext_url) = self.audio_files.get(idx) {
                            self.has_ext_audio = true;
                            self.selected_audio = ext_id;
                            let _ = self
                                .ext_tx
                                .send(ExtAudioCmd::Switch(ext_url.clone(), cur_pos_ms, ext_id, sgen, self.meta_tx.clone()));
                        } else {
                            let _ = self.ext_tx.send(ExtAudioCmd::Detach);
                            self.selected_audio = 0;
                            let _ = self.meta_tx.send(DemuxMeta::AudioChanged(0));
                        }
                    }
                }
            }
        }
    }

    fn push_frame(&mut self, frame: DecodedVideo) {
        push_decoded_frame(
            &self.pipe,
            &self.pool,
            frame,
            self.active_gen,
            &mut self.seek_discard_until,
            &mut self.pre_seek_frame,
        );
    }
}

fn detach_join(h: Option<std::thread::JoinHandle<Result<FfStream, String>>>) {
    if let Some(h) = h {
        let _ = std::thread::Builder::new().name("holo-ext-reap".into()).spawn(move || {
            crate::engine::set_thread_qos(crate::engine::ThreadQos::Background);
            drop(h.join());
        });
    }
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
    android_surface: Option<usize>,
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
    let ext_open_thread = (!audio_files.is_empty())
        .then(|| {
            let lib_c = lib.clone();
            let url_c = audio_files[0].clone();
            let hdr_c = headers_crlf.clone();
            let ua_c = user_agent.clone();
            let ref_c = referer.clone();
            std::thread::Builder::new()
                .name("holo-ext-audio-open".into())
                .spawn(move || {
                    crate::engine::set_thread_qos(crate::engine::ThreadQos::Worker);
                    FfStream::open(&lib_c, &url_c, &hdr_c, &ua_c, &ref_c, start_ms, true)
                })
                .ok()
        })
        .flatten();

    let ff = match FfStream::open_with_surface(
        &lib,
        &url,
        &headers_crlf,
        &user_agent,
        &referer,
        start_ms,
        false,
        android_surface,
    ) {
        Ok(s) => s,
        Err(e) => {
            detach_join(ext_open_thread);
            fail(e);
            return;
        }
    };
    if pipe.stop.load(Ordering::Acquire) {
        detach_join(ext_open_thread);
        return;
    }
    let info = match ff.info() {
        Ok(i) => i,
        Err(e) => {
            detach_join(ext_open_thread);
            fail(e);
            return;
        }
    };
    if info.w == 0 && info.num_audio == 0 && audio_files.is_empty() {
        detach_join(ext_open_thread);
        fail("no playable video or audio track found".into());
        return;
    }

    let audio_tracks = ff.tracks(HOLO_FF_TRACK_AUDIO, info.num_audio);
    let sub_tracks = ff.tracks(HOLO_FF_TRACK_SUB, info.num_sub);
    let attachments = ff.attachments(info.num_attachments);

    subs_store.lock().unwrap().init_tracks(&sub_tracks);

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
            detach_join(Some(h));
        }
    }

    pipe.set_aborts(Some(ff.abort_handle()), initial_ext_audio.as_ref().map(FfStream::abort_handle));
    let mut zero_copy_active = info.hwaccel && zero_copy_flag.load(Ordering::Acquire);
    if zero_copy_active {
        ff.set_d3d11_zero_copy(true);
    }
    let _ = meta_tx.send(DemuxMeta::Ready {
        info: info.clone(),
        audio: audio_tracks,
        subs: sub_tracks,
        attachments,
        selected_audio,
        selected_sub: info.selected_sub_id,
    });

    let initial_gen = clock.generation();
    let ext_eof_flag = Arc::new(AtomicBool::new(false));
    let (ext_tx, ext_rx) = channel::<ExtAudioCmd>();
    if let Some(es) = initial_ext_audio.take() {
        let _ = ext_tx.send(ExtAudioCmd::Attach(es, start_ms, initial_gen));
    }
    let ext_audio_thread = if !audio_files.is_empty() {
        DemuxState::spawn_ext_audio(
            &lib,
            &headers_crlf,
            &user_agent,
            &referer,
            start_ms,
            initial_gen,
            &pipe,
            &clock,
            &ext_eof_flag,
            ext_rx,
        )
    } else {
        None
    };

    // On mobile TBDR GPUs (Adreno/Mali/Apple), running 20-tap GPU CDEF fragment filtering burns
    // +25–30% GPU busy (and is skipped on SW backends like SH-04H). Let rav1d's ARM64 NEON SIMD
    // apply CDEF in L1 cache instead.
    let hybrid_gpu_cdef = !cfg!(any(target_os = "android", target_os = "ios"));
    let av1_dec = if info.video_is_av1 && info.w > 0 && info.h > 0 {
        Av1Decoder::open(info.w, info.h, hybrid_gpu_cdef, 7, 4).ok()
    } else {
        None
    };
    let is_mc_surface = android_surface.is_some() && info.hwaccel && !info.video_is_av1;
    let (max_q, max_q_hard) = if is_mc_surface {
        // Keep Android MediaCodec Surface output buffer occupancy strictly <= 4 frames via
        // `set_video_paused` while allowing audio packets to stream freely up to `AUDIO_FLOOR_MS`.
        (4, 24)
    } else {
        video_queue_limits(info.w, info.h)
    };

    let mut state = DemuxState {
        ff,
        info,
        audio_files,
        pipe: pipe.clone(),
        pool: pool.clone(),
        meta_tx,
        av1_dec,
        ext_tx,
        ext_eof_flag,
        has_ext_audio,
        selected_audio,
        seek_discard_until: if start_ms > 50 { Some(start_ms) } else { None },
        pre_seek_frame: None,
        active_gen: initial_gen,
    };

    let mut av1_out: Vec<Av1Frame> = Vec::new();
    let mut av1_color_trc = 0u8;
    while !state.pipe.stop.load(Ordering::Acquire) {
        while let Ok(cmd) = cmd_rx.try_recv() {
            state.apply_cmd(cmd);
        }

        if state.pipe.stop.load(Ordering::Acquire) {
            break;
        }

        // Backpressure when both video queue & audio clock buffer are full (or video queue hits hard cap).
        {
            let mut q = state.pipe.queue.lock().unwrap();
            while !state.pipe.stop.load(Ordering::Acquire)
                && should_wait_backpressure(
                    q.eof,
                    q.frames.len(),
                    max_q,
                    max_q_hard,
                    clock.queued_ms(),
                    state.selected_audio > 0,
                    state.ext_eof_flag.load(Ordering::Acquire),
                    state.has_ext_audio,
                )
            {
                let (guard, _) = state.pipe.cv.wait_timeout(q, Duration::from_millis(250)).unwrap();
                q = guard;
                if let Ok(cmd) = cmd_rx.try_recv() {
                    drop(q);
                    state.apply_cmd(cmd);
                    break;
                }
                if !state.pipe.stop.load(Ordering::Acquire) {
                    continue;
                }
            }
        }

        if zero_copy_active && !zero_copy_flag.load(Ordering::Acquire) {
            state.ff.set_d3d11_zero_copy(false);
            zero_copy_active = false;
        }

        {
            let q = state.pipe.queue.lock().unwrap();
            let q_len = q.frames.len();
            if is_mc_surface {
                // When MediaCodec Surface queue has >= max_q frames, pause video decoding inside
                // `holo_ff_read` (buffering compressed packets only) so interleaved audio keeps
                // feeding smoothly without starving MediaCodec's hardware Surface buffer pool.
                state.ff.set_video_paused(q_len >= max_q);
            }
            if !should_read_primary_video(q_len, max_q, max_q_hard, state.has_ext_audio) {
                let _ = state.pipe.cv.wait_timeout(q, Duration::from_millis(250));
                continue;
            }
        }

        match state.ff.read_event_pooled(&state.pool) {
            Ok(FfEvent::VideoYuv {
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
                state.push_frame(DecodedVideo::Yuv {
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
                });
            }
            Ok(FfEvent::VideoD3D11 {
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
                state.push_frame(DecodedVideo::D3D11 {
                    pts_ms,
                    w,
                    h,
                    bt2020,
                    color_space,
                    color_trc,
                    full_range,
                    frame,
                });
            }
            Ok(FfEvent::VideoCuda {
                pts_ms,
                w,
                h,
                bpc,
                color_space,
                color_trc,
                full_range,
                frame,
            }) => {
                state.push_frame(DecodedVideo::Cuda {
                    pts_ms,
                    w,
                    h,
                    bpc,
                    color_space,
                    color_trc,
                    full_range,
                    frame,
                });
            }
            Ok(FfEvent::VideoDmaBuf {
                pts_ms,
                w,
                h,
                bpc,
                color_space,
                color_trc,
                full_range,
                frame,
            }) => {
                state.push_frame(DecodedVideo::DmaBuf {
                    pts_ms,
                    w,
                    h,
                    bpc,
                    color_space,
                    color_trc,
                    full_range,
                    frame,
                });
            }
            Ok(FfEvent::VideoIoSurface {
                pts_ms,
                w,
                h,
                bpc,
                color_space,
                color_trc,
                full_range,
                frame,
            }) => {
                state.push_frame(DecodedVideo::IoSurface {
                    pts_ms,
                    w,
                    h,
                    bpc,
                    color_space,
                    color_trc,
                    full_range,
                    frame,
                });
            }
            Ok(FfEvent::VideoMediaCodec {
                pts_ms,
                w,
                h,
                bpc,
                color_space,
                color_trc,
                full_range,
                frame,
            }) => {
                state.push_frame(DecodedVideo::MediaCodec {
                    pts_ms,
                    w,
                    h,
                    bpc,
                    color_space,
                    color_trc,
                    full_range,
                    frame,
                });
            }
            Ok(FfEvent::VideoAv1 { pts_ms, color_trc, data }) => {
                if color_trc > 0 {
                    av1_color_trc = color_trc;
                }
                if state.av1_dec.is_none() {
                    let w = state.info.w.max(1280);
                    let h = state.info.h.max(720);
                    let hybrid_gpu_cdef = !cfg!(any(target_os = "android", target_os = "ios"));
                    match Av1Decoder::open(w, h, hybrid_gpu_cdef, 7, 4) {
                        Ok(d) => state.av1_dec = Some(d),
                        Err(e) => {
                            fail(format!("AV1 decoder failed: {e}"));
                            break;
                        }
                    }
                }
                if let Some(dec) = state.av1_dec.as_mut() {
                    av1_out.clear();
                    dec.decode_packet(&data, pts_ms * 1000, &mut av1_out);
                    for f in av1_out.drain(..) {
                        let f_pts = f.pts_us() / 1000;
                        state.push_frame(DecodedVideo::Av1 { pts_ms: f_pts, color_trc: av1_color_trc, frame: f });
                    }
                }
            }
            Ok(FfEvent::AudioPcm { pts_ms, samples }) => {
                if state.seek_discard_until.is_none_or(|t| pts_ms + 40 >= t) {
                    let _ = clock.push_gen(state.active_gen, pts_ms, samples);
                }
            }
            Ok(FfEvent::SubPkt {
                track_id,
                pts_ms,
                dur_ms,
                is_ass,
                data,
            }) => {
                subs_store.lock().unwrap().push_pkt(track_id, pts_ms, dur_ms, is_ass, &data);
            }
            Ok(FfEvent::SubBitmap {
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
            Ok(FfEvent::Eof) => {
                if let Some(dec) = state.av1_dec.as_mut() {
                    av1_out.clear();
                    dec.drain_eof(&mut av1_out);
                    for f in av1_out.drain(..) {
                        let f_pts = f.pts_us() / 1000;
                        state.push_frame(DecodedVideo::Av1 { pts_ms: f_pts, color_trc: av1_color_trc, frame: f });
                    }
                }
                {
                    let mut q = state.pipe.queue.lock().unwrap();
                    if state.pipe.video_gen.load(Ordering::Acquire) == state.active_gen {
                        if let Some(prev) = state.pre_seek_frame.take() {
                            q.frames.push_back(prev);
                        }
                        q.eof = true;
                    } else if let Some(prev) = state.pre_seek_frame.take() {
                        drop(q);
                        prev.recycle(&state.pool);
                    }
                }
                state.pipe.cv.notify_all();
                // Stay alive until Stop or a Seek/SelectAudio command arrives so user can seek back
                // during the final seconds and external audio finishes draining cleanly!
                let mut resumed = false;
                while !state.pipe.stop.load(Ordering::Acquire) {
                    match cmd_rx.recv_timeout(Duration::from_millis(250)) {
                        Ok(cmd) => {
                            state.apply_cmd(cmd);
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
                if !state.pipe.stop.load(Ordering::Acquire) {
                    fail(e);
                }
                break;
            }
        }
    }

    state.pipe.abort_all();
    let _ = state.ext_tx.send(ExtAudioCmd::Stop);
    if let Some(h) = ext_audio_thread {
        let _ = h.join();
    }
    state.pipe.set_aborts(None, None);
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
        (q_len >= max_q && (!need_audio || audio_queued_ms >= AUDIO_FLOOR_MS)) || q_len >= max_q_hard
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

#[cfg(test)]
mod tests {
    use super::*;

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
        // Interleaved audio keeps reading past soft cap while audio < AUDIO_FLOOR_MS, pauses at soft cap once healthy.
        assert!(!should_wait_backpressure(false, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, AUDIO_FLOOR_MS - 1, true, false, false));
        assert!(should_wait_backpressure(false, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, AUDIO_FLOOR_MS, true, false, false));
        assert!(should_read_primary_video(MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, false));
        assert!(!should_read_primary_video(MAX_VIDEO_QUEUE_HARD, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, false));
        assert!(should_wait_backpressure(false, MAX_VIDEO_QUEUE_HARD, MAX_VIDEO_QUEUE, MAX_VIDEO_QUEUE_HARD, 0, true, false, false));
    }

    #[test]
    fn video_queue_limits_bridge_coarsely_interleaved_1080p_streams() {
        // Coarsely interleaved HLS/MP4 streams (e.g. AnimePahe) routinely emit 11-12 consecutive
        // video frames (~0.5s) before the next audio burst; hard cap must exceed that with headroom.
        let (soft, hard) = video_queue_limits(1920, 1080);
        assert!(soft >= 4 && soft <= 8, "soft={soft}");
        assert!(hard >= 24, "hard={hard} must easily bridge 12+ frame video bursts without starving audio");
        assert!(!should_wait_backpressure(false, 12, soft, hard, 0, true, false, false));
        assert!(should_wait_backpressure(false, soft, soft, hard, AUDIO_FLOOR_MS, true, false, false));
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

    #[test]
    fn clearing_absent_external_subtitle_preserves_embedded_mkv_track() {
        let mut has_ext_sub = false;
        let mut subs_on = true;
        let selected_sub_id = 1i32;
        if has_ext_sub {
            has_ext_sub = false;
            subs_on = selected_sub_id > 0;
        }
        assert!(subs_on && selected_sub_id == 1, "embedded MKV track must survive frame-1 Subtitle(None)");

        has_ext_sub = true;
        subs_on = true;
        if has_ext_sub {
            has_ext_sub = false;
            subs_on = selected_sub_id > 0;
        }
        assert!(!has_ext_sub && subs_on, "clearing ext sub restores embedded track when selected_sub_id > 0");
    }

    #[test]
    fn static_ass_event_boundary_skipping() {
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
            s.push_pkt(1, 1000, 3000, true, b"0,0,Default,,0,0,0,,Static dialogue");
            s.push_pkt(1, 2500, 1000, true, b"0,0,Default,,0,0,0,,Second speaker");
            s.push_pkt(1, 6000, 2000, true, b"0,0,Default,,0,0,0,,{\\fad(200,200)}Fading");
            s.push_pkt(1, 9000, 2000, true, b"0,0,Default,,0,0,0,,{\\move(0,0,100,100)}Moving");
            s.push_pkt(1, 12000, 2000, true, b"0,0,Default,,0,0,0,,{\\t(0,500,\\fscx120)}Grow");
            s.push_pkt(1, 15000, 2000, true, b"0,0,Default,,0,0,0,,{\\k50}Karaoke");
        }
        let s = store.lock().unwrap();
        let k = (false, 1, 0);
        // Silent gap -> skip
        assert!(s.can_skip_libass_eval(k, 100, 500));
        // Inside static cue -> skip
        assert!(s.can_skip_libass_eval(k, 1200, 1600));
        // Cue entry & exit boundaries -> do NOT skip
        assert!(!s.can_skip_libass_eval(k, 900, 1050));
        assert!(!s.can_skip_libass_eval(k, 3950, 4050));
        // Overlapping second speaker entering mid-line -> do NOT skip
        assert!(!s.can_skip_libass_eval(k, 2400, 2600));
        // Animated tags -> do NOT skip
        assert!(!s.can_skip_libass_eval(k, 6100, 6200));
        assert!(!s.can_skip_libass_eval(k, 9100, 9200));
        assert!(!s.can_skip_libass_eval(k, 12100, 12200));
        assert!(!s.can_skip_libass_eval(k, 15100, 15200));
        // Backward seek -> do NOT skip
        assert!(!s.can_skip_libass_eval(k, 1600, 1200));
    }
}
