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
    /// Started from "Pick chapters": un-picking the last one does not leave; the cross does.
    pub keep: bool,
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

impl SelAction {
    /// `label` in an anime's words: an episode is watched, not read.
    pub fn label_for(self, desktop: bool, anime: bool) -> &'static str {
        match self {
            SelAction::MarkRead if anime => "Mark watched",
            SelAction::MarkUnread if anime => "Mark unwatched",
            SelAction::EarlierRead if anime && desktop => "Mark earlier watched",
            SelAction::EarlierRead if anime => "Earlier watched",
            _ => self.label(desktop),
        }
    }

    /// `tray_label` in an anime's words.
    pub fn tray_label_for(self, desktop: bool, anime: bool) -> &'static str {
        if desktop {
            return self.label_for(true, anime);
        }
        match self {
            SelAction::MarkRead if anime => "Watched",
            SelAction::MarkUnread if anime => "Unwatched",
            _ => self.tray_label(false),
        }
    }

    /// The word under the icon in the bottom tray: short enough for one line in a fifth of a
    /// 360 dp phone (the full `label` is the computer's, where columns are wide).
    pub fn tray_label(self, desktop: bool) -> &'static str {
        if desktop {
            return self.label(true);
        }
        match self {
            SelAction::MarkRead => "Mark read",
            SelAction::MarkUnread => "Unread",
            SelAction::EarlierRead => "Earlier",
            SelAction::Download => "Download",
            SelAction::DeleteDownloads => "Delete",
        }
    }
}

impl AppState {
    pub fn selecting_chapters(&self) -> bool {
        self.chapter_selection.is_some()
    }

    pub fn chapter_is_selected(&self, id: i64) -> bool {
        self.chapter_selection.as_ref().is_some_and(|s| s.ids.contains(&id))
    }

    pub fn selected_count(&self) -> usize {
        self.chapter_selection.as_ref().map_or(0, |s| s.ids.len())
    }

    pub fn clear_chapter_selection(&mut self) {
        self.keeping_rows_still(|s| s.chapter_selection = None);
    }

    /// Where chapter row `row` (of the rows shown) sits, in the page's own positions.
    pub fn detail_row_rect(&self, row: usize) -> Option<Rect> {
        if self.title_flow_on() {
            return self.title_row_rect(row);
        }
        if self.screen != Screen::MangaDetail || row >= self.visible_detail_chapters().len() {
            return None;
        }
        let d = self.density;
        let hb = self.header_bottom();
        let ch_h = 60.0 * d;
        if self.detail_is_two_pane() && self.title_cols().0 > 1 {
            let (x, w, rel) = self.classic_chapter_cell(row);
            return Some(Rect::new(x, hb + 48.0 * d - self.scroll_y + rel, w, ch_h));
        }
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
        if self.title_flow_on() {
            return self.title_row_at(x, y);
        }
        let first = self.detail_row_rect(0)?;
        if x < first.x || y < first.y || y < self.header_bottom() {
            return None;
        }
        let line = ((y - first.y) / first.h) as usize;
        let (cols, col_w) = self.title_cols();
        let mut col = 0;
        if self.detail_is_two_pane() && cols > 1 {
            let gap = ui_flow::GAP_DP * self.density;
            let rel = x - first.x;
            col = (rel / (col_w + gap)) as usize;
            // None in the gap between two columns, or past the last.
            if col >= cols || rel - col as f32 * (col_w + gap) >= col_w {
                return None;
            }
        }
        let row = line * cols.max(1) + col;
        (row < self.visible_detail_chapters().len()).then_some(row)
    }

    /// A finger is resting on a chapter row, cover, source, or migration candidate and may become a hold.
    pub fn long_press_pending(&self) -> bool {
        self.touch.active
            && !self.touch.moved
            && !self.touch.long_fired
            && !self.modal_open()
            && ((self.screen == Screen::MangaDetail && self.detail_row_at(self.touch.start_x, self.touch.start_y).is_some())
                || self.library_hold_pending()
                || self.source_hold_pending()
                || self.migrate_search_hold_pending()
                || self.bulk_migrate_hold_pending()
                || self.novel_hold_pending())
    }

    /// Called from [AppState::tick_taps] (and on touch release): a hold long enough fires its action.
    /// Returns true if a hold actually fired so hosts only redraw when state changes.
    pub(crate) fn check_long_press(&mut self, now_ms: u64) -> bool {
        if self.long_press_pending() && now_ms.saturating_sub(self.touch.down_ms) >= LONG_PRESS_MS {
            let on_source = self.source_hold_pending();
            let on_migrate_search = self.migrate_search_hold_pending();
            let on_bulk_migrate = self.bulk_migrate_hold_pending();
            self.touch.long_fired = true;
            if self.screen == Screen::MangaDetail {
                self.select_chapter_at(self.touch.start_x, self.touch.start_y);
            } else if on_migrate_search {
                self.migrate_search_hold(self.touch.start_x, self.touch.start_y);
            } else if on_bulk_migrate {
                self.bulk_migrate_hold(self.touch.start_x, self.touch.start_y);
            } else if self.screen == Screen::NovelReader {
                let _ = self.novel_select_word_at(self.touch.start_x, self.touch.start_y);
            } else if on_source {
                self.source_hold(self.touch.start_x, self.touch.start_y);
            } else {
                self.library_hold();
            }
            return true;
        }
        false
    }

    /// Starts picking with the row at (x, y), or ticks / unticks it if picking already.
    pub fn select_chapter_at(&mut self, x: f32, y: f32) {
        let Some(row) = self.detail_row_at(x, y) else { return };
        let Some(id) = self.visible_detail_chapters().get(row).map(|c| c.id) else { return };
        if self.selecting_chapters() {
            self.toggle_chapter(id);
            return;
        }
        self.keeping_rows_still(|s| s.chapter_selection = Some(ChapterSelection { ids: BTreeSet::from([id]), anchor: Some(id), keep: false }));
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
        if sel.ids.is_empty() && !sel.keep {
            self.clear_chapter_selection();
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
            let keep = self.chapter_selection.as_ref().is_some_and(|s| s.keep);
            self.keeping_rows_still(|s| s.chapter_selection = Some(ChapterSelection { anchor: None, ids, keep }));
        }
    }

    /// A right-click on the computer, at window position (x, y). True when it handled the click.
    pub fn on_secondary_click(&mut self, x: f32, y: f32, _db: &MangaDb) -> bool {
        self.fit_frame();
        let x = x - self.frame_shift();
        if self.screen == Screen::MigrateSearch {
            return self.migrate_search_hold(x, y);
        }
        if self.screen == Screen::BulkMigrate {
            return self.bulk_migrate_hold(x, y);
        }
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

    /// The actions for what is picked. A phone always offers the same four (those that cannot
    /// do anything for the picked chapters are dim), and Earlier read when one is picked; a
    /// computer lists only what applies.
    pub fn selection_actions(&self) -> Vec<SelAction> {
        let Some(sel) = self.chapter_selection.as_ref() else { return Vec::new() };
        // Local titles are on the device already; the add-on's titles stream and keep nothing.
        let local = self.detail_manga.as_ref().is_some_and(|m| m.source_id == LOCAL_SOURCE_ID) || !self.title_keeps_files();
        if !self.desktop {
            let mut out = vec![SelAction::MarkRead, SelAction::MarkUnread];
            if !local {
                out.extend([SelAction::Download, SelAction::DeleteDownloads]);
            }
            if sel.ids.len() == 1 {
                out.push(SelAction::EarlierRead);
            }
            return out;
        }
        let picked: Vec<&ChapterItem> = self.detail_chapters.iter().filter(|c| self.chapter_is_selected(c.id)).collect();
        if picked.is_empty() {
            return Vec::new();
        }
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
        if self.title_flow_on() {
            // The tray is the tab bar's place, its columns the bar's.
            let bar = self.full_bar_rect();
            let n = actions.len();
            return actions.into_iter().enumerate().map(|(i, a)| (glass_parts::bar_item(bar, i, n, d), a)).collect();
        }
        let h = 64.0 * d;
        let y = self.height - self.bot_ins - h;
        let w = self.width / actions.len() as f32;
        actions.into_iter().enumerate().map(|(i, a)| (Rect::new(i as f32 * w, y, w, h), a)).collect()
    }

    /// The top of the bar, so the chapter list can stop above it.
    pub fn selection_bar_top(&self) -> Option<f32> {
        if self.title_flow_on() {
            return self.selecting_chapters().then(|| self.full_bar_rect().y);
        }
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
        if y < self.header_bottom() || (self.title_flow_on() && self.full_bar_rect().contains(x, y)) {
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
        let anime = self.detail_manga.as_ref().is_some_and(|m| m.kind == 1);
        match (anime, n) {
            (true, 1) => self.tr("1 episode").into(),
            (false, 1) => self.tr("1 chapter").into(),
            (true, n) => crate::i18n::interpolate(self.tr("{n} episodes"), &[("n", &n.to_string())]),
            (false, n) => crate::i18n::interpolate(self.tr("{n} chapters"), &[("n", &n.to_string())]),
        }
    }

    /// The red button of the question about deleting the picked chapters' downloads.
    pub(crate) fn delete_selected_downloads(&mut self, ids: &[i64], db: &MangaDb) {
        let done: Vec<ChapterItem> = self.detail_chapters.iter().filter(|c| ids.contains(&c.id) && !c.downloaded_path.is_empty()).cloned().collect();
        let n = done.len();
        for c in &done {
            self.delete_chapter_download(c, db);
        }
        self.toast(crate::i18n::interpolate(self.tr("Deleted {units} downloaded"), &[("units", &self.units(n))]));
        if let Some(m) = self.detail_manga.as_ref() {
            self.detail_chapters = db.list_chapters(m.id).unwrap_or_else(|_| self.detail_chapters.clone());
        }
        self.reload_library_after_marks(db);
        self.clear_chapter_selection();
    }

    pub fn run_selection_action(&mut self, action: SelAction, db: &MangaDb) {
        let picked: Vec<ChapterItem> = self.detail_chapters.iter().filter(|c| self.chapter_is_selected(c.id)).cloned().collect();
        if picked.is_empty() || !self.selection_enabled(action) {
            return;
        }
        match action {
            SelAction::MarkRead | SelAction::MarkUnread => {
                let read = action == SelAction::MarkRead;
                let ids: Vec<i64> = picked.iter().map(|c| c.id).collect();
                let _ = db.set_chapters_read(&ids, read);
                if read {
                    let numbers: Vec<f32> = picked.iter().map(Self::tracking_number).collect();
                    self.tracking_marked_here(numbers, db);
                }
                let tpl = if read { self.tr("Marked {units} read") } else { self.tr("Marked {units} unread") };
                self.toast(crate::i18n::interpolate(tpl, &[("units", &self.units(ids.len()))]));
            }
            SelAction::EarlierRead => {
                let Some(pos) = self.detail_chapters.iter().position(|c| c.id == picked[0].id) else { return };
                let ids: Vec<i64> = self.detail_chapters[pos + 1..].iter().map(|c| c.id).collect();
                if ids.is_empty() {
                    self.toast(crate::i18n::interpolate(self.tr("Nothing comes before {name}"), &[("name", &picked[0].name)]));
                } else {
                    let _ = db.set_chapters_read(&ids, true);
                    let numbers: Vec<f32> = self.detail_chapters[pos + 1..].iter().map(Self::tracking_number).collect();
                    self.tracking_marked_here(numbers, db);
                    self.toast(crate::i18n::interpolate(self.tr("Marked {units} before {name} read"), &[("units", &self.units(ids.len())), ("name", &picked[0].name)]));
                }
            }
            SelAction::Download => {
                let todo: Vec<ChapterItem> = picked.iter().filter(|c| c.downloaded_path.is_empty() && !self.downloading_chapters.contains_key(&c.id)).cloned().collect();
                self.download_chapters(&todo);
            }
            SelAction::DeleteDownloads => {
                let done: Vec<&ChapterItem> = picked.iter().filter(|c| !c.downloaded_path.is_empty()).collect();
                let ids: Vec<i64> = done.iter().map(|c| c.id).collect();
                let tpl = if self.desktop { self.tr("Delete {units} from this computer?") } else { self.tr("Delete {units} from this phone?") };
                let title = crate::i18n::interpolate(tpl, &[("units", &self.units(ids.len()))]);
                self.ask_wipe(title, String::new(), "Delete", ui_history::Confirm::DeleteSelectedDownloads(ids));
                return;
            }
        }
        if let Some(m) = self.detail_manga.as_ref() {
            self.detail_chapters = db.list_chapters(m.id).unwrap_or_else(|_| self.detail_chapters.clone());
        }
        self.reload_library_after_marks(db);
        self.clear_chapter_selection();
        if matches!(action, SelAction::MarkRead | SelAction::MarkUnread | SelAction::EarlierRead) {
            self.maybe_auto_sync(db);
        }
    }
}
