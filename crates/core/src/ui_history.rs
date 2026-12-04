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
}

/// The glass row: 8 above, the 66 cover, 8 below.
const GLASS_ROW_H: f32 = 82.0;
/// The most a History row is wide on a tablet or a wide window (dp).
const ROW_MAX_DP: f32 = 820.0;

/// The History list made ready to draw: rows by position from the list top (before scrolling,
/// and before the header), with the day labels made once.
pub struct HistoryView {
    pub rows: Vec<(f32, f32, HistoryRow)>,
}

impl AppState {
    /// The view for drawing, built again only when the entries, the day, the density or the
    /// look change. Scrolling does not touch it: add `page_top() - scroll_y` to each y.
    pub fn history_view(&mut self) -> std::sync::Arc<HistoryView> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.clock_ms as i64).div_euclid(60_000).hash(&mut h);
        (self.tz_offset_ms, self.density.to_bits(), self.glass_page()).hash(&mut h);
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
        let rows = self.history_layout().into_iter().map(|(y, hh, r)| (y - shift, hh, r)).collect();
        let v = std::sync::Arc::new(HistoryView { rows });
        self.history_view_cache = Some((key, v.clone()));
        self.history_view_builds += 1;
        v
    }

    /// How wide History's rows are: the page's width, but never past 820 dp. On a computer
    /// the page is the one list column (see `ui_parts::list_column`), narrower than that.
    pub fn history_row_w(&self) -> f32 {
        self.content_width().min(ROW_MAX_DP * self.density)
    }

    /// The list as drawn, in screen positions: `(y, height, row)`.
    pub fn history_layout(&self) -> Vec<(f32, f32, HistoryRow)> {
        let d = self.density;
        let glass = self.glass_page();
        let (hdr_h, row_h) = if glass { (gp::LABEL_H_DP * d, GLASS_ROW_H * d) } else { (36.0 * d, 72.0 * d) };
        let now = self.clock_ms as i64;
        // The glass page's first label is 16 under the switch, which ends 6 above the header's bottom.
        let mut y = self.page_top() - self.scroll_y + if glass { 10.0 * d } else { 0.0 };
        let mut out = Vec::with_capacity(self.history.len() + 8);
        let mut last = String::new();
        let mut in_card = false;
        for (i, h) in self.history.iter().enumerate() {
            if !self.history_matches(h) {
                continue;
            }
            let label = day_label(h.last_read_ms, now, self.tz_offset_ms);
            if label != last {
                if glass && !out.is_empty() {
                    y += gp::LABEL_TOP_DP * d;
                }
                out.push((y, hdr_h, HistoryRow::Header(label.clone())));
                y += hdr_h;
                if glass {
                    y += gp::LABEL_BOTTOM_DP * d;
                }
                last = label;
                in_card = false;
            }
            // Rows of one card touch; the rule above all but the first is one dp.
            let h = if glass && in_card { row_h + d } else { row_h };
            out.push((y, h, HistoryRow::Item(i)));
            y += h;
            in_card = true;
        }
        out
    }

    /// True when the typed search (if any) is in the entry's title or chapter name.
    pub(crate) fn history_matches(&self, e: &HistoryEntry) -> bool {
        let q = self.history_query.trim();
        q.is_empty() || super::ui_updates::contains_ci(&e.manga_title, q) || super::ui_updates::contains_ci(&e.chapter_name, q)
    }

    /// The day cards on the glass page: one rounded rectangle round each run of rows.
    pub fn history_cards(&self) -> Vec<Rect> {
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
        let (y, h, _) = self.history_layout().into_iter().find(|(_, _, r)| *r == HistoryRow::Item(i))?;
        Some(self.history_parts_at(y, h))
    }

    /// The parts of the glass row at screen position `y`, `h` high (83 with the rule above).
    pub fn history_parts_at(&self, y: f32, h: f32) -> UpdRowParts {
        let d = self.density;
        let (x, w) = (self.content_left() + gp::SIDE_DP * d, (self.history_row_w() - 2.0 * gp::SIDE_DP * d).max(1.0));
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
        let Some(i) = self.history_layout().into_iter().find_map(|(ry, h, r)| match r {
            HistoryRow::Item(i) if y >= ry && y < ry + h => Some(i),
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
        self.history = db.list_history(120, self.kind()).unwrap_or_default();
        // The glass page says it short, as the Message board does; Classic names the chapter.
        let msg = if self.glass_page() { "Removed from history".to_string() } else { format!("Removed {} from history", h.chapter_name) };
        self.toast_with(msg, ToastAction::UndoHistory);
        self.history_undo = Some(h);
    }

    /// Undo on that message: the entry comes back with its old time.
    pub(crate) fn undo_history_removal(&mut self, db: &MangaDb) {
        let Some(h) = self.history_undo.take() else { return };
        let _ = db.restore_history(h.chapter_id, h.manga_id, h.last_read_ms);
        self.history = db.list_history(120, self.kind()).unwrap_or_default();
    }

    // ---- clear asks first ----

    /// The trash on History: asks how many entries go and waits for Clear or Cancel. Nothing
    /// is cleared by this call. An empty side only says so.
    pub fn request_clear_history(&mut self, db: &MangaDb) {
        let kind = self.kind();
        let n = db.count_history(Some(kind)).unwrap_or(0);
        if n == 0 {
            self.history_dialog = None;
            self.toast("This history is already empty");
            return;
        }
        let side = if kind == 1 { "anime" } else { "manga" };
        let entries = if n == 1 { "1 entry".to_string() } else { format!("{n} entries") };
        self.history_dialog = Some(HistoryDialog {
            count: n,
            title: format!("Clear {side} history?"),
            text: format!("This removes {entries}. Your library and downloads stay as they are."),
        });
    }

    /// Where the question's box and its two buttons are: Cancel, then Clear.
    pub fn history_dialog_rects(&self) -> Option<(Rect, [Rect; 2])> {
        self.history_dialog.as_ref()?;
        Some(gp::dialog(self.width, self.height, 2, self.density))
    }

    /// A tap while the question is up: Clear clears this side, Cancel or anywhere else only
    /// closes it. The page behind never acts.
    pub(crate) fn history_dialog_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some((_, [cancel, clear])) = self.history_dialog_rects() else { return };
        let _ = cancel;
        if clear.contains(x, y) {
            let kind = self.kind();
            let n = self.history_dialog.as_ref().map_or(0, |d| d.count);
            self.history_dialog = None;
            let _ = db.clear_history_of_kind(kind);
            self.history = db.list_history(120, kind).unwrap_or_default();
            self.scroll_y = 0.0;
            self.toast(format!("Deleted {n} history entries"));
            return;
        }
        self.history_dialog = None;
    }
}
