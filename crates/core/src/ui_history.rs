//! The History tab: entries under a heading per day ("Today", "Yesterday", then dates), the
//! time each was read, and a cross that removes one entry, with Undo.

use super::*;

/// One line of the History list: a day's heading, or an entry (its index in `history`).
#[derive(Clone, Debug, PartialEq)]
pub enum HistoryRow {
    Header(String),
    Item(usize),
}

impl AppState {
    /// How wide History's rows are: the page's width. On a computer that is the one list
    /// column (see `ui_parts::list_column`), the same as every other list and settings page.
    pub fn history_row_w(&self) -> f32 {
        self.content_width()
    }

    /// The list as drawn, in screen positions: `(y, height, row)`.
    pub fn history_layout(&self) -> Vec<(f32, f32, HistoryRow)> {
        let d = self.density;
        let (hdr_h, row_h) = (36.0 * d, 72.0 * d);
        let now = self.clock_ms as i64;
        let mut y = self.header_bottom() - self.scroll_y;
        let mut out = Vec::with_capacity(self.history.len() + 8);
        let mut last = String::new();
        for (i, h) in self.history.iter().enumerate() {
            let label = day_label(h.last_read_ms, now, self.tz_offset_ms);
            if label != last {
                out.push((y, hdr_h, HistoryRow::Header(label.clone())));
                y += hdr_h;
                last = label;
            }
            out.push((y, row_h, HistoryRow::Item(i)));
            y += row_h;
        }
        out
    }

    /// "21:04": when entry `i` was read, in local time.
    pub fn history_time(&self, i: usize) -> String {
        let Some(h) = self.history.get(i) else { return String::new() };
        let s = (h.last_read_ms + self.tz_offset_ms).div_euclid(1000).rem_euclid(86_400);
        format!("{:02}:{:02}", s / 3600, s / 60 % 60)
    }

    /// The cross at the end of entry `i`'s row.
    pub fn history_remove_rect(&self, i: usize) -> Option<Rect> {
        let d = self.density;
        let (y, h, _) = self.history_layout().into_iter().find(|(_, _, r)| *r == HistoryRow::Item(i))?;
        let right = self.content_left() + self.history_row_w() - self.card_shift_px();
        Some(Rect::new(right - 56.0 * d, y + (h - 48.0 * d) * 0.5, 48.0 * d, 48.0 * d))
    }

    /// A tap on the list: the cross removes the entry, the cover opens the title's page,
    /// the rest of the row carries on reading.
    pub(crate) fn history_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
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
        let on_cover = x < self.content_left() + 60.0 * self.density;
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
        self.toast_with(format!("Removed {} from history", h.chapter_name), ToastAction::UndoHistory);
        self.history_undo = Some(h);
    }

    /// Undo on that message: the entry comes back with its old time.
    pub(crate) fn undo_history_removal(&mut self, db: &MangaDb) {
        let Some(h) = self.history_undo.take() else { return };
        let _ = db.restore_history(h.chapter_id, h.manga_id, h.last_read_ms);
        self.history = db.list_history(120, self.kind()).unwrap_or_default();
    }
}
