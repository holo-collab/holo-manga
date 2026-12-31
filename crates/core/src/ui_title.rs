//! The title page on the phone, as the glass boards have it: the cover with the name beside
//! it (top-aligned, three lines at most), the Continue button, In library and Download, a
//! description that folds to two lines, the chapter rows with one end glyph each, the
//! download choices sheet, and the loading and failed pages. Everything here is arithmetic
//! on rectangles: the drawing side and the taps ask the same functions.
//!
//! The page's own rows are kept (built again only when the chapters or the filters change,
//! never for a download's progress), so a frame costs a hash and an Arc clone.

use super::glass_parts::{self as gp, RowEnd, RowGrid, RowLead};
use super::*;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub const TITLE_COVER_W_DP: f32 = 112.0;
pub const TITLE_COVER_H_DP: f32 = 168.0;
/// The big name: at most this many lines, each this high.
pub const TITLE_NAME_MAX_LINES: usize = 3;
pub const TITLE_NAME_LINE_DP: f32 = 27.0;
pub const TITLE_DESC_LINE_DP: f32 = 21.0;
pub const TITLE_DESC_FOLDED_LINES: usize = 2;
pub const TITLE_DESC_MAX_LINES: usize = 14;
/// The cover starts this far under the header row's bottom edge.
const TOP_GAP_DP: f32 = 16.0;
/// The header row is 44 high with 5 above it inside the header's 54.
const HEADER_REST_DP: f32 = 5.0;
pub const GENRE_ROW_DP: f32 = 44.0;
/// A computer's two columns: the left (cover, name, buttons) is 280 wide with a cover as wide as it (280 by 420)
/// cover; the right (description, chapters) starts 32 past it.
pub const DESK_LEFT_DP: f32 = 280.0;
const DESK_COLS_GAP_DP: f32 = 32.0;
pub const DESK_COVER_W_DP: f32 = 280.0;
pub const DESK_COVER_H_DP: f32 = 420.0;
/// The cover of a computer's title page shrinks to no less than this high (same proportion) when
/// the window is too short for the column under it, and the room kept under the last button.
pub const DESK_COVER_MIN_H_DP: f32 = 120.0;
const DESK_LEFT_FOOT_DP: f32 = 16.0;
/// The description folds at three lines in the wide right column.
pub const DESK_DESC_FOLDED_LINES: usize = 3;
/// Room left under the chapters for the tray.
const DESK_END_ROOM_DP: f32 = 96.0;
/// The wide touch layout's two panes (the opened Fold and tablets): the left pane is 44 % of
/// the room, between 264 dp (the buttons fit side by side) and 340 dp; 16 dp margins and gap.
const WIDE_LEFT_MIN_DP: f32 = 264.0;
const WIDE_LEFT_MAX_DP: f32 = 340.0;
const WIDE_GAP_DP: f32 = 16.0;
/// A chapter column is at least this wide; fewer than two fit under `CHAPTER_COLS_MIN_ROOM_DP`.
const CHAPTER_COL_MIN_DP: f32 = 520.0;
const CHAPTER_COLS_MIN_ROOM_DP: f32 = 1040.0;
/// The description's lines stop here on a computer, so they stay easy to read.
const DESK_DESC_MAX_DP: f32 = 900.0;

/// What sits at the end of a chapter row: one glyph, from the real download state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChapterEnd {
    /// New: a download arrow.
    Download,
    /// Queued, nothing received yet: a hollow clock.
    Waiting,
    /// Downloading: a ring showing the percent.
    Ring(u8),
    /// Downloaded: a grey circle with a tick.
    Done,
    /// Didn't finish: a red retry arrow.
    Retry,
    /// Nothing: the title streams (the Torrentio add-on) and keeps no files.
    None,
}

/// The state words under a chapter's name (the date and the group come before them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowStatus {
    DidntFinish,
    Downloading(u8),
    Waiting,
    Sharpening,
    /// Left part way through: the page it stopped on, from 1.
    Page(i32),
    /// Left part way through a Light Novel chapter: clamped percentage (1..=99).
    Percent(i32),
    Read,
    /// An episode seen to the end (an anime's word for `Read`).
    Watched,
    None,
}

impl RowStatus {
    /// Writes the words into `out` (nothing is allocated when `out` has room).
    pub fn write_words(self, out: &mut String) {
        use std::fmt::Write;
        match self {
            RowStatus::DidntFinish => out.push_str("Didn't finish"),
            RowStatus::Downloading(p) => {
                let _ = write!(out, "Downloading {p}%");
            }
            RowStatus::Waiting => out.push_str("Waiting"),
            RowStatus::Sharpening => out.push_str("Sharpening…"),
            RowStatus::Page(p) => {
                let _ = write!(out, "Page {p}");
            }
            RowStatus::Percent(p) => {
                let _ = write!(out, "{p}%");
            }
            RowStatus::Read => out.push_str("Read"),
            RowStatus::Watched => out.push_str("Watched"),
            RowStatus::None => {}
        }
    }

    pub fn write_words_tr(self, st: &AppState, out: &mut String) {
        match self {
            RowStatus::DidntFinish => out.push_str(st.tr("Didn't finish")),
            RowStatus::Downloading(p) => out.push_str(&crate::i18n::interpolate(st.tr("Downloading {p}%"), &[("p", &p.to_string())])),
            RowStatus::Waiting => out.push_str(st.tr("Waiting")),
            RowStatus::Sharpening => out.push_str(st.tr("Sharpening…")),
            RowStatus::Page(p) => out.push_str(&crate::i18n::interpolate(st.tr("Page {n}"), &[("n", &p.to_string())])),
            RowStatus::Percent(p) => {
                use std::fmt::Write;
                let _ = write!(out, "{p}%");
            }
            RowStatus::Read => out.push_str(st.tr("Read")),
            RowStatus::Watched => out.push_str(st.tr("Watched")),
            RowStatus::None => {}
        }
    }

    pub fn write_words_if_download_tr(self, st: &AppState, out: &mut String) {
        if matches!(self, RowStatus::DidntFinish | RowStatus::Downloading(_) | RowStatus::Waiting) {
            self.write_words_tr(st, out);
        }
    }

    pub fn words(self) -> String {
        let mut s = String::new();
        self.write_words(&mut s);
        s
    }
}

/// What the page shows under its header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleBody {
    Content,
    /// Nothing to show yet and the site is being asked: placeholders.
    Loading,
    /// Nothing to show and the site failed: the failed page.
    Failed,
}

/// The five lines of the Download sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DlChoice {
    Next,
    NextFive,
    AllUnread,
    All,
    Pick,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DlChoiceRow {
    pub choice: DlChoice,
    pub title: String,
    pub sub: String,
    pub enabled: bool,
}

/// The sheet on screen: the glass, its five rows (60 high), the Cancel button.
#[derive(Clone, Debug, PartialEq)]
pub struct DlSheet {
    pub sheet: Rect,
    pub rows: [Rect; 5],
    /// The Cancel button (Classic and the computer's list); in Modern's sheet on a phone it is
    /// the round X of the header, `bar`.
    pub cancel: Rect,
    /// Modern's sheet on a phone has the kit's header: grabber, round X and the title beside it.
    pub bar: Option<gp::SheetBar>,
}

/// The buttons under the cover: In library, Download, Tracking, Info.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitleButtons {
    pub library: Rect,
    pub download: Rect,
    pub tracking: Rect,
    pub info: Rect,
    pub short: bool,
    pub bottom: f32,
}

/// Where the parts of the page are, in screen positions for the current scroll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitleFlow {
    pub cover: Rect,
    pub name: Rect,
    /// Continue / Start reading, 48 high. None when everything is read or there are no chapters.
    pub main: Option<Rect>,
    /// "You're up to date", in the main button's place.
    pub note: Option<Rect>,
    pub library: Rect,
    pub download: Rect,
    /// The third button, Tracking (an empty rect while no tracker is signed in or the title is private).
    pub third: Rect,
    /// The third button has room for its icon and the count only.
    pub third_short: bool,
    /// The on-demand third-party Info button (empty rect when `third_party_metadata` is off or title is private).
    pub info: Rect,
    pub desc: Option<Rect>,
    /// More than two lines of description: a fold is worth offering.
    pub desc_folds: bool,
    /// Where the genre chips go while the description is open.
    pub genre: Option<Rect>,
    pub label: Rect,
    pub filter: Rect,
    pub card: Rect,
    pub row_h: f32,
    /// The chapter list's columns on a wide computer window (1 everywhere else), each `col_w`
    /// wide, `gap` apart. The card is the whole block.
    pub cols: usize,
    pub col_w: f32,
    pub gap: f32,
    /// The page's whole height from the header's bottom edge, plus room at the end.
    pub content_h: f32,
}

/// What a row of the title's list holds, where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitleRowGeom {
    pub row: Rect,
    pub lead: Option<Rect>,
    pub text_x: f32,
    pub text_w: f32,
    pub end: Option<Rect>,
    /// The translate circle, left of the end box, when translation is set up.
    pub translate: Option<Rect>,
}

/// A genre chip, positioned from the top left of the chips' area.
#[derive(Clone, Debug, PartialEq)]
pub struct GenreChip {
    pub rel: Rect,
    pub tag: String,
}

/// What the page keeps between frames: the rows shown, their first lines, and the main
/// button's words. Rebuilt only when the chapters or the filters change.
pub struct TitleRows {
    pub rows: Arc<Vec<ChapterItem>>,
    pub subs: Arc<Vec<String>>,
    pub main: Option<(String, String)>,
    pub up_to_date: bool,
    pub dedup_count: usize,
    pub fab_parts: (String, String),
}

/// The strings the page draws that only change with the title: the cover's key and the
/// status line ("Ongoing · MangaDex"). Made once per title, not per frame.
pub struct TitleStatic {
    pub cover_key: String,
    pub status: String,
    pub name: Arc<str>,
}

/// Cuts a name's lines to `max`, ending the last with "…" when lines were lost.
pub fn cap_name_lines(mut lines: Vec<String>, max: usize) -> Vec<String> {
    if lines.len() > max {
        lines.truncate(max);
        if let Some(last) = lines.last_mut() {
            let kept = last.trim_end_matches(['…', '.', ' ']).to_string();
            *last = format!("{kept}…");
        }
    }
    lines
}

/// "Today", "3 days ago", "1 month ago": how long ago a chapter came out, in plain words.
/// Nothing when the site gave no date.
pub fn chapter_age(ts_ms: i64, now_ms: i64, tz_offset_ms: i64) -> String {
    if ts_ms <= 0 {
        return String::new();
    }
    let day = 86_400_000i64;
    let days = ((now_ms + tz_offset_ms).div_euclid(day) - (ts_ms + tz_offset_ms).div_euclid(day)).max(0);
    let plural = |n: i64, unit: &str| if n == 1 { format!("1 {unit} ago") } else { format!("{n} {unit}s ago") };
    match days {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=29 => format!("{days} days ago"),
        30..=364 => plural((days / 30).max(1), "month"),
        _ => "over a year ago".into(),
    }
}

/// The percent a download shows, or None while nothing has arrived. A negative total is a
/// guess (a stream's size is not known up front): the percent still counts.
fn download_pct(done: i32, total: i32) -> Option<u8> {
    if total > 0 {
        Some((done.max(0) as i64 * 100 / total as i64).clamp(0, 100) as u8)
    } else if total < 0 {
        Some((done.max(0) as i64 * 100 / -(total as i64)).clamp(0, 100) as u8)
    } else if done > 0 {
        Some(0)
    } else {
        None
    }
}

/// The percent a row shows for a download's counts (None while it waits).
pub(crate) fn title_pct(p: (i32, i32)) -> Option<u8> {
    download_pct(p.0, p.1)
}

/// "Chapters 4 to 8" from two chapter names that share the word "Chapter", else "A to B".
fn range_words(first: &str, last: &str) -> String {
    for (one, many) in [("Chapter ", "Chapters "), ("Episode ", "Episodes ")] {
        if let (Some(a), Some(b)) = (first.strip_prefix(one), last.strip_prefix(one)) {
            return format!("{many}{a} to {b}");
        }
    }
    format!("{first} to {last}")
}

impl AppState {
    /// The glass title page: Modern on a phone.
    pub fn title_flow_on(&self) -> bool {
        self.screen == Screen::MangaDetail && (self.glass_page() || self.desk_title())
    }

    /// Modern on a computer: the title page in two columns beside the side panel.
    pub fn desk_title(&self) -> bool {
        self.desktop && self.modern() && self.side_frame() > 0.0
    }

    /// How many lines the folded description shows.
    pub fn title_desc_folded_lines(&self) -> usize {
        if self.desk_title() {
            DESK_DESC_FOLDED_LINES
        } else if self.title_two_pane() {
            self.wide_desc_folded_lines(&self.title_rows_view())
        } else {
            TITLE_DESC_FOLDED_LINES
        }
    }

    fn title_name_key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.detail_manga.as_ref().map(|m| m.title.as_str()), self.width.to_bits(), self.density.to_bits()).hash(&mut h);
        h.finish()
    }

    /// The drawing side tells how many lines the name takes (the computer's page puts the
    /// buttons under the name).
    pub fn set_name_lines_measured(&self, n: usize) {
        self.name_lines_measured.set((self.title_name_key(), n));
    }

    /// The lines of the name: what was measured, else two.
    pub fn title_name_lines(&self) -> usize {
        let (key, n) = self.name_lines_measured.get();
        if key == self.title_name_key() { n.clamp(1, TITLE_NAME_MAX_LINES) } else { 2 }
    }

    /// What the list says when the title has no chapters (or episodes): the normal page's
    /// words, shared with the big-screen page.
    pub fn title_empty_words(&self) -> &'static str {
        Self::empty_list_words(self.kind() == 1)
    }

    pub(crate) fn empty_list_words(anime: bool) -> &'static str {
        if anime { "No episodes yet" } else { "No chapters yet" }
    }

    pub fn title_body(&self) -> TitleBody {
        if !self.detail_chapters.is_empty() {
            TitleBody::Content
        } else if self.detail_loading {
            TitleBody::Loading
        } else if self.detail_error.is_some() {
            TitleBody::Failed
        } else {
            TitleBody::Content
        }
    }

    /// The page scrolled: the header washes the rows passing under it.
    pub fn title_scrolled(&self) -> bool {
        self.title_flow_on() && (self.scroll_y > 8.0 * self.density || (self.title_two_pane() && self.title_left_scroll() > 8.0 * self.density))
    }

    /// The title in the header, once the big name has scrolled under it.
    pub fn title_header_name(&self) -> Option<&str> {
        if !self.title_flow_on() || self.desk_title() || self.title_two_pane() || self.selecting_chapters() || self.title_body() != TitleBody::Content {
            return None;
        }
        let gone = (TOP_GAP_DP - HEADER_REST_DP + TITLE_NAME_LINE_DP) * self.density;
        if self.scroll_y > gone { self.detail_manga.as_ref().map(|m| m.title.as_str()) } else { None }
    }

    // ---- chapter states ----

    fn download_failed(&self, id: i64) -> bool {
        !self.download_jobs.is_empty() && self.download_jobs.iter().any(|j| j.chapter.id == id && matches!(j.state, DlState::Failed(_)))
    }

    /// The open title can keep files on the device. The add-on's titles stream and keep none
    /// (the design's non-goal), so every download control is left off them.
    pub fn title_keeps_files(&self) -> bool {
        self.detail_manga.as_ref().is_none_or(|m| Self::source_keeps_files(m.source_id))
    }

    /// Titles of this source can be downloaded.
    pub(crate) fn source_keeps_files(source_id: i64) -> bool {
        !is_torrentio_source(source_id)
    }

    /// For a title that keeps no files: In library takes the Download button's room and the
    /// Download button is not there (an empty rect at the foot of the first).
    fn solo_library(&self, library: Rect, download: Rect) -> (Rect, Rect) {
        if self.title_keeps_files() {
            return (library, download);
        }
        let w = (download.x + download.w).max(library.x + library.w) - library.x;
        (Rect::new(library.x, library.y, w, library.h), Rect::new(library.x, library.y + library.h, 0.0, 0.0))
    }

    fn solo_library_of(&self, pair: (Rect, Rect)) -> (Rect, Rect) {
        self.solo_library(pair.0, pair.1)
    }

    /// The glyph at the end of a chapter's row, from the downloads the app tracks.
    pub fn chapter_end(&self, ch: &ChapterItem) -> ChapterEnd {
        if !self.title_keeps_files() {
            return ChapterEnd::None;
        }
        if !ch.downloaded_path.is_empty() {
            return ChapterEnd::Done;
        }
        if let Some(&(done, total)) = self.downloading_chapters.get(&ch.id) {
            return match download_pct(done, total) {
                Some(p) => ChapterEnd::Ring(p),
                None => ChapterEnd::Waiting,
            };
        }
        if self.download_failed(ch.id) { ChapterEnd::Retry } else { ChapterEnd::Download }
    }

    /// The state words under a chapter's name.
    pub fn chapter_status(&self, ch: &ChapterItem) -> RowStatus {
        match self.chapter_end(ch) {
            ChapterEnd::Retry => return RowStatus::DidntFinish,
            ChapterEnd::Ring(p) => return RowStatus::Downloading(p),
            ChapterEnd::Waiting => return RowStatus::Waiting,
            ChapterEnd::Download | ChapterEnd::Done | ChapterEnd::None => {}
        }
        if self.sharpening_chapters.contains(&ch.id) {
            RowStatus::Sharpening
        } else if !ch.read && ch.last_page_read > 0 {
            if self.detail_manga.as_ref().is_some_and(|m| m.kind == 2) {
                RowStatus::Percent(novel_progress_pct(ch.last_page_read))
            } else {
                RowStatus::Page(ch.last_page_read + 1)
            }
        } else if ch.read {
            if self.detail_manga.as_ref().is_some_and(|m| m.kind == 1) { RowStatus::Watched } else { RowStatus::Read }
        } else {
            RowStatus::None
        }
    }

    // ---- the rows ----

    fn title_rows_key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.settings.dedup_chapters, self.detail_unread_only, self.detail_chapters_asc, self.detail_chapters.len()).hash(&mut h);
        (self.detail_manga.as_ref().map(|m| m.kind), ((self.clock_ms as i64 + self.tz_offset_ms).div_euclid(86_400_000))).hash(&mut h);
        for c in &self.detail_chapters {
            (c.id, c.read, c.last_page_read, c.position_ms, c.downloaded_path.is_empty(), c.name.len(), c.date_upload).hash(&mut h);
        }
        h.finish()
    }

    fn title_main_words_now(&self) -> Option<(String, String)> {
        if self.detail_chapters.is_empty() || self.detail_chapters.iter().all(|c| c.read) {
            return None;
        }
        let (chs, i) = self.detail_fab_target()?;
        let ch = &chs[i];
        let started = self.detail_chapters.iter().any(|c| c.last_page_read > 0 || c.read || c.position_ms > 0);
        let kind = self.detail_manga.as_ref().map_or(0, |m| m.kind);
        let anime = kind == 1;
        let novel = kind == 2;
        let name = if anime && ch.name.trim().parse::<f32>().is_ok() { format!("Episode {}", ch.name.trim()) } else { ch.name.clone() };
        let verb = if started { "Continue" } else if anime { "Start watching" } else { "Start reading" };
        let end = if !anime && !ch.read && ch.last_page_read > 0 {
            if novel {
                format!(" · {}%", novel_progress_pct(ch.last_page_read))
            } else {
                format!(" · page {}", ch.last_page_read + 1)
            }
        } else {
            String::new()
        };
        Some((format!("{verb} · {name}"), end))
    }

    fn title_fab_parts_from(&self, deduped: &[ChapterItem]) -> (String, String) {
        let started = self.detail_chapters.iter().any(|c| c.last_page_read > 0 || c.read || c.position_ms > 0);
        let kind = self.detail_manga.as_ref().map_or(0, |m| m.kind);
        let anime = kind == 1;
        let novel = kind == 2;
        let verb = match (started, anime) {
            (true, false) => self.tr("Continue reading"),
            (true, true) => self.tr("Continue watching"),
            (false, false) => self.tr("Start reading"),
            (false, true) => self.tr("Start watching"),
        };
        if deduped.is_empty() {
            return (verb.to_string(), String::new());
        }
        let part_way = deduped.iter().position(|c| !c.read && (c.last_page_read > 0 || c.position_ms > 0));
        let i = part_way.or_else(|| deduped.iter().rposition(|c| !c.read)).unwrap_or(0);
        let ch = &deduped[i];
        let name = if anime && ch.name.trim().parse::<f32>().is_ok() { format!("Episode {}", ch.name.trim()) } else { ch.name.clone() };
        let end = if !anime && !ch.read && ch.last_page_read > 0 {
            if novel {
                format!(", {}%", novel_progress_pct(ch.last_page_read))
            } else {
                format!(", page {}", ch.last_page_read + 1)
            }
        } else {
            String::new()
        };
        (format!("{verb} · {name}"), end)
    }

    /// The kept rows, built once per change.
    pub fn title_rows_view(&self) -> Arc<TitleRows> {
        let key = self.title_rows_key();
        if let Some((k, v)) = self.title_rows_cache.borrow().as_ref() {
            if *k == key {
                return v.clone();
            }
        }
        let deduped = self.deduped_detail_chapters();
        let dedup_count = deduped.len();
        let fab_parts = self.title_fab_parts_from(&deduped);
        let mut rows: Vec<ChapterItem> = deduped
            .into_iter()
            .filter(|c| !self.detail_unread_only || !c.read)
            .collect();
        if self.detail_chapters_asc {
            rows.reverse();
        }
        let now = self.clock_ms as i64;
        let subs: Vec<String> = rows
            .iter()
            .map(|c| {
                let age = chapter_age(c.date_upload, now, self.tz_offset_ms);
                let group = shown_scanlator(&c.scanlator);
                match (age.is_empty(), group.is_empty()) {
                    (true, true) => String::new(),
                    (false, true) => age,
                    (true, false) => group.to_string(),
                    (false, false) => format!("{age} · {group}"),
                }
            })
            .collect();
        let v = Arc::new(TitleRows {
            rows: Arc::new(rows),
            subs: Arc::new(subs),
            main: self.title_main_words_now(),
            up_to_date: !self.detail_chapters.is_empty() && self.detail_chapters.iter().all(|c| c.read),
            dedup_count,
            fab_parts,
        });
        *self.title_rows_cache.borrow_mut() = Some((key, v.clone()));
        self.title_row_builds.set(self.title_row_builds.get() + 1);
        v
    }

    /// The chapters shown, in order.
    pub fn title_rows(&self) -> Arc<Vec<ChapterItem>> {
        self.title_rows_view().rows.clone()
    }

    /// The first line under each row's name: "3 days ago · group", same order as the rows.
    pub fn title_row_subs(&self) -> Arc<Vec<String>> {
        self.title_rows_view().subs.clone()
    }

    // ---- text kept between frames ----

    /// The cover's key and the status line, rebuilt only when the title changes.
    pub fn title_static(&mut self) -> Arc<TitleStatic> {
        let Some(m) = self.detail_manga.as_ref() else { return Arc::new(TitleStatic { cover_key: String::new(), status: String::new(), name: Arc::from("") }) };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (m.id, m.source_id, m.status, m.url.as_str(), m.title.as_str(), self.sources.len()).hash(&mut h);
        let key = h.finish();
        if self.title_static.0 == key {
            return self.title_static.1.clone();
        }
        let site = self.source_name_or(m.source_id);
        let v = Arc::new(TitleStatic { cover_key: m.cover_key(), status: m.status_line(&site, " · "), name: Arc::from(m.title.as_str()) });
        self.title_static = (key, v.clone());
        v
    }

    /// What a piece of the page's text is made from, with the width and size it is set at:
    /// the key its lines are kept under. `tag`: 0 the name, 1 the folded description, 2 the
    /// whole description, 3 the main button's words.
    pub fn title_text_key(&self, tag: u8, w_px: f32, em_px: f32) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (tag, w_px.to_bits(), em_px.to_bits()).hash(&mut h);
        match tag {
            0 => self.detail_manga.as_ref().map(|m| m.title.as_str()).hash(&mut h),
            1 | 2 => {
                self.detail_manga.as_ref().map(|m| m.description.trim()).hash(&mut h);
                if tag == 1 {
                    // The folded lines: how many there are is part of what was wrapped.
                    self.title_desc_folded_lines().hash(&mut h);
                }
            }
            _ => self.title_rows_view().main.hash(&mut h),
        }
        h.finish()
    }

    /// Lines kept under `key`, if they were made.
    pub fn wrap_get(&self, key: u64) -> Option<Arc<Vec<String>>> {
        self.wrap_cache.get(&key).cloned()
    }

    /// Keeps the lines made for `key` (the cache is emptied when it grows past a few hundred).
    pub fn wrap_put(&mut self, key: u64, lines: Vec<String>) -> Arc<Vec<String>> {
        if self.wrap_cache.len() > 300 {
            self.wrap_cache.clear();
        }
        let v = Arc::new(lines);
        self.wrap_cache.insert(key, v.clone());
        v
    }

    // ---- layout ----

    fn title_desc_key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.detail_manga.as_ref().map(|m| m.description.as_str()), self.width.to_bits(), self.density.to_bits()).hash(&mut h);
        h.finish()
    }

    /// The drawing side tells how many lines the description needs at this width.
    pub fn set_desc_lines_measured(&self, n: usize) {
        self.desc_lines_measured.set((self.title_desc_key(), n));
    }

    /// How many lines the whole description takes: what was measured, else a guess.
    pub fn title_desc_total_lines(&self) -> usize {
        let Some(m) = self.detail_manga.as_ref() else { return 0 };
        let text = m.description.trim();
        if text.is_empty() {
            return 0;
        }
        let (key, n) = self.desc_lines_measured.get();
        if key == self.title_desc_key() {
            return n;
        }
        if crate::model::plain_description(text).trim().is_empty() {
            return 0;
        }
        let room_dp = if self.title_two_pane() { self.title_pane_split().0 / self.density } else { self.width / self.density - 32.0 };
        let per_line = (room_dp / 7.2).max(8.0);
        ((text.chars().count() as f32 / per_line).ceil() as usize).clamp(1, TITLE_DESC_MAX_LINES)
    }

    /// The width the tags are laid out in: the page's, or a computer's right column.
    pub(crate) fn genre_area_w(&self) -> f32 {
        let (d, x0) = (self.density, gp::SIDE_DP * self.density);
        if self.desk_title() {
            let x1 = x0 + DESK_LEFT_DP * d + DESK_COLS_GAP_DP * d;
            (self.width - x0 - x1).max(1.0)
        } else if self.title_two_pane() {
            self.title_pane_split().0
        } else {
            (self.width - 2.0 * x0).max(1.0)
        }
    }

    /// Continue, Start reading: the words, and the end that is always kept whole (" · page 3").
    pub fn title_main_words(&self) -> Option<(String, String)> {
        self.title_rows_view().main.clone()
    }

    /// Every chapter is read: nothing is left to continue with.
    pub fn title_up_to_date(&self) -> bool {
        self.title_rows_view().up_to_date
    }

    pub fn title_library_on(&self) -> bool {
        self.detail_manga.as_ref().is_some_and(|m| m.in_library)
    }

    /// The author line and the status line under a name of `name_lines` lines.
    pub fn title_meta_rects(&self, name_lines: usize) -> (Rect, Rect) {
        Self::title_meta_in(&self.title_flow(), name_lines, self.density)
    }

    /// The same from a flow already made (the drawing asks once per frame).
    pub fn title_meta_in(f: &TitleFlow, name_lines: usize, d: f32) -> (Rect, Rect) {
        let n = name_lines.clamp(1, TITLE_NAME_MAX_LINES) as f32;
        let y = f.name.y + n * TITLE_NAME_LINE_DP * d + 7.0 * d;
        let line = gp::ROW_DESC_LINE_DP * d;
        (Rect::new(f.name.x, y, f.name.w, line), Rect::new(f.name.x, y + line, f.name.w, line))
    }

    /// The page, laid out for the current scroll.
    pub fn title_flow(&self) -> TitleFlow {
        self.title_flow_with(&self.title_rows_view())
    }

    /// The page, laid out for the current scroll from a chapter view already computed this frame.
    pub fn title_flow_with(&self, view: &TitleRows) -> TitleFlow {
        if self.desk_title() {
            return self.desk_title_flow_with(view);
        }
        if self.title_two_pane() {
            return self.wide_title_layout_at_with(self.title_left_scroll(), view).0;
        }
        let d = self.density;
        let x0 = gp::SIDE_DP * d;
        let w = (self.width - 2.0 * x0).max(1.0);
        let top = self.header_bottom() - HEADER_REST_DP * d - self.scroll_y;
        if self.selecting_chapters() {
            return self.title_picking_flow_with(top, view.rows.len());
        }
        let cover = Rect::new(x0, top + TOP_GAP_DP * d, TITLE_COVER_W_DP * d, TITLE_COVER_H_DP * d);
        let nx = cover.x + cover.w + 16.0 * d;
        let name = Rect::new(nx, cover.y, (self.width - x0 - nx).max(1.0), TITLE_NAME_MAX_LINES as f32 * TITLE_NAME_LINE_DP * d);
        let mut y = cover.y + cover.h + 16.0 * d;
        let (mut main, mut note) = (None, None);
        if view.up_to_date {
            note = Some(Rect::new(x0, y, w, gp::BTN_MAIN_DP * d));
            y += gp::BTN_MAIN_DP * d + 12.0 * d;
        } else if view.main.is_some() {
            main = Some(Rect::new(x0, y, w, gp::BTN_MAIN_DP * d));
            y += gp::BTN_MAIN_DP * d + 12.0 * d;
        }
        let half = (w - 12.0 * d) * 0.5;
        let h = gp::BTN_STAND_DP * d;
        let _ = half;
        let b = self.title_buttons(x0, y, w, h, d, 0.0);
        let (library, download, tracking, info, tracking_short) = (b.library, b.download, b.tracking, b.info, b.short);
        y = b.bottom;
        let total = self.title_desc_total_lines();
        let folds = total > TITLE_DESC_FOLDED_LINES;
        let mut desc = None;
        if total > 0 {
            y += 16.0 * d;
            let lines = if self.detail_desc_expanded { total.min(TITLE_DESC_MAX_LINES) } else { total.min(TITLE_DESC_FOLDED_LINES) };
            let r = Rect::new(x0, y, w, lines as f32 * TITLE_DESC_LINE_DP * d);
            y += r.h;
            desc = Some(r);
        }
        let mut genre = None;
        if self.title_has_genre() {
            y += 12.0 * d;
            let rows = self.title_genre_rows() as f32;
            let r = Rect::new(x0, y, w, rows * GENRE_ROW_DP * d - 8.0 * d);
            y += r.h;
            genre = Some(r);
        }
        y += gp::LABEL_TOP_DP * d;
        let label = Rect::new(gp::LABEL_X_DP * d, y, (w - 2.0 * 16.0 * d).max(1.0), gp::LABEL_H_DP * d);
        y += gp::LABEL_H_DP * d + gp::LABEL_BOTTOM_DP * d;
        let box_s = gp::END_BOX_DP * d;
        let filter = Rect::new(x0 + w - 26.0 * d - box_s * 0.5, label.y + label.h * 0.5 - box_s * 0.5, box_s, box_s);
        let row_h = gp::ROW_MIN_TWO_DP * d;
        let n = view.rows.len().max(1) as f32;
        let card = Rect::new(x0, y, w, n * row_h);
        let content_h = card.y + card.h + self.scroll_y - self.header_bottom() + gp::SIDE_DP * d;
        TitleFlow { cover, name, main, note, library, download, third: tracking, third_short: tracking_short, info, desc, desc_folds: folds, genre, label, filter, card, row_h, cols: 1, col_w: w, gap: 0.0, content_h }
    }

    /// A computer's title page: the left column (cover, name, the buttons) stays put, the right
    /// (description, "142 chapters", the rows) scrolls. The board's DeskTitle.
    fn desk_title_flow_with(&self, view: &TitleRows) -> TitleFlow {
        let d = self.density;
        let x0 = gp::SIDE_DP * d;
        let ytop = self.header_bottom() + gp::PAGE_TOP_DP * d;
        let lw = DESK_LEFT_DP * d;
        // The left column: the cover, the name, author and status, then Continue (or the note) and
        // the buttons. The cover gives way when the window is too short to show all of them.
        let left = |cover_h: f32| {
            let cover = Rect::new(x0, ytop, cover_h * DESK_COVER_W_DP / DESK_COVER_H_DP, cover_h);
            let name = Rect::new(x0, cover.y + cover.h + 16.0 * d, lw, TITLE_NAME_MAX_LINES as f32 * TITLE_NAME_LINE_DP * d);
            let meta_end = name.y + self.title_name_lines() as f32 * TITLE_NAME_LINE_DP * d + 7.0 * d + 2.0 * gp::ROW_DESC_LINE_DP * d;
            let mut y = meta_end + 16.0 * d;
            let (mut main, mut note) = (None, None);
            if view.up_to_date {
                note = Some(Rect::new(x0, y, lw, gp::BTN_MAIN_DP * d));
                y += gp::BTN_MAIN_DP * d + 12.0 * d;
            } else if view.main.is_some() {
                main = Some(Rect::new(x0, y, lw, gp::BTN_MAIN_DP * d));
                y += gp::BTN_MAIN_DP * d + 12.0 * d;
            }
            let b = self.title_buttons(x0, y, lw, gp::BTN_STAND_DP * d, d, 0.0);
            (cover, name, main, note, b)
        };
        let full = DESK_COVER_H_DP * d;
        let (_, _, _, _, b0) = left(full);
        let over = b0.bottom + DESK_LEFT_FOOT_DP * d - self.page_bottom();
        let cover_h = if over > 0.0 { (full - over).clamp(DESK_COVER_MIN_H_DP * d, full) } else { full };
        let (cover, name, main, note, b) = left(cover_h);
        let (library, download, tracking, info, tracking_short) = (b.library, b.download, b.tracking, b.info, b.short);
        // The right column.
        let x1 = x0 + lw + DESK_COLS_GAP_DP * d;
        let w1 = (self.width - x0 - x1).max(1.0);
        let mut ry = ytop - self.scroll_y;
        let total = self.title_desc_total_lines();
        let folded = self.title_desc_folded_lines();
        let folds = total > folded;
        let mut desc = None;
        if total > 0 {
            let lines = if self.detail_desc_expanded { total.min(TITLE_DESC_MAX_LINES) } else { total.min(folded) };
            // The lines stop at about 900 dp so they stay easy to read.
            let r = Rect::new(x1, ry, w1.min(DESK_DESC_MAX_DP * d), lines as f32 * TITLE_DESC_LINE_DP * d);
            ry += r.h;
            desc = Some(r);
        }
        let mut genre = None;
        if self.title_has_genre() {
            ry += 12.0 * d;
            let rows = self.title_genre_rows() as f32;
            let r = Rect::new(x1, ry, w1, rows * GENRE_ROW_DP * d - 8.0 * d);
            ry += r.h;
            genre = Some(r);
        }
        ry += gp::LABEL_TOP_DP * d;
        let label = Rect::new(x1 + 16.0 * d, ry, (w1 - 2.0 * 16.0 * d).max(1.0), gp::LABEL_H_DP * d);
        ry += gp::LABEL_H_DP * d + gp::LABEL_BOTTOM_DP * d;
        let box_s = gp::END_BOX_DP * d;
        let filter = Rect::new(x1 + w1 - 26.0 * d - box_s * 0.5, label.y + label.h * 0.5 - box_s * 0.5, box_s, box_s);
        let row_h = gp::ROW_MIN_TWO_DP * d;
        let (cols, col_w) = self.chapter_cols_for(w1);
        let card = Rect::new(x1, ry, w1, view.rows.len().max(1).div_ceil(cols) as f32 * row_h);
        let content_h = card.y + card.h + self.scroll_y - self.header_bottom() + DESK_END_ROOM_DP * d;
        TitleFlow { cover, name, main, note, library, download, third: tracking, third_short: tracking_short, info, desc, desc_folds: folds, genre, label, filter, card, row_h, cols, col_w, gap: if cols > 1 { ui_flow::GAP_DP * d } else { 0.0 }, content_h }
    }

    /// The wide touch layout's title page: two panes side by side. Left: cover, name, author and
    /// status, Continue, the library and download buttons, the description and the tags. Right:
    /// the count with its filter button and the chapter rows. Each scrolls on its own.
    pub fn title_two_pane(&self) -> bool {
        self.screen == Screen::MangaDetail && self.wide_touch() && self.title_flow_on()
    }

    /// The left pane's width and the gap to the right pane, in pixels.
    pub(crate) fn title_pane_split(&self) -> (f32, f32) {
        let d = self.density;
        if self.desk_title() {
            return (DESK_LEFT_DP * d, DESK_COLS_GAP_DP * d);
        }
        ((self.width * 0.44).clamp(WIDE_LEFT_MIN_DP * d, WIDE_LEFT_MAX_DP * d), WIDE_GAP_DP * d)
    }

    /// How far the left pane is scrolled (0 unless it is taller than the screen).
    pub fn title_left_scroll(&self) -> f32 {
        match (&self.detail_manga, self.title_left) {
            (Some(m), (id, y)) if m.id == id => y.min(self.title_left_max()),
            _ => 0.0,
        }
    }

    /// The most the left pane scrolls: what is below the screen's foot.
    pub fn title_left_max(&self) -> f32 {
        let view = (self.page_bottom() - self.header_bottom()).max(1.0);
        let rows = self.title_rows_view();
        (self.wide_title_layout_at_with(0.0, &rows).1 - view).max(0.0)
    }

    /// Scrolls the left pane by `dy` (a finger moving down is positive), within its range.
    pub(crate) fn scroll_title_left(&mut self, dy: f32) {
        let Some(id) = self.detail_manga.as_ref().map(|m| m.id) else { return };
        let now = self.title_left_scroll();
        self.title_left = (id, (now - dy).clamp(0.0, self.title_left_max()));
    }

    /// The touch lies on the left pane (and so scrolls it).
    pub(crate) fn in_title_left_pane(&self, x: f32) -> bool {
        if !self.title_two_pane() || self.title_body() != TitleBody::Content {
            return false;
        }
        let (lw, gap) = self.title_pane_split();
        x < gp::SIDE_DP * self.density + lw + gap * 0.5
    }

    #[allow(clippy::type_complexity)]
    fn wide_left_head_with(&self, left_scroll: f32, view: &TitleRows) -> (Rect, Rect, Option<Rect>, Option<Rect>, TitleButtons) {
        let d = self.density;
        let x0 = gp::SIDE_DP * d;
        let (lw, _) = self.title_pane_split();
        let hb = self.header_bottom();
        let ytop = hb - HEADER_REST_DP * d + TOP_GAP_DP * d;
        let ly = ytop - left_scroll;
        let cw = (lw * 0.6).clamp(150.0 * d, 200.0 * d);
        let cover = Rect::new(x0, ly, cw, cw * 1.5);
        let name = Rect::new(x0, cover.y + cover.h + 16.0 * d, lw, TITLE_NAME_MAX_LINES as f32 * TITLE_NAME_LINE_DP * d);
        let meta_end = name.y + self.title_name_lines() as f32 * TITLE_NAME_LINE_DP * d + 7.0 * d + 2.0 * gp::ROW_DESC_LINE_DP * d;
        let mut y = meta_end + 16.0 * d;
        let (mut main, mut note) = (None, None);
        if view.up_to_date {
            note = Some(Rect::new(x0, y, lw, gp::BTN_MAIN_DP * d));
            y += gp::BTN_MAIN_DP * d + 12.0 * d;
        } else if view.main.is_some() {
            main = Some(Rect::new(x0, y, lw, gp::BTN_MAIN_DP * d));
            y += gp::BTN_MAIN_DP * d + 12.0 * d;
        }
        let h = gp::BTN_STAND_DP * d;
        let b = self.title_buttons(x0, y, lw, h, d, 14.0 * d);
        (cover, name, main, note, b)
    }

    fn wide_desc_folded_lines(&self, view: &TitleRows) -> usize {
        let d = self.density;
        let end = self.wide_left_head_with(0.0, view).4.bottom;
        let tags = if self.title_has_genre() { 12.0 * d + self.title_genre_layout().map_or(1, |l| l.shown(false).2) as f32 * GENRE_ROW_DP * d - 8.0 * d } else { 0.0 };
        let foot = self.page_bottom() - (HEADER_REST_DP + gp::SIDE_DP) * d;
        let fit = ((foot - end - 16.0 * d - tags) / (TITLE_DESC_LINE_DP * d)).floor().max(0.0) as usize;
        fit.clamp(TITLE_DESC_FOLDED_LINES, TITLE_DESC_MAX_LINES)
    }

    fn wide_title_layout_at_with(&self, left_scroll: f32, view: &TitleRows) -> (TitleFlow, f32) {
        let d = self.density;
        let x0 = gp::SIDE_DP * d;
        let (lw, gap) = self.title_pane_split();
        let hb = self.header_bottom();
        let ytop = hb - HEADER_REST_DP * d + TOP_GAP_DP * d;
        let (cover, name, main, note, b) = self.wide_left_head_with(left_scroll, view);
        let (library, download, tracking, info, tracking_short) = (b.library, b.download, b.tracking, b.info, b.short);
        let mut y = b.bottom;
        let folded = self.wide_desc_folded_lines(view);
        let total = self.title_desc_total_lines();
        let folds = total > folded;
        let mut desc = None;
        if total > 0 {
            y += 16.0 * d;
            let lines = if self.detail_desc_expanded { total.min(TITLE_DESC_MAX_LINES) } else { total.min(folded) };
            let r = Rect::new(x0, y, lw, lines as f32 * TITLE_DESC_LINE_DP * d);
            y += r.h;
            desc = Some(r);
        }
        let mut genre = None;
        if self.title_has_genre() {
            y += 12.0 * d;
            let rows = self.title_genre_rows() as f32;
            let r = Rect::new(x0, y, lw, rows * GENRE_ROW_DP * d - 8.0 * d);
            y += r.h;
            genre = Some(r);
        }
        // The left pane ends a margin above the screen's foot: with the rail there is no bar
        // under it to clear, so it needs none of the computer page's end room.
        let left_h = y + left_scroll - (hb - HEADER_REST_DP * d) + gp::SIDE_DP * d;
        // The right pane.
        let x1 = x0 + lw + gap;
        let w1 = (self.width - x1 - x0).max(1.0);
        let mut ry = ytop - self.scroll_y;
        let label = Rect::new(x1 + 16.0 * d, ry, (w1 - 2.0 * 16.0 * d).max(1.0), gp::LABEL_H_DP * d);
        ry += gp::LABEL_H_DP * d + gp::LABEL_BOTTOM_DP * d;
        let box_s = gp::END_BOX_DP * d;
        let filter = Rect::new(x1 + w1 - 26.0 * d - box_s * 0.5, label.y + label.h * 0.5 - box_s * 0.5, box_s, box_s);
        let row_h = gp::ROW_MIN_TWO_DP * d;
        let (cols, col_w) = self.chapter_cols_for(w1);
        let card = Rect::new(x1, ry, w1, view.rows.len().max(1).div_ceil(cols) as f32 * row_h);
        let content_h = card.y + card.h + self.scroll_y - hb + DESK_END_ROOM_DP * d;
        let flow = TitleFlow { cover, name, main, note, library, download, third: tracking, third_short: tracking_short, info, desc, desc_folds: folds, genre, label, filter, card, row_h, cols, col_w, gap: if cols > 1 { ui_flow::GAP_DP * d } else { 0.0 }, content_h };
        (flow, left_h)
    }

    /// While chapters are picked the hero is gone: the name as a plain line, the count, the
    /// rows (the Selection board).
    fn title_picking_flow_with(&self, top: f32, row_count: usize) -> TitleFlow {
        let d = self.density;
        let x0 = gp::SIDE_DP * d;
        let w = (self.width - 2.0 * x0).max(1.0);
        let name = Rect::new(x0, top + TOP_GAP_DP * d, w, TITLE_NAME_LINE_DP * d);
        let label = Rect::new(gp::LABEL_X_DP * d, name.y + name.h + gp::LABEL_TOP_DP * d, (w - 32.0 * d).max(1.0), gp::LABEL_H_DP * d);
        let row_h = gp::ROW_MIN_TWO_DP * d;
        let n = row_count.max(1) as f32;
        let (cols, col_w) = self.chapter_cols_for(w);
        let card = Rect::new(x0, label.y + label.h + gp::LABEL_BOTTOM_DP * d, w, (n as usize).div_ceil(cols) as f32 * row_h);
        let content_h = card.y + card.h + self.scroll_y - self.header_bottom() + gp::SIDE_DP * d;
        let none = Rect::default();
        TitleFlow { cover: none, name, main: None, note: None, library: none, download: none, third: none, third_short: false, info: none, desc: None, desc_folds: false, genre: None, label, filter: none, card, row_h, cols, col_w, gap: if cols > 1 { ui_flow::GAP_DP * d } else { 0.0 }, content_h }
    }

    /// Runs `change` (which starts or ends picking) and moves the scroll so the rows stay
    /// where they were on screen, though the hero above them appears or goes.
    pub(crate) fn keeping_rows_still(&mut self, change: impl FnOnce(&mut Self)) {
        if !self.title_flow_on() || self.title_body() != TitleBody::Content {
            change(self);
            return;
        }
        let before = self.title_flow().card.y + self.scroll_y;
        change(self);
        let after = self.title_flow().card.y + self.scroll_y;
        self.scroll_y = (self.scroll_y + (after - before)).max(0.0);
    }

    /// Max scroll computed directly from an already laid-out flow.
    pub fn title_max_scroll_from(&self, flow: &TitleFlow) -> f32 {
        if self.title_body() != TitleBody::Content {
            return 0.0;
        }
        let view = (self.page_bottom() - self.header_bottom()).max(1.0);
        (flow.content_h - view).max(0.0)
    }

    /// The most the page scrolls: the last row ends above the tab bar.
    pub fn title_max_scroll(&self) -> f32 {
        if self.title_body() != TitleBody::Content {
            return 0.0;
        }
        self.title_max_scroll_from(&self.title_flow())
    }

    pub fn title_row_rect(&self, i: usize) -> Option<Rect> {
        if self.title_body() != TitleBody::Content || i >= self.title_rows().len() {
            return None;
        }
        Some(Self::title_cell_in(&self.title_flow(), i))
    }

    pub fn title_row_geom(&self, i: usize) -> Option<TitleRowGeom> {
        if self.title_body() != TitleBody::Content || i >= self.title_rows().len() {
            return None;
        }
        Some(self.title_row_geom_in(&self.title_flow(), i))
    }

    /// Row `i`'s parts from a flow already made (the drawing asks once per frame).
    pub fn title_row_geom_in(&self, f: &TitleFlow, i: usize) -> TitleRowGeom {
        let row = Self::title_cell_in(f, i);
        let d = self.density;
        let picking = self.selecting_chapters();
        let (lead, end) = if picking { (RowLead::Icon, RowEnd::None) } else { (RowLead::None, RowEnd::Glyph) };
        let RowGrid { lead, text_x, text_w, end, .. } = gp::row_grid(row, lead, end, d);
        let translate = if !picking && self.shows_translate_circle() {
            end.map(|e| Rect::new(e.x - e.w, e.y, e.w, e.h))
        } else {
            None
        };
        let text_w = match translate {
            Some(t) => (t.x - 12.0 * d - text_x).max(0.0),
            None => text_w,
        };
        TitleRowGeom { row, lead, text_x, text_w, end, translate }
    }

    /// The row's parts as the grid gives them (the end box is the 44 dp box centred 26 from the edge).
    pub fn title_row_parts(&self, i: usize) -> Option<TitleRowGeom> {
        self.title_row_geom(i)
    }

    /// The chapter list's columns in a block `room` px wide: each at least 520 dp, at most 3, 12 dp
    /// apart, and one below 1040 dp of room. One everywhere but a computer's window with the side panel
    /// and the wide touch page's right pane.
    pub(crate) fn chapter_cols_for(&self, room: f32) -> (usize, f32) {
        let d = self.density;
        if (!self.desktop && !self.title_two_pane()) || (self.desktop && !self.modern()) || self.side_frame() <= 0.0 || room < CHAPTER_COLS_MIN_ROOM_DP * d {
            return (1, room);
        }
        let (cols, w) = ui_flow::flow(room, CHAPTER_COL_MIN_DP * d, ui_flow::GAP_DP * d);
        if cols > 3 { (3, (room - 2.0 * ui_flow::GAP_DP * d) / 3.0) } else { (cols, w) }
    }

    /// The words on the first of the two buttons under the cover.
    pub fn title_library_label(&self) -> &'static str {
        if self.title_library_on() { "In library" } else { "Add to library" }
    }

    /// What a button with an icon and `label` needs: padding, the icon, a gap and the words
    /// (a little over what they measure, so they are never cut).
    pub fn title_button_need(label: &str, d: f32) -> f32 {
        (14.0 + 20.0 + 8.0 + 14.0 + 7.6 * label.chars().count() as f32) * d
    }

    /// How wide the words of a button are, in dp, a little over what they measure (the words are
    /// never cut). Digits are the widest letters of the count.
    pub fn title_word_dp(label: &str) -> f32 {
        match label {
            "In library" => 70.0,
            "Add to library" => 108.0,
            "Download" => 78.0,
            "Tracking" => 68.0,
            "Info" => 36.0,
            other => match other.strip_prefix("Tracking \u{b7} ") {
                Some(n) => 83.0 + 10.0 * n.chars().count() as f32,
                None => 8.6 * other.chars().count() as f32,
            },
        }
    }

    /// The Tracking button on the title page, when it is there.
    pub fn title_tracking_button(&self) -> Option<Rect> {
        Some(self.title_flow().third).filter(|r| r.w > 0.0 && self.title_flow_on())
    }

    /// The on-demand third-party Info button on the title page, when it is there.
    pub fn title_info_button(&self) -> Option<Rect> {
        Some(self.title_flow().info).filter(|r| r.w > 0.0 && self.title_flow_on())
    }

    /// The Tracking button's words, and the short form (the count alone) for a narrow row.
    pub fn title_tracking_words(&self) -> (String, String) {
        (self.tracking_more_label(), if self.tracking.more_count > 0 { self.tracking.more_count.to_string() } else { String::new() })
    }

    /// The buttons under the cover: Library, optional Download, optional Tracking, and optional Info.
    /// Keeps 1 row whenever everything fits without clipping; cleanly places extra buttons on a second
    /// balanced row when narrow (e.g. 2x2 grid when both Tracking and Info are active on phones/desktop left column).
    pub(crate) fn title_buttons(&self, x0: f32, y: f32, lw: f32, h: f32, d: f32, slack: f32) -> TitleButtons {
        let (first, keeps) = (self.title_library_label(), self.title_keeps_files());
        let (library, download) = self.solo_library_of(Self::title_two_buttons_with(x0, y, lw, h, first, "Download", d, slack));
        let pair_bottom = if download.w > 0.0 { download.y + download.h } else { library.y + library.h };
        let nowhere = Rect::new(x0, pair_bottom, 0.0, 0.0);
        let show_trk = self.tracking_button_shown();
        let show_info = self.info_button_shown();
        if !show_trk && !show_info {
            return TitleButtons { library, download, tracking: nowhere, info: nowhere, short: false, bottom: pair_bottom };
        }
        let gap = 12.0 * d;
        let info_word = self.tr("Info");
        let info_dp = Self::title_word_dp(info_word);

        // Only Info (no Tracking): try fitting on 1 row, else place Info cleanly below.
        if !show_trk && show_info {
            let mut words: Vec<f32> = vec![Self::title_word_dp(first)];
            if keeps {
                words.push(Self::title_word_dp("Download"));
            }
            words.push(info_dp);
            let pad = 8.0;
            let needs: Vec<f32> = words.iter().map(|w| (2.0 * pad + 26.0 + w) * d + slack).collect();
            let total: f32 = needs.iter().sum::<f32>() + gap * (needs.len() as f32 - 1.0);
            if total <= lw {
                let extra = (lw - total) / needs.len() as f32;
                let mut x = x0;
                let mut rects: Vec<Rect> = Vec::new();
                for n in &needs {
                    rects.push(Rect::new(x, y, n + extra, h));
                    x += n + extra + gap;
                }
                let info = rects.pop().unwrap_or_default();
                let download = if keeps { rects.pop().unwrap_or_default() } else { Rect::new(x0, y + h, 0.0, 0.0) };
                let library = rects.pop().unwrap_or_default();
                return TitleButtons { library, download, tracking: nowhere, info, short: false, bottom: y + h };
            }
            let info = Rect::new(x0, pair_bottom + gap, lw, h);
            return TitleButtons { library, download, tracking: nowhere, info, short: false, bottom: info.y + h };
        }

        // Only Tracking (no Info): exact existing 3-button layout.
        if show_trk && !show_info {
            let (full, short) = self.title_tracking_words();
            let mut words: Vec<f32> = vec![Self::title_word_dp(first)];
            if keeps {
                words.push(Self::title_word_dp("Download"));
            }
            for (trk, pad, is_short) in [(Self::title_word_dp(&full), 8.0, false), (if short.is_empty() { 0.0 } else { 10.0 * short.chars().count() as f32 }, 4.0, true)] {
                let mut needs: Vec<f32> = words.iter().map(|w| (2.0 * pad + 26.0 + w) * d + slack).collect();
                let icon_only = is_short && short.is_empty();
                needs.push(if icon_only { (2.0 * pad + 20.0) * d } else { (2.0 * pad + 26.0 + trk) * d } + slack);
                let total: f32 = needs.iter().sum::<f32>() + gap * (needs.len() as f32 - 1.0);
                if total > lw {
                    continue;
                }
                let extra = (lw - total) / needs.len() as f32;
                let mut x = x0;
                let mut rects: Vec<Rect> = Vec::new();
                for n in &needs {
                    rects.push(Rect::new(x, y, n + extra, h));
                    x += n + extra + gap;
                }
                let tracking = rects.pop().unwrap_or_default();
                let download = if keeps { rects.pop().unwrap_or_default() } else { Rect::new(x0, y + h, 0.0, 0.0) };
                let library = rects.pop().unwrap_or_default();
                return TitleButtons { library, download, tracking, info: nowhere, short: is_short, bottom: y + h };
            }
            let tracking = Rect::new(x0, pair_bottom + gap, lw, h);
            return TitleButtons { library, download, tracking, info: nowhere, short: false, bottom: tracking.y + h };
        }

        // Both Tracking AND Info: try single row on wide widths, else balanced 2-button row underneath.
        let (full, _) = self.title_tracking_words();
        let mut words: Vec<f32> = vec![Self::title_word_dp(first)];
        if keeps {
            words.push(Self::title_word_dp("Download"));
        }
        words.push(Self::title_word_dp(&full));
        words.push(info_dp);
        let pad = 8.0;
        let needs: Vec<f32> = words.iter().map(|w| (2.0 * pad + 26.0 + w) * d + slack).collect();
        let total: f32 = needs.iter().sum::<f32>() + gap * (needs.len() as f32 - 1.0);
        if total <= lw {
            let extra = (lw - total) / needs.len() as f32;
            let mut x = x0;
            let mut rects: Vec<Rect> = Vec::new();
            for n in &needs {
                rects.push(Rect::new(x, y, n + extra, h));
                x += n + extra + gap;
            }
            let info = rects.pop().unwrap_or_default();
            let tracking = rects.pop().unwrap_or_default();
            let download = if keeps { rects.pop().unwrap_or_default() } else { Rect::new(x0, y + h, 0.0, 0.0) };
            let library = rects.pop().unwrap_or_default();
            return TitleButtons { library, download, tracking, info, short: false, bottom: y + h };
        }
        let row2_y = pair_bottom + gap;
        let (tracking, info) = Self::title_two_buttons_with(x0, row2_y, lw, h, &full, info_word, d, slack);
        let bottom = (tracking.y + tracking.h).max(info.y + info.h);
        TitleButtons { library, download, tracking, info, short: false, bottom }
    }

    /// The two buttons in a column `lw` wide: equal halves when both fit, else the wider takes
    /// what it needs and the other the rest, else they stack. The words are never cut.
    #[allow(dead_code)]
    pub(crate) fn title_two_buttons(x0: f32, y: f32, lw: f32, h: f32, first: &str, second: &str, d: f32) -> (Rect, Rect) {
        Self::title_two_buttons_with(x0, y, lw, h, first, second, d, 0.0)
    }

    /// The same with `slack` pixels of room asked for on each button's need (a narrow pane
    /// stacks them sooner rather than cut a word).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn title_two_buttons_with(x0: f32, y: f32, lw: f32, h: f32, first: &str, second: &str, d: f32, slack: f32) -> (Rect, Rect) {
        let gap = 12.0 * d;
        let half = (lw - gap) * 0.5;
        let (n1, n2) = (Self::title_button_need(first, d) + slack, Self::title_button_need(second, d) + slack);
        if n1 <= half && n2 <= half {
            return (Rect::new(x0, y, half, h), Rect::new(x0 + half + gap, y, half, h));
        }
        if n1 + n2 + gap <= lw {
            let w1 = if n1 > half { n1 } else { lw - gap - n2 };
            return (Rect::new(x0, y, w1, h), Rect::new(x0 + w1 + gap, y, lw - gap - w1, h));
        }
        (Rect::new(x0, y, lw, h), Rect::new(x0, y + h + gap, lw, h))
    }

    /// How many columns the chapter list has now, and how wide each is.
    pub fn title_cols(&self) -> (usize, f32) {
        if self.title_flow_on() {
            let f = self.title_flow();
            return (f.cols, f.col_w);
        }
        // Classic's right pane beside the left one, on a computer.
        let d = self.density;
        if self.screen != Screen::MangaDetail || !self.detail_is_two_pane() {
            return (1, self.width);
        }
        self.chapter_cols_for(self.width - self.detail_left_pane_w() - d)
    }

    /// Classic's two-pane page: chapter row `i`'s column cell `(left, width, top from the list's top)`.
    pub fn classic_chapter_cell(&self, i: usize) -> (f32, f32, f32) {
        let d = self.density;
        let ch_h = 60.0 * d;
        let ch_x = self.detail_left_pane_w() + d;
        let (cols, col_w) = self.title_cols();
        // Down the first column, then the second.
        let lines = self.visible_detail_chapters().len().div_ceil(cols.max(1)).max(1);
        let (line, col) = (i % lines, i / lines);
        let gap = if cols > 1 { ui_flow::GAP_DP * d } else { 0.0 };
        (ch_x + col as f32 * (col_w + gap), col_w, line as f32 * ch_h)
    }

    /// How many rows stand in each column of the flow's card (the rows fill down a column, then the next).
    pub fn title_col_lines(f: &TitleFlow) -> usize {
        ((f.card.h / f.row_h.max(1.0)).round() as usize).max(1)
    }

    /// Row `i`'s cell: down the first column, then the next, newest first.
    pub fn title_cell_in(f: &TitleFlow, i: usize) -> Rect {
        let lines = Self::title_col_lines(f);
        let (line, col) = (i % lines, i / lines);
        Rect::new(f.card.x + col as f32 * (f.col_w + f.gap), f.card.y + line as f32 * f.row_h, f.col_w, f.row_h)
    }

    /// The row at (x, y) among the rows shown.
    pub fn title_row_at(&self, x: f32, y: f32) -> Option<usize> {
        let f = self.title_flow();
        let first = self.title_row_rect(0)?;
        if x < f.card.x || x >= f.card.x + f.card.w || y < first.y || y < self.header_bottom() {
            return None;
        }
        let line = ((y - first.y) / first.h) as usize;
        let lines = Self::title_col_lines(&f);
        // Which column: none in the gap between two.
        let col = ((x - f.card.x) / (f.col_w + f.gap)) as usize;
        if f.cols > 1 && (col >= f.cols || x - f.card.x - col as f32 * (f.col_w + f.gap) >= f.col_w) {
            return None;
        }
        let row = col.min(f.cols - 1) * lines + line;
        (line < lines && row < self.title_rows().len()).then_some(row)
    }

    // ---- loading and failing ----

    /// The placeholders, as the boards have them: the cover, two name bars, two small lines,
    /// the main button, two buttons, two text bars, the card, and two bars in each of four
    /// rows. The first is the cover.
    pub fn title_skeleton(&self) -> [Rect; 19] {
        if self.desk_title() || self.title_two_pane() {
            return self.desk_title_skeleton();
        }
        let d = self.density;
        let f = self.title_flow();
        let col = f.name;
        let bar = |frac: f32, y: f32, h: f32| Rect::new(col.x, col.y + y * d, col.w * frac, h * d);
        let mut y = f.cover.y + f.cover.h + 16.0 * d;
        let main = Rect::new(f.cover.x, y, self.width - 2.0 * f.cover.x, gp::BTN_MAIN_DP * d);
        y += main.h + 12.0 * d;
        let half = (main.w - 12.0 * d) * 0.5;
        let b1 = Rect::new(main.x, y, half, gp::BTN_STAND_DP * d);
        let b2 = Rect::new(main.x + half + 12.0 * d, y, half, gp::BTN_STAND_DP * d);
        y += b1.h + 20.0 * d;
        let t1 = Rect::new(main.x, y, main.w * 0.95, 14.0 * d);
        let t2 = Rect::new(main.x, y + 14.0 * d + 10.0 * d, main.w * 0.70, 14.0 * d);
        let card = Rect::new(main.x, t2.y + t2.h + 32.0 * d, main.w, 4.0 * f.row_h);
        let mut out = [Rect::default(); 19];
        out[0] = f.cover;
        out[1] = bar(0.90, 4.0, 20.0);
        out[2] = bar(0.60, 32.0, 20.0);
        out[3] = bar(0.70, 66.0, 13.0);
        out[4] = bar(0.45, 87.0, 13.0);
        out[5] = main;
        out[6] = b1;
        out[7] = b2;
        out[8] = t1;
        out[9] = t2;
        out[10] = card;
        let inner = card.w - 2.0 * gp::ROW_PAD_X_DP * d;
        for k in 0..4 {
            let ry = card.y + k as f32 * f.row_h;
            out[11 + 2 * k] = Rect::new(card.x + gp::ROW_PAD_X_DP * d, ry + (f.row_h - 34.0 * d) * 0.5, inner * 0.40, 14.0 * d);
            out[12 + 2 * k] = Rect::new(card.x + gp::ROW_PAD_X_DP * d, ry + (f.row_h - 34.0 * d) * 0.5 + 22.0 * d, inner * 0.25, 12.0 * d);
        }
        out
    }

    /// The failed page's headline and what to do, from what went wrong.
    /// The computer's placeholders: the cover, two name bars, two small lines, the main button
    /// and the two buttons under it at the left; two text bars and the card with its rows at
    /// the right. Same order as the phone's.
    fn desk_title_skeleton(&self) -> [Rect; 19] {
        let d = self.density;
        let f = self.title_flow();
        let (lw, gap) = self.title_pane_split();
        let x0 = f.cover.x;
        let bar = |x: f32, w: f32, y: f32, h: f32| Rect::new(x, y, w, h * d);
        let ny = f.name.y;
        let mut y = ny + 2.0 * TITLE_NAME_LINE_DP * d + 7.0 * d + 2.0 * gp::ROW_DESC_LINE_DP * d + 16.0 * d;
        let main = Rect::new(x0, y, lw, gp::BTN_MAIN_DP * d);
        y += main.h + 12.0 * d;
        let half = (lw - 12.0 * d) * 0.5;
        let b1 = Rect::new(x0, y, half, gp::BTN_STAND_DP * d);
        let b2 = Rect::new(x0 + half + 12.0 * d, y, half, gp::BTN_STAND_DP * d);
        let x1 = x0 + lw + gap;
        let w1 = (self.width - x0 - x1).max(1.0);
        let top = f.cover.y;
        let t1 = bar(x1, w1 * 0.95, top, 14.0);
        let t2 = bar(x1, w1 * 0.70, top + 24.0 * d, 14.0);
        let card = Rect::new(x1, t2.y + t2.h + 32.0 * d, w1, 4.0 * f.row_h);
        let mut out = [Rect::default(); 19];
        out[0] = f.cover;
        out[1] = bar(x0, lw * 0.90, ny + 4.0 * d, 20.0);
        out[2] = bar(x0, lw * 0.60, ny + 32.0 * d, 20.0);
        out[3] = bar(x0, lw * 0.70, ny + 66.0 * d, 13.0);
        out[4] = bar(x0, lw * 0.45, ny + 87.0 * d, 13.0);
        out[5] = main;
        out[6] = b1;
        out[7] = b2;
        out[8] = t1;
        out[9] = t2;
        out[10] = card;
        let inner = card.w - 2.0 * gp::ROW_PAD_X_DP * d;
        for k in 0..4 {
            let ry = card.y + k as f32 * f.row_h;
            out[11 + 2 * k] = Rect::new(card.x + gp::ROW_PAD_X_DP * d, ry + (f.row_h - 34.0 * d) * 0.5, inner * 0.40, 14.0 * d);
            out[12 + 2 * k] = Rect::new(card.x + gp::ROW_PAD_X_DP * d, ry + (f.row_h - 34.0 * d) * 0.5 + 22.0 * d, inner * 0.25, 12.0 * d);
        }
        out
    }

    pub fn title_error_words(&self) -> Option<(String, String)> {
        let raw = self.detail_error.as_deref()?;
        let m = self.detail_manga.as_ref();
        let site = m.map_or_else(|| "The site".to_string(), |m| self.source_name_or(m.source_id));
        let tip = site_error_tip(raw, &site);
        Some(("Couldn't load this title".to_string(), tip))
    }

    fn source_name_or(&self, source_id: i64) -> String {
        self.resolve_source_info(source_id)
            .map(|s| s.name.clone())
            .filter(|n| !n.is_empty())
            .or_else(|| self.backup_source_names.get(&source_id).cloned())
            .or_else(|| crate::addons::torrentio_source_name(source_id))
            .or_else(|| self.repo_source_entry(source_id).map(|(n, _)| n))
            .unwrap_or_else(|| "The site".to_string())
    }

    /// The failed page: an icon, a headline, the help, Try again (the main button) and
    /// Open in browser. The same parts as the empty Library.
    pub fn title_error_layout(&self) -> Option<EmptyLayout> {
        if self.screen != Screen::MangaDetail || self.title_body() != TitleBody::Failed {
            return None;
        }
        let d = self.density;
        let top = self.header_bottom() - HEADER_REST_DP * d;
        let chars = self.title_error_words().map_or(0, |(_, t)| t.chars().count());
        let per_line = ((self.content_width() - 4.0 * gp::SIDE_DP * d) / d / 7.0).max(10.0);
        let lines = ((chars as f32 / per_line).ceil() as usize).clamp(1, 3);
        Some(EmptyLayout::build(self.content_left(), self.content_width(), top + 96.0 * d, d, lines, gp::BTN_MAIN_DP, gp::BTN_STAND_DP))
    }

    pub fn title_switch_button(&self, layout: &EmptyLayout) -> Option<Rect> {
        let m = self.detail_manga.as_ref()?;
        if !m.in_library || m.source_id == LOCAL_SOURCE_ID || m.is_private { return None; }
        self.extra_empty_button(layout)
    }

    /// A tap on the failed page: Try again asks the site again; Open in browser opens the
    /// title's page. True when the tap was one of those.
    pub(crate) fn title_error_tap(&mut self, x: f32, y: f32) -> bool {
        let Some(e) = self.title_error_layout() else { return false };
        if e.open.contains(x, y) {
            self.refresh_detail_manga();
            true
        } else if e.second.contains(x, y) {
            self.open_detail_website();
            true
        } else if self.title_switch_button(&e).is_some_and(|b| b.contains(x, y)) {
            if let Some(m) = self.detail_manga.clone() {
                self.start_migrate_for_manga(m);
            }
            true
        } else {
            false
        }
    }

    // ---- taps ----

    /// A tap on the page below the header, on the glass phone: the same rectangles the
    /// drawing uses.
    pub(crate) fn title_flow_tap(&mut self, x: f32, y: f32, now_ms: u64, db: &MangaDb) {
        match self.title_body() {
            TitleBody::Failed => {
                self.title_error_tap(x, y);
                return;
            }
            TitleBody::Loading => return,
            TitleBody::Content => {}
        }
        let f = self.title_flow();
        if f.main.is_some_and(|m| m.contains(x, y)) {
            if let (Some(m), Some((chs, target))) = (self.detail_manga.clone(), self.detail_fab_target()) {
                self.open_reader(m, chs, target);
            }
            return;
        }
        if f.library.contains(x, y) {
            self.toggle_detail_library(db);
            return;
        }
        if f.download.contains(x, y) {
            self.open_title_menu(TitleMenu::Download);
            return;
        }
        if f.third.w > 0.0 && f.third.contains(x, y) {
            self.open_tracking_sheet(db);
            return;
        }
        if f.info.w > 0.0 && f.info.contains(x, y) {
            self.open_title_info_modal(db);
            return;
        }
        if f.filter.contains(x, y) {
            self.open_title_menu(TitleMenu::Filter);
            return;
        }
        if f.desc.is_some_and(|r| r.contains(x, y)) {
            if f.desc_folds || self.detail_desc_expanded {
                self.detail_desc_expanded = !self.detail_desc_expanded;
            }
            return;
        }
        if let Some((rect, name)) = self.title_author_hits().into_iter().find(|(r, _)| r.contains(x, y)) {
            self.open_title_search(name, true, rect);
            return;
        }
        if self.title_less_hit().is_some_and(|r| r.contains(x, y)) {
            self.detail_desc_expanded = false;
            return;
        }
        if let Some((rect, hit)) = self.title_chip_hits().into_iter().find(|(r, _)| r.contains(x, y)) {
            match hit {
                ChipHit::Tag(tag) => self.open_title_search(tag, false, rect),
                ChipHit::More(_) => self.detail_desc_expanded = true,
                ChipHit::Less => self.detail_desc_expanded = false,
            }
            return;
        }
        let Some(i) = self.title_row_at(x, y) else { return };
        let (Some(g), Some(ch)) = (self.title_row_geom(i), self.title_rows().get(i).cloned()) else { return };
        if g.end.is_some_and(|e| e.contains(x, y)) {
            self.on_download_button(&ch, db, now_ms);
        } else if g.translate.is_some_and(|t| t.contains(x, y)) {
            self.on_translate_button(&ch, db, now_ms);
        } else {
            let chapters = self.deduped_detail_chapters();
            if let (Some(idx), Some(m)) = (chapters.iter().position(|c| c.id == ch.id && c.url == ch.url), self.detail_manga.clone()) {
                self.open_reader(m, chapters, idx);
            }
        }
    }

    // ---- download choices ----

    /// The chapters each choice would download, oldest first, from the reading position: the
    /// furthest chapter read. "Next" is what comes after it.
    fn dl_targets(&self, choice: DlChoice) -> Vec<ChapterItem> {
        let list = self.deduped_detail_chapters();
        // `list` is newest first: a smaller index is a chapter further on.
        let position = list.iter().position(|c| c.read).unwrap_or(list.len());
        let after = || list[..position].iter().rev().filter(|c| !c.read).cloned();
        match choice {
            DlChoice::Next => after().take(1).collect(),
            DlChoice::NextFive => after().take(5).collect(),
            DlChoice::AllUnread => list.iter().rev().filter(|c| !c.read).cloned().collect(),
            DlChoice::All => list.iter().rev().cloned().collect(),
            DlChoice::Pick => Vec::new(),
        }
    }

    /// The five lines of the sheet, with their words and whether they can be used.
    pub fn dl_choices(&self) -> Vec<DlChoiceRow> {
        let anime = self.detail_manga.as_ref().is_some_and(|m| m.kind == 1);
        let list = self.deduped_detail_chapters();
        let next = self.dl_targets(DlChoice::Next);
        let five = self.dl_targets(DlChoice::NextFive);
        let unread = self.dl_targets(DlChoice::AllUnread).len();
        let nothing_after = || match list.iter().find(|c| c.read) {
            Some(c) => crate::i18n::interpolate(self.tr("Nothing after {name}"), &[("name", &c.name)]),
            None => (if anime { self.tr("No episodes yet") } else { self.tr("No chapters yet") }).to_string(),
        };
        let count = |n: usize| {
            let unit = if anime { self.tr("episodes") } else { self.tr("chapters") };
            crate::i18n::interpolate(self.tr("{count} {unit}"), &[("count", &n.to_string()), ("unit", unit)])
        };
        let row = |choice, title: String, sub: String, enabled| DlChoiceRow { choice, title, sub, enabled };
        vec![
            row(DlChoice::Next, (if anime { self.tr("Next episode") } else { self.tr("Next chapter") }).to_string(), next.first().map_or_else(nothing_after, |c| c.name.clone()), !next.is_empty()),
            row(
                DlChoice::NextFive,
                (if anime { self.tr("Next 5 episodes") } else { self.tr("Next 5 chapters") }).to_string(),
                match (five.first(), five.last()) {
                    (Some(a), Some(b)) if five.len() > 1 => range_words(&a.name, &b.name),
                    (Some(a), _) => a.name.clone(),
                    _ => nothing_after(),
                },
                !five.is_empty(),
            ),
            row(DlChoice::AllUnread, (if anime { self.tr("All unwatched") } else { self.tr("All unread") }).into(), if unread == 0 { self.tr("Nothing unread").into() } else { count(unread) }, unread > 0),
            row(DlChoice::All, (if anime { self.tr("All episodes") } else { self.tr("All chapters") }).into(), if list.is_empty() { (if anime { self.tr("No episodes yet") } else { self.tr("No chapters yet") }).into() } else { count(list.len()) }, !list.is_empty()),
            row(DlChoice::Pick, (if anime { self.tr("Pick episodes…") } else { self.tr("Pick chapters…") }).into(), String::new(), true),
        ]
    }

    /// The sheet's rectangles. Only on a phone, only while the Download list is open.
    pub fn dl_sheet(&self) -> Option<DlSheet> {
        if (!self.phone_layout() && !self.desk_title()) || self.title_menu != Some(TitleMenu::Download) {
            return None;
        }
        let d = self.density;
        let row_h = gp::ROW_MIN_TWO_DP * d;
        let rows_h = 5.0 * row_h;
        // It floats 8 dp above the bottom safe area so the sheet and its button always clear
        // gesture bars, home indicators, and 3-button bars alike.
        let lift = self.bot_ins;
        if self.modern() && !self.desk_title() {
            // Modern on a phone: the kit's sheet, 8 in from the sides with its header on top.
            let mut sheet = gp::bottom_sheet(self.width, self.height - lift - gp::SHEET_BOTTOM_DP * d, rows_h + 8.0 * d, 520.0, d);
            sheet.y += self.sheet_drag_offset(ModalKind::DownloadSheet);
            let bar = gp::sheet_bar(sheet, d);
            let top = sheet.y + gp::SHEET_BAR_DP * d;
            let mut rows = [Rect::default(); 5];
            for (i, r) in rows.iter_mut().enumerate() {
                *r = Rect::new(sheet.x, top + i as f32 * row_h, sheet.w, row_h);
            }
            return Some(DlSheet { sheet, rows, cancel: bar.close, bar: Some(bar) });
        }
        let mut sheet = gp::sheet(self.width, self.height - lift, rows_h, d);
        if self.desk_title() || self.pop_glass() {
            // A computer, or the glass look on a phone: the same list, hung from the Download
            // button (above it when there is no room under it) instead of the bottom edge, and
            // grown out of that button.
            let b = self.title_flow().download;
            let w = (380.0 * d).min(self.width - 16.0 * d);
            let x = b.x.min(self.width - w - 8.0 * d).max(8.0 * d);
            let mut y = b.y + b.h + 8.0 * d;
            let limit = self.height - lift - 8.0 * d;
            if y + sheet.h > limit {
                let above = b.y - sheet.h - 8.0 * d;
                // Above the button if it fits there; else as high as the screen allows, over
                // the button (the list grows out of it all the same).
                y = if above >= self.top_ins + 8.0 * d { above } else { (limit - sheet.h).max(8.0 * d) };
            }
            sheet = Rect::new(x, y, w, sheet.h);
        } else {
            sheet.y += self.sheet_drag_offset(ModalKind::DownloadSheet);
        }
        let top = gp::sheet_rows_top(sheet, d);
        let mut rows = [Rect::default(); 5];
        for (i, r) in rows.iter_mut().enumerate() {
            *r = Rect::new(sheet.x, top + i as f32 * row_h, sheet.w, row_h);
        }
        Some(DlSheet { sheet, rows, cancel: gp::sheet_cancel(sheet, rows_h, d), bar: None })
    }

    /// The choices as they were when the sheet opened (what is drawn and what a tap means).
    pub fn dl_rows(&self) -> Arc<Vec<DlChoiceRow>> {
        match &self.dl_snapshot {
            Some(s) => s.clone(),
            None => Arc::new(self.dl_choices()),
        }
    }

    /// A tap while the sheet is open.
    pub(crate) fn dl_sheet_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some(sh) = self.dl_sheet() else { return };
        if sh.cancel.contains(x, y) || !sh.sheet.contains(x, y) {
            self.close_title_menu();
            return;
        }
        let rows = self.dl_rows();
        if let Some(i) = sh.rows.iter().position(|r| r.contains(x, y)) {
            if rows.get(i).is_some_and(|r| r.enabled) {
                let c = rows[i].choice;
                self.pick_dl_choice(c, db);
            }
        }
    }

    /// One of the sheet's lines: queues what it names through the normal download path.
    pub fn pick_dl_choice(&mut self, choice: DlChoice, _db: &MangaDb) {
        self.close_title_menu();
        if choice == DlChoice::Pick {
            self.keeping_rows_still(|s| s.chapter_selection = Some(ChapterSelection { keep: true, ..Default::default() }));
            return;
        }
        let targets = self.dl_targets(choice);
        if targets.is_empty() {
            self.toast(self.tr("Nothing to download"));
            return;
        }
        self.download_chapters(&targets);
    }

    /// Sends `list` to the downloader one by one (those already downloaded or going are
    /// skipped) and says how many started. Returns that number.
    pub(crate) fn download_chapters(&mut self, list: &[ChapterItem]) -> usize {
        let Some(m) = self.detail_manga.as_ref() else { return 0 };
        let anime = m.kind == 1;
        if m.source_id == LOCAL_SOURCE_ID {
            self.toast(self.tr("Local chapters are already on device"));
            return 0;
        }
        if !Self::source_keeps_files(m.source_id) {
            return 0;
        }
        if !self.has_installed_source(m.source_id) {
            self.toast(self.tr("Extension not installed"));
            return 0;
        }
        let before = self.downloading_chapters.len();
        for c in list {
            self.queue_chapter_download(c);
        }
        let n = self.downloading_chapters.len().saturating_sub(before);
        if n == 0 {
            self.toast(self.tr("Already downloaded"));
        } else if n > 1 {
            let tpl = if anime { self.tr("Downloading {n} episodes...") } else { self.tr("Downloading {n} chapters...") };
            self.toast(crate::i18n::interpolate(tpl, &[("n", &n.to_string())]));
        }
        n
    }

    /// Closes the open list (the sheet's lines are forgotten with it).
    pub fn close_title_menu_for_tests(&mut self) {
        self.close_title_menu();
    }

    /// Closes the open list at once (leaving the page, say); a tap closes it with
    /// `close_title_menu_animated`, which lets the menu shrink back into its button.
    pub(crate) fn close_title_menu(&mut self) {
        self.title_menu = None;
        self.title_search = None;
        self.dl_snapshot = None;
        self.menu_ghost = None;
        self.motion.menu.x = 0.0;
        self.motion.menu.v = 0.0;
        self.motion.menu.to = 0.0;
    }

    // ---- the tray ----

    /// The tray takes the tab bar's place while chapters are picked.
    pub fn title_tray_on(&self) -> bool {
        self.title_flow_on() && self.selecting_chapters()
    }

    /// "12 selected", made once per count.
    pub fn selected_words(&self) -> Arc<str> {
        let n = self.selected_count();
        let mut c = self.sel_words.borrow_mut();
        if c.0 != n || c.1.is_empty() {
            *c = (n, Arc::from(crate::i18n::interpolate(self.tr("{n} selected"), &[("n", &n.to_string())])));
        }
        c.1.clone()
    }

    /// An action that can do something for what is picked now; the rest are dim.
    pub fn selection_enabled(&self, a: SelAction) -> bool {
        let mut picked = self.detail_chapters.iter().filter(|c| self.chapter_is_selected(c.id)).peekable();
        if picked.peek().is_none() {
            return false;
        }
        match a {
            SelAction::MarkRead | SelAction::MarkUnread | SelAction::EarlierRead => true,
            SelAction::Download => picked.any(|c| c.downloaded_path.is_empty() && !self.downloading_chapters.contains_key(&c.id)),
            SelAction::DeleteDownloads => picked.any(|c| !c.downloaded_path.is_empty()),
        }
    }

    // ---- the menu ----

    /// The glass menu's place: the header's More button, or the filter box.
    pub(crate) fn title_glass_menu_rect(&self, n: usize, rules: usize) -> Option<Rect> {
        let d = self.density;
        let menu = self.title_menu?;
        let base_w = if menu == TitleMenu::More { 332.0 } else { 276.0 };
        let w = (base_w * d).min(self.width - 2.0 * gp::SIDE_DP * d);
        match menu {
            TitleMenu::More | TitleMenu::TranslateFrom => {
                // A computer's capsule is Refresh and More: the list hangs from the last.
                // The finished menu covers the capsule it grew from: their top right corners
                // are together (the capsule turns into the menu).
                let hr = self.header_rects();
                if let Some(t) = hr.trailing {
                    return Some(gp::menu(t.x + t.w - w, t.y, w, n, rules, d));
                }
                let b = hr.boxes[hr.n_boxes.saturating_sub(1)];
                Some(gp::menu(self.width - gp::SIDE_DP * d - w, b.y + b.h + 8.0 * d, w, n, rules, d))
            }
            TitleMenu::Filter => {
                let f = self.title_flow().filter;
                let h = gp::menu(0.0, 0.0, w, n, rules, d).h;
                let mut y = f.y + f.h + 4.0 * d;
                if y + h > self.height - self.bot_ins - 8.0 * d {
                    y = (f.y - h - 4.0 * d).max(self.top_ins + 8.0 * d);
                }
                Some(gp::menu(self.width - gp::SIDE_DP * d - w, y, w, n, rules, d))
            }
            TitleMenu::Search => {
                let h = gp::menu(0.0, 0.0, w, n, rules, d).h;
                let b = self.title_search_box(w, h)?;
                Some(gp::menu(b.x, b.y, w, n, rules, d))
            }
            TitleMenu::Download => None,
        }
    }

    /// Mark all read: every chapter of the title.
    pub(crate) fn mark_all_chapters_read(&mut self, db: &MangaDb) {
        let ids: Vec<i64> = self.detail_chapters.iter().filter(|c| !c.read).map(|c| c.id).collect();
        let anime = self.detail_manga.as_ref().is_some_and(|m| m.kind == 1);
        if ids.is_empty() {
            self.toast(if anime { self.tr("Everything is already watched") } else { self.tr("Everything is already read") });
            return;
        }
        let _ = db.set_chapters_read(&ids, true);
        if let Some(m) = self.detail_manga.as_ref() {
            self.detail_chapters = db.list_chapters(m.id).unwrap_or_else(|_| self.detail_chapters.clone());
        }
        self.reload_library_after_marks(db);
        let n = ids.len();
        let msg = match (anime, n) {
            (true, 1) => self.tr("Marked 1 episode watched").into(),
            (false, 1) => self.tr("Marked 1 chapter read").into(),
            (true, n) => crate::i18n::interpolate(self.tr("Marked {n} episodes watched"), &[("n", &n.to_string())]),
            (false, n) => crate::i18n::interpolate(self.tr("Marked {n} chapters read"), &[("n", &n.to_string())]),
        };
        self.toast(msg);
        self.maybe_auto_sync(db);
    }

    /// Search every source for this title's name.
    pub(crate) fn find_on_other_sites(&mut self) {
        if let Some(t) = self.detail_manga.as_ref().map(|m| m.title.clone()) {
            self.start_global_search(t);
        }
    }

    /// Take the title out of the library (what the In library button does when it is on).
    pub(crate) fn remove_detail_from_library(&mut self, db: &MangaDb) {
        if self.title_library_on() {
            self.toggle_detail_library(db);
        }
    }

    /// The category list for this title (the glass phone's "Add to category").
    pub(crate) fn add_detail_to_category(&mut self) {
        let Some(m) = self.detail_manga.clone() else { return };
        // The list grows out of the More button, which offered it.
        let hr = self.header_rects();
        let from = hr.trailing.unwrap_or(hr.boxes[hr.n_boxes.saturating_sub(1)]);
        self.open_category_list_for(m, from);
    }
}

/// A site's trouble in words, for the failed page: what to do next.
pub fn site_error_tip(raw: &str, site: &str) -> String {
    let e = raw.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| e.contains(w));
    if raw.contains("isn't installed") {
        raw.to_string()
    } else if has(&["rate limit", "too many requests", "http 429"]) {
        format!("{site} asked the app to slow down. Wait a few seconds, then try again.")
    } else if has(&["http 403", "http 503", "cloudflare", "captcha", "(403)", "(503)"]) {
        format!("{site} is blocking the app right now. Open it in the browser once to get past its check, then try again.")
    } else if has(&["failed to connect", "timeout", "timed out", "unable to resolve", "unknownhost", "no address associated", "connection refused", "connection reset", "network is unreachable", "dns"]) {
        format!("{site} didn't answer. Check your connection, or try again in a minute.")
    } else {
        format!("{site} didn't load. Try again, or open it in the browser to see whether it works there.")
    }
}
