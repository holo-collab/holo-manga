//! The History tab: entries under a heading per day ("Today", "Yesterday", then dates), the
//! time each was read, and a cross that removes one entry, with Undo. On the glass page the
//! rows are the boards' (a 44 by 66 cover, the chapter, page and time, an X), the trash asks
//! before it clears, and a removed row goes at once with a pill that has Undo.

use super::glass_parts as gp;
use super::*;

/// One line of the History list: a day's heading, or an entry (its index in `history`).
#[derive(Clone, Debug, PartialEq)]
pub enum HistoryRow {
    Header(String),
    Item(usize),
}

/// The question the trash asks before it clears a side's history.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryDialog {
    pub count: usize,
    pub title: String,
    pub text: String,
    /// The red button's word.
    pub go: String,
    /// Set when the question is about removing this extension (by package), not clearing history.
    pub ext_pkg: Option<String>,
    /// Set when the question is about taking this library title out of the library.
    pub library_id: Option<i64>,
    /// Set when the question is about deleting this category.
    pub category_id: Option<i64>,
    /// Set when the red button runs one of the wipes that used to wait for a second tap.
    pub confirm: Option<Confirm>,
}

/// What the red button does for the wipes the shared question asks about.
#[derive(Clone, Debug, PartialEq)]
pub enum Confirm {
    /// The history of the side shown (`false`), or all of it (`true`).
    ClearHistory { everything: bool },
    /// Every downloaded chapter and episode.
    ClearDownloads,
    /// One chapter's download, by chapter id.
    DeleteDownload(i64),
    /// The downloads of these chapters, picked on a title page.
    DeleteSelectedDownloads(Vec<i64>),
    /// These titles leave the library: a held cover, or the ones picked in the tray.
    RemoveTitles { ids: Vec<i64>, picked: bool },
    /// Download and install the pending app release.
    InstallAppUpdate,
    /// Open the pending app release page in the system browser.
    OpenAppRelease,
    /// Restart the app to launch a staged self-update.
    RestartApp,
    /// Clear all recorded reading/watching statistics (synced via reset watermark).
    ResetStatistics,
}

/// "Pick up where you left off": how many titles, and a card's size (dp): 12 in, a 52 by 78
/// cover, the words and a Continue button of 34 high.
pub const PICKUPS_MAX: usize = 3;
const PICKUP_H_DP: f32 = 108.0;
const PICKUP_COVER_W_DP: f32 = 52.0;
const PICKUP_COVER_H_DP: f32 = 78.0;

/// One card of the side column, in screen positions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickupCard {
    /// Its place in `history_pickups`.
    pub idx: usize,
    pub card: Rect,
    pub thumb: Rect,
    pub text_x: f32,
    pub text_w: f32,
    pub button: Rect,
}

/// The side column: its label, the cards and where the last one ends.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryPickups {
    pub label: Rect,
    pub bottom: f32,
    pub cards: Vec<PickupCard>,
}

/// The glass row: 12 above, the 66 cover, 12 below.
const GLASS_ROW_H: f32 = gp::THUMB_ROW_DP;
/// The most a History row is wide on a tablet or a wide window (dp).
const ROW_MAX_DP: f32 = 820.0;

/// The History list made ready to draw: rows by position from the list top (before scrolling,
/// and before the header), with the day labels made once.
pub struct HistoryView {
    pub rows: Vec<(f32, f32, HistoryRow)>,
    /// Each row's `(left, width)` across the page, in step with `rows`.
    pub frames: Vec<(f32, f32)>,
    pub columns: usize,
}

/// One line of the History list with its place across the page (screen positions).
#[derive(Clone, Debug, PartialEq)]
pub struct HistCell {
    pub y: f32,
    pub h: f32,
    pub row: HistoryRow,
    pub x: f32,
    pub w: f32,
}

impl AppState {
    /// How many columns History's cards flow into and how wide each is (the room less the
    /// glass page's margins). One column unless the wide touch layout has room.
    pub fn history_columns(&self) -> (usize, f32) {
        let (_, inner) = self.history_list_room();
        if self.wide_touch() && self.screen == Screen::Main(MainTab::History) {
            return ui_flow::touch_columns(inner, self.density);
        }
        // A computer in the Modern look: as many columns of comfortable width as fit.
        if self.desktop && self.modern() && self.side_frame() > 0.0 && self.glass_page() && self.screen == Screen::Main(MainTab::History) {
            return ui_flow::flow(inner, ui_flow::COMFORT_COL_MIN_DP * self.density, ui_flow::GAP_DP * self.density);
        }
        (1, inner)
    }

    /// The list with each line's place across the page.
    pub fn history_cells(&self) -> Vec<HistCell> {
        let d = self.density;
        let glass = self.glass_page();
        let (cols, col_w) = self.history_columns();
        let (hdr_h, row_h) = if glass { (gp::LABEL_H_DP * d, GLASS_ROW_H * d) } else { (36.0 * d, 72.0 * d) };
        let now = self.clock_ms as i64;
        // One column: the row's frame as it always was; columns: the room's.
        let (x0, inner_w) = if cols > 1 { self.history_list_room() } else { (self.content_left() + gp::SIDE_DP * d, (self.history_row_w() - 2.0 * gp::SIDE_DP * d).max(1.0)) };
        let gap = self.cols_gap();
        // The glass page's first label is 16 under the switch, which ends 6 above the header's bottom.
        let mut y = self.page_top() - self.scroll_y + if glass { 10.0 * d } else { 0.0 };
        let mut out = Vec::with_capacity(self.history.len() + 8);
        let mut last = None;
        let mut in_card = false;
        let mut in_line = 0usize;
        for (i, h) in self.history.iter().enumerate() {
            if !self.history_matches(h) {
                continue;
            }
            let day = (h.last_read_ms + self.tz_offset_ms).div_euclid(86_400_000);
            if last != Some(day) {
                if cols > 1 && !out.is_empty() {
                    // The day above ends: its unfinished line ends here, or its last full line's gap goes.
                    if in_line > 0 {
                        y += row_h;
                        in_line = 0;
                    } else {
                        y -= gap;
                    }
                }
                if glass && !out.is_empty() {
                    y += gp::LABEL_TOP_DP * d;
                }
                out.push(HistCell { y, h: hdr_h, row: HistoryRow::Header(self.day_heading(h.last_read_ms, now)), x: x0, w: inner_w });
                y += hdr_h;
                if glass {
                    y += gp::LABEL_BOTTOM_DP * d;
                }
                last = Some(day);
                in_card = false;
            }
            if cols > 1 {
                // Left to right, then down; every card is its own, a gap apart.
                out.push(HistCell { y, h: row_h, row: HistoryRow::Item(i), x: x0 + ui_flow::col_x(in_line, col_w, gap), w: col_w });
                in_line += 1;
                if in_line == cols {
                    y += row_h + gap;
                    in_line = 0;
                }
                continue;
            }
            // Rows of one card touch; the rule above all but the first is one dp.
            let h = if glass && in_card { row_h + d } else { row_h };
            out.push(HistCell { y, h, row: HistoryRow::Item(i), x: x0, w: inner_w });
            y += h;
            in_card = true;
        }
        out
    }

    /// The view for drawing, built again only when the entries, the day, the density or the
    /// look change. Scrolling does not touch it: add `page_top() - scroll_y` to each y.
    pub fn history_view(&mut self) -> std::sync::Arc<HistoryView> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.ui_language().hash(&mut h);
        (self.clock_ms as i64).div_euclid(60_000).hash(&mut h);
        (self.tz_offset_ms, self.density.to_bits(), self.glass_page(), self.width.to_bits(), self.history_columns().0).hash(&mut h);
        self.history_query.hash(&mut h);
        self.history.len().hash(&mut h);
        for e in &self.history {
            (e.chapter_id, e.last_read_ms).hash(&mut h);
        }
        let key = h.finish();
        if let Some((k, v)) = &self.history_view_cache {
            if *k == key {
                return v.clone();
            }
        }
        let shift = self.page_top() - self.scroll_y;
        let cells = self.history_cells();
        let frames = cells.iter().map(|c| (c.x, c.w)).collect();
        let rows = cells.into_iter().map(|c| (c.y - shift, c.h, c.row)).collect();
        let v = std::sync::Arc::new(HistoryView { rows, frames, columns: self.history_columns().0 });
        self.history_view_cache = Some((key, v.clone()));
        self.history_view_builds += 1;
        v
    }

    /// How wide History's rows are: the page's width, but never past 820 dp. On a computer
    /// the page is the one list column (see `ui_parts::list_column`), narrower than that.
    pub fn history_row_w(&self) -> f32 {
        if let Some((list, _, _)) = self.history_split() {
            // With the side column the list is its share of the page; the glass page's cards
            // stand in 16 dp from each side of the row.
            return list + if self.glass_page() { 2.0 * gp::SIDE_DP * self.density } else { 0.0 };
        }
        if self.history_columns().0 > 1 {
            return self.content_width();
        }
        self.content_width().min(ROW_MAX_DP * self.density)
    }

    /// The room History's cards have: the glass page's 16 dp margins each side, Classic's rows
    /// edge to edge.
    fn history_inner(&self) -> (f32, f32) {
        let d = self.density;
        if self.glass_page() {
            (self.content_left() + gp::SIDE_DP * d, (self.content_width() - 2.0 * gp::SIDE_DP * d).max(1.0))
        } else {
            (self.content_left(), self.content_width())
        }
    }

    /// Where History's rows have room: `(left, width)`, the page's cards less the pick-up column.
    fn history_list_room(&self) -> (f32, f32) {
        let (x, inner) = self.history_inner();
        match self.history_split() {
            Some((list, _, _)) => (x, list),
            None => (x, inner),
        }
    }

    /// On a wide window (a page at least 1100 dp of cards wide) the list takes about 62% and
    /// "Pick up where you left off" the rest: `(list width, gap, side width)`. None: the list alone.
    pub fn history_split(&self) -> Option<(f32, f32, f32)> {
        if !self.desktop || self.side_frame() <= 0.0 || self.screen != Screen::Main(MainTab::History) {
            return None;
        }
        if self.modern() {
            return ui_flow::history_split_modern(self.history_inner().1, self.density);
        }
        ui_flow::history_split(self.history_inner().1, self.density)
    }

    /// The list as drawn, in screen positions: `(y, height, row)`.
    pub fn history_layout(&self) -> Vec<(f32, f32, HistoryRow)> {
        self.history_cells().into_iter().map(|c| (c.y, c.h, c.row)).collect()
    }

    /// Sets the history from the database, and with it the few titles the side column offers.
    pub(crate) fn reload_history(&mut self, db: &MangaDb, kind: i32) {
        self.history = db.list_history(120, kind).unwrap_or_default();
        self.refresh_history_pickups_if_needed(db);
    }

    /// The side column can only be shown on a computer, in a window wide enough for it (or
    /// before the window's width is known).
    fn history_pickups_wanted(&self) -> bool {
        self.desktop && (self.window_width <= 0.0 || self.window_width / self.density.max(0.01) >= 1100.0)
    }

    /// Builds the side column's titles when they can be shown and the history they came from
    /// has changed (or they were never built); a narrow window or the phone builds none.
    pub fn refresh_history_pickups_if_needed(&mut self, db: &MangaDb) {
        if !self.history_pickups_wanted() {
            self.history_pickups.clear();
            self.history_pickups_key = None;
            return;
        }
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.kind(), self.history.len()).hash(&mut h);
        for e in &self.history {
            (e.manga_id, e.chapter_id, e.last_read_ms).hash(&mut h);
        }
        let key = h.finish();
        if self.history_pickups_key == Some(key) {
            return;
        }
        self.reload_history_pickups(db);
        self.history_pickups_key = Some(key);
    }

    /// The most recent titles in the history that still have something left, each saying where
    /// it carries on (a title read to its last chapter is left out).
    pub(crate) fn reload_history_pickups(&mut self, db: &MangaDb) {
        self.history_pickup_builds += 1;
        self.history_pickups.clear();
        let anime = self.kind() == 1;
        let mut seen = HashSet::new();
        for h in &self.history {
            if self.history_pickups.len() >= PICKUPS_MAX {
                break;
            }
            if !seen.insert(h.manga_id) {
                continue;
            }
            let Ok(Some(m)) = db.get_manga_by_id(h.manga_id) else { continue };
            let chs = db.list_chapters(m.id).unwrap_or_default();
            let Some(i) = chs.iter().position(|c| c.id == h.chapter_id) else { continue };
            let c = &chs[i];
            // The list is newest first, so the chapter after this one is at i - 1.
            let (target, label, progress) = if c.read {
                match i.checked_sub(1).map(|j| &chs[j]) {
                    Some(next) => (next.id, format!("Next: {}", next.name), 0.0),
                    None => continue,
                }
            } else if !anime && c.last_page_read > 0 && c.total_pages > 0 {
                let p = (c.last_page_read as f32 / c.total_pages as f32).clamp(0.0, 1.0);
                (c.id, format!("{} · {}% read", c.name, (p * 100.0).round() as i32), p)
            } else {
                (c.id, c.name.clone(), 0.0)
            };
            let title = m.title.clone();
            let line = format!("{title} · {label}");
            self.history_pickups.push(ContinueItem { manga: m, title, label, progress, chapter_id: target, line });
        }
    }

    /// "Pick up where you left off", in screen positions: the label's rectangle and a card
    /// for each title. None unless the page is wide enough for the side column and there is
    /// something to offer.
    pub fn history_pickup_layout(&self) -> Option<HistoryPickups> {
        let (list, gap, side) = self.history_split()?;
        if self.history_pickups.is_empty() || self.history_empty_page_hint() {
            return None;
        }
        let d = self.density;
        let glass = self.glass_page();
        let x = self.history_inner().0 + list + gap;
        let top = self.page_top() - self.scroll_y + if glass { 10.0 * d } else { 0.0 };
        let (label_h, after) = if glass { (gp::LABEL_H_DP, gp::LABEL_BOTTOM_DP) } else { (36.0, 0.0) };
        let label = Rect::new(x, top, side, label_h * d);
        let mut y = top + (label_h + after) * d;
        let mut cards = Vec::with_capacity(self.history_pickups.len());
        for idx in 0..self.history_pickups.len() {
            let card = Rect::new(x, y, side, PICKUP_H_DP * d);
            let thumb = Rect::new(x + 12.0 * d, y + (PICKUP_H_DP - PICKUP_COVER_H_DP) * 0.5 * d, PICKUP_COVER_W_DP * d, PICKUP_COVER_H_DP * d);
            let text_x = thumb.x + thumb.w + 12.0 * d;
            let button = Rect::new(text_x, y + (PICKUP_H_DP - 12.0 - 34.0) * d, 96.0 * d, 34.0 * d);
            cards.push(PickupCard { idx, card, thumb, text_x, text_w: (x + side - 12.0 * d - text_x).max(1.0), button });
            y += (PICKUP_H_DP + ui_flow::GAP_DP) * d;
        }
        Some(HistoryPickups { label, bottom: y - ui_flow::GAP_DP * d, cards })
    }

    /// True when there is nothing in the list (no side column then either).
    fn history_empty_page_hint(&self) -> bool {
        !self.history.iter().any(|h| self.history_matches(h))
    }

    /// Carries on reading (or watching) at pickup card `idx`.
    pub(crate) fn open_history_pickup(&mut self, idx: usize, on_cover: bool, db: &MangaDb) {
        let Some(item) = self.history_pickups.get(idx).cloned() else { return };
        if on_cover {
            self.open_manga_detail(item.manga, db);
            return;
        }
        let chs = db.list_chapters(item.manga.id).unwrap_or_default();
        match chs.iter().position(|c| c.id == item.chapter_id) {
            Some(ci) => self.open_reader(item.manga, chs, ci),
            None => self.open_manga_detail(item.manga, db),
        }
    }

    /// True when the typed search (if any) is in the entry's title or chapter name.
    pub(crate) fn history_matches(&self, e: &HistoryEntry) -> bool {
        let q = self.history_query.trim();
        q.is_empty() || super::ui_updates::contains_ci(&e.manga_title, q) || super::ui_updates::contains_ci(&e.chapter_name, q)
    }

    /// The day cards on the glass page: one rounded rectangle round each run of rows.
    pub fn history_cards(&self) -> Vec<Rect> {
        if self.history_columns().0 > 1 {
            // Wide: one card for each entry.
            return self.history_cells().into_iter().filter(|c| matches!(c.row, HistoryRow::Item(_))).map(|c| Rect::new(c.x, c.y, c.w, c.h)).collect();
        }
        let d = self.density;
        let (x, w) = (self.content_left() + gp::SIDE_DP * d, (self.history_row_w() - 2.0 * gp::SIDE_DP * d).max(1.0));
        let mut cards: Vec<Rect> = Vec::new();
        let mut open: Option<(f32, f32)> = None;
        for (y, h, row) in self.history_layout() {
            if matches!(row, HistoryRow::Item(_)) {
                open = Some((open.map_or(y, |(a, _)| a), y + h));
            } else if let Some((a, b)) = open.take() {
                cards.push(Rect::new(x, a, w, b - a));
            }
        }
        if let Some((a, b)) = open {
            cards.push(Rect::new(x, a, w, b - a));
        }
        cards
    }

    /// Where the parts of entry `i`'s glass row are. None off the glass page.
    pub fn history_row_parts(&self, i: usize) -> Option<UpdRowParts> {
        if !self.glass_page() {
            return None;
        }
        let c = self.history_cells().into_iter().find(|c| c.row == HistoryRow::Item(i))?;
        Some(self.history_parts_in(c.x, c.w, c.y, c.h))
    }

    /// The parts of the glass row at screen position `y`, `h` high (83 with the rule above).
    pub fn history_parts_at(&self, y: f32, h: f32) -> UpdRowParts {
        let d = self.density;
        let (x, w) = (self.content_left() + gp::SIDE_DP * d, (self.history_row_w() - 2.0 * gp::SIDE_DP * d).max(1.0));
        self.history_parts_in(x, w, y, h)
    }

    /// The same for the card `w` wide with its left edge at `x`.
    pub fn history_parts_in(&self, x: f32, w: f32, y: f32, h: f32) -> UpdRowParts {
        let d = self.density;
        let row = Rect::new(x, y + (h - GLASS_ROW_H * d), w, GLASS_ROW_H * d);
        let g = gp::row_grid(row, gp::RowLead::Slot, gp::RowEnd::Glyph, d);
        let lead = g.lead.unwrap_or_default();
        let thumb = Rect::new(lead.x, row.y + (row.h - 66.0 * d) * 0.5, 44.0 * d, 66.0 * d);
        UpdRowParts { row, thumb, text_x: g.text_x, text_w: g.text_w, end: g.end.unwrap_or_default() }
    }

    /// "21:04": when entry `i` was read, in local time.
    pub fn history_time(&self, i: usize) -> String {
        let Some(h) = self.history.get(i) else { return String::new() };
        let s = (h.last_read_ms + self.tz_offset_ms).div_euclid(1000).rem_euclid(86_400);
        format!("{:02}:{:02}", s / 3600, s / 60 % 60)
    }

    /// The row's grey line on the glass page: "Chapter 106 · page 3 · 11:48" (an anime has no
    /// page: "Episode 7 · 11:48"). Written into `buf`, so drawing allocates nothing.
    pub fn history_line_into(&self, i: usize, buf: &mut String) {
        use std::fmt::Write;
        buf.clear();
        let Some(h) = self.history.get(i) else { return };
        let s = (h.last_read_ms + self.tz_offset_ms).div_euclid(1000).rem_euclid(86_400);
        let (hh, mm) = (s / 3600, s / 60 % 60);
        if self.kind() == 1 {
            let _ = write!(buf, "{} · {hh:02}:{mm:02}", h.chapter_name);
        } else {
            let _ = write!(buf, "{} · page {} · {hh:02}:{mm:02}", h.chapter_name, h.last_page_read + 1);
        }
    }

    pub fn history_line(&self, i: usize) -> String {
        let mut s = String::new();
        self.history_line_into(i, &mut s);
        s
    }

    /// The cross at the end of entry `i`'s row.
    pub fn history_remove_rect(&self, i: usize) -> Option<Rect> {
        if let Some(p) = self.history_row_parts(i) {
            return Some(p.end);
        }
        let d = self.density;
        let (y, h, _) = self.history_layout().into_iter().find(|(_, _, r)| *r == HistoryRow::Item(i))?;
        let right = self.content_left() + self.history_row_w() - self.card_shift_px();
        Some(Rect::new(right - 56.0 * d, y + (h - 48.0 * d) * 0.5, 48.0 * d, 48.0 * d))
    }

    /// A tap on the list: the cross removes the entry, the cover opens the title's page,
    /// the rest of the row carries on reading.
    pub(crate) fn history_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if self.empty_page_tap(x, y, db) {
            return;
        }
        if let Some(p) = self.history_pickup_layout() {
            if let Some(c) = p.cards.iter().find(|c| c.card.contains(x, y)) {
                self.open_history_pickup(c.idx, c.thumb.contains(x, y), db);
                return;
            }
        }
        // One column: the whole row answers, margins included, as it always did.
        let one = self.history_columns().0 < 2;
        let Some(i) = self.history_cells().into_iter().find_map(|c| match c.row {
            HistoryRow::Item(i) if y >= c.y && y < c.y + c.h && (one || (x >= c.x && x < c.x + c.w)) => Some(i),
            _ => None,
        }) else {
            return;
        };
        if self.history_remove_rect(i).is_some_and(|r| r.contains(x, y)) {
            self.remove_history_entry(i, db);
            return;
        }
        if x > self.content_left() + self.history_row_w() {
            return;
        }
        let Some(h) = self.history.get(i).cloned() else { return };
        let Ok(Some(m)) = db.get_manga_by_id(h.manga_id) else { return };
        let on_cover = match self.history_row_parts(i) {
            Some(p) => x < p.text_x - 6.0 * self.density,
            None => x < self.content_left() + 60.0 * self.density,
        };
        let chapters = db.list_chapters(m.id).unwrap_or_default();
        if on_cover {
            self.open_manga_detail(m, db);
        } else if let Some(ci) = chapters.iter().position(|c| c.id == h.chapter_id) {
            self.open_reader(m, chapters, ci);
        } else {
            self.open_manga_detail(m, db);
        }
    }

    /// Takes one chapter out of History. The library, its progress and downloads stay.
    fn remove_history_entry(&mut self, i: usize, db: &MangaDb) {
        let Some(h) = self.history.get(i).cloned() else { return };
        if db.remove_history(h.chapter_id).is_err() {
            return;
        }
        self.reload_history(db, self.kind());
        // The glass page says it short, as the Message board does; Classic names the chapter.
        let msg = if self.glass_page() { self.tr("Removed from history").to_string() } else { format!("Removed {} from history", h.chapter_name) };
        self.toast_with(msg, ToastAction::UndoHistory);
        self.history_undo = Some(h);
    }

    /// Undo on that message: the entry comes back with its old time.
    pub(crate) fn undo_history_removal(&mut self, db: &MangaDb) {
        let Some(h) = self.history_undo.take() else { return };
        let _ = db.restore_history(h.chapter_id, h.manga_id, h.last_read_ms);
        self.reload_history(db, self.kind());
    }

    // ---- clear asks first ----

    /// The trash on History: asks how many entries go and waits for Clear or Cancel. Nothing
    /// is cleared by this call. An empty side only says so.
    pub fn request_clear_history(&mut self, db: &MangaDb) {
        let kind = self.kind();
        let n = db.count_history(Some(kind)).unwrap_or(0);
        if n == 0 {
            self.history_dialog = None;
            self.toast(self.tr("This history is already empty"));
            return;
        }
        let title = if kind == 1 { self.tr("Clear anime history?") } else { self.tr("Clear manga history?") };
        self.history_dialog = Some(HistoryDialog {
            count: n,
            title: title.into(),
            text: if n == 1 { self.tr("This removes 1 entry.").into() } else { self.tr("This removes {n} entries.").replace("{n}", &n.to_string()) },
            go: self.tr("Clear").into(),
            ext_pkg: None,
            library_id: None,
            category_id: None,
            confirm: None,
        });
    }

    /// Asks before the open title leaves the library: Cancel and a red Remove. Nothing is
    /// removed by this call.
    pub fn ask_remove_from_library(&mut self) {
        let Some(m) = self.detail_manga.as_ref().filter(|m| m.in_library) else { return };
        self.history_dialog = Some(HistoryDialog {
            count: 0,
            title: self.tr("Remove from library?").into(),
            text: m.title.clone(),
            go: self.tr("Remove").into(),
            ext_pkg: None,
            library_id: Some(m.id),
            category_id: None,
            confirm: None,
        });
    }

    /// Puts up the shared question for one of the wipes: Cancel and the red `go` button.
    pub(crate) fn ask_wipe(&mut self, title: String, text: String, go: &str, confirm: Confirm) {
        self.history_dialog = Some(HistoryDialog { count: 0, title, text, go: go.into(), ext_pkg: None, library_id: None, category_id: None, confirm: Some(confirm) });
    }

    fn dialog_key(text: &str, room_dp: f32) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (text, room_dp.round() as i32).hash(&mut h);
        h.finish()
    }

    /// How many lines a question's words take in `room_dp`: what the drawing found when it last
    /// laid them out, else the guess from their letters.
    pub fn dialog_lines_at(&self, text: &str, room_dp: f32, max: usize, letter_dp: f32) -> usize {
        if text.trim().is_empty() {
            return 0;
        }
        let key = Self::dialog_key(text, room_dp);
        match self.dialog_fit.borrow().iter().find(|(k, _)| *k == key) {
            Some((_, n)) => (*n).clamp(1, max),
            None => gp::alert_lines_at(text, room_dp, max, letter_dp),
        }
    }

    pub fn dialog_lines(&self, text: &str, room_dp: f32, max: usize) -> usize {
        self.dialog_lines_at(text, room_dp, max, 8.0)
    }

    /// How many lines a dialog title takes in `room_dp` (1 or 2).
    pub fn dialog_title_lines(&self, title: &str, room_dp: f32) -> usize {
        if title.trim().is_empty() {
            return 1;
        }
        let key = Self::dialog_key(&format!("T\0{title}"), room_dp);
        match self.dialog_fit.borrow().iter().find(|(k, _)| *k == key) {
            Some((_, n)) => (*n).clamp(1, 2),
            None => gp::alert_lines_at(title, room_dp, 2, 9.5).clamp(1, 2),
        }
    }

    /// The drawing laid a dialog title out in `n` lines.
    pub fn note_dialog_title_lines(&self, title: &str, room_dp: f32, n: usize) {
        let key = format!("T\0{title}");
        self.note_dialog_lines(&key, room_dp, n.clamp(1, 2));
    }

    /// The drawing laid the words out in `n` lines.
    pub fn note_dialog_lines(&self, text: &str, room_dp: f32, n: usize) {
        let key = Self::dialog_key(text, room_dp);
        let mut fit = self.dialog_fit.borrow_mut();
        match fit.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1 = n,
            None => {
                if fit.len() >= 16 {
                    fit.remove(0);
                }
                fit.push((key, n));
            }
        }
    }

    /// The window a question is laid out in, in the page's own positions: where the window's left
    /// edge is (the page sits beside the side panel, so it is left of 0) and how wide it is. A
    /// question is one box centred in the whole window with the dim over all of it, never
    /// centred in the pane the page happens to use.
    pub fn question_window(&self) -> (f32, f32) {
        (-self.frame_shift(), self.window_w())
    }

    /// The room (dp) a question's words have: the box is the window less 32 dp at each side, at
    /// most the shared width of a computer's question box (the text question's).
    pub fn question_room_dp(&self) -> f32 {
        let d = self.density;
        let (_, w) = self.question_window();
        ((w - 2.0 * gp::DIALOG_SIDE_DP * d).min(gp::TEXT_DIALOG_W_DP * d)) / d - 2.0 * gp::DIALOG_PAD_DP
    }

    /// How far in from the sides and the foot a question box sets its buttons: the kit's 13.5 in
    /// Modern, the words' own edge in Classic (one left edge).
    pub fn box_btn_pad_dp(&self) -> f32 {
        if self.modern_look() { gp::DIALOG_BTN_PAD_DP } else { gp::DIALOG_PAD_DP }
    }

    /// The area a question box is centred in: `(top, height)`, from under the top safe area to above the bottom one.
    pub fn question_area(&self) -> (f32, f32) {
        let top = self.top_ins.max(0.0);
        // An open keyboard takes the foot of the screen (it covers the bottom safe area too).
        let foot = if self.keyboard_h > 0.0 { self.keyboard_h } else { self.bot_ins.max(0.0) };
        (top, (self.height - top - foot).max(1.0))
    }

    /// An alert's box and its two buttons, Cancel then the action, centred in the free area.
    pub(crate) fn alert_rects(&self, text: &str, max_lines: usize) -> (Rect, [Rect; 2]) {
        self.alert_rects_titled("", text, max_lines)
    }

    /// The same, sized for a 1- or 2-line `title`.
    pub(crate) fn alert_rects_titled(&self, title: &str, text: &str, max_lines: usize) -> (Rect, [Rect; 2]) {
        let d = self.density;
        let (x0, w) = self.question_window();
        let room_dp = self.question_room_dp();
        let title_lines = self.dialog_title_lines(title, room_dp);
        let lines = self.dialog_lines(text, room_dp, max_lines);
        // In the middle of the free area: between the top and the bottom safe areas.
        let (top, room) = self.question_area();
        let (b, [c, a]) = gp::dialog_in_titled(w, room, title_lines, lines, d, self.box_btn_pad_dp());
        let shift = |r: Rect| Rect::new(r.x + x0, r.y + top, r.w, r.h);
        (shift(b), [shift(c), shift(a)])
    }

    /// Where the question's box and its two buttons are: Cancel, then Clear.
    pub fn history_dialog_rects(&self) -> Option<(Rect, [Rect; 2])> {
        let dlg = self.history_dialog.as_ref()?;
        Some(self.alert_rects_titled(&dlg.title, &dlg.text, 4))
    }

    /// A tap while the question is up: Clear clears this side, Cancel or outside the box only
    /// closes it. The page behind never acts.
    pub(crate) fn history_dialog_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some((boxr, [cancel, clear])) = self.history_dialog_rects() else { return };
        // A touch on an empty part of the box does nothing; Cancel and outside close it.
        if boxr.contains(x, y) && !clear.contains(x, y) && !cancel.contains(x, y) {
            return;
        }
        if clear.contains(x, y) && self.history_dialog.as_ref().is_some_and(|d| d.ext_pkg.is_some()) {
            let pkg = self.history_dialog.take().and_then(|d| d.ext_pkg).unwrap_or_default();
            self.confirm_remove_extension(&pkg);
            return;
        }
        if clear.contains(x, y) && self.history_dialog.as_ref().is_some_and(|d| d.category_id.is_some()) {
            let id = self.history_dialog.take().and_then(|d| d.category_id).unwrap_or_default();
            self.delete_category_now(id, db);
            return;
        }
        if clear.contains(x, y) && self.history_dialog.as_ref().is_some_and(|d| d.library_id.is_some()) {
            let id = self.history_dialog.take().and_then(|d| d.library_id);
            if self.detail_manga.as_ref().is_some_and(|m| Some(m.id) == id && m.in_library) {
                self.toggle_detail_library(db);
            }
            return;
        }
        if clear.contains(x, y) && self.history_dialog.as_ref().is_some_and(|d| d.confirm.is_some()) {
            if let Some(c) = self.history_dialog.take().and_then(|d| d.confirm) {
                self.run_confirmed(c, db);
            }
            return;
        }
        if clear.contains(x, y) {
            let kind = self.kind();
            let n = self.history_dialog.as_ref().map_or(0, |d| d.count);
            self.history_dialog = None;
            let _ = db.clear_history_of_kind(kind);
            self.reload_history(db, kind);
            self.scroll_y = 0.0;
            self.toast(self.tr("Deleted {n} history entries").replace("{n}", &n.to_string()));
            return;
        }
        self.history_dialog = None;
    }
}
