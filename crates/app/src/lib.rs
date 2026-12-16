//! Android JNI + OpenGL ES 3.0 entrypoint for Holo Manga (`dev.mangareader.app`).

#![cfg(target_os = "android")]

use manga_ui::draw_ui;
mod sub_draw;
#[cfg(has_libass)]
mod libass_render;
mod torrentio;
mod tracking;
mod tracking_gate;
mod sync;
#[cfg(feature = "translate")]
mod translate;
#[cfg(not(feature = "translate"))]
mod translate {
    use manga_core::ui::{AppCmd, AppState};
    use std::path::Path;
    pub fn start(_data_dir: &Path, _state: &AppState) {}
    pub fn handle(_cmd: &AppCmd, _state: &AppState) -> bool { false }
    pub fn pack_changed() {}
}
#[cfg(feature = "upscale")]
mod upscale;
#[cfg(not(feature = "upscale"))]
mod upscale {
    pub fn init_paths(_native_lib_dir: String, _npu_lib_dir: String, _cache_dir: String) -> bool { false }
}
mod perf;
mod check_writer;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jni::objects::{Global, JByteArray, JByteBuffer, JClass, JFloatArray, JObject, JString, JValue};
use jni::sys::{jboolean, jfloat, jint, jlong};
use jni::{EnvUnowned, JavaVM, jni_sig, jni_str};
use ndk_sys::ANativeWindow;

use manga_core::db::MangaDb;
use manga_core::local;
use manga_core::model::{
    ChapterItem, LOCAL_SOURCE_ID, MangaItem, PageInfo, RepoExtension, SourceInfo,
};
use manga_core::ui::{AppCmd, AppState, BrowseFeed, PendingPrivateAction, Screen};
use manga_draw::batch::Batch;
use manga_platform::gl_surface::GlSurface;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};
use holo_video_gl::video_pass::VideoPass;

enum Msg {
    /// A report from the list-site worker.
    Tracking(holo_track::Event),
    /// A sign-in return address (`holomanga://...`) from the browser.
    TrackerReturn(String),
    /// A tracking job came due: send what waits.
    TrackingNow,
    VideosLoaded { json: String, error: String },
    VideoResolved { token: String, json: String, error: String },
    /// The add-on's `GET /stats` answer, whole, as text.
    TorrentStats { hash: String, json: String },
    PlaybackState { playing: bool, buffering: bool, pos_ms: i64, dur_ms: i64, w: i32, h: i32 },
    PlaybackError(String),
    PlaybackCompleted,
    VideoFrame,
    HosterLoaded { token: String, json: String, error: String },
    SubtitleLoaded { url: String, text: String, error: String },
    /// The subtitle and sound tracks inside the playing file (JSON), from the player.
    FileTracks(String),
    /// The text of the subtitle cue on screen ("" for none), from the player.
    CueText(String),
    /// A picture subtitle cue (PGS/VobSub/DVB) in premultiplied RGBA, or `w == 0` to clear.
    CueBitmap { w: u32, h: u32, rgba: Vec<u8> },
    /// Clears any active `libass` track and resets fonts for a new video.
    AssReset,
    /// Loads an embedded `.ttf`/`.otf`/`.ttc` font into `libass`.
    AssFont { name: String, data: Vec<u8> },
    /// Starts a new embedded `libass` track from Matroska `CodecPrivate`.
    AssHeader(Vec<u8>),
    /// Appends one Matroska ASS `ReadOrder,...` chunk to the active `libass` track.
    AssChunk { start_ms: i64, duration_ms: i64, data: Vec<u8> },
    /// Flushes queued `libass` events (on seek or track change).
    AssFlush,
    PipMode(bool),
    #[cfg(feature = "av1")]
    Av1Mode(bool),
    #[cfg(feature = "av1")]
    Av1FrameReady,
    PipAction(i32),
    ClosePlayer,
    WebViewClosed,
    /// Built-in QR scanner decoded a payload.
    QrScanned(String),
    /// User chose "Enter code manually" inside the QR scanner.
    OpenLanCodePrompt,
    /// A translation notification was tapped.
    OpenTranslations,
    PlayerLevels { volume: f32, brightness: f32 },
    Init {
        data_dir: PathBuf,
        density: f32,
        text_scale: f32,
        activity: Global<JObject<'static>>,
        /// Started by Android's job scheduler with the app closed: `activity` is then a
        /// stand-in that only answers the library update.
        background: bool,
    },
    /// Check the whole library now (Android's schedule came due).
    AutoUpdateNow,
    /// Test aid: fill the update errors page with sample causes (nothing saved).
    DebugSampleErrors,
    SurfaceReady(usize),
    SurfaceDestroyed,
    Insets { top: f32, bottom: f32 },
    /// The screen's fastest refresh rate at its current size, from the activity.
    DisplayRate(f32),
    /// The display's frame time (nanoseconds) for the refresh Choreographer just announced.
    Vsync(i64),
    SystemLook { dark: bool, lang: String },
    ReduceMotion(bool),
    Touch { kind: i32, x: f32, y: f32 },
    GestureInsets { left: f32, right: f32 },
    TouchUp { x: f32, y: f32, vx: f32, vy: f32 },
    Pinch { phase: i32, scale: f32, fx: f32, fy: f32 },
    Back,
    /// The notification's Stop button (or the service ending): end the library check, keep what it found.
    StopLibraryCheck,
    SourcesLoaded(String),
    SourceFeedLoaded {
        source_id: i64,
        page: i32,
        items_json: String,
        has_next: bool,
        error: String,
    },
    MangaDetailsLoaded {
        manga_json: String,
        error: String,
    },
    ChaptersLoaded {
        source_id: i64,
        manga_url: String,
        /// Read from the extension's text on the thread that sent it, not the drawing thread.
        chapters: Vec<ChapterItem>,
        error: String,
    },
    PageListLoaded {
        source_id: i64,
        chapter_url: String,
        pages_json: String,
        error: String,
    },
    PageImageLoaded {
        page_key: String,
        page_index: i32,
        w: u32,
        h: u32,
        rgba: Vec<u8>,
    },
    PageProgress {
        page_key: String,
        page_index: i32,
        percent: i32,
    },
    PageFailed {
        page_key: String,
        page_index: i32,
        error: String,
    },
    PageSaved {
        place: String,
        error: String,
    },
    /// `w == 0` means the cover could not be fetched.
    CoverLoaded {
        cover_key: String,
        w: u32,
        h: u32,
        rgba: Vec<u8>,
    },
    RepoIndexLoaded {
        repo_url: String,
        json: String,
        error: String,
    },
    RepoMetaLoaded {
        url: String,
        json: String,
    },
    /// The phone's keyboard is this tall now (pixels, 0 when down).
    Keyboard(f32),
    /// The letters in the question box's typing line changed.
    PromptText(String),
    /// The keyboard's Done key.
    PromptDone,
    InlineSearchChanged(String),
    InlineSearchSubmit(String),
    SourceFiltersLoaded {
        source_id: i64,
        json: String,
    },
    ExtensionInstalled {
        pkg: String,
        ok: bool,
        msg: String,
    },
    InstalledVersions {
        json: String,
    },
    ExtensionRemoved {
        pkg: String,
        ok: bool,
        msg: String,
    },
    GlobalSearchLoaded {
        source_id: i64,
        query: String,
        items_json: String,
        error: Option<String>,
    },
    RestoreBackup {
        path: String,
        to_private: bool,
    },
    CreateBackup {
        path: String,
        is_private: bool,
    },
    PrivateCapabilities {
        can_bio: bool,
        has_bio: bool,
    },
    PrivateBioResult {
        kind: i32,
        key32: Option<Vec<u8>>,
        err: String,
    },
    LockPrivateLibrary,
    LocalDirPicked(String),
    AutoBackupFolderPicked(String),
    ChapterDownloadProgress {
        chapter_id: i64,
        done: i32,
        total: i32,
    },
    ChapterDownloadDone {
        chapter_id: i64,
        local_dir: String,
        error: String,
    },
    InitNpu {
        native_lib_dir: String,
        npu_lib_dir: String,
        cache_dir: String,
        status: String,
        ready: bool,
        /// This phone has a Snapdragon chip Qualcomm's files work with.
        chip: bool,
    },
    /// News of an add-on's download from the Kotlin side: `kind` 0 progress (`a` bytes of `b`),
    /// 1 failed (`text` says why), 2 cancelled, 3 done, 4 deleted, 5 disk (`a` bytes).
    AddonNews { kind: i32, addon: String, a: i64, b: i64, text: String },
    /// News of an app self-update check, download, or APK installer handoff.
    AppUpdateNews { kind: i32, flag: bool, a: i64, b: i64, text: String },
    /// The translation pack's files, as `name,bytes,langs;...`.
    PackFiles(String),
    NpuStatus {
        status: String,
        ready: bool,
    },
    PageUpscaled {
        page_key: String,
        page_index: i32,
        w: u32,
        h: u32,
        rgba: Vec<u8>,
    },
    ChapterSharpened {
        chapter_id: i64,
        pages: usize,
        error: Option<String>,
    },
    ChapterTranslateProgress {
        chapter_id: i64,
        done: usize,
        total: usize,
    },
    ChapterTranslated {
        chapter_id: i64,
        error: Option<String>,
        translated: usize,
    },
    ChapterTranslateLog {
        chapter_id: i64,
        line: String,
    },
    TranslateModels {
        models: Result<Vec<String>, String>,
    },
    TranslateChecked {
        ok: bool,
        message: String,
    },
    #[cfg(feature = "translate")]
    TranslatePack {
        installed: Vec<holo_translate::lines::Script>,
        key_set: bool,
    },
    Toast(String),
    /// A library-check answer the writing thread saved.
    CheckSaved(manga_core::ui::CheckSaved),
    /// The library lists the writing thread read.
    LibraryRead(manga_core::ui::LibraryRead),
    /// A report from the optional DIY sync worker.
    Sync(holo_sync_client::Event),
}

/// The message's name, for the frame timing log.
fn msg_kind(m: &Msg) -> &'static str {
    match m {
        Msg::Tracking { .. } => "Tracking",
        Msg::Sync { .. } => "Sync",
        Msg::TrackerReturn { .. } => "TrackerReturn",
        Msg::TrackingNow { .. } => "TrackingNow",
        Msg::VideosLoaded { .. } => "VideosLoaded",
        Msg::VideoResolved { .. } => "VideoResolved",
        Msg::TorrentStats { .. } => "TorrentStats",
        Msg::PlaybackState { .. } => "PlaybackState",
        Msg::PlaybackError { .. } => "PlaybackError",
        Msg::PlaybackCompleted { .. } => "PlaybackCompleted",
        Msg::VideoFrame { .. } => "VideoFrame",
        Msg::HosterLoaded { .. } => "HosterLoaded",
        Msg::SubtitleLoaded { .. } => "SubtitleLoaded",
        Msg::FileTracks { .. } => "FileTracks",
        Msg::CueText { .. } => "CueText",
        Msg::CueBitmap { .. } => "CueBitmap",
        Msg::AssReset => "AssReset",
        Msg::AssFont { .. } => "AssFont",
        Msg::AssHeader(_) => "AssHeader",
        Msg::AssChunk { .. } => "AssChunk",
        Msg::AssFlush => "AssFlush",
        Msg::PipMode { .. } => "PipMode",
        #[cfg(feature = "av1")]
        Msg::Av1Mode { .. } => "Av1Mode",
        #[cfg(feature = "av1")]
        Msg::Av1FrameReady { .. } => "Av1FrameReady",
        Msg::PipAction { .. } => "PipAction",
        Msg::ClosePlayer { .. } => "ClosePlayer",
        Msg::WebViewClosed { .. } => "WebViewClosed",
        Msg::QrScanned { .. } => "QrScanned",
        Msg::OpenLanCodePrompt => "OpenLanCodePrompt",
        Msg::OpenTranslations { .. } => "OpenTranslations",
        Msg::PlayerLevels { .. } => "PlayerLevels",
        Msg::Init { .. } => "Init",
        Msg::AutoUpdateNow { .. } => "AutoUpdateNow",
        Msg::DebugSampleErrors { .. } => "DebugSampleErrors",
        Msg::SurfaceReady { .. } => "SurfaceReady",
        Msg::SurfaceDestroyed { .. } => "SurfaceDestroyed",
        Msg::Insets { .. } => "Insets",
        Msg::DisplayRate { .. } => "DisplayRate",
        Msg::Vsync { .. } => "Vsync",
        Msg::SystemLook { .. } => "SystemLook",
        Msg::ReduceMotion { .. } => "ReduceMotion",
        Msg::Touch { .. } => "Touch",
        Msg::GestureInsets { .. } => "GestureInsets",
        Msg::TouchUp { .. } => "TouchUp",
        Msg::Pinch { .. } => "Pinch",
        Msg::Back { .. } => "Back",
        Msg::StopLibraryCheck { .. } => "StopLibraryCheck",
        Msg::SourcesLoaded { .. } => "SourcesLoaded",
        Msg::SourceFeedLoaded { .. } => "SourceFeedLoaded",
        Msg::MangaDetailsLoaded { .. } => "MangaDetailsLoaded",
        Msg::ChaptersLoaded { .. } => "ChaptersLoaded",
        Msg::PageListLoaded { .. } => "PageListLoaded",
        Msg::PageImageLoaded { .. } => "PageImageLoaded",
        Msg::PageProgress { .. } => "PageProgress",
        Msg::PageFailed { .. } => "PageFailed",
        Msg::PageSaved { .. } => "PageSaved",
        Msg::CoverLoaded { .. } => "CoverLoaded",
        Msg::RepoIndexLoaded { .. } => "RepoIndexLoaded",
        Msg::RepoMetaLoaded { .. } => "RepoMetaLoaded",
        Msg::Keyboard { .. } => "Keyboard",
        Msg::PromptText { .. } => "PromptText",
        Msg::PromptDone { .. } => "PromptDone",
        Msg::InlineSearchChanged { .. } => "InlineSearchChanged",
        Msg::InlineSearchSubmit { .. } => "InlineSearchSubmit",
        Msg::SourceFiltersLoaded { .. } => "SourceFiltersLoaded",
        Msg::ExtensionInstalled { .. } => "ExtensionInstalled",
        Msg::InstalledVersions { .. } => "InstalledVersions",
        Msg::ExtensionRemoved { .. } => "ExtensionRemoved",
        Msg::GlobalSearchLoaded { .. } => "GlobalSearchLoaded",
        Msg::RestoreBackup { .. } => "RestoreBackup",
        Msg::CreateBackup { .. } => "CreateBackup",
        Msg::PrivateCapabilities { .. } => "PrivateCapabilities",
        Msg::PrivateBioResult { .. } => "PrivateBioResult",
        Msg::LockPrivateLibrary { .. } => "LockPrivateLibrary",
        Msg::LocalDirPicked { .. } => "LocalDirPicked",
        Msg::AutoBackupFolderPicked { .. } => "AutoBackupFolderPicked",
        Msg::ChapterDownloadProgress { .. } => "ChapterDownloadProgress",
        Msg::ChapterDownloadDone { .. } => "ChapterDownloadDone",
        Msg::InitNpu { .. } => "InitNpu",
        Msg::AddonNews { .. } => "AddonNews",
        Msg::AppUpdateNews { .. } => "AppUpdateNews",
        Msg::PackFiles { .. } => "PackFiles",
        Msg::NpuStatus { .. } => "NpuStatus",
        Msg::PageUpscaled { .. } => "PageUpscaled",
        Msg::ChapterSharpened { .. } => "ChapterSharpened",
        Msg::ChapterTranslateProgress { .. } => "ChapterTranslateProgress",
        Msg::ChapterTranslated { .. } => "ChapterTranslated",
        Msg::ChapterTranslateLog { .. } => "ChapterTranslateLog",
        Msg::TranslateModels { .. } => "TranslateModels",
        Msg::TranslateChecked { .. } => "TranslateChecked",
        #[cfg(feature = "translate")]
        Msg::TranslatePack { .. } => "TranslatePack",
        Msg::Toast { .. } => "Toast",
        Msg::CheckSaved { .. } => "CheckSaved",
        Msg::LibraryRead { .. } => "LibraryRead",
    }
}

struct Engine {
    queue: Arc<(Mutex<VecDeque<Msg>>, Condvar)>,
}

/// Software AV1 decoding for phones whose chip can't play AV1 (ported from video-rs).
/// Kotlin's Av1FallbackPlayer feeds packets on its decode thread, picks frames off the
/// FIFO on its present thread at the right time, and the GL thread uploads the one
/// handed over in `pending_gl`.
#[cfg(feature = "av1")]
struct Av1Bridge {
    dec: Mutex<Option<holo_av1::Av1Decoder>>,
    /// Decoded frames waiting their turn (at most 3, to keep memory small).
    fifo: (Mutex<VecDeque<holo_av1::Av1Frame>>, Condvar),
    pending_gl: Mutex<Option<holo_av1::Av1Frame>>,
    abort: std::sync::atomic::AtomicBool,
}

#[cfg(feature = "av1")]
static AV1: OnceLock<Av1Bridge> = OnceLock::new();

#[cfg(feature = "av1")]
fn av1_bridge() -> &'static Av1Bridge {
    AV1.get_or_init(|| Av1Bridge {
        dec: Mutex::new(None),
        fifo: (Mutex::new(VecDeque::with_capacity(4)), Condvar::new()),
        pending_gl: Mutex::new(None),
        abort: std::sync::atomic::AtomicBool::new(false),
    })
}

static ENGINE: OnceLock<Engine> = OnceLock::new();
/// The engine runs without the app's window, for an automatic update.
static HEADLESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static JVM: OnceLock<JavaVM> = OnceLock::new();

fn send(msg: Msg) {
    if let Some(eng) = ENGINE.get() {
        let (lock, cvar) = &*eng.queue;
        let mut q = lock.lock().unwrap();
        q.push_back(msg);
        cvar.notify_one();
    }
}

/// The phone's current offset from UTC in ms (includes daylight saving).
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

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn jstr(_env: &mut jni::Env<'_>, s: &JString<'_>) -> String {
    s.to_string()
}

fn android_device_name() -> String {
    let Some(vm) = JVM.get() else {
        return "Android".into();
    };
    let mut out = String::new();
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        if let Ok(cls) = env.find_class(jni_str!("android/os/Build")) {
            if let Ok(v) = env.get_static_field(&cls, jni_str!("MODEL"), jni_sig!("Ljava/lang/String;")) {
                if let Ok(obj) = v.l() {
                    if !obj.is_null() {
                        if let Ok(s) = env.cast_local::<JString>(obj) {
                            if let Ok(text) = s.try_to_string(env) {
                                let trimmed = text.trim();
                                if !trimmed.is_empty() {
                                    out = trimmed.to_string();
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    });
    if out.is_empty() { "Android".into() } else { out }
}

#[cfg_attr(not(feature = "upscale"), allow(dead_code))]
enum UpscaleJob {
    Page {
        page_key: String,
        page_index: i32,
        w: u32,
        h: u32,
        rgba: Vec<u8>,
        use_realesrgan: bool,
    },
    Reload,
    /// A whole downloaded chapter, sharpened in place (queued behind pages being read).
    Chapter {
        chapter_id: i64,
        dir: String,
        realesrgan: bool,
    },
}

#[cfg(feature = "upscale")]
static UPSCALE_QUEUE: OnceLock<Arc<(Mutex<VecDeque<UpscaleJob>>, Condvar)>> = OnceLock::new();

#[cfg(feature = "upscale")]
fn enqueue_upscale(job: UpscaleJob, priority: bool) {
    if let Some(q) = UPSCALE_QUEUE.get() {
        let (lock, cvar) = &**q;
        let mut guard = lock.lock().unwrap();
        if let UpscaleJob::Page { ref page_key, .. } = job {
            if guard.iter().any(|j| matches!(j, UpscaleJob::Page { page_key: k, .. } if k == page_key)) {
                return;
            }
            // Drop the newest page jobs past 24; never a chapter job.
            while guard.iter().filter(|j| matches!(j, UpscaleJob::Page { .. })).count() >= 24 {
                let Some(i) = guard.iter().rposition(|j| matches!(j, UpscaleJob::Page { .. })) else { break };
                guard.remove(i);
            }
        }
        if priority {
            guard.push_front(job);
        } else {
            guard.push_back(job);
        }
        cvar.notify_one();
    }
}

#[cfg(not(feature = "upscale"))]
fn enqueue_upscale(_job: UpscaleJob, _priority: bool) {}

fn spawn_worker() {
    let queue = Arc::new((Mutex::new(VecDeque::<Msg>::new()), Condvar::new()));
    let q_clone = Arc::clone(&queue);
    let _ = ENGINE.set(Engine { queue });

    #[cfg(feature = "upscale")]
    {
        let up_queue = Arc::new((Mutex::new(VecDeque::<UpscaleJob>::new()), Condvar::new()));
        let up_clone = Arc::clone(&up_queue);
        let _ = UPSCALE_QUEUE.set(up_queue);

        thread::Builder::new()
            .name("holo-manga-upscale".into())
            .spawn(move || {
                let (lock, cvar) = &*up_clone;
                loop {
                    let job = {
                        let mut q = lock.lock().unwrap();
                        while q.is_empty() {
                            q = cvar.wait(q).unwrap();
                        }
                        q.pop_front()
                    };
                    match job {
                        Some(UpscaleJob::Reload) => {
                            let backend = upscale::reload_backend();
                            log::info!("XLSR 4x backend reloaded: {:?}", backend);
                        }
                        Some(UpscaleJob::Page { page_key, page_index, w, h, rgba, use_realesrgan }) => {
                            if let Some((ow, oh, up)) = upscale::upscale_page_rgba(w, h, &rgba, use_realesrgan) {
                                send(Msg::PageUpscaled { page_key, page_index, w: ow, h: oh, rgba: up });
                            }
                        }
                        Some(UpscaleJob::Chapter { chapter_id, dir, realesrgan }) => {
                            let t0 = std::time::Instant::now();
                            let result = manga_core::sharpen::sharpen_folder(Path::new(&dir), &mut |w, h, rgba: &[u8]| {
                                upscale::upscale_page_rgba(w, h, rgba, realesrgan)
                            });
                            log::info!("sharpened chapter {chapter_id}: {result:?} in {:.1}s", t0.elapsed().as_secs_f32());
                            match result {
                                Ok(pages) => send(Msg::ChapterSharpened { chapter_id, pages, error: None }),
                                Err(e) => send(Msg::ChapterSharpened { chapter_id, pages: 0, error: Some(e) }),
                            }
                        }
                        None => {}
                    }
                }
            })
            .expect("spawn holo-manga-upscale");
    }

    thread::Builder::new()
        .name("holo-manga-gl".into())
        .spawn(move || worker_loop(q_clone))
        .expect("spawn holo-manga-gl");
}

fn worker_loop(queue: Arc<(Mutex<VecDeque<Msg>>, Condvar)>) {
    let mut state = AppState::new(3.0);
    let mut db: Option<MangaDb> = None;
    let mut sent_language = String::new();
    let mut activity: Option<Global<JObject<'static>>> = None;
    let mut gfx: Option<GlSurface> = None;
    let mut renderer: Option<Renderer> = None;
    let mut page_pass: Option<PagePass> = None;
    let mut batch = Batch::new();
    let mut dirty = false;
    // Covers that arrived and wait for their turn into the graphics store.
    let mut pending_covers: std::collections::VecDeque<(String, u32, u32, Vec<u8>)> = std::collections::VecDeque::new();
    // Player: the OES texture Android's player draws into, and its latest transform.
    let mut video_pass: Option<VideoPass> = None;
    // Subtitles: the parsed document for the player's current text (by generation),
    // the rasteriser (made on first use, it loads system fonts), and the last playback
    // report with when it came, so cues move smoothly between the 500 ms reports.
    #[allow(unused_mut)]
    let mut av1_mode = false;
    #[allow(unused_mut)]
    let mut av1_frame_pending = false;
    let mut sub_doc: Option<(u64, holo_media::ass::SubtitleDoc)> = None;
    let mut ass_comp: Option<holo_media::ass_render::AssCompositor> = None;
    // The document was just replaced: the compositor lets go of what it kept for the old one.
    let mut new_sub_doc = false;
    let mut sub_anchor: (i64, std::time::Instant) = (0, std::time::Instant::now());
    let mut cue_bitmap: Option<(u32, u32, Vec<u8>, bool)> = None;
    #[cfg(has_libass)]
    let mut libass: Option<libass_render::LibassRenderer> = libass_render::LibassRenderer::new();
    #[cfg(has_libass)]
    let mut ass_is_external = false;
    let mut st_matrix = [1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    // Anime4K upscaler: built on first use; runs once per new frame.
    #[cfg(feature = "video-upscale")]
    let mut anime4k: Option<holo_video_gl::anime4k::Anime4k> = None;
    #[cfg(feature = "video-upscale")]
    let mut anime4k_failed = false;
    // A new video frame arrived since the upscaler last ran.
    #[cfg(feature = "video-upscale")]
    let mut upscale_frame = false;
    #[cfg(feature = "video-upscale")]
    let mut spatial: Option<holo_video_gl::spatial::Spatial> = None;
    #[cfg(feature = "video-upscale")]
    let mut spatial_failed: Vec<holo_video_gl::spatial::SpatialKind> = Vec::new();
    let mut st_array: Option<Global<JFloatArray<'static>>> = None;
    let mut video_frame_pending = false;
    // Smooth motion: built on first use; fed every new frame, drawn every refresh while moving.
    #[cfg(feature = "video-upscale")]
    let mut smooth: Option<holo_video_gl::smooth::Smooth> = None;
    #[cfg(feature = "video-upscale")]
    let mut smooth_failed = false;
    // The refresh rate last asked of the screen for smooth motion (-1: not yet).
    let mut asked_hz = -1f32;
    // What lists and pages ask the screen for: its fastest rate (0 until the activity says).
    let mut ui_hz = 0f32;
    #[cfg(feature = "video-upscale")]
    let mut smooth_frame = false;
    let clock = std::time::Instant::now();
    // Smooth motion summary for the log: new, repeat, cut, total ms, pictures drawn, since.
    #[cfg(feature = "video-upscale")]
    let mut smooth_stats = (0u32, 0u32, 0u32, 0f32, 0u32, 0f64);

    // The display's latest frame time not yet used, whether one was asked for, and whether the
    // refresh signal is arriving at all.
    let mut vsync_ns: Option<i64> = None;
    let mut vsync_requested = false;
    let mut vsync_ok = true;
    // Frame timing for measuring on a phone; off unless `debug.holo.perf` is 1.
    let mut perf = perf::Perf::new();
    loop {
        perf.poll_switch();
        let msgs: Vec<Msg> = {
            let (lock, cvar) = &*queue;
            let asked = perf.now();
            let mut q = lock.lock().unwrap();
            perf.lock_taken(asked);
            // A finger resting on a chapter row is checked again soon: it may become a hold.
            let animating = state.spinner_drawn || state.pending_center_tap.is_some() || state.player_wants_tick() || state.long_press_pending();
            // Glides and springs are stepped once per screen refresh, by the display's own frame
            // time (Choreographer, asked for here); without one the loop runs free as before.
            let moving = state.needs_scroll_frame();
            WANT_VSYNC.store(moving, std::sync::atomic::Ordering::Relaxed);
            if moving && !vsync_requested {
                if let Some(a) = activity.as_ref() {
                    vsync_requested = request_vsync(a);
                }
            }
            if moving && vsync_ok && vsync_ns.is_none() {
                // Hold the frame for the refresh signal: whatever arrives meanwhile (a cover, a
                // touch) is handled together with it, so every frame is one refresh and nothing
                // draws a second picture inside the same refresh.
                let deadline = std::time::Instant::now() + Duration::from_millis(50);
                loop {
                    if q.iter().any(|m| matches!(m, Msg::Vsync(_))) {
                        break;
                    }
                    let left = deadline.saturating_duration_since(std::time::Instant::now());
                    if left.is_zero() {
                        // No refresh signal came: step by the clock until one does.
                        vsync_ok = false;
                        vsync_requested = false;
                        break;
                    }
                    q = cvar.wait_timeout(q, left).unwrap().0;
                }
            } else {
                // A shown indicator wakes the loop once a step (eight times a second), not at
                // every refresh: drawing the whole page 120 times a second for it while a library
                // check ran is what made lists judder then.
                let spin_wake = state.indicator_wake_ms();
                while q.is_empty() && !dirty && !animating && !moving && spin_wake.is_none() && state.active_toast().is_none() {
                    q = cvar.wait(q).unwrap();
                }
                if q.is_empty() && !dirty && !moving {
                    let mut wait = if animating { 33 } else { 120 };
                    if let Some(at) = spin_wake {
                        wait = wait.min(at.saturating_sub(now_ms().max(0) as u64));
                    }
                    let (q2, _) = cvar.wait_timeout(q, Duration::from_millis(wait)).unwrap();
                    q = q2;
                }
            }
            if animating {
                dirty = true;
            }
            q.drain(..).collect()
        };
        perf.begin();
        state.clock_ms = now_ms().max(0) as u64;
        state.tz_offset_ms = local_utc_offset_ms();
        if state.tick_indicator(state.clock_ms) {
            dirty = true;
        }
        if state.pending_center_tap.is_some() || state.long_press_pending() {
            state.tick_taps(state.clock_ms);
        }
        if state.player_wants_tick() {
            state.player_tick(state.clock_ms);
        }

        for msg in msgs {
            let kind = msg_kind(&msg);
            let msg_t = perf.now();
            let mut msg_note = String::new();
            match msg {
                Msg::Init { data_dir, density, text_scale, activity: act, background } => {
                    HEADLESS.store(background, std::sync::atomic::Ordering::Relaxed);
                    state.base_density = density.max(1.0);
                    state.set_system_text_scale(text_scale);
                    activity = Some(act);
                    sent_language.clear();
                    // The new window has not been told the bar icon colour yet.
                    state.forget_bars();
                    let db_path = data_dir.join("manga.db");
                    let real = MangaDb::open(&db_path);
                    let on_file = real.is_ok();
                    let opened = real.unwrap_or_else(|_| MangaDb::open_in_memory().expect("in-memory db"));
                    state.load_from_db(&opened);
                    let _ = opened.set_local_device_name(&android_device_name());
                    if cfg!(feature = "lite")
                        || !cfg!(all(feature = "translate", feature = "upscale", feature = "video-upscale"))
                    {
                        state.enable_lite_mode();
                    }
                    // A library check's answers are saved, and the library read, on a thread of
                    // their own, so lists keep gliding while a check runs. Not when this side
                    // fell back to a database in memory: the thread would write the file instead.
                    state.check_writes_elsewhere = on_file && check_writer::start(&db_path);
                    // Who is signed in is read from the account files; no thread, no network.
                    state.on_tracking_start(&data_dir, holo_track::clients::usable(holo_track::Platform::Phone), &opened);
                    tracking::init(&data_dir);
                    sync::init(&data_dir);
                    state.sync_startup_probe(&opened);
                    // A run with no window has no one to report the add-on: it reads the disk itself.
                    if background {
                        state.on_headless_start(&data_dir);
                    }
                    state.show_setup_if_needed();
                    // Pre-fetch configured repo indexes in background if Library exists so missing extensions highlight immediately
                    if !background && !state.library.is_empty() {
                        state.refresh_repo_lists(AppState::repo_now(), false);
                    }
                    db = Some(opened);
                    if !background {
                        translate::start(&data_dir, &state);
                        // Android forgets nothing between starts, but a reinstall drops the job.
                        state.announce_auto_update();
                        state.announce_auto_backup();
                        state.maybe_auto_check_app_update(AppState::repo_now());
                    } else {
                        state.announce_secure_dns();
                    }
                    dirty = true;
                }
                Msg::DebugSampleErrors => {
                    if let Some(d) = db.as_ref() {
                        state.debug_sample_errors(d);
                        dirty = true;
                    }
                }
                Msg::Tracking(ev) => {
                    let idle = matches!(ev, holo_track::Event::Idle);
                    if let Some(d) = db.as_ref() {
                        state.on_tracking_event(ev, d);
                    }
                    if idle && let Some(act) = activity.as_ref() {
                        tracking::report_idle(act, state.tracking.waiting > 0);
                    }
                    dirty = true;
                }
                Msg::Sync(ev) => {
                    if let Some(d) = db.as_ref() {
                        state.on_sync_event(ev, d);
                    }
                    dirty = true;
                }
                Msg::TrackerReturn(url) => {
                    state.on_tracking_return(url);
                    dirty = true;
                }
                Msg::TrackingNow => {
                    if state.tracking_on() {
                        state.cmds.push(AppCmd::Tracking(holo_track::Job::Poke));
                    } else if let Some(act) = activity.as_ref() {
                        // Nobody is signed in any more: nothing to send, the job can end.
                        tracking::report_idle(act, false);
                    }
                    dirty = true;
                }
                Msg::AutoUpdateNow => {
                    if let Some(d) = db.as_ref() {
                        state.start_auto_update(now_ms() / 1000, d);
                        dirty = true;
                    }
                }
                Msg::SurfaceReady(win_ptr) => {
                    let ptr = win_ptr as *mut ANativeWindow;
                    asked_hz = -1.0;
                    if !ptr.is_null() {
                        let res = unsafe {
                            match gfx.as_mut() {
                                Some(g) => g.resume(ptr),
                                None => GlSurface::new(ptr).map(|g| gfx = Some(g)),
                            }
                        };
                        if let Err(e) = res {
                            log::error!("GlSurface error: {e}");
                        }
                        if let Some(g) = gfx.as_ref().filter(|g| g.has_surface()) {
                            let (w, h) = g.size();
                            state.width = w.max(1) as f32;
                            state.height = h.max(1) as f32;
                            if state.window_width != state.width {
                                // The whole screen's width: the page beside the side rail is laid out in what it leaves.
                                state.set_window_width(state.width);
                            }
                            if renderer.is_none() {
                                let max_tex = manga_platform::gpu::max_texture_size(g.gl()).max(2048);
                                let cfg = RendererConfig {
                                    image_atlas: (4096.min(max_tex), 4096.min(max_tex)),
                                    image_atlas_max_h: 8192.min(max_tex),
                                    ..RendererConfig::GALLERY
                                };
                                renderer = Some(Renderer::new(g.gl(), cfg));
                            }
                            if page_pass.is_none() {
                                page_pass = Some(PagePass::new(g.gl()));
                            }
                            if video_pass.is_none() {
                                let vp = VideoPass::new(g.gl());
                                notify_video_texture(activity.as_ref(), vp.oes_texture_id() as i32);
                                video_pass = Some(vp);
                            }
                            // Pages that arrived while there was no surface were dropped.
                            state.queue_reader_preloads();
                        }
                        unsafe { ndk_sys::ANativeWindow_release(ptr) };
                        dirty = true;
                    }
                }
                Msg::VideosLoaded { json, error } => {
                    state.on_videos_loaded(&json, &error);
                    dirty = true;
                }
                Msg::VideoResolved { token, json, error } => {
                    state.on_video_resolved_for(&token, &json, &error);
                    dirty = true;
                }
                Msg::TorrentStats { hash, json } => {
                    state.on_torrent_stats_for(&hash, &json);
                    dirty = true;
                }
                Msg::PlaybackState { playing, buffering, pos_ms, dur_ms, w, h } => {
                    if let Some(d) = db.as_ref() {
                        state.on_playback_state(playing, buffering, pos_ms, dur_ms, w, h, d);
                    }
                    dirty = true;
                }
                Msg::PlaybackError(m) => {
                    state.on_playback_error(&m);
                    dirty = true;
                }
                Msg::PlaybackCompleted => {
                    if let Some(d) = db.as_ref() {
                        state.on_playback_completed(d);
                    }
                    dirty = true;
                }
                #[cfg(feature = "av1")]
                Msg::Av1Mode(on) => {
                    av1_mode = on;
                    if !on {
                        av1_frame_pending = false;
                        if let Some(vp) = video_pass.as_mut() {
                            vp.clear_yuv();
                        }
                    }
                    dirty = true;
                }
                #[cfg(feature = "av1")]
                Msg::Av1FrameReady => {
                    av1_frame_pending = true;
                    dirty = true;
                }
                Msg::PipMode(on) => {
                    state.on_pip_mode(on);
                    dirty = true;
                }
                Msg::PipAction(a) => {
                    state.on_pip_action(a);
                    dirty = true;
                }
                Msg::WebViewClosed => {
                    state.on_webview_done();
                    dirty = true;
                }
                Msg::QrScanned(code) => {
                    if let Some(d) = db.as_ref() {
                        state.on_qr_scanned(code, d);
                        dirty = true;
                    }
                }
                Msg::OpenLanCodePrompt => {
                    state.open_lan_code_prompt();
                    dirty = true;
                }
                Msg::OpenTranslations => {
                    if let Some(d) = db.as_ref()
                        && state.screen != Screen::Translations
                        && state.screen != Screen::Reader
                        && state.screen != Screen::Player
                    {
                        state.open_translations(d);
                    }
                    dirty = true;
                }
                Msg::ClosePlayer => {
                    if state.screen == Screen::Player
                        && let Some(d) = db.as_ref()
                    {
                        state.close_player(d);
                    }
                    dirty = true;
                }
                Msg::SubtitleLoaded { url, text, error } => {
                    state.on_subtitle_loaded(&url, &text, &error);
                    dirty = true;
                }
                Msg::FileTracks(json) => {
                    state.on_file_tracks_json(&json);
                    dirty = true;
                }
                Msg::CueText(text) => {
                    if !text.is_empty() {
                        cue_bitmap = None;
                        #[cfg(has_libass)]
                        if !ass_is_external {
                            if let Some(la) = libass.as_mut() {
                                la.clear_track();
                            }
                        }
                    }
                    state.on_cue_text(Some(text));
                    dirty = true;
                }
                Msg::CueBitmap { w, h, rgba } => {
                    if w == 0 || h == 0 || rgba.is_empty() {
                        cue_bitmap = None;
                        if let Some(vp) = video_pass.as_mut() {
                            vp.clear_subtitle();
                        }
                    } else {
                        state.on_cue_text(None);
                        cue_bitmap = Some((w, h, rgba, true));
                    }
                    dirty = true;
                }
                Msg::AssReset => {
                    #[cfg(has_libass)]
                    if let Some(la) = libass.as_mut() {
                        la.clear_track();
                        la.reset_fonts();
                    }
                    #[cfg(has_libass)]
                    {
                        ass_is_external = false;
                    }
                    if let Some(vp) = video_pass.as_mut() {
                        vp.clear_subtitle();
                    }
                    dirty = true;
                }
                Msg::AssFont { name, data } => {
                    #[cfg(has_libass)]
                    if let Some(la) = libass.as_mut() {
                        la.add_font(&name, &data);
                    }
                    let _ = (name, data);
                    dirty = true;
                }
                Msg::AssHeader(header) => {
                    cue_bitmap = None;
                    state.on_cue_text(None);
                    #[cfg(has_libass)]
                    if let Some(la) = libass.as_mut() {
                        ass_is_external = false;
                        la.set_codec_private(&header);
                    }
                    let _ = header;
                    dirty = true;
                }
                Msg::AssChunk { start_ms, duration_ms, data } => {
                    #[cfg(has_libass)]
                    if let Some(la) = libass.as_mut() {
                        la.process_chunk(&data, start_ms, duration_ms);
                    }
                    let _ = (start_ms, duration_ms, data);
                    dirty = true;
                }
                Msg::AssFlush => {
                    #[cfg(has_libass)]
                    if let Some(la) = libass.as_mut() {
                        la.flush_events();
                    }
                    if let Some(vp) = video_pass.as_mut() {
                        vp.clear_subtitle();
                    }
                    dirty = true;
                }
                Msg::HosterLoaded { token, json, error } => {
                    state.on_hoster_loaded(&token, &json, &error);
                    dirty = true;
                }
                Msg::PlayerLevels { volume, brightness } => {
                    state.on_player_levels(volume, brightness);
                }
                Msg::VideoFrame => {
                    video_frame_pending = true;
                    dirty = true;
                }
                Msg::SurfaceDestroyed => {
                    if let Some(d) = db.as_ref() {
                        state.on_usage_pause_now(d);
                    }
                    if let Some(g) = gfx.as_mut() {
                        g.suspend();
                    }
                }
                Msg::Vsync(ns) => {
                    vsync_ns = Some(ns);
                    vsync_requested = false;
                    vsync_ok = true;
                }
                Msg::DisplayRate(hz) => {
                    // The next frame votes for it (a changed screen needs its vote again).
                    ui_hz = hz;
                    asked_hz = -1.0;
                    dirty = true;
                }
                Msg::Insets { top, bottom } => {
                    state.top_ins = top;
                    state.bot_ins = bottom;
                    dirty = true;
                }
                Msg::GestureInsets { left, right } => {
                    state.set_gesture_insets(left, right);
                }
                Msg::SystemLook { dark, lang } => {
                    state.on_system_look(dark, &lang);
                    dirty = true;
                }
                Msg::ReduceMotion(on) => {
                    state.set_system_reduced(on);
                    dirty = true;
                }
                Msg::Touch { kind, x, y } => {
                    if let Some(d) = db.as_ref() {
                        state.on_touch(kind, x, y, now_ms() as u64, d);
                        dirty = true;
                    }
                }
                Msg::TouchUp { x, y, vx, vy } => {
                    if let Some(d) = db.as_ref() {
                        state.on_touch_up_with_vel(x, y, vx, vy, now_ms() as u64, d);
                        dirty = true;
                    }
                }
                Msg::Pinch { phase, scale, fx, fy } => {
                    state.on_pinch(phase, scale, fx, fy);
                    dirty = true;
                }
                Msg::StopLibraryCheck => {
                    if let Some(d) = db.as_ref() {
                        state.stop_library_check(d);
                        dirty = true;
                    }
                }
                Msg::Back => {
                    if let Some(d) = db.as_ref() {
                        state.handle_back(d);
                        if state.reader.is_none() {
                            if let (Some(g), Some(pp)) = (gfx.as_ref().filter(|g| g.has_surface()), page_pass.as_mut()) {
                                pp.clear_all(g.gl());
                            }
                        }
                        dirty = true;
                    }
                }
                Msg::SourcesLoaded(json) => {
                    let list: Vec<SourceInfo> = serde_json::from_str(&json).unwrap_or_default();
                    state.on_sources_loaded(list);
                    if let Some(d) = db.as_ref() {
                        state.save_settings_if_changed(d);
                    }
                    dirty = true;
                }
                Msg::SourceFeedLoaded { source_id, page, items_json, has_next, error } => {
                    if let Some(d) = db.as_ref() {
                        let items: Vec<MangaItem> = serde_json::from_str(&items_json).unwrap_or_default();
                        let err = (!error.is_empty()).then_some(error);
                        state.on_source_feed_loaded(source_id, page, items, has_next, err, d);
                        dirty = true;
                    }
                }
                Msg::MangaDetailsLoaded { manga_json, error } => {
                    if let Some(d) = db.as_ref() {
                        let err = (!error.is_empty()).then_some(error);
                        if err.is_some() {
                            state.on_manga_details_loaded(MangaItem::default(), err, d);
                        } else if let Ok(m) = serde_json::from_str::<MangaItem>(&manga_json) {
                            state.on_manga_details_loaded(m, None, d);
                        }
                        dirty = true;
                    }
                }
                Msg::ChaptersLoaded { source_id, manga_url, chapters, error } => {
                    if let Some(d) = db.as_ref() {
                        let (n, list_gen) = (chapters.len(), state.list_generation());
                        let err = (!error.is_empty()).then_some(error);
                        state.on_chapters_loaded(source_id, &manga_url, chapters, err, now_ms(), d);
                        if perf.on() {
                            msg_note = format!("n={n} reload={}", (state.list_generation() != list_gen) as u8);
                        }
                        dirty = true;
                    }
                }
                Msg::PageListLoaded { source_id, chapter_url, pages_json, error } => {
                    if let Some(d) = db.as_ref() {
                        let pages: Vec<PageInfo> = serde_json::from_str(&pages_json).unwrap_or_default();
                        let err = (!error.is_empty()).then(|| {
                            if error == "Couldn't start loading this chapter" {
                                state.tr("Couldn't start loading this chapter").into()
                            } else {
                                error
                            }
                        });
                        state.on_page_list_loaded(source_id, &chapter_url, pages, err, now_ms(), d);
                        dirty = true;
                    }
                }
                Msg::PageProgress { page_key, page_index, percent } => {
                    state.on_page_progress(&page_key, page_index, percent);
                    dirty = true;
                }
                Msg::PageFailed { page_key, page_index, error } => {
                    let error = match error.as_str() {
                        "Couldn't start loading this page" => state.tr("Couldn't start loading this page").into(),
                        "Couldn't receive this page" => state.tr("Couldn't receive this page").into(),
                        "The image couldn't be decoded" => state.tr("The image couldn't be decoded").into(),
                        _ => if let Some(e) = error.strip_prefix("Couldn't open this page: ") {
                            manga_core::i18n::interpolate(state.tr("Couldn't open this page: {error}"), &[("error", e)])
                        } else {
                            error
                        },
                    };
                    state.on_page_failed(&page_key, page_index, error);
                    dirty = true;
                }
                Msg::PageSaved { place, error } => {
                    state.on_page_saved((!place.is_empty()).then_some(place.as_str()), (!error.is_empty()).then_some(error.as_str()));
                    dirty = true;
                }
                Msg::PageImageLoaded { page_key, page_index, w, h, rgba } => {
                    state.on_page_arrived(&page_key, page_index);
                    if let (Some(g), Some(pp)) = (gfx.as_ref().filter(|g| g.has_surface()), page_pass.as_mut()) {
                        pp.set_reader_page(state.reader.as_ref().map(|r| r.page_key(r.current_page)));
                        pp.upload_rgba(g.gl(), page_key.clone(), w, h, &rgba);
                    }
                    // Missing uploads recover through the reader's rate-limited reconciliation.
                    let cur_pg = state.reader.as_ref().map(|r| r.current_page as i32).unwrap_or(0);
                    if let Some(d) = db.as_ref() {
                        // Records the size; may switch a long-strip manga to webtoon mode.
                        state.on_page_size(&page_key, page_index, w, h, d);
                    }
                    if state.settings.npu_upscale && w > 0 && h > 0 && w.max(h) < 2600 && !state.reader_chapter_presharpened() {
                        let prio = (page_index - cur_pg).abs() <= 2;
                        enqueue_upscale(
                            UpscaleJob::Page {
                                page_key,
                                page_index,
                                w,
                                h,
                                rgba,
                                use_realesrgan: state.settings.npu_model_realesrgan,
                            },
                            prio,
                        );
                    }
                    dirty = true;
                }
                Msg::CoverLoaded { cover_key, w, h, rgba } => {
                    // The picture was already made square on the cover pool's thread; it waits
                    // here and goes to the graphics store a few at a time (see below), so a burst
                    // of covers never lands in one frame.
                    pending_covers.push_back((cover_key, w, h, rgba));
                    dirty = true;
                }
                Msg::RepoMetaLoaded { url, json } => {
                    if let Some(d) = db.as_ref() {
                        state.on_repo_meta(&url, &json, d);
                    }
                }
                Msg::RepoIndexLoaded { repo_url, json, error } => {
                    if error == manga_core::ui::REPO_INCOMPATIBLE_MARKER {
                        state.on_repo_incompatible(&repo_url, db.as_ref());
                    } else if !error.is_empty() {
                        state.on_setup_repo_loaded(&repo_url, Some(error.clone()));
                        state.toast(manga_core::i18n::interpolate(state.tr("Repo error: {error}"), &[("error", &error)]));
                    } else {
                        let mut list: Vec<RepoExtension> = match serde_json::from_str(&json) {
                            Ok(list) => list,
                            Err(e) => {
                                state.on_setup_repo_loaded(&repo_url, Some(e.to_string()));
                                state.toast(manga_core::i18n::interpolate(state.tr("Repo error: {error}"), &[("error", &e.to_string())]));
                                dirty = true;
                                continue;
                            }
                        };
                        if let Some(d) = db.as_ref() {
                            state.on_repo_list_loaded(&repo_url, list, d, AppState::repo_now());
                        } else {
                            let key = repo_url.trim().trim_end_matches('/').to_string();
                            for e in &mut list {
                                e.repo_url = key.clone();
                            }
                            state.merge_repo_extensions(list);
                        }
                        if let Some(d) = db.as_ref() {
                            state.remember_repo_sides(d);
                            state.save_settings_if_changed(d);
                        }
                        state.on_setup_repo_loaded(&repo_url, None);
                    }
                    dirty = true;
                }
                Msg::Keyboard(h) => {
                    state.set_keyboard_height(h);
                    dirty = true;
                }
                Msg::PromptText(text) => state.on_prompt_text(text),
                Msg::PromptDone => {
                    if let Some(d) = db.as_ref() {
                        state.prompt_confirm(d);
                        dirty = true;
                    }
                }
                Msg::InlineSearchChanged(text) => {
                    state.on_inline_search_changed(text);
                    dirty = true;
                }
                Msg::InlineSearchSubmit(text) => {
                    state.on_inline_search_submit(text);
                    dirty = true;
                }
                Msg::SourceFiltersLoaded { source_id, json } => {
                    state.on_source_filters_loaded(source_id, &json);
                    dirty = true;
                }
                Msg::ExtensionInstalled { pkg, ok, msg } => {
                    state.on_extension_installed(&pkg, ok, &msg);
                    dirty = true;
                }
                Msg::InstalledVersions { json } => {
                    let map: std::collections::HashMap<String, i64> = serde_json::from_str(&json).unwrap_or_default();
                    state.on_installed_versions(map);
                    dirty = true;
                }
                Msg::ExtensionRemoved { pkg, ok, msg } => {
                    state.on_extension_removed(&pkg, ok, &msg);
                    dirty = true;
                }
                Msg::GlobalSearchLoaded { source_id, query, items_json, error } => {
                    let items: Vec<MangaItem> = serde_json::from_str(&items_json).unwrap_or_default();
                    state.on_global_search_loaded(source_id, &query, items, error);
                    dirty = true;
                }
                Msg::RestoreBackup { path, to_private } => {
                    if let Some(d) = db.as_mut() {
                        // A private backup goes behind the lock whichever library was picked.
                        state.on_backup_picked(d, Path::new(&path), false, to_private);
                        dirty = true;
                    }
                }
                Msg::CreateBackup { path, is_private } => {
                    if let Some(d) = db.as_ref() {
                        if is_private && !state.private_unlocked {
                            state.request_private_unlock(PendingPrivateAction::CreateBackup(path));
                        } else {
                            run_create_backup(&mut state, d, activity.as_ref(), &path, is_private);
                        }
                        dirty = true;
                    }
                }
                Msg::PrivateCapabilities { can_bio, has_bio } => {
                    state.private_can_bio = can_bio;
                    state.private_has_bio = has_bio;
                    dirty = true;
                }
                Msg::PrivateBioResult { kind, key32, err } => {
                    if let Some(d) = db.as_mut() {
                        state.on_private_bio_result(kind, key32, err, d);
                        run_pending_private_backup_io(&mut state, d, activity.as_ref());
                        dirty = true;
                    }
                }
                Msg::LockPrivateLibrary => {
                    if let Some(d) = db.as_ref() {
                        state.lock_private_library(d);
                        state.close_lan_qr_if_listening(d);
                        if let (Some(g), Some(pp)) = (gfx.as_ref().filter(|g| g.has_surface()), page_pass.as_mut()) {
                            if state.reader.is_none() {
                                pp.clear_all(g.gl());
                            }
                        }
                        dirty = true;
                    }
                }
                Msg::LocalDirPicked(path) => {
                    if let Some(d) = db.as_ref() {
                        state.set_local_dir(path, d);
                        dirty = true;
                    }
                }
                Msg::AutoBackupFolderPicked(folder) => {
                    if let Some(d) = db.as_ref() {
                        state.on_auto_backup_folder(folder, d);
                        dirty = true;
                    }
                }
                Msg::ChapterDownloadProgress { chapter_id, done, total } => {
                    // Only a change of what is shown (the percent a row has) draws a frame.
                    if state.on_chapter_download_progress(chapter_id, done, total) {
                        dirty = true;
                    }
                }
                Msg::ChapterDownloadDone { chapter_id, local_dir, error } => {
                    if let Some(d) = db.as_ref() {
                        let err = (!error.is_empty()).then_some(error);
                        state.on_chapter_download_done(chapter_id, local_dir, err, d);
                        dirty = true;
                    }
                }
                Msg::AddonNews { kind, addon, a, b, text } => {
                    use manga_core::addons::Addon;
                    if let Some(addon) = Addon::from_code(&addon) {
                        match kind {
                            0 => {
                                state.on_addon_progress(addon, a.max(0) as u64, b.max(0) as u64);
                            }
                            1 => state.on_addon_failed(addon, text),
                            2 => state.on_addon_cancelled(addon),
                            3 => state.on_addon_done(addon),
                            4 => state.on_addon_deleted(addon),
                            5 => state.on_addon_disk(addon, a.max(0) as u64),
                            // The size of the file a download would fetch (the pinned release value).
                            7 => state.on_addon_size(addon, a.max(0) as u64),
                            // A page's key, the first time the add-on was fetched from it: "page|key".
                            8 => {
                                if let (Some(d), Some((src, key))) = (db.as_ref(), text.split_once('|')) {
                                    state.on_addon_source_key(src, key, d);
                                }
                            }
                            // The source's list was read: is there a later add-on? (JSON), no check made, or updated ("restart" or "").
                            9 => state.on_torrentio_update_checked(&text),
                            10 => state.on_torrentio_update_skipped(),
                            11 => state.on_torrentio_updated(&text),
                            // Found on the phone at start: its sources join Browse, no "ready" message.
                            6 if addon == Addon::Torrentio => state.on_torrentio_present(true),
                            _ => {}
                        }
                    }
                    dirty = true;
                }
                Msg::AppUpdateNews { kind, flag, a, b, text } => {
                    match kind {
                        0 => {
                            if let Some(d) = db.as_ref() {
                                let res = if a == 1 {
                                    Ok(None)
                                } else if a == 0 {
                                    manga_core::app_update::parse_release_json(
                                        &text,
                                        state.settings.app_update_prerelease,
                                        manga_core::app_update::UpdateTarget::AndroidArm64,
                                    )
                                } else {
                                    Err(text)
                                };
                                state.on_app_update_checked(flag, AppState::repo_now(), res, d);
                            }
                        }
                        1 => state.on_app_update_progress(a.max(0) as u64, b.max(0) as u64),
                        2 => state.on_app_update_installing(),
                        3 => state.on_app_update_ready(flag, text),
                        4 => state.on_app_update_cancelled(),
                        5 => state.on_app_update_failed(text),
                        _ => {}
                    }
                    dirty = true;
                }
                Msg::PackFiles(spec) => {
                    state.addons.pack_parts = manga_core::addons::pack_parts_from_spec(&spec);
                    dirty = true;
                }
                Msg::InitNpu { native_lib_dir, npu_lib_dir, cache_dir, status, ready, chip } => {
                    state.addons.qualcomm_chip = chip;
                    // Translation shares the sharpener's copy of Qualcomm's runtime.
                    #[cfg(feature = "translate")]
                    holo_translate::model::tflite::use_neural_unit(
                        std::path::PathBuf::from(&npu_lib_dir),
                        std::path::Path::new(&cache_dir).join("translate"),
                    );
                    // A reload only happens when the paths changed, and on the upscale thread.
                    if upscale::init_paths(native_lib_dir, npu_lib_dir, cache_dir) {
                        enqueue_upscale(UpscaleJob::Reload, true);
                    }
                    state.npu_status_text = status;
                    state.npu_ready = ready;
                    dirty = true;
                }
                Msg::NpuStatus { status, ready } => {
                    state.npu_installing = false;
                    state.npu_ready = ready;
                    state.npu_status_text = status;
                    if ready {
                        enqueue_upscale(UpscaleJob::Reload, true);
                    }
                    dirty = true;
                }
                Msg::ChapterSharpened { chapter_id, pages, error } => {
                    state.on_chapter_sharpened(chapter_id, pages, error);
                    dirty = true;
                }
                Msg::ChapterTranslateProgress { chapter_id, done, total } => {
                    state.on_chapter_translate_progress(chapter_id, done, total);
                    dirty = true;
                }
                Msg::ChapterTranslated { chapter_id, error, translated } => {
                    if let Some(d) = db.as_ref() {
                        state.on_chapter_translated(chapter_id, error, translated, d);
                    }
                    dirty = true;
                }
                Msg::ChapterTranslateLog { chapter_id, line } => {
                    if let Some(d) = db.as_ref() {
                        state.on_chapter_translate_log(chapter_id, line, d);
                    }
                    dirty = true;
                }
                Msg::TranslateModels { models } => {
                    state.on_translate_models(models);
                    dirty = true;
                }
                Msg::TranslateChecked { ok, message } => {
                    if let Some(d) = db.as_ref() {
                        state.on_translate_checked(ok, message, d);
                    }
                    dirty = true;
                }
                #[cfg(feature = "translate")]
                Msg::TranslatePack { installed, key_set } => {
                    state.on_translate_pack(installed, key_set);
                    dirty = true;
                }
                Msg::PageUpscaled { page_key, page_index, w, h, rgba } => {
                    let still_wanted = state.settings.npu_upscale
                        && state
                            .reader
                            .as_ref()
                            .is_some_and(|r| r.wants_page_key(&page_key));
                    if still_wanted {
                        if let (Some(g), Some(pp)) = (gfx.as_ref().filter(|g| g.has_surface()), page_pass.as_mut()) {
                            pp.set_reader_page(state.reader.as_ref().map(|r| r.page_key(r.current_page)));
                            pp.upload_rgba(g.gl(), page_key.clone(), w, h, &rgba);
                        }
                        if let Some(r) = state.reader.as_mut() {
                            r.record_page_size(&page_key, page_index as usize, w, h);
                        }
                        dirty = true;
                    }
                }
                Msg::Toast(msg) => {
                    let msg = if msg == "Anime4K does not work on this phone; playing without it" {
                        state.tr("Anime4K does not work on this phone; playing without it").into()
                    } else if msg == "Smooth motion does not work on this phone; playing without it" {
                        state.tr("Smooth motion does not work on this phone; playing without it").into()
                    } else if let Some(kind) = msg.strip_suffix(" does not work on this phone; playing without it") {
                        manga_core::i18n::interpolate(state.tr("{name} does not work on this phone; playing without it"), &[("name", kind)])
                    } else {
                        msg
                    };
                    state.toast(msg);
                    dirty = true;
                }
                Msg::CheckSaved(saved) => {
                    if let Some(d) = db.as_ref() {
                        state.on_check_saved(saved, d);
                        dirty = true;
                    }
                }
                Msg::LibraryRead(read) => {
                    state.on_library_read(read);
                    dirty = true;
                }
            }
            perf.msg(kind, msg_t, || std::mem::take(&mut msg_note));
        }

        if let Some(until) = state.toast_until {
            if std::time::Instant::now() >= until {
                state.toast_until = None;
                state.toast_msg.clear();
                dirty = true;
            }
        }

        // A password answered in the app's own box goes to the private library.
        if let Some((kind, p1, p2)) = state.private_submit.take()
            && let Some(d) = db.as_mut()
        {
            state.on_private_password_submit(kind, p1, p2, d);
            run_pending_private_backup_io(&mut state, d, activity.as_ref());
            dirty = true;
        }

        perf.phase(perf::Phase::Msgs);
        if let Some(act) = activity.as_ref().filter(|_| sent_language != state.ui_language()) {
            if send_ui_messages(act, state.ui_language()) {
                sent_language = state.ui_language().to_owned();
            }
        }
        // Dispatch outbound commands (handle LOCAL_SOURCE_ID directly in Rust; Mihon sources via JNI!)
        flush_cmds(&mut state, activity.as_ref());
        perf.phase(perf::Phase::Cmds);

        // Covers go into the graphics store within a small budget per frame (the rest next frame).
        if !pending_covers.is_empty() {
            manga_core::budget::drain_within(&mut pending_covers, COVER_BUDGET, |(cover_key, w, h, rgba)| {
                let ok = w > 0 && h > 0;
                match (ok, gfx.as_ref().filter(|g| g.has_surface()), renderer.as_mut()) {
                    (true, Some(g), Some(rend)) => {
                        manga_ui::covers::deliver_cover(g.gl(), rend, &mut state, &cover_key, w, h, &rgba, true);
                    }
                    _ => state.on_cover_result(&cover_key, ok),
                }
            });
            if !pending_covers.is_empty() {
                dirty = true;
            }
        }
        perf.phase(perf::Phase::Covers);
        state.page_change_seen();
        let mut glide_vsync = None;
        if state.needs_scroll_frame() {
            if let Some(ns) = vsync_ns.take() {
                glide_vsync = Some(ns);
                state.step_frame(ns);
                WANT_VSYNC.store(state.needs_scroll_frame(), std::sync::atomic::Ordering::Relaxed);
                dirty = true;
            } else if !vsync_ok {
                state.step_scroll_locked(clock.elapsed().as_nanos() as i64);
                dirty = true;
            }
        } else {
            state.frame_clock.note_idle();
        }
        perf.phase(perf::Phase::Step);
        let mut drew = false;

        if dirty {
            let mut want_more = false;
            let mut smooth_moving = false;
            if let (Some(g), Some(rend), Some(pp)) = (
                gfx.as_ref().filter(|g| g.has_surface()),
                renderer.as_mut(),
                page_pass.as_mut(),
            ) {
                let (w, h) = g.size();
                // The whole screen's width; the page beside the side rail is laid out in what it leaves.
                if state.window_width != w.max(1) as f32 {
                    state.set_window_width(w.max(1) as f32);
                }
                state.fit_frame();
                state.height = h.max(1) as f32;
                if state.screen != Screen::Player && asked_hz != ui_hz {
                    // Everything but a video asks for the screen's top rate, so an adaptive screen
                    // never slows down during a glide. (Needs a frame only when one is drawn.)
                    asked_hz = ui_hz;
                    g.set_frame_rate_with(ui_hz, 0);
                }
                if state.screen == Screen::Player {
                    if video_frame_pending {
                        video_frame_pending = false;
                        update_video_texture(activity.as_ref(), &mut st_array, &mut st_matrix);
                        #[cfg(feature = "video-upscale")]
                        {
                            upscale_frame = true;
                            smooth_frame = true;
                        }
                    }
                    use glow::HasContext;
                    unsafe {
                        g.gl().viewport(0, 0, w, h);
                        g.gl().clear_color(0.0, 0.0, 0.0, 1.0);
                        g.gl().clear(glow::COLOR_BUFFER_BIT);
                    }
                    if let Some(vp) = video_pass.as_mut()
                        && let Some(p) = state.player.as_ref()
                        && p.video_w > 0
                        && p.current.is_some()
                    {
                        let rect = draw_ui::video_rect(state.width, state.height, p.video_w, p.video_h);
                        let screen = (w.max(1) as u32, h.max(1) as u32);
                        #[cfg(feature = "av1")]
                        if av1_frame_pending {
                            av1_frame_pending = false;
                            if let Some(frame) = av1_bridge().pending_gl.lock().unwrap().take()
                                && let Some((y, u, v, ys, uvs)) = frame.planes()
                            {
                                vp.upload_yuv_planes(
                                    g.gl(),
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
                            }
                        }
                        #[allow(unused_mut)]
                        let mut drawn = false;
                        #[cfg(feature = "video-upscale")]
                        {
                            let worth = !(av1_mode && vp.has_yuv()) && AppState::anime4k_worth_it(p.video_h, rect.3);
                            let use_smooth = state.settings.player_smooth > 0 && !smooth_failed && !(av1_mode && vp.has_yuv());
                            let use_a4k = state.settings.player_upscaler == "anime4k" && !anime4k_failed && worth && !use_smooth;
                            use holo_video_gl::spatial::{Spatial, SpatialKind};
                            let want_spatial = match state.settings.player_upscaler.as_str() {
                                "gsr" => Some(SpatialKind::Gsr),
                                "fsr" => Some(SpatialKind::Fsr),
                                "nis" => Some(SpatialKind::Nis),
                                _ => None,
                            }
                            .filter(|k| worth && !use_smooth && !spatial_failed.contains(k));
                            if spatial.as_ref().map(|s| s.kind()) != want_spatial {
                                if let Some(old) = spatial.take() {
                                    old.delete(g.gl());
                                }
                                if let Some(kind) = want_spatial {
                                    match Spatial::new(g.gl(), kind) {
                                        Ok(s) => spatial = Some(s),
                                        Err(e) => {
                                            log::warn!("{} unavailable: {e}", kind.name());
                                            spatial_failed.push(kind);
                                            send(Msg::Toast(format!("{} does not work on this phone; playing without it", kind.name())));
                                        }
                                    }
                                }
                            }
                            if use_a4k && anime4k.is_none() {
                                match holo_video_gl::anime4k::Anime4k::new(g.gl()) {
                                    Ok(a) => anime4k = Some(a),
                                    Err(e) => {
                                        log::warn!("Anime4K unavailable: {e}");
                                        anime4k_failed = true;
                                        send(Msg::Toast("Anime4K does not work on this phone; playing without it".into()));
                                    }
                                }
                            }
                            if use_smooth && smooth.is_none() {
                                match holo_video_gl::smooth::Smooth::new(g.gl()) {
                                    Ok(s) => smooth = Some(s),
                                    Err(e) => {
                                        log::warn!("smooth motion unavailable: {e}");
                                        smooth_failed = true;
                                        send(Msg::Toast("Smooth motion does not work on this phone; playing without it".into()));
                                    }
                                }
                            }
                            if !use_smooth && let Some(old) = smooth.take() {
                                old.delete(g.gl());
                            }
                            if let Some(sm) = smooth.as_mut() {
                                sm.rate = state.settings.player_smooth;
                                let fps = f32::from_bits(VIDEO_FPS.load(std::sync::atomic::Ordering::Relaxed));
                                sm.given_fps = (fps > 1.0).then_some(fps as f64);
                                let now = clock.elapsed().as_secs_f64() * 1000.0;
                                // Leftover work from the last frame first, then the new frame.
                                sm.advance(g.gl(), now);
                                if smooth_frame {
                                    smooth_frame = false;
                                    let src = holo_video_gl::anime4k::Source::Oes(vp.oes_texture(), &st_matrix);
                                    match sm.push(g.gl(), src, p.video_w as u32, p.video_h as u32, now) {
                                        Ok(()) => smooth_stats.3 += sm.last_cost_ms,
                                        Err(e) => log::warn!("smooth motion frame skipped: {e}"),
                                    }
                                }
                                if sm.has_output() {
                                    sm.draw(g.gl(), rect, screen, now);
                                    drawn = true;
                                    smooth_stats.4 += 1;
                                    if now - smooth_stats.5 >= 5000.0 {
                                        let [n, r, c] = sm.take_counts();
                                        let (_, _, _, ms, d, since) = smooth_stats;
                                        let frames = (n + r + c).max(1);
                                        log::info!(
                                            "smooth: {n} new, {r} repeats, {c} cuts, {:.1} ms a frame, {:.0} pictures a second",
                                            ms / frames as f32,
                                            d as f64 * 1000.0 / (now - since)
                                        );
                                        smooth_stats = (0, 0, 0, 0.0, 0, now);
                                    }
                                }
                                smooth_moving = sm.moving(now);
                            }
                            let want_hz = smooth.as_ref().map_or(0.0, |sm| sm.wanted_refresh());
                            if want_hz != asked_hz {
                                asked_hz = want_hz;
                                let ok = g.set_frame_rate(want_hz);
                                log::info!("smooth: asked the screen for {want_hz} Hz ({})", if ok { "accepted" } else { "not supported" });
                            }
                            if let Some(sp) = spatial.as_mut() {
                                if upscale_frame || !sp.has_output() || !sp.made_for(rect) {
                                    upscale_frame = false;
                                    if let Err(e) = sp.process_oes(g.gl(), vp.oes_texture(), &st_matrix, p.video_w as u32, p.video_h as u32, rect) {
                                        log::warn!("{} frame skipped: {e}", sp.kind().name());
                                    }
                                }
                                if sp.has_output() {
                                    sp.draw(g.gl(), rect, screen);
                                    drawn = true;
                                }
                            }
                            if let Some(a) = anime4k.as_mut() {
                                if use_a4k {
                                    if upscale_frame || !a.has_output() {
                                        upscale_frame = false;
                                        if let Err(e) = a.process_oes(g.gl(), vp.oes_texture(), &st_matrix, p.video_w as u32, p.video_h as u32) {
                                            log::warn!("Anime4K frame skipped: {e}");
                                        }
                                    }
                                    if a.has_output() {
                                        a.draw(g.gl(), rect, screen);
                                        drawn = true;
                                    }
                                } else if a.has_output() {
                                    a.clear(g.gl());
                                }
                            }
                        }
                        if drawn {
                        } else if av1_mode && vp.has_yuv() {
                            vp.draw_yuv(g.gl(), rect, screen);
                        } else {
                            vp.draw_video(g.gl(), rect, screen, &st_matrix);
                        }
                        // Subtitles over the picture.
                        if sub_doc.as_ref().map(|(g, _)| *g) != Some(p.sub_gen) {
                            vp.clear_subtitle();
                            new_sub_doc = true;
                            #[cfg(has_libass)]
                            {
                                let is_ext_ass = p.sub_track.is_some()
                                    && p.sub_text.as_deref().is_some_and(|t| {
                                        t.contains("[Script Info]") || t.contains("[V4+ Styles]")
                                    });
                                if is_ext_ass {
                                    if let (Some(la), Some(t)) = (libass.as_mut(), p.sub_text.as_deref()) {
                                        la.set_memory_script(t.as_bytes());
                                        ass_is_external = true;
                                    }
                                } else if ass_is_external {
                                    if let Some(la) = libass.as_mut() {
                                        la.clear_track();
                                    }
                                    ass_is_external = false;
                                }
                            }
                            sub_doc = Some((p.sub_gen, match p.sub_text.as_deref() {
                                Some(t) => holo_media::ass::SubtitleDoc::parse_auto(t),
                                None => holo_media::ass::SubtitleDoc::default(),
                            }));
                        }
                        if sub_anchor.0 != p.position_ms {
                            sub_anchor = (p.position_ms, std::time::Instant::now());
                        }
                        let live = if p.playing && !p.buffering {
                            p.position_ms + (sub_anchor.1.elapsed().as_millis() as f32 * p.speed) as i64
                        } else {
                            p.position_ms
                        };
                        #[cfg(has_libass)]
                        let use_libass = libass.as_ref().is_some_and(|la| la.has_track())
                            && ((p.file_sub.is_some() && !ass_is_external && p.sub_track.is_none())
                                || (p.sub_track.is_some() && ass_is_external));
                        #[cfg(not(has_libass))]
                        let use_libass = false;

                        if let Some((bw, bh, ref rgba, ref mut upload)) = cue_bitmap {
                            if *upload {
                                vp.upload_subtitle(g.gl(), bw, bh, rgba);
                                *upload = false;
                            }
                            vp.draw_subtitle(g.gl(), rect, screen);
                        } else if use_libass {
                            #[cfg(has_libass)]
                            if let Some(la) = libass.as_mut() {
                                if let Some((sw, sh, rgba, changed)) =
                                    la.render(live, rect.2.max(1.0) as u32, rect.3.max(1.0) as u32)
                                    && changed
                                {
                                    if sw == 0 {
                                        vp.clear_subtitle();
                                    } else {
                                        vp.upload_subtitle(g.gl(), sw, sh, rgba);
                                    }
                                }
                                vp.draw_subtitle(g.gl(), rect, screen);
                            }
                        } else if p.sub_text.is_some()
                            && let Some((_, doc)) = sub_doc.as_ref()
                        {
                            let comp = ass_comp.get_or_insert_with(holo_media::ass_render::AssCompositor::new);
                            if let Some((sw, sh, rgba, changed)) =
                                sub_draw::render(comp, doc, new_sub_doc, live, rect.2.max(1.0) as u32, rect.3.max(1.0) as u32)
                                && changed
                            {
                                if sw == 0 {
                                    vp.clear_subtitle();
                                } else {
                                    vp.upload_subtitle(g.gl(), sw, sh, rgba);
                                }
                            }
                            new_sub_doc = false;
                            // Lifted above the bottom bar while the controls show, so the seek bar never covers it.
                            let lift = state.player_subtitle_lift(rect.1 + rect.3);
                            vp.draw_subtitle(g.gl(), (rect.0, rect.1 - lift, rect.2, rect.3), screen);
                        }
                    }
                }
                perf.phase(perf::Phase::Step);
                draw_ui::draw_app(g.gl(), rend, pp, &mut batch, &mut state);
                perf.phase(perf::Phase::Draw);
                // Keep Choreographer armed before swap blocks on vsync so the first animation frame
                // never stalls an extra refresh waiting for the loop to restart.
                let moving_now = state.needs_scroll_frame();
                WANT_VSYNC.store(moving_now, std::sync::atomic::Ordering::Relaxed);
                if moving_now && !vsync_requested {
                    if let Some(a) = activity.as_ref() {
                        vsync_requested = request_vsync(a);
                    }
                }
                let _ = g.swap();
                perf.phase(perf::Phase::Swap);
                drew = true;
                want_more = rend.wants_redraw() || smooth_moving || (moving_now && !vsync_ok);
            }
            if let Some(d) = db.as_ref() {
                state.flush_reader_progress(now_ms(), d);
            }
            // Dispatch any cover / reader page fetches queued during draw_app immediately!
            flush_cmds(&mut state, activity.as_ref());
            perf.phase(perf::Phase::Cmds);
            dirty = want_more;
        }
        if perf.on() {
            let period = if ui_hz > 1.0 { (1e9 / ui_hz as f64) as i64 } else { 16_666_667 };
            perf.end(drew, glide_vsync, period, state.lib_sync.is_some());
        }
    }
}

/// How long one frame may spend putting arrived covers into the graphics store.
const COVER_BUDGET: Duration = Duration::from_micros(4000);

fn flush_cmds(state: &mut AppState, activity: Option<&Global<JObject<'static>>>) {
    state.sync_prompt();
    state.note_bars();
    state.note_search_ink();
    state.refresh_secure_screen();
    if state.cmds.is_empty() {
        return;
    }
    let cmds: Vec<AppCmd> = state.cmds.drain(..).collect();
    for cmd in cmds {
        let Some(cmd) = check_writer::take(cmd) else { continue };
        if handle_local_cmd(&cmd, state) {
            continue;
        }
        if HEADLESS.load(std::sync::atomic::Ordering::Relaxed) && !cmd.needed_in_background() {
            if let Some(failure) = page_command_failure(&cmd) { send(failure); }
            continue;
        }
        if let Some(act) = activity {
            dispatch_jni_cmd(act, cmd);
        } else if let Some(failure) = page_command_failure(&cmd) {
            send(failure);
        }
    }
}

/// Executes Local Source (`source_id == 0`) commands directly in Rust on a background thread.
fn handle_local_cmd(cmd: &AppCmd, state: &AppState) -> bool {
    if translate::handle(cmd, state) {
        return true;
    }
    if tracking::handle(cmd) || sync::handle(cmd) {
        return true;
    }
    match cmd {
        AppCmd::FetchSourceFeed { source_id, query, .. } if *source_id == LOCAL_SOURCE_ID => {
            let root = PathBuf::from(&state.settings.local_dir);
            let q = query.trim().to_ascii_lowercase();
            thread::spawn(move || {
                let mut items = local::scan_local_manga(&root);
                if !q.is_empty() {
                    items.retain(|m| m.title.to_ascii_lowercase().contains(&q));
                }
                let json = serde_json::to_string(&items).unwrap_or_else(|_| "[]".into());
                send(Msg::SourceFeedLoaded {
                    source_id: LOCAL_SOURCE_ID,
                    page: 1,
                    items_json: json,
                    has_next: false,
                    error: String::new(),
                });
            });
            true
        }
        AppCmd::FetchMangaDetails { source_id, .. } if *source_id == LOCAL_SOURCE_ID => true,
        AppCmd::FetchChapters { source_id, manga_url, .. } if *source_id == LOCAL_SOURCE_ID => {
            let url = manga_url.clone();
            thread::spawn(move || {
                let chapters = local::scan_local_chapters(Path::new(&url));
                send(Msg::ChaptersLoaded { source_id: LOCAL_SOURCE_ID, manga_url: url, chapters, error: String::new() });
            });
            true
        }
        AppCmd::FetchPageList { source_id, chapter_url } if *source_id == LOCAL_SOURCE_ID => {
            let url = chapter_url.clone();
            thread::spawn(move || {
                let pages = local::list_local_pages(Path::new(&url));
                let json = serde_json::to_string(&pages).unwrap_or_else(|_| "[]".into());
                send(Msg::PageListLoaded {
                    source_id: LOCAL_SOURCE_ID,
                    chapter_url: url,
                    pages_json: json,
                    error: String::new(),
                });
            });
            true
        }
        AppCmd::LoadDownloadedEpisode { path } => {
            let dir = path.clone();
            thread::spawn(move || {
                let (json, error) = match std::fs::read_to_string(Path::new(&dir).join("episode.json")) {
                    Ok(desc) => match manga_core::player::downloaded_servers_json(&dir, &desc) {
                        Some(j) => (j, String::new()),
                        None => ("[]".to_string(), "The download is damaged; delete it and download again".to_string()),
                    },
                    Err(_) => ("[]".to_string(), "The downloaded file is missing; delete it and download again".to_string()),
                };
                send(Msg::VideosLoaded { json, error });
            });
            true
        }
        AppCmd::FetchSubtitle { url, .. } if url.starts_with("file://") => {
            let u = url.clone();
            thread::spawn(move || {
                let (text, error) = match std::fs::read(u.trim_start_matches("file://")) {
                    Ok(b) => (String::from_utf8_lossy(&b).into_owned(), String::new()),
                    Err(e) => (String::new(), e.to_string()),
                };
                send(Msg::SubtitleLoaded { url: u, text, error });
            });
            true
        }
        AppCmd::FetchPageImage { source_id, page_key, page_index, image_url, .. }
            if *source_id == LOCAL_SOURCE_ID || image_url.starts_with("file://") =>
        {
            let key = page_key.clone();
            let idx = *page_index;
            let uri = image_url.clone();
            thread::spawn(move || match local::decode_local_image(&uri, 2400) {
                Ok((w, h, rgba)) => send(Msg::PageImageLoaded { page_key: key, page_index: idx, w, h, rgba }),
                Err(e) => send(Msg::PageFailed { page_key: key, page_index: idx, error: format!("Couldn't open this page: {e}") }),
            });
            true
        }
        AppCmd::SharpenChapter { chapter_id, downloaded_path, realesrgan } => {
            enqueue_upscale(
                UpscaleJob::Chapter { chapter_id: *chapter_id, dir: downloaded_path.clone(), realesrgan: *realesrgan },
                false,
            );
            true
        }
        AppCmd::LoadDownloadedPages { source_id, chapter_url, downloaded_path, translated } => {
            let sid = *source_id;
            let url = chapter_url.clone();
            let dl = if *translated {
                #[cfg(feature = "translate")]
                {
                    holo_translate::chapter::translated_dir(Path::new(downloaded_path)).to_string_lossy().into_owned()
                }
                #[cfg(not(feature = "translate"))]
                {
                    downloaded_path.clone()
                }
            } else {
                downloaded_path.clone()
            };
            thread::spawn(move || {
                let pages = local::list_local_pages(Path::new(&dl));
                let json = serde_json::to_string(&pages).unwrap_or_else(|_| "[]".into());
                send(Msg::PageListLoaded {
                    source_id: sid,
                    chapter_url: url,
                    pages_json: json,
                    error: String::new(),
                });
            });
            true
        }
        AppCmd::DeleteDownloadedChapter { downloaded_path } => {
            let dl = downloaded_path.clone();
            thread::spawn(move || {
                let _ = std::fs::remove_dir_all(Path::new(&dl));
            });
            true
        }
        AppCmd::FetchCoverImage { source_id, cover_key, url } if *source_id == LOCAL_SOURCE_ID => {
            let key = cover_key.clone();
            let uri = url.clone();
            thread::spawn(move || match local::decode_local_image(&uri, 360) {
                Ok((w, h, rgba)) => send(Msg::CoverLoaded { cover_key: key, w, h, rgba }),
                Err(_) => send(Msg::CoverLoaded { cover_key: key, w: 0, h: 0, rgba: Vec::new() }),
            });
            true
        }
        _ => false,
    }
}

/// True while the drawing thread wants a frame time for every refresh (something glides).
static WANT_VSYNC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Asks the activity for the next refresh's frame time (it answers with `Msg::Vsync`).
fn request_vsync(activity: &Global<JObject<'static>>) -> bool {
    let Some(vm) = JVM.get() else { return false };
    vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        env.call_method(activity.as_obj(), jni_str!("onRequestVsync"), jni_sig!("()V"), &[])?;
        Ok(())
    })
    .is_ok()
}

fn send_ui_messages(activity: &Global<JObject<'static>>, lang: &str) -> bool {
    let Some(vm) = JVM.get() else { return false };
    vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let json = env.new_string(manga_core::i18n::native_messages(lang))?;
        env.call_method(activity.as_obj(), jni_str!("onUiMessages"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&json)])?;
        Ok(())
    }).is_ok()
}

fn page_command_failure(cmd: &AppCmd) -> Option<Msg> {
    match cmd {
        AppCmd::FetchPageImage { page_key, page_index, .. } => Some(Msg::PageFailed {
            page_key: page_key.clone(), page_index: *page_index,
            error: "Couldn't start loading this page".into(),
        }),
        AppCmd::FetchPageList { source_id, chapter_url } => Some(Msg::PageListLoaded {
            source_id: *source_id, chapter_url: chapter_url.clone(), pages_json: "[]".into(),
            error: "Couldn't start loading this chapter".into(),
        }),
        AppCmd::SavePageImage { .. } => Some(Msg::PageSaved {
            place: String::new(),
            error: "Couldn't save page".into(),
        }),
        _ => None,
    }
}

fn dispatch_jni_cmd(activity: &Global<JObject<'static>>, cmd: AppCmd) {
    let failure = page_command_failure(&cmd);
    let Some(vm) = JVM.get() else {
        if let Some(failure) = failure { send(failure); }
        return;
    };
    let result = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let obj = activity.as_obj();
        match cmd {
            // Run by the check writer's thread (taken in `flush_cmds`), never sent to Kotlin.
            AppCmd::SaveCheckAnswer(_) | AppCmd::ReadLibrary(_) => {}
            AppCmd::ReloadExtensions => {
                env.call_method(obj, jni_str!("onReloadExtensions"), jni_sig!("()V"), &[])?;
            }
            AppCmd::FetchVideos { source_id, episode_url } => {
                let ju = env.new_string(&episode_url)?;
                env.call_method(obj, jni_str!("onFetchVideos"), jni_sig!("(JLjava/lang/String;)V"), &[JValue::Long(source_id), JValue::Object(&ju)])?;
            }
            AppCmd::LoadHoster { token } => {
                let jt = env.new_string(&token)?;
                env.call_method(obj, jni_str!("onLoadHoster"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&jt)])?;
            }
            AppCmd::ResolveVideo { token } => {
                let jt = env.new_string(&token)?;
                env.call_method(obj, jni_str!("onResolveVideo"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&jt)])?;
            }
            AppCmd::PollTorrentStats { hash } => {
                let jh = env.new_string(&hash)?;
                env.call_method(obj, jni_str!("onPollTorrentStats"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&jh)])?;
            }
            AppCmd::CloseTorrent => {
                env.call_method(obj, jni_str!("onCloseTorrent"), jni_sig!("()V"), &[])?;
            }
            AppCmd::PlayVideo { url, headers, resume_ms, title, audio } => {
                let map: serde_json::Map<String, serde_json::Value> =
                    headers.into_iter().map(|(k, v)| (k, serde_json::Value::String(v))).collect();
                let ju = env.new_string(&url)?;
                let jh = env.new_string(serde_json::Value::Object(map).to_string())?;
                let jt = env.new_string(&title)?;
                // The separate sound the source lists, as [{"url","lang"}].
                let ja = env.new_string(serde_json::Value::Array(audio.iter().map(|t| serde_json::json!({"url": t.url, "lang": t.lang})).collect()).to_string())?;
                env.call_method(
                    obj,
                    jni_str!("onPlayVideo"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;JLjava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Object(&ju), JValue::Object(&jh), JValue::Long(resume_ms), JValue::Object(&jt), JValue::Object(&ja)],
                )?;
            }
            AppCmd::PlayerScreen { on } => {
                env.call_method(obj, jni_str!("onPlayerScreen"), jni_sig!("(Z)V"), &[JValue::Bool(on)])?;
            }
            AppCmd::PlayerOrientation { upright } => {
                env.call_method(obj, jni_str!("onPlayerOrientation"), jni_sig!("(Z)V"), &[JValue::Bool(upright)])?;
            }
            AppCmd::FetchSubtitle { url, headers } => {
                let map: serde_json::Map<String, serde_json::Value> =
                    headers.into_iter().map(|(k, v)| (k, serde_json::Value::String(v))).collect();
                let ju = env.new_string(&url)?;
                let jh = env.new_string(serde_json::Value::Object(map).to_string())?;
                env.call_method(
                    obj,
                    jni_str!("onFetchSubtitle"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Object(&ju), JValue::Object(&jh)],
                )?;
            }
            AppCmd::StopPlayer => {
                env.call_method(obj, jni_str!("onStopPlayer"), jni_sig!("()V"), &[])?;
            }
            AppCmd::PausePlayer => {
                env.call_method(obj, jni_str!("onPausePlayer"), jni_sig!("()V"), &[])?;
            }
            AppCmd::ResumePlayer => {
                env.call_method(obj, jni_str!("onResumePlayer"), jni_sig!("()V"), &[])?;
            }
            AppCmd::SeekPlayer { ms } => {
                env.call_method(obj, jni_str!("onSeekPlayer"), jni_sig!("(J)V"), &[JValue::Long(ms)])?;
            }
            AppCmd::SetFileTrack { kind, id } => {
                let k = if kind == manga_core::player::TrackKind::Sub { 0 } else { 1 };
                env.call_method(obj, jni_str!("onSetFileTrack"), jni_sig!("(IJ)V"), &[JValue::Int(k), JValue::Long(id.unwrap_or(-1))])?;
            }
            AppCmd::SetPlayerSpeed { speed } => {
                env.call_method(obj, jni_str!("onSetPlayerSpeed"), jni_sig!("(F)V"), &[JValue::Float(speed)])?;
            }
            AppCmd::SetBrightness { frac } => {
                env.call_method(obj, jni_str!("onSetBrightness"), jni_sig!("(F)V"), &[JValue::Float(frac)])?;
            }
            AppCmd::SystemBars { dark } => {
                env.call_method(obj, jni_str!("onSetSystemBars"), jni_sig!("(Z)V"), &[JValue::Bool(dark)])?;
            }
            AppCmd::SearchBoxInk { text, hint } => {
                env.call_method(obj, jni_str!("onSetSearchInk"), jni_sig!("(II)V"), &[JValue::Int(text as i32), JValue::Int(hint as i32)])?;
            }
            AppCmd::SetVolume { frac } => {
                env.call_method(obj, jni_str!("onSetVolume"), jni_sig!("(F)V"), &[JValue::Float(frac)])?;
            }
            AppCmd::FetchSourceFeed { source_id, feed, query, page, filters } => {
                let kind = match feed {
                    BrowseFeed::Popular => 0,
                    BrowseFeed::Latest => 1,
                    BrowseFeed::Search => 2,
                };
                let jq = env.new_string(&query)?;
                let jf = env.new_string(&filters)?;
                env.call_method(
                    obj,
                    jni_str!("onFetchSourceFeed"),
                    jni_sig!("(JILjava/lang/String;ILjava/lang/String;)V"),
                    &[JValue::Long(source_id), JValue::Int(kind), JValue::Object(&jq), JValue::Int(page), JValue::Object(&jf)],
                )?;
            }
            AppCmd::FetchSourceFilters { source_id } => {
                env.call_method(obj, jni_str!("onFetchSourceFilters"), jni_sig!("(J)V"), &[JValue::Long(source_id)])?;
            }
            AppCmd::FetchGlobalSearch { source_id, query } => {
                let jq = env.new_string(&query)?;
                env.call_method(
                    obj,
                    jni_str!("onFetchGlobalSearch"),
                    jni_sig!("(JLjava/lang/String;)V"),
                    &[JValue::Long(source_id), JValue::Object(&jq)],
                )?;
            }
            AppCmd::CancelGlobalSearch => {
                env.call_method(obj, jni_str!("onCancelGlobalSearch"), jni_sig!("()V"), &[])?;
            }
            AppCmd::CancelReaderPages => {
                env.call_method(obj, jni_str!("onCancelReaderPages"), jni_sig!("()V"), &[])?;
            }
            AppCmd::FetchMigrateMatch { source_id, query } => {
                let jq = env.new_string(&query)?;
                env.call_method(
                    obj,
                    jni_str!("onFetchMigrateMatch"),
                    jni_sig!("(JLjava/lang/String;)V"),
                    &[JValue::Long(source_id), JValue::Object(&jq)],
                )?;
            }
            AppCmd::FetchMangaDetails { source_id, manga_url, manga_title } => {
                let ju = env.new_string(&manga_url)?;
                let jt = env.new_string(&manga_title)?;
                env.call_method(
                    obj,
                    jni_str!("onFetchMangaDetails"),
                    jni_sig!("(JLjava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Long(source_id), JValue::Object(&ju), JValue::Object(&jt)],
                )?;
            }
            AppCmd::FetchChapters { source_id, manga_url, manga_title, background } => {
                let ju = env.new_string(&manga_url)?;
                let jt = env.new_string(&manga_title)?;
                env.call_method(
                    obj,
                    jni_str!("onFetchChapters"),
                    jni_sig!("(JLjava/lang/String;Ljava/lang/String;Z)V"),
                    &[JValue::Long(source_id), JValue::Object(&ju), JValue::Object(&jt), JValue::Bool(background.into())],
                )?;
            }
            AppCmd::FetchPageList { source_id, chapter_url } => {
                let ju = env.new_string(&chapter_url)?;
                env.call_method(
                    obj,
                    jni_str!("onFetchPageList"),
                    jni_sig!("(JLjava/lang/String;)V"),
                    &[JValue::Long(source_id), JValue::Object(&ju)],
                )?;
            }
            AppCmd::LoadDownloadedPages { .. } | AppCmd::DeleteDownloadedChapter { .. } | AppCmd::SharpenChapter { .. } => {}
            AppCmd::DownloadChapter { source_id, manga_id, chapter_id, chapter_url, chapter_name } => {
                let ju = env.new_string(&chapter_url)?;
                let jn = env.new_string(&chapter_name)?;
                env.call_method(
                    obj,
                    jni_str!("onDownloadChapter"),
                    jni_sig!("(JJJLjava/lang/String;Ljava/lang/String;)V"),
                    &[
                        JValue::Long(source_id),
                        JValue::Long(manga_id),
                        JValue::Long(chapter_id),
                        JValue::Object(&ju),
                        JValue::Object(&jn),
                    ],
                )?;
            }
            AppCmd::DownloadEpisode { source_id, manga_id, chapter_id, episode_url, episode_name, quality } => {
                let ju = env.new_string(&episode_url)?;
                let jn = env.new_string(&episode_name)?;
                let jq = env.new_string(&quality)?;
                env.call_method(
                    obj,
                    jni_str!("onDownloadEpisode"),
                    jni_sig!("(JJJLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                    &[
                        JValue::Long(source_id),
                        JValue::Long(manga_id),
                        JValue::Long(chapter_id),
                        JValue::Object(&ju),
                        JValue::Object(&jn),
                        JValue::Object(&jq),
                    ],
                )?;
            }
            AppCmd::LoadDownloadedEpisode { .. } => {}
            AppCmd::CancelDownload { chapter_id } => {
                env.call_method(obj, jni_str!("onCancelDownload"), jni_sig!("(J)V"), &[JValue::Long(chapter_id)])?;
            }
            AppCmd::ClearAllDownloads => {
                env.call_method(obj, jni_str!("onClearAllDownloads"), jni_sig!("()V"), &[])?;
            }
            AppCmd::FetchPageImage { source_id, page_key, page_index, page_url, image_url } => {
                let jk = env.new_string(&page_key)?;
                let jp = env.new_string(&page_url)?;
                let ji = env.new_string(&image_url)?;
                env.call_method(
                    obj,
                    jni_str!("onFetchPageImage"),
                    jni_sig!("(JLjava/lang/String;ILjava/lang/String;Ljava/lang/String;)V"),
                    &[
                        JValue::Long(source_id),
                        JValue::Object(&jk),
                        JValue::Int(page_index),
                        JValue::Object(&jp),
                        JValue::Object(&ji),
                    ],
                )?;
            }
            AppCmd::FetchCoverImage { source_id, cover_key, url } => {
                let jk = env.new_string(&cover_key)?;
                let ju = env.new_string(&url)?;
                env.call_method(
                    obj,
                    jni_str!("onFetchCoverImage"),
                    jni_sig!("(JLjava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Long(source_id), JValue::Object(&jk), JValue::Object(&ju)],
                )?;
            }
            AppCmd::SavePageImage { source_id, page_index, page_url, image_url, suggested_name } => {
                let jp = env.new_string(&page_url)?;
                let ji = env.new_string(&image_url)?;
                let jn = env.new_string(&suggested_name)?;
                env.call_method(
                    obj,
                    jni_str!("onSavePageImage"),
                    jni_sig!("(JILjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                    &[
                        JValue::Long(source_id),
                        JValue::Int(page_index),
                        JValue::Object(&jp),
                        JValue::Object(&ji),
                        JValue::Object(&jn),
                    ],
                )?;
            }
            AppCmd::OpenWebView { url, title } => {
                let ju = env.new_string(&url)?;
                let jt = env.new_string(&title)?;
                env.call_method(
                    obj,
                    jni_str!("onOpenWebView"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Object(&ju), JValue::Object(&jt)],
                )?;
            }
            AppCmd::OpenTitleWebsite { source_id, url, title, fallback } => {
                let ju = env.new_string(&url)?;
                let jt = env.new_string(&title)?;
                let jf = env.new_string(&fallback)?;
                env.call_method(
                    obj,
                    jni_str!("onOpenTitleWebsite"),
                    jni_sig!("(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Long(source_id), JValue::Object(&ju), JValue::Object(&jt), JValue::Object(&jf)],
                )?;
            }
            AppCmd::FetchRepoIndex { repo_url } => {
                let ju = env.new_string(&repo_url)?;
                env.call_method(
                    obj,
                    jni_str!("onFetchRepoIndex"),
                    jni_sig!("(Ljava/lang/String;)V"),
                    &[JValue::Object(&ju)],
                )?;
            }
            AppCmd::OpenSourceSettings { source_id } => {
                env.call_method(obj, jni_str!("onOpenSourceSettings"), jni_sig!("(J)V"), &[JValue::Long(source_id)])?;
            }
            AppCmd::CheckExtensions => {
                env.call_method(obj, jni_str!("onCheckExtensions"), jni_sig!("()V"), &[])?;
            }
            AppCmd::RemoveExtension { pkg_name } => {
                let jp = env.new_string(&pkg_name)?;
                env.call_method(obj, jni_str!("onRemoveExtension"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&jp)])?;
            }
            AppCmd::InstallExtension { apk_url, pkg_name } => {
                let ju = env.new_string(&apk_url)?;
                let jp = env.new_string(&pkg_name)?;
                env.call_method(
                    obj,
                    jni_str!("onInstallExtension"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Object(&ju), JValue::Object(&jp)],
                )?;
            }
            // The phone asks these itself (AppState::sync_prompt), so none comes this far.
            AppCmd::ShowTextPrompt { .. } | AppCmd::PromptPrivateSetup { .. } | AppCmd::PromptPrivateUnlock { .. } | AppCmd::PromptPrivateChangePwd { .. } | AppCmd::PromptTrackerSignIn { .. } => {}
            AppCmd::ShowPromptInput { show, focus, reset, class, initial, hint, x, y, w, h, text, hint_ink } => {
                let ji = env.new_string(&initial)?;
                let jh = env.new_string(&hint)?;
                env.call_method(
                    obj,
                    jni_str!("onShowPromptInput"),
                    jni_sig!("(ZZZILjava/lang/String;Ljava/lang/String;IIIIII)V"),
                    &[
                        JValue::Bool(show),
                        JValue::Bool(focus),
                        JValue::Bool(reset),
                        JValue::Int(class),
                        JValue::Object(&ji),
                        JValue::Object(&jh),
                        JValue::Int(x),
                        JValue::Int(y),
                        JValue::Int(w),
                        JValue::Int(h),
                        JValue::Int(text as i32),
                        JValue::Int(hint_ink as i32),
                    ],
                )?;
            }
            AppCmd::ShowInlineSearch { show, focus, initial, hint, top_px, height_px, left_px, right_px } => {
                let ji = env.new_string(&initial)?;
                let jh = env.new_string(&hint)?;
                env.call_method(
                    obj,
                    jni_str!("onShowInlineSearch"),
                    jni_sig!("(ZZLjava/lang/String;Ljava/lang/String;IIII)V"),
                    &[
                        JValue::Bool(show),
                        JValue::Bool(focus),
                        JValue::Object(&ji),
                        JValue::Object(&jh),
                        JValue::Int(top_px),
                        JValue::Int(height_px),
                        JValue::Int(left_px),
                        JValue::Int(right_px),
                    ],
                )?;
            }
            AppCmd::PickLocalFolder => {
                env.call_method(obj, jni_str!("onPickLocalFolder"), jni_sig!("()V"), &[])?;
            }
            AppCmd::PickBackupToRestore { preset_private } => {
                env.call_method(
                    obj,
                    jni_str!("onPickBackupToRestore"),
                    jni_sig!("(Z)V"),
                    &[JValue::Bool(preset_private)],
                )?;
            }
            AppCmd::PickBackupToCreate { is_private } => {
                env.call_method(
                    obj,
                    jni_str!("onPickBackupToCreate"),
                    jni_sig!("(Z)V"),
                    &[JValue::Bool(is_private)],
                )?;
            }
            AppCmd::ClearCoverCache => {
                env.call_method(obj, jni_str!("onClearCoverCache"), jni_sig!("()V"), &[])?;
            }
            AppCmd::SetKeepScreenOn(on) => {
                env.call_method(obj, jni_str!("onSetKeepScreenOn"), jni_sig!("(Z)V"), &[JValue::Bool(on)])?;
            }
            // Handled by translate::handle once the worker runs.
            AppCmd::SetTranslateKey { .. }
            | AppCmd::CheckTranslateProvider
            | AppCmd::ListTranslateModels
            | AppCmd::TranslateChapter { .. }
            | AppCmd::CancelTranslate { .. } => {}
            AppCmd::DownloadTranslatePack { langs } => {
                let jl = env.new_string(&langs)?;
                env.call_method(obj, jni_str!("onDownloadTranslatePack"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&jl)])?;
            }
            AppCmd::DeleteTranslatePack => {
                env.call_method(obj, jni_str!("onDeleteTranslatePack"), jni_sig!("()V"), &[])?;
            }
            AppCmd::GetTorrentio { source, keys } => {
                let (js, jk) = (env.new_string(&source)?, env.new_string(&keys)?);
                env.call_method(obj, jni_str!("onDownloadTorrentio"), jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"), &[JValue::Object(&js), JValue::Object(&jk)])?;
            }
            AppCmd::CheckTorrentioUpdate { source, keys, mobile_data } => {
                let (js, jk) = (env.new_string(&source)?, env.new_string(&keys)?);
                env.call_method(obj, jni_str!("onCheckTorrentioUpdate"), jni_sig!("(Ljava/lang/String;Ljava/lang/String;Z)V"), &[JValue::Object(&js), JValue::Object(&jk), JValue::Bool(mobile_data)])?;
            }
            AppCmd::UpdateTorrentio { source, keys } => {
                let (js, jk) = (env.new_string(&source)?, env.new_string(&keys)?);
                env.call_method(obj, jni_str!("onUpdateTorrentio"), jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"), &[JValue::Object(&js), JValue::Object(&jk)])?;
            }
            // The add-on's settings, with the same four names the add-on takes; the phone sends them
            // to a running add-on and again after each start.
            AppCmd::TorrentioSettings { store_limit_bytes, up_limit_bps, mobile_data, torrentio_base } => {
                let json = serde_json::json!({"store_limit_bytes": store_limit_bytes, "up_limit_bps": up_limit_bps, "mobile_data": mobile_data, "torrentio_base": torrentio_base}).to_string();
                let jj = env.new_string(&json)?;
                env.call_method(obj, jni_str!("onTorrentioSettings"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&jj)])?;
            }
            AppCmd::InstallNpuRuntime => {
                env.call_method(obj, jni_str!("onInstallNpuRuntime"), jni_sig!("()V"), &[])?;
            }
            AppCmd::CancelAddon(a) => {
                let jc = env.new_string(a.code())?;
                env.call_method(obj, jni_str!("onCancelAddon"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&jc)])?;
            }
            AppCmd::DeleteAddon(a) => {
                let jc = env.new_string(a.code())?;
                env.call_method(obj, jni_str!("onDeleteAddon"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&jc)])?;
            }
            AppCmd::CheckAppUpdate { include_prerelease, quiet } => {
                let ju = env.new_string(manga_core::app_update::api_url(include_prerelease))?;
                env.call_method(obj, jni_str!("onCheckAppUpdate"), jni_sig!("(Ljava/lang/String;Z)V"), &[JValue::Object(&ju), JValue::Bool(quiet)])?;
            }
            AppCmd::DownloadAppUpdate { version: _, url, asset_name, size, sha256, checksums_url } => {
                let (ju, jn, js, jc) = (env.new_string(&url)?, env.new_string(&asset_name)?, env.new_string(&sha256)?, env.new_string(&checksums_url)?);
                env.call_method(
                    obj,
                    jni_str!("onDownloadAppUpdate"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;JLjava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Object(&ju), JValue::Object(&jn), JValue::Long(size as i64), JValue::Object(&js), JValue::Object(&jc)],
                )?;
            }
            AppCmd::CancelAppUpdate => {
                env.call_method(obj, jni_str!("onCancelAppUpdate"), jni_sig!("()V"), &[])?;
            }
            AppCmd::RestartForAppUpdate => {}
            AppCmd::EnrollPrivateBiometric { master_key } => {
                let jarr = env.byte_array_from_slice(&master_key)?;
                env.call_method(
                    obj,
                    jni_str!("onEnrollPrivateBiometric"),
                    jni_sig!("([B)V"),
                    &[JValue::Object(&jarr)],
                )?;
            }
            AppCmd::UnlockPrivateBiometric => {
                env.call_method(obj, jni_str!("onUnlockPrivateBiometric"), jni_sig!("()V"), &[])?;
            }
            AppCmd::ClearPrivateBiometric => {
                env.call_method(obj, jni_str!("onClearPrivateBiometric"), jni_sig!("()V"), &[])?;
            }
            AppCmd::SetSecureScreen(secure) => {
                env.call_method(obj, jni_str!("onSetSecureScreen"), jni_sig!("(Z)V"), &[JValue::Bool(secure)])?;
            }
            AppCmd::LibraryUpdateProgress { done, total, title, anime } => {
                let jt = env.new_string(&title)?;
                env.call_method(
                    obj,
                    jni_str!("onLibraryUpdateProgress"),
                    jni_sig!("(IILjava/lang/String;Z)V"),
                    &[JValue::Int(done as i32), JValue::Int(total as i32), JValue::Object(&jt), JValue::Bool(anime)],
                )?;
            }
            AppCmd::ScheduleAutoUpdate { hours, wifi_only, charging } => {
                env.call_method(
                    obj,
                    jni_str!("onScheduleAutoUpdate"),
                    jni_sig!("(IZZ)V"),
                    &[JValue::Int(hours as i32), JValue::Bool(wifi_only), JValue::Bool(charging)],
                )?;
            }
            AppCmd::ScheduleAutoBackup { hours, folder, keep } => {
                let jf = env.new_string(folder)?;
                env.call_method(
                    obj,
                    jni_str!("onScheduleAutoBackup"),
                    jni_sig!("(ILjava/lang/String;I)V"),
                    &[JValue::Int(hours as i32), JValue::Object(&jf), JValue::Int(keep as i32)],
                )?;
            }
            AppCmd::PickAutoBackupFolder => {
                env.call_method(obj, jni_str!("onPickAutoBackupFolder"), jni_sig!("()V"), &[])?;
            }
            // The tracking and sync workers take their own commands.
            AppCmd::Tracking(_) | AppCmd::Sync(_) => {}
            AppCmd::OpenInBrowser { url } => {
                let ju = env.new_string(&url.0)?;
                env.call_method(obj, jni_str!("onOpenInBrowser"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&ju)])?;
            }
            AppCmd::ScheduleTrackingJob { on } => {
                env.call_method(obj, jni_str!("onScheduleTrackingJob"), jni_sig!("(Z)V"), &[JValue::Bool(on)])?;
            }
            AppCmd::AutoUpdateFinished { retry } => {
                env.call_method(obj, jni_str!("onAutoUpdateFinished"), jni_sig!("(Z)V"), &[JValue::Bool(retry)])?;
            }
            AppCmd::SetSecureDns { mode, provider } => {
                env.call_method(
                    obj,
                    jni_str!("onSetSecureDns"),
                    jni_sig!("(II)V"),
                    &[JValue::Int(mode as i32), JValue::Int(provider as i32)],
                )?;
            }
            AppCmd::StopLibraryFetch => {
                env.call_method(obj, jni_str!("onStopLibraryFetch"), jni_sig!("()V"), &[])?;
            }
            AppCmd::LibraryUpdateDone { new_chapters, updated_manga, failed, titles, anime, no_connection, unreached, total, stopped, checked } => {
                // One title per line, "count TAB title".
                let lines: Vec<String> = titles.iter().map(|(t, n)| format!("{n}\t{}", t.replace(['\n', '\t'], " "))).collect();
                let jt = env.new_string(lines.join("\n"))?;
                env.call_method(
                    obj,
                    jni_str!("onLibraryUpdateDone"),
                    jni_sig!("(IIILjava/lang/String;ZZIIZI)V"),
                    &[
                        JValue::Int(new_chapters as i32),
                        JValue::Int(updated_manga as i32),
                        JValue::Int(failed as i32),
                        JValue::Object(&jt),
                        JValue::Bool(anime),
                        JValue::Bool(no_connection),
                        JValue::Int(unreached as i32),
                        JValue::Int(total as i32),
                        JValue::Bool(stopped),
                        JValue::Int(checked as i32),
                    ],
                )?;
            }
            AppCmd::TranslateNotice { chapter_id, title, text, active, done, total } => {
                let jt = env.new_string(&title)?;
                let jx = env.new_string(&text)?;
                env.call_method(
                    obj,
                    jni_str!("onTranslateNotice"),
                    jni_sig!("(JLjava/lang/String;Ljava/lang/String;ZII)V"),
                    &[
                        JValue::Long(chapter_id),
                        JValue::Object(&jt),
                        JValue::Object(&jx),
                        JValue::Bool(active),
                        JValue::Int(done as i32),
                        JValue::Int(total as i32),
                    ],
                )?;
            }
            AppCmd::TranslateNoticeGone { chapter_id } => {
                env.call_method(obj, jni_str!("onTranslateNoticeGone"), jni_sig!("(J)V"), &[JValue::Long(chapter_id)])?;
            }
            AppCmd::CopyToClipboard { label, text } => {
                let jl = env.new_string(&label)?;
                let jt = env.new_string(&text)?;
                env.call_method(
                    obj,
                    jni_str!("onCopyToClipboard"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Object(&jl), JValue::Object(&jt)],
                )?;
            }
            AppCmd::ShowSelectableText { title, body } => {
                let jt = env.new_string(&title)?;
                let jb = env.new_string(&body)?;
                env.call_method(
                    obj,
                    jni_str!("onShowSelectableText"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Object(&jt), JValue::Object(&jb)],
                )?;
            }
            AppCmd::ExitApp => {
                env.call_method(obj, jni_str!("onExitApp"), jni_sig!("()V"), &[])?;
            }
            // NVIDIA's video files are for the desktop; the phone never asks for them.
            AppCmd::GetRtxFiles => {}
            // The phone reads the picture settings on every frame, so a change needs no request.
            AppCmd::PlayerLookChanged => {}
            // Full screen is the computer window's; the phone is always full screen.
            AppCmd::ToggleFullscreen => {}
            // Big-screen mode and its on-screen keyboard are for the computer app only.
            AppCmd::BigScreen { .. } | AppCmd::KeyboardEdit(_) => {}
            // Extensions that run in the app (the iPhone's) save their own settings; Android's open their own page.
            AppCmd::SetSourceSetting { .. } => {}
            AppCmd::Haptic => {
                env.call_method(obj, jni_str!("onHaptic"), jni_sig!("()V"), &[])?;
            }
            AppCmd::ScanQrCode => {
                env.call_method(obj, jni_str!("onScanQrCode"), jni_sig!("()V"), &[])?;
            }
        }
        Ok(())
    });
    if result.is_err() {
        let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> { env.exception_clear(); Ok(()) });
        if let Some(failure) = failure { send(failure); }
    }
}

fn run_restore_backup(state: &mut AppState, db: &mut MangaDb, path: &str, to_private: bool) {
    state.restore_backup(db, Path::new(path), to_private);
}

fn run_create_backup(
    state: &mut AppState,
    db: &MangaDb,
    activity: Option<&Global<JObject<'static>>>,
    path: &str,
    is_private: bool,
) {
    if state.create_backup(db, Path::new(path), is_private)
        && let Some(act) = activity
    {
        notify_backup_created(act, path);
    }
}

fn run_pending_private_backup_io(
    state: &mut AppState,
    db: &mut MangaDb,
    activity: Option<&Global<JObject<'static>>>,
) {
    if !state.private_unlocked {
        return;
    }
    match state.pending_private_action.clone() {
        Some(PendingPrivateAction::RestoreBackup(path)) => {
            state.pending_private_action = None;
            run_restore_backup(state, db, &path, true);
        }
        Some(PendingPrivateAction::CreateBackup(path)) => {
            state.pending_private_action = None;
            run_create_backup(state, db, activity, &path, true);
        }
        _ => {}
    }
}

fn notify_backup_created(activity: &Global<JObject<'static>>, path: &str) {
    let Some(vm) = JVM.get() else { return };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let jp = env.new_string(path)?;
        env.call_method(activity.as_obj(), jni_str!("onBackupCreated"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&jp)])?;
        Ok(())
    });
}

// --- JNI Exports ---

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeInit(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    activity: JObject<'_>,
    data_dir: JString<'_>,
    density: jfloat,
    text_scale: jfloat,
) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("HoloManga")
            .format(|f, r| std::fmt::Write::write_str(f, &holo_logsafe::scrub(&r.args().to_string()))),
    );
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let vm = env.get_java_vm()?;
        let _ = JVM.set(vm);
        tracking_gate::cache_class(env);
        let global = env.new_global_ref(&activity)?;
        let dir = PathBuf::from(jstr(env, &data_dir));
        if ENGINE.get().is_none() {
            spawn_worker();
        }
        send(Msg::Init { data_dir: dir, density, text_scale, activity: global, background: false });
        Ok(())
    });
}

// --- Automatic library update with the app closed (Android's job scheduler) ---

/// Starts the engine without a window; `host` answers the chapter requests.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_BackgroundHost_nativeStartBackground(
    mut env: EnvUnowned<'_>,
    _this: JObject<'_>,
    host: JObject<'_>,
    data_dir: JString<'_>,
) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("HoloManga")
            .format(|f, r| std::fmt::Write::write_str(f, &holo_logsafe::scrub(&r.args().to_string()))),
    );
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let vm = env.get_java_vm()?;
        let _ = JVM.set(vm);
        tracking_gate::cache_class(env);
        let global = env.new_global_ref(&host)?;
        let dir = PathBuf::from(jstr(env, &data_dir));
        if ENGINE.get().is_none() {
            spawn_worker();
        }
        send(Msg::Init { data_dir: dir, density: 1.0, text_scale: 1.0, activity: global, background: true });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_BackgroundHost_nativeStopLibraryCheck(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    send(Msg::StopLibraryCheck);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeStopLibraryCheck(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    send(Msg::StopLibraryCheck);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_BackgroundHost_nativeSourcesLoaded(
    env: EnvUnowned<'_>,
    cls: JClass<'_>,
    json: JString<'_>,
) {
    Java_dev_mangareader_app_MainActivity_nativeSourcesLoaded(env, cls, json)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_BackgroundHost_nativeChaptersLoaded(
    env: EnvUnowned<'_>,
    cls: JClass<'_>,
    source_id: jlong,
    manga_url: JString<'_>,
    chapters_json: JString<'_>,
    error: JString<'_>,
) {
    Java_dev_mangareader_app_MainActivity_nativeChaptersLoaded(env, cls, source_id, manga_url, chapters_json, error)
}

/// Android's schedule came due: check the whole library (the engine must be running).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_AutoUpdate_nativeAutoUpdateNow(_env: EnvUnowned<'_>, _this: JObject<'_>) {
    send(Msg::AutoUpdateNow);
}

/// A list site sent the browser back to `holomanga://...`: the address goes to the engine (which
/// takes it only while a sign-in is going on).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeTrackerReturn(mut env: EnvUnowned<'_>, _this: JObject<'_>, url: JString<'_>) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::TrackerReturn(jstr(env, &url)));
        Ok(())
    });
}

/// Android's tracking job came due (the engine must be running).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_TrackingJob_nativeTrackingNow(mut env: EnvUnowned<'_>, _cls: JClass<'_>) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        tracking_gate::cache_class(env);
        Ok(())
    });
    send(Msg::TrackingNow);
}

/// Test aid, only reached by an adb command: sample causes on the update errors page.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeDebugSampleErrors(_env: EnvUnowned<'_>, _this: JObject<'_>) {
    send(Msg::DebugSampleErrors);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeSurfaceReady(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    surface: JObject<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let win = unsafe { ndk_sys::ANativeWindow_fromSurface(env.get_raw().cast(), surface.as_raw().cast()) };
        if !win.is_null() {
            send(Msg::SurfaceReady(win as usize));
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeSurfaceDestroyed(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    send(Msg::SurfaceDestroyed);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeInsets(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    top: jint,
    bottom: jint,
) {
    send(Msg::Insets { top: top.max(0) as f32, bottom: bottom.max(0) as f32 });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeGestureInsets(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    left: jint,
    right: jint,
) {
    send(Msg::GestureInsets { left: left.max(0) as f32, right: right.max(0) as f32 });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeVsync(_env: EnvUnowned<'_>, _cls: JClass<'_>, frame_time_ns: jlong) -> jboolean {
    send(Msg::Vsync(frame_time_ns));
    // Whether the drawing thread wants the next refresh's time too (the chain goes on).
    WANT_VSYNC.load(std::sync::atomic::Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeDisplayRate(_env: EnvUnowned<'_>, _cls: JClass<'_>, hz: jfloat) {
    log::info!("display: fastest mode at this size runs {hz} Hz");
    send(Msg::DisplayRate(hz.max(0.0)));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeSetSystemLook(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    dark: jboolean,
    lang: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::SystemLook { dark, lang: jstr(env, &lang) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeSetReduceMotion(_env: EnvUnowned<'_>, _cls: JClass<'_>, on: jboolean) {
    send(Msg::ReduceMotion(on));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeTouch(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    kind: jint,
    x: jfloat,
    y: jfloat,
) {
    send(Msg::Touch { kind, x, y });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeTouchUp(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    x: jfloat,
    y: jfloat,
    vx: jfloat,
    vy: jfloat,
) {
    send(Msg::TouchUp { x, y, vx, vy });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePinch(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    phase: jint,
    scale: jfloat,
    fx: jfloat,
    fy: jfloat,
) {
    send(Msg::Pinch { phase, scale, fx, fy });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeBack(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    send(Msg::Back);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeSourcesLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    json: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::SourcesLoaded(jstr(env, &json)));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeSourceFeedLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    source_id: jlong,
    page: jint,
    items_json: JString<'_>,
    has_next: jboolean,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::SourceFeedLoaded {
            source_id,
            page,
            items_json: jstr(env, &items_json),
            has_next,
            error: jstr(env, &error),
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeMangaDetailsLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    manga_json: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::MangaDetailsLoaded {
            manga_json: jstr(env, &manga_json),
            error: jstr(env, &error),
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeChaptersLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    source_id: jlong,
    manga_url: JString<'_>,
    chapters_json: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        // Read here, on the extension's thread: a long chapter list took the drawing thread up to 23 ms.
        let chapters: Vec<ChapterItem> = serde_json::from_str(&jstr(env, &chapters_json)).unwrap_or_default();
        send(Msg::ChaptersLoaded { source_id, manga_url: jstr(env, &manga_url), chapters, error: jstr(env, &error) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePageListLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    source_id: jlong,
    chapter_url: JString<'_>,
    pages_json: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::PageListLoaded {
            source_id,
            chapter_url: jstr(env, &chapter_url),
            pages_json: jstr(env, &pages_json),
            error: jstr(env, &error),
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePageImageLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    page_key: JString<'_>,
    page_index: jint,
    w: jint,
    h: jint,
    rgba: JByteArray<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let key = jstr(env, &page_key);
        let bytes = match env.convert_byte_array(&rgba) {
            Ok(bytes) => bytes,
            Err(_) => {
                let _ = env.exception_clear();
                send(Msg::PageFailed { page_key: key, page_index, error: "Couldn't receive this page".into() });
                return Ok(());
            }
        };
        let expected = usize::try_from(w).ok().zip(usize::try_from(h).ok())
            .and_then(|(w, h)| w.checked_mul(h)?.checked_mul(4));
        if w <= 0 || h <= 0 || expected.is_none_or(|size| size > bytes.len()) {
            send(Msg::PageFailed { page_key: key, page_index, error: "The image couldn't be decoded".into() });
            return Ok(());
        }
        send(Msg::PageImageLoaded {
            page_key: key,
            page_index,
            w: w.max(0) as u32,
            h: h.max(0) as u32,
            rgba: bytes,
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeCoverLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    cover_key: JString<'_>,
    w: jint,
    h: jint,
    rgba: JByteArray<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let key = jstr(env, &cover_key);
        let bytes = env.convert_byte_array(&rgba)?;
        let (w, h) = (w.max(0) as u32, h.max(0) as u32);
        // Covers pre-sized to 192x192 in Kotlin are uploaded as-is; otherwise fit off the UI thread.
        let (w, h, bytes) = if w == 192 && h == 192 && bytes.len() == 192 * 192 * 4 {
            (192, 192, bytes)
        } else if w > 0 && h > 0 {
            (192, 192, manga_draw::shape::fit_cover_square(&bytes, w, h, 192))
        } else {
            (0, 0, Vec::new())
        };
        send(Msg::CoverLoaded { cover_key: key, w, h, rgba: bytes });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeRepoMetaLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    url: JString<'_>,
    json: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::RepoMetaLoaded { url: jstr(env, &url), json: jstr(env, &json) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeRepoIndexLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    repo_url: JString<'_>,
    json: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::RepoIndexLoaded {
            repo_url: jstr(env, &repo_url),
            json: jstr(env, &json),
            error: jstr(env, &error),
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeKeyboard(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    height: jint,
) {
    send(Msg::Keyboard(height.max(0) as f32));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePromptText(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    text: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::PromptText(jstr(env, &text)));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePromptDone(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    send(Msg::PromptDone);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeLocalDirPicked(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    path: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::LocalDirPicked(jstr(env, &path)));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeAutoBackupFolderPicked(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    folder: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::AutoBackupFolderPicked(jstr(env, &folder)));
        Ok(())
    });
}

/// Android's backup job: writes a backup of the library (not the private one) from
/// the database file to `out`, without the engine, so it works with the app closed.
/// Returns how many titles went in, or -1 if it failed.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_AutoBackup_nativeWriteBackup(
    mut env: EnvUnowned<'_>,
    _this: JObject<'_>,
    db_path: JString<'_>,
    out: JString<'_>,
) -> jint {
    let mut written = -1;
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let (db_path, out) = (jstr(env, &db_path), jstr(env, &out));
        match manga_core::backup::write_auto_backup(Path::new(&db_path), Path::new(&out)) {
            Ok(stats) => written = (stats.manga_count + stats.anime_count) as jint,
            Err(e) => log::warn!("automatic backup failed: {e}"),
        }
        Ok(())
    });
    written
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeToast(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    msg: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::Toast(jstr(env, &msg)));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeInlineSearchChanged(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    text: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::InlineSearchChanged(jstr(env, &text)));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeInlineSearchSubmit(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    text: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::InlineSearchSubmit(jstr(env, &text)));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeSourceFiltersLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    source_id: jlong,
    json: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::SourceFiltersLoaded { source_id, json: jstr(env, &json) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeExtensionInstalled(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    pkg: JString<'_>,
    ok: jboolean,
    msg: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::ExtensionInstalled { pkg: jstr(env, &pkg), ok, msg: jstr(env, &msg) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeInstalledVersions(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    json: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::InstalledVersions { json: jstr(env, &json) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeExtensionRemoved(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    pkg: JString<'_>,
    ok: jboolean,
    msg: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::ExtensionRemoved { pkg: jstr(env, &pkg), ok, msg: jstr(env, &msg) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeGlobalSearchLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    source_id: jlong,
    query: JString<'_>,
    items_json: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let error = jstr(env, &error);
        send(Msg::GlobalSearchLoaded {
            source_id,
            query: jstr(env, &query),
            items_json: jstr(env, &items_json),
            error: (!error.is_empty()).then_some(error),
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeRestoreBackup(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    path: JString<'_>,
    to_private: jboolean,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::RestoreBackup {
            path: jstr(env, &path),
            to_private,
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeCreateBackup(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    path: JString<'_>,
    is_private: jboolean,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::CreateBackup {
            path: jstr(env, &path),
            is_private,
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePrivateCapabilities(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    can_bio: jboolean,
    has_bio: jboolean,
) {
    send(Msg::PrivateCapabilities { can_bio, has_bio });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePrivateBioResult(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    kind: jint,
    key32: JByteArray<'_>,
    err: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let bytes = if key32.is_null() {
            None
        } else {
            env.convert_byte_array(&key32).ok()
        };
        send(Msg::PrivateBioResult {
            kind,
            key32: bytes,
            err: jstr(env, &err),
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeLockPrivateLibrary(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    send(Msg::LockPrivateLibrary);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePageProgress(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    page_key: JString<'_>,
    page_index: jint,
    percent: jint,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let key = jstr(env, &page_key);
        send(Msg::PageProgress { page_key: key, page_index, percent });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePageFailed(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    page_key: JString<'_>,
    page_index: jint,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let key = jstr(env, &page_key);
        let err = jstr(env, &error);
        send(Msg::PageFailed { page_key: key, page_index, error: err });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePageSaved(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    place: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let place = jstr(env, &place);
        let error = jstr(env, &error);
        send(Msg::PageSaved { place, error });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeChapterDownloadProgress(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    chapter_id: jlong,
    done: jint,
    total: jint,
) {
    send(Msg::ChapterDownloadProgress { chapter_id, done, total });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeChapterDownloadDone(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    chapter_id: jlong,
    local_dir: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::ChapterDownloadDone {
            chapter_id,
            local_dir: jstr(env, &local_dir),
            error: jstr(env, &error),
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeInitNpu(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    native_lib_dir: JString<'_>,
    npu_lib_dir: JString<'_>,
    cache_dir: JString<'_>,
    status: JString<'_>,
    ready: jboolean,
    chip: jboolean,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::InitNpu {
            native_lib_dir: jstr(env, &native_lib_dir),
            npu_lib_dir: jstr(env, &npu_lib_dir),
            cache_dir: jstr(env, &cache_dir),
            status: jstr(env, &status),
            ready,
            chip,
        });
        Ok(())
    });
}

/// An add-on's download moved: bytes, failed, cancelled, done, deleted, or its size on disk.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeAddonNews(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    kind: i32,
    addon: JString<'_>,
    a: i64,
    b: i64,
    text: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::AddonNews { kind, addon: jstr(env, &addon), a, b, text: jstr(env, &text) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeAppUpdateNews(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    kind: i32,
    flag: bool,
    a: i64,
    b: i64,
    text: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::AppUpdateNews { kind, flag, a, b, text: jstr(env, &text) });
        Ok(())
    });
}

/// Starts the Torrentio add-on from its downloaded file. Gives back its start line, or
/// `{"error":".."}`. The Java VM and the app's context are offered to it; it works without them.
/// The file's sum was checked by the Kotlin side just before.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_TorrentioAddon_nativeStart<'local>(
    mut env: EnvUnowned<'local>,
    _cls: JClass<'local>,
    so_path: JString<'local>,
    config: JString<'local>,
    context: JObject<'local>,
) -> JObject<'local> {
    static CONTEXT: Mutex<Option<Global<JObject<'static>>>> = Mutex::new(None);
    let outcome = env.with_env(|env| -> jni::errors::Result<JObject<'local>> {
        let path = jstr(env, &so_path);
        let cfg = jstr(env, &config);
        let (vm, ctx) = if context.is_null() {
            (std::ptr::null_mut(), std::ptr::null_mut())
        } else {
            let vm = env.get_java_vm()?;
            let global = env.new_global_ref(&context)?;
            let raw = global.as_raw() as *mut std::ffi::c_void;
            // Kept for as long as the add-on may use it.
            *CONTEXT.lock().unwrap_or_else(|e| e.into_inner()) = Some(global);
            (vm.get_raw() as *mut std::ffi::c_void, raw)
        };
        let line = std::panic::catch_unwind(|| torrentio::start(&path, &cfg, vm, ctx))
            .unwrap_or_else(|_| torrentio::error_line("The add-on failed while starting"));
        Ok(env.new_string(line)?.into())
    });
    outcome.resolve::<jni::errors::LogErrorAndDefault>()
}

/// What to download for the add-on, from what the Kotlin side fetched (a code for each file: 0 got it,
/// 1 not found, 2 failed with the bytes as the sentence). One line of JSON, see `addon_source::plan_json`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_mangareader_app_TorrentioAddon_nativeAddonPlan<'local>(
    mut env: EnvUnowned<'local>,
    _cls: JClass<'local>,
    source: JString<'local>,
    keys: JString<'local>,
    list_code: jint,
    list: JByteArray<'local>,
    sig_code: jint,
    sig: JByteArray<'local>,
    pub_code: jint,
    pubkey: JByteArray<'local>,
) -> JObject<'local> {
    use manga_core::addon_source::{plan_json, platform, Fetched};
    let outcome = env.with_env(|env| -> jni::errors::Result<JObject<'local>> {
        let mut one = |code: jint, bytes: &JByteArray<'_>| -> jni::errors::Result<Fetched> {
            let b = if bytes.is_null() { Vec::new() } else { env.convert_byte_array(bytes)? };
            Ok(match code {
                0 => Fetched::Got(b),
                1 => Fetched::Missing,
                _ => Fetched::Failed(String::from_utf8_lossy(&b).into_owned()),
            })
        };
        let (l, s, p) = (one(list_code, &list)?, one(sig_code, &sig)?, one(pub_code, &pubkey)?);
        let (src, k) = (jstr(env, &source), jstr(env, &keys));
        Ok(env.new_string(plan_json(&src, &k, platform(), l, s, p))?.into())
    });
    outcome.resolve::<jni::errors::LogErrorAndDefault>()
}

/// Is there a later add-on on the page? The same reading of the list as `nativeAddonPlan`, then the shared
/// comparison with what is installed. One line of JSON, see `addon_source::check_json`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_mangareader_app_TorrentioAddon_nativeAddonCheck<'local>(
    mut env: EnvUnowned<'local>,
    _cls: JClass<'local>,
    source: JString<'local>,
    keys: JString<'local>,
    list_code: jint,
    list: JByteArray<'local>,
    sig_code: jint,
    sig: JByteArray<'local>,
    pub_code: jint,
    pubkey: JByteArray<'local>,
    version: JString<'local>,
    size: jlong,
    sha256: JString<'local>,
) -> JObject<'local> {
    use manga_core::addon_source::{check_json, platform, Fetched, Installed};
    let outcome = env.with_env(|env| -> jni::errors::Result<JObject<'local>> {
        let mut one = |code: jint, bytes: &JByteArray<'_>| -> jni::errors::Result<Fetched> {
            let b = if bytes.is_null() { Vec::new() } else { env.convert_byte_array(bytes)? };
            Ok(match code {
                0 => Fetched::Got(b),
                1 => Fetched::Missing,
                _ => Fetched::Failed(String::from_utf8_lossy(&b).into_owned()),
            })
        };
        let (l, s, p) = (one(list_code, &list)?, one(sig_code, &sig)?, one(pub_code, &pubkey)?);
        let (src, k) = (jstr(env, &source), jstr(env, &keys));
        let installed = Installed { version: jstr(env, &version), size: size.max(0) as u64, sha256: jstr(env, &sha256) };
        Ok(env.new_string(check_json(&src, &k, platform(), l, s, p, &installed))?.into())
    });
    outcome.resolve::<jni::errors::LogErrorAndDefault>()
}

/// Stops the add-on (safe when it is not running).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_TorrentioAddon_nativeStop(_env: EnvUnowned<'_>, _cls: JClass<'_>) {
    let _ = std::panic::catch_unwind(torrentio::stop);
}

/// The translation pack's files and sizes, listed by the Kotlin side that downloads them.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeSetPackFiles(mut env: EnvUnowned<'_>, _cls: JClass<'_>, spec: JString<'_>) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::PackFiles(jstr(env, &spec)));
        Ok(())
    });
}

/// The translation pack was downloaded or deleted: report what it reads now.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeTranslatePackChanged(_env: EnvUnowned<'_>, _cls: JClass<'_>) {
    translate::pack_changed();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeNpuUpdated(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    status: JString<'_>,
    ready: jboolean,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::NpuStatus {
            status: jstr(env, &status),
            ready,
        });
        Ok(())
    });
}

/// Hands the player's OES texture to Kotlin, which wraps it in a SurfaceTexture.
fn notify_video_texture(activity: Option<&Global<JObject<'static>>>, tex_id: i32) {
    let (Some(vm), Some(act)) = (JVM.get(), activity) else { return };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        env.call_method(act.as_obj(), jni_str!("onVideoTextureReady"), jni_sig!("(I)V"), &[JValue::Int(tex_id)])?;
        Ok(())
    });
}

/// Latches the newest decoded frame into the OES texture (GL thread only).
fn update_video_texture(
    activity: Option<&Global<JObject<'static>>>,
    cached: &mut Option<Global<JFloatArray<'static>>>,
    mat: &mut [f32; 16],
) {
    let (Some(vm), Some(act)) = (JVM.get(), activity) else { return };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        if cached.is_none() {
            let arr = env.new_float_array(16)?;
            *cached = Some(env.new_global_ref(arr)?);
        }
        if let Some(arr) = cached.as_ref() {
            let ok = env
                .call_method(act.as_obj(), jni_str!("updateVideoTexture"), jni_sig!("([F)Z"), &[JValue::Object(arr.as_obj())])?
                .z()?;
            if ok {
                arr.get_region(env, 0, mat)?;
            }
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeVideosLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    json: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::VideosLoaded { json: jstr(env, &json), error: jstr(env, &error) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeVideoResolved(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    token: JString<'_>,
    json: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::VideoResolved { token: jstr(env, &token), json: jstr(env, &json), error: jstr(env, &error) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeTorrentStats(mut env: EnvUnowned<'_>, _cls: JClass<'_>, hash: JString<'_>, json: JString<'_>) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::TorrentStats { hash: jstr(env, &hash), json: jstr(env, &json) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePlaybackState(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    playing: jboolean,
    buffering: jboolean,
    pos_ms: jlong,
    dur_ms: jlong,
    w: jint,
    h: jint,
) {
    send(Msg::PlaybackState { playing, buffering, pos_ms, dur_ms, w, h });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePlaybackError(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    msg: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::PlaybackError(jstr(env, &msg)));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePlaybackCompleted(_env: EnvUnowned<'_>, _cls: JClass<'_>) {
    send(Msg::PlaybackCompleted);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeVideoFrame(_env: EnvUnowned<'_>, _cls: JClass<'_>) {
    send(Msg::VideoFrame);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeHosterLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    token: JString<'_>,
    json: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::HosterLoaded { token: jstr(env, &token), json: jstr(env, &json), error: jstr(env, &error) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePipMode(_env: EnvUnowned<'_>, _cls: JClass<'_>, on: jboolean) {
    send(Msg::PipMode(on));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePipAction(_env: EnvUnowned<'_>, _cls: JClass<'_>, action: jint) {
    send(Msg::PipAction(action));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeWebViewClosed(_env: EnvUnowned<'_>, _cls: JClass<'_>) {
    send(Msg::WebViewClosed);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeOpenTranslations(_env: EnvUnowned<'_>, _cls: JClass<'_>) {
    send(Msg::OpenTranslations);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeClosePlayer(_env: EnvUnowned<'_>, _cls: JClass<'_>) {
    send(Msg::ClosePlayer);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeSubtitleLoaded(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    url: JString<'_>,
    text: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::SubtitleLoaded { url: jstr(env, &url), text: jstr(env, &text), error: jstr(env, &error) });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeFileTracks(mut env: EnvUnowned<'_>, _cls: JClass<'_>, json: JString<'_>) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::FileTracks(jstr(env, &json)));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeCueText(mut env: EnvUnowned<'_>, _cls: JClass<'_>, text: JString<'_>) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::CueText(jstr(env, &text)));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeCueBitmap(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    w: jint,
    h: jint,
    rgba: JByteArray<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let bytes = if rgba.is_null() { Vec::new() } else { env.convert_byte_array(&rgba)? };
        send(Msg::CueBitmap { w: w.max(0) as u32, h: h.max(0) as u32, rgba: bytes });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeAssReset(_env: EnvUnowned<'_>, _cls: JClass<'_>) {
    send(Msg::AssReset);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeAssAddFont(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    name: JString<'_>,
    data: JByteArray<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let bytes = if data.is_null() { Vec::new() } else { env.convert_byte_array(&data)? };
        send(Msg::AssFont { name: jstr(env, &name), data: bytes });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeAssHeader(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    header: JByteArray<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let bytes = if header.is_null() { Vec::new() } else { env.convert_byte_array(&header)? };
        send(Msg::AssHeader(bytes));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeAssChunk(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    start_ms: jlong,
    duration_ms: jlong,
    chunk: JByteArray<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let bytes = if chunk.is_null() { Vec::new() } else { env.convert_byte_array(&chunk)? };
        send(Msg::AssChunk {
            start_ms: start_ms as i64,
            duration_ms: duration_ms as i64,
            data: bytes,
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeAssFlush(_env: EnvUnowned<'_>, _cls: JClass<'_>) {
    send(Msg::AssFlush);
}

/// The playing video's own frame rate (f32 bits; 0 when not known).
static VIDEO_FPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeVideoFrameRate(_env: EnvUnowned<'_>, _cls: JClass<'_>, fps: jfloat) {
    log::info!("video frame rate: {fps}");
    VIDEO_FPS.store(fps.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePlayerLevels(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    volume: jfloat,
    brightness: jfloat,
) {
    send(Msg::PlayerLevels { volume, brightness });
}

// ---- Software AV1 (Kotlin object dev.mangareader.app.Av1Native) ----

#[cfg(not(feature = "av1"))]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_open(_env: EnvUnowned<'_>, _this: JObject<'_>, _width: jint, _height: jint) -> jboolean {
    false
}

#[cfg(not(feature = "av1"))]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_feed(
    _env: EnvUnowned<'_>,
    _this: JObject<'_>,
    _buf: JByteBuffer<'_>,
    _len: jint,
    _pts_us: jlong,
) -> jint {
    0
}

#[cfg(not(feature = "av1"))]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_drain(_env: EnvUnowned<'_>, _this: JObject<'_>) -> jint {
    0
}

#[cfg(not(feature = "av1"))]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_peekPts(_env: EnvUnowned<'_>, _this: JObject<'_>, _timeout_ms: jint) -> jlong {
    -1
}

#[cfg(not(feature = "av1"))]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_present(_env: EnvUnowned<'_>, _this: JObject<'_>) -> jboolean {
    false
}

#[cfg(not(feature = "av1"))]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_flush(_env: EnvUnowned<'_>, _this: JObject<'_>) {}

#[cfg(not(feature = "av1"))]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_close(_env: EnvUnowned<'_>, _this: JObject<'_>) {}

#[cfg(feature = "av1")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_open(_env: EnvUnowned<'_>, _this: JObject<'_>, width: jint, height: jint) -> jboolean {
    let b = av1_bridge();
    b.abort.store(false, std::sync::atomic::Ordering::SeqCst);
    {
        let (lock, cv) = &b.fifo;
        lock.lock().unwrap().clear();
        cv.notify_all();
    }
    *b.pending_gl.lock().unwrap() = None;
    // Same defaults as video-rs: hybrid GPU film grain on, 7 threads, frame delay 4.
    match holo_av1::Av1Decoder::open(width.max(0) as u32, height.max(0) as u32, true, 7, 4) {
        Ok(dec) => {
            *b.dec.lock().unwrap() = Some(dec);
            send(Msg::Av1Mode(true));
            true
        }
        Err(e) => {
            log::error!("AV1 fallback open failed: {e}");
            false
        }
    }
}

/// One compressed packet from Kotlin's direct ByteBuffer (no copy). Waits while 3
/// decoded frames are queued so memory stays small and no packet is dropped.
#[cfg(feature = "av1")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_feed(
    mut env: EnvUnowned<'_>,
    _this: JObject<'_>,
    buf: JByteBuffer<'_>,
    len: jint,
    pts_us: jlong,
) -> jint {
    let b = av1_bridge();
    {
        let (lock, cv) = &b.fifo;
        let mut q = lock.lock().unwrap();
        while q.len() >= 3 && !b.abort.load(std::sync::atomic::Ordering::SeqCst) {
            let (q2, _) = cv.wait_timeout(q, Duration::from_millis(50)).unwrap();
            q = q2;
        }
        if b.abort.load(std::sync::atomic::Ordering::SeqCst) {
            return 0;
        }
    }
    let outcome = env.with_env(|env| -> jni::errors::Result<jint> {
        let sz = len.max(0) as usize;
        if sz == 0 {
            return Ok(0);
        }
        let ptr = env.get_direct_buffer_address(&buf)?;
        let cap = env.get_direct_buffer_capacity(&buf)?;
        if ptr.is_null() || sz > cap {
            return Ok(0);
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr as *const u8, sz) };
        let mut frames = Vec::with_capacity(2);
        if let Some(dec) = b.dec.lock().unwrap().as_mut() {
            dec.decode_packet(slice, pts_us, &mut frames);
        }
        let n = frames.len() as jint;
        if !frames.is_empty() {
            let (lock, cv) = &b.fifo;
            let mut q = lock.lock().unwrap();
            q.extend(frames);
            cv.notify_all();
        }
        Ok(n)
    });
    outcome.resolve::<jni::errors::LogErrorAndDefault>()
}

#[cfg(feature = "av1")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_drain(_env: EnvUnowned<'_>, _this: JObject<'_>) -> jint {
    let b = av1_bridge();
    let mut frames = Vec::new();
    if let Some(dec) = b.dec.lock().unwrap().as_mut() {
        dec.drain_eof(&mut frames);
    }
    let n = frames.len() as jint;
    if !frames.is_empty() {
        let (lock, cv) = &b.fifo;
        lock.lock().unwrap().extend(frames);
        cv.notify_all();
    }
    n
}

/// The next frame's time in microseconds, waiting up to `timeout_ms`; -1 when none.
#[cfg(feature = "av1")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_peekPts(_env: EnvUnowned<'_>, _this: JObject<'_>, timeout_ms: jint) -> jlong {
    let b = av1_bridge();
    let (lock, cv) = &b.fifo;
    let mut q = lock.lock().unwrap();
    if q.is_empty() && timeout_ms > 0 {
        let (q2, _) = cv.wait_timeout(q, Duration::from_millis(timeout_ms as u64)).unwrap();
        q = q2;
    }
    q.front().map_or(-1, |f| f.pts_us())
}

/// Hands the next frame to the GL thread to show.
#[cfg(feature = "av1")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_present(_env: EnvUnowned<'_>, _this: JObject<'_>) -> jboolean {
    let b = av1_bridge();
    let frame = {
        let (lock, cv) = &b.fifo;
        let mut q = lock.lock().unwrap();
        let f = q.pop_front();
        cv.notify_all();
        f
    };
    match frame {
        Some(f) => {
            *b.pending_gl.lock().unwrap() = Some(f);
            send(Msg::Av1FrameReady);
            true
        }
        None => false,
    }
}

#[cfg(feature = "av1")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_flush(_env: EnvUnowned<'_>, _this: JObject<'_>) {
    let b = av1_bridge();
    if let Some(dec) = b.dec.lock().unwrap().as_mut() {
        dec.flush();
    }
    {
        let (lock, cv) = &b.fifo;
        lock.lock().unwrap().clear();
        cv.notify_all();
    }
    *b.pending_gl.lock().unwrap() = None;
}

#[cfg(feature = "av1")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_Av1Native_close(_env: EnvUnowned<'_>, _this: JObject<'_>) {
    let b = av1_bridge();
    b.abort.store(true, std::sync::atomic::Ordering::SeqCst);
    {
        let (lock, cv) = &b.fifo;
        lock.lock().unwrap().clear();
        cv.notify_all();
    }
    *b.pending_gl.lock().unwrap() = None;
    *b.dec.lock().unwrap() = None;
    send(Msg::Av1Mode(false));
}

/// Reads an AVIF page with the app's own decoder, for when the phone's picture reader can't
/// (Android before 12 has none; others refuse very tall pages, such as MangaDot's 720 by 15,000
/// strips). Answers the width and height as two big-endian 32-bit numbers, then the RGBA
/// pixels; null when it isn't an AVIF file or can't be read.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_AvifPages_nativeDecode(
    mut env: EnvUnowned<'_>,
    _this: JObject<'_>,
    bytes: JByteArray<'_>,
) -> jni::sys::jbyteArray {
    let mut out: jni::sys::jbyteArray = std::ptr::null_mut();
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let data = env.convert_byte_array(&bytes)?;
        match manga_core::avif::decode_avif(&data) {
            Ok((w, h, rgba)) => {
                let mut buf = Vec::with_capacity(8 + rgba.len());
                buf.extend_from_slice(&w.to_be_bytes());
                buf.extend_from_slice(&h.to_be_bytes());
                buf.extend_from_slice(&rgba);
                out = env.byte_array_from_slice(&buf)?.into_raw();
            }
            Err(e) => log::warn!("AVIF page: {e}"),
        }
        Ok(())
    });
    out
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeQrScanned(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    code: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let raw = jstr(env, &code);
        send(Msg::QrScanned(raw));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeOpenLanCodePrompt(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    send(Msg::OpenLanCodePrompt);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_QrScannerActivity_nativeDecodeQr(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    y_plane: JByteArray<'_>,
    width: jint,
    height: jint,
    row_stride: jint,
) -> jni::sys::jstring {
    let mut out: jni::sys::jstring = std::ptr::null_mut();
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        if width <= 0 || height <= 0 || row_stride < width {
            return Ok(());
        }
        let w = width as usize;
        let h = height as usize;
        let stride = row_stride as usize;
        let bytes = env.convert_byte_array(&y_plane)?;
        let Some(need) = (h - 1).checked_mul(stride).and_then(|v| v.checked_add(w)) else {
            return Ok(());
        };
        if bytes.len() < need {
            return Ok(());
        }
        let mut img = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
            bytes[y * stride + x]
        });
        let grids = img.detect_grids();
        let mut fallback = None;
        for grid in grids {
            if let Ok((_meta, content)) = grid.decode() {
                let s = content.trim();
                if s.starts_with("hololan1://") {
                    out = env.new_string(s)?.into_raw();
                    return Ok(());
                }
                if fallback.is_none() && !s.is_empty() {
                    fallback = Some(s.to_string());
                }
            }
        }
        if let Some(s) = fallback {
            out = env.new_string(s)?.into_raw();
        }
        Ok(())
    });
    out
}
