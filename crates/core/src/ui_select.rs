//! Picking several chapters on a title page and acting on them together: hold a row on a
//! phone or right-click it on a computer to start, tap (or Shift+click) more rows, then use
//! the bar at the bottom. Back, Esc or the cross at the top leaves.

use super::*;

/// How long a finger rests on a row before it counts as a hold.
pub const LONG_PRESS_MS: u64 = 500;

/// The chapters picked, by id, and the last one clicked (where a Shift+click range starts).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChapterSelection {
    pub ids: BTreeSet<i64>,
    pub anchor: Option<i64>,
}

/// What the bar at the bottom can do to the picked chapters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelAction {
    MarkRead,
    MarkUnread,
    /// Only with one chapter picked: every chapter before it becomes read.
    EarlierRead,
    Download,
    DeleteDownloads,
}

impl SelAction {
    pub fn label(self, desktop: bool) -> &'static str {
        match self {
            SelAction::MarkRead => "Mark read",
            SelAction::MarkUnread => "Mark unread",
            SelAction::EarlierRead if desktop => "Mark earlier read",
            SelAction::EarlierRead => "Earlier read",
            SelAction::Download => "Download",
            SelAction::DeleteDownloads => "Delete download",
        }
    }
}

impl AppState {
    pub fn selecting_chapters(&self) -> bool {
        self.chapter_selection.as_ref().is_some_and(|s| !s.ids.is_empty())
    }

    pub fn chapter_is_selected(&self, id: i64) -> bool {
        self.chapter_selection.as_ref().is_some_and(|s| s.ids.contains(&id))
    }

    pub fn selected_count(&self) -> usize {
        self.chapter_selection.as_ref().map_or(0, |s| s.ids.len())
    }

    pub fn clear_chapter_selection(&mut self) {
        self.chapter_selection = None;
    }

    /// Where chapter row `row` (of the rows shown) sits, in the page's own positions.
    pub fn detail_row_rect(&self, row: usize) -> Option<Rect> {
        if self.screen != Screen::MangaDetail || row >= self.visible_detail_chapters().len() {
            return None;
        }
        let d = self.density;
        let hb = self.header_bottom();
        let ch_h = 60.0 * d;
        let (x, y) = if self.detail_is_two_pane() {
            (self.detail_left_pane_w(), hb + 48.0 * d - self.scroll_y)
        } else {
            let hdr = self.detail_ch_hdr_y.max(DETAIL_CH_HDR_MIN * d);
            (0.0, hb - self.scroll_y + hdr + 48.0 * d)
        };
        Some(Rect::new(x, y + row as f32 * ch_h, self.width - x, ch_h))
    }

    /// The chapter row (of the rows shown) at page position (x, y).
    pub fn detail_row_at(&self, x: f32, y: f32) -> Option<usize> {
        let first = self.detail_row_rect(0)?;
        if x < first.x || y < first.y || y < self.header_bottom() {
            return None;
        }
        let row = ((y - first.y) / first.h) as usize;
        (row < self.visible_detail_chapters().len()).then_some(row)
    }

    /// A finger is resting on a chapter row and may become a hold.
    pub fn long_press_pending(&self) -> bool {
        self.touch.active
            && !self.touch.moved
            && !self.touch.long_fired
            && ((self.screen == Screen::MangaDetail && self.detail_row_at(self.touch.start_x, self.touch.start_y).is_some()) || self.library_hold_pending() || self.source_hold_pending())
    }

    /// Called from [AppState::tick_taps]: a hold long enough picks the row under it.
    pub(crate) fn check_long_press(&mut self, now_ms: u64) {
        if self.long_press_pending() && now_ms.saturating_sub(self.touch.down_ms) >= LONG_PRESS_MS {
            let on_source = self.source_hold_pending();
            self.touch.long_fired = true;
            if self.screen == Screen::MangaDetail {
                self.select_chapter_at(self.touch.start_x, self.touch.start_y);
            } else if on_source {
                self.source_hold(self.touch.start_x, self.touch.start_y);
            } else {
                self.library_hold();
            }
        }
    }

    /// Starts picking with the row at (x, y), or ticks / unticks it if picking already.
    pub fn select_chapter_at(&mut self, x: f32, y: f32) {
        let Some(row) = self.detail_row_at(x, y) else { return };
        let Some(id) = self.visible_detail_chapters().get(row).map(|c| c.id) else { return };
        if self.selecting_chapters() {
            self.toggle_chapter(id);
            return;
        }
        self.chapter_selection = Some(ChapterSelection { ids: BTreeSet::from([id]), anchor: Some(id) });
        if !self.desktop {
            self.cmds.push(AppCmd::Haptic);
        }
    }

    fn toggle_chapter(&mut self, id: i64) {
        let sel = self.chapter_selection.get_or_insert_with(Default::default);
        if !sel.ids.remove(&id) {
            sel.ids.insert(id);
        }
        sel.anchor = Some(id);
        if sel.ids.is_empty() {
            self.chapter_selection = None;
        }
    }

    /// Shift+click: every row from the last one clicked to this one.
    fn select_range_to(&mut self, id: i64) {
        let rows = self.visible_detail_chapters();
        let anchor = self.chapter_selection.as_ref().and_then(|s| s.anchor);
        let (Some(a), Some(b)) = (anchor.and_then(|a| rows.iter().position(|c| c.id == a)), rows.iter().position(|c| c.id == id)) else {
            self.toggle_chapter(id);
            return;
        };
        let sel = self.chapter_selection.get_or_insert_with(Default::default);
        for c in &rows[a.min(b)..=a.max(b)] {
            sel.ids.insert(c.id);
        }
        sel.anchor = Some(id);
    }

    pub fn select_all_chapters(&mut self) {
        let ids: BTreeSet<i64> = self.visible_detail_chapters().iter().map(|c| c.id).collect();
        if !ids.is_empty() {
            self.chapter_selection = Some(ChapterSelection { anchor: None, ids });
        }
    }

    /// A right-click on the computer, at window position (x, y). True when it picked a row.
    pub fn on_secondary_click(&mut self, x: f32, y: f32, _db: &MangaDb) -> bool {
        self.fit_frame();
        let x = x - self.frame_shift();
        if self.screen != Screen::MangaDetail || self.detail_row_at(x, y).is_none() {
            return false;
        }
        self.select_chapter_at(x, y);
        true
    }

    /// The first time a title page shows two or more chapters, say once how to pick several.
    pub(crate) fn maybe_show_select_tip(&mut self, db: &MangaDb) {
        if self.settings.select_tip_seen || self.screen != Screen::MangaDetail || self.detail_chapters.len() < 2 {
            return;
        }
        self.settings.select_tip_seen = true;
        let _ = db.save_settings(&self.settings);
        self.toast(if self.desktop {
            "Tip: right-click a chapter to select several"
        } else {
            "Tip: hold a chapter to select several"
        });
    }

    /// The cross that ends picking (where the back arrow is) and "Select all".
    pub fn selection_header_rects(&self) -> (Rect, Rect) {
        let d = self.density;
        if self.modern() {
            // The same skeleton as every opened page: a round Close, the title, a text capsule.
            let h = self.header_rects();
            return (h.lead.unwrap_or_default(), h.boxes[0]);
        }
        let close = Rect::new(0.0, self.top_ins, 54.0 * d, 54.0 * d);
        let all = Rect::new(self.width - 116.0 * d, self.top_ins + 6.0 * d, 108.0 * d, 42.0 * d);
        (close, all)
    }

    /// The actions that make sense for what is picked.
    pub fn selection_actions(&self) -> Vec<SelAction> {
        let picked: Vec<&ChapterItem> = self.detail_chapters.iter().filter(|c| self.chapter_is_selected(c.id)).collect();
        if picked.is_empty() {
            return Vec::new();
        }
        let local = self.detail_manga.as_ref().is_some_and(|m| m.source_id == LOCAL_SOURCE_ID);
        let mut out = vec![SelAction::MarkRead, SelAction::MarkUnread];
        if picked.len() == 1 {
            out.push(SelAction::EarlierRead);
        }
        if !local && picked.iter().any(|c| c.downloaded_path.is_empty()) {
            out.push(SelAction::Download);
        }
        if !local && picked.iter().any(|c| !c.downloaded_path.is_empty()) {
            out.push(SelAction::DeleteDownloads);
        }
        out
    }

    /// The bar along the bottom while picking: one equal slot per action.
    pub fn selection_bar(&self) -> Vec<(Rect, SelAction)> {
        let actions = self.selection_actions();
        if actions.is_empty() {
            return Vec::new();
        }
        let d = self.density;
        let h = 64.0 * d;
        let y = self.height - self.bot_ins - h;
        let w = self.width / actions.len() as f32;
        actions.into_iter().enumerate().map(|(i, a)| (Rect::new(i as f32 * w, y, w, h), a)).collect()
    }

    /// The top of the bar, so the chapter list can stop above it.
    pub fn selection_bar_top(&self) -> Option<f32> {
        self.selecting_chapters().then(|| self.height - self.bot_ins - 64.0 * self.density)
    }

    /// A tap on the title page while picking. Never opens a chapter.
    pub(crate) fn selection_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let (close, all) = self.selection_header_rects();
        if close.contains(x, y) {
            self.clear_chapter_selection();
            return;
        }
        if all.contains(x, y) {
            self.select_all_chapters();
            return;
        }
        if let Some((_, a)) = self.selection_bar().into_iter().find(|(r, _)| r.contains(x, y)) {
            self.run_selection_action(a, db);
            return;
        }
        if y < self.header_bottom() {
            return;
        }
        let Some(row) = self.detail_row_at(x, y) else { return };
        let Some(id) = self.visible_detail_chapters().get(row).map(|c| c.id) else { return };
        if self.shift_down {
            self.select_range_to(id);
        } else {
            self.toggle_chapter(id);
        }
    }

    fn units(&self, n: usize) -> String {
        let plural = self.detail_unit_plural();
        if n == 1 { format!("1 {}", plural.trim_end_matches('s')) } else { format!("{n} {plural}") }
    }

    pub fn run_selection_action(&mut self, action: SelAction, db: &MangaDb) {
        let picked: Vec<ChapterItem> = self.detail_chapters.iter().filter(|c| self.chapter_is_selected(c.id)).cloned().collect();
        if picked.is_empty() {
            return;
        }
        match action {
            SelAction::MarkRead | SelAction::MarkUnread => {
                let read = action == SelAction::MarkRead;
                let ids: Vec<i64> = picked.iter().map(|c| c.id).collect();
                let _ = db.set_chapters_read(&ids, read);
                let what = if read { "read" } else { "unread" };
                self.toast(format!("Marked {} {what}", self.units(ids.len())));
            }
            SelAction::EarlierRead => {
                let Some(pos) = self.detail_chapters.iter().position(|c| c.id == picked[0].id) else { return };
                let ids: Vec<i64> = self.detail_chapters[pos + 1..].iter().map(|c| c.id).collect();
                if ids.is_empty() {
                    self.toast(format!("Nothing comes before {}", picked[0].name));
                } else {
                    let _ = db.set_chapters_read(&ids, true);
                    self.toast(format!("Marked {} before {} read", self.units(ids.len()), picked[0].name));
                }
            }
            SelAction::Download => {
                let todo: Vec<&ChapterItem> = picked.iter().filter(|c| c.downloaded_path.is_empty() && !self.downloading_chapters.contains_key(&c.id)).collect();
                let n = todo.len();
                for c in todo {
                    self.queue_chapter_download(c);
                }
                if n > 0 && self.toast_msg.contains("not installed") {
                    // queue_chapter_download already said why nothing started.
                } else {
                    self.toast(format!("Downloading {}", self.units(n)));
                }
            }
            SelAction::DeleteDownloads => {
                let done: Vec<&ChapterItem> = picked.iter().filter(|c| !c.downloaded_path.is_empty()).collect();
                let q = format!("{} Delete download again to delete {} from this {}", self.click_word(), self.units(done.len()), self.device_word());
                if !self.second_click(ClearWhat::SelectedDownloads, q) {
                    return;
                }
                let n = done.len();
                for c in done {
                    self.delete_chapter_download(c, db);
                }
                self.toast(format!("Deleted {} downloaded", self.units(n)));
            }
        }
        if let Some(m) = self.detail_manga.as_ref() {
            self.detail_chapters = db.list_chapters(m.id).unwrap_or_else(|_| self.detail_chapters.clone());
        }
        self.reload_library(db);
        self.clear_chapter_selection();
    }
}
