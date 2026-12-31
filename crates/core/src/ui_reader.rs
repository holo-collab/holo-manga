//! Manga reader state, page loading/preloading, webtoon strip promotion, progress saving, and reader taps.

use super::*;

pub(crate) const PAGE_REQUEST_TIMEOUT_MS: u64 = 45_000;
pub(crate) const PAGE_PICTURE_RELOAD_INTERVAL_MS: u64 = 1_000;
const PAGE_MAX_ATTEMPTS: u8 = 3;

pub fn webtoon_by_tags_or_source(genre: &str, source_name: &str) -> bool {
    const WEBTOON_SITES: [&str; 6] = ["mangatoon", "manmanga", "toomics", "webcomics", "webtoons", "webtoon"];
    #[cfg(not(feature = "appstore"))]
    const COMIC_SITES: &[&str] = &[
        "8muses", "allporncomic", "ciayo comics", "comicextra", "comicpunch", "cyanide", "dilbert",
        "eggporncomics", "existential comics", "hiveworks comics", "milftoon", "myhentaicomics",
        "myhentaigallery", "gunnerkrigg", "oglaf", "patch friday", "porncomix", "questionable content",
        "readcomiconline", "read comics online", "swords comic", "teabeer comics", "xkcd",
    ];
    #[cfg(feature = "appstore")]
    const COMIC_SITES: &[&str] = &[
        "ciayo comics", "comicextra", "comicpunch", "cyanide", "dilbert",
        "existential comics", "hiveworks comics", "gunnerkrigg", "patch friday",
        "questionable content", "readcomiconline", "read comics online", "swords comic",
        "teabeer comics", "xkcd",
    ];
    const MANHUA_SITES: [&str; 9] = [
        "1st kiss manhua", "hero manhua", "manhuabox", "manhuaus", "manhuas world", "manhuas.net",
        "readmanhua", "wuxiaworld", "manhua",
    ];
    #[cfg(not(feature = "appstore"))]
    const MANHWA_SITES: &[&str] = &[
        "hiperdex", "hmanhwa", "instamanhwa", "manhwa18", "manhwa68", "manhwa365", "manhwahentaime",
        "manhwamanga", "manhwatop", "manhwa club", "manytoon", "manwha", "readmanhwa", "skymanga",
        "toonily", "webtoonxyz",
    ];
    #[cfg(feature = "appstore")]
    const MANHWA_SITES: &[&str] = &[
        "hiperdex", "instamanhwa", "manhwa68", "manhwa365", "manhwamanga", "manhwatop",
        "manhwa club", "manytoon", "manwha", "readmanhwa", "skymanga", "toonily", "webtoonxyz",
    ];
    let tags: Vec<String> = genre.split(',').map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()).collect();
    let tag = |words: &[&str]| tags.iter().any(|t| words.iter().any(|w| t.contains(w)));
    let src = source_name.to_lowercase();
    let site = |names: &[&str]| names.iter().any(|n| src.contains(n));
    if tag(&["manga", "манга"]) {
        false
    } else if tag(&["long strip", "webtoon"]) || site(&WEBTOON_SITES) {
        true
    } else if tag(&["comic", "комикс"]) || site(COMIC_SITES) {
        false
    } else if tag(&["manhua", "маньхуа"]) || site(&MANHUA_SITES) {
        false
    } else {
        tag(&["manhwa", "манхва"]) || site(MANHWA_SITES)
    }
}

/// Whether the loaded page sizes look like a long strip: at least two pages
/// over 2.2 times taller than wide, and most of them. Manga pages are about 1.45.
fn pages_look_like_webtoon(sizes: &HashMap<usize, (u32, u32)>) -> bool {
    let tall = sizes.values().filter(|&&(w, h)| h as f32 >= 2.2 * w.max(1) as f32).count();
    tall >= 2 && tall * 2 > sizes.len()
}

/// Installed source ids and how many library manga each source has.

pub(crate) fn format_page_key(source_id: i64, ch_url: &str, page_idx: usize, tl: bool) -> String {
    format!("pg:{source_id}:{ch_url}:{page_idx}{}", if tl { ":tl" } else { "" })
}

/// Preloaded next chapter in `ReaderMode::Webtoon`, drawn directly under the current
/// chapter's transition banner so scrolling continues seamlessly across chapters.
#[derive(Clone, Debug, Default)]
pub struct NextStripChapter {
    pub chapter_idx: usize,
    pub chapter_url: String,
    pub loading: bool,
    pub(super) page_list_since: Option<u64>,
    pub error: Option<String>,
    pub raw_error: Option<String>,
    pub pages: Vec<PageInfo>,
    pub visible_page: usize,
    pub page_sizes: HashMap<usize, (u32, u32)>,
    pub requested_pages: HashSet<String>,
    pub page_pending: HashMap<usize, u64>,
    pub page_retry_at: HashMap<usize, u64>,
    pub page_attempts: HashMap<usize, u8>,
    pub page_reload_after: HashMap<usize, u64>,
    pub page_progress: HashMap<usize, u8>,
    pub page_errors: HashMap<usize, String>,
}

impl NextStripChapter {
    pub fn page_key(&self, source_id: i64, page_idx: usize) -> String {
        let tl = self.pages.get(page_idx).is_some_and(|p| p.url.contains("/.tl/"));
        format_page_key(source_id, &self.chapter_url, page_idx, tl)
    }
}

#[derive(Clone, Debug)]
pub struct ReaderState {
    pub manga: MangaItem,
    pub chapters: Vec<ChapterItem>,
    pub chapter_idx: usize,
    pub pages: Vec<PageInfo>,
    pub current_page: usize,
    pub open_at_end: bool,
    pub mode: ReaderMode,
    pub hud_visible: bool,
    /// On a computer, when the bars shown by the mouse hide again (ms); None while they stay.
    pub hud_until: Option<u64>,
    /// On a computer, the mouse is resting on a bar.
    pub hud_over: bool,
    /// The one-time guide over the first chapter ever opened.
    pub hint: bool,
    pub loading_pages: bool,
    pub(super) page_list_since: Option<u64>,
    pub error: Option<String>,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    /// Live horizontal drag / settle offset in px for 120Hz ViewPager-style page swiping.
    pub page_drag_x: f32,
    pub strip_scroll: f32,
    pub strip_max_scroll: f32,
    pub strip_vel: f32,
    pub page_sizes: HashMap<usize, (u32, u32)>,
    pub requested_pages: HashSet<String>,
    pub(super) page_pending: HashMap<usize, u64>,
    pub(super) page_retry_at: HashMap<usize, u64>,
    page_attempts: HashMap<usize, u8>,
    pub(super) page_reload_after: HashMap<usize, u64>,
    /// Download progress in percent for pages still on their way.
    pub page_progress: HashMap<usize, u8>,
    /// Pages whose download failed, with the reason; shown with a Retry button.
    pub page_errors: HashMap<usize, String>,
    /// Still watching page shapes to spot a webtoon (no mode chosen, not detected yet).
    pub auto_webtoon: bool,
    /// Webtoon mode: keep this page at the top of the screen until you scroll
    /// yourself (resuming, or switching mode mid-chapter).
    pub strip_anchor: Option<usize>,
    /// Paged past the last page: the card between chapters is showing.
    pub end_card: bool,
    /// Webtoon mode: preloaded next chapter stitched directly below the transition footer.
    pub next_chapter: Option<NextStripChapter>,
    /// Webtoon mode: content Y where the current chapter's pages end (before the footer).
    pub strip_chapter_end_y: f32,
    /// Webtoon mode: content Y where the next chapter's pages begin (None if not stitched).
    pub next_strip_start_y: Option<f32>,
    /// Webtoon mode: top pull distance at `strip_scroll == 0` to open the previous chapter.
    pub strip_pull_top: f32,
    /// Chapters finished during continuous Webtoon scroll awaiting DB/tracker persistence.
    pub pending_finished_chapters: Vec<usize>,
    /// Current chapter progress needs DB/history persistence after seamless promotion.
    pub pending_progress_save: bool,
}

impl ReaderState {
    pub fn chapter(&self) -> Option<&ChapterItem> {
        self.chapters.get(self.chapter_idx)
    }

    pub fn page_key(&self, page_idx: usize) -> String {
        let ch_url = self.chapter().map(|c| c.url.as_str()).unwrap_or("");
        // A translated page must not reuse the original's remembered picture.
        let tl = self.pages.get(page_idx).is_some_and(|p| p.url.contains("/.tl/"));
        format_page_key(self.manga.source_id, ch_url, page_idx, tl)
    }

    pub fn wants_page_key(&self, key: &str) -> bool {
        self.requested_pages.contains(key)
            || self.next_chapter.as_ref().is_some_and(|n| n.requested_pages.contains(key))
    }

    /// All currently visible (and immediately adjacent webtoon) page keys that `PagePass` must
    /// keep protected from LRU eviction so DualPage spreads and Webtoon strips never lose a slot.
    pub fn protected_page_keys(&self, dual_active: bool) -> Vec<String> {
        let mut out = Vec::with_capacity(6);
        if self.pages.is_empty() {
            return out;
        }
        let cur = self.current_page.min(self.pages.len() - 1);
        match self.mode {
            ReaderMode::Webtoon => {
                let lo = cur.saturating_sub(1);
                let hi = (cur + 2).min(self.pages.len() - 1);
                for idx in lo..=hi {
                    out.push(self.page_key(idx));
                }
                if let Some(next) = self.next_chapter.as_ref().filter(|n| !n.pages.is_empty()) {
                    let n_idx = next.visible_page.min(next.pages.len() - 1);
                    out.push(next.page_key(self.manga.source_id, n_idx));
                }
            }
            _ => {
                out.push(self.page_key(cur));
                if dual_active && cur + 1 < self.pages.len() {
                    out.push(self.page_key(cur + 1));
                }
            }
        }
        out
    }

    /// Reading-direction priority order for `PagePass` eviction/admission (index 0 = highest).
    pub fn priority_page_keys(&self, dual_active: bool) -> Vec<String> {
        let mut out = Vec::with_capacity(11);
        if self.pages.is_empty() {
            return out;
        }
        let cur = self.current_page.min(self.pages.len() - 1);
        let len = self.pages.len();
        let offsets: &[isize] = if dual_active && self.mode != ReaderMode::Webtoon {
            &[0, 1, 2, 3, -2, -1, 4, 5]
        } else {
            &[0, 1, 2, -1, 3, 4, -2]
        };
        for &off in offsets {
            let Some(idx) = cur.checked_add_signed(off) else { continue };
            if idx < len {
                out.push(self.page_key(idx));
            }
        }
        if self.mode == ReaderMode::Webtoon
            && let Some(next) = self.next_chapter.as_ref().filter(|n| !n.pages.is_empty())
        {
            let vis = next.visible_page.min(next.pages.len() - 1);
            let hi = (vis + 2).min(next.pages.len() - 1);
            for n in vis..=hi {
                out.push(next.page_key(self.manga.source_id, n));
            }
        }
        out
    }

    pub fn record_page_size(&mut self, key: &str, idx: usize, w: u32, h: u32) {
        if self.pages.get(idx).is_some() && self.page_key(idx) == key {
            self.page_sizes.insert(idx, (w, h));
        } else if let Some(next) = self.next_chapter.as_mut() {
            let sid = self.manga.source_id;
            if next.pages.get(idx).is_some() && next.page_key(sid, idx) == key {
                next.page_sizes.insert(idx, (w, h));
            }
        }
    }

    pub fn should_promote_webtoon_next(&self) -> bool {
        let Some(start_y) = self.next_strip_start_y else { return false };
        let ready = self.next_chapter.as_ref().is_some_and(|n| !n.loading && n.error.is_none() && !n.pages.is_empty());
        self.mode == ReaderMode::Webtoon && ready && self.strip_scroll + 0.5 >= start_y
    }
}

/// What the reader shows when a chapter's pages never came.
#[derive(Debug, Clone, PartialEq)]
pub struct ChapterFailure {
    pub title: &'static str,
    pub detail: String,
    pub retry: bool,
}

/// A site's failure to hand over a chapter, in plain words: a network fault says what to do
/// about it and never shows a server's address; anything else keeps the site's own short answer.
pub fn chapter_failure_words(error: &str) -> String {
    let e = error.trim();
    let low = e.to_lowercase();
    if ui_site_error::is_unreachable(&low) {
        return "Couldn't reach this site. Check your connection, then try again.".into();
    }
    if let Some(rest) = e.strip_prefix("Failed to ") {
        return format!("Couldn't {rest}");
    }
    if e.is_empty() {
        return "No pages came back for it.".into();
    }
    format!("The site answered: {e}")
}

impl AppState {
    pub fn open_reader(&mut self, manga: MangaItem, chapters: Vec<ChapterItem>, chapter_idx: usize) {
        if manga.kind == 1 {
            self.open_player(manga, chapters, chapter_idx);
            return;
        }
        if manga.kind == 2 {
            self.open_novel_reader(manga, chapters, chapter_idx);
            return;
        }
        let Some(ch) = chapters.get(chapter_idx) else { return };
        self.close_jump_list();
        // A mode picked for this manga wins; otherwise detect webtoons if allowed.
        let auto = manga.reader_mode.is_none() && self.settings.auto_webtoon;
        let mode = match manga.reader_mode.as_deref() {
            Some(m) => ReaderMode::from_str(m),
            None if auto && webtoon_by_tags_or_source(&manga.genre, &self.source_display_name(manga.source_id)) => {
                ReaderMode::Webtoon
            }
            None => self.settings.default_reader_mode,
        };
        let finished = ch.read || (ch.total_pages > 0 && ch.last_page_read >= ch.total_pages - 1);
        let start_page = if finished { 0 } else { ch.last_page_read.max(0) as usize };
        let source_id = manga.source_id;
        let ch_url = ch.url.clone();
        let dl_path = ch.downloaded_path.clone();
        let from_download = self.read_from_download(ch.id, &dl_path);
        self.usage_tracker.start_reader_session(
            ui_player::wall_ms(),
            manga.id,
            ch.id,
            start_page,
            manga.is_private,
            self.settings.incognito_mode,
        );
        self.reader = Some(ReaderState {
            manga,
            chapters,
            chapter_idx,
            pages: Vec::new(),
            current_page: start_page,
            open_at_end: false,
            mode,
            hud_visible: false,
            hud_until: None,
            hud_over: false,
            hint: !self.settings.reader_hint_seen,
            loading_pages: true,
            page_list_since: Some(self.clock_ms),
            error: None,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            page_drag_x: 0.0,
            strip_scroll: 0.0,
            strip_max_scroll: 0.0,
            strip_vel: 0.0,
            page_sizes: HashMap::new(),
            requested_pages: HashSet::new(),
            page_pending: HashMap::new(),
            page_retry_at: HashMap::new(),
            page_attempts: HashMap::new(),
            page_reload_after: HashMap::new(),
            page_progress: HashMap::new(),
            page_errors: HashMap::new(),
            auto_webtoon: auto && mode != ReaderMode::Webtoon,
            strip_anchor: None,
            end_card: false,
            next_chapter: None,
            strip_chapter_end_y: 0.0,
            next_strip_start_y: None,
            strip_pull_top: 0.0,
            pending_finished_chapters: Vec::new(),
            pending_progress_save: false,
        });
        self.push_screen(Screen::Reader);
        if self.settings.keep_screen_on {
            self.cmds.push(AppCmd::SetKeepScreenOn(true));
        }
        self.cmds.push(AppCmd::CancelReaderPages);
        if from_download {
            let cmd = self.downloaded_pages_cmd(source_id, ch_url, dl_path);
            self.cmds.push(cmd);
        } else {
            self.cmds.push(AppCmd::FetchPageList { source_id, chapter_url: ch_url });
        }
    }

    /// The open chapter's pages were sharpened when it downloaded: no need to upscale them.
    pub fn reader_chapter_presharpened(&self) -> bool {
        self.reader
            .as_ref()
            .and_then(|r| r.chapter())
            .is_some_and(|c| !c.downloaded_path.is_empty() && crate::sharpen::is_sharpened(std::path::Path::new(&c.downloaded_path)))
    }

    /// Read a chapter from its download, unless it is missing or still being sharpened.
    pub(super) fn read_from_download(&self, chapter_id: i64, dl_path: &str) -> bool {
        !dl_path.is_empty() && std::path::Path::new(dl_path).is_dir() && !self.sharpening_chapters.contains(&chapter_id)
    }

    pub fn on_page_list_loaded(
        &mut self,
        source_id: i64,
        chapter_url: &str,
        pages: Vec<PageInfo>,
        error: Option<String>,
        now_ms: i64,
        db: &MangaDb,
    ) {
        let dual_when_loaded = self.reader.as_ref().is_some_and(|r| {
            r.mode != ReaderMode::Webtoon
                && (r.mode == ReaderMode::DualPage || (self.settings.auto_dual_page && self.is_unfolded_wide()))
        });
        let Some(r) = self.reader.as_mut() else { return };
        if r.manga.source_id != source_id {
            return;
        }
        let is_current = r.chapter().map(|c| c.url.as_str()) == Some(chapter_url);
        let is_next = !is_current && r.next_chapter.as_ref().is_some_and(|n| n.chapter_url == chapter_url);
        if !is_current && !is_next {
            return;
        }
        if is_next {
            let site_err = error.as_ref().map(|e| self.site_error(source_id, e.clone()));
            let Some(r) = self.reader.as_mut() else { return };
            let Some(next) = r.next_chapter.as_mut().filter(|n| n.chapter_url == chapter_url) else { return };
            next.loading = false;
            next.page_list_since = None;
            next.pages = pages;
            next.raw_error = error;
            next.error = site_err;
            next.requested_pages.clear();
            next.page_pending.clear();
            next.page_retry_at.clear();
            next.page_attempts.clear();
            next.page_reload_after.clear();
            next.page_sizes.clear();
            next.page_progress.clear();
            next.page_errors.clear();
            next.visible_page = 0;
            self.queue_next_chapter_preloads();
            return;
        }
        if let Some(raw) = error.as_deref() {
            if self.capture_browser_check(raw, AppCmd::FetchPageList { source_id, chapter_url: chapter_url.into() }) { return; }
        }
        let Some(r) = self.reader.as_mut() else { return };
        r.loading_pages = false;
        r.page_list_since = None;
        r.pages = pages;
        let error = error.map(|e| self.site_error(source_id, e));
        let Some(r) = self.reader.as_mut() else { return };
        r.error = error;
        if !r.pages.is_empty() {
            if r.open_at_end {
                r.open_at_end = false;
                let last = r.pages.len() - 1;
                r.current_page = if dual_when_loaded { last & !1 } else { last };
            } else if r.current_page >= r.pages.len()
                || r.chapter().is_some_and(|c| c.read)
                || (r.pages.len() > 1 && r.current_page >= r.pages.len() - 1)
            {
                r.current_page = 0;
            }
        } else {
            r.open_at_end = false;
        }
        r.requested_pages.clear();
        r.page_pending.clear();
        r.page_retry_at.clear();
        r.page_attempts.clear();
        r.page_reload_after.clear();
        r.page_sizes.clear();
        r.page_progress.clear();
        r.page_errors.clear();
        r.next_chapter = None;
        r.strip_chapter_end_y = 0.0;
        r.next_strip_start_y = None;
        r.strip_pull_top = 0.0;
        r.strip_anchor = (r.mode == ReaderMode::Webtoon && r.current_page > 0).then_some(r.current_page);
        self.save_reader_progress(now_ms, db);
        self.queue_reader_preloads();
    }

    pub(crate) fn ensure_webtoon_next_chapter(&mut self) {
        let cmd = {
            let Some(r) = self.reader.as_mut() else { return };
            if r.mode != ReaderMode::Webtoon || r.pages.is_empty() {
                return;
            }
            let Some(next_idx) = r.chapter_idx.checked_sub(1) else {
                r.next_chapter = None;
                return;
            };
            if r.next_chapter.as_ref().is_some_and(|n| n.chapter_idx == next_idx) {
                return;
            }
            let near_end = r.current_page + 6 >= r.pages.len()
                || (r.strip_chapter_end_y > 0.0 && r.strip_scroll + self.height * 2.5 >= r.strip_chapter_end_y);
            if !near_end {
                return;
            }
            let ch = &r.chapters[next_idx];
            let next_url = ch.url.clone();
            let dl_path = ch.downloaded_path.clone();
            let next_id = ch.id;
            let source_id = r.manga.source_id;
            r.next_chapter = Some(NextStripChapter {
                chapter_idx: next_idx,
                chapter_url: next_url.clone(),
                loading: true,
                page_list_since: Some(self.clock_ms),
                ..Default::default()
            });
            if self.read_from_download(next_id, &dl_path) {
                self.downloaded_pages_cmd(source_id, next_url, dl_path)
            } else {
                AppCmd::FetchPageList { source_id, chapter_url: next_url }
            }
        };
        self.cmds.push(cmd);
    }

    pub(crate) fn retry_webtoon_next_chapter(&mut self) {
        let cmd = {
            let Some(r) = self.reader.as_mut() else { return };
            let Some(next_idx) = r.chapter_idx.checked_sub(1) else { return };
            let ch = &r.chapters[next_idx];
            let next_url = ch.url.clone();
            let dl_path = ch.downloaded_path.clone();
            let next_id = ch.id;
            let source_id = r.manga.source_id;
            if let Some(raw) = r.next_chapter.as_ref().and_then(|n| n.raw_error.clone()) {
                let cmd = AppCmd::FetchPageList { source_id, chapter_url: next_url.clone() };
                if self.capture_browser_check(&raw, cmd) {
                    return;
                }
            }
            let Some(r) = self.reader.as_mut() else { return };
            r.next_chapter = Some(NextStripChapter {
                chapter_idx: next_idx,
                chapter_url: next_url.clone(),
                loading: true,
                page_list_since: Some(self.clock_ms),
                ..Default::default()
            });
            if self.read_from_download(next_id, &dl_path) {
                self.downloaded_pages_cmd(source_id, next_url, dl_path)
            } else {
                AppCmd::FetchPageList { source_id, chapter_url: next_url }
            }
        };
        self.cmds.push(cmd);
    }

    pub fn queue_next_chapter_preloads(&mut self) {
        let Some(r) = self.reader.as_mut() else { return };
        if r.mode != ReaderMode::Webtoon {
            return;
        }
        let source_id = r.manga.source_id;
        let near_boundary = r.current_page + 4 >= r.pages.len()
            || (r.strip_chapter_end_y > 0.0 && r.strip_scroll + self.height * 2.0 >= r.strip_chapter_end_y);
        let Some(next) = r.next_chapter.as_mut() else { return };
        if next.loading || next.error.is_some() || next.pages.is_empty() {
            return;
        }
        let cur = next.visible_page.min(next.pages.len() - 1);
        let lo = if near_boundary { cur.saturating_sub(2) } else { 0 };
        let hi = if near_boundary { (cur + 5).min(next.pages.len() - 1) } else { 2.min(next.pages.len() - 1) };
        let mut to_fetch = Vec::new();
        for idx in std::iter::once(cur).chain(lo..=hi).filter(|idx| *idx < next.pages.len()) {
            let key = next.page_key(source_id, idx);
            if !next.page_errors.contains_key(&idx) && !next.page_retry_at.contains_key(&idx) && next.requested_pages.insert(key.clone()) {
                next.page_pending.insert(idx, self.clock_ms);
                *next.page_attempts.entry(idx).or_default() += 1;
                let p = &next.pages[idx];
                to_fetch.push(AppCmd::FetchPageImage {
                    source_id,
                    page_key: key,
                    page_index: idx as i32,
                    page_url: p.url.clone(),
                    image_url: p.image_url.clone(),
                });
            }
        }
        self.cmds.extend(to_fetch);
    }

    pub(crate) fn maybe_promote_webtoon_next_chapter(&mut self) -> bool {
        let Some(r) = self.reader.as_mut() else { return false };
        if !r.should_promote_webtoon_next() {
            return false;
        }
        let start_y = r.next_strip_start_y.unwrap_or(0.0);
        let Some(next) = r.next_chapter.take() else { return false };
        let finished_idx = r.chapter_idx;
        let finished_len = r.pages.len();
        if let Some(ch) = r.chapters.get_mut(finished_idx) {
            ch.last_page_read = (finished_len as i32 - 1).max(0);
            if finished_len > 0 {
                ch.total_pages = finished_len as i32;
            }
        }
        r.pending_finished_chapters.push(finished_idx);
        r.pending_progress_save = true;

        r.chapter_idx = next.chapter_idx;
        r.current_page = next.visible_page.min(next.pages.len().saturating_sub(1));
        r.end_card = false;
        r.open_at_end = false;
        r.pages = next.pages;
        r.page_sizes = next.page_sizes;
        r.requested_pages = next.requested_pages;
        r.page_pending = next.page_pending;
        r.page_retry_at = next.page_retry_at;
        r.page_attempts = next.page_attempts;
        r.page_reload_after = next.page_reload_after;
        r.page_progress = next.page_progress;
        r.page_errors = next.page_errors;
        r.strip_scroll = (r.strip_scroll - start_y).max(0.0);
        r.strip_max_scroll = (r.strip_max_scroll - start_y).max(0.0);
        r.strip_chapter_end_y = 0.0;
        r.next_strip_start_y = None;
        r.strip_anchor = None;
        r.loading_pages = false;
        r.page_list_since = None;
        r.error = None;
        let next_name = r.chapters.get(r.chapter_idx).map(|c| c.name.clone()).unwrap_or_default();
        self.toast(next_name);
        self.queue_reader_preloads();
        true
    }

    pub fn queue_reader_preloads(&mut self) {
        let dual_active = self.is_dual_page_active();
        let Some(r) = self.reader.as_mut() else { return };
        if r.pages.is_empty() {
            return;
        }
        let cur = r.current_page.min(r.pages.len() - 1);
        let len = r.pages.len();
        // Reading-direction priority: current page first, immediate forward spread/strip next,
        // then previous page, then deeper forward lookahead, then remaining backward cache.
        let offsets: &[isize] = if dual_active && r.mode != ReaderMode::Webtoon {
            &[0, 1, 2, 3, -2, -1, 4, 5]
        } else {
            &[0, 1, 2, -1, 3, 4, -2]
        };
        let source_id = r.manga.source_id;
        let mut to_fetch = Vec::new();
        for &off in offsets {
            let Some(idx) = cur.checked_add_signed(off) else { continue };
            if idx >= len {
                continue;
            }
            let key = r.page_key(idx);
            if !r.page_errors.contains_key(&idx)
                && !r.page_retry_at.contains_key(&idx)
                && !r.requested_pages.contains(&key)
            {
                r.requested_pages.insert(key.clone());
                r.page_pending.insert(idx, self.clock_ms);
                *r.page_attempts.entry(idx).or_default() += 1;
                let p = &r.pages[idx];
                to_fetch.push(AppCmd::FetchPageImage {
                    source_id,
                    page_key: key,
                    page_index: idx as i32,
                    page_url: p.url.clone(),
                    image_url: p.image_url.clone(),
                });
            }
        }
        self.cmds.extend(to_fetch);
        self.ensure_webtoon_next_chapter();
        self.queue_next_chapter_preloads();
    }

    /// One-shot navigation warm-up: if immediate forward lookahead pages were previously fetched
    /// but evicted from the bounded picture cache, re-queue them once upon arriving on a new page.
    /// Never called in a stationary loop so idle frames and rate-limited `reconcile_reader_pictures`
    /// behavior remain untouched.
    pub fn warm_reader_next_pages(&mut self, mut has: impl FnMut(&str) -> bool) {
        let dual_active = self.is_dual_page_active();
        let Some(r) = self.reader.as_mut() else { return };
        if r.pages.is_empty() {
            return;
        }
        let len = r.pages.len();
        let cur = r.current_page.min(len - 1);
        let range = match r.mode {
            ReaderMode::Webtoon => (cur + 1)..=(cur + 3).min(len - 1),
            _ if dual_active => (cur + 2)..=(cur + 3).min(len - 1),
            _ => (cur + 1)..=(cur + 2).min(len - 1),
        };
        let mut any = false;
        for idx in range {
            if idx >= len {
                continue;
            }
            if !r.page_pending.contains_key(&idx)
                && !r.page_errors.contains_key(&idx)
                && !r.page_retry_at.contains_key(&idx)
                && r.page_reload_after.get(&idx).is_none_or(|at| self.clock_ms >= *at)
            {
                let key = r.page_key(idx);
                if r.requested_pages.contains(&key) && !has(&key) {
                    r.requested_pages.remove(&key);
                    r.page_reload_after.insert(idx, self.clock_ms.saturating_add(PAGE_PICTURE_RELOAD_INTERVAL_MS));
                    any = true;
                }
            }
        }
        if any {
            self.queue_reader_preloads();
        }
    }

    /// Cancels in-flight page requests (e.g. after a large scrubber jump) while keeping already
    /// decoded pages intact so the new reading position loads immediately without waiting behind
    /// stale pages.
    pub(crate) fn cancel_pending_reader_pages(&mut self) {
        let Some(r) = self.reader.as_mut() else { return };
        if r.page_pending.is_empty() {
            return;
        }
        let pending: Vec<usize> = r.page_pending.keys().copied().collect();
        for idx in pending {
            r.page_pending.remove(&idx);
            r.page_progress.remove(&idx);
            r.page_retry_at.remove(&idx);
            let key = r.page_key(idx);
            r.requested_pages.remove(&key);
        }
        self.cmds.push(AppCmd::CancelReaderPages);
    }

    /// Reconcile remembered successes with the renderer's bounded picture cache.
    pub fn reconcile_reader_pictures(&mut self, mut has: impl FnMut(&str) -> bool) {
        let dual_active = self.is_dual_page_active();
        let Some(r) = self.reader.as_mut() else { return };
        if !r.pages.is_empty() {
            let cur = r.current_page.min(r.pages.len() - 1);
            let indices: Vec<usize> = match r.mode {
                ReaderMode::Webtoon => (cur.saturating_sub(1)..=(cur + 2).min(r.pages.len() - 1)).collect(),
                _ if dual_active && cur + 1 < r.pages.len() => vec![cur, cur + 1],
                _ => vec![cur],
            };
            for idx in indices {
                if !r.page_pending.contains_key(&idx)
                    && !r.page_errors.contains_key(&idx)
                    && r.page_reload_after.get(&idx).is_none_or(|at| self.clock_ms >= *at)
                {
                    let key = r.page_key(idx);
                    if r.requested_pages.contains(&key) && !has(&key) {
                        r.requested_pages.remove(&key);
                        r.page_reload_after.insert(idx, self.clock_ms.saturating_add(PAGE_PICTURE_RELOAD_INTERVAL_MS));
                    }
                }
            }
        }
        if r.mode == ReaderMode::Webtoon {
            let sid = r.manga.source_id;
            if let Some(next) = r.next_chapter.as_mut().filter(|n| !n.pages.is_empty()) {
                let n_idx = next.visible_page.min(next.pages.len() - 1);
                if !next.page_pending.contains_key(&n_idx)
                    && next.page_reload_after.get(&n_idx).is_none_or(|at| self.clock_ms >= *at)
                {
                    let key = next.page_key(sid, n_idx);
                    if next.requested_pages.contains(&key) && !has(&key) {
                        next.requested_pages.remove(&key);
                        next.page_reload_after.insert(n_idx, self.clock_ms.saturating_add(PAGE_PICTURE_RELOAD_INTERVAL_MS));
                    }
                }
            }
        }
        self.queue_reader_preloads();
    }

    pub(super) fn reader_page_watch(&mut self, now: u64) -> bool {
        let Some(r) = self.reader.as_mut() else { return false };
        if r.loading_pages && r.page_list_since.is_some_and(|at| now.saturating_sub(at) >= PAGE_REQUEST_TIMEOUT_MS) {
            r.loading_pages = false;
            r.page_list_since = None;
            r.error = Some("The chapter took too long to load".into());
            return true;
        }
        let mut changed = false;
        if let Some(next) = r.next_chapter.as_mut()
            && next.loading
            && next.page_list_since.is_some_and(|at| now.saturating_sub(at) >= PAGE_REQUEST_TIMEOUT_MS)
        {
            next.loading = false;
            next.page_list_since = None;
            next.error = Some("The chapter took too long to load".into());
            changed = true;
        }
        let mut expired: Vec<_> = r.page_pending.iter()
            .filter(|(_, since)| now.saturating_sub(**since) >= PAGE_REQUEST_TIMEOUT_MS)
            .map(|(idx, _)| (*idx, r.page_key(*idx))).collect();
        if let Some(next) = r.next_chapter.as_ref() {
            let sid = r.manga.source_id;
            expired.extend(
                next.page_pending.iter()
                    .filter(|(_, since)| now.saturating_sub(**since) >= PAGE_REQUEST_TIMEOUT_MS)
                    .map(|(idx, _)| (*idx, next.page_key(sid, *idx))),
            );
        }
        changed |= !expired.is_empty();
        let reloads = r.page_reload_after.len();
        r.page_reload_after.retain(|_, at| now < *at);
        changed |= reloads != r.page_reload_after.len();
        if let Some(next) = r.next_chapter.as_mut() {
            let n_reloads = next.page_reload_after.len();
            next.page_reload_after.retain(|_, at| now < *at);
            changed |= n_reloads != next.page_reload_after.len();
        }
        for (idx, key) in expired {
            self.page_failed_outcome(&key, idx as i32, "The page took too long to load".into(), "timeout", now);
        }
        let Some(r) = self.reader.as_mut() else { return changed };
        let ready: Vec<_> = r.page_retry_at.iter().filter(|(_, at)| now >= **at).map(|(idx, _)| *idx).collect();
        for idx in ready {
            r.page_retry_at.remove(&idx);
            // Keep the budget across automatic retries; only the Retry action resets it.
            r.page_errors.remove(&idx);
            changed = true;
        }
        if let Some(next) = r.next_chapter.as_mut() {
            let n_ready: Vec<_> = next.page_retry_at.iter().filter(|(_, at)| now >= **at).map(|(idx, _)| *idx).collect();
            for idx in n_ready {
                next.page_retry_at.remove(&idx);
                next.page_errors.remove(&idx);
                changed = true;
            }
        }
        if changed { self.queue_reader_preloads(); }
        changed
    }

    /// Which chapter inside the open reader owns `(page_key, page_index)`:
    /// `Ok(idx)` for current chapter, `Err(idx)` for preloaded `next_chapter`.
    fn reader_target_for(&self, page_key: &str, page_index: i32) -> Option<Result<usize, usize>> {
        let r = self.reader.as_ref()?;
        let idx = usize::try_from(page_index).ok()?;
        if idx < r.pages.len() && r.page_key(idx) == page_key {
            return Some(Ok(idx));
        }
        let next = r.next_chapter.as_ref()?;
        if idx < next.pages.len() && next.page_key(r.manga.source_id, idx) == page_key {
            return Some(Err(idx));
        }
        None
    }

    /// A page's size is known. Records it, and while watching for a webtoon,
    /// switches to webtoon mode (and remembers it for the manga) when the
    /// pages turn out to be long strips. Gives up after six pages.
    pub fn on_page_size(&mut self, page_key: &str, page_index: i32, w: u32, h: u32, db: &MangaDb) {
        if self.screen == Screen::NovelReader {
            let _ = self.on_novel_image_size(page_key, w, h);
            return;
        }
        let Some(target) = self.reader_target_for(page_key, page_index) else { return };
        let Some(r) = self.reader.as_mut() else { return };
        let idx = match target {
            Ok(idx) => {
                r.page_sizes.insert(idx, (w, h));
                idx
            }
            Err(idx) => {
                if let Some(next) = r.next_chapter.as_mut() {
                    next.page_sizes.insert(idx, (w, h));
                }
                return;
            }
        };
        let _ = idx;
        if !r.auto_webtoon || r.mode == ReaderMode::Webtoon {
            return;
        }
        if pages_look_like_webtoon(&r.page_sizes) {
            r.auto_webtoon = false;
            r.mode = ReaderMode::Webtoon;
            r.zoom = 1.0;
            r.pan_x = 0.0;
            r.pan_y = 0.0;
            r.page_drag_x = 0.0;
            r.strip_scroll = 0.0;
            r.strip_anchor = (r.current_page > 0).then_some(r.current_page);
            let id = r.manga.id;
            let _ = db.set_manga_reader_mode(id, Some(ReaderMode::Webtoon));
            self.toast(self.tr("Webtoon mode"));
            self.queue_reader_preloads();
        } else if r.page_sizes.len() >= 6 {
            r.auto_webtoon = false;
        }
    }

    pub fn on_page_progress(&mut self, page_key: &str, page_index: i32, percent: i32) {
        let Some(target) = self.reader_target_for(page_key, page_index) else { return };
        let Some(r) = self.reader.as_mut() else { return };
        let pct = percent.clamp(0, 100) as u8;
        match target {
            Ok(idx) => { r.page_progress.insert(idx, pct); }
            Err(idx) => if let Some(next) = r.next_chapter.as_mut() { next.page_progress.insert(idx, pct); }
        }
    }

    /// The page arrived (or was handed to the screen): no more progress to show.
    pub fn on_page_arrived(&mut self, page_key: &str, page_index: i32) {
        log::info!("page {page_index} success");
        let Some(target) = self.reader_target_for(page_key, page_index) else { return };
        let Some(r) = self.reader.as_mut() else { return };
        match target {
            Ok(idx) => {
                r.page_progress.remove(&idx);
                r.page_errors.remove(&idx);
                r.page_pending.remove(&idx);
                r.page_retry_at.remove(&idx);
                r.page_attempts.remove(&idx);
            }
            Err(idx) => if let Some(next) = r.next_chapter.as_mut() {
                next.page_progress.remove(&idx);
                next.page_errors.remove(&idx);
                next.page_pending.remove(&idx);
                next.page_retry_at.remove(&idx);
                next.page_attempts.remove(&idx);
            }
        }
    }

    pub fn on_page_failed(&mut self, page_key: &str, page_index: i32, error: String) {
        if self.screen == Screen::NovelReader {
            let _ = self.on_novel_image_failed(page_key);
            return;
        }
        self.page_failed_outcome(page_key, page_index, error, "failure", self.clock_ms);
    }

    fn page_failed_outcome(&mut self, page_key: &str, page_index: i32, error: String, kind: &str, now: u64) {
        log::info!("page {page_index} {kind}");
        let Some(target) = self.reader_target_for(page_key, page_index) else { return };
        match target {
            Ok(idx) => {
                if let Some(r) = self.reader.as_mut() {
                    // A delayed failure must not replace a picture that has already arrived.
                    if !r.page_pending.contains_key(&idx) && r.requested_pages.contains(page_key) { return; }
                    if let Some(page) = r.pages.get(idx) {
                        let retry = AppCmd::FetchPageImage { source_id: r.manga.source_id, page_key: page_key.into(), page_index, page_url: page.url.clone(), image_url: page.image_url.clone() };
                        if self.capture_browser_check(&error, retry) { return; }
                    }
                }
                if let Some(r) = self.reader.as_mut() {
                    r.page_progress.remove(&idx);
                    r.requested_pages.remove(page_key);
                    r.page_pending.remove(&idx);
                    let attempts = r.page_attempts.get(&idx).copied().unwrap_or(1);
                    if attempts < PAGE_MAX_ATTEMPTS {
                        r.page_retry_at.insert(idx, now.saturating_add(1_000 << attempts));
                    } else {
                        r.page_errors.insert(idx, if error.is_empty() { "Couldn't load this page".into() } else { error });
                    }
                }
            }
            Err(idx) => {
                if let Some(next) = self.reader.as_mut().and_then(|r| r.next_chapter.as_mut()) {
                    if !next.page_pending.contains_key(&idx) && next.requested_pages.contains(page_key) { return; }
                    next.page_progress.remove(&idx);
                    next.requested_pages.remove(page_key);
                    next.page_pending.remove(&idx);
                    let attempts = next.page_attempts.get(&idx).copied().unwrap_or(1);
                    if attempts < PAGE_MAX_ATTEMPTS {
                        next.page_retry_at.insert(idx, now.saturating_add(1_000 << attempts));
                    } else {
                        next.page_errors.insert(idx, if error.is_empty() { "Couldn't load this page".into() } else { error });
                    }
                }
            }
        }
    }

    /// Retry button on a failed page.
    pub fn retry_reader_page(&mut self, idx: usize) {
        let Some(r) = self.reader.as_mut() else { return };
        if idx >= r.pages.len() {
            return;
        }
        r.page_errors.remove(&idx);
        r.page_retry_at.remove(&idx);
        r.page_attempts.insert(idx, 1);
        r.page_pending.insert(idx, self.clock_ms);
        let key = r.page_key(idx);
        r.requested_pages.insert(key.clone());
        let p = &r.pages[idx];
        let cmd = AppCmd::FetchPageImage {
            source_id: r.manga.source_id,
            page_key: key,
            page_index: idx as i32,
            page_url: p.url.clone(),
            image_url: p.image_url.clone(),
        };
        self.cmds.push(cmd);
    }

    /// A chapter whose page list never came: what the reader says in place of the pages.
    /// The words are plain (no server address), and Retry is offered only where asking again
    /// can help.
    pub fn reader_chapter_failure(&self) -> Option<ChapterFailure> {
        let r = self.reader.as_ref()?;
        if r.loading_pages || !r.pages.is_empty() {
            return None;
        }
        // No pages and no reason given (a download whose folder is gone, a site that answers
        // with nothing) is a failure too: the reader never sits on a blank screen.
        let err = r.error.as_deref().unwrap_or("");
        let installed = self.has_installed_source(r.manga.source_id);
        Some(ChapterFailure {
            title: "Couldn't load this chapter",
            detail: if installed || err.is_empty() { chapter_failure_words(err) } else { err.to_string() },
            retry: installed,
        })
    }

    /// Retry on a chapter that would not load: ask for its pages again, spinner back.
    pub fn retry_reader_chapter(&mut self) {
        let Some(r) = self.reader.as_ref() else { return };
        let Some(ch) = r.chapter() else { return };
        let (source_id, url, id, dl_path) = (r.manga.source_id, ch.url.clone(), ch.id, ch.downloaded_path.clone());
        let cmd = if self.read_from_download(id, &dl_path) {
            self.downloaded_pages_cmd(source_id, url, dl_path)
        } else {
            AppCmd::FetchPageList { source_id, chapter_url: url }
        };
        if let Some(r) = self.reader.as_mut() {
            r.error = None;
            r.loading_pages = true;
            r.page_list_since = Some(self.clock_ms);
        }
        self.cmds.push(cmd);
    }

    /// Where the Retry button on a failed page sits, centred on the screen.
    pub fn reader_retry_rect(&self) -> Rect {
        let d = self.density;
        let (w, h) = (140.0 * d, 48.0 * d);
        Rect::new((self.width - w) * 0.5, self.height * 0.5 + 48.0 * d, w, h)
    }

    pub fn save_reader_progress(&mut self, now_ms: i64, db: &MangaDb) {
        self.flush_reader_progress_internal(true, now_ms, db);
    }

    pub fn needs_reader_progress_flush(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| r.pending_progress_save || !r.pending_finished_chapters.is_empty())
    }

    pub fn flush_reader_progress(&mut self, now_ms: i64, db: &MangaDb) {
        if self.needs_reader_progress_flush() {
            self.flush_reader_progress_internal(false, now_ms, db);
        }
    }

    fn flush_reader_progress_internal(&mut self, save_current_always: bool, now_ms: i64, db: &MangaDb) {
        let tracking = self.tracking_on();
        let (finished_list, save_cur) = {
            let Some(r) = self.reader.as_mut() else { return };
            if self.settings.incognito_mode && !r.manga.is_private {
                r.pending_finished_chapters.clear();
                r.pending_progress_save = false;
                return;
            }
            let fin = std::mem::take(&mut r.pending_finished_chapters);
            let cur = std::mem::take(&mut r.pending_progress_save) || save_current_always;
            (fin, cur)
        };
        let record_history = {
            let Some(r) = self.reader.as_ref() else { return };
            !r.manga.is_private && !self.settings.incognito_mode
        };
        let mut tracked: Vec<(MangaItem, f32)> = Vec::new();
        let mut read_ids: Vec<i64> = Vec::new();
        let mut newly_completed: Vec<(i64, i64)> = Vec::new();
        let reader_is_private = self.reader.as_ref().is_some_and(|r| r.manga.is_private);
        let dual_active = self.is_dual_page_active();
        if let Some(r) = self.reader.as_mut() {
            for idx in finished_list {
                if let Some(ch) = r.chapters.get_mut(idx) {
                    let total = ch.total_pages.max(1);
                    let cur = (total - 1).max(0);
                    ch.last_page_read = cur;
                    if !ch.read {
                        newly_completed.push((r.manga.id, ch.id));
                        if tracking {
                            tracked.push((r.manga.clone(), Self::tracking_number(ch)));
                        }
                    }
                    ch.read = true;
                    read_ids.push(ch.id);
                    let _ = db.update_chapter_progress(ch.id, r.manga.id, cur, total, true, now_ms, record_history);
                }
            }
            if save_cur {
                let total = r.pages.len() as i32;
                let cur = r.current_page as i32;
                let reached = if total <= 0 {
                    cur
                } else if r.end_card {
                    total - 1
                } else if dual_active {
                    (cur + 1).min(total - 1)
                } else {
                    cur
                };
                let mark_read = total > 0 && reached >= total - 1;
                let saved_page = if mark_read { (total - 1).max(0) } else { cur };
                if let Some(ch) = r.chapters.get_mut(r.chapter_idx) {
                    ch.last_page_read = saved_page;
                    if total > 0 {
                        ch.total_pages = total;
                    }
                    if mark_read {
                        // Tracking hears of a chapter only when it turns from unread to read.
                        if !ch.read {
                            newly_completed.push((r.manga.id, ch.id));
                            if tracking {
                                tracked.push((r.manga.clone(), Self::tracking_number(ch)));
                            }
                        }
                        ch.read = true;
                        read_ids.push(ch.id);
                    }
                    let _ = db.update_chapter_progress(ch.id, r.manga.id, saved_page, total, mark_read, now_ms, record_history);
                }
            }
        }
        self.note_reader_usage(now_ms, db);
        let incognito = self.settings.incognito_mode;
        let had_newly_completed = !newly_completed.is_empty();
        for (mid, cid) in newly_completed {
            self.usage_tracker.record_unit_completed(now_ms, self.tz_offset_ms, mid, 0, Some(cid), reader_is_private, incognito, db);
        }
        for (m, number) in tracked {
            self.tracking_read(&m, number, db);
        }
        for id in read_ids {
            self.mark_update_rows_read(id);
        }
        if had_newly_completed {
            self.maybe_auto_sync(db);
        }
    }

    /// The Updates rows of chapter `id` turn read at once (the host's own read of the lists, when it
    /// has one, follows later and agrees).
    pub(crate) fn mark_update_rows_read(&mut self, id: i64) {
        let mut any = false;
        for u in self.updates.iter_mut().filter(|u| u.chapter_id == id && !u.read) {
            u.read = true;
            any = true;
        }
        if any {
            self.updates_generation += 1;
        }
    }

    /// Steps the reader page by `delta * (2 if dual else 1)`.
    /// Returns `true` ONLY when `current_page` actually changed within the same chapter
    /// (so swipe animations glide cleanly for page turns, and rubber-band back at chapter/manga boundaries!).
    pub fn reader_step_page(&mut self, delta: isize, now_ms: i64, db: &MangaDb) -> bool {
        let step = if self.is_dual_page_active() { 2 } else { 1 };
        let Some(r) = self.reader.as_mut() else { return false };
        if r.pages.is_empty() {
            return false;
        }
        // On the card between chapters: on to the next chapter, or back to the last page.
        if r.end_card {
            r.end_card = false;
            if delta > 0 {
                self.reader_switch_chapter_at(-1, false, now_ms, db);
                return false;
            }
            return true;
        }
        let cur = r.current_page as isize;
        let next = cur + delta * step;
        if next < 0 {
            if cur > 0 && delta < 0 {
                r.current_page = 0;
                r.zoom = 1.0;
                r.pan_x = 0.0;
                r.pan_y = 0.0;
                self.save_reader_progress(now_ms, db);
                self.queue_reader_preloads();
                return true;
            }
            // Swiping back from page 1 opens the PREVIOUS chapter at its LAST page for continuous reading!
            self.reader_switch_chapter_at(1, true, now_ms, db);
            return false;
        }
        if next >= r.pages.len() as isize {
            // The long strip scrolls on into the next chapter; pages stop at the card first.
            if r.mode == ReaderMode::Webtoon {
                self.reader_switch_chapter_at(-1, false, now_ms, db);
                return false;
            }
            r.end_card = true;
            r.zoom = 1.0;
            r.pan_x = 0.0;
            r.pan_y = 0.0;
            self.save_reader_progress(now_ms, db);
            return true;
        }
        r.current_page = next as usize;
        r.zoom = 1.0;
        r.pan_x = 0.0;
        r.pan_y = 0.0;
        self.save_reader_progress(now_ms, db);
        self.queue_reader_preloads();
        true
    }

    pub fn reader_switch_chapter(&mut self, delta_idx: isize, now_ms: i64, db: &MangaDb) {
        self.reader_switch_chapter_at(delta_idx, false, now_ms, db);
    }

    pub fn reader_switch_chapter_at(&mut self, delta_idx: isize, open_at_end: bool, now_ms: i64, db: &MangaDb) {
        let (target_idx, has_outgoing_pages) = {
            let Some(r) = self.reader.as_ref() else { return };
            let target = r.chapter_idx as isize + delta_idx;
            if target < 0 || target >= r.chapters.len() as isize {
                let msg = if delta_idx < 0 {
                    "Last chapter".to_string()
                } else if r.mode.reads_rtl() {
                    let side = if self.desktop { "click" } else { "tap" };
                    format!("This is the first chapter. Pages go right to left: {side} the left side to go forward")
                } else {
                    "First chapter".to_string()
                };
                self.toast(msg);
                return;
            }
            (target as usize, !r.pages.is_empty())
        };
        // Flush the outgoing chapter's progress BEFORE switching `chapter_idx` so we don't drop
        // its last page or clobber the incoming chapter's saved `last_page_read` with 0.
        if has_outgoing_pages || self.needs_reader_progress_flush() {
            self.save_reader_progress(now_ms, db);
        }
        let (source_id, next_url, next_name, dl_path, next_id) = {
            let Some(r) = self.reader.as_mut() else { return };
            r.chapter_idx = target_idx;
            r.current_page = 0;
            r.end_card = false;
            r.open_at_end = open_at_end;
            r.pages.clear();
            r.page_sizes.clear();
            r.requested_pages.clear();
            r.page_pending.clear();
            r.page_retry_at.clear();
            r.page_attempts.clear();
            r.page_reload_after.clear();
            r.zoom = 1.0;
            r.pan_x = 0.0;
            r.pan_y = 0.0;
            r.page_drag_x = 0.0;
            r.strip_scroll = 0.0;
            r.strip_max_scroll = 0.0;
            r.strip_vel = 0.0;
            r.next_chapter = None;
            r.strip_chapter_end_y = 0.0;
            r.next_strip_start_y = None;
            r.strip_pull_top = 0.0;
            r.loading_pages = true;
            r.page_list_since = Some(self.clock_ms);
            r.error = None;
            let ch = &r.chapters[r.chapter_idx];
            (r.manga.source_id, ch.url.clone(), ch.name.clone(), ch.downloaded_path.clone(), ch.id)
        };
        self.toast(next_name);
        self.cmds.push(AppCmd::CancelReaderPages);
        if self.read_from_download(next_id, &dl_path) {
            let cmd = self.downloaded_pages_cmd(source_id, next_url, dl_path);
            self.cmds.push(cmd);
        } else {
            self.cmds.push(AppCmd::FetchPageList { source_id, chapter_url: next_url });
        }
    }

    pub fn toggle_npu_upscale(&mut self, db: &MangaDb) {
        self.settings.npu_upscale = !self.settings.npu_upscale;
        let _ = db.save_settings(&self.settings);
        if let Some(r) = self.reader.as_mut() {
            r.requested_pages.clear();
            r.page_pending.clear();
            r.page_retry_at.clear();
            r.page_attempts.clear();
            r.page_reload_after.clear();
            self.queue_reader_preloads();
        }
        if self.settings.npu_upscale {
            self.toast(self.tr("Sharpening pages while you read"));
        } else {
            self.toast(self.tr("Sharpening off"));
        }
    }

    /// Where the one-time reader guide puts its labels: the tap zones of the page, or one
    /// line for the strip, which scrolls. Empty once the guide has been put away.
    pub fn reader_hint_zones(&self) -> Vec<(Rect, String)> {
        let Some(r) = self.reader.as_ref().filter(|r| r.hint) else { return Vec::new() };
        let (w, h) = (self.width, self.height);
        if r.mode == ReaderMode::Webtoon {
            return vec![(Rect::new(0.0, 0.0, w, h), "Menu".to_string())];
        }
        let (fwd, back) = ("Next page".to_string(), "Previous page".to_string());
        let (left, right) = if r.mode.reads_rtl() { (fwd, back) } else { (back, fwd) };
        vec![
            (Rect::new(0.0, 0.0, w * 0.28, h), left),
            (Rect::new(w * 0.28, 0.0, w * 0.44, h), "Menu".to_string()),
            (Rect::new(w * 0.72, 0.0, w * 0.28, h), right),
        ]
    }

    /// The guide's one state label: how this title reads ("Right to left", "Left to right"...).
    pub fn reader_hint_state(&self) -> &'static str {
        self.reader.as_ref().map_or("", |r| r.mode.label())
    }

    /// Puts the reader guide away for good. True when it was showing.
    pub(crate) fn dismiss_reader_hint(&mut self, db: &MangaDb) -> bool {
        let Some(r) = self.reader.as_mut().filter(|r| r.hint) else { return false };
        r.hint = false;
        self.settings.reader_hint_seen = true;
        let _ = db.save_settings(&self.settings);
        true
    }

    pub(super) fn handle_reader_tap(&mut self, x: f32, y: f32, now_ms: u64, db: &MangaDb) {
        if self.dismiss_reader_hint(db) {
            return;
        }
        if self.reader_sheet_open {
            self.reader_sheet_tap(x, y, db);
            return;
        }
        let d = self.density;
        let hud = self.reader.as_ref().is_some_and(|r| r.hud_visible);
        if hud && let Some(hit) = self.reader_hud_at(x, y) {
            // The chapter buttons sit at the ends and swap sides for right-to-left, like the
            // bar between them. (The bar itself is dragged, see on_touch.)
            let rtl = self.reader_bar_rtl();
            match hit {
                ReaderHit::Translate => self.toggle_show_translated(db),
                ReaderHit::Back => self.handle_back(db),
                ReaderHit::Settings => self.open_reader_settings(),
                ReaderHit::Chapters => self.open_jump_list(),
                ReaderHit::ChapterLeft => self.reader_switch_chapter(if rtl { -1 } else { 1 }, now_ms as i64, db),
                ReaderHit::ChapterRight => self.reader_switch_chapter(if rtl { 1 } else { -1 }, now_ms as i64, db),
                ReaderHit::Bar => {}
            }
            return;
        }

        if self.chapter_card_tap(x, y, now_ms as i64, db) {
            return;
        }
        if self.webtoon_footer_tap(x, y, db) {
            return;
        }

        // A chapter that would not load: Retry asks for it again.
        if self.reader_chapter_failure().is_some_and(|f| f.retry) && self.reader_retry_rect().contains(x, y) {
            self.retry_reader_chapter();
            return;
        }

        // The page shown, or in a two-page spread its partner, that failed.
        let failed_here = self.reader.as_ref().and_then(|r| {
            let cur = r.current_page;
            [cur, cur + 1].into_iter().find(|i| r.page_errors.contains_key(i))
        });
        if let Some(cur) = failed_here {
            if self.reader_retry_rect().contains(x, y) {
                self.retry_reader_page(cur);
                return;
            }
        }

        let (mode, is_zoomed) = match self.reader.as_ref() {
            Some(r) => (r.mode, r.zoom > 1.01),
            None => return,
        };

        // Edge taps turn the page at once and never take part in a double tap,
        // so tapping quickly always turns pages.
        let paged = !is_zoomed && mode != ReaderMode::Webtoon;
        if paged && (x < self.width * 0.28 || x > self.width * 0.72) {
            self.flush_center_tap();
            let forward = x > self.width * 0.72;
            let delta = if forward == mode.reads_rtl() { -1 } else { 1 };
            self.reader_step_page(delta, now_ms as i64, db);
            return;
        }

        // The middle (or anywhere while zoomed or in webtoon): a double tap zooms,
        // a lone tap toggles the bars once the double-tap window has passed.
        if let Some((px, py, t)) = self.pending_center_tap.take() {
            if now_ms.saturating_sub(t) < DOUBLE_TAP_MS && (x - px).hypot(y - py) < 48.0 * d {
                self.toggle_reader_zoom(x, y);
                return;
            }
            self.toggle_reader_hud();
        }
        self.pending_center_tap = Some((x, y, now_ms));
    }

    /// Right-to-left reading puts page 1 at the right end of the page bar.
    /// Two-page mode reads right to left here; webtoon reads top to bottom.
    pub fn reader_bar_rtl(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| r.mode.reads_rtl())
    }

    /// The draggable page bar in the reader's bottom bar (its touch area).
    pub fn reader_bar(&self) -> Rect {
        if self.modern() {
            return self.reader_slider_modern();
        }
        let d = self.density;
        let top = self.height - self.bot_ins - 74.0 * d;
        let left_x = self.left_ins + 60.0 * d;
        let right_x = self.width - self.right_ins - 60.0 * d;
        Rect::new(left_x, top + 10.0 * d, (right_x - left_x).max(40.0), 32.0 * d)
    }

    /// The page under a finger at `x` along the bar, following the reading direction.
    pub(super) fn reader_bar_page_at_x(&self, x: f32) -> Option<usize> {
        let r = self.reader.as_ref()?;
        if r.pages.is_empty() {
            return None;
        }
        let bar = self.reader_bar();
        let mut frac = ((x - bar.x) / bar.w).clamp(0.0, 1.0);
        if self.reader_bar_rtl() {
            frac = 1.0 - frac;
        }
        Some(((frac * (r.pages.len() - 1) as f32).round() as usize).min(r.pages.len() - 1))
    }

    /// The page for a finger going down on the bar (only while the bars show).
    pub(super) fn reader_bar_page_at(&self, x: f32, y: f32) -> Option<usize> {
        let visible = self.screen == Screen::Reader && self.reader.as_ref().is_some_and(|r| r.hud_visible);
        let bar = self.reader_bar();
        (visible && bar.contains(x, y)).then(|| self.reader_bar_page_at_x(x)).flatten()
    }

    pub(super) fn scrub_to(&mut self, page: usize) {
        if let Some(r) = self.reader.as_mut() {
            r.current_page = page;
            r.end_card = false;
            r.zoom = 1.0;
            r.pan_x = 0.0;
            r.pan_y = 0.0;
            if r.mode == ReaderMode::Webtoon {
                r.strip_anchor = Some(page);
            }
        }
    }

    /// How far the manga page must be pulled down to refresh it.
    pub fn pull_threshold(&self) -> f32 {
        64.0 * self.density
    }

    /// Called by the host on wakeup/tick: a lone middle tap toggles the bars once no second tap
    /// came in time, and a resting hold fires its menu/selection. Returns true if state changed.
    pub fn tick_taps(&mut self, now_ms: u64) -> bool {
        let mut changed = self.check_long_press(now_ms);
        if self.pending_center_tap.is_some_and(|(_, _, t)| now_ms.saturating_sub(t) >= DOUBLE_TAP_MS) {
            self.flush_center_tap();
            changed = true;
        }
        changed
    }

    /// Next epoch ms when a pending center tap or long-press hold will expire, so hosts can
    /// schedule a single wakeup at that deadline instead of redrawing static frames at 60-120 Hz.
    pub fn tap_wake_ms(&self) -> Option<u64> {
        let tap = self.pending_center_tap.map(|(_, _, t)| t.saturating_add(DOUBLE_TAP_MS));
        let hold = self.long_press_pending().then(|| self.touch.down_ms.saturating_add(LONG_PRESS_MS));
        match (tap, hold) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn flush_center_tap(&mut self) {
        if self.pending_center_tap.take().is_some() {
            self.toggle_reader_hud();
        }
    }

    fn toggle_reader_hud(&mut self) {
        if let Some(r) = self.reader.as_mut() {
            r.hud_visible = !r.hud_visible;
            // Shown or hidden by a click, the bars stay as they are until the next click.
            r.hud_until = None;
        }
    }

    fn toggle_reader_zoom(&mut self, x: f32, y: f32) {
        let zoom_in = if let Some(r) = self.reader.as_mut() {
            if r.zoom > 1.1 {
                r.zoom = 1.0;
                r.pan_x = 0.0;
                r.pan_y = 0.0;
                false
            } else {
                r.zoom = 2.0;
                r.pan_x = self.width * 0.5 - x;
                r.pan_y = self.height * 0.5 - y;
                true
            }
        } else {
            false
        };
        if zoom_in {
            self.clamp_reader_pan();
        }
    }
}
