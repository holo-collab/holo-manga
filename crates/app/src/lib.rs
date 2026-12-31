//! Android JNI + Vulkan (`wgpu`) entrypoint for Holo Manga (`dev.mangareader.app`).

#![cfg(target_os = "android")]

use manga_ui::draw_ui;
mod wgpu_surface;
mod holo_video;
mod js_host;
#[cfg(not(feature = "appstore"))]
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
mod vsync;

static DB_WORKER: OnceLock<manga_core::db_worker::DbWorker> = OnceLock::new();
static LAN_CACHE: OnceLock<Arc<holo_sync_client::LanCacheService>> = OnceLock::new();
static CLOUD_CACHE: OnceLock<Arc<holo_sync_client::CloudCacheService>> = OnceLock::new();

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use jni::objects::{Global, JByteArray, JClass, JObject, JString, JValue};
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
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};
use wgpu_surface::WgpuSurface;
use holo_video::HoloAndroidVideo;

enum Msg {
    /// A report from the list-site worker.
    Tracking(holo_track::Event),
    /// A sign-in return address (`holomanga://...`) from the browser.
    TrackerReturn(String),
    /// A website deep link (`holomanga://add-repo`, `holomanga://add-extension`, or sideload `tachiyomi://`/`aniyomi://`).
    DeepLink(String),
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
    DirectOverlay { active: bool, w: u32, h: u32, fps: f32 },
    SubOverlay(Option<holo_rtx_player::engine::SubOverlayFrame>),
    DirectActive(bool),
    HoloPlay { url: String, resume_ms: i64, audio_urls: Vec<String>, audio_names: Vec<String>, start_paused: bool, speed: f32 },
    HosterLoaded { token: String, json: String, error: String },
    SubtitleLoaded { url: String, text: String, error: String },
    /// The subtitle and sound tracks inside the playing file (JSON), from the player.
    FileTracks(String),
    PipMode(bool),
    PipAction(i32),
    ClosePlayer,
    WebViewClosed,
    /// Hostname that triggered a Cloudflare challenge (reported by Android `CloudflareInterceptor`).
    CloudflareHost(String),
    /// Cookies & User-Agent captured from Android's WebView on close, for the JS cookie jar.
    WebViewCookies { url: String, final_url: String, cookies: String, ua: String },
    /// Answers from the in-process QuickJS extension host (`holo-js-host`).
    JsHost(holo_js_host::HostMsg),
    /// Built-in QR scanner decoded a payload.
    QrScanned(String),
    /// Built-in QR scanner completed an offline multi-QR fountain backup stream.
    OfflineQrBackup(Vec<u8>),
    /// Executes the queued offline QR backup restore after the progress modal has painted.
    RunOfflineQrRestore,
    /// User chose "Enter code manually" inside the QR scanner.
    OpenLanCodePrompt,
    /// Secure BLE Nearby Transfer events from `BleNearbyManager.kt`.
    BlePeerFound { id: String, name: String, rssi: i32 },
    BleConnected(usize),
    BleMtuChanged(usize),
    BleRx(Vec<u8>),
    BleError(String),
    BleDisconnected,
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
    /// Android JobScheduler stopped the background update early (time limit / Wi-Fi lost):
    /// checkpoint progress without clearing the resumable cycle and stop in-flight fetches.
    PauseBackgroundUpdate,
    /// Test aid: fill the update errors page with sample causes (nothing saved).
    DebugSampleErrors,
    DebugPlayUrl(String),
    HoloFocus { paused: Option<bool>, volume: Option<f32> },
    SurfaceReady(usize, u64),
    SurfaceDestroyed,
    VideoSurfaceReady(Global<JObject<'static>>),
    VideoSurfaceDestroyed,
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
    NovelChapterLoaded {
        source_id: i64,
        chapter_url: String,
        doc: Option<manga_core::novel::NovelDocument>,
        error: Option<String>,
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
    ClipSaved {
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
    LiveUpdateStatus {
        supported: bool,
        enabled: bool,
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
    /// A reply from the background DB worker (check save / library read).
    Db(manga_core::db_worker::DbReply),
    /// A report from the optional DIY sync worker.
    Sync(holo_sync_client::Event),
}

/// The message's name, for the frame timing log.
fn msg_kind(m: &Msg) -> &'static str {
    match m {
        Msg::Tracking { .. } => "Tracking",
        Msg::Sync { .. } => "Sync",
        Msg::TrackerReturn { .. } => "TrackerReturn",
        Msg::DeepLink { .. } => "DeepLink",
        Msg::TrackingNow { .. } => "TrackingNow",
        Msg::VideosLoaded { .. } => "VideosLoaded",
        Msg::VideoResolved { .. } => "VideoResolved",
        Msg::TorrentStats { .. } => "TorrentStats",
        Msg::PlaybackState { .. } => "PlaybackState",
        Msg::PlaybackError { .. } => "PlaybackError",
        Msg::PlaybackCompleted { .. } => "PlaybackCompleted",
        Msg::VideoFrame { .. } => "VideoFrame",
        Msg::DirectOverlay { .. } => "DirectOverlay",
        Msg::SubOverlay { .. } => "SubOverlay",
        Msg::DirectActive(_) => "DirectActive",
        Msg::HosterLoaded { .. } => "HosterLoaded",
        Msg::SubtitleLoaded { .. } => "SubtitleLoaded",
        Msg::FileTracks { .. } => "FileTracks",
        Msg::HoloPlay { .. } => "HoloPlay",
        Msg::PipMode { .. } => "PipMode",
        Msg::PipAction { .. } => "PipAction",
        Msg::ClosePlayer { .. } => "ClosePlayer",
        Msg::WebViewClosed { .. } => "WebViewClosed",
        Msg::CloudflareHost(_) => "CloudflareHost",
        Msg::WebViewCookies { .. } => "WebViewCookies",
        Msg::JsHost(_) => "JsHost",
        Msg::QrScanned { .. } => "QrScanned",
        Msg::OfflineQrBackup(_) => "OfflineQrBackup",
        Msg::RunOfflineQrRestore => "RunOfflineQrRestore",
        Msg::OpenLanCodePrompt => "OpenLanCodePrompt",
        Msg::BlePeerFound { .. } => "BlePeerFound",
        Msg::BleConnected(_) => "BleConnected",
        Msg::BleMtuChanged(_) => "BleMtuChanged",
        Msg::BleRx(_) => "BleRx",
        Msg::BleError(_) => "BleError",
        Msg::BleDisconnected => "BleDisconnected",
        Msg::OpenTranslations { .. } => "OpenTranslations",
        Msg::PlayerLevels { .. } => "PlayerLevels",
        Msg::Init { .. } => "Init",
        Msg::AutoUpdateNow { .. } => "AutoUpdateNow",
        Msg::PauseBackgroundUpdate { .. } => "PauseBackgroundUpdate",
        Msg::DebugSampleErrors { .. } => "DebugSampleErrors",
        Msg::DebugPlayUrl(_) => "DebugPlayUrl",
        Msg::HoloFocus { .. } => "HoloFocus",
        Msg::SurfaceReady { .. } => "SurfaceReady",
        Msg::SurfaceDestroyed { .. } => "SurfaceDestroyed",
        Msg::VideoSurfaceReady { .. } => "VideoSurfaceReady",
        Msg::VideoSurfaceDestroyed { .. } => "VideoSurfaceDestroyed",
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
        Msg::NovelChapterLoaded { .. } => "NovelChapterLoaded",
        Msg::PageImageLoaded { .. } => "PageImageLoaded",
        Msg::PageProgress { .. } => "PageProgress",
        Msg::PageFailed { .. } => "PageFailed",
        Msg::PageSaved { .. } => "PageSaved",
        Msg::ClipSaved { .. } => "ClipSaved",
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
        Msg::LiveUpdateStatus { .. } => "LiveUpdateStatus",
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
        Msg::Db(manga_core::db_worker::DbReply::CheckSaved(_)) => "CheckSaved",
        Msg::Db(manga_core::db_worker::DbReply::LibraryRead(_)) => "LibraryRead",
    }
}

struct Engine {
    queue: Arc<(Mutex<VecDeque<Msg>>, Condvar)>,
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

use manga_core::time::{local_utc_offset_ms, now_ms};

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
        epoch: u64,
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
            // Hold up to 6 preloaded pages (cur - 1 ..= cur + 4) so preloads ahead of the
            // reader wait patiently until cur catches up instead of being dropped forever.
            let cur = upscale::reader_page();
            while guard.iter().filter(|j| matches!(j, UpscaleJob::Page { .. })).count() >= 6 {
                let victim = guard
                    .iter()
                    .enumerate()
                    .filter_map(|(i, j)| match j {
                        UpscaleJob::Page { page_index, .. } => {
                            let dist = (*page_index - cur).abs();
                            let behind = if *page_index < cur { 1 } else { 0 };
                            Some((i, (dist, behind)))
                        }
                        _ => None,
                    })
                    .max_by_key(|(_, score)| *score)
                    .map(|(i, _)| i);
                let Some(i) = victim else { break };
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

#[cfg(feature = "upscale")]
fn notify_upscale_queue() {
    if let Some(q) = UPSCALE_QUEUE.get() {
        q.1.notify_one();
    }
}

#[cfg(feature = "upscale")]
fn clear_upscale_pages() {
    upscale::bump_reader_epoch();
    if let Some(q) = UPSCALE_QUEUE.get() {
        let (lock, _) = &**q;
        let mut guard = lock.lock().unwrap();
        guard.retain(|j| !matches!(j, UpscaleJob::Page { .. }));
    }
}

#[cfg(not(feature = "upscale"))]
fn enqueue_upscale(_job: UpscaleJob, _priority: bool) {}

#[cfg(not(feature = "upscale"))]
fn clear_upscale_pages() {}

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
                unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) };
                let (lock, cvar) = &*up_clone;
                loop {
                    let job = {
                        let mut q = lock.lock().unwrap();
                        loop {
                            if let Some(pos) = q.iter().position(|j| !matches!(j, UpscaleJob::Page { .. })) {
                                break q.remove(pos);
                            }
                            let epoch = upscale::reader_epoch();
                            let cur = upscale::reader_page();
                            q.retain(|j| match j {
                                UpscaleJob::Page { page_index, epoch: je, .. } => {
                                    *je == epoch && *page_index >= cur - 1 && *page_index <= cur + 6
                                }
                                _ => true,
                            });
                            if q.is_empty() {
                                q = cvar.wait(q).unwrap();
                                continue;
                            }
                            if upscale::is_fast_flinging() {
                                q = cvar.wait_timeout(q, Duration::from_millis(40)).unwrap().0;
                                continue;
                            }
                            let ready_win = if upscale::is_reader_scrolling() { 1 } else { 2 };
                            let best_i = q
                                .iter()
                                .enumerate()
                                .filter_map(|(i, j)| match j {
                                    UpscaleJob::Page { page_index, .. } if (*page_index - cur).abs() <= ready_win => {
                                        let dist = (*page_index - cur).abs();
                                        let behind = if *page_index >= cur { 0 } else { 1 };
                                        Some((i, (dist, behind)))
                                    }
                                    _ => None,
                                })
                                .min_by_key(|(_, score)| *score)
                                .map(|(i, _)| i);
                            if let Some(i) = best_i {
                                break q.remove(i);
                            }
                            // Only preloaded pages ahead of cur (cur+2..=cur+4) remain: hold them until cur catches up.
                            q = cvar.wait_timeout(q, Duration::from_millis(60)).unwrap().0;
                        }
                    };
                    match job {
                        Some(UpscaleJob::Reload) => {
                            let backend = upscale::reload_backend();
                            log::info!("XLSR 4x backend reloaded: {:?}", backend);
                        }
                        Some(UpscaleJob::Page { page_key, page_index, w, h, rgba, use_realesrgan, epoch }) => {
                            if let Some((ow, oh, up)) = upscale::upscale_page_rgba(w, h, &rgba, use_realesrgan, Some(epoch), Some(page_index)) {
                                if upscale::reader_epoch() == epoch {
                                    send(Msg::PageUpscaled { page_key, page_index, w: ow, h: oh, rgba: up });
                                }
                            }
                        }
                        Some(UpscaleJob::Chapter { chapter_id, dir, realesrgan }) => {
                            let t0 = std::time::Instant::now();
                            let result = manga_core::sharpen::sharpen_folder(Path::new(&dir), &mut |w, h, rgba: &[u8]| {
                                upscale::upscale_page_rgba(w, h, rgba, realesrgan, None, None)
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

fn merge_hybrid_sources(apk: &[SourceInfo], js: &[SourceInfo]) -> Vec<SourceInfo> {
    let js_ids: std::collections::HashSet<i64> = js.iter().map(|s| s.id).collect();
    let mut out: Vec<SourceInfo> = apk.iter().filter(|s| !js_ids.contains(&s.id)).cloned().collect();
    out.extend(js.iter().cloned());
    out
}

fn worker_loop(queue: Arc<(Mutex<VecDeque<Msg>>, Condvar)>) {
    // Raise render thread to Android THREAD_PRIORITY_URGENT_DISPLAY (-8) so background
    // extension, cover decode, or ART threads never preempt a 120 Hz frame, while keeping
    // the render thread off high-wattage Prime cores on flagship SoCs (>= 4 fast non-Prime cores).
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, -8) };
    holo_ext_js::stream::pin_android_render_off_prime();
    let native_vsync = vsync::start(&WANT_VSYNC, |ns| send(Msg::Vsync(ns)));
    let mut state = AppState::new(3.0);
    #[cfg(feature = "appstore")]
    {
        // Google Play build uses Local SAF + in-process sandboxed QuickJS extensions only (no APK/DEX loading).
        state.converted_extensions = true;
    }
    #[cfg(not(feature = "appstore"))]
    {
        // Android supports BOTH native `.apk` extensions and in-process `.js` / `.js.gz` extensions.
        state.hybrid_extensions = true;
    }
    // Android now renders video as a wgpu texture via `PagePass` (VIDEO_FRAME), just like iOS & desktop.
    state.video_as_pictures = true;
    let mut js_host: Option<js_host::AndroidJsHost> = None;
    let mut apk_sources: Vec<SourceInfo> = Vec::new();
    let mut js_sources: Vec<SourceInfo> = Vec::new();
    let mut apk_sources_loaded = false;
    let mut js_sources_loaded = false;
    let mut js_source_ids: std::collections::HashSet<i64> = std::collections::HashSet::new();
    let mut apk_versions: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    let mut js_versions: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    let mut js_version_names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut js_checksums: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut js_pkgs: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut db: Option<MangaDb> = None;
    let mut sent_language = String::new();
    let mut activity: Option<Global<JObject<'static>>> = None;
    let mut gfx: Option<WgpuSurface> = None;
    let mut renderer: Option<Renderer> = None;
    let mut page_pass: Option<PagePass> = None;
    let mut batch = Batch::new();
    let mut dirty = false;
    let mut app_data_dir = PathBuf::new();
    // Covers that arrived and wait for their turn into the graphics store.
    let mut pending_covers: std::collections::VecDeque<(String, u32, u32, Vec<u8>)> = std::collections::VecDeque::new();
    let mut pending_pages: std::collections::VecDeque<(String, i32, u32, u32, Vec<u8>)> = std::collections::VecDeque::new();
    let mut last_reader_chapter: Option<(i64, usize)> = None;
    // Native holo-player (wgpu Vulkan + FFmpeg MediaCodec + rav1d AV1 + AAudio + libass).
    let mut holo_video: Option<HoloAndroidVideo> = None;
    let mut pending_holo_play: Option<(String, i64, Vec<String>, Vec<String>, bool, f32)> = None;
    let mut pending_direct_play: Option<(String, i64, Vec<String>, Vec<String>, bool, f32)> = None;
    let mut video_surface: Option<Global<JObject<'static>>> = None;
    let mut direct_overlay_active = false;
    let mut direct_mp_active = false;
    let mut ui_layer_hidden = false;
    let mut last_direct_osd: Option<bool> = None;
    let mut last_direct_sub_gen: u64 = u64::MAX;
    let mut last_sent_video_upscaler = String::new();
    // The refresh rate last asked of the screen (-1: not yet).
    let mut asked_hz = -1f32;
    let mut asked_compat = -1i32;
    // What lists and pages ask the screen for: its fastest rate (0 until the activity says).
    let mut ui_hz = 0f32;
    // Last user/motion activity, used to drop LTPO refresh rate vote when the screen is static.
    let mut last_activity = std::time::Instant::now();
    const IDLE_RATE_DROP: Duration = Duration::from_millis(150);
    // Tracks whether the video player currently requests FLAG_KEEP_SCREEN_ON.
    let mut player_keep_awake = false;
    let clock = std::time::Instant::now();

    // The display's latest frame time not yet used, whether one was asked for, and whether the
    // refresh signal is arriving at all.
    let mut vsync_ns: Option<i64> = None;
    let mut vsync_requested = false;
    let mut vsync_ok = true;
    let mut last_stepped_vsync_ns: i64 = 0;
    // Frame timing for measuring on a phone; off unless `debug.holo.perf` is 1.
    let mut perf = perf::Perf::new();
    let mut tier_guard: Option<manga_platform::AutoTierGuard> = None;
    let mut gpu_key = String::new();
    let mut last_present: Option<std::time::Instant> = None;
    let mut last_tz_poll: Option<std::time::Instant> = None;
    let mut cached_tz_ms: i64 = local_utc_offset_ms();
    loop {
        perf.poll_switch();
        let msgs: Vec<Msg> = {
            let (lock, cvar) = &*queue;
            let asked = perf.now();
            let mut q = lock.lock().unwrap();
            perf.lock_taken(asked);
            let has_surface = gfx.as_ref().is_some_and(|g| g.has_surface());
            if !has_surface {
                // Screen off or app backgrounded: disarm VSync and block with zero timed wakeups.
                WANT_VSYNC.store(false, std::sync::atomic::Ordering::Release);
                vsync_requested = false;
                vsync_ns = None;
                while q.is_empty() {
                    q = cvar.wait(q).unwrap();
                }
            } else {
                let animating = state.spinner_drawn;
                let moving = state.needs_scroll_frame();
                WANT_VSYNC.store(moving, std::sync::atomic::Ordering::Release);
                if moving && !vsync_requested {
                    vsync_requested = (native_vsync && vsync::request())
                        || activity.as_ref().is_some_and(request_vsync);
                }
                if moving && vsync_ok && vsync_ns.is_none() {
                    // Hold the frame for the refresh signal: whatever arrives meanwhile (a cover,
                    // coalesced touch moves) is handled together with it, so every frame is one
                    // refresh and nothing draws a second picture inside the same refresh.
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
                    // A shown indicator, tap/hold deadline, player timer, or foreground auto-sync wakes
                    // the loop at its exact deadline instead of forcing 30–120 FPS redraws while stationary.
                    let auto_sync_wake = if gfx.as_ref().is_some_and(|g| g.has_surface()) {
                        state.auto_sync_wake_ms()
                    } else {
                        None
                    };
                    let spin_wake = [
                        state.indicator_wake_ms(),
                        state.player_tick_wake_ms(),
                        state.tap_wake_ms(),
                        auto_sync_wake,
                    ]
                    .into_iter()
                    .flatten()
                    .min();
                    while q.is_empty() && !dirty && !animating && !moving && spin_wake.is_none() && pending_covers.is_empty() && pending_pages.is_empty() {
                        if asked_hz > 0.0 && asked_compat == 0 {
                            let rem = IDLE_RATE_DROP.saturating_sub(last_activity.elapsed());
                            if rem.is_zero() {
                                break;
                            }
                            q = cvar.wait_timeout(q, rem).unwrap().0;
                            if last_activity.elapsed() >= IDLE_RATE_DROP {
                                break;
                            }
                        } else {
                            q = cvar.wait(q).unwrap();
                        }
                    }
                    // When a continuous finger drag or pinch wakes us inside the current refresh
                    // period (120–240 Hz touch digitizer), coalesce moves until the next display
                    // VSync instead of over-rendering 2x faster than the screen or stalling in
                    // vkAcquireNextImageKHR. Immediate edges (down/up/cancel/back) never wait.
                    let is_drag_only = |q: &VecDeque<Msg>| {
                        !q.is_empty()
                            && q.iter().any(|m| matches!(m, Msg::Touch { kind: 1, .. } | Msg::Pinch { phase: 1, .. }))
                            && !q.iter().any(|m| {
                                matches!(
                                    m,
                                    Msg::Vsync(_)
                                        | Msg::TouchUp { .. }
                                        | Msg::Touch { kind: 0 | 2 | 3, .. }
                                        | Msg::Pinch { phase: 0 | 2, .. }
                                        | Msg::SurfaceDestroyed
                                        | Msg::Back
                                )
                            })
                    };
                    let pace_legacy_gl_60 = gfx.as_ref().is_some_and(|g| g.has_surface() && g.wgpu_host().is_none()) && ui_hz > 90.0;
                    if pace_legacy_gl_60
                        && !moving
                        && state.touch.active
                        && let Some(lp) = last_present
                        && lp.elapsed() < Duration::from_micros(14_500)
                        && !q.is_empty()
                        && !q.iter().any(|m| {
                            matches!(
                                m,
                                Msg::TouchUp { .. }
                                    | Msg::Touch { kind: 0 | 2 | 3, .. }
                                    | Msg::Pinch { phase: 0 | 2, .. }
                                    | Msg::SurfaceDestroyed
                                    | Msg::Back
                            )
                        })
                    {
                        let deadline = lp + Duration::from_micros(15_000);
                        while !q.iter().any(|m| {
                            matches!(
                                m,
                                Msg::TouchUp { .. }
                                    | Msg::Touch { kind: 0 | 2 | 3, .. }
                                    | Msg::Pinch { phase: 0 | 2, .. }
                                    | Msg::SurfaceDestroyed
                                    | Msg::Back
                            )
                        }) {
                            let left = deadline.saturating_duration_since(std::time::Instant::now());
                            if left.is_zero() {
                                break;
                            }
                            q = cvar.wait_timeout(q, left).unwrap().0;
                        }
                    } else if !moving
                        && vsync_ok
                        && vsync_ns.is_none()
                        && state.touch.active
                        && last_present.is_some_and(|p| p.elapsed() < Duration::from_millis(20))
                        && is_drag_only(&q)
                    {
                        WANT_VSYNC.store(true, std::sync::atomic::Ordering::Release);
                        if !vsync_requested {
                            vsync_requested = (native_vsync && vsync::request())
                                || activity.as_ref().is_some_and(request_vsync);
                        }
                        let deadline = std::time::Instant::now() + Duration::from_millis(20);
                        while is_drag_only(&q) {
                            let left = deadline.saturating_duration_since(std::time::Instant::now());
                            if left.is_zero() {
                                break;
                            }
                            q = cvar.wait_timeout(q, left).unwrap().0;
                        }
                        WANT_VSYNC.store(false, std::sync::atomic::Ordering::Release);
                    }
                    let has_pending_uploads = !pending_pages.is_empty() || (!pending_covers.is_empty() && !moving);
                    if q.is_empty() && !dirty && !moving {
                        if has_pending_uploads {
                            let (q2, _) = cvar.wait_timeout(q, Duration::from_millis(4)).unwrap();
                            q = q2;
                            dirty = true;
                        } else if animating || spin_wake.is_some() {
                            let mut wait = if animating {
                                33
                            } else if let Some(at) = spin_wake {
                                at.saturating_sub(now_ms().max(0) as u64).clamp(1, 60_000)
                            } else {
                                120
                            };
                            if let Some(at) = spin_wake {
                                wait = wait.min(at.saturating_sub(now_ms().max(0) as u64).max(1));
                            }
                            let (q2, _) = cvar.wait_timeout(q, Duration::from_millis(wait)).unwrap();
                            q = q2;
                        }
                    }
                }
                if animating {
                    dirty = true;
                }
            }
            q.drain(..).collect()
        };
        perf.begin();
        state.clock_ms = now_ms().max(0) as u64;
        if last_tz_poll.is_none_or(|t| t.elapsed() >= Duration::from_secs(30)) {
            cached_tz_ms = local_utc_offset_ms();
            last_tz_poll = Some(std::time::Instant::now());
        }
        state.tz_offset_ms = cached_tz_ms;
        if state.tick_indicator(state.clock_ms) {
            dirty = true;
        }
        if let Some(d) = db.as_ref()
            && state.check_sync_stall(state.clock_ms, d)
        {
            dirty = true;
        }
        if gfx.as_ref().is_some_and(|g| g.has_surface())
            && let Some(d) = db.as_ref()
        {
            state.tick_auto_sync(state.clock_ms, d);
        }
        if state.tick_taps(state.clock_ms) {
            dirty = true;
        }
        if state.player_wants_tick() {
            let shown = state.player_osd_visible();
            let had_hud = state.player.as_ref().is_some_and(|p| p.hud.is_some());
            let had_note = state.player.as_ref().is_some_and(|p| p.note.is_some());
            let had_lock_hint = state.player.as_ref().is_some_and(|p| p.locked && state.clock_ms < p.lock_hint_until);
            state.player_tick(state.clock_ms);
            let now_hud = state.player.as_ref().is_some_and(|p| p.hud.is_some());
            let now_note = state.player.as_ref().is_some_and(|p| p.note.is_some());
            let now_lock_hint = state.player.as_ref().is_some_and(|p| p.locked && state.clock_ms < p.lock_hint_until);
            if shown != state.player_osd_visible()
                || had_hud != now_hud
                || had_note != now_note
                || had_lock_hint != now_lock_hint
            {
                dirty = true;
            }
        }

        for msg in msgs {
            let kind = msg_kind(&msg);
            let msg_t = perf.now();
            let mut msg_note = String::new();
            match msg {
                Msg::Init { data_dir, density, text_scale, activity: act, background } => {
                    let _ = APP_DATA_DIR.set(data_dir.clone());
                    app_data_dir = data_dir.clone();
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
                    state.check_writes_elsewhere = on_file
                        && (DB_WORKER.get().is_some()
                            || manga_core::db_worker::DbWorker::start(&db_path, |r| send(Msg::Db(r)))
                                .is_some_and(|w| DB_WORKER.set(w).is_ok()));
                    // Who is signed in is read from the account files; no thread, no network.
                    state.on_tracking_start(&data_dir, holo_track::clients::usable(holo_track::Platform::Phone), &opened);
                    tracking::init(&data_dir);
                    sync::init(&data_dir);
                    holo_securedns::set(state.settings.secure_dns_mode, state.settings.secure_dns_provider);
                    if js_host.is_none() {
                        apk_sources_loaded = false;
                        js_sources_loaded = false;
                        let native_net: Option<Arc<dyn holo_ext_js::net::Net>> = clone_activity(activity.as_ref())
                            .map(|act| Arc::new(AndroidOkHttpNet { act }) as Arc<dyn holo_ext_js::net::Net>);
                        let host = js_host::AndroidJsHost::start(&data_dir, native_net, Arc::new(|m| send(Msg::JsHost(m))));
                        host.set_device_name(android_device_name());
                        let _ = LAN_CACHE.set(host.lan_cache());
                        let _ = CLOUD_CACHE.set(host.cloud_cache());
                        host.load_installed();
                        js_host = Some(host);
                    }
                    if !background {
                        state.sync_startup_probe(&opened);
                        state.emit_lan_cache_config(None);
                        state.cmds.push(AppCmd::UpdateCachePolicy {
                            pool_mb: state.settings.cache_pool_mb,
                            ttl_days: state.settings.cache_ttl_days,
                        });
                        state.cmds.push(AppCmd::RefreshCacheStatus);
                    }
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
                Msg::DebugPlayUrl(url) => {
                    let manga = MangaItem { title: "Test video".into(), ..Default::default() };
                    let eps = vec![ChapterItem { name: "Episode 1".into(), url: "test1".into(), chapter_number: 1.0, ..Default::default() }];
                    state.open_player(manga, eps, 0);
                    state.cmds.retain(|c| matches!(c, AppCmd::PlayerScreen { .. }));
                    let json = serde_json::json!([{
                        "name": "Test",
                        "lazy": false,
                        "token": "",
                        "videos": [{
                            "token": format!("{}0|0", manga_core::player::LOCAL_TOKEN),
                            "title": "Test",
                            "url": url,
                            "preferred": true,
                            "headers": {},
                            "subtitles": [],
                            "audio": []
                        }]
                    }]);
                    state.on_videos_loaded(&json.to_string(), "");
                    dirty = true;
                }
                Msg::Tracking(ev) => {
                    let idle = matches!(ev, holo_track::Event::Idle);
                    if let Some(d) = db.as_ref() {
                        state.on_tracking_event(ev, d);
                    }
                    if idle && let Some(act) = activity.as_ref() {
                        tracking::report_idle(act, state.tracking.waiting > 0);
                    }
                    if !idle {
                        dirty = true;
                    }
                }
                Msg::Sync(ev) => {
                    let is_auto_noop_candidate = matches!(
                        ev,
                        holo_sync_client::Event::Synced { manual: false, is_restore: false, .. }
                    );
                    state.needs_redraw = false;
                    if let Some(d) = db.as_ref() {
                        state.on_sync_event(ev, d);
                    }
                    if !is_auto_noop_candidate || state.needs_redraw {
                        dirty = true;
                    }
                }
                Msg::TrackerReturn(url) => {
                    state.on_tracking_return(url);
                    dirty = true;
                }
                Msg::DeepLink(url) => {
                    if let Some(d) = db.as_ref() {
                        if state.on_deep_link(&url, !cfg!(feature = "appstore"), d) {
                            dirty = true;
                        }
                    }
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
                Msg::PauseBackgroundUpdate => {
                    if let Some(d) = db.as_ref() {
                        state.pause_library_sync_for_background(now_ms(), d);
                        dirty = true;
                    }
                }
                Msg::SurfaceReady(win_ptr, surf_gen) => {
                    if surf_gen != SURFACE_GEN.load(std::sync::atomic::Ordering::Acquire) {
                        log::info!("skipping stale SurfaceReady (gen={surf_gen})");
                        let stale = win_ptr as *mut ANativeWindow;
                        if !stale.is_null() {
                            unsafe { ndk_sys::ANativeWindow_release(stale) };
                        }
                        continue;
                    }
                    state.touch_sync_progress(now_ms().max(0) as u64);
                    if let Some(d) = db.as_ref() {
                        state.on_app_foreground(now_ms().max(0) as u64, d);
                    }
                    let ptr = win_ptr as *mut ANativeWindow;
                    asked_hz = -1.0;
                    asked_compat = -1;
                    last_activity = std::time::Instant::now();
                    if !ptr.is_null() {
                        let res = unsafe {
                            match gfx.as_mut() {
                                Some(g) => g.resume(ptr),
                                None => {
                                    // Temporarily restore normal nice=0 while creating the Vulkan
                                    // device so driver-internal worker threads do not inherit -8.
                                    libc::setpriority(libc::PRIO_PROCESS, 0, 0);
                                    let r = WgpuSurface::new(ptr).map(|g| gfx = Some(g));
                                    libc::setpriority(libc::PRIO_PROCESS, 0, -8);
                                    r
                                }
                            }
                        };
                        if let Err(e) = res {
                            log::error!("WgpuSurface error: {e}");
                        }
                        if let Some(g) = gfx.as_mut().filter(|g| g.has_surface()) {
                            let (w, h) = g.size();
                            // Avoid double-vsync stalls on DISABLE_TRIPLE_BUFFERING GLES3 devices
                            // when native AChoreographer already paces frames to the display refresh.
                            let _ = g.set_swap_interval(if native_vsync { 0 } else { 1 });
                            state.graphics_name = g.graphics_label();
                            if g.wgpu_host().is_none() {
                                use manga_core::ui::Lacks;
                                if !state.platform_lacks.contains(&Lacks::WgpuVideoShaders) {
                                    state.platform_lacks.push(Lacks::WgpuVideoShaders);
                                }
                                if matches!(state.settings.player_upscaler.as_str(), "anime4k" | "nis") {
                                    state.settings.player_upscaler = "gsr".into();
                                }
                            }
                            state.width = w.max(1) as f32;
                            state.height = h.max(1) as f32;
                            if state.window_width != state.width {
                                // The whole screen's width: the page beside the side rail is laid out in what it leaves.
                                state.set_window_width(state.width);
                            }
                            if renderer.is_none() {
                                let max_tex = manga_platform::gpu::max_texture_size(g.gl()).max(2048);
                                let cfg = RendererConfig {
                                    // Start at 4096×1024 (16 MiB, ~105 covers) and grow vertically
                                    // on demand up to 8192 so Reader VRAM doesn't carry 48 MiB of
                                    // unused cover-atlas space.
                                    image_atlas: (4096.min(max_tex), 1024.min(max_tex)),
                                    image_atlas_max_h: 8192.min(max_tex),
                                    ..RendererConfig::GALLERY
                                };
                                renderer = Some(Renderer::new(g.gl(), cfg));
                            }
                            if page_pass.is_none() {
                                page_pass = Some(PagePass::new(g.gl()));
                            }
                            if let Some(hv) = holo_video.as_ref() {
                                hv.set_size(w.max(1) as u32, h.max(1) as u32);
                                hv.set_background(false);
                            }
                            if let Some(lc) = LAN_CACHE.get() {
                                lc.set_background(false);
                            }
                            if let Some(cc) = CLOUD_CACHE.get() {
                                cc.set_background(false);
                            }
                            if let Some((url, resume_ms, audio_urls, audio_names, start_paused, speed)) = pending_holo_play.take() {
                                if let Some(act) = activity.as_ref()
                                    && last_sent_video_upscaler != state.settings.player_upscaler
                                {
                                    last_sent_video_upscaler = state.settings.player_upscaler.clone();
                                    set_video_upscaler(act, &last_sent_video_upscaler);
                                }
                                let anime4k = state.settings.player_upscaler == "anime4k";
                                let smooth = state.settings.player_smooth > 0;
                                let want_direct = wants_direct_video_surface(&state, g.wgpu_host().is_some());
                                if want_direct {
                                    if let Some(vs) = video_surface.as_ref().and_then(clone_jobject) {
                                        let hv = HoloAndroidVideo::start(
                                            g.wgpu_host(),
                                            Some(vs),
                                            url,
                                            resume_ms,
                                            audio_urls,
                                            audio_names,
                                            (w.max(1) as u32, h.max(1) as u32),
                                            app_data_dir.join("subtitles"),
                                            anime4k,
                                            smooth,
                                            ui_hz,
                                            forward_holo_note,
                                        );
                                        if start_paused {
                                            hv.pause(true);
                                        }
                                        if (speed - 1.0).abs() > 0.01 {
                                            hv.speed(speed);
                                        }
                                        holo_video = Some(hv);
                                    } else {
                                        pending_direct_play = Some((url, resume_ms, audio_urls, audio_names, start_paused, speed));
                                        if let Some(act) = activity.as_ref() {
                                            set_video_overlay(act, true, 0, 0, 0.0);
                                        }
                                    }
                                } else {
                                    if let Some(act) = activity.as_ref() {
                                        set_video_overlay(act, false, 0, 0, 0.0);
                                    }
                                    let hv = HoloAndroidVideo::start(
                                        g.wgpu_host(),
                                        None,
                                        url,
                                        resume_ms,
                                        audio_urls,
                                        audio_names,
                                        (w.max(1) as u32, h.max(1) as u32),
                                        app_data_dir.join("subtitles"),
                                        anime4k,
                                        smooth,
                                        ui_hz,
                                        forward_holo_note,
                                    );
                                    if start_paused {
                                        hv.pause(true);
                                    }
                                    if (speed - 1.0).abs() > 0.01 {
                                        hv.speed(speed);
                                    }
                                    holo_video = Some(hv);
                                }
                            } else if let Some((url, resume_ms, audio_urls, audio_names, start_paused, speed)) = pending_direct_play.take() {
                                if let Some(vs) = video_surface.as_ref().and_then(clone_jobject) {
                                    let anime4k = state.settings.player_upscaler == "anime4k";
                                    let smooth = state.settings.player_smooth > 0;
                                    let hv = HoloAndroidVideo::start(
                                        g.wgpu_host(),
                                        Some(vs),
                                        url,
                                        resume_ms,
                                        audio_urls,
                                        audio_names,
                                        (w.max(1) as u32, h.max(1) as u32),
                                        app_data_dir.join("subtitles"),
                                        anime4k,
                                        smooth,
                                        ui_hz,
                                        forward_holo_note,
                                    );
                                    if start_paused {
                                        hv.pause(true);
                                    }
                                    let eff_speed = if (speed - 1.0).abs() > 0.01 {
                                        speed
                                    } else {
                                        state.player.as_ref().map_or(1.0, |p| p.speed)
                                    };
                                    if (eff_speed - 1.0).abs() > 0.01 {
                                        hv.speed(eff_speed);
                                    }
                                    holo_video = Some(hv);
                                } else {
                                    pending_direct_play = Some((url, resume_ms, audio_urls, audio_names, start_paused, speed));
                                    if let Some(act) = activity.as_ref() {
                                        set_video_overlay(act, true, 0, 0, 0.0);
                                    }
                                }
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
                    if playing != player_keep_awake {
                        player_keep_awake = playing;
                        if let Some(act) = activity.as_ref() {
                            set_player_keep_screen_on(act, playing);
                        }
                    }
                    if let Some(d) = db.as_ref()
                        && state.on_playback_state(playing, buffering, pos_ms, dur_ms, w, h, d)
                    {
                        dirty = true;
                    }
                }
                Msg::PlaybackError(m) => {
                    state.on_playback_error(&m);
                    dirty = true;
                }
                Msg::PlaybackCompleted => {
                    if player_keep_awake {
                        player_keep_awake = false;
                        if let Some(act) = activity.as_ref() {
                            set_player_keep_screen_on(act, false);
                        }
                    }
                    if let Some(d) = db.as_ref() {
                        state.on_playback_completed(d);
                    }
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
                Msg::CloudflareHost(host) => {
                    state.note_cloudflare_host(&host);
                    if let Some(d) = db.as_ref() {
                        state.save_settings_if_changed(d);
                    }
                    dirty = true;
                }
                Msg::WebViewCookies { url, final_url, cookies, ua } => {
                    if let Some(jh) = js_host.as_ref() {
                        jh.import_webview_cookies(&url, &final_url, &cookies, &ua);
                    }
                    if state.on_browser_check_done(&url) {
                        dirty = true;
                    }
                }
                Msg::JsHost(hm) => {
                    use holo_js_host::HostMsg;
                    match hm {
                        HostMsg::Sources(list) => {
                            js_sources_loaded = true;
                            js_source_ids = list.iter().map(|s| s.id).collect();
                            js_sources = list;
                            state.on_sources_loaded(merge_hybrid_sources(&apk_sources, &js_sources));
                            state.sources_loaded = js_sources_loaded && (cfg!(feature = "appstore") || apk_sources_loaded);
                            if let Some(d) = db.as_ref() {
                                state.flush_pending_auto_update(now_ms() / 1000, d);
                                state.save_settings_if_changed(d);
                            }
                            dirty = true;
                        }
                        HostMsg::Versions(codes, names, checksums) => {
                            js_pkgs = codes.keys().cloned().collect();
                            js_versions = codes;
                            js_version_names = names;
                            js_checksums = checksums;
                            state.on_hybrid_installed_versions(
                                apk_versions.clone(),
                                js_versions.clone(),
                                js_version_names.clone(),
                                js_checksums.clone(),
                            );
                            dirty = true;
                        }
                        HostMsg::Repo(repo_url, res) => {
                            match res {
                                Ok(mut list) => {
                                    if let Some(d) = db.as_ref() {
                                        state.on_repo_list_loaded(&repo_url, list, d, AppState::repo_now());
                                        state.remember_repo_sides(d);
                                        state.save_settings_if_changed(d);
                                    } else {
                                        let key = repo_url.trim().trim_end_matches('/').to_string();
                                        for e in &mut list {
                                            e.repo_url = key.clone();
                                        }
                                        state.merge_repo_extensions(list);
                                    }
                                    state.on_setup_repo_loaded(&repo_url, None);
                                }
                                Err(err) if err == manga_core::ui::REPO_INCOMPATIBLE_MARKER => {
                                    state.on_repo_incompatible(&repo_url, db.as_ref());
                                }
                                Err(err) => {
                                    state.on_setup_repo_loaded(&repo_url, Some(err.clone()));
                                    state.toast(manga_core::i18n::interpolate(state.tr("Repo error: {error}"), &[("error", &err)]));
                                }
                            }
                            dirty = true;
                        }
                        HostMsg::RepoMeta(url, json) => {
                            if let Some(d) = db.as_ref() {
                                state.on_repo_meta(&url, &json, d);
                            }
                        }
                        HostMsg::Installed { pkg, ok, msg } => {
                            state.on_extension_installed(&pkg, ok, &msg);
                            dirty = true;
                        }
                        HostMsg::Removed { pkg, ok, msg } => {
                            state.on_extension_removed(&pkg, ok, &msg);
                            dirty = true;
                        }
                        HostMsg::Feed { source_id, page, items, more, err } => {
                            if let Some(d) = db.as_ref() {
                                state.on_source_feed_loaded(source_id, page, items, more, err, d);
                                dirty = true;
                            }
                        }
                        HostMsg::GlobalSearch { source_id, query, items, err } => {
                            state.on_global_search_loaded(source_id, &query, items, err);
                            dirty = true;
                        }
                        HostMsg::Details { item, err } => {
                            if let Some(d) = db.as_ref() {
                                state.on_manga_details_loaded(*item, err, d);
                                dirty = true;
                            }
                        }
                        HostMsg::Chapters { source_id, url, chapters, err } => {
                            if let Some(d) = db.as_ref() {
                                state.on_chapters_loaded(source_id, &url, chapters, err, now_ms(), d);
                                if !matches!(state.screen, Screen::Reader | Screen::NovelReader | Screen::Player) {
                                    dirty = true;
                                }
                            }
                        }
                        HostMsg::PageList { source_id, url, pages, err } => {
                            if let Some(d) = db.as_ref() {
                                state.on_page_list_loaded(source_id, &url, pages, err, now_ms(), d);
                                dirty = true;
                            }
                        }
                        HostMsg::NovelChapter { source_id, url, doc, err } => {
                            state.on_novel_chapter_loaded(source_id, url, doc, err);
                            dirty = true;
                        }
                        HostMsg::Page { key, index, w, h, rgba } => {
                            state.on_page_arrived(&key, index);
                            let cur_pg = state.reader.as_ref().map(|r| r.current_page as i32).unwrap_or(0);
                            if let Some(d) = db.as_ref() {
                                state.on_page_size(&key, index, w, h, d);
                            }
                            if state.reader.is_some() && state.settings.npu_upscale && w > 0 && h > 0 && w.max(h) < 2600 && !state.reader_chapter_presharpened() {
                                let prio = (index - cur_pg).abs() <= 2;
                                #[cfg(feature = "upscale")]
                                let epoch = upscale::reader_epoch();
                                #[cfg(not(feature = "upscale"))]
                                let epoch = 0;
                                enqueue_upscale(
                                    UpscaleJob::Page {
                                        page_key: key.clone(),
                                        page_index: index,
                                        w,
                                        h,
                                        rgba: rgba.clone(),
                                        use_realesrgan: state.settings.npu_model_realesrgan,
                                        epoch,
                                    },
                                    prio,
                                );
                            }
                            pending_pages.push_back((key, index, w, h, rgba));
                            dirty = true;
                        }
                        HostMsg::PageFailed { key, index, err } => {
                            state.on_page_failed(&key, index, err);
                            dirty = true;
                        }
                        HostMsg::Cover { key, w, h, rgba } => {
                            pending_covers.push_back((key, w, h, rgba));
                        }
                        HostMsg::DownloadProgress { chapter_id, done, total } => {
                            if state.on_chapter_download_progress(chapter_id, done, total)
                                && !matches!(state.screen, Screen::Reader | Screen::NovelReader | Screen::Player)
                            {
                                dirty = true;
                            }
                        }
                        HostMsg::DownloadDone { chapter_id, dir, err } => {
                            if let Some(d) = db.as_ref() {
                                state.on_chapter_download_done(chapter_id, dir, err, d);
                                dirty = true;
                            }
                        }
                        HostMsg::Filters { source_id, json } => {
                            state.on_source_filters_loaded(source_id, &json);
                            dirty = true;
                        }
                        HostMsg::Videos { json, err } => {
                            state.on_videos_loaded(&json, &err);
                            dirty = true;
                        }
                        HostMsg::Hoster { token, json, err } => {
                            state.on_hoster_loaded(&token, &json, &err);
                            dirty = true;
                        }
                        HostMsg::Resolved { token, json, err } => {
                            state.on_video_resolved_for(&token, &json, &err);
                            dirty = true;
                        }
                        HostMsg::Subtitle { url, text, err } => {
                            state.on_subtitle_loaded(&url, &text, &err);
                            dirty = true;
                        }
                        HostMsg::Settings { source_id, json, err } => {
                            if !err.is_empty() {
                                state.toast(err);
                            } else {
                                let name = state
                                    .sources
                                    .iter()
                                    .find(|s| s.id == source_id)
                                    .map(|s| s.name.clone())
                                    .unwrap_or_else(|| "Extension".into());
                                state.on_source_settings(source_id, &name, &json);
                            }
                            dirty = true;
                        }
                        HostMsg::OpenPage { url, title } => {
                            state.cmds.push(AppCmd::OpenWebView { url, title });
                            dirty = true;
                        }
                        HostMsg::CacheStatus { used_bytes, files, lan_key_set, lan, cloud } => {
                            state.on_cache_status(used_bytes, files, lan_key_set, lan, cloud);
                            if matches!(
                                state.screen,
                                Screen::Settings | Screen::SettingsSub(manga_core::ui::SettingsSection::DataStorage)
                            ) {
                                dirty = true;
                            }
                        }
                        HostMsg::Toast(msg) => {
                            state.toast(msg);
                            dirty = true;
                        }
                    }
                }
                Msg::QrScanned(code) => {
                    if let Some(d) = db.as_ref() {
                        state.on_qr_scanned(code, d);
                        dirty = true;
                    }
                }
                Msg::OfflineQrBackup(bytes) => {
                    state.begin_offline_qr_restore(bytes);
                    dirty = true;
                    // Let the GPU paint the "Restoring offline backup..." progress dialog first,
                    // then run the SQLite restore so the user always sees immediate progress feedback.
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(90));
                        send(Msg::RunOfflineQrRestore);
                    });
                }
                Msg::RunOfflineQrRestore => {
                    if let Some(d) = db.as_mut() {
                        state.run_offline_qr_restore(d);
                        dirty = true;
                    }
                }
                Msg::OpenLanCodePrompt => {
                    state.open_lan_code_prompt();
                    dirty = true;
                }
                Msg::BlePeerFound { id, name, rssi } => {
                    state.on_ble_peer_found(id, name, rssi);
                    dirty = true;
                }
                Msg::BleConnected(mtu) => {
                    state.on_ble_connected(mtu);
                    dirty = true;
                }
                Msg::BleMtuChanged(mtu) => {
                    state.on_ble_mtu_changed(mtu);
                }
                Msg::BleRx(data) => {
                    if let Some(d) = db.as_ref() {
                        state.on_ble_rx(&data, now_ms().max(0) as u64, d);
                        dirty = true;
                    }
                }
                Msg::BleError(msg) => {
                    state.on_ble_error(msg);
                    dirty = true;
                }
                Msg::BleDisconnected => {
                    state.on_ble_disconnected();
                    dirty = true;
                }
                Msg::OpenTranslations => {
                    if let Some(d) = db.as_ref()
                        && state.screen != Screen::Translations
                        && state.screen != Screen::Reader
                        && state.screen != Screen::NovelReader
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
                Msg::HosterLoaded { token, json, error } => {
                    state.on_hoster_loaded(&token, &json, &error);
                    dirty = true;
                }
                Msg::PlayerLevels { volume, brightness } => {
                    state.on_player_levels(volume, brightness);
                }
                Msg::VideoFrame => {
                    dirty = true;
                }
                Msg::DirectOverlay { active, w, h, fps } => {
                    direct_overlay_active = active;
                    if active {
                        state.video_as_pictures = false;
                        state.hw_video_size = (w, h);
                        if let Some(g) = gfx.as_mut() {
                            g.set_transparent(true);
                            if let Some(pp) = page_pass.as_mut() {
                                pp.remove(g.gl(), draw_ui::VIDEO_FRAME);
                            }
                        }
                        if let Some(act) = activity.as_ref() {
                            set_video_overlay(act, true, w as i32, h as i32, fps);
                        }
                    } else {
                        ui_layer_hidden = false;
                        state.video_as_pictures = true;
                        state.hw_video_size = (0, 0);
                        state.sub_overlay_rect = None;
                        if let Some(g) = gfx.as_mut() {
                            g.set_transparent(false);
                            if let Some(pp) = page_pass.as_mut() {
                                pp.remove(g.gl(), draw_ui::SUBTITLE_FRAME);
                            }
                        }
                        if let Some(act) = activity.as_ref() {
                            set_ui_layer_visible(act, true);
                            set_video_overlay(act, false, 0, 0, 0.0);
                        }
                    }
                    dirty = true;
                }
                Msg::SubOverlay(opt_sub) => {
                    if let (Some(g), Some(pp)) = (gfx.as_ref().filter(|g| g.has_surface()), page_pass.as_mut()) {
                        match opt_sub {
                            Some(sub) if sub.w > 0 && sub.h > 0 && !sub.rgba.is_empty() => {
                                pp.video_frame(g.gl(), draw_ui::SUBTITLE_FRAME, sub.w, sub.h, &sub.rgba);
                                state.sub_overlay_rect = Some(sub.norm_rect);
                            }
                            _ => {
                                pp.remove(g.gl(), draw_ui::SUBTITLE_FRAME);
                                state.sub_overlay_rect = None;
                            }
                        }
                    }
                    dirty = true;
                }
                Msg::DirectActive(on) => {
                    direct_mp_active = on;
                    last_direct_osd = None;
                    last_direct_sub_gen = u64::MAX;
                    if on {
                        holo_video = None;
                        pending_holo_play = None;
                        pending_direct_play = None;
                    }
                    dirty = true;
                }
                Msg::VideoSurfaceReady(surf) => {
                    video_surface = Some(surf);
                    let reopen_direct = if pending_direct_play.is_none()
                        && state.screen == Screen::Player
                        && holo_video.as_ref().is_some_and(|hv| hv.uses_direct_surface())
                    {
                        holo_video.take().map(|old_hv| {
                            let pos_ms = state.player.as_ref().map_or(0, |p| p.position_ms);
                            let paused = state.player.as_ref().is_some_and(|p| !p.playing);
                            let speed = state.player.as_ref().map_or(1.0, |p| p.speed);
                            (old_hv.source_url().to_string(), pos_ms, old_hv.audio_urls().to_vec(), old_hv.audio_names().to_vec(), paused, speed)
                        })
                    } else {
                        None
                    };
                    if let Some((url, resume_ms, audio_urls, audio_names, start_paused, speed)) = pending_direct_play.take().or(reopen_direct) {
                        if let (Some(g), Some(pp)) = (gfx.as_mut().filter(|g| g.has_surface()), page_pass.as_mut()) {
                            pp.remove(g.gl(), draw_ui::VIDEO_FRAME);
                            pp.remove(g.gl(), draw_ui::SUBTITLE_FRAME);
                            let (w, h) = g.size();
                            let anime4k = state.settings.player_upscaler == "anime4k";
                            let smooth = state.settings.player_smooth > 0;
                            let vs = video_surface.as_ref().and_then(clone_jobject);
                            log::info!(
                                "holo-player Android starting on direct SurfaceView (wgpu={}): {}",
                                g.wgpu_host().is_some(),
                                url.chars().take(120).collect::<String>()
                            );
                            let hv = HoloAndroidVideo::start(
                                g.wgpu_host(),
                                vs,
                                url,
                                resume_ms,
                                audio_urls,
                                audio_names,
                                (w.max(1) as u32, h.max(1) as u32),
                                app_data_dir.join("subtitles"),
                                anime4k,
                                smooth,
                                ui_hz,
                                forward_holo_note,
                            );
                            if start_paused {
                                hv.pause(true);
                            }
                            let eff_speed = if (speed - 1.0).abs() > 0.01 {
                                speed
                            } else {
                                state.player.as_ref().map_or(1.0, |p| p.speed)
                            };
                            if (eff_speed - 1.0).abs() > 0.01 {
                                hv.speed(eff_speed);
                            }
                            holo_video = Some(hv);
                            dirty = true;
                        } else {
                            pending_direct_play = Some((url, resume_ms, audio_urls, audio_names, start_paused, speed));
                        }
                    }
                }
                Msg::VideoSurfaceDestroyed => {
                    video_surface = None;
                    if let Some(hv) = holo_video.as_ref()
                        && hv.uses_direct_surface()
                    {
                        if state.screen == Screen::Player {
                            let pos_ms = state.player.as_ref().map_or(0, |p| p.position_ms);
                            let paused = state.player.as_ref().is_none_or(|p| !p.playing);
                            let speed = state.player.as_ref().map_or(1.0, |p| p.speed);
                            pending_direct_play = Some((
                                hv.source_url().to_string(),
                                pos_ms,
                                hv.audio_urls().to_vec(),
                                hv.audio_names().to_vec(),
                                paused,
                                speed,
                            ));
                        }
                        holo_video = None;
                    }
                    if direct_overlay_active {
                        direct_overlay_active = false;
                        state.video_as_pictures = true;
                        state.hw_video_size = (0, 0);
                        state.sub_overlay_rect = None;
                        if let Some(g) = gfx.as_mut() {
                            g.set_transparent(false);
                            if let Some(pp) = page_pass.as_mut() {
                                pp.remove(g.gl(), draw_ui::SUBTITLE_FRAME);
                            }
                        }
                        dirty = true;
                    }
                }
                Msg::HoloPlay { url, resume_ms, audio_urls, audio_names, start_paused, speed } => {
                    direct_mp_active = false;
                    last_direct_osd = None;
                    last_direct_sub_gen = u64::MAX;
                    holo_video = None;
                    pending_direct_play = None;
                    if direct_overlay_active {
                        direct_overlay_active = false;
                        state.video_as_pictures = true;
                        state.hw_video_size = (0, 0);
                        state.sub_overlay_rect = None;
                        if let Some(g) = gfx.as_mut() {
                            g.set_transparent(false);
                        }
                    }
                    if let (Some(g), Some(pp)) = (gfx.as_mut().filter(|g| g.has_surface()), page_pass.as_mut()) {
                        if let Some(act) = activity.as_ref()
                            && last_sent_video_upscaler != state.settings.player_upscaler
                        {
                            last_sent_video_upscaler = state.settings.player_upscaler.clone();
                            set_video_upscaler(act, &last_sent_video_upscaler);
                        }
                        pp.remove(g.gl(), draw_ui::VIDEO_FRAME);
                        pp.remove(g.gl(), draw_ui::SUBTITLE_FRAME);
                        let (w, h) = g.size();
                        let anime4k = state.settings.player_upscaler == "anime4k";
                        let smooth = state.settings.player_smooth > 0;
                        let want_direct = wants_direct_video_surface(&state, g.wgpu_host().is_some());
                        let eff_speed = if (speed - 1.0).abs() > 0.01 {
                            speed
                        } else {
                            state.player.as_ref().map_or(1.0, |p| p.speed)
                        };
                        if want_direct {
                            if let Some(vs) = video_surface.as_ref().and_then(clone_jobject) {
                                log::info!(
                                    "holo-player Android starting (wgpu={}, direct_surface=true): {}",
                                    g.wgpu_host().is_some(),
                                    url.chars().take(120).collect::<String>()
                                );
                                let hv = HoloAndroidVideo::start(
                                    g.wgpu_host(),
                                    Some(vs),
                                    url,
                                    resume_ms,
                                    audio_urls,
                                    audio_names,
                                    (w.max(1) as u32, h.max(1) as u32),
                                    app_data_dir.join("subtitles"),
                                    anime4k,
                                    smooth,
                                    ui_hz,
                                    forward_holo_note,
                                );
                                if start_paused {
                                    hv.pause(true);
                                }
                                if (eff_speed - 1.0).abs() > 0.01 {
                                    hv.speed(eff_speed);
                                }
                                holo_video = Some(hv);
                            } else {
                                pending_direct_play = Some((url, resume_ms, audio_urls, audio_names, start_paused, eff_speed));
                                if let Some(act) = activity.as_ref() {
                                    set_video_overlay(act, true, 0, 0, 0.0);
                                }
                            }
                        } else {
                            if let Some(act) = activity.as_ref() {
                                set_video_overlay(act, false, 0, 0, 0.0);
                            }
                            log::info!(
                                "holo-player Android starting (wgpu={}, direct_surface=false): {}",
                                g.wgpu_host().is_some(),
                                url.chars().take(120).collect::<String>()
                            );
                            let hv = HoloAndroidVideo::start(
                                g.wgpu_host(),
                                None,
                                url,
                                resume_ms,
                                audio_urls,
                                audio_names,
                                (w.max(1) as u32, h.max(1) as u32),
                                app_data_dir.join("subtitles"),
                                anime4k,
                                smooth,
                                ui_hz,
                                forward_holo_note,
                            );
                            if start_paused {
                                hv.pause(true);
                            }
                            if (eff_speed - 1.0).abs() > 0.01 {
                                hv.speed(eff_speed);
                            }
                            holo_video = Some(hv);
                        }
                    } else {
                        pending_holo_play = Some((url, resume_ms, audio_urls, audio_names, start_paused, speed));
                    }
                    dirty = true;
                }
                Msg::HoloFocus { paused, volume } => {
                    if let Some(hv) = holo_video.as_ref() {
                        if let Some(v) = volume {
                            hv.volume(v);
                        }
                        if let Some(p) = paused {
                            hv.pause(p);
                        }
                    } else if direct_mp_active
                        && let Some(act) = activity.as_ref()
                    {
                        direct_call_focus(act, paused, volume);
                    }
                    dirty = true;
                }
                Msg::SurfaceDestroyed => {
                    WANT_VSYNC.store(false, std::sync::atomic::Ordering::Release);
                    vsync_requested = false;
                    vsync_ns = None;
                    last_stepped_vsync_ns = 0;
                    asked_hz = -1.0;
                    asked_compat = -1;
                    ui_layer_hidden = false;
                    if let Some(act) = activity.as_ref() {
                        set_ui_layer_visible(act, true);
                    }
                    if player_keep_awake {
                        player_keep_awake = false;
                        if let Some(act) = activity.as_ref() {
                            set_player_keep_screen_on(act, false);
                        }
                    }
                    if let Some(d) = db.as_ref() {
                        state.on_closing(d);
                    }
                    state.on_app_background();
                    state.cmds.retain(|c| !sync::handle(c));
                    if let Some(hv) = holo_video.as_ref() {
                        hv.pause(true);
                        hv.set_background(true);
                    }
                    if let Some(lc) = LAN_CACHE.get() {
                        lc.set_background(true);
                    }
                    if let Some(cc) = CLOUD_CACHE.get() {
                        cc.set_background(true);
                    }
                    if let Some(g) = gfx.as_mut() {
                        g.suspend();
                    }
                }
                Msg::Vsync(ns) => {
                    let pace_legacy_gl_60 = gfx.as_ref().is_some_and(|g| g.has_surface() && g.wgpu_host().is_none()) && ui_hz > 90.0;
                    if pace_legacy_gl_60
                        && state.needs_scroll_frame()
                        && last_stepped_vsync_ns > 0
                        && ns > last_stepped_vsync_ns
                        && (ns - last_stepped_vsync_ns) < 13_500_000
                    {
                        vsync_requested = (native_vsync && vsync::request())
                            || activity.as_ref().is_some_and(request_vsync);
                        continue;
                    }
                    vsync_ns = Some(ns);
                    vsync_requested = false;
                    vsync_ok = true;
                }
                Msg::DisplayRate(hz) => {
                    // Ignore duplicate notifications (e.g. LTPO refresh step-downs firing
                    // DisplayListener.onDisplayChanged) so static idle screens never wake,
                    // redraw, or re-vote 120 Hz.
                    if (ui_hz - hz).abs() < 0.5 && asked_hz >= 0.0 {
                        continue;
                    }
                    // The next frame votes for it (a changed screen needs its vote again).
                    ui_hz = hz;
                    asked_hz = -1.0;
                    asked_compat = -1;
                    last_activity = std::time::Instant::now();
                    if let Some(guard) = tier_guard.as_mut() {
                        guard.set_refresh_hz(hz);
                    }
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
                    last_activity = std::time::Instant::now();
                    if let Some(d) = db.as_ref() {
                        state.on_touch(kind, x, y, now_ms() as u64, d);
                        dirty = true;
                    }
                }
                Msg::TouchUp { x, y, vx, vy } => {
                    last_activity = std::time::Instant::now();
                    if let Some(d) = db.as_ref() {
                        state.on_touch_up_with_vel(x, y, vx, vy, now_ms() as u64, d);
                        dirty = true;
                    }
                }
                Msg::Pinch { phase, scale, fx, fy } => {
                    last_activity = std::time::Instant::now();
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
                    last_activity = std::time::Instant::now();
                    if let Some(d) = db.as_ref() {
                        state.handle_back(d);
                        if state.reader.is_none() && state.novel_reader.is_none() {
                            if let (Some(g), Some(pp)) = (gfx.as_ref().filter(|g| g.has_surface()), page_pass.as_mut()) {
                                pp.clear_all(g.gl());
                            }
                        }
                        dirty = true;
                    }
                }
                Msg::SourcesLoaded(json) => {
                    apk_sources_loaded = true;
                    apk_sources = serde_json::from_str(&json).unwrap_or_default();
                    state.on_sources_loaded(merge_hybrid_sources(&apk_sources, &js_sources));
                    state.sources_loaded = js_sources_loaded && (cfg!(feature = "appstore") || apk_sources_loaded);
                    if let Some(d) = db.as_ref() {
                        state.flush_pending_auto_update(now_ms() / 1000, d);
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
                Msg::NovelChapterLoaded { source_id, chapter_url, doc, error } => {
                    state.on_novel_chapter_loaded(source_id, chapter_url, doc, error);
                    dirty = true;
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
                Msg::ClipSaved { place, error } => {
                    state.on_video_clip_saved((!place.is_empty()).then_some(place.as_str()), (!error.is_empty()).then_some(error.as_str()));
                    dirty = true;
                }
                Msg::PageImageLoaded { page_key, page_index, w, h, rgba } => {
                    state.on_page_arrived(&page_key, page_index);
                    // Missing uploads recover through the reader's rate-limited reconciliation.
                    let cur_pg = state.reader.as_ref().map(|r| r.current_page as i32).unwrap_or(0);
                    if let Some(d) = db.as_ref() {
                        // Records the size; may switch a long-strip manga to webtoon mode.
                        state.on_page_size(&page_key, page_index, w, h, d);
                    }
                    if state.reader.is_some() && state.settings.npu_upscale && w > 0 && h > 0 && w.max(h) < 2600 && !state.reader_chapter_presharpened() {
                        let prio = (page_index - cur_pg).abs() <= 2;
                        #[cfg(feature = "upscale")]
                        let epoch = upscale::reader_epoch();
                        #[cfg(not(feature = "upscale"))]
                        let epoch = 0;
                        enqueue_upscale(
                            UpscaleJob::Page {
                                page_key: page_key.clone(),
                                page_index,
                                w,
                                h,
                                rgba: rgba.clone(),
                                use_realesrgan: state.settings.npu_model_realesrgan,
                                epoch,
                            },
                            prio,
                        );
                    }
                    pending_pages.push_back((page_key, page_index, w, h, rgba));
                    dirty = true;
                }
                Msg::CoverLoaded { cover_key, w, h, rgba } => {
                    // The picture was already made square on the cover pool's thread; it waits
                    // here and goes to the graphics store a few at a time (see below), so a burst
                    // of covers never lands in one frame.
                    pending_covers.push_back((cover_key, w, h, rgba));
                }
                Msg::RepoMetaLoaded { url, json } => {
                    if let Some(d) = db.as_ref() {
                        state.on_repo_meta(&url, &json, d);
                    }
                }
                Msg::RepoIndexLoaded { repo_url, json, error } => {
                    if error == manga_core::ui::REPO_INCOMPATIBLE_MARKER {
                        if let Some(jh) = js_host.as_ref() {
                            // Kotlin APK host saw a converted JS repo — hand it to QuickJS host!
                            jh.fetch_repo(repo_url);
                            continue;
                        }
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
                    apk_versions = serde_json::from_str(&json).unwrap_or_default();
                    state.on_hybrid_installed_versions(
                        apk_versions.clone(),
                        js_versions.clone(),
                        js_version_names.clone(),
                        js_checksums.clone(),
                    );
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
                Msg::LiveUpdateStatus { supported, enabled } => {
                    if state.live_updates_supported != supported || state.live_updates_enabled != enabled {
                        state.live_updates_supported = supported;
                        state.live_updates_enabled = enabled;
                        dirty = true;
                    }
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
                            if state.reader.is_none() && state.novel_reader.is_none() {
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
                                    #[cfg(all(feature = "lite", target_arch = "arm"))]
                                    let target = manga_core::app_update::UpdateTarget::AndroidLiteArmv7;
                                    #[cfg(all(feature = "lite", not(target_arch = "arm")))]
                                    let target = manga_core::app_update::UpdateTarget::AndroidLiteArm64;
                                    #[cfg(not(feature = "lite"))]
                                    let target = manga_core::app_update::UpdateTarget::AndroidArm64;
                                    manga_core::app_update::parse_release_json_for(
                                        &text,
                                        state.settings.app_update_prerelease,
                                        target,
                                        manga_core::app_update::CURRENT_VERSION,
                                        b == 1,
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
                    state.addons.qualcomm_chip = if cfg!(feature = "appstore") { false } else { chip };
                    // Translation shares the sharpener's copy of Qualcomm's runtime.
                    #[cfg(all(feature = "translate", not(feature = "appstore")))]
                    holo_translate::model::tflite::use_neural_unit(
                        std::path::PathBuf::from(&npu_lib_dir),
                        std::path::Path::new(&cache_dir).join("translate"),
                    );
                    // A reload only happens when the paths changed, and on the upscale thread.
                    if upscale::init_paths(native_lib_dir, npu_lib_dir, cache_dir) {
                        enqueue_upscale(UpscaleJob::Reload, true);
                    }
                    state.npu_status_text = status;
                    state.npu_ready = if cfg!(feature = "appstore") { false } else { ready };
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
                        // Queue through `pending_pages` so sharpened textures respect the 1-page/frame
                        // scroll upload budget and `set_reader_pages` multi-page protection.
                        pending_pages.retain(|(k, _, _, _, _)| k != &page_key);
                        pending_pages.push_back((page_key.clone(), page_index, w, h, rgba));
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
                Msg::Db(reply) => {
                    if let Some(d) = db.as_ref() {
                        state.on_db_reply(reply, d);
                        if !matches!(state.screen, Screen::Reader | Screen::NovelReader | Screen::Player) {
                            dirty = true;
                        }
                    }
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
        if state.ble_nearby.is_some()
            && let Some(d) = db.as_ref()
        {
            state.on_ble_tick(now_ms().max(0) as u64, d);
            dirty |= state.needs_redraw;
        }
        // Dispatch outbound commands (handle LOCAL_SOURCE_ID directly in Rust; Mihon sources via JNI!)
        flush_cmds(
            &mut state,
            activity.as_ref(),
            &mut holo_video,
            &mut pending_holo_play,
            &mut pending_direct_play,
            &mut direct_overlay_active,
            &mut direct_mp_active,
            &mut ui_layer_hidden,
            &mut last_direct_osd,
            &mut last_direct_sub_gen,
            &mut last_sent_video_upscaler,
            &mut player_keep_awake,
            gfx.as_mut(),
            page_pass.as_mut(),
            js_host.as_ref(),
            &js_source_ids,
            &js_pkgs,
        );
        perf.phase(perf::Phase::Cmds);

        let cur_reader_chapter = state.reader.as_ref().map(|r| (r.manga.id, r.chapter_idx));
        #[cfg(feature = "upscale")]
        if let Some(r) = state.reader.as_ref() {
            let new_pg = r.current_page as i32;
            if new_pg != upscale::reader_page() {
                upscale::set_reader_page(new_pg);
                notify_upscale_queue();
            }
            let vel = r.strip_vel.abs().max(state.fling_vel.abs());
            upscale::set_reader_scroll_state(state.is_actively_scrolling(), vel);
        } else if let Some(nr) = state.novel_reader.as_ref() {
            upscale::set_reader_scroll_state(state.is_actively_scrolling(), nr.scroll_vel.abs());
        } else {
            upscale::set_reader_scroll_state(false, 0.0);
        }
        if cur_reader_chapter != last_reader_chapter {
            if last_reader_chapter.is_some() {
                clear_upscale_pages();
            }
            last_reader_chapter = cur_reader_chapter;
        }

        // Upload 1 reader page per frame while scrolling, or burst up to 5 ms while idle so DualPage
        // spreads and newly loaded Webtoon strips appear immediately without stalling 120 Hz scroll.
        if !pending_pages.is_empty() {
            if let (Some(g), Some(pp)) = (gfx.as_ref().filter(|g| g.has_surface()), page_pass.as_mut()) {
                pending_pages.retain(|(k, _, _, _, _)| state.wants_page_key(k));
                let cur_pg = state.reader.as_ref().map(|r| r.current_page as i32).unwrap_or(0);
                let scrolling = state.is_actively_scrolling();
                let budget_start = std::time::Instant::now();
                let mut uploaded = 0usize;
                while !pending_pages.is_empty() {
                    if uploaded > 0 && (scrolling || budget_start.elapsed() >= Duration::from_micros(5000)) {
                        break;
                    }
                    let Some((best_i, _)) = pending_pages.iter().enumerate().min_by_key(|(_, (_, idx, _, _, _))| ((idx - cur_pg).abs(), *idx < cur_pg)) else {
                        break;
                    };
                    if let Some((key, _, w, h, rgba)) = pending_pages.swap_remove_front(best_i) {
                        pp.set_reader_pages(state.protected_page_keys());
                        pp.set_reader_priority_pages(state.priority_page_keys());
                        pp.upload_rgba(g.gl(), key, w, h, &rgba);
                        dirty = true;
                        uploaded += 1;
                    }
                }
                if pending_pages.is_empty() {
                    pp.clear_pending_upload_keys();
                } else {
                    pp.set_pending_upload_keys(pending_pages.iter().map(|(k, _, _, _, _)| k.as_str()));
                }
            } else {
                pending_pages.clear();
                if let Some(pp) = page_pass.as_mut() {
                    pp.clear_pending_upload_keys();
                }
            }
        } else if let Some(pp) = page_pass.as_mut() {
            pp.clear_pending_upload_keys();
        }
        // Covers go into the graphics store within a small budget per frame, deferred while
        // actively flinging so `glTexSubImage2D` never stalls a 120 Hz frame or thrashes `RetainedUi`.
        if !pending_covers.is_empty() && !state.is_actively_scrolling() {
            let mut uploaded_any = false;
            manga_core::budget::drain_within(&mut pending_covers, COVER_BUDGET, |(cover_key, w, h, rgba)| {
                let ok = w > 0 && h > 0;
                if !ok {
                    state.on_cover_result(&cover_key, false);
                    return;
                }
                if state.is_cover_prefetch_only(&cover_key) {
                    // Already persisted on disk by the host; skip GPU atlas upload and redraw.
                    state.on_cover_result(&cover_key, true);
                    return;
                }
                match (gfx.as_ref().filter(|g| g.has_surface()), renderer.as_mut()) {
                    (Some(g), Some(rend)) => {
                        manga_ui::covers::deliver_cover(g.gl(), rend, &mut state, &cover_key, w, h, &rgba, true);
                        uploaded_any = true;
                    }
                    _ => state.on_cover_result(&cover_key, true),
                }
            });
            if uploaded_any || !pending_covers.is_empty() {
                dirty = true;
            }
        }
        perf.phase(perf::Phase::Covers);
        state.page_change_seen();
        let mut glide_vsync = None;
        if state.needs_scroll_frame() {
            if let Some(ns) = vsync_ns.take() {
                glide_vsync = Some(ns);
                last_stepped_vsync_ns = ns;
                state.step_frame(ns);
                WANT_VSYNC.store(state.needs_scroll_frame(), std::sync::atomic::Ordering::Release);
                dirty = true;
            } else if !vsync_ok {
                state.step_scroll_locked(clock.elapsed().as_nanos() as i64);
                dirty = true;
            }
        } else {
            vsync_ns = None;
            last_stepped_vsync_ns = 0;
            state.frame_clock.note_idle();
        }
        perf.phase(perf::Phase::Step);
        let mut drew = false;

        if state.needs_scroll_frame() || state.motion.moving() {
            last_activity = std::time::Instant::now();
        }
        let passive_video = state.screen == Screen::Player
            && state.settings.player_smooth == 0
            && state
                .player
                .as_ref()
                .is_some_and(|p| p.playing && !p.buffering && !p.osd_visible && !p.drawer_open)
            && !state.jump_open
            && !state.needs_scroll_frame()
            && !state.motion.moving();
        if !dirty
            && !passive_video
            && !state.needs_scroll_frame()
            && !state.motion.moving()
            && !state.spinner_drawn
            && asked_hz > 0.0
            && last_activity.elapsed() >= IDLE_RATE_DROP
        {
            if let Some(g) = gfx.as_mut().filter(|g| g.has_surface()) {
                asked_hz = 0.0;
                asked_compat = 0;
                g.set_frame_rate_with(0.0, 0);
            }
        }

        if dirty {
            let mut want_more = false;
            if let (Some(g), Some(rend), Some(pp)) = (
                gfx.as_mut().filter(|g| g.has_surface()),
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
                let static_idle = !state.needs_scroll_frame()
                    && !state.motion.moving()
                    && !state.spinner_drawn
                    && last_activity.elapsed() >= IDLE_RATE_DROP;
                let (want_hz, want_compat) = if passive_video && !state.video_as_pictures {
                    // Direct hardware SurfaceView overlay already carries the FIXED_SOURCE frame rate vote;
                    // release uiSurfaceView's vote so SurfaceFlinger locks cleanly to videoSurfaceView.
                    (0.0, 0)
                } else if passive_video {
                    // Vote exact source video frame rate with ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_FIXED_SOURCE (1)
                    // so Android 11+ LTPO/ARR panels step cleanly down to 24/30/48/60 Hz without 3:2 pulldown judder.
                    let speed = state.player.as_ref().map_or(1.0, |p| p.speed.max(0.25));
                    let vfps = holo_video.as_ref().map_or(0.0, |hv| hv.fps());
                    if vfps > 1.0 {
                        ((vfps * speed).clamp(23.9, 60.0), 1)
                    } else {
                        (0.0, 0)
                    }
                } else if static_idle {
                    // Release interactive high-Hz vote during static idle so adaptive/LTPO screens drop to minimum Hz.
                    (0.0, 0)
                } else {
                    (ui_hz, 0)
                };
                if (asked_hz - want_hz).abs() > 0.05 || asked_compat != want_compat {
                    asked_hz = want_hz;
                    asked_compat = want_compat;
                    g.set_frame_rate_with(want_hz, want_compat);
                }
                if state.screen == Screen::Player {
                    if let Some(act) = activity.as_ref()
                        && last_sent_video_upscaler != state.settings.player_upscaler
                    {
                        last_sent_video_upscaler = state.settings.player_upscaler.clone();
                        set_video_upscaler(act, &last_sent_video_upscaler);
                    }
                    let want_direct = wants_direct_video_surface(&state, g.wgpu_host().is_some());
                    if direct_mp_active && !want_direct {
                        direct_mp_active = false;
                        last_direct_osd = None;
                        last_direct_sub_gen = u64::MAX;
                        if let Some(act) = activity.as_ref() {
                            direct_call_failover(act);
                        }
                    } else if direct_mp_active
                        && let Some(act) = activity.as_ref()
                        && let Some(p) = state.player.as_ref()
                    {
                        let osd_live = p.osd_visible || p.clip_start_ms.is_some();
                        if last_direct_osd != Some(osd_live) {
                            last_direct_osd = Some(osd_live);
                            direct_call_osd_visible(act, osd_live);
                        }
                        if p.sub_gen != last_direct_sub_gen {
                            last_direct_sub_gen = p.sub_gen;
                            direct_call_subtitle(act, p.sub_gen, p.sub_text.as_deref().unwrap_or(""));
                        }
                    }
                    let need_reopen_mode = holo_video
                        .as_ref()
                        .is_some_and(|hv| hv.uses_direct_surface() != want_direct);
                    if need_reopen_mode
                        && let Some(old_hv) = holo_video.take()
                    {
                        let url = old_hv.source_url().to_string();
                        let audio_urls = old_hv.audio_urls().to_vec();
                        let audio_names = old_hv.audio_names().to_vec();
                        let pos_ms = state.player.as_ref().map_or(0, |p| p.position_ms);
                        let paused = state.player.as_ref().is_some_and(|p| !p.playing);
                        let speed = state.player.as_ref().map_or(1.0, |p| p.speed);
                        drop(old_hv);
                        direct_overlay_active = false;
                        state.video_as_pictures = true;
                        state.hw_video_size = (0, 0);
                        state.sub_overlay_rect = None;
                        g.set_transparent(false);
                        pp.remove(g.gl(), draw_ui::VIDEO_FRAME);
                        pp.remove(g.gl(), draw_ui::SUBTITLE_FRAME);
                        if want_direct {
                            if let Some(vs) = video_surface.as_ref().and_then(clone_jobject) {
                                let hv = HoloAndroidVideo::start(
                                    g.wgpu_host(),
                                    Some(vs),
                                    url,
                                    pos_ms,
                                    audio_urls,
                                    audio_names,
                                    (w.max(1) as u32, h.max(1) as u32),
                                    app_data_dir.join("subtitles"),
                                    false,
                                    false,
                                    ui_hz,
                                    forward_holo_note,
                                );
                                if paused {
                                    hv.pause(true);
                                }
                                if (speed - 1.0).abs() > 0.01 {
                                    hv.speed(speed);
                                }
                                holo_video = Some(hv);
                            } else {
                                pending_direct_play = Some((url, pos_ms, audio_urls, audio_names, paused, speed));
                                if let Some(act) = activity.as_ref() {
                                    set_video_overlay(act, true, 0, 0, 0.0);
                                }
                            }
                        } else {
                            if let Some(act) = activity.as_ref() {
                                set_video_overlay(act, false, 0, 0, 0.0);
                            }
                            let anime4k = state.settings.player_upscaler == "anime4k";
                            let smooth = state.settings.player_smooth > 0;
                            let hv = HoloAndroidVideo::start(
                                g.wgpu_host(),
                                None,
                                url,
                                pos_ms,
                                audio_urls,
                                audio_names,
                                (w.max(1) as u32, h.max(1) as u32),
                                app_data_dir.join("subtitles"),
                                anime4k,
                                smooth,
                                ui_hz,
                                forward_holo_note,
                            );
                            if paused {
                                hv.pause(true);
                            }
                            if (speed - 1.0).abs() > 0.01 {
                                hv.speed(speed);
                            }
                            holo_video = Some(hv);
                        }
                    }
                    pp.set_video_upscaler(
                        manga_platform::gpu::Upscaler::from_setting(&state.settings.player_upscaler)
                            .filter(|u| matches!(u, manga_platform::gpu::Upscaler::Fsr | manga_platform::gpu::Upscaler::Gsr | manga_platform::gpu::Upscaler::Nis)),
                    );
                    if let Some(hv) = holo_video.as_mut() {
                        let anime4k = state.settings.player_upscaler == "anime4k";
                        let smooth = state.settings.player_smooth > 0;
                        hv.sync_look(anime4k, smooth, ui_hz);
                        if let Some(p) = state.player.as_ref() {
                            hv.set_osd_visible(p.osd_visible || p.clip_start_ms.is_some());
                            hv.sync_subtitle(p.sub_gen, p.sub_text.as_deref());
                        }
                        if state.video_as_pictures
                            && let Some(f) = hv.take_frame()
                        {
                            if let Some(tex) = f.texture {
                                pp.video_texture(g.gl(), draw_ui::VIDEO_FRAME, f.w, f.h, tex);
                            } else if let Some(yuv) = f.yuv {
                                pp.video_yuv(
                                    g.gl(),
                                    draw_ui::VIDEO_FRAME,
                                    yuv.w,
                                    yuv.h,
                                    yuv.uv_w,
                                    yuv.uv_h,
                                    yuv.y_stride,
                                    yuv.uv_stride,
                                    yuv.color_space,
                                    yuv.full_range,
                                    yuv.semiplanar,
                                    &yuv.y,
                                    &yuv.u,
                                    &yuv.v,
                                );
                                hv.give_back_yuv(yuv);
                            } else if !f.rgba.is_empty() && f.w > 0 && f.h > 0 {
                                pp.video_frame(g.gl(), draw_ui::VIDEO_FRAME, f.w, f.h, &f.rgba);
                                hv.give_back(f.rgba);
                            }
                        }
                    }
                }
                perf.phase(perf::Phase::Step);
                let want_hide_ui = wants_ui_layer_hidden(&state, direct_overlay_active);
                if ui_layer_hidden && !want_hide_ui {
                    ui_layer_hidden = false;
                    if let Some(act) = activity.as_ref() {
                        set_ui_layer_visible(act, true);
                    }
                }
                if ui_layer_hidden && want_hide_ui {
                    // Single-plane hardware video scanout active: never acquire a hidden swapchain image.
                    want_more = false;
                } else if let Some(token) = g.begin_frame() {
                    rend.set_glyph_budget(if state.is_actively_scrolling() || state.needs_scroll_frame() {
                        Duration::from_millis(3)
                    } else {
                        Duration::from_millis(12)
                    });
                    draw_ui::draw_app(g.gl(), rend, pp, &mut batch, &mut state);
                    perf.phase(perf::Phase::Draw);
                    // Keep Choreographer armed before present blocks on vsync so the first animation frame
                    // never stalls an extra refresh waiting for the loop to restart.
                    let moving_now = state.needs_scroll_frame();
                    WANT_VSYNC.store(moving_now, std::sync::atomic::Ordering::Release);
                    if moving_now && !vsync_requested {
                        vsync_requested = (native_vsync && vsync::request())
                            || activity.as_ref().is_some_and(request_vsync);
                    }
                    g.present(token);
                    perf.phase(perf::Phase::Swap);
                    let now_p = std::time::Instant::now();
                    let frame_ms = last_present.replace(now_p).map(|p| now_p.duration_since(p).as_secs_f32() * 1000.0);
                    if tier_guard.is_none() && db.is_some() {
                        let hz = if ui_hz > 1.0 { ui_hz } else { 60.0 };
                        gpu_key = format!("{}@{}Hz", g.adapter_name(), hz.round() as u32);
                        let static_q = draw_ui::tier_to_quality(g.gpu_tier());
                        let chosen_q = state.apply_gpu_auto_tier(&gpu_key, static_q);
                        tier_guard = Some(manga_platform::AutoTierGuard::new(draw_ui::quality_to_tier(chosen_q), hz));
                        log::info!("Glass Auto GPU tier: gpu='{}' static={:?} effective={:?} hz={:.0}", g.adapter_name(), static_q, chosen_q, hz);
                    }
                    if state.settings.glass_quality == manga_core::model::GlassQuality::Auto
                        && state.settings.frosted_glass
                        && state.modern_look()
                    {
                        if let (Some(ms), Some(guard)) = (frame_ms, tier_guard.as_mut()) {
                            if let Some(next_tier) = guard.observe(ms, state.is_actively_scrolling()) {
                                let next_q = draw_ui::tier_to_quality(next_tier);
                                log::warn!("Glass Auto runtime step-down: {:?} -> {:?} ({})", state.auto_glass_tier, next_q, gpu_key);
                                if let Some(d) = db.as_ref() {
                                    state.record_auto_tier_stepdown(&gpu_key, next_q, d);
                                } else {
                                    state.auto_glass_tier = next_q;
                                }
                            }
                        }
                    }
                    drew = true;
                    want_more = rend.wants_redraw() || (moving_now && !vsync_ok);
                    if !ui_layer_hidden && !want_more && !moving_now && wants_ui_layer_hidden(&state, direct_overlay_active) {
                        ui_layer_hidden = true;
                        if let Some(act) = activity.as_ref() {
                            set_ui_layer_visible(act, false);
                        }
                    }
                } else {
                    want_more = true;
                }
            }
            if let Some(d) = db.as_ref() {
                state.flush_reader_progress(now_ms(), d);
            }
            // Dispatch any cover / reader page fetches queued during draw_app immediately!
            flush_cmds(
                &mut state,
                activity.as_ref(),
                &mut holo_video,
                &mut pending_holo_play,
                &mut pending_direct_play,
                &mut direct_overlay_active,
                &mut direct_mp_active,
                &mut ui_layer_hidden,
                &mut last_direct_osd,
                &mut last_direct_sub_gen,
                &mut last_sent_video_upscaler,
                &mut player_keep_awake,
                gfx.as_mut(),
                page_pass.as_mut(),
                js_host.as_ref(),
                &js_source_ids,
                &js_pkgs,
            );
            perf.phase(perf::Phase::Cmds);
            dirty = want_more || !pending_pages.is_empty() || (!pending_covers.is_empty() && !state.is_actively_scrolling());
        }
        if perf.on() {
            let period = if ui_hz > 1.0 { (1e9 / ui_hz as f64) as i64 } else { 16_666_667 };
            perf.end(drew, glide_vsync, period, state.lib_sync.is_some());
        }
    }
}

fn forward_holo_note(note: holo_rtx_player::engine::Note, tracks_json: Option<String>) {
    use holo_rtx_player::engine::Note;
    match note {
        Note::State { playing, buffering, pos_ms, dur_ms, w, h } => {
            send(Msg::PlaybackState { playing, buffering, pos_ms, dur_ms, w: w as i32, h: h as i32 });
        }
        Note::Frame => {
            send(Msg::VideoFrame);
        }
        Note::DirectOverlay { active, w, h, fps } => {
            send(Msg::DirectOverlay { active, w, h, fps });
        }
        Note::SubOverlay(sub) => {
            send(Msg::SubOverlay(sub));
        }
        Note::Tracks(_) => {
            if let Some(j) = tracks_json {
                send(Msg::FileTracks(j));
            }
        }
        Note::Ended => {
            send(Msg::PlaybackCompleted);
        }
        Note::Failed(msg) => {
            log::warn!("holo-player Android failed: {msg}");
            send(Msg::PlaybackError(msg));
        }
        Note::Said(msg) => {
            log::info!("holo-player Android: {msg}");
        }
        Note::Lowered(msg) => {
            log::info!("holo-player Android lowered: {msg}");
        }
    }
}

/// How long one frame may spend putting arrived covers into the graphics store.
const COVER_BUDGET: Duration = Duration::from_micros(4000);

#[allow(clippy::too_many_arguments)]
fn flush_cmds(
    state: &mut AppState,
    activity: Option<&Global<JObject<'static>>>,
    holo_video: &mut Option<HoloAndroidVideo>,
    pending_holo_play: &mut Option<(String, i64, Vec<String>, Vec<String>, bool, f32)>,
    pending_direct_play: &mut Option<(String, i64, Vec<String>, Vec<String>, bool, f32)>,
    direct_overlay_active: &mut bool,
    direct_mp_active: &mut bool,
    ui_layer_hidden: &mut bool,
    last_direct_osd: &mut Option<bool>,
    last_direct_sub_gen: &mut u64,
    last_sent_video_upscaler: &mut String,
    player_keep_awake: &mut bool,
    mut gfx: Option<&mut WgpuSurface>,
    mut page_pass: Option<&mut PagePass>,
    js_host: Option<&js_host::AndroidJsHost>,
    js_source_ids: &std::collections::HashSet<i64>,
    js_pkgs: &std::collections::HashSet<String>,
) {
    state.sync_prompt();
    state.note_bars();
    state.note_search_ink();
    state.refresh_secure_screen();
    if state.cmds.is_empty() {
        return;
    }
    let cmds: Vec<AppCmd> = state.cmds.drain(..).collect();
    for cmd in cmds {
        let Some(cmd) = (match DB_WORKER.get() {
            Some(w) => w.take(cmd),
            None => Some(cmd),
        }) else {
            continue;
        };
        match &cmd {
            AppCmd::PlayerScreen { on } => {
                let has_wgpu = gfx.as_deref().is_some_and(|g| g.wgpu_host().is_some());
                if *on {
                    if wants_direct_video_surface(state, has_wgpu)
                        && let Some(act) = activity
                    {
                        set_video_overlay(act, true, 0, 0, 0.0);
                    }
                } else {
                    *direct_overlay_active = false;
                    *direct_mp_active = false;
                    *ui_layer_hidden = false;
                    *last_direct_osd = None;
                    *last_direct_sub_gen = u64::MAX;
                    state.video_as_pictures = true;
                    state.hw_video_size = (0, 0);
                    state.sub_overlay_rect = None;
                    if let Some(g) = gfx.as_deref_mut() {
                        g.set_transparent(false);
                        if let Some(pp) = page_pass.as_deref_mut() {
                            pp.remove(g.gl(), draw_ui::SUBTITLE_FRAME);
                        }
                    }
                    if let Some(act) = activity {
                        set_ui_layer_visible(act, true);
                        set_video_overlay(act, false, 0, 0, 0.0);
                    }
                }
            }
            AppCmd::PlayVideo { .. } => {
                if let Some(act) = activity
                    && *last_sent_video_upscaler != state.settings.player_upscaler
                {
                    *last_sent_video_upscaler = state.settings.player_upscaler.clone();
                    set_video_upscaler(act, last_sent_video_upscaler);
                }
                *player_keep_awake = true;
            }
            AppCmd::StopPlayer => {
                *player_keep_awake = false;
                *holo_video = None;
                *pending_holo_play = None;
                *pending_direct_play = None;
                *direct_overlay_active = false;
                *direct_mp_active = false;
                *ui_layer_hidden = false;
                *last_direct_osd = None;
                *last_direct_sub_gen = u64::MAX;
                state.video_as_pictures = true;
                state.hw_video_size = (0, 0);
                state.sub_overlay_rect = None;
                if let Some(g) = gfx.as_deref_mut() {
                    g.set_transparent(false);
                    if let Some(pp) = page_pass.as_deref_mut() {
                        pp.remove(g.gl(), draw_ui::VIDEO_FRAME);
                        pp.remove(g.gl(), draw_ui::SUBTITLE_FRAME);
                    }
                }
                if let Some(act) = activity {
                    set_ui_layer_visible(act, true);
                    set_video_overlay(act, false, 0, 0, 0.0);
                }
                // Still forward StopPlayer to Kotlin so it clears FLAG_KEEP_SCREEN_ON & StreamProxy.
            }
            AppCmd::PausePlayer => {
                if *player_keep_awake {
                    *player_keep_awake = false;
                    if let Some(act) = activity {
                        set_player_keep_screen_on(act, false);
                    }
                }
                if let Some(hv) = holo_video.as_ref() {
                    hv.pause(true);
                    continue;
                }
            }
            AppCmd::ResumePlayer => {
                if !*player_keep_awake {
                    *player_keep_awake = true;
                    if let Some(act) = activity {
                        set_player_keep_screen_on(act, true);
                    }
                }
                if let Some(hv) = holo_video.as_ref() {
                    hv.pause(false);
                    continue;
                }
            }
            AppCmd::SeekPlayer { ms } => {
                if let Some(hv) = holo_video.as_ref() {
                    hv.seek(*ms);
                    continue;
                }
            }
            AppCmd::SetPlayerSpeed { speed } => {
                if let Some(hv) = holo_video.as_ref() {
                    hv.speed(*speed);
                    continue;
                }
            }
            AppCmd::SetFileTrack { kind, id } => {
                if let Some(hv) = holo_video.as_ref() {
                    hv.select_track(*kind == manga_core::player::TrackKind::Sub, *id);
                    continue;
                }
            }
            AppCmd::PlayerLookChanged => {
                continue;
            }
            AppCmd::ExportVideoClip { url, audio_url, headers, start_ms, end_ms, suggested_name } => {
                // Prefer the live playback URL from `HoloAndroidVideo` so remote HTTP/HLS
                // streams go through StreamProxy (OkHttp HTTP/2, cookies, Cloudflare, SecureDns,
                // AES-128 decryption, and ReadAhead cache) and Torrentio uses its local relay.
                let (url, audio_url, headers) = if let Some(hv) = holo_video.as_ref().filter(|hv| !hv.source_url().is_empty()) {
                    let src = hv.source_url().to_string();
                    let aud = hv.audio_urls().first().cloned();
                    let hdrs = if src.starts_with("http://127.0.0.1:") { Vec::new() } else { headers.clone() };
                    (src, aud, hdrs)
                } else {
                    (url.clone(), audio_url.clone(), headers.clone())
                };
                let start_ms = *start_ms;
                let end_ms = *end_ms;
                let suggested_name = suggested_name.clone();
                let act_ref = clone_activity(activity);
                let _ = std::thread::Builder::new().name("android-clip".into()).spawn(move || {
                    log::info!(
                        "android-clip: exporting {}..{}ms from {}",
                        start_ms,
                        end_ms,
                        url.chars().take(120).collect::<String>()
                    );
                    let Some(base) = APP_DATA_DIR.get() else {
                        send(Msg::ClipSaved { place: String::new(), error: "Storage not ready".into() });
                        return;
                    };
                    let tmp_dir = base.join("clips_tmp");
                    if let Err(e) = std::fs::create_dir_all(&tmp_dir) {
                        send(Msg::ClipSaved { place: String::new(), error: e.to_string() });
                        return;
                    }
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis())
                        .unwrap_or(0);
                    let mp4_path = tmp_dir.join(format!("clip_{stamp}.mp4"));
                    let mkv_path = tmp_dir.join(format!("clip_{stamp}.mkv"));
                    let (final_path, ext) = match holo_rtx_player::ff::export_clip(
                        None,
                        &url,
                        audio_url.as_deref(),
                        &headers,
                        start_ms,
                        end_ms,
                        &mp4_path,
                    ) {
                        Ok(()) => (mp4_path, "mp4"),
                        Err(mp4_err) => {
                            let _ = std::fs::remove_file(&mp4_path);
                            let source_err = mp4_err.starts_with("open clip source")
                                || mp4_err.starts_with("probe clip source")
                                || mp4_err.contains("no video stream")
                                || mp4_err.contains("no video frames")
                                || mp4_err.contains("too short");
                            if source_err {
                                log::warn!("android-clip: export failed: {mp4_err}");
                                send(Msg::ClipSaved { place: String::new(), error: mp4_err });
                                return;
                            }
                            log::info!("android-clip: mp4 mux failed ({mp4_err}), retrying mkv");
                            match holo_rtx_player::ff::export_clip(
                                None,
                                &url,
                                audio_url.as_deref(),
                                &headers,
                                start_ms,
                                end_ms,
                                &mkv_path,
                            ) {
                                Ok(()) => (mkv_path, "mkv"),
                                Err(mkv_err) => {
                                    let _ = std::fs::remove_file(&mkv_path);
                                    log::warn!("android-clip: mkv fallback failed: {mkv_err}");
                                    send(Msg::ClipSaved { place: String::new(), error: mp4_err });
                                    return;
                                }
                            }
                        }
                    };
                    let Some(act) = act_ref else {
                        let _ = std::fs::remove_file(&final_path);
                        send(Msg::ClipSaved { place: String::new(), error: "Activity unavailable".into() });
                        return;
                    };
                    let Some(vm) = JVM.get() else {
                        let _ = std::fs::remove_file(&final_path);
                        send(Msg::ClipSaved { place: String::new(), error: "JVM unavailable".into() });
                        return;
                    };
                    let path_str = final_path.to_string_lossy().to_string();
                    let jni_res = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
                        let jp = env.new_string(&path_str)?;
                        let jn = env.new_string(&suggested_name)?;
                        let je = env.new_string(ext)?;
                        env.call_method(
                            act.as_obj(),
                            jni_str!("onSaveVideoClipFile"),
                            jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                            &[JValue::Object(&jp), JValue::Object(&jn), JValue::Object(&je)],
                        )?;
                        Ok(())
                    });
                    if let Err(e) = jni_res {
                        let _ = std::fs::remove_file(&final_path);
                        send(Msg::ClipSaved { place: String::new(), error: e.to_string() });
                    }
                });
                continue;
            }
            _ => {}
        }
        if handle_local_cmd(&cmd, state, activity) {
            continue;
        }
        let mut cmd = cmd;
        if let Some(jh) = js_host {
            let player_is_js = state
                .player
                .as_ref()
                .is_some_and(|p| js_source_ids.contains(&p.manga.source_id));
            if let AppCmd::PlayVideo { url, headers, .. } = &mut cmd {
                if player_is_js {
                    jh.apply_cookies(url, headers, now_ms());
                }
            }
            if let AppCmd::SavePageImage { source_id, page_index, page_url, image_url, suggested_name, crop } = &cmd {
                if *source_id != LOCAL_SOURCE_ID
                    && js_source_ids.contains(source_id)
                    && !image_url.starts_with("file://")
                    && !image_url.starts_with("cbz://")
                {
                    let (sid, pidx, purl, iurl, sname, crop_arr) = (
                        *source_id,
                        *page_index,
                        page_url.clone(),
                        image_url.clone(),
                        suggested_name.clone(),
                        crop.unwrap_or([0.0, 0.0, 0.0, 0.0]),
                    );
                    let act_ref = clone_activity(activity);
                    jh.fetch_page_to_temp(sid, pidx, purl, iurl, move |res| match res {
                        Ok(tmp_path) => {
                            let Some(act) = act_ref else {
                                let _ = std::fs::remove_file(&tmp_path);
                                send(Msg::PageSaved { place: String::new(), error: "Activity unavailable".into() });
                                return;
                            };
                            let Some(vm) = JVM.get() else {
                                let _ = std::fs::remove_file(&tmp_path);
                                send(Msg::PageSaved { place: String::new(), error: "JVM unavailable".into() });
                                return;
                            };
                            let file_url = format!("file://{}", tmp_path.display());
                            let [cx, cy, cw, ch] = crop_arr;
                            let jni_res = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
                                let jp = env.new_string("")?;
                                let ji = env.new_string(&file_url)?;
                                let jn = env.new_string(&sname)?;
                                env.call_method(
                                    act.as_obj(),
                                    jni_str!("onSavePageImage"),
                                    jni_sig!("(JILjava/lang/String;Ljava/lang/String;Ljava/lang/String;FFFF)V"),
                                    &[
                                        JValue::Long(sid),
                                        JValue::Int(pidx),
                                        JValue::Object(&jp),
                                        JValue::Object(&ji),
                                        JValue::Object(&jn),
                                        JValue::Float(cx),
                                        JValue::Float(cy),
                                        JValue::Float(cw),
                                        JValue::Float(ch),
                                    ],
                                )?;
                                Ok(())
                            });
                            if let Err(e) = jni_res {
                                let _ = std::fs::remove_file(&tmp_path);
                                send(Msg::PageSaved { place: String::new(), error: e.to_string() });
                            }
                        }
                        Err(e) => send(Msg::PageSaved { place: String::new(), error: e }),
                    });
                    continue;
                }
            }
            if matches!(jh.route_cmd(&cmd, js_source_ids, js_pkgs, player_is_js), js_host::CmdRoute::Consumed) {
                continue;
            }
        }
        if HEADLESS.load(std::sync::atomic::Ordering::Relaxed) && !cmd.needed_in_background() {
            if let Some(failure) = page_command_failure(&cmd) { send(failure); }
            continue;
        }
        if let Some(act) = activity {
            let has_wgpu = gfx.as_deref().is_some_and(|g| g.wgpu_host().is_some());
            let allow_direct = wants_direct_video_surface(state, has_wgpu);
            dispatch_jni_cmd(act, cmd, allow_direct);
        } else if let Some(failure) = page_command_failure(&cmd) {
            send(failure);
        }
    }
}

fn clone_activity(activity: Option<&Global<JObject<'static>>>) -> Option<Global<JObject<'static>>> {
    let act = activity?;
    let vm = JVM.get()?;
    vm.attach_current_thread(|env| env.new_global_ref(act.as_obj())).ok()
}

fn is_saf_uri(s: &str) -> bool {
    s.starts_with("content://") || s.starts_with("safcbz://")
}

fn saf_scan_manga(act: &Global<JObject<'static>>, tree_uri: &str, query: &str) -> Option<String> {
    let vm = JVM.get()?;
    vm.attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
        let ja = env.new_string(tree_uri)?;
        let jb = env.new_string(query)?;
        let res = env.call_method(
            act.as_obj(),
            jni_str!("safScanManga"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
            &[JValue::Object(&ja), JValue::Object(&jb)],
        )?;
        let obj = res.l()?;
        if obj.is_null() { return Ok(None); }
        let js = env.cast_local::<JString>(obj)?;
        Ok(Some(jstr(env, &js)))
    })
    .ok()
    .flatten()
}

fn saf_scan_chapters(act: &Global<JObject<'static>>, manga_uri: &str) -> Option<String> {
    let vm = JVM.get()?;
    vm.attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
        let ja = env.new_string(manga_uri)?;
        let res = env.call_method(
            act.as_obj(),
            jni_str!("safScanChapters"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
            &[JValue::Object(&ja)],
        )?;
        let obj = res.l()?;
        if obj.is_null() { return Ok(None); }
        let js = env.cast_local::<JString>(obj)?;
        Ok(Some(jstr(env, &js)))
    })
    .ok()
    .flatten()
}

fn saf_list_pages(act: &Global<JObject<'static>>, chapter_uri: &str) -> Option<String> {
    let vm = JVM.get()?;
    vm.attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
        let ja = env.new_string(chapter_uri)?;
        let res = env.call_method(
            act.as_obj(),
            jni_str!("safListPages"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
            &[JValue::Object(&ja)],
        )?;
        let obj = res.l()?;
        if obj.is_null() { return Ok(None); }
        let js = env.cast_local::<JString>(obj)?;
        Ok(Some(jstr(env, &js)))
    })
    .ok()
    .flatten()
}

fn saf_read_bytes(act: &Global<JObject<'static>>, uri: &str) -> Result<Vec<u8>, String> {
    let Some(vm) = JVM.get() else { return Err("JVM unavailable".into()) };
    vm.attach_current_thread(|env| -> jni::errors::Result<Option<Vec<u8>>> {
        let ju = env.new_string(uri)?;
        let res = env.call_method(act.as_obj(), jni_str!("safReadImage"), jni_sig!("(Ljava/lang/String;)[B"), &[JValue::Object(&ju)])?;
        let obj = res.l()?;
        if obj.is_null() {
            return Ok(None);
        }
        let arr = env.cast_local::<JByteArray>(obj)?;
        Ok(Some(env.convert_byte_array(&arr)?))
    })
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "Couldn't read file from folder".to_string())
}

/// Bridges Android JS extensions (`holo-ext-js`) onto Android's OkHttp HTTP/2 + Conscrypt TLS +
/// Secure DNS stack so JS extensions have the exact same network reliability as native APK extensions.
struct AndroidOkHttpNet {
    act: Global<JObject<'static>>,
}

impl holo_ext_js::net::Net for AndroidOkHttpNet {
    fn send(&self, req: &holo_ext_js::net::Request) -> Result<holo_ext_js::net::Response, String> {
        let Some(vm) = JVM.get() else { return Err("JVM unavailable".into()) };
        let sent_ms = holo_ext_js::net::now_ms();
        let mut hdrs = String::new();
        for (k, v) in &req.headers {
            if k.eq_ignore_ascii_case("accept-encoding") || k.eq_ignore_ascii_case("content-length") {
                continue;
            }
            hdrs.push_str(&k.replace(['\r', '\n', '\0'], " "));
            hdrs.push('\n');
            hdrs.push_str(&v.replace(['\r', '\n', '\0'], " "));
            hdrs.push('\n');
        }
        let raw = vm
            .attach_current_thread(|env| -> jni::errors::Result<Vec<u8>> {
                let jm = env.new_string(&req.method)?;
                let ju = env.new_string(&req.url)?;
                let jh = env.new_string(&hdrs)?;
                let jb = env.byte_array_from_slice(&req.body)?;
                let res = env.call_method(
                    self.act.as_obj(),
                    jni_str!("onJsHttpSend"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[B)[B"),
                    &[JValue::Object(&jm), JValue::Object(&ju), JValue::Object(&jh), JValue::Object(&jb)],
                )?;
                let obj = res.l()?;
                if obj.is_null() {
                    return Ok(Vec::new());
                }
                let arr = env.cast_local::<JByteArray>(obj)?;
                env.convert_byte_array(&arr)
            })
            .map_err(|e| format!("Android HTTP JNI error: {e}"))?;
        let received_ms = holo_ext_js::net::now_ms();
        if raw.is_empty() {
            return Err("Empty response from Android HTTP stack".into());
        }
        if raw[0] == 0 {
            return Err(String::from_utf8_lossy(&raw[1..]).into_owned());
        }
        if raw.len() < 7 {
            return Err("Truncated response from Android HTTP stack".into());
        }
        let status = u16::from_be_bytes([raw[1], raw[2]]);
        let hdr_len = u32::from_be_bytes([raw[3], raw[4], raw[5], raw[6]]) as usize;
        if raw.len() < 7 + hdr_len {
            return Err("Truncated headers from Android HTTP stack".into());
        }
        let hdr_text = String::from_utf8_lossy(&raw[7..7 + hdr_len]);
        let mut headers = Vec::new();
        let mut lines = hdr_text.split('\n');
        while let (Some(k), Some(v)) = (lines.next(), lines.next()) {
            if !k.is_empty() {
                headers.push((k.to_string(), v.to_string()));
            }
        }
        let body = raw[7 + hdr_len..].to_vec();
        Ok(holo_ext_js::net::Response {
            status,
            reason: String::new(),
            headers,
            body,
            sent_ms,
            received_ms,
        })
    }
}

/// Spawns a short-lived local/background I/O or decode task at background E-core QoS (`nice = 10`
/// + efficiency CPU affinity) so it never inherits the render thread's `URGENT_DISPLAY (-8)`.
fn spawn_bg(f: impl FnOnce() + Send + 'static) {
    thread::spawn(move || {
        holo_ext_js::stream::set_thread_qos(true);
        f();
    });
}

/// Executes Local Source (`source_id == 0`) commands on a background thread
/// (direct Rust I/O for filesystem paths; Android SAF `ContentResolver` for `content://` URIs).
fn handle_local_cmd(cmd: &AppCmd, state: &AppState, activity: Option<&Global<JObject<'static>>>) -> bool {
    if translate::handle(cmd, state) {
        return true;
    }
    if tracking::handle(cmd) || sync::handle(cmd) {
        return true;
    }
    match cmd {
        AppCmd::FetchSourceFeed { source_id, query, .. } if *source_id == LOCAL_SOURCE_ID => {
            let dir = state.settings.local_dir.clone();
            let q = query.trim().to_string();
            let act = is_saf_uri(&dir).then(|| clone_activity(activity)).flatten();
            spawn_bg(move || {
                let json = if let Some(act) = act {
                    saf_scan_manga(&act, &dir, &q).unwrap_or_else(|| "[]".into())
                } else {
                    let ql = q.to_ascii_lowercase();
                    let mut items = local::scan_local_manga(Path::new(&dir));
                    if !ql.is_empty() {
                        items.retain(|m| m.title.to_ascii_lowercase().contains(&ql));
                    }
                    serde_json::to_string(&items).unwrap_or_else(|_| "[]".into())
                };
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
        AppCmd::FetchGlobalSearch { source_id, query } | AppCmd::FetchMigrateMatch { source_id, query }
            if *source_id == LOCAL_SOURCE_ID =>
        {
            let dir = state.settings.local_dir.clone();
            let q = query.clone();
            let act = is_saf_uri(&dir).then(|| clone_activity(activity)).flatten();
            spawn_bg(move || {
                let json = if let Some(act) = act {
                    saf_scan_manga(&act, &dir, &q).unwrap_or_else(|| "[]".into())
                } else {
                    let ql = q.trim().to_ascii_lowercase();
                    let mut items = local::scan_local_manga(Path::new(&dir));
                    if !ql.is_empty() {
                        items.retain(|m| m.title.to_ascii_lowercase().contains(&ql));
                    }
                    serde_json::to_string(&items).unwrap_or_else(|_| "[]".into())
                };
                send(Msg::GlobalSearchLoaded {
                    source_id: LOCAL_SOURCE_ID,
                    query: q,
                    items_json: json,
                    error: None,
                });
            });
            true
        }
        AppCmd::FetchMangaDetails { source_id, .. } if *source_id == LOCAL_SOURCE_ID => true,
        AppCmd::FetchChapters { source_id, manga_url, .. } if *source_id == LOCAL_SOURCE_ID => {
            let url = manga_url.clone();
            let act = is_saf_uri(&url).then(|| clone_activity(activity)).flatten();
            spawn_bg(move || {
                let chapters = if let Some(act) = act {
                    let raw = saf_scan_chapters(&act, &url).unwrap_or_else(|| "[]".into());
                    serde_json::from_str::<Vec<ChapterItem>>(&raw).unwrap_or_default()
                } else {
                    local::scan_local_chapters(Path::new(&url))
                };
                send(Msg::ChaptersLoaded { source_id: LOCAL_SOURCE_ID, manga_url: url, chapters, error: String::new() });
            });
            true
        }
        AppCmd::FetchPageList { source_id, chapter_url } if *source_id == LOCAL_SOURCE_ID => {
            let url = chapter_url.clone();
            let act = is_saf_uri(&url).then(|| clone_activity(activity)).flatten();
            spawn_bg(move || {
                let json = if let Some(act) = act {
                    saf_list_pages(&act, &url).unwrap_or_else(|| "[]".into())
                } else {
                    let pages = local::list_local_pages(Path::new(&url));
                    serde_json::to_string(&pages).unwrap_or_else(|_| "[]".into())
                };
                send(Msg::PageListLoaded {
                    source_id: LOCAL_SOURCE_ID,
                    chapter_url: url,
                    pages_json: json,
                    error: String::new(),
                });
            });
            true
        }
        AppCmd::FetchSourceFeed { source_id, query, .. } if *source_id == manga_core::model::LOCAL_NOVEL_SOURCE_ID => {
            let dir = state.settings.local_dir.clone();
            let ql = query.trim().to_ascii_lowercase();
            spawn_bg(move || {
                let mut items = manga_core::novel::scan_local_novels(Path::new(&dir));
                if !ql.is_empty() {
                    items.retain(|m| m.title.to_ascii_lowercase().contains(&ql));
                }
                let json = serde_json::to_string(&items).unwrap_or_else(|_| "[]".into());
                send(Msg::SourceFeedLoaded {
                    source_id: manga_core::model::LOCAL_NOVEL_SOURCE_ID,
                    page: 1,
                    items_json: json,
                    has_next: false,
                    error: String::new(),
                });
            });
            true
        }
        AppCmd::FetchChapters { source_id, manga_url, .. } if *source_id == manga_core::model::LOCAL_NOVEL_SOURCE_ID => {
            let url = manga_url.clone();
            spawn_bg(move || {
                let chapters = manga_core::novel::list_local_novel_chapters(&url);
                send(Msg::ChaptersLoaded {
                    source_id: manga_core::model::LOCAL_NOVEL_SOURCE_ID,
                    manga_url: url,
                    chapters,
                    error: String::new(),
                });
            });
            true
        }
        AppCmd::FetchNovelChapter { source_id, chapter_url } if *source_id == manga_core::model::LOCAL_NOVEL_SOURCE_ID => {
            let url = chapter_url.clone();
            spawn_bg(move || {
                let (doc, error) = match manga_core::novel::load_local_novel_chapter(&url) {
                    Ok(d) => (Some(d), None),
                    Err(e) => (None, Some(e)),
                };
                send(Msg::NovelChapterLoaded {
                    source_id: manga_core::model::LOCAL_NOVEL_SOURCE_ID,
                    chapter_url: url,
                    doc,
                    error,
                });
            });
            true
        }
        AppCmd::FetchMangaDetails { source_id, .. } if *source_id == manga_core::model::LOCAL_NOVEL_SOURCE_ID => true,
        AppCmd::FetchGlobalSearch { source_id, query }
        | AppCmd::FetchMigrateMatch { source_id, query }
            if *source_id == manga_core::model::LOCAL_NOVEL_SOURCE_ID =>
        {
            let dir = state.settings.local_dir.clone();
            let q = query.clone();
            let ql = q.trim().to_ascii_lowercase();
            spawn_bg(move || {
                let mut items = manga_core::novel::scan_local_novels(Path::new(&dir));
                if !ql.is_empty() {
                    items.retain(|m| m.title.to_ascii_lowercase().contains(&ql));
                }
                let json = serde_json::to_string(&items).unwrap_or_else(|_| "[]".into());
                send(Msg::GlobalSearchLoaded {
                    source_id: manga_core::model::LOCAL_NOVEL_SOURCE_ID,
                    query: q,
                    items_json: json,
                    error: None,
                });
            });
            true
        }
        AppCmd::LoadDownloadedEpisode { path } => {
            let dir = path.clone();
            spawn_bg(move || {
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
            spawn_bg(move || {
                let (text, error) = match std::fs::read(u.trim_start_matches("file://")) {
                    Ok(b) => (String::from_utf8_lossy(&b).into_owned(), String::new()),
                    Err(e) => (String::new(), e.to_string()),
                };
                send(Msg::SubtitleLoaded { url: u, text, error });
            });
            true
        }
        AppCmd::FetchPageImage { source_id, page_key, page_index, image_url, .. }
            if *source_id == LOCAL_SOURCE_ID
                || *source_id == manga_core::model::LOCAL_NOVEL_SOURCE_ID
                || image_url.starts_with("file://")
                || image_url.starts_with("cbz://")
                || image_url.starts_with(manga_core::novel::EPUB_SCHEME)
                || is_saf_uri(image_url) =>
        {
            let key = page_key.clone();
            let idx = *page_index;
            let uri = image_url.clone();
            let act = is_saf_uri(&uri).then(|| clone_activity(activity)).flatten();
            spawn_bg(move || {
                let decoded = if uri.starts_with(manga_core::novel::EPUB_SCHEME) {
                    manga_core::novel::load_local_novel_resource(&uri)
                        .and_then(|(b, _)| local::decode_local_bytes(&b, 2400))
                } else if let Some(act) = act {
                    saf_read_bytes(&act, &uri).and_then(|b| local::decode_local_bytes(&b, 2400))
                } else {
                    local::decode_local_image(&uri, 2400)
                };
                match decoded {
                    Ok((w, h, rgba)) => send(Msg::PageImageLoaded { page_key: key, page_index: idx, w, h, rgba }),
                    Err(e) => send(Msg::PageFailed { page_key: key, page_index: idx, error: format!("Couldn't open this page: {e}") }),
                }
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
            let act = is_saf_uri(&dl).then(|| clone_activity(activity)).flatten();
            spawn_bg(move || {
                let json = if let Some(act) = act {
                    saf_list_pages(&act, &dl).unwrap_or_else(|| "[]".into())
                } else {
                    let pages = local::list_local_pages(Path::new(&dl));
                    serde_json::to_string(&pages).unwrap_or_else(|_| "[]".into())
                };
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
            spawn_bg(move || {
                let _ = std::fs::remove_dir_all(Path::new(&dl));
            });
            true
        }
        AppCmd::FetchCoverImage { source_id, cover_key, url, prefetch_only: _ }
            if *source_id == LOCAL_SOURCE_ID
                || *source_id == manga_core::model::LOCAL_NOVEL_SOURCE_ID
                || url.starts_with(manga_core::novel::EPUB_SCHEME)
                || is_saf_uri(url) =>
        {
            let key = cover_key.clone();
            let uri = url.clone();
            let act = is_saf_uri(&uri).then(|| clone_activity(activity)).flatten();
            spawn_bg(move || {
                let decoded = if uri.starts_with(manga_core::novel::EPUB_SCHEME) {
                    manga_core::novel::load_local_novel_resource(&uri)
                        .and_then(|(b, _)| local::decode_local_bytes(&b, 360))
                } else if let Some(act) = act {
                    saf_read_bytes(&act, &uri).and_then(|b| local::decode_local_bytes(&b, 360))
                } else {
                    local::decode_local_image(&uri, 360)
                };
                match decoded {
                    Ok((w, h, rgba)) if w > 0 && h > 0 => {
                        let sq = if w == 192 && h == 192 && rgba.len() == 192 * 192 * 4 {
                            rgba
                        } else {
                            manga_draw::shape::fit_cover_square(&rgba, w, h, 192)
                        };
                        send(Msg::CoverLoaded { cover_key: key, w: 192, h: 192, rgba: sq });
                    }
                    _ => send(Msg::CoverLoaded { cover_key: key, w: 0, h: 0, rgba: Vec::new() }),
                }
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

fn wants_direct_video_surface(state: &AppState, has_wgpu: bool) -> bool {
    !has_wgpu
        || (!matches!(state.settings.player_upscaler.as_str(), "anime4k" | "nis")
            && state.settings.player_smooth == 0)
}

fn wants_ui_layer_hidden(state: &AppState, direct_overlay_active: bool) -> bool {
    direct_overlay_active
        && state.screen == Screen::Player
        && state.sub_overlay_rect.is_none()
        && state.toast_msg.is_empty()
        && !state.jump_open
        && state.choice_menu.is_none()
        && state.player.as_ref().is_some_and(|p| {
            p.playing
                && !p.buffering
                && !p.osd_visible
                && !p.drawer_open
                && p.clip_start_ms.is_none()
                && p.error.is_none()
        })
}

fn set_ui_layer_visible(activity: &Global<JObject<'static>>, visible: bool) {
    let Some(vm) = JVM.get() else { return };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        env.call_method(activity.as_obj(), jni_str!("onSetUiLayerVisible"), jni_sig!("(Z)V"), &[JValue::Bool(visible)])?;
        Ok(())
    });
}

fn clone_jobject(obj: &Global<JObject<'static>>) -> Option<Global<JObject<'static>>> {
    let vm = JVM.get()?;
    vm.attach_current_thread(|env| env.new_global_ref(obj.as_obj())).ok()
}

fn set_player_keep_screen_on(activity: &Global<JObject<'static>>, on: bool) {
    let Some(vm) = JVM.get() else { return };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        env.call_method(activity.as_obj(), jni_str!("onSetPlayerKeepScreenOn"), jni_sig!("(Z)V"), &[JValue::Bool(on)])?;
        Ok(())
    });
}

fn set_video_upscaler(activity: &Global<JObject<'static>>, mode: &str) {
    let Some(vm) = JVM.get() else { return };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let jmode = env.new_string(mode)?;
        env.call_method(
            activity.as_obj(),
            jni_str!("onSetVideoUpscaler"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&jmode)],
        )?;
        Ok(())
    });
}

fn set_video_overlay(activity: &Global<JObject<'static>>, visible: bool, w: i32, h: i32, fps: f32) {
    let Some(vm) = JVM.get() else { return };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        env.call_method(
            activity.as_obj(),
            jni_str!("onSetVideoOverlay"),
            jni_sig!("(ZIIF)V"),
            &[JValue::Bool(visible), JValue::Int(w), JValue::Int(h), JValue::Float(fps)],
        )?;
        Ok(())
    });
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

fn direct_call_focus(activity: &Global<JObject<'static>>, paused: Option<bool>, volume: Option<f32>) {
    let Some(vm) = JVM.get() else { return };
    let p = match paused {
        Some(false) => 0,
        Some(true) => 1,
        None => -1,
    };
    let v = volume.unwrap_or(-1.0);
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        env.call_method(activity.as_obj(), jni_str!("onDirectFocus"), jni_sig!("(IF)V"), &[JValue::Int(p), JValue::Float(v)])?;
        Ok(())
    });
}

fn direct_call_osd_visible(activity: &Global<JObject<'static>>, visible: bool) {
    let Some(vm) = JVM.get() else { return };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        env.call_method(activity.as_obj(), jni_str!("onDirectOsdVisible"), jni_sig!("(Z)V"), &[JValue::Bool(visible)])?;
        Ok(())
    });
}

fn direct_call_subtitle(activity: &Global<JObject<'static>>, sub_gen: u64, text: &str) {
    let Some(vm) = JVM.get() else { return };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let jt = env.new_string(text)?;
        env.call_method(
            activity.as_obj(),
            jni_str!("onDirectSubtitle"),
            jni_sig!("(JLjava/lang/String;)V"),
            &[JValue::Long(sub_gen as i64), JValue::Object(&jt)],
        )?;
        Ok(())
    });
}

fn direct_call_failover(activity: &Global<JObject<'static>>) {
    let Some(vm) = JVM.get() else { return };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        env.call_method(activity.as_obj(), jni_str!("onDirectFailover"), jni_sig!("()V"), &[])?;
        Ok(())
    });
}

fn dispatch_jni_cmd(activity: &Global<JObject<'static>>, cmd: AppCmd, allow_direct: bool) {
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
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;JLjava/lang/String;Ljava/lang/String;Z)V"),
                    &[
                        JValue::Object(&ju),
                        JValue::Object(&jh),
                        JValue::Long(resume_ms),
                        JValue::Object(&jt),
                        JValue::Object(&ja),
                        JValue::Bool(allow_direct),
                    ],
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
                env.call_method(obj, jni_str!("onDirectPause"), jni_sig!("(Z)V"), &[JValue::Bool(true)])?;
            }
            AppCmd::ResumePlayer => {
                env.call_method(obj, jni_str!("onDirectPause"), jni_sig!("(Z)V"), &[JValue::Bool(false)])?;
            }
            AppCmd::SeekPlayer { ms } => {
                env.call_method(obj, jni_str!("onDirectSeek"), jni_sig!("(J)V"), &[JValue::Long(ms)])?;
            }
            AppCmd::SetFileTrack { kind, id } => {
                let is_sub = kind == manga_core::player::TrackKind::Sub;
                env.call_method(
                    obj,
                    jni_str!("onDirectSelectTrack"),
                    jni_sig!("(ZJ)V"),
                    &[JValue::Bool(is_sub), JValue::Long(id.unwrap_or(-1))],
                )?;
            }
            AppCmd::SetPlayerSpeed { speed } => {
                env.call_method(obj, jni_str!("onDirectSpeed"), jni_sig!("(F)V"), &[JValue::Float(speed)])?;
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
            AppCmd::CancelMigrateSearch => {
                env.call_method(obj, jni_str!("onCancelMigrateSearch"), jni_sig!("()V"), &[])?;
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
            AppCmd::FetchNovelChapter { source_id, chapter_url } => {
                send(Msg::NovelChapterLoaded {
                    source_id,
                    chapter_url,
                    doc: None,
                    error: Some("This novel extension isn't installed or loaded".into()),
                });
            }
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
            AppCmd::FetchCoverImage { source_id, cover_key, url, prefetch_only } => {
                let jk = env.new_string(&cover_key)?;
                let ju = env.new_string(&url)?;
                env.call_method(
                    obj,
                    jni_str!("onFetchCoverImage"),
                    jni_sig!("(JLjava/lang/String;Ljava/lang/String;Z)V"),
                    &[
                        JValue::Long(source_id),
                        JValue::Object(&jk),
                        JValue::Object(&ju),
                        JValue::Bool(prefetch_only),
                    ],
                )?;
            }
            AppCmd::SavePageImage { source_id, page_index, page_url, image_url, suggested_name, crop } => {
                let jp = env.new_string(&page_url)?;
                let ji = env.new_string(&image_url)?;
                let jn = env.new_string(&suggested_name)?;
                let [cx, cy, cw, ch] = crop.unwrap_or([0.0, 0.0, 0.0, 0.0]);
                env.call_method(
                    obj,
                    jni_str!("onSavePageImage"),
                    jni_sig!("(JILjava/lang/String;Ljava/lang/String;Ljava/lang/String;FFFF)V"),
                    &[
                        JValue::Long(source_id),
                        JValue::Int(page_index),
                        JValue::Object(&jp),
                        JValue::Object(&ji),
                        JValue::Object(&jn),
                        JValue::Float(cx),
                        JValue::Float(cy),
                        JValue::Float(cw),
                        JValue::Float(ch),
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
            AppCmd::RestoreBackupFile { path, to_private } => {
                send(Msg::RestoreBackup { path, to_private });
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
            AppCmd::UpdateCachePolicy { pool_mb, ttl_days } => {
                env.call_method(
                    obj,
                    jni_str!("onUpdateCachePolicy"),
                    jni_sig!("(II)V"),
                    &[JValue::Int(pool_mb as i32), JValue::Int(ttl_days as i32)],
                )?;
            }
            AppCmd::ConfigureLanCache { .. } | AppCmd::RefreshCacheStatus => {}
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
                #[cfg(not(feature = "appstore"))]
                {
                    let (js, jk) = (env.new_string(&source)?, env.new_string(&keys)?);
                    env.call_method(obj, jni_str!("onDownloadTorrentio"), jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"), &[JValue::Object(&js), JValue::Object(&jk)])?;
                }
                #[cfg(feature = "appstore")]
                let _ = (source, keys);
            }
            AppCmd::CheckTorrentioUpdate { source, keys, mobile_data } => {
                #[cfg(not(feature = "appstore"))]
                {
                    let (js, jk) = (env.new_string(&source)?, env.new_string(&keys)?);
                    env.call_method(obj, jni_str!("onCheckTorrentioUpdate"), jni_sig!("(Ljava/lang/String;Ljava/lang/String;Z)V"), &[JValue::Object(&js), JValue::Object(&jk), JValue::Bool(mobile_data)])?;
                }
                #[cfg(feature = "appstore")]
                let _ = (source, keys, mobile_data);
            }
            AppCmd::UpdateTorrentio { source, keys } => {
                #[cfg(not(feature = "appstore"))]
                {
                    let (js, jk) = (env.new_string(&source)?, env.new_string(&keys)?);
                    env.call_method(obj, jni_str!("onUpdateTorrentio"), jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"), &[JValue::Object(&js), JValue::Object(&jk)])?;
                }
                #[cfg(feature = "appstore")]
                let _ = (source, keys);
            }
            // The add-on's settings, with the same four names the add-on takes; the phone sends them
            // to a running add-on and again after each start.
            AppCmd::TorrentioSettings { store_limit_bytes, up_limit_bps, mobile_data, torrentio_base } => {
                #[cfg(not(feature = "appstore"))]
                {
                    let json = serde_json::json!({"store_limit_bytes": store_limit_bytes, "up_limit_bps": up_limit_bps, "mobile_data": mobile_data, "torrentio_base": torrentio_base}).to_string();
                    let jj = env.new_string(&json)?;
                    env.call_method(obj, jni_str!("onTorrentioSettings"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&jj)])?;
                }
                #[cfg(feature = "appstore")]
                let _ = (store_limit_bytes, up_limit_bps, mobile_data, torrentio_base);
            }
            AppCmd::InstallNpuRuntime => {
                #[cfg(not(feature = "appstore"))]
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
                #[cfg(not(feature = "appstore"))]
                {
                    let ju = env.new_string(manga_core::app_update::api_url(include_prerelease))?;
                    env.call_method(obj, jni_str!("onCheckAppUpdate"), jni_sig!("(Ljava/lang/String;Z)V"), &[JValue::Object(&ju), JValue::Bool(quiet)])?;
                }
                #[cfg(feature = "appstore")]
                let _ = (include_prerelease, quiet);
            }
            AppCmd::DownloadAppUpdate { version: _, url, asset_name, size, sha256, checksums_url } => {
                #[cfg(not(feature = "appstore"))]
                {
                    let (ju, jn, js, jc) = (env.new_string(&url)?, env.new_string(&asset_name)?, env.new_string(&sha256)?, env.new_string(&checksums_url)?);
                    env.call_method(
                        obj,
                        jni_str!("onDownloadAppUpdate"),
                        jni_sig!("(Ljava/lang/String;Ljava/lang/String;JLjava/lang/String;Ljava/lang/String;)V"),
                        &[JValue::Object(&ju), JValue::Object(&jn), JValue::Long(size as i64), JValue::Object(&js), JValue::Object(&jc)],
                    )?;
                }
                #[cfg(feature = "appstore")]
                let _ = (url, asset_name, size, sha256, checksums_url);
            }
            AppCmd::CancelAppUpdate => {
                #[cfg(not(feature = "appstore"))]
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
            AppCmd::OpenLiveUpdateSettings => {
                env.call_method(obj, jni_str!("onOpenLiveUpdateSettings"), jni_sig!("()V"), &[])?;
            }
            AppCmd::SyncAiringAlerts(alerts) => {
                let json = serde_json::to_string(&alerts).unwrap_or_else(|_| "[]".into());
                let jj = env.new_string(&json)?;
                env.call_method(
                    obj,
                    jni_str!("onSyncAiringAlerts"),
                    jni_sig!("(Ljava/lang/String;)V"),
                    &[JValue::Object(&jj)],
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
            // The tracking and sync workers take their own commands (desktop server is desktop-only).
            AppCmd::Tracking(_) | AppCmd::Sync(_) | AppCmd::DesktopServer(_) => {}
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
            // Handled directly by background FFmpeg clipper in flush_cmds.
            AppCmd::ExportVideoClip { .. } => {}
            AppCmd::ScanQrCode => {
                env.call_method(obj, jni_str!("onScanQrCode"), jni_sig!("()V"), &[])?;
            }
            AppCmd::BleStartReceive { device_name } => {
                let dn = env.new_string(&device_name)?;
                env.call_method(
                    obj,
                    jni_str!("onBleStartReceive"),
                    jni_sig!("(Ljava/lang/String;)V"),
                    &[JValue::Object(&dn)],
                )?;
            }
            AppCmd::BleStartScan => {
                env.call_method(obj, jni_str!("onBleStartScan"), jni_sig!("()V"), &[])?;
            }
            AppCmd::BleConnectPeer { peer_id } => {
                let pid = env.new_string(&peer_id)?;
                env.call_method(
                    obj,
                    jni_str!("onBleConnectPeer"),
                    jni_sig!("(Ljava/lang/String;)V"),
                    &[JValue::Object(&pid)],
                )?;
            }
            AppCmd::BleSendPackets { packets } => {
                let mut packed = Vec::new();
                for p in &packets {
                    if p.len() <= u16::MAX as usize {
                        packed.extend_from_slice(&(p.len() as u16).to_be_bytes());
                        packed.extend_from_slice(p);
                    }
                }
                let arr = env.byte_array_from_slice(&packed)?;
                env.call_method(
                    obj,
                    jni_str!("onBleSendPackets"),
                    jni_sig!("([B)V"),
                    &[JValue::Object(&arr)],
                )?;
            }
            AppCmd::BleStop => {
                env.call_method(obj, jni_str!("onBleStop"), jni_sig!("()V"), &[])?;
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
    static PANIC_HOOK: OnceLock<()> = OnceLock::new();
    PANIC_HOOK.get_or_init(|| {
        std::panic::set_hook(Box::new(|info| {
            log::error!("RUST PANIC: {info}");
        }));
    });
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let vm = env.get_java_vm()?;
        let vm_ptr = vm.get_raw().cast::<std::ffi::c_void>();
        let _ = JVM.set(vm);
        let ok = holo_rtx_player::ff::set_java_vm(None, vm_ptr);
        log::info!("holo-ffmpeg JNI VM registered: {ok}");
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
    static PANIC_HOOK: OnceLock<()> = OnceLock::new();
    PANIC_HOOK.get_or_init(|| {
        std::panic::set_hook(Box::new(|info| {
            log::error!("RUST PANIC: {info}");
        }));
    });
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let vm = env.get_java_vm()?;
        let vm_ptr = vm.get_raw().cast::<std::ffi::c_void>();
        let _ = JVM.set(vm);
        let ok = holo_rtx_player::ff::set_java_vm(None, vm_ptr);
        log::info!("holo-ffmpeg JNI VM registered: {ok}");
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

/// Android's JobScheduler ended the background job early: checkpoint unfinished cycle & stop fetches.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_AutoUpdate_nativePauseAutoUpdate(_env: EnvUnowned<'_>, _this: JObject<'_>) {
    send(Msg::PauseBackgroundUpdate);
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

/// A website opened an add-repo or add-extension deep link.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeDeepLink(mut env: EnvUnowned<'_>, _this: JObject<'_>, url: JString<'_>) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::DeepLink(jstr(env, &url)));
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
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeDebugPlayUrl(mut env: EnvUnowned<'_>, _this: JObject<'_>, url: JString<'_>) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::DebugPlayUrl(jstr(env, &url)));
        Ok(())
    });
}

static SURFACE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeSurfaceReady(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    surface: JObject<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let win = unsafe { ndk_sys::ANativeWindow_fromSurface(env.get_raw().cast(), surface.as_raw().cast()) };
        if !win.is_null() {
            let surf_gen = SURFACE_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
            send(Msg::SurfaceReady(win as usize, surf_gen));
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeSurfaceDestroyed(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    SURFACE_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    send(Msg::SurfaceDestroyed);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeVideoSurfaceReady(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    surface: JObject<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        if let Ok(gref) = env.new_global_ref(surface) {
            send(Msg::VideoSurfaceReady(gref));
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeVideoSurfaceDestroyed(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    send(Msg::VideoSurfaceDestroyed);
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
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeLiveUpdateStatus(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    supported: jboolean,
    enabled: jboolean,
) {
    send(Msg::LiveUpdateStatus { supported, enabled });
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

static APP_DATA_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeClipSaved(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    place: JString<'_>,
    error: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let place = jstr(env, &place);
        let error = jstr(env, &error);
        send(Msg::ClipSaved { place, error });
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
#[cfg(not(feature = "appstore"))]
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
#[cfg(not(feature = "appstore"))]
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
        let one = |code: jint, bytes: &JByteArray<'_>| -> jni::errors::Result<Fetched> {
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
#[cfg(not(feature = "appstore"))]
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
        let one = |code: jint, bytes: &JByteArray<'_>| -> jni::errors::Result<Fetched> {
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
#[cfg(not(feature = "appstore"))]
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

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeHoloPlay(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    url: JString<'_>,
    resume_ms: jlong,
    audio_json: JString<'_>,
    start_paused: jboolean,
    speed: jfloat,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let u = jstr(env, &url);
        let aj = jstr(env, &audio_json);
        let mut audio_urls = Vec::new();
        let mut audio_names = Vec::new();
        if let Ok(serde_json::Value::Array(arr)) = serde_json::from_str::<serde_json::Value>(&aj) {
            for item in arr {
                if let Some(au) = item.get("url").and_then(|v| v.as_str())
                    && !au.is_empty()
                {
                    audio_urls.push(au.to_string());
                    audio_names.push(item.get("lang").and_then(|v| v.as_str()).unwrap_or("").to_string());
                }
            }
        }
        send(Msg::HoloPlay {
            url: u,
            resume_ms,
            audio_urls,
            audio_names,
            start_paused,
            speed: if speed > 0.1 { speed } else { 1.0 },
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeDirectActive(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    active: jboolean,
) {
    send(Msg::DirectActive(active));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeDirectOverlay(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    active: jboolean,
    w: jint,
    h: jint,
    fps: jfloat,
) {
    send(Msg::DirectOverlay { active, w: w.max(0) as u32, h: h.max(0) as u32, fps });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeDirectSubOverlay(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    w: jint,
    h: jint,
    rgba: jni::objects::JByteArray<'_>,
    nx: jfloat,
    ny: jfloat,
    nw: jfloat,
    nh: jfloat,
) {
    if w <= 0 || h <= 0 || rgba.is_null() {
        send(Msg::SubOverlay(None));
        return;
    }
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let bytes = env.convert_byte_array(&rgba)?;
        send(Msg::SubOverlay(Some(holo_rtx_player::engine::SubOverlayFrame {
            w: w as u32,
            h: h as u32,
            rgba: bytes,
            norm_rect: [nx, ny, nw, nh],
        })));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeDirectState(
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
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeDirectTracks(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    json: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::FileTracks(jstr(env, &json)));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeDirectEnded(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    send(Msg::PlaybackCompleted);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeHoloFocus(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    paused: jint,
    volume: jfloat,
) {
    let p = match paused {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    let v = (volume >= 0.0).then_some(volume);
    send(Msg::HoloFocus { paused: p, volume: v });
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
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeWebViewCookies(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    url: JString<'_>,
    final_url: JString<'_>,
    cookies: JString<'_>,
    user_agent: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::WebViewCookies {
            url: jstr(env, &url),
            final_url: jstr(env, &final_url),
            cookies: jstr(env, &cookies),
            ua: jstr(env, &user_agent),
        });
        Ok(())
    });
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
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePlayerLevels(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    volume: jfloat,
    brightness: jfloat,
) {
    send(Msg::PlayerLevels { volume, brightness });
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
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeBlePeerFound(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    id: JString<'_>,
    name: JString<'_>,
    rssi: jint,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::BlePeerFound {
            id: jstr(env, &id),
            name: jstr(env, &name),
            rssi,
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeBleConnected(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    mtu: jint,
) {
    send(Msg::BleConnected(mtu.max(23) as usize));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeBleMtuChanged(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    mtu: jint,
) {
    send(Msg::BleMtuChanged(mtu.max(23) as usize));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeBleRx(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    data: JByteArray<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        if let Ok(bytes) = env.convert_byte_array(&data) {
            send(Msg::BleRx(bytes));
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeBleError(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    msg: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        send(Msg::BleError(jstr(env, &msg)));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeBleDisconnected(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    send(Msg::BleDisconnected);
}

struct QrStreamSession {
    decoder: holo_sync_client::qr_fountain::QrFountainDecoder,
    completed: Option<Vec<u8>>,
}

static QR_STREAM: std::sync::OnceLock<Mutex<QrStreamSession>> = std::sync::OnceLock::new();

fn qr_stream() -> &'static Mutex<QrStreamSession> {
    QR_STREAM.get_or_init(|| {
        Mutex::new(QrStreamSession {
            decoder: holo_sync_client::qr_fountain::QrFountainDecoder::new(),
            completed: None,
        })
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeFinishOfflineQrBackup(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    if let Ok(mut slot) = qr_stream().lock() {
        if let Some(bytes) = slot.completed.take() {
            send(Msg::OfflineQrBackup(bytes));
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_QrScannerActivity_nativeQrStreamReset(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) {
    if let Ok(mut slot) = qr_stream().lock() {
        slot.decoder.reset();
        slot.completed = None;
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_QrScannerActivity_nativeQrStreamStatus(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
) -> jni::sys::jstring {
    let mut out: jni::sys::jstring = std::ptr::null_mut();
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let reply = if let Ok(slot) = qr_stream().lock() {
            if let Some((solved, total, total_bytes)) = slot.decoder.progress() {
                format!("PROGRESS:{solved}:{total}:{total_bytes}")
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        out = env.new_string(reply)?.into_raw();
        Ok(())
    });
    out
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_QrScannerActivity_nativeQrStreamFeed(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    code: JString<'_>,
) -> jni::sys::jstring {
    use holo_sync_client::qr_fountain::{QrDecodeStatus, QrFountainDecoder};
    let mut out: jni::sys::jstring = std::ptr::null_mut();
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let raw = jstr(env, &code);
        let trimmed = raw.trim();
        let reply = if !QrFountainDecoder::is_fountain_frame(trimmed) {
            "SINGLE".to_string()
        } else if let Ok(mut slot) = qr_stream().lock() {
            match slot.decoder.feed(trimmed) {
                Ok(QrDecodeStatus::Progress { solved, total, total_bytes, .. }) => {
                    format!("PROGRESS:{solved}:{total}:{total_bytes}")
                }
                Ok(QrDecodeStatus::Complete { bytes, .. }) => {
                    slot.completed = Some(bytes);
                    slot.decoder.reset();
                    "DONE".to_string()
                }
                Err(e) => format!("ERR:{e}"),
            }
        } else {
            "ERR:lock".to_string()
        };
        out = env.new_string(reply)?.into_raw();
        Ok(())
    });
    out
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
                if s.starts_with("hololan1://")
                    || holo_sync_client::qr_fountain::QrFountainDecoder::is_fountain_frame(s)
                {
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

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeLanCacheFetchCover(
    mut env: EnvUnowned<'_>,
    _this: JObject<'_>,
    url: JString<'_>,
    key: JString<'_>,
) -> jni::sys::jbyteArray {
    let mut out: jni::sys::jbyteArray = std::ptr::null_mut();
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let u = jstr(env, &url);
        let k = jstr(env, &key);
        if let Some(lan) = LAN_CACHE.get()
            && let Some(bytes) = lan.fetch_cover(&u, &k)
        {
            lan.notify_changed();
            out = env.byte_array_from_slice(&bytes)?.into_raw();
            return Ok(());
        }
        if let Some(cc) = CLOUD_CACHE.get()
            && let Some(bytes) = cc.fetch_cover(0, &u)
        {
            out = env.byte_array_from_slice(&bytes)?.into_raw();
        }
        Ok(())
    });
    out
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeLanCacheFetchPage(
    mut env: EnvUnowned<'_>,
    _this: JObject<'_>,
    source_id: jlong,
    url: JString<'_>,
) -> jni::sys::jbyteArray {
    let mut out: jni::sys::jbyteArray = std::ptr::null_mut();
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let u = jstr(env, &url);
        if let Some(lan) = LAN_CACHE.get()
            && let Some(bytes) = lan.fetch_page(source_id, &u, None, None)
        {
            lan.notify_changed();
            out = env.byte_array_from_slice(&bytes)?.into_raw();
            return Ok(());
        }
        if let Some(cc) = CLOUD_CACHE.get()
            && let Some(bytes) = cc.fetch_page(source_id, &u)
        {
            out = env.byte_array_from_slice(&bytes)?.into_raw();
        }
        Ok(())
    });
    out
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeCloudCacheFetchHlsSegment(
    mut env: EnvUnowned<'_>,
    _this: JObject<'_>,
    ep_url: JString<'_>,
    seg_url: JString<'_>,
    headers_flat: jni::objects::JObjectArray<'_, JString<'_>>,
) -> jni::sys::jbyteArray {
    let mut out: jni::sys::jbyteArray = std::ptr::null_mut();
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let Some(cc) = CLOUD_CACHE.get() else {
            return Ok(());
        };
        if !cc.is_hls_active() {
            return Ok(());
        }
        let ep = jstr(env, &ep_url);
        let seg = jstr(env, &seg_url);
        let len = headers_flat.len(env).unwrap_or(0);
        let mut hdrs = Vec::with_capacity(len / 2);
        let mut i = 0;
        while i + 1 < len {
            let k = headers_flat.get_element(env, i).ok().map(|s| jstr(env, &s)).unwrap_or_default();
            let v = headers_flat.get_element(env, i + 1).ok().map(|s| jstr(env, &s)).unwrap_or_default();
            if !k.is_empty() && !v.is_empty() {
                hdrs.push((k, v));
            }
            i += 2;
        }
        if let Some(bytes) = cc.fetch_hls_segment_or_tee(0, &ep, &seg, &seg, &hdrs) {
            out = env.byte_array_from_slice(&bytes)?.into_raw();
        }
        Ok(())
    });
    out
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativePinCurrentThread(
    _env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    background: jboolean,
) {
    if background {
        holo_ext_js::stream::pin_android_efficiency(true);
    } else {
        holo_ext_js::stream::pin_android_render_off_prime();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_mangareader_app_MainActivity_nativeCloudflareDetected(
    mut env: EnvUnowned<'_>,
    _cls: JClass<'_>,
    host: JString<'_>,
) {
    let mut h = String::new();
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        h = jstr(env, &host);
        Ok(())
    });
    if !h.is_empty() {
        send(Msg::CloudflareHost(h));
    }
}
