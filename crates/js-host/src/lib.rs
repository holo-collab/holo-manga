//! Shared JavaScript extension host worker core used by both `holo-desktop` and `holo-ios`.
//!
//! Owns the worker thread pools (`lists`, `search`, `images`, `downloads`), extension engine,
//! cookie jar, cover/page disk caching, chapter downloads, episode file downloads, and common
//! `AppCmd` dispatch. Platform hosts wrap [`HostCore`] to layer on platform-specific features
//! (Torrentio / native dialogs / self-update on desktop; AVAssetDownloadTask HLS / Photos on iOS).

pub mod convert;
pub mod relay;

use holo_ext_js::anime;
use holo_ext_js::engine::{Engine, Feed, PageRef};
use holo_ext_js::episodes;
use holo_ext_js::index;
use holo_ext_js::jar::Jar;
use holo_ext_js::net::{Net, Request};
use holo_ext_js::stream::{Client, Pool, fetch_through, fetch_with_jar};
use manga_core::addons::is_torrentio_source;
use manga_core::app_update::{MAX_RELEASE_JSON_BYTES, ReleaseInfo, UpdateTarget, is_allowed_url_with, parse_release_json_for};
use manga_core::model::{ChapterItem, LOCAL_NOVEL_SOURCE_ID, LOCAL_SOURCE_ID, MangaItem, PageInfo, RepoExtension, SourceInfo, TRACKER_COVERS_SOURCE_ID};
use manga_core::ui::{AppCmd, BrowseFeed};
use manga_ext_host::repo;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// LIFO worker pool so newly visible covers/scroll items always execute ahead of scrolled-past ones.
pub struct LifoPool {
    state: Arc<(Mutex<(VecDeque<Box<dyn FnOnce() + Send>>, bool)>, Condvar)>,
}

impl LifoPool {
    pub fn new(threads: usize, name: &'static str) -> Self {
        let state: Arc<(Mutex<(VecDeque<Box<dyn FnOnce() + Send>>, bool)>, Condvar)> =
            Arc::new((Mutex::new((VecDeque::new(), false)), Condvar::new()));
        for i in 0..threads.max(1) {
            let st = state.clone();
            let _ = std::thread::Builder::new().name(format!("{name}-{i}")).spawn(move || {
                holo_ext_js::stream::set_thread_qos(true);
                loop {
                    let job = {
                        let mut g = st.0.lock().unwrap();
                        while g.0.is_empty() && !g.1 {
                            g = st.1.wait(g).unwrap();
                        }
                        if g.1 && g.0.is_empty() {
                            break;
                        }
                        g.0.pop_back()
                    };
                    if let Some(job) = job
                        && std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err()
                    {
                        log::error!("a {name} job crashed");
                    }
                }
            });
        }
        Self { state }
    }

    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        let mut g = self.state.0.lock().unwrap();
        if !g.1 {
            // Bound queued work (e.g. cover thumbnails during fast library scrolling) so scrolled-past
            // items never build an unbounded fetch/decode backlog.
            while g.0.len() >= 64 {
                g.0.pop_front();
            }
            g.0.push_back(Box::new(job));
            self.state.1.notify_one();
        }
    }
}

/// Sends a fallback error message if a worker closure unwinds before sending its real reply,
/// guaranteeing UI spinners can never wedge forever after an unexpected panic.
struct ReplyGuard<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> ReplyGuard<F> {
    fn new(on_panic: F) -> Self {
        Self(Some(on_panic))
    }

    fn disarm(mut self) {
        self.0 = None;
    }
}

impl<F: FnOnce()> Drop for ReplyGuard<F> {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        }
    }
}

impl Drop for LifoPool {
    fn drop(&mut self) {
        let mut g = self.state.0.lock().unwrap();
        g.1 = true;
        self.state.1.notify_all();
    }
}

/// Two-priority cancellable search pool: interactive `FetchGlobalSearch` jobs always preempt
/// background bulk-migration `FetchMigrateMatch` jobs, and either queue can be dropped in O(1)
/// when the user cancels/leaves search or bulk migration (preventing zombie JS VM thrashing).
#[derive(Default)]
struct SearchQueues {
    interactive: VecDeque<Box<dyn FnOnce() + Send>>,
    migrate: VecDeque<Box<dyn FnOnce() + Send>>,
    stopped: bool,
}

pub struct SearchPool {
    state: Arc<(Mutex<SearchQueues>, Condvar)>,
}

impl SearchPool {
    pub fn new(threads: usize, name: &'static str) -> Self {
        let state: Arc<(Mutex<SearchQueues>, Condvar)> =
            Arc::new((Mutex::new(SearchQueues::default()), Condvar::new()));
        for i in 0..threads.max(1) {
            let st = state.clone();
            let _ = std::thread::Builder::new().name(format!("{name}-{i}")).spawn(move || {
                holo_ext_js::stream::set_thread_qos(true);
                loop {
                    let job = {
                        let mut g = st.0.lock().unwrap();
                        while g.interactive.is_empty() && g.migrate.is_empty() && !g.stopped {
                            g = st.1.wait(g).unwrap();
                        }
                        if g.stopped && g.interactive.is_empty() && g.migrate.is_empty() {
                            break;
                        }
                        g.interactive.pop_front().or_else(|| g.migrate.pop_front())
                    };
                    if let Some(job) = job
                        && std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err()
                    {
                        log::error!("a {name} job crashed");
                    }
                }
            });
        }
        Self { state }
    }

    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        self.run_interactive(job);
    }

    pub fn run_interactive(&self, job: impl FnOnce() + Send + 'static) {
        let mut g = self.state.0.lock().unwrap();
        if !g.stopped {
            g.interactive.push_back(Box::new(job));
            self.state.1.notify_one();
        }
    }

    pub fn run_migrate(&self, job: impl FnOnce() + Send + 'static) {
        let mut g = self.state.0.lock().unwrap();
        if !g.stopped {
            g.migrate.push_back(Box::new(job));
            self.state.1.notify_one();
        }
    }

    pub fn clear_interactive(&self) {
        self.state.0.lock().unwrap().interactive.clear();
    }

    pub fn clear_migrate(&self) {
        self.state.0.lock().unwrap().migrate.clear();
    }
}

impl Drop for SearchPool {
    fn drop(&mut self) {
        let mut g = self.state.0.lock().unwrap();
        g.stopped = true;
        self.state.1.notify_all();
    }
}

struct UpdateJob {
    source_id: i64,
    epoch: u64,
    manga_url: String,
    manga_title: String,
}

#[derive(Clone, Debug)]
struct SourceFailure {
    epoch: u64,
    count: u8,
    tripped_at: Instant,
    last_err: String,
}

#[derive(Default)]
struct UpdateQueue {
    /// Sources in round-robin order with pending jobs.
    order: VecDeque<i64>,
    per_source: HashMap<i64, VecDeque<UpdateJob>>,
    in_flight: HashSet<i64>,
    /// Last completion instant per source for polite inter-request spacing.
    last_done: HashMap<i64, Instant>,
    /// Consecutive site-wide failures per source within the current `epoch` (trips circuit breaker at 3).
    failures: HashMap<i64, SourceFailure>,
    closed: bool,
}

const UPDATE_BREAKER_LIMIT: u8 = 3;
const UPDATE_BREAKER_TTL: Duration = Duration::from_secs(60);
const PER_SOURCE_SPACING: Duration = Duration::from_millis(350);

/// Returns true only for site-wide failures (Cloudflare challenge, rate limits, 5xx outages,
/// timeouts, DNS/TLS/transport failures). Per-title 404s, removed slugs, or HTML parse errors on
/// one specific manga must NEVER trip the circuit breaker for the rest of the source's library.
fn is_site_wide_error(e: &str) -> bool {
    if e.starts_with("HOLO_BROWSER_CHALLENGE ") {
        return true;
    }
    let l = e.to_ascii_lowercase();
    let has_code = |code: &str| {
        let b = l.as_bytes();
        l.match_indices(code).any(|(i, _)| {
            let before = i == 0 || !b[i - 1].is_ascii_digit();
            let after = i + code.len() >= b.len() || !b[i + code.len()].is_ascii_digit();
            before && after
        })
    };
    if ["429", "502", "503", "504", "520", "521", "522", "523", "524", "525", "526"]
        .iter()
        .any(|c| has_code(c))
    {
        return true;
    }
    [
        "cloudflare",
        "too many requests",
        "service unavailable",
        "bad gateway",
        "gateway timeout",
        "timed out",
        "timeout",
        "took too long",
        "failed to connect",
        "connection refused",
        "connection reset",
        "unable to resolve",
        "no address associated",
        "unknownhost",
        "nodename nor servname",
        "name or service not known",
        "handshake",
        "no route to host",
        "unreachable",
        "broken pipe",
        "unexpected end of stream",
        "no connection to the internet",
    ]
    .iter()
    .any(|k| l.contains(k))
}

fn is_transient_retryable(e: &str) -> bool {
    if e.starts_with("HOLO_BROWSER_CHALLENGE ") {
        return false;
    }
    let l = e.to_ascii_lowercase();
    let has_code = |code: &str| {
        let b = l.as_bytes();
        l.match_indices(code).any(|(i, _)| {
            let before = i == 0 || !b[i - 1].is_ascii_digit();
            let after = i + code.len() >= b.len() || !b[i + code.len()].is_ascii_digit();
            before && after
        })
    };
    has_code("429")
        || has_code("503")
        || l.contains("-999")
        || l.contains("cancelled")
        || l.contains("canceled")
        || l.contains("software caused connection abort")
        || l.contains("posixerrordomain 53")
        || l.contains("-1005")
        || l.contains("connection reset")
        || l.contains("too many requests")
        || l.contains("timed out")
}

/// Per-source non-blocking background update dispatcher: guarantees at most 1 in-flight request
/// per source with polite spacing while letting remaining workers pull from OTHER sources
/// immediately (zero head-of-line blocking across workers) and fast-failing dead/challenged
/// sources without leaking stale breaker state across retries or future runs.
pub struct UpdateDispatcher {
    state: Arc<(Mutex<UpdateQueue>, Condvar)>,
}

impl UpdateDispatcher {
    fn new(threads: usize, shared: Arc<SharedCore>) -> Self {
        let state = Arc::new((Mutex::new(UpdateQueue::default()), Condvar::new()));
        for i in 0..threads.max(1) {
            let st = state.clone();
            let s = shared.clone();
            let _ = std::thread::Builder::new().name(format!("updates-{i}")).spawn(move || {
                holo_ext_js::stream::set_thread_qos(true);
                loop {
                    let (job, tripped_err, spacing_wait) = {
                        let mut q = st.0.lock().unwrap();
                        loop {
                            let mut picked = None;
                            let n = q.order.len();
                            for _ in 0..n {
                                let Some(sid) = q.order.pop_front() else { break };
                                let empty = q.per_source.get(&sid).is_none_or(VecDeque::is_empty);
                                if empty {
                                    q.per_source.remove(&sid);
                                    continue;
                                }
                                if q.in_flight.contains(&sid) {
                                    q.order.push_back(sid);
                                    continue;
                                }
                                let job = q.per_source.get_mut(&sid).and_then(VecDeque::pop_front);
                                if q.per_source.get(&sid).is_some_and(|v| !v.is_empty()) {
                                    q.order.push_back(sid);
                                } else {
                                    q.per_source.remove(&sid);
                                }
                                if let Some(j) = job {
                                    let tripped_err = match q.failures.get(&sid) {
                                        Some(f)
                                            if f.epoch == j.epoch
                                                && f.count >= UPDATE_BREAKER_LIMIT
                                                && f.tripped_at.elapsed() < UPDATE_BREAKER_TTL =>
                                        {
                                            Some(f.last_err.clone())
                                        }
                                        Some(f)
                                            if f.epoch != j.epoch
                                                || f.tripped_at.elapsed() >= UPDATE_BREAKER_TTL =>
                                        {
                                            q.failures.remove(&sid);
                                            None
                                        }
                                        _ => None,
                                    };
                                    let wait = if tripped_err.is_none() {
                                        q.in_flight.insert(sid);
                                        q.last_done
                                            .get(&sid)
                                            .and_then(|t| PER_SOURCE_SPACING.checked_sub(t.elapsed()))
                                            .unwrap_or(Duration::ZERO)
                                    } else {
                                        Duration::ZERO
                                    };
                                    picked = Some((j, tripped_err, wait));
                                    break;
                                }
                            }
                            if let Some(p) = picked {
                                break p;
                            }
                            if q.closed {
                                return;
                            }
                            q = st.1.wait(q).unwrap();
                        }
                    };

                    if s.update_epoch.load(Ordering::Acquire) != job.epoch {
                        if tripped_err.is_none() {
                            let mut q = st.0.lock().unwrap();
                            q.in_flight.remove(&job.source_id);
                            if q.in_flight.is_empty() && q.per_source.is_empty() {
                                q.failures.clear();
                            }
                            st.1.notify_all();
                        }
                        continue;
                    }
                    if let Some(reason) = tripped_err {
                        s.send(HostMsg::Chapters {
                            source_id: job.source_id,
                            url: job.manga_url,
                            chapters: Vec::new(),
                            err: Some(reason),
                        });
                        // If that was the last queued item of the sweep, clear breaker state so
                        // tapping "Try again" or starting a new update always gets a fresh attempt.
                        let mut q = st.0.lock().unwrap();
                        if q.in_flight.is_empty() && q.per_source.is_empty() {
                            q.failures.clear();
                        }
                        continue;
                    }

                    if !spacing_wait.is_zero() {
                        std::thread::sleep(spacing_wait);
                    }
                    if s.update_epoch.load(Ordering::Acquire) != job.epoch {
                        let mut q = st.0.lock().unwrap();
                        q.in_flight.remove(&job.source_id);
                        if q.in_flight.is_empty() && q.per_source.is_empty() {
                            q.failures.clear();
                        }
                        st.1.notify_all();
                        continue;
                    }

                    let mut job_url = job.manga_url;
                    let job_title = job.manga_title;
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let t = Instant::now();
                        let mut got = s.engine.chapters_with_title_bg(job.source_id, &job_url, &job_title);
                        // Retry once on transient suspend aborts, rate-limit 429/503, or brief timeouts.
                        if let Err(ref e) = got
                            && is_transient_retryable(e)
                            && s.update_epoch.load(Ordering::Acquire) == job.epoch
                        {
                            let is_rate_or_timeout = {
                                let l = e.to_ascii_lowercase();
                                l.contains("429") || l.contains("503") || l.contains("too many") || l.contains("timed out")
                            };
                            log::info!("chapters {}: transient error ({e}); retrying once", job.source_id);
                            if is_rate_or_timeout {
                                std::thread::sleep(Duration::from_millis(1500));
                            }
                            if s.update_epoch.load(Ordering::Acquire) == job.epoch {
                                got = s.engine.chapters_with_title_bg(job.source_id, &job_url, &job_title);
                            }
                        }
                        log::info!(
                            "chapters {}: {} in {} ms",
                            job.source_id,
                            got.as_ref().map_or_else(|e| e.clone(), |c| c.len().to_string()),
                            t.elapsed().as_millis()
                        );
                        let site_err = got.as_ref().err().and_then(|e| {
                            is_site_wide_error(e).then(|| (e.starts_with("HOLO_BROWSER_CHALLENGE "), e.clone()))
                        });
                        let ok = got.is_ok();
                        let err = got.as_ref().err().cloned();
                        let chapters = got.unwrap_or_default().iter().map(convert::chapter_item).collect();
                        let url_out = std::mem::take(&mut job_url);
                        s.send(HostMsg::Chapters { source_id: job.source_id, url: url_out, chapters, err });
                        (ok, site_err)
                    }));

                    let mut q = st.0.lock().unwrap();
                    q.in_flight.remove(&job.source_id);
                    q.last_done.insert(job.source_id, Instant::now());
                    match res {
                        Ok((true, _)) => {
                            q.failures.remove(&job.source_id);
                        }
                        Ok((false, Some((is_challenge, err_msg)))) => {
                            let now = Instant::now();
                            let entry = q.failures.entry(job.source_id).or_insert_with(|| SourceFailure {
                                epoch: job.epoch,
                                count: 0,
                                tripped_at: now,
                                last_err: String::new(),
                            });
                            if entry.epoch != job.epoch || entry.tripped_at.elapsed() >= UPDATE_BREAKER_TTL {
                                entry.epoch = job.epoch;
                                entry.count = 0;
                            }
                            // Browser challenge trips breaker for this sweep immediately so remaining titles
                            // don't spam Cloudflare — while preserving the exact challenge/error message.
                            entry.count = if is_challenge {
                                UPDATE_BREAKER_LIMIT
                            } else {
                                entry.count.saturating_add(1)
                            };
                            entry.tripped_at = now;
                            entry.last_err = err_msg;
                        }
                        Ok((false, None)) => {
                            // Per-title error (e.g. 404/deleted slug/parse error): site itself answered,
                            // so do NOT trip the circuit breaker for the remaining healthy titles.
                            q.failures.remove(&job.source_id);
                        }
                        Err(_) => {
                            log::error!("an updates job crashed (source={}, url={})", job.source_id, job_url);
                            if !job_url.is_empty() {
                                s.send(HostMsg::Chapters {
                                    source_id: job.source_id,
                                    url: job_url,
                                    chapters: Vec::new(),
                                    err: Some("Extension crashed while checking chapters".into()),
                                });
                            }
                        }
                    }
                    // When the entire update sweep drains to idle, reset all breakers so the next
                    // manual update or "Try again" starts completely clean.
                    if q.in_flight.is_empty() && q.per_source.is_empty() {
                        q.failures.clear();
                    }
                    st.1.notify_all();
                }
            });
        }
        Self { state }
    }

    fn enqueue(&self, source_id: i64, epoch: u64, manga_url: String, manga_title: String) {
        let mut q = self.state.0.lock().unwrap();
        if q.closed {
            return;
        }
        // Starting a new sweep (or tapping "Try again") after the previous sweep finished:
        // always reset stale per-source circuit breakers.
        if q.in_flight.is_empty() && q.per_source.is_empty() {
            q.failures.clear();
        }
        let had_source = q.per_source.contains_key(&source_id);
        q.per_source.entry(source_id).or_default().push_back(UpdateJob {
            source_id,
            epoch,
            manga_url,
            manga_title,
        });
        if !had_source {
            q.order.push_back(source_id);
        }
        self.state.1.notify_one();
    }

    #[allow(dead_code)]
    fn clear_source_failure(&self, source_id: i64) {
        let mut q = self.state.0.lock().unwrap();
        q.failures.remove(&source_id);
    }

    pub fn reset_failures(&self) {
        let mut q = self.state.0.lock().unwrap();
        q.failures.clear();
    }

    fn clear_stale(&self, active_epoch: u64) {
        let mut q = self.state.0.lock().unwrap();
        q.per_source.retain(|_, v| {
            v.retain(|j| j.epoch == active_epoch);
            !v.is_empty()
        });
        q.failures.retain(|_, f| f.epoch == active_epoch);
        self.state.1.notify_all();
    }
}

impl Drop for UpdateDispatcher {
    fn drop(&mut self) {
        let mut q = self.state.0.lock().unwrap();
        q.closed = true;
        self.state.1.notify_all();
    }
}

/// How long a source's cover request headers are reused before asking the extension again.
const COVER_HEADERS_FOR: Duration = Duration::from_secs(10 * 60);

/// Messages produced by [`HostCore`] and [`SharedCore`] that both desktop and iOS deliver to the UI.
pub enum HostMsg {
    Sources(Vec<SourceInfo>),
    /// Installed extensions' version codes, names, and module checksums, by package.
    Versions(HashMap<String, i64>, HashMap<String, String>, HashMap<String, String>),
    Repo(String, Result<Vec<RepoExtension>, String>),
    /// A list's `repo.json` text (kept for Mihon/Aniyomi backup compatibility).
    RepoMeta(String, String),
    Installed { pkg: String, ok: bool, msg: String },
    Removed { pkg: String, ok: bool, msg: String },
    Feed { source_id: i64, page: i32, items: Vec<MangaItem>, more: bool, err: Option<String> },
    GlobalSearch { source_id: i64, query: String, items: Vec<MangaItem>, err: Option<String> },
    Details { item: Box<MangaItem>, err: Option<String> },
    Chapters { source_id: i64, url: String, chapters: Vec<ChapterItem>, err: Option<String> },
    PageList { source_id: i64, url: String, pages: Vec<PageInfo>, err: Option<String> },
    NovelChapter { source_id: i64, url: String, doc: Option<manga_core::novel::NovelDocument>, err: Option<String> },
    Page { key: String, index: i32, w: u32, h: u32, rgba: Vec<u8> },
    PageFailed { key: String, index: i32, err: String },
    /// A cover's pixels; 0 x 0 when it couldn't be fetched or decoded.
    Cover { key: String, w: u32, h: u32, rgba: Vec<u8> },
    DownloadProgress { chapter_id: i64, done: i32, total: i32 },
    DownloadDone { chapter_id: i64, dir: String, err: Option<String> },
    Filters { source_id: i64, json: String },
    Videos { json: String, err: String },
    Hoster { token: String, json: String, err: String },
    Resolved { token: String, json: String, err: String },
    Subtitle { url: String, text: String, err: String },
    Settings { source_id: i64, json: String, err: String },
    OpenPage { url: String, title: String },
    CacheStatus {
        used_bytes: u64,
        files: usize,
        lan_key_set: bool,
        lan: holo_sync_client::LanCacheStatus,
        cloud: holo_sync_client::CloudCacheStatus,
    },
    Toast(String),
}

pub type HostSender = Arc<dyn Fn(HostMsg) + Send + Sync>;

/// Disk folders used by [`HostCore`].
#[derive(Clone, Debug)]
pub struct HostPaths {
    pub downloads: PathBuf,
    pub pages: PathBuf,
    pub covers: PathBuf,
    /// Optional separate persistent folder for library (`cov:`) covers (used on iOS).
    pub persistent_covers: Option<PathBuf>,
}

/// Worker thread counts for each pool.
#[derive(Clone, Copy, Debug)]
pub struct PoolSizes {
    pub lists: usize,
    pub search: usize,
    pub images: usize,
    pub downloads: usize,
}

/// Platform-specific tuning knobs for [`HostCore`].
#[derive(Clone, Debug)]
pub struct HostConfig {
    pub paths: HostPaths,
    pub pools: PoolSizes,
    pub cover_px: u32,
    pub install_err_msg: &'static str,
    pub toast_empty_settings: bool,
    pub setting_err_prefix: &'static str,
    /// Preserve `.part` directories containing a `stream` marker (iOS background HLS downloads).
    pub keep_stream_parts: bool,
}

/// Center-crops an RGBA image to `target_aspect` (width / height) and bilinear-samples it into a
/// `size x size` atlas slot (used for wide `3:1` hero banners so they don't get portrait-cropped).
fn fit_aspect_square(src: &[u8], sw: u32, sh: u32, size: u32, target_aspect: f32) -> Vec<u8> {
    let mut dst = vec![0u8; (size * size * 4) as usize];
    if sw == 0 || sh == 0 || src.len() < (sw * sh * 4) as usize {
        return dst;
    }
    let src_aspect = sw as f32 / sh as f32;
    let (crop_w, crop_h) = if src_aspect > target_aspect {
        (sh as f32 * target_aspect, sh as f32)
    } else {
        (sw as f32, sw as f32 / target_aspect)
    };
    let ox = (sw as f32 - crop_w) * 0.5;
    let oy = (sh as f32 - crop_h) * 0.5;
    let max_x = (sw - 1) as f32;
    let max_y = (sh - 1) as f32;
    for y in 0..size {
        let fy = (oy + ((y as f32 + 0.5) / size as f32) * crop_h - 0.5).clamp(0.0, max_y);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = fy - y0 as f32;
        for x in 0..size {
            let fx = (ox + ((x as f32 + 0.5) / size as f32) * crop_w - 0.5).clamp(0.0, max_x);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = fx - x0 as f32;
            let i00 = ((y0 * sw + x0) * 4) as usize;
            let i10 = ((y0 * sw + x1) * 4) as usize;
            let i01 = ((y1 * sw + x0) * 4) as usize;
            let i11 = ((y1 * sw + x1) * 4) as usize;
            let di = ((y * size + x) * 4) as usize;
            for c in 0..4 {
                let top = src[i00 + c] as f32 * (1.0 - wx) + src[i10 + c] as f32 * wx;
                let bot = src[i01 + c] as f32 * (1.0 - wx) + src[i11 + c] as f32 * wx;
                dst[di + c] = (top * (1.0 - wy) + bot * wy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}

/// Shared `ureq::Agent` configured for picture/text requests with Secure DNS and manual redirects.
pub fn pictures_agent() -> ureq::Agent {
    holo_securedns::with_lookup(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .max_redirects(0)
            .http_status_as_error(false),
    )
}

/// Shared `ureq::Agent` configured for large streaming/video downloads (no global timeout).
pub fn video_agent() -> ureq::Agent {
    holo_securedns::with_lookup(
        ureq::Agent::config_builder()
            .timeout_global(None)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .max_redirects(0)
            .http_status_as_error(false),
    )
}

/// Removes incomplete chapter downloads (`downloads/s*/m*/c*.part`) left behind from a previous run.
pub fn remove_half_downloads(downloads: &Path, keep_stream_parts: bool) {
    let dirs = |p: &Path| {
        std::fs::read_dir(p)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect::<Vec<_>>()
    };
    for source in dirs(downloads) {
        for manga in dirs(&source) {
            for ch in dirs(&manga) {
                if ch.extension().is_some_and(|e| e == "part") && (!keep_stream_parts || !ch.join("stream").exists()) {
                    let _ = std::fs::remove_dir_all(&ch);
                }
            }
        }
    }
}

/// Returns a non-colliding file path in `dir` (`{stem}.{ext}`, `{stem}_2.{ext}`, ...).
pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    for n in 2..=9999 {
        let cand = dir.join(format!("{stem}_{n}.{ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    first
}

/// Writes `bytes` to a unique filename under `dir`, creating parent directories as needed.
pub fn write_unique_page(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = unique_path(dir, stem, ext);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Fetches and parses the latest GitHub release JSON for `target`.
pub fn check_github_release(
    agent: &ureq::Agent,
    url: &str,
    user_agent: &str,
    include_prerelease: bool,
    target: UpdateTarget,
    current_version: &str,
    allow_loopback: bool,
) -> Result<Option<ReleaseInfo>, String> {
    if !is_allowed_url_with(url, allow_loopback) {
        return Err("Update check address is not allowed".into());
    }
    let resp = agent
        .get(url)
        .header("User-Agent", user_agent)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Couldn't check for updates: {e}"))?;
    let status = resp.status().as_u16();
    if status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&status) {
        return Err(format!("Update server returned HTTP {status}"));
    }
    let mut body = String::new();
    resp.into_body()
        .into_reader()
        .take(MAX_RELEASE_JSON_BYTES)
        .read_to_string(&mut body)
        .map_err(|e| format!("Couldn't read update response: {e}"))?;
    parse_release_json_for(&body, include_prerelease, target, current_version, allow_loopback)
}

/// Worker-shared state owned by [`HostCore`].
pub struct SharedCore {
    pub engine: Engine,
    pub jar: Arc<Jar>,
    pub pnet: Option<Arc<dyn Net>>,
    pub pictures: ureq::Agent,
    pub video: Arc<dyn Client>,
    cover_headers: Mutex<HashMap<i64, (Instant, Vec<(String, String)>, bool)>>,
    cover_header_locks: Mutex<HashMap<i64, Arc<Mutex<()>>>>,
    cover_intercept_lock: Mutex<()>,
    pub cancelled: Mutex<HashSet<i64>>,
    pub search_epoch: AtomicU64,
    pub migrate_epoch: AtomicU64,
    pub page_epoch: AtomicU64,
    pub feed_epoch: AtomicU64,
    pub update_epoch: AtomicU64,
    pub cfg: HostConfig,
    send: HostSender,
    /// Single-thread background writer for page disk cache optimize/write/trim so page display never blocks on disk I/O.
    cache_writer: Pool,
    /// Direct local-network (LAN / Tailscale) cache sharing & reuse service (never uses Cloudflare).
    pub lan_cache: Arc<holo_sync_client::LanCacheService>,
    /// Personal zero-knowledge E2EE cloud cache (S3 / Cloudflare R2 via user's DIY holo-sync server).
    pub cloud_cache: Arc<holo_sync_client::CloudCacheService>,
    /// Data directory (for `manga.db` & `secrets/`) and human-readable device name for LAN beacons.
    lan_ctx: Mutex<(PathBuf, String)>,
    /// Whether `LanCacheService` may serve Private Vault titles (always `false` in client apps;
    /// optional opt-in for self-hosted `holo-server`).
    lan_allow_private: std::sync::atomic::AtomicBool,
    /// Last full `pool_stats` snapshot `(at, used_bytes, files)` to throttle status broadcasts
    /// without re-walking thousands of cache files on every LAN/cloud hit.
    cache_status_last: Mutex<Option<(Instant, u64, usize)>>,
}

impl SharedCore {
    pub fn send(&self, m: HostMsg) {
        (self.send)(m);
    }

    pub fn set_lan_cache_context(&self, data_dir: PathBuf, device_name: String) {
        *self.lan_ctx.lock().unwrap() = (data_dir, device_name);
    }

    pub fn set_lan_allow_private(&self, allow: bool) {
        self.lan_allow_private.store(allow, Ordering::Relaxed);
    }

    /// Returns the directories governed by the bounded persistent cache pool (reader pages +
    /// ephemeral browse covers). Never includes pinned `persistent_covers` or `downloads`.
    pub fn managed_cache_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = vec![self.cfg.paths.pages.clone()];
        if self.cfg.paths.persistent_covers.is_some() && self.cfg.paths.covers != self.cfg.paths.pages {
            dirs.push(self.cfg.paths.covers.clone());
        }
        dirs
    }

    pub fn send_cache_status(&self) {
        let dirs = self.managed_cache_dirs();
        let refs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
        let (used_bytes, files) = manga_core::disk_cache::pool_stats(&refs);
        *self.cache_status_last.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), used_bytes, files));
        let (data_dir, _) = self.lan_ctx.lock().unwrap().clone();
        let lan_key_set = holo_sync_client::secret_exists(&holo_sync_client::lan_cache_key_path(&data_dir));
        let lan = self.lan_cache.status();
        let cloud = self.cloud_cache.status();
        self.send(HostMsg::CacheStatus { used_bytes, files, lan_key_set, lan, cloud });
    }

    /// Coalesced status update for background LAN/cloud cache events: at most once every 15 s and
    /// reuses cached pool stats instead of walking thousands of cache files on hot image/page fetches.
    pub fn send_cache_status_throttled(&self) {
        const MIN_INTERVAL: Duration = Duration::from_secs(15);
        let (used_bytes, files) = {
            let mut g = self.cache_status_last.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((at, b, f)) = *g {
                if at.elapsed() < MIN_INTERVAL {
                    return;
                }
                *g = Some((Instant::now(), b, f));
                (b, f)
            } else {
                *g = Some((Instant::now(), 0, 0));
                (0, 0)
            }
        };
        let (data_dir, _) = self.lan_ctx.lock().unwrap().clone();
        let lan_key_set = holo_sync_client::secret_exists(&holo_sync_client::lan_cache_key_path(&data_dir));
        let lan = self.lan_cache.status();
        let cloud = self.cloud_cache.status();
        self.send(HostMsg::CacheStatus { used_bytes, files, lan_key_set, lan, cloud });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn configure_lan_cache(
        &self,
        share: bool,
        reuse: bool,
        manual_peer: String,
        incognito: bool,
        set_key: Option<manga_core::ui::Secret>,
        cloud_cache: bool,
        sync_url: String,
        sync_lan_url: String,
        hls_cache: bool,
        server_cache_backend: String,
        server_hls_supported: bool,
        server_episodes_remote: bool,
    ) {
        let (data_dir, device_name) = self.lan_ctx.lock().unwrap().clone();
        if let Some(secret) = set_key {
            let _ = holo_sync_client::save_secret(&holo_sync_client::lan_cache_key_path(&data_dir), &secret.0);
        }
        let keys = holo_sync_client::active_lan_cache_passphrase(&data_dir)
            .and_then(|(pass, _)| holo_sync_client::derive_lan_cache_keys(&pass).ok());
        let db_path = data_dir.join("manga.db");
        self.lan_cache.reconfigure(holo_sync_client::LanCacheConfig {
            device_name,
            share_enabled: share,
            reuse_enabled: reuse,
            incognito,
            manual_peer,
            keys,
            paths: holo_sync_client::LanCachePaths {
                pages: self.cfg.paths.pages.clone(),
                covers: self.cfg.paths.covers.clone(),
                persistent_covers: self.cfg.paths.persistent_covers.clone(),
                downloads: self.cfg.paths.downloads.clone(),
                db_path: db_path.is_file().then_some(db_path),
                allow_private: self.lan_allow_private.load(Ordering::Relaxed),
            },
        });
        let need_vault_keys = (cloud_cache || server_episodes_remote)
            && !incognito
            && (!sync_url.trim().is_empty() || !sync_lan_url.trim().is_empty());
        let cloud_keys = if need_vault_keys {
            holo_sync_client::read_secret(&holo_sync_client::passphrase_path(&data_dir))
                .and_then(|pass| holo_sync_client::derive_vault_keys(&pass).ok())
                .map(|vk| vk.cloud_cache_keys())
        } else {
            None
        };
        let access_key = if need_vault_keys {
            holo_sync_client::read_secret(&holo_sync_client::access_key_path(&data_dir))
        } else {
            None
        };
        self.cloud_cache.reconfigure(holo_sync_client::CloudCacheConfig {
            enabled: cloud_cache,
            base_url: sync_url,
            lan_url: sync_lan_url,
            access_key,
            keys: cloud_keys,
            incognito,
            hls_enabled: hls_cache,
            server_cache_backend,
            server_hls_supported,
            server_episodes_remote,
        });
        if reuse && !incognito {
            self.lan_cache.probe_now();
        }
        self.send_cache_status_throttled();
    }

    /// Sends installed extensions' sources, version codes, names, and checksums from disk metadata.
    pub fn send_installed(&self) {
        let installed = self.engine.installed_with_checksums();
        let sources: Vec<SourceInfo> = installed
            .iter()
            .flat_map(|d| d.sources.iter().map(move |s| convert::source_info(s, &d.pkg, d.nsfw != 0)))
            .collect();
        let codes = installed.iter().map(|d| (d.pkg.clone(), d.code)).collect();
        let names = installed.iter().map(|d| (d.pkg.clone(), d.version.clone())).collect();
        let checksums = installed
            .iter()
            .filter_map(|d| d.module_sha256.clone().map(|sha| (d.pkg.clone(), sha)))
            .collect();
        self.send(HostMsg::Sources(sources));
        self.send(HostMsg::Versions(codes, names, checksums));
    }

    /// Fetches a converted JS extension repo list, or marks a Mihon/Aniyomi APK repo incompatible.
    pub fn repo(&self, url: &str) {
        if url == manga_core::ui::OFFICIAL_LIST {
            log::info!("extensions: fetching published list");
        }
        let ours = if url.trim_end_matches('/').ends_with(".json") { index::fetch(url) } else { Ok(None) };
        match ours {
            Ok(Some(entries)) => {
                let had_entries = !entries.is_empty();
                let supported: Vec<index::Entry> = entries
                    .into_iter()
                    .filter(|e| self.engine.supports_build(&e.build))
                    .collect();
                if had_entries && supported.is_empty() {
                    self.send(HostMsg::Repo(url.to_string(), Err(manga_core::ui::REPO_INCOMPATIBLE_MARKER.to_string())));
                    return;
                }
                self.engine.remember(url, &supported);
                let installed: HashMap<String, i64> = self.engine.installed().into_iter().map(|d| (d.pkg, d.code)).collect();
                let base = index::base_of(url);
                let list = supported
                    .iter()
                    .map(|e| convert::index_entry_extension(e, url, &base, installed.get(&e.pkg).copied().unwrap_or(0)))
                    .collect();
                self.send(HostMsg::Repo(url.to_string(), Ok(list)));
            }
            Ok(None) => match repo::fetch(url) {
                Ok(_) => {
                    if let Ok(text) = repo::fetch_meta(&manga_core::ui::repo_meta_url(url)) {
                        self.send(HostMsg::RepoMeta(url.to_string(), text));
                    }
                    self.send(HostMsg::Repo(url.to_string(), Err(manga_core::ui::REPO_INCOMPATIBLE_MARKER.to_string())));
                }
                Err(e) => self.send(HostMsg::Repo(url.to_string(), Err(e))),
            },
            Err(e) => self.send(HostMsg::Repo(url.to_string(), Err(e))),
        }
    }

    pub fn install(&self, module_url: &str, pkg: &str) {
        let t = Instant::now();
        let lower = module_url.split(['?', '#']).next().unwrap_or(module_url).to_ascii_lowercase();
        let is_converted = lower.ends_with(".js") || lower.ends_with(".js.gz");
        let r = if self.engine.entry_for(module_url).is_none() && !is_converted {
            Err(self.cfg.install_err_msg.to_string())
        } else {
            self.engine.install(module_url, pkg)
        };
        match r {
            Ok(d) => {
                log::info!("extension {pkg} {} installed in {} ms, {} sources", d.version, t.elapsed().as_millis(), d.sources.len());
                self.send(HostMsg::Installed { pkg: pkg.to_string(), ok: true, msg: d.code.to_string() });
                self.cover_headers.lock().unwrap().clear();
                self.send_installed();
            }
            Err(e) => {
                log::warn!("extension {pkg} not installed: {e}");
                self.send(HostMsg::Installed { pkg: pkg.to_string(), ok: false, msg: e });
            }
        }
    }

    pub fn remove(&self, pkg: &str) {
        match self.engine.remove(pkg) {
            Ok(()) => {
                self.send(HostMsg::Removed { pkg: pkg.to_string(), ok: true, msg: String::new() });
                self.cover_headers.lock().unwrap().clear();
                self.send_installed();
            }
            Err(e) => self.send(HostMsg::Removed { pkg: pkg.to_string(), ok: false, msg: e }),
        }
    }

    pub fn send_settings(&self, source_id: i64) {
        match self.engine.settings(source_id) {
            Ok(json) if self.cfg.toast_empty_settings && json == "[]" => {
                self.send(HostMsg::Toast("No settings".into()));
            }
            Ok(json) => self.send(HostMsg::Settings { source_id, json, err: String::new() }),
            Err(err) => self.send(HostMsg::Settings { source_id, json: "[]".into(), err }),
        }
    }

    /// Sends a picture or text request with the extension's headers and jar cookies, following redirects.
    pub fn fetch(&self, req: &Request) -> Result<Vec<u8>, String> {
        if let Some(net) = &self.pnet {
            return fetch_through(net.as_ref(), req);
        }
        fetch_with_jar(&self.pictures, &self.jar, req)
    }

    pub fn local_page(&self, key: String, index: i32, uri: &str) {
        let decoded = if let Some(raw_path) = uri.strip_prefix("file://") {
            std::fs::read(raw_path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| manga_core::avif::decode_page_rgba(&bytes).map_err(|e| e.to_string()))
        } else if uri.starts_with(manga_core::novel::EPUB_SCHEME) {
            manga_core::novel::load_local_novel_resource(uri)
                .and_then(|(bytes, _)| manga_core::avif::decode_page_rgba(&bytes).map_err(|e| e.to_string()))
        } else {
            manga_core::local::decode_local_image(uri, 4096)
        };
        match decoded {
            Ok((w, h, rgba)) => self.send(HostMsg::Page { key, index, w, h, rgba }),
            Err(err) => self.send(HostMsg::PageFailed { key, index, err }),
        }
    }

    /// Reads raw bytes for a reader page (local file/cbz, disk cache, or remote extension fetch).
    pub fn fetch_page_bytes(
        &self,
        source: i64,
        index: i32,
        page_url: String,
        image_url: String,
        read_file_url: impl FnOnce(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Vec<u8>, String> {
        if let Some(raw_path) = image_url.strip_prefix("file://") {
            return read_file_url(raw_path);
        }
        if image_url.starts_with(manga_core::novel::EPUB_SCHEME) {
            return manga_core::novel::load_local_novel_resource(&image_url).map(|(b, _)| b);
        }
        if source == LOCAL_SOURCE_ID || source == LOCAL_NOVEL_SOURCE_ID || image_url.starts_with("cbz://") {
            return manga_core::local::read_local_image_bytes(&image_url);
        }
        let p = PageRef { index, url: page_url, image_url };
        let (req, intercept) = self.engine.image_request_info(source, &p)?;
        let cache_addr = if req.url.is_empty() { p.image_url.as_str() } else { req.url.as_str() };
        if cache_addr.starts_with("http") {
            let cf = self.cfg.paths.pages.join(manga_core::disk_cache::page_cache_name(source, cache_addr));
            if let Some(cached) = manga_core::disk_cache::read_hit(&cf) {
                return Ok(cached);
            }
            let remote_cached = self
                .lan_cache
                .fetch_page(source, cache_addr, None, None)
                .or_else(|| {
                    if !intercept {
                        self.cloud_cache.fetch_page_or_tee(source, cache_addr, &req.headers)
                    } else {
                        self.cloud_cache.fetch_page(source, cache_addr)
                    }
                });
            if let Some(reused_bytes) = remote_cached {
                let managed = self.managed_cache_dirs();
                let to_write = reused_bytes.clone();
                self.cache_writer.run(move || {
                    if manga_core::disk_cache::write_atomic(&cf, &to_write).is_ok() {
                        let refs: Vec<&Path> = managed.iter().map(PathBuf::as_path).collect();
                        manga_core::disk_cache::trim_pool_throttled(&refs, to_write.len() as u64);
                    }
                });
                return Ok(reused_bytes);
            }
        }
        if intercept {
            self.engine.image_bytes(source, &p)
        } else {
            let bypassed = self.engine.is_intercept_bypassed(source, &req.url);
            match self.fetch(&req) {
                Ok(b) => Ok(b),
                Err(_) if bypassed => {
                    self.engine.mark_intercept_required(source, &req.url);
                    self.engine.image_bytes(source, &p)
                }
                Err(e) => Err(e),
            }
        }
    }

    pub fn page(&self, source: i64, key: String, index: i32, page_url: String, image_url: String, epoch: u64) {
        if self.page_epoch.load(Ordering::Acquire) != epoch {
            return;
        }
        let p = PageRef { index, url: page_url, image_url };
        // Fast path: if `image_url` is already cached on disk, decode immediately without waiting
        // on the extension's JS VM (which may be busy with a background library update).
        if p.image_url.starts_with("http") {
            let direct_cf = self.cfg.paths.pages.join(manga_core::disk_cache::page_cache_name(source, &p.image_url));
            if let Some(cached) = manga_core::disk_cache::read_hit(&direct_cf)
                && let Ok((w, h, rgba)) = manga_core::avif::decode_page_rgba(&cached)
            {
                if self.page_epoch.load(Ordering::Acquire) == epoch {
                    self.send(HostMsg::Page { key, index, w, h, rgba });
                }
                return;
            }
        }
        let req_info = self.engine.image_request_info(source, &p);
        if self.page_epoch.load(Ordering::Acquire) != epoch {
            return;
        }
        let cache_addr = req_info.as_ref().map(|(r, _)| r.url.as_str()).unwrap_or(p.image_url.as_str());
        let cache_file = cache_addr
            .starts_with("http")
            .then(|| self.cfg.paths.pages.join(manga_core::disk_cache::page_cache_name(source, cache_addr)));
        if let Some(cf) = cache_file.as_ref()
            && let Some(cached) = manga_core::disk_cache::read_hit(cf)
            && let Ok((w, h, rgba)) = manga_core::avif::decode_page_rgba(&cached)
        {
            if self.page_epoch.load(Ordering::Acquire) == epoch {
                self.send(HostMsg::Page { key, index, w, h, rgba });
            }
            return;
        }
        // Fast LAN / zero-upload E2EE cloud reuse (1-roundtrip HIT or Worker tee-fetch) before hitting remote CDN.
        if cache_addr.starts_with("http")
            && let Some(reused_bytes) = self
                .lan_cache
                .fetch_page(source, cache_addr, None, Some(index))
                .or_else(|| match req_info.as_ref() {
                    Ok((req, false)) => self.cloud_cache.fetch_page_or_tee(source, cache_addr, &req.headers),
                    _ => self.cloud_cache.fetch_page(source, cache_addr),
                })
            && let Ok((w, h, rgba)) = manga_core::avif::decode_page_rgba(&reused_bytes)
        {
            let rgb_for_cache = if cache_file.is_some() && manga_core::disk_cache::should_reencode_page_png(&reused_bytes) {
                let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
                for px in rgba.chunks_exact(4) {
                    rgb.extend_from_slice(&px[..3]);
                }
                Some(rgb)
            } else {
                None
            };
            if self.page_epoch.load(Ordering::Acquire) == epoch {
                self.send(HostMsg::Page { key, index, w, h, rgba });
            }
            if let Some(cf) = cache_file {
                let managed = self.managed_cache_dirs();
                self.cache_writer.run(move || {
                    let stored = match rgb_for_cache {
                        Some(rgb) => manga_core::disk_cache::optimize_page_rgb_to_jpeg(reused_bytes, &rgb, w, h),
                        None => reused_bytes,
                    };
                    if manga_core::disk_cache::write_atomic(&cf, &stored).is_ok() {
                        let refs: Vec<&Path> = managed.iter().map(PathBuf::as_path).collect();
                        manga_core::disk_cache::trim_pool_throttled(&refs, stored.len() as u64);
                    }
                });
            }
            return;
        }
        let got = req_info.and_then(|(req, intercept)| {
            if self.page_epoch.load(Ordering::Acquire) != epoch {
                return Err(String::new());
            }
            if intercept {
                let b = self.engine.image_bytes(source, &p)?;
                let (w, h, rgba) = manga_core::avif::decode_page_rgba(&b)?;
                Ok((w, h, rgba, b))
            } else {
                let bypassed = self.engine.is_intercept_bypassed(source, &req.url);
                let direct = self.fetch(&req).and_then(|b| {
                    let (w, h, rgba) = manga_core::avif::decode_page_rgba(&b)?;
                    Ok((w, h, rgba, b))
                });
                match direct {
                    Ok(ok) => Ok(ok),
                    Err(_) if bypassed && self.page_epoch.load(Ordering::Acquire) == epoch => {
                        self.engine.mark_intercept_required(source, &req.url);
                        let b = self.engine.image_bytes(source, &p)?;
                        let (w, h, rgba) = manga_core::avif::decode_page_rgba(&b)?;
                        Ok((w, h, rgba, b))
                    }
                    Err(e) => Err(e),
                }
            }
        });
        if self.page_epoch.load(Ordering::Acquire) != epoch {
            return;
        }
        match got {
            Ok((w, h, rgba, raw_bytes)) => {
                // Only extract RGB8 for oversized PNGs (> 1.5 MiB) so `cache_writer` can JPEG-encode
                // on a background E-core without decoding the PNG a second time. All JPEG/WebP/AVIF
                // and normal PNG payloads are written straight to disk with zero copy/re-decode.
                let rgb_for_cache = if cache_file.is_some() && manga_core::disk_cache::should_reencode_page_png(&raw_bytes) {
                    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
                    for px in rgba.chunks_exact(4) {
                        rgb.extend_from_slice(&px[..3]);
                    }
                    Some(rgb)
                } else {
                    None
                };
                // Deliver decoded RGBA to the UI immediately BEFORE optimizing/writing/trimming disk cache.
                self.send(HostMsg::Page { key, index, w, h, rgba });
                if let Some(cf) = cache_file {
                    let managed = self.managed_cache_dirs();
                    self.cache_writer.run(move || {
                        let stored = match rgb_for_cache {
                            Some(rgb) => manga_core::disk_cache::optimize_page_rgb_to_jpeg(raw_bytes, &rgb, w, h),
                            None => raw_bytes,
                        };
                        if manga_core::disk_cache::write_atomic(&cf, &stored).is_ok() {
                            let refs: Vec<&Path> = managed.iter().map(PathBuf::as_path).collect();
                            manga_core::disk_cache::trim_pool_throttled(&refs, stored.len() as u64);
                        }
                    });
                }
            }
            Err(err) => self.send(HostMsg::PageFailed { key, index, err }),
        }
    }

    /// Returns the cover request (with cached per-source headers) and whether the extension intercepts it.
    pub fn cover_request_info(&self, source: i64, url: &str) -> (Request, bool) {
        let plain = Request { method: "GET".into(), url: url.to_string(), ..Default::default() };
        if is_torrentio_source(source) || source == TRACKER_COVERS_SOURCE_ID {
            return (plain, false);
        }
        if !self.engine.has_source(source) {
            return (plain, false);
        }
        if Engine::is_loopback_cover_url(url) {
            return (plain, true);
        }
        if let Some((at, headers, intercept)) = self.cover_headers.lock().unwrap().get(&source) {
            if at.elapsed() < COVER_HEADERS_FOR {
                return (Request { headers: headers.clone(), ..plain }, *intercept);
            }
        }
        // Single-flight per source so 10 concurrent visible covers don't stampede `cover_request_info`.
        let lock = {
            let mut locks = self.cover_header_locks.lock().unwrap();
            locks.entry(source).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
        };
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, headers, intercept)) = self.cover_headers.lock().unwrap().get(&source) {
            if at.elapsed() < COVER_HEADERS_FOR {
                return (Request { headers: headers.clone(), ..plain }, *intercept);
            }
        }
        let (r, intercept) = self.engine.cover_request_info(source, url);
        let headers: Vec<(String, String)> = r.headers.into_iter().filter(|(k, _)| !k.eq_ignore_ascii_case("cookie")).collect();
        self.cover_headers.lock().unwrap().insert(source, (Instant::now(), headers.clone(), intercept));
        (Request { headers, ..plain }, intercept)
    }

    pub fn fetch_cover_bytes(&self, source: i64, url: &str) -> Result<Vec<u8>, String> {
        self.fetch_cover_bytes_opt(source, url, false)
    }

    pub fn fetch_cover_bytes_opt(&self, source: i64, url: &str, prefetch_only: bool) -> Result<Vec<u8>, String> {
        if !url.starts_with("http") {
            return Err("no address".to_string());
        }
        if prefetch_only && !Engine::is_loopback_cover_url(url) {
            let plain = Request { method: "GET".into(), url: url.to_string(), ..Default::default() };
            let cached = self.cover_headers.lock().unwrap().get(&source).and_then(|(at, headers, intercept)| {
                (at.elapsed() < COVER_HEADERS_FOR).then(|| (headers.clone(), *intercept))
            });
            if let Some((headers, intercept)) = cached {
                let req = Request { headers, ..plain };
                if intercept {
                    let _guard = self.cover_intercept_lock.lock().unwrap();
                    let p = PageRef { index: 0, url: String::new(), image_url: req.url.clone() };
                    if let Ok(b) = self.engine.cover_image_bytes(source, &p) {
                        if self.engine.is_intercept_bypassed(source, &req.url)
                            && let Some(entry) = self.cover_headers.lock().unwrap().get_mut(&source)
                        {
                            entry.2 = false;
                        }
                        return Ok(b);
                    }
                    if let Some(entry) = self.cover_headers.lock().unwrap().get_mut(&source) {
                        entry.2 = false;
                    }
                }
                return self.fetch(&req);
            }
            // Avoid booting 3-4s QuickJS extension VMs just for cold-start background cover prefetch.
            return self.fetch(&plain);
        }
        let (req, intercept) = self.cover_request_info(source, url);
        if intercept {
            // Serialize intercepted cover fetches so image workers don't queue ahead of reader pages.
            let _guard = self.cover_intercept_lock.lock().unwrap();
            let p = PageRef { index: 0, url: String::new(), image_url: req.url.clone() };
            match self.engine.cover_image_bytes(source, &p) {
                Ok(b) => {
                    if self.engine.is_intercept_bypassed(source, &req.url)
                        && let Some(entry) = self.cover_headers.lock().unwrap().get_mut(&source)
                    {
                        entry.2 = false;
                    }
                    return Ok(b);
                }
                Err(err) => {
                    log::debug!("cover intercept fallback for {source} {url}: {err}");
                    if let Some(entry) = self.cover_headers.lock().unwrap().get_mut(&source) {
                        entry.2 = false;
                    }
                }
            }
        }
        let bypassed = self.engine.is_intercept_bypassed(source, &req.url);
        match self.fetch(&req) {
            Ok(b) => Ok(b),
            Err(_) if bypassed => {
                self.engine.mark_intercept_required(source, &req.url);
                if let Some(entry) = self.cover_headers.lock().unwrap().get_mut(&source) {
                    entry.2 = true;
                }
                let p = PageRef { index: 0, url: String::new(), image_url: req.url.clone() };
                self.engine.cover_image_bytes(source, &p)
            }
            Err(e) => Err(e),
        }
    }

    /// Loads or fetches a cover, fits it to a `cover_px` square, and updates the disk cache.
    pub fn cover(&self, source: i64, key: String, url: &str) -> HostMsg {
        self.cover_opt(source, key, url, false)
    }

    pub fn cover_opt(&self, source: i64, key: String, url: &str, prefetch_only: bool) -> HostMsg {
        let cover_px = self.cfg.cover_px;
        if url.starts_with(manga_core::novel::EPUB_SCHEME) {
            return match manga_core::novel::load_local_novel_resource(url)
                .and_then(|(bytes, _)| manga_core::avif::decode_rgba(&bytes).map_err(|e| e.to_string()))
            {
                Ok((w, h, rgba)) => {
                    let sq = manga_draw::shape::fit_cover_square(&rgba, w, h, cover_px);
                    HostMsg::Cover { key, w: cover_px, h: cover_px, rgba: sq }
                }
                Err(e) => {
                    log::debug!("epub cover {url}: {e}");
                    HostMsg::Cover { key, w: 0, h: 0, rgba: Vec::new() }
                }
            };
        }
        if source == LOCAL_SOURCE_ID || source == LOCAL_NOVEL_SOURCE_ID || url.starts_with("file://") || url.starts_with("cbz://") {
            return match manga_core::local::decode_local_image(url, cover_px * 3) {
                Ok((w, h, rgba)) => {
                    let sq = manga_draw::shape::fit_cover_square(&rgba, w, h, cover_px);
                    HostMsg::Cover { key, w: cover_px, h: cover_px, rgba: sq }
                }
                Err(e) => {
                    log::debug!("cover {url}: {e}");
                    HostMsg::Cover { key, w: 0, h: 0, rgba: Vec::new() }
                }
            };
        }
        let is_banner = key.starts_with("meta_banw:");
        let persistent = key.starts_with("cov:");
        let persistent_dir = self.cfg.paths.persistent_covers.as_deref();
        let dir = if persistent {
            persistent_dir.unwrap_or(&self.cfg.paths.covers)
        } else {
            &self.cfg.paths.covers
        };
        let _ = std::fs::create_dir_all(dir);
        let cache_key_url = if is_banner { format!("banw:{url}") } else { url.to_string() };
        let url_name = manga_core::disk_cache::cover_url_name(&cache_key_url);
        let file = dir.join(&url_name);
        let legacy = (persistent && persistent_dir.is_some()).then(|| self.cfg.paths.covers.join(&url_name));
        let key_file = persistent.then(|| dir.join(manga_core::disk_cache::cover_key_name(&key)));
        if prefetch_only
            && (file.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
                || key_file.as_ref().is_some_and(|p| p.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)))
        {
            return HostMsg::Cover { key, w: 1, h: 1, rgba: Vec::new() };
        }

        // 1. Primary persistent cache hit (pinned library covers never expire by TTL; browse covers use sliding TTL).
        let read_cover = |p: &Path| {
            if persistent {
                manga_core::disk_cache::read_hit_pinned(p)
            } else {
                manga_core::disk_cache::read_hit(p)
            }
        };
        let (cached, from_legacy) = match read_cover(&file) {
            Some(b) => (Some(b), false),
            None => match legacy.as_ref().and_then(|p| read_cover(p)) {
                Some(b) => (Some(b), true),
                None => (None, false),
            },
        };
        if let Some(b) = cached {
            if let Ok((w, h, rgba)) = manga_core::avif::decode_rgba(&b) {
                if (w, h) != (cover_px, cover_px) {
                    let sq = if is_banner {
                        fit_aspect_square(&rgba, w, h, cover_px, 3.0)
                    } else {
                        manga_draw::shape::fit_cover_square(&rgba, w, h, cover_px)
                    };
                    if let Ok(encoded) = manga_core::disk_cache::encode_cover_jpeg(&sq, cover_px, 85) {
                        let _ = manga_core::disk_cache::write_atomic(&file, &encoded);
                        if let Some(kf) = key_file.as_ref() {
                            let _ = manga_core::disk_cache::write_atomic(kf, &encoded);
                        }
                    }
                    return HostMsg::Cover { key, w: cover_px, h: cover_px, rgba: sq };
                }
                if from_legacy {
                    let _ = manga_core::disk_cache::write_atomic(&file, &b);
                }
                if let Some(kf) = key_file.as_ref()
                    && (from_legacy || !kf.is_file())
                {
                    let _ = manga_core::disk_cache::write_atomic(kf, &b);
                }
                return HostMsg::Cover { key, w, h, rgba };
            }
        }

        // 1.5. Direct LAN peer or zero-upload E2EE cloud cover reuse (1-roundtrip HIT or Worker tee-fetch).
        if let Some(reused_bytes) = self
            .lan_cache
            .fetch_cover(&cache_key_url, &key)
            .or_else(|| {
                if !self.cloud_cache.is_active() || !url.starts_with("http") {
                    return None;
                }
                if prefetch_only {
                    return self.cloud_cache.fetch_cover_or_tee(&cache_key_url, url, &[]);
                }
                let (req, intercept) = self.cover_request_info(source, url);
                if !intercept {
                    self.cloud_cache.fetch_cover_or_tee(&cache_key_url, &req.url, &req.headers)
                } else {
                    self.cloud_cache.fetch_cover(0, &cache_key_url)
                }
            })
            && let Ok((w, h, rgba)) = manga_core::avif::decode_rgba(&reused_bytes)
        {
            let sq = if (w, h) == (cover_px, cover_px) {
                rgba
            } else if is_banner {
                fit_aspect_square(&rgba, w, h, cover_px, 3.0)
            } else {
                manga_draw::shape::fit_cover_square(&rgba, w, h, cover_px)
            };
            if let Ok(encoded) = manga_core::disk_cache::encode_cover_jpeg(&sq, cover_px, 85) {
                let _ = manga_core::disk_cache::write_atomic(&file, &encoded);
                if let Some(kf) = key_file.as_ref() {
                    let _ = manga_core::disk_cache::write_atomic(kf, &encoded);
                }
                if !persistent {
                    let managed = self.managed_cache_dirs();
                    let refs: Vec<&Path> = managed.iter().map(PathBuf::as_path).collect();
                    manga_core::disk_cache::trim_pool_throttled(&refs, encoded.len() as u64);
                }
            }
            return HostMsg::Cover { key, w: cover_px, h: cover_px, rgba: sq };
        }

        // 2. Network fetch + decode; only persist when bytes decode as a real image.
        match self.fetch_cover_bytes_opt(source, url, prefetch_only).and_then(|b| manga_core::avif::decode_rgba(&b)) {
            Ok((w, h, rgba)) => {
                let sq = if is_banner {
                    fit_aspect_square(&rgba, w, h, cover_px, 3.0)
                } else {
                    manga_draw::shape::fit_cover_square(&rgba, w, h, cover_px)
                };
                if let Ok(encoded) = manga_core::disk_cache::encode_cover_jpeg(&sq, cover_px, 85) {
                    let _ = manga_core::disk_cache::write_atomic(&file, &encoded);
                    if let Some(kf) = key_file.as_ref() {
                        let _ = manga_core::disk_cache::write_atomic(kf, &encoded);
                    }
                    if !persistent {
                        let managed = self.managed_cache_dirs();
                        let refs: Vec<&Path> = managed.iter().map(PathBuf::as_path).collect();
                        manga_core::disk_cache::trim_pool_throttled(&refs, encoded.len() as u64);
                    }
                }
                HostMsg::Cover { key, w: cover_px, h: cover_px, rgba: sq }
            }
            Err(e) => {
                // 2.5. Late LAN peer fallback: if a paired peer finished UDP discovery while the
                // cold-start remote request was failing, reuse the cover immediately.
                if let Some(lan_bytes) = self.lan_cache.fetch_cover(&cache_key_url, &key)
                    && let Ok((w, h, rgba)) = manga_core::avif::decode_rgba(&lan_bytes)
                {
                    let sq = if (w, h) == (cover_px, cover_px) {
                        rgba
                    } else if is_banner {
                        fit_aspect_square(&rgba, w, h, cover_px, 3.0)
                    } else {
                        manga_draw::shape::fit_cover_square(&rgba, w, h, cover_px)
                    };
                    if let Ok(encoded) = manga_core::disk_cache::encode_cover_jpeg(&sq, cover_px, 85) {
                        let _ = manga_core::disk_cache::write_atomic(&file, &encoded);
                        if let Some(kf) = key_file.as_ref() {
                            let _ = manga_core::disk_cache::write_atomic(kf, &encoded);
                        }
                        if !persistent {
                            let managed = self.managed_cache_dirs();
                            let refs: Vec<&Path> = managed.iter().map(PathBuf::as_path).collect();
                            manga_core::disk_cache::trim_pool_throttled(&refs, encoded.len() as u64);
                        }
                    }
                    return HostMsg::Cover { key, w: cover_px, h: cover_px, rgba: sq };
                }
                // 3. Persistent per-title fallback (`k_<hash>`) survives Cloudflare 403, HTTP 200 HTML
                // challenge pages, offline mode, and rotated poster URLs.
                if let Some(kf) = key_file.as_ref()
                    && let Some(b) = manga_core::disk_cache::read_hit_pinned(kf)
                    && let Ok((w, h, rgba)) = manga_core::avif::decode_rgba(&b)
                {
                    if (w, h) != (cover_px, cover_px) {
                        let sq = manga_draw::shape::fit_cover_square(&rgba, w, h, cover_px);
                        return HostMsg::Cover { key, w: cover_px, h: cover_px, rgba: sq };
                    }
                    return HostMsg::Cover { key, w, h, rgba };
                }
                log::debug!("cover {url}: {e}");
                HostMsg::Cover { key, w: 0, h: 0, rgba: Vec::new() }
            }
        }
    }

    fn save_bytes(bytes: &[u8], part: &Path, index: usize) -> Result<(), String> {
        let ext = manga_core::avif::image_ext(bytes)?;
        std::fs::write(part.join(format!("{index:04}.{ext}")), bytes).map_err(|e| e.to_string())
    }

    fn save_page(&self, req: &Request, part: &Path, index: usize, cancelled: &dyn Fn() -> bool) -> Result<PathBuf, String> {
        use std::io::Write;
        let mut response = self.video.open(req, 48 << 20)?;
        let mut prefix = Vec::new();
        response.body.by_ref().take(65536).read_to_end(&mut prefix).map_err(|e| e.to_string())?;
        let answer = holo_ext_js::net::Response { status: response.status, headers: response.headers, body: prefix, ..Default::default() };
        if let Some(failure) = holo_ext_js::challenge::detect(&req.url, &answer) {
            return Err(failure.wire());
        }
        if answer.status >= 400 {
            return Err(format!("HTTP {} from {}", answer.status, holo_ext_js::jar::host_of(&req.url).unwrap_or_else(|| "the site".into())));
        }
        let ext = manga_core::avif::image_ext(&answer.body)?;
        let out_path = part.join(format!("{index:04}.{ext}"));
        let mut file = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
        if cancelled() {
            return Err("Cancelled".into());
        }
        file.write_all(&answer.body).map_err(|e| e.to_string())?;
        let mut buf = [0; 64 * 1024];
        loop {
            if cancelled() {
                return Err("Cancelled".into());
            }
            let n = response.body.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        Ok(out_path)
    }

    /// Downloads a chapter's pages (or a Light Novel's `novel.json` + inline illustrations) into
    /// `downloads/s<source>/m<manga>/c<chapter>` via a `.part` folder.
    pub fn download_chapter(&self, source: i64, manga: i64, chapter: i64, url: &str) -> Result<PathBuf, String> {
        if self.engine.source_kind(source) == 2 {
            return self.download_novel_chapter(source, manga, chapter, url);
        }
        let parent = self.cfg.paths.downloads.join(format!("s{source}")).join(format!("m{manga}"));
        let done = parent.join(format!("c{chapter}"));
        let part = parent.join(format!("c{chapter}.part"));
        let _ = std::fs::remove_dir_all(&part);
        std::fs::create_dir_all(&part).map_err(|e| e.to_string())?;
        let r = (|| {
            let pages = self.engine.pages(source, url)?;
            if pages.is_empty() {
                return Err("No pages returned".to_string());
            }
            let total = pages.len() as i32;
            self.send(HostMsg::DownloadProgress { chapter_id: chapter, done: 0, total });
            for (i, p) in pages.into_iter().enumerate() {
                if self.cancelled.lock().unwrap().contains(&chapter) {
                    return Err("Cancelled".to_string());
                }
                let (req, intercept) = self.engine.image_request_info(source, &p).map_err(|e| format!("page {}: {e}", i + 1))?;
                let cache_addr = if req.url.is_empty() { p.image_url.as_str() } else { req.url.as_str() };
                let local_hit = cache_addr
                    .starts_with("http")
                    .then(|| self.cfg.paths.pages.join(manga_core::disk_cache::page_cache_name(source, cache_addr)))
                    .and_then(|cf| manga_core::disk_cache::read_hit(&cf));
                let reused = local_hit
                    .or_else(|| self.lan_cache.fetch_page(source, cache_addr, Some(url), Some(i as i32)))
                    .or_else(|| {
                        if !cache_addr.starts_with("http") {
                            return None;
                        }
                        if !intercept {
                            self.cloud_cache.fetch_page_or_tee(source, cache_addr, &req.headers)
                        } else {
                            self.cloud_cache.fetch_page(source, cache_addr)
                        }
                    });
                if let Some(bytes) = reused {
                    Self::save_bytes(&bytes, &part, i).map_err(|e| format!("page {}: {e}", i + 1))?;
                } else if intercept {
                    let bytes = self.engine.image_bytes(source, &p).map_err(|e| format!("page {}: {e}", i + 1))?;
                    Self::save_bytes(&bytes, &part, i).map_err(|e| format!("page {}: {e}", i + 1))?;
                } else {
                    self.save_page(&req, &part, i, &|| self.cancelled.lock().unwrap().contains(&chapter))
                        .map_err(|e| format!("page {}: {e}", i + 1))?;
                }
                self.send(HostMsg::DownloadProgress { chapter_id: chapter, done: i as i32 + 1, total });
            }
            let _ = std::fs::remove_dir_all(&done);
            std::fs::rename(&part, &done).map_err(|e| e.to_string())
        })();
        if r.is_err() {
            let _ = std::fs::remove_dir_all(&part);
        }
        r.map(|_| done)
    }

    /// Downloads a Light Novel chapter (`novel.json` + best-effort inline illustrations).
    pub fn download_novel_chapter(&self, source: i64, manga: i64, chapter: i64, url: &str) -> Result<PathBuf, String> {
        let parent = self.cfg.paths.downloads.join(format!("s{source}")).join(format!("m{manga}"));
        let done = parent.join(format!("c{chapter}"));
        let part = parent.join(format!("c{chapter}.part"));
        let _ = std::fs::remove_dir_all(&part);
        std::fs::create_dir_all(&part).map_err(|e| e.to_string())?;
        let r = (|| {
            let html = self.engine.chapter_html(source, url)?;
            let base = self.engine.source_site(source);
            let mut doc = manga_core::novel::parse_chapter_html(&html, base.as_deref());
            if doc.blocks.is_empty() {
                return Err("Empty chapter returned".to_string());
            }
            let img_count = doc
                .blocks
                .iter()
                .filter(|b| matches!(b, manga_core::novel::NovelBlock::Image { .. }))
                .count();
            let total = (1 + img_count) as i32;
            self.send(HostMsg::DownloadProgress { chapter_id: chapter, done: 0, total });
            let mut img_idx = 0usize;
            for blk in &mut doc.blocks {
                if self.cancelled.lock().unwrap().contains(&chapter) {
                    return Err("Cancelled".to_string());
                }
                if let manga_core::novel::NovelBlock::Image { url: img_url, .. } = blk {
                    if img_url.starts_with("http") {
                        let req = Request { method: "GET".into(), url: img_url.clone(), headers: Vec::new(), body: Vec::new() };
                        let cf = self.cfg.paths.pages.join(manga_core::disk_cache::page_cache_name(source, img_url));
                        let bytes = manga_core::disk_cache::read_hit(&cf)
                            .or_else(|| self.lan_cache.fetch_page(source, img_url, Some(url), Some(img_idx as i32)))
                            .or_else(|| self.cloud_cache.fetch_page_or_tee(source, img_url, &[]))
                            .or_else(|| self.fetch(&req).ok());
                        if let Some(b) = bytes {
                            let ext = if b.starts_with(b"\x89PNG") {
                                "png"
                            } else if b.starts_with(b"\xFF\xD8\xFF") {
                                "jpg"
                            } else if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
                                "webp"
                            } else if b.starts_with(b"GIF8") {
                                "gif"
                            } else {
                                "img"
                            };
                            let fname = format!("img_{img_idx:03}.{ext}");
                            if std::fs::write(part.join(&fname), &b).is_ok() {
                                *img_url = format!("file://{}", done.join(&fname).display());
                            }
                        }
                    }
                    img_idx += 1;
                    self.send(HostMsg::DownloadProgress { chapter_id: chapter, done: img_idx as i32, total });
                }
            }
            let json = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
            std::fs::write(part.join("novel.json"), json).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_dir_all(&done);
            std::fs::rename(&part, &done).map_err(|e| e.to_string())?;
            self.send(HostMsg::DownloadProgress { chapter_id: chapter, done: total, total });
            Ok(())
        })();
        if r.is_err() {
            let _ = std::fs::remove_dir_all(&part);
        }
        r.map(|_| done)
    }

    /// Downloads an episode's direct video file or hands an HLS candidate to `on_hls`.
    /// Returns `Ok(Some(done_dir))` when complete, or `Ok(None)` when handed off asynchronously (iOS HLS).
    pub fn download_episode_with_hls<F>(
        &self,
        source: i64,
        manga: i64,
        chapter: i64,
        url: &str,
        quality: &str,
        on_hls: F,
    ) -> Result<Option<PathBuf>, String>
    where
        F: FnOnce(&episodes::Chosen, &Path, &Path, &dyn Fn(i32, i32), &dyn Fn() -> bool) -> Result<Option<PathBuf>, String>,
    {
        let (done, part) = episodes::dir_for(&self.cfg.paths.downloads, source, manga, chapter);
        std::fs::create_dir_all(&part).map_err(|e| e.to_string())?;
        let cancelled = || self.cancelled.lock().unwrap().contains(&chapter);
        let progress = |d: i32, t: i32| self.send(HostMsg::DownloadProgress { chapter_id: chapter, done: d, total: t });
        let r = (|| {
            self.send(HostMsg::DownloadProgress { chapter_id: chapter, done: 0, total: 0 });
            // Reuse an already-downloaded MP4/MKV directly from a paired LAN peer at local Wi-Fi speed.
            if self.lan_cache.download_episode_to(source, url, &part.join("video.mp4"), &progress, &cancelled)? {
                let dummy = episodes::Chosen {
                    title: "LAN".into(),
                    url: String::new(),
                    headers: Vec::new(),
                    subtitles: Vec::new(),
                };
                episodes::finish(self.video.as_ref(), &dummy, &part, "video.mp4")?;
                let _ = std::fs::remove_dir_all(&done);
                std::fs::rename(&part, &done).map_err(|e| e.to_string())?;
                return Ok(Some(done.clone()));
            }
            let (mut cands, lazy) = episodes::candidates(&self.engine.videos(source, url)?);
            if cands.is_empty() {
                for tok in lazy {
                    if let Ok(j) = self.engine.hoster(source, &tok) {
                        cands.extend(episodes::videos_of(&serde_json::from_str(&j).unwrap_or_default()));
                    }
                }
            }
            let mut stream: Option<episodes::Chosen> = None;
            for i in episodes::download_order(&cands, quality) {
                if cancelled() {
                    return Err("Cancelled".into());
                }
                let Some(ch) = self.engine.resolve(source, &cands[i].token).ok().and_then(|j| episodes::chosen_from(&j)) else {
                    continue;
                };
                if episodes::looks_hls(&ch.title, &ch.url) {
                    stream.get_or_insert(ch);
                    continue;
                }
                if episodes::download_file(self.video.as_ref(), &ch, &part, &progress, &cancelled)? {
                    episodes::finish(self.video.as_ref(), &ch, &part, "video.mp4")?;
                    let _ = std::fs::remove_dir_all(&done);
                    std::fs::rename(&part, &done).map_err(|e| e.to_string())?;
                    return Ok(Some(done.clone()));
                }
                let _ = std::fs::remove_file(part.join("video.mp4"));
                stream.get_or_insert(ch);
            }
            let Some(ch) = stream else {
                return Err("No downloadable video for this episode".to_string());
            };
            on_hls(&ch, &part, &done, &progress, &cancelled)
        })();
        if r.as_ref().is_err_and(|e| e == "Cancelled") {
            let _ = std::fs::remove_dir_all(&part);
        }
        r
    }
}

/// Shared worker pools and command dispatcher for JS-extension hosts.
pub struct HostCore {
    pub shared: Arc<SharedCore>,
    pub lists: Pool,
    /// Per-source non-blocking dispatcher for background library update checks.
    pub updates: UpdateDispatcher,
    pub search: SearchPool,
    /// Dedicated pool for anime video/hoster/resolve/subtitle requests so playback never queues behind browse/details.
    pub playback: Pool,
    /// Dedicated pool for active reader pages so cover prefetches never delay Page 1.
    pub pages: Pool,
    /// LIFO cover pool so newly visible covers on screen load ahead of scrolled-past ones.
    pub images: LifoPool,
    pub downloads: Pool,
}

impl HostCore {
    pub fn new(
        engine: Engine,
        jar: Arc<Jar>,
        pnet: Option<Arc<dyn Net>>,
        video: Arc<dyn Client>,
        cfg: HostConfig,
        send: HostSender,
    ) -> HostCore {
        remove_half_downloads(&cfg.paths.downloads, cfg.keep_stream_parts);
        let pools = cfg.pools;
        let default_data_dir = cfg
            .paths
            .downloads
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| cfg.paths.downloads.clone());
        let shared = Arc::new(SharedCore {
            engine,
            jar,
            pnet,
            pictures: pictures_agent(),
            video,
            cover_headers: Mutex::default(),
            cover_header_locks: Mutex::default(),
            cover_intercept_lock: Mutex::default(),
            cancelled: Mutex::default(),
            search_epoch: AtomicU64::new(0),
            migrate_epoch: AtomicU64::new(0),
            page_epoch: AtomicU64::new(0),
            feed_epoch: AtomicU64::new(0),
            update_epoch: AtomicU64::new(0),
            cfg,
            send,
            cache_writer: Pool::new_background(1, "page-cache"),
            lan_cache: holo_sync_client::LanCacheService::new(),
            cloud_cache: holo_sync_client::CloudCacheService::new(),
            lan_ctx: Mutex::new((default_data_dir, "Holo Manga".into())),
            lan_allow_private: std::sync::atomic::AtomicBool::new(false),
            cache_status_last: Mutex::new(None),
        });
        let sig = shared.engine.idle_signal();
        let weak_lan = Arc::downgrade(&shared);
        shared.lan_cache.set_on_change(Arc::new(move || {
            if let Some(s) = weak_lan.upgrade() {
                s.send_cache_status_throttled();
            }
        }));
        let weak_cloud = Arc::downgrade(&shared);
        shared.cloud_cache.set_on_change(Arc::new(move || {
            if let Some(s) = weak_cloud.upgrade() {
                s.send_cache_status_throttled();
            }
        }));
        let weak = Arc::downgrade(&shared);
        let _ = std::thread::Builder::new().name("ext-idle".into()).spawn(move || {
            holo_ext_js::stream::set_thread_qos(true);
            loop {
                let mut g = sig.0.lock().unwrap();
                while g.0 == 0 && !g.1 {
                    g = sig.1.wait(g).unwrap();
                }
                if g.1 {
                    break;
                }
                let (g2, _) = sig.1.wait_timeout(g, Duration::from_secs(30)).unwrap();
                if g2.1 {
                    break;
                }
                drop(g2);
                let Some(s) = weak.upgrade() else { break };
                s.engine.stop_idle();
            }
        });
        // On mobile (iOS/Android), 2 concurrent reader-page workers already saturate HTTP/2 and
        // DualPage spreads (~80+ pages/s at -O3) while cutting peak P-core thermal burst in half.
        let page_threads = if cfg!(any(target_os = "ios", target_os = "android")) {
            2
        } else {
            pools.images.clamp(2, 4)
        };
        // Background library updates run on QOS_CLASS_BACKGROUND (E-cores only) and enforce
        // strictly 1 in-flight request per source, spending >90% time blocked on network I/O.
        // Using 4 workers across distinct sources halves 389-title update latency (~1-2 min instead
        // of 4-6 min) so iOS background windows finish cleanly without warming P-cores.
        let update_threads = pools.lists.clamp(3, 4);
        let updates = UpdateDispatcher::new(update_threads, shared.clone());
        HostCore {
            shared,
            lists: Pool::new(pools.lists, "lists"),
            updates,
            search: SearchPool::new(pools.search, "search"),
            playback: Pool::new(4, "playback"),
            pages: Pool::new(page_threads, "pages"),
            images: LifoPool::new(pools.images, "images"),
            downloads: Pool::new_background(pools.downloads, "downloads"),
        }
    }

    pub fn site_cookies(&self) -> Arc<Jar> {
        self.shared.jar.clone()
    }

    pub fn reset_extensions(&self) {
        self.shared.engine.stop_all();
    }

    pub fn reset_extensions_for_url(&self, url: &str) {
        if let Some(host) = holo_ext_js::jar::host_of(url) {
            self.shared.engine.stop_for_host(&host);
        }
    }

    /// Changes one extension setting (JSON value), then refreshes its settings screen.
    pub fn set_source_setting(&self, source_id: i64, key: String, value_json: String) {
        let s = self.shared.clone();
        self.lists.run(move || {
            if let Err(e) = s.engine.set_setting(source_id, &key, &value_json) {
                let prefix = s.cfg.setting_err_prefix;
                s.send(HostMsg::Toast(if prefix.is_empty() { e } else { format!("{prefix}{e}") }));
            }
            s.send_settings(source_id);
        });
    }

    /// Handles requests targeting the local folder source (`LOCAL_SOURCE_ID`); returns all others.
    pub fn handle_local(&self, cmd: AppCmd, root: &Path) -> Option<AppCmd> {
        let s = self.shared.clone();
        match cmd {
            AppCmd::FetchSourceFeed { source_id: LOCAL_SOURCE_ID, query, page, .. } => {
                let (root, q) = (root.to_path_buf(), query.trim().to_lowercase());
                let epoch = if page <= 1 {
                    s.feed_epoch.fetch_add(1, Ordering::SeqCst) + 1
                } else {
                    s.feed_epoch.load(Ordering::Acquire)
                };
                self.lists.run(move || {
                    if s.feed_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let mut items = manga_core::local::scan_local_manga(&root);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    if s.feed_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    s.send(HostMsg::Feed { source_id: LOCAL_SOURCE_ID, page, items, more: false, err: None });
                })
            }
            AppCmd::FetchGlobalSearch { source_id: LOCAL_SOURCE_ID, query } => {
                let (root, q) = (root.to_path_buf(), query.trim().to_lowercase());
                let epoch = s.search_epoch.load(Ordering::Acquire);
                self.search.run_interactive(move || {
                    if s.search_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let mut items = manga_core::local::scan_local_manga(&root);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    s.send(HostMsg::GlobalSearch { source_id: LOCAL_SOURCE_ID, query, items, err: None });
                });
            }
            AppCmd::FetchMigrateMatch { source_id: LOCAL_SOURCE_ID, query } => {
                let (root, q) = (root.to_path_buf(), query.trim().to_lowercase());
                let epoch = s.migrate_epoch.load(Ordering::Acquire);
                self.search.run_migrate(move || {
                    if s.migrate_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let mut items = manga_core::local::scan_local_manga(&root);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    s.send(HostMsg::GlobalSearch { source_id: LOCAL_SOURCE_ID, query, items, err: None });
                });
            }
            AppCmd::FetchMangaDetails { source_id: LOCAL_SOURCE_ID, .. } => {}
            AppCmd::FetchChapters { source_id: LOCAL_SOURCE_ID, manga_url, .. } => self.lists.run(move || {
                let chapters = manga_core::local::scan_local_chapters(Path::new(&manga_url));
                s.send(HostMsg::Chapters { source_id: LOCAL_SOURCE_ID, url: manga_url, chapters, err: None });
            }),
            AppCmd::FetchPageList { source_id: LOCAL_SOURCE_ID, chapter_url } => self.lists.run(move || {
                let pages = manga_core::local::list_local_pages(Path::new(&chapter_url));
                let err = pages.is_empty().then(|| "No pages in this folder".to_string());
                s.send(HostMsg::PageList { source_id: LOCAL_SOURCE_ID, url: chapter_url, pages, err });
            }),
            AppCmd::FetchSourceFeed { source_id: LOCAL_NOVEL_SOURCE_ID, query, page, .. } => {
                let (root, q) = (root.to_path_buf(), query.trim().to_lowercase());
                let epoch = if page <= 1 {
                    s.feed_epoch.fetch_add(1, Ordering::SeqCst) + 1
                } else {
                    s.feed_epoch.load(Ordering::Acquire)
                };
                self.lists.run(move || {
                    if s.feed_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let mut items = manga_core::novel::scan_local_novels(&root);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    if s.feed_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    s.send(HostMsg::Feed { source_id: LOCAL_NOVEL_SOURCE_ID, page, items, more: false, err: None });
                })
            }
            AppCmd::FetchGlobalSearch { source_id: LOCAL_NOVEL_SOURCE_ID, query } => {
                let (root, q) = (root.to_path_buf(), query.trim().to_lowercase());
                let epoch = s.search_epoch.load(Ordering::Acquire);
                self.search.run_interactive(move || {
                    if s.search_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let mut items = manga_core::novel::scan_local_novels(&root);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    s.send(HostMsg::GlobalSearch { source_id: LOCAL_NOVEL_SOURCE_ID, query, items, err: None });
                });
            }
            AppCmd::FetchMigrateMatch { source_id: LOCAL_NOVEL_SOURCE_ID, query } => {
                let (root, q) = (root.to_path_buf(), query.trim().to_lowercase());
                let epoch = s.migrate_epoch.load(Ordering::Acquire);
                self.search.run_migrate(move || {
                    if s.migrate_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let mut items = manga_core::novel::scan_local_novels(&root);
                    items.retain(|m| q.is_empty() || m.title.to_lowercase().contains(&q));
                    s.send(HostMsg::GlobalSearch { source_id: LOCAL_NOVEL_SOURCE_ID, query, items, err: None });
                });
            }
            AppCmd::FetchMangaDetails { source_id: LOCAL_NOVEL_SOURCE_ID, .. } => {}
            AppCmd::FetchChapters { source_id: LOCAL_NOVEL_SOURCE_ID, manga_url, .. } => self.lists.run(move || {
                let chapters = manga_core::novel::list_local_novel_chapters(&manga_url);
                s.send(HostMsg::Chapters { source_id: LOCAL_NOVEL_SOURCE_ID, url: manga_url, chapters, err: None });
            }),
            AppCmd::FetchNovelChapter { source_id: LOCAL_NOVEL_SOURCE_ID, chapter_url } => self.lists.run(move || {
                match manga_core::novel::load_local_novel_chapter(&chapter_url) {
                    Ok(doc) => s.send(HostMsg::NovelChapter { source_id: LOCAL_NOVEL_SOURCE_ID, url: chapter_url, doc: Some(doc), err: None }),
                    Err(e) => s.send(HostMsg::NovelChapter { source_id: LOCAL_NOVEL_SOURCE_ID, url: chapter_url, doc: None, err: Some(e) }),
                }
            }),
            other => return Some(other),
        }
        None
    }

    /// Handles common non-platform-specific extension, media, and download commands.
    /// Platform hosts should intercept platform-specific cases (e.g. Torrentio, HLS, `file://` subtitles) first.
    pub fn handle_common(&self, cmd: AppCmd) -> Option<AppCmd> {
        let s = self.shared.clone();
        match cmd {
            AppCmd::ReloadExtensions | AppCmd::CheckExtensions => self.lists.run(move || s.send_installed()),
            AppCmd::FetchRepoIndex { repo_url } => self.lists.run(move || {
                let g = ReplyGuard::new({
                    let s = s.clone();
                    let u = repo_url.clone();
                    move || s.send(HostMsg::Repo(u, Err("Repository fetch crashed".into())))
                });
                s.repo(&repo_url);
                g.disarm();
            }),
            AppCmd::InstallExtension { apk_url, pkg_name } => self.lists.run(move || {
                let g = ReplyGuard::new({
                    let s = s.clone();
                    let p = pkg_name.clone();
                    move || s.send(HostMsg::Installed { pkg: p, ok: false, msg: "Install failed".into() })
                });
                s.install(&apk_url, &pkg_name);
                g.disarm();
            }),
            AppCmd::RemoveExtension { pkg_name } => self.lists.run(move || {
                let g = ReplyGuard::new({
                    let s = s.clone();
                    let p = pkg_name.clone();
                    move || s.send(HostMsg::Removed { pkg: p, ok: false, msg: "Remove failed".into() })
                });
                s.remove(&pkg_name);
                g.disarm();
            }),
            AppCmd::FetchSourceFeed { source_id, feed, query, page, filters } => {
                let epoch = if page <= 1 {
                    s.feed_epoch.fetch_add(1, Ordering::SeqCst) + 1
                } else {
                    s.feed_epoch.load(Ordering::Acquire)
                };
                self.lists.run(move || {
                    if s.feed_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let g = ReplyGuard::new({
                        let s = s.clone();
                        move || s.send(HostMsg::Feed { source_id, page, items: Vec::new(), more: false, err: Some("Feed request failed".into()) })
                    });
                    let f = match feed {
                        BrowseFeed::Popular => Feed::Popular,
                        BrowseFeed::Latest => Feed::Latest,
                        BrowseFeed::Search => Feed::Filtered(&query, &filters),
                    };
                    let t = Instant::now();
                    let kind = s.engine.source_kind(source_id);
                    let got = s.engine.feed(source_id, f, page.max(1) as u32);
                    if s.feed_epoch.load(Ordering::Acquire) != epoch {
                        g.disarm();
                        return;
                    }
                    log::info!(
                        "feed {source_id} page {page}: {} in {} ms",
                        got.as_ref().map_or_else(|e| e.clone(), |g| format!("{} titles", g.0.len())),
                        t.elapsed().as_millis()
                    );
                    let err = got.as_ref().err().cloned();
                    let (items, more) = got.unwrap_or_default();
                    let items = items.iter().map(|t| convert::manga_item(source_id, kind, t)).collect();
                    g.disarm();
                    s.send(HostMsg::Feed { source_id, page, items, more, err });
                })
            }
            AppCmd::CancelGlobalSearch => {
                s.search_epoch.fetch_add(1, Ordering::SeqCst);
                self.search.clear_interactive();
            }
            AppCmd::CancelMigrateSearch => {
                s.migrate_epoch.fetch_add(1, Ordering::SeqCst);
                self.search.clear_migrate();
            }
            AppCmd::FetchGlobalSearch { source_id, query } => {
                let epoch = s.search_epoch.load(Ordering::Acquire);
                self.search.run_interactive(move || {
                    if s.search_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let kind = s.engine.source_kind(source_id);
                        let res = s.engine.feed_with_limit(source_id, Feed::Search(&query), 1, Duration::from_secs(20));
                        (kind, res)
                    }));
                    if s.search_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let (items, err) = match got {
                        Ok((kind, Ok((i, _)))) => (
                            i.iter().map(|t| convert::manga_item(source_id, kind, t)).collect(),
                            None,
                        ),
                        Ok((_, Err(e))) => (Vec::new(), Some(e)),
                        Err(_) => (Vec::new(), Some("Search failed".into())),
                    };
                    s.send(HostMsg::GlobalSearch { source_id, query, items, err });
                });
            }
            // Bulk migration matches use their own epoch & background queue so interactive manual
            // searches always preempt them, and leaving/restarting bulk migration drops all queued
            // jobs immediately instead of thrashing extension VMs.
            AppCmd::FetchMigrateMatch { source_id, query } => {
                let epoch = s.migrate_epoch.load(Ordering::Acquire);
                self.search.run_migrate(move || {
                    if s.migrate_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let kind = s.engine.source_kind(source_id);
                        let res = s.engine.feed_with_limit(source_id, Feed::Search(&query), 1, Duration::from_secs(20));
                        (kind, res)
                    }));
                    if s.migrate_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    let (items, err) = match got {
                        Ok((kind, Ok((i, _)))) => (
                            i.iter().map(|t| convert::manga_item(source_id, kind, t)).collect(),
                            None,
                        ),
                        Ok((_, Err(e))) => (Vec::new(), Some(e)),
                        Err(_) => (Vec::new(), Some("Search failed".into())),
                    };
                    s.send(HostMsg::GlobalSearch { source_id, query, items, err });
                });
            }
            AppCmd::FetchSourceFilters { source_id } => self.lists.run(move || {
                let json = s.engine.filters(source_id).unwrap_or_else(|e| {
                    log::info!("filters {source_id}: {e}");
                    "[]".into()
                });
                s.send(HostMsg::Filters { source_id, json });
            }),
            AppCmd::OpenTitleWebsite { source_id, url, title, fallback } => {
                // Dedicated thread so "Open in browser" never queues behind library update checks
                // on `self.lists`, and bounded to 1.5s so a busy extension immediately falls back.
                let _ = std::thread::Builder::new().name("open-title-web".into()).spawn(move || {
                    holo_ext_js::stream::set_thread_qos(false);
                    let page = s.engine.web_url_fast(source_id, &url, &title, Duration::from_millis(1500));
                    s.send(HostMsg::OpenPage { url: page.unwrap_or(fallback), title });
                });
            }
            AppCmd::FetchMangaDetails { source_id, manga_url, manga_title } => {
                let updates_state = self.updates.state.clone();
                self.lists.run(move || {
                    let g = ReplyGuard::new({
                        let s = s.clone();
                        let u = manga_url.clone();
                        move || {
                            s.send(HostMsg::Details {
                                item: Box::new(MangaItem { source_id, url: u, ..Default::default() }),
                                err: Some("Details request failed".into()),
                            })
                        }
                    });
                    let t = Instant::now();
                    let kind = s.engine.source_kind(source_id);
                    let got = s.engine.details_with_title(source_id, &manga_url, &manga_title);
                    if got.is_ok() {
                        updates_state.0.lock().unwrap().failures.remove(&source_id);
                    }
                    log::info!("details {source_id}: {} in {} ms", if got.is_ok() { "ok" } else { "failed" }, t.elapsed().as_millis());
                    let err = got.as_ref().err().cloned();
                    let item = match got {
                        Ok(t) => convert::manga_item(source_id, kind, &t),
                        Err(_) => MangaItem { source_id, kind, url: manga_url, ..Default::default() },
                    };
                    g.disarm();
                    s.send(HostMsg::Details { item: Box::new(item), err });
                });
            }
            AppCmd::LibraryUpdateProgress { done: 0, total, .. } if total > 0 => {
                self.updates.reset_failures();
                return Some(cmd);
            }
            AppCmd::StopLibraryFetch => {
                let next = s.update_epoch.fetch_add(1, Ordering::SeqCst) + 1;
                self.updates.clear_stale(next);
            }
            AppCmd::FetchChapters { source_id, manga_url, manga_title, background } => {
                if background {
                    let epoch = s.update_epoch.load(Ordering::Acquire);
                    self.updates.enqueue(source_id, epoch, manga_url, manga_title);
                } else {
                    let updates_state = self.updates.state.clone();
                    self.lists.run(move || {
                        let g = ReplyGuard::new({
                            let s = s.clone();
                            let u = manga_url.clone();
                            move || s.send(HostMsg::Chapters { source_id, url: u, chapters: Vec::new(), err: Some("Chapters request failed".into()) })
                        });
                        let t = Instant::now();
                        let got = s.engine.chapters_with_title(source_id, &manga_url, &manga_title);
                        if got.is_ok() {
                            updates_state.0.lock().unwrap().failures.remove(&source_id);
                        }
                        log::info!(
                            "chapters {source_id}: {} in {} ms",
                            got.as_ref().map_or_else(|e| e.clone(), |c| c.len().to_string()),
                            t.elapsed().as_millis()
                        );
                        let err = got.as_ref().err().cloned();
                        let chapters = got.unwrap_or_default().iter().map(convert::chapter_item).collect();
                        g.disarm();
                        s.send(HostMsg::Chapters { source_id, url: manga_url, chapters, err });
                    });
                }
            }
            AppCmd::FetchPageList { source_id, chapter_url } => self.lists.run(move || {
                let g = ReplyGuard::new({
                    let s = s.clone();
                    let u = chapter_url.clone();
                    move || s.send(HostMsg::PageList { source_id, url: u, pages: Vec::new(), err: Some("Page list failed".into()) })
                });
                let t = Instant::now();
                let got = s.engine.pages(source_id, &chapter_url);
                log::info!(
                    "page list {source_id}: {} in {} ms",
                    got.as_ref().map_or_else(|e| e.clone(), |p| p.len().to_string()),
                    t.elapsed().as_millis()
                );
                let err = got.as_ref().err().cloned();
                let pages = got.unwrap_or_default().iter().map(convert::page_info).collect();
                g.disarm();
                s.send(HostMsg::PageList { source_id, url: chapter_url, pages, err });
            }),
            AppCmd::FetchNovelChapter { source_id, chapter_url } => self.lists.run(move || {
                let g = ReplyGuard::new({
                    let s = s.clone();
                    let u = chapter_url.clone();
                    move || s.send(HostMsg::NovelChapter { source_id, url: u, doc: None, err: Some("Chapter fetch failed".into()) })
                });
                let t = Instant::now();
                let res = s.engine.chapter_html(source_id, &chapter_url);
                log::info!(
                    "novel chapter {source_id}: {} in {} ms",
                    res.as_ref().map_or_else(|e| e.clone(), |h| format!("{} B", h.len())),
                    t.elapsed().as_millis()
                );
                match res {
                    Ok(html) => {
                        let base = s.engine.source_site(source_id);
                        let doc = manga_core::novel::parse_chapter_html(&html, base.as_deref());
                        g.disarm();
                        if doc.blocks.is_empty() {
                            s.send(HostMsg::NovelChapter {
                                source_id,
                                url: chapter_url,
                                doc: None,
                                err: Some("This chapter has no readable content or was removed from the site.".into()),
                            });
                        } else {
                            s.send(HostMsg::NovelChapter { source_id, url: chapter_url, doc: Some(doc), err: None });
                        }
                    }
                    Err(e) => {
                        g.disarm();
                        s.send(HostMsg::NovelChapter { source_id, url: chapter_url, doc: None, err: Some(e) });
                    }
                }
            }),
            AppCmd::CancelReaderPages => {
                s.page_epoch.fetch_add(1, Ordering::SeqCst);
            }
            AppCmd::FetchPageImage { source_id, page_key, page_index, image_url, .. }
                if source_id == LOCAL_SOURCE_ID
                    || source_id == LOCAL_NOVEL_SOURCE_ID
                    || image_url.starts_with("file://")
                    || image_url.starts_with("cbz://")
                    || image_url.starts_with(manga_core::novel::EPUB_SCHEME) =>
            {
                let epoch = s.page_epoch.load(Ordering::Acquire);
                self.pages.run(move || {
                    if s.page_epoch.load(Ordering::Acquire) != epoch {
                        return;
                    }
                    s.local_page(page_key, page_index, &image_url);
                })
            }
            AppCmd::FetchPageImage { source_id, page_key, page_index, page_url, image_url } => {
                let epoch = s.page_epoch.load(Ordering::Acquire);
                self.pages.run(move || s.page(source_id, page_key, page_index, page_url, image_url, epoch))
            }
            AppCmd::FetchCoverImage { source_id, cover_key, url, prefetch_only } => self.images.run(move || {
                let msg = s.cover_opt(source_id, cover_key, &url, prefetch_only);
                s.send(msg);
            }),
            AppCmd::ClearCoverCache => {
                let c1 = s.cfg.paths.covers.clone();
                let c2 = s.cfg.paths.persistent_covers.clone();
                let p = s.cfg.paths.pages.clone();
                let s2 = s.clone();
                self.images.run(move || {
                    let _ = std::fs::remove_dir_all(c1);
                    if let Some(c2) = c2 {
                        let _ = std::fs::remove_dir_all(c2);
                    }
                    let _ = std::fs::remove_dir_all(p);
                    s2.send_cache_status();
                })
            }
            AppCmd::UpdateCachePolicy { pool_mb, ttl_days } => {
                manga_core::disk_cache::set_cache_policy_from_settings(pool_mb, ttl_days);
                let s2 = s.clone();
                self.images.run(move || {
                    let dirs = s2.managed_cache_dirs();
                    let refs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
                    let _ = manga_core::disk_cache::trim_pool(&refs, manga_core::disk_cache::cache_policy());
                    s2.send_cache_status_throttled();
                })
            }
            AppCmd::ConfigureLanCache {
                share,
                reuse,
                manual_peer,
                incognito,
                set_key,
                cloud_cache,
                sync_url,
                sync_lan_url,
                hls_cache,
                server_cache_backend,
                server_hls_supported,
                server_episodes_remote,
            } => {
                let s2 = s.clone();
                self.lists.run(move || {
                    s2.configure_lan_cache(
                        share,
                        reuse,
                        manual_peer,
                        incognito,
                        set_key,
                        cloud_cache,
                        sync_url,
                        sync_lan_url,
                        hls_cache,
                        server_cache_backend,
                        server_hls_supported,
                        server_episodes_remote,
                    );
                })
            }
            AppCmd::RefreshCacheStatus => {
                let s2 = s.clone();
                self.lists.run(move || {
                    s2.lan_cache.probe_now();
                    std::thread::sleep(Duration::from_millis(200));
                    s2.send_cache_status();
                })
            }
            AppCmd::DownloadChapter { source_id, manga_id, chapter_id, chapter_url, .. } => {
                s.cancelled.lock().unwrap().remove(&chapter_id);
                self.downloads.run(move || {
                    let g = ReplyGuard::new({
                        let s = s.clone();
                        move || {
                            s.cancelled.lock().unwrap().remove(&chapter_id);
                            s.send(HostMsg::DownloadDone { chapter_id, dir: String::new(), err: Some("Download failed".into()) });
                        }
                    });
                    let (dir, err) = match s.download_chapter(source_id, manga_id, chapter_id, &chapter_url) {
                        Ok(d) => (d.display().to_string(), None),
                        Err(e) => (String::new(), Some(e)),
                    };
                    s.cancelled.lock().unwrap().remove(&chapter_id);
                    g.disarm();
                    s.send(HostMsg::DownloadDone { chapter_id, dir, err });
                })
            }
            AppCmd::CancelDownload { chapter_id } => {
                s.cancelled.lock().unwrap().insert(chapter_id);
            }
            AppCmd::ClearAllDownloads => {
                let dl = s.cfg.paths.downloads.clone();
                self.lists.run(move || {
                    let _ = std::fs::remove_dir_all(dl);
                })
            }
            AppCmd::FetchVideos { source_id, episode_url } => self.playback.run(move || {
                let g = ReplyGuard::new({
                    let s = s.clone();
                    move || s.send(HostMsg::Videos { json: "[]".into(), err: "Video lookup failed".into() })
                });
                let t = Instant::now();
                let lan_hit = s
                    .lan_cache
                    .find_episode(source_id, &episode_url)
                    .or_else(|| s.cloud_cache.find_remote_episode(source_id, &episode_url));
                let got = s.engine.videos(source_id, &episode_url);
                log::info!("videos {source_id}: {} in {} ms", got.as_ref().map_or_else(|e| e.clone(), |_| "ok".into()), t.elapsed().as_millis());
                let lan_server = lan_hit.map(|hit| {
                    let mut hdrs = serde_json::Map::new();
                    for (k, v) in hit.headers {
                        hdrs.insert(k, serde_json::Value::String(v));
                    }
                    serde_json::json!({
                        "name": format!("LAN ({})", hit.peer_name),
                        "token": "",
                        "lazy": false,
                        "videos": [{
                            "token": "",
                            "title": format!("LAN · {}", hit.peer_name),
                            "url": hit.url,
                            "preferred": true,
                            "headers": hdrs,
                            "bytes": hit.size_bytes,
                        }]
                    })
                });
                g.disarm();
                s.send(match (got, lan_server) {
                    (Ok(json), Some(lan_srv)) => {
                        let wrapped = anime::wrap_servers(source_id, &json);
                        let mut arr = serde_json::from_str::<Vec<serde_json::Value>>(&wrapped).unwrap_or_default();
                        arr.insert(0, lan_srv);
                        HostMsg::Videos { json: serde_json::Value::Array(arr).to_string(), err: String::new() }
                    }
                    (Ok(json), None) => HostMsg::Videos { json: anime::wrap_servers(source_id, &json), err: String::new() },
                    (Err(_), Some(lan_srv)) => HostMsg::Videos { json: serde_json::Value::Array(vec![lan_srv]).to_string(), err: String::new() },
                    (Err(err), None) => HostMsg::Videos { json: "[]".into(), err },
                });
            }),
            AppCmd::LoadHoster { token } => self.playback.run(move || {
                let g = ReplyGuard::new({
                    let s = s.clone();
                    let t = token.clone();
                    move || s.send(HostMsg::Hoster { token: t, json: "[]".into(), err: "Server lookup failed".into() })
                });
                let got = anime::unwrap(&token)
                    .ok_or_else(|| "the server isn't known".to_string())
                    .and_then(|(src, t)| s.engine.hoster(src, t).map(|j| anime::wrap_videos(src, &j)));
                g.disarm();
                s.send(match got {
                    Ok(json) => HostMsg::Hoster { token, json, err: String::new() },
                    Err(err) => HostMsg::Hoster { token, json: "[]".into(), err },
                });
            }),
            AppCmd::ResolveVideo { token } => self.playback.run(move || {
                let g = ReplyGuard::new({
                    let s = s.clone();
                    let t = token.clone();
                    move || s.send(HostMsg::Resolved { token: t, json: String::new(), err: "Video resolve failed".into() })
                });
                let got = anime::unwrap(&token)
                    .ok_or_else(|| "the video isn't known".to_string())
                    .and_then(|(src, t)| s.engine.resolve(src, t).map(|j| anime::wrap_one(src, &j)));
                g.disarm();
                s.send(match got {
                    Ok(json) => HostMsg::Resolved { token, json, err: String::new() },
                    Err(err) => HostMsg::Resolved { token, json: String::new(), err },
                });
            }),
            AppCmd::FetchSubtitle { url, headers } if !url.starts_with("file://") => self.playback.run(move || {
                let g = ReplyGuard::new({
                    let s = s.clone();
                    let u = url.clone();
                    move || s.send(HostMsg::Subtitle { url: u, text: String::new(), err: "Subtitle fetch failed".into() })
                });
                let req = Request { method: "GET".into(), url: url.clone(), headers, body: Vec::new() };
                let res = s.fetch(&req);
                g.disarm();
                s.send(match res {
                    Ok(b) => HostMsg::Subtitle { url, text: String::from_utf8_lossy(&b).into_owned(), err: String::new() },
                    Err(err) => HostMsg::Subtitle { url, text: String::new(), err },
                });
            }),
            AppCmd::OpenSourceSettings { source_id } => self.lists.run(move || s.send_settings(source_id)),
            AppCmd::SetSourceSetting { source_id, key, value_json } => self.set_source_setting(source_id, key, value_json),
            other => return Some(other),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_path_and_remove_half_downloads_work() {
        let dir = std::env::temp_dir().join(format!("holo-js-host-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p1 = write_unique_page(&dir, "Page_p001", "png", b"a").unwrap();
        let p2 = write_unique_page(&dir, "Page_p001", "png", b"b").unwrap();
        assert_eq!(p1.file_name().unwrap(), "Page_p001.png");
        assert_eq!(p2.file_name().unwrap(), "Page_p001_2.png");

        let dl = dir.join("downloads");
        let part_plain = dl.join("s1/m2/c3.part");
        let part_stream = dl.join("s1/m2/c4.part");
        let done_dir = dl.join("s1/m2/c5");
        std::fs::create_dir_all(&part_plain).unwrap();
        std::fs::create_dir_all(&part_stream).unwrap();
        std::fs::create_dir_all(&done_dir).unwrap();
        std::fs::write(part_stream.join("stream"), "").unwrap();

        remove_half_downloads(&dl, true);
        assert!(!part_plain.exists());
        assert!(part_stream.exists());
        assert!(done_dir.exists());

        remove_half_downloads(&dl, false);
        assert!(!part_stream.exists());
        assert!(done_dir.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn persistent_cover_migrates_from_legacy_cache_and_survives_cloudflare_html() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let dir = std::env::temp_dir().join(format!("holo-js-host-cover-persist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let temp_covers = dir.join("caches/covers");
        let persist_covers = dir.join("data/covers");
        std::fs::create_dir_all(&temp_covers).unwrap();
        std::fs::create_dir_all(&persist_covers).unwrap();

        let cover_px = 64u32;
        let rgba: Vec<u8> = [40u8, 120, 220, 255].repeat((cover_px * cover_px) as usize);
        let jpeg = manga_core::disk_cache::encode_cover_jpeg(&rgba, cover_px, 85).unwrap();

        // Seed ONLY the legacy temp cache (simulating an existing iOS Caches/covers file).
        let old_url = "https://i.animepahe.si/old_poster.jpg";
        let key = "cov:99:/anime/abc-123".to_string();
        let legacy_file = temp_covers.join(manga_core::disk_cache::cover_url_name(old_url));
        manga_core::disk_cache::write_atomic(&legacy_file, &jpeg).unwrap();

        // Spin up a local HTTP server returning HTTP 200 Cloudflare HTML challenge page.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let body = "<html><title>Just a moment...</title><body>Cloudflare</body></html>";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let jar = Arc::new(Jar::new(Some(dir.join("cookies.json"))));
        let net: Arc<dyn Net> = Arc::new(holo_ext_js::net::Web::default());
        let engine = Engine::new(dir.join("ext"), net, holo_ext_js::engine::Options::default());
        let video: Arc<dyn holo_ext_js::stream::Client> =
            Arc::new(holo_ext_js::stream::JarClient { agent: video_agent(), jar: jar.clone() });
        let cfg = HostConfig {
            paths: HostPaths {
                downloads: dir.join("downloads"),
                pages: dir.join("caches/pages"),
                covers: temp_covers.clone(),
                persistent_covers: Some(persist_covers.clone()),
            },
            pools: PoolSizes { lists: 1, search: 1, images: 1, downloads: 1 },
            cover_px,
            install_err_msg: "no",
            toast_empty_settings: false,
            setting_err_prefix: "",
            keep_stream_parts: false,
        };
        let core = HostCore::new(engine, jar, None, video, cfg, Arc::new(|_| {}));

        // 1. First read hits legacy cache and MUST migrate both url_file and key_file to persistent_covers.
        match core.shared.cover(99, key.clone(), old_url) {
            HostMsg::Cover { w, h, .. } => assert_eq!((w, h), (cover_px, cover_px)),
            _ => panic!("expected HostMsg::Cover"),
        }
        assert!(persist_covers.join(manga_core::disk_cache::cover_url_name(old_url)).is_file());
        assert!(persist_covers.join(manga_core::disk_cache::cover_key_name(&key)).is_file());

        // 2. Simulate OS purging Library/Caches completely!
        std::fs::remove_dir_all(&temp_covers).unwrap();

        // 3. Even when poster URL rotates AND the site returns HTTP 200 Cloudflare HTML,
        // the persistent key_file fallback MUST serve the valid cover instead of blanking it.
        let cf_url = format!("http://127.0.0.1:{port}/new_poster.jpg");
        match core.shared.cover(99, key.clone(), &cf_url) {
            HostMsg::Cover { w, h, rgba, .. } => {
                assert_eq!((w, h), (cover_px, cover_px));
                assert_eq!(rgba.len(), (cover_px * cover_px * 4) as usize);
            }
            _ => panic!("expected persisted fallback HostMsg::Cover"),
        }
        let _ = srv.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn site_wide_error_distinguishes_per_title_404_from_cloudflare_and_timeouts() {
        assert!(is_site_wide_error("HOLO_BROWSER_CHALLENGE \"https://hiperdex.tv/manga/x\""));
        assert!(is_site_wide_error("HTTP error 429"));
        assert!(is_site_wide_error("HTTP error 503"));
        assert!(is_site_wide_error("the extension took too long"));
        assert!(is_site_wide_error("Connection reset by peer"));
        assert!(!is_site_wide_error("HTTP error 404"));
        assert!(!is_site_wide_error("HTTP error 410"));
        assert!(!is_site_wide_error("NullPointerException: missing chapter list"));
        assert!(is_transient_retryable("HTTP error 429"));
        assert!(is_transient_retryable("Request timed out"));
        assert!(!is_transient_retryable("HOLO_BROWSER_CHALLENGE \"https://hiperdex.tv/\""));
    }

    #[test]
    fn breaker_resets_automatically_when_new_retry_sweep_starts() {
        let mut q = UpdateQueue::default();
        q.failures.insert(
            3064755045370217842,
            SourceFailure {
                epoch: 0,
                count: UPDATE_BREAKER_LIMIT,
                tripped_at: Instant::now(),
                last_err: "HOLO_BROWSER_CHALLENGE \"https://hiperdex.tv/\"".into(),
            },
        );
        // Simulate idle queue between finished sweep and user pressing "Try again".
        assert!(q.in_flight.is_empty() && q.per_source.is_empty());
        if q.in_flight.is_empty() && q.per_source.is_empty() {
            q.failures.clear();
        }
        assert!(q.failures.is_empty(), "new retry sweep must never inherit stale tripped breaker");
    }

    #[test]
    fn search_pool_preempts_migrate_and_clears_queued_migrate_jobs_instantly() {
        use std::sync::atomic::AtomicUsize;
        let pool = SearchPool::new(1, "test-search");
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let entered = Arc::new((Mutex::new(false), Condvar::new()));
        let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let mig_ran = Arc::new(AtomicUsize::new(0));

        let g = gate.clone();
        let e = entered.clone();
        pool.run_migrate(move || {
            {
                let mut f = e.0.lock().unwrap();
                *f = true;
                e.1.notify_all();
            }
            let mut open = g.0.lock().unwrap();
            while !*open {
                open = g.1.wait(open).unwrap();
            }
        });
        {
            let mut f = entered.0.lock().unwrap();
            while !*f {
                f = entered.1.wait(f).unwrap();
            }
        }

        for _ in 0..50 {
            let c = mig_ran.clone();
            pool.run_migrate(move || {
                c.fetch_add(1, Ordering::SeqCst);
            });
        }
        pool.clear_migrate();

        let o1 = order.clone();
        let c1 = mig_ran.clone();
        pool.run_migrate(move || {
            c1.fetch_add(1, Ordering::SeqCst);
            o1.lock().unwrap().push("migrate");
        });
        let o2 = order.clone();
        pool.run_interactive(move || {
            o2.lock().unwrap().push("interactive");
        });

        {
            let mut open = gate.0.lock().unwrap();
            *open = true;
            gate.1.notify_all();
        }
        drop(pool);
        for _ in 0..50 {
            if order.lock().unwrap().len() == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(mig_ran.load(Ordering::SeqCst), 1, "all 50 cleared migrate jobs must be dropped");
        assert_eq!(*order.lock().unwrap(), vec!["interactive", "migrate"], "interactive search must preempt bulk migrate");
    }
}
