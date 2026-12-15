//! The reader's settings: one button in the top bar opens a list with every reading mode
//! (for this series), "Use for every series", and switches for sharpening and keeping the
//! screen on. The list sits along the bottom, where a thumb reaches.

use super::*;

/// One line in the reader's settings list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetRow {
    GroupLayout,
    Mode(ReaderMode),
    MakeDefault,
    GroupDisplay,
    Sharpen,
    KeepAwake,
    SavePage,
    AllSettings,
}

const MODES: [ReaderMode; 4] = [ReaderMode::Rtl, ReaderMode::Ltr, ReaderMode::Webtoon, ReaderMode::DualPage];

impl AppState {
    /// The settings button at the right end of the reader's top bar.
    pub fn reader_settings_button(&self) -> Rect {
        self.reader_top_buttons(false).settings
    }

    fn reader_sheet_rows_list(&self) -> Vec<SheetRow> {
        let Some(r) = self.reader.as_ref() else { return Vec::new() };
        let mut rows: Vec<SheetRow> = vec![SheetRow::GroupLayout];
        rows.extend(MODES.iter().map(|&m| SheetRow::Mode(m)));
        if r.mode != self.settings.default_reader_mode {
            rows.push(SheetRow::MakeDefault);
        }
        rows.push(SheetRow::GroupDisplay);
        if !self.platform_lacks.contains(&crate::ui::Lacks::PageSharpening) {
            rows.push(SheetRow::Sharpen);
        }
        rows.push(SheetRow::KeepAwake);
        if r.pages.get(r.current_page).is_some() {
            rows.push(SheetRow::SavePage);
        }
        rows.push(SheetRow::AllSettings);
        rows
    }

    fn sheet_row_h_raw(&self, row: SheetRow) -> f32 {
        (match row {
            SheetRow::GroupLayout | SheetRow::GroupDisplay => 30.0,
            SheetRow::MakeDefault => 48.0,
            SheetRow::SavePage | SheetRow::AllSettings => 52.0,
            _ => 56.0,
        }) * self.density
    }

    /// On a short computer window, scales row heights slightly so the popover clears the bottom
    /// bar with every row visible and reachable.
    fn reader_sheet_row_scale(&self) -> f32 {
        if !self.desktop {
            return 1.0;
        }
        let d = self.density;
        let head = self.reader_sheet_head();
        let rows_sum: f32 = self.reader_sheet_rows_list().iter().map(|&r| self.sheet_row_h_raw(r)).sum();
        if rows_sum <= 0.0 {
            return 1.0;
        }
        let b = self.reader_settings_button();
        let top = b.y + b.h + 8.0 * d;
        let avail_rows = self.reader_bottom_bar().y - 8.0 * d - top - head - 20.0 * d;
        if avail_rows >= rows_sum { 1.0 } else { (avail_rows / rows_sum).clamp(0.65, 1.0) }
    }

    fn sheet_row_h(&self, row: SheetRow) -> f32 {
        self.sheet_row_h_raw(row) * self.reader_sheet_row_scale()
    }

    /// The whole list's panel, title included.
    /// The height of the sheet's header: Modern's is the kit's (grabber, round X, title), Classic's
    /// one line of words.
    pub fn reader_sheet_head(&self) -> f32 {
        if self.modern() { glass_parts::SHEET_BAR_DP * self.density } else { 44.0 * self.density }
    }

    /// The header's parts in Modern (the round X closes the sheet).
    pub fn reader_sheet_bar(&self) -> glass_parts::SheetBar {
        let mut bar = glass_parts::sheet_bar(self.reader_sheet_rect(), self.density);
        if self.desktop {
            // No drag handle on a computer: nothing there drags.
            bar.grab.w = 0.0;
        }
        bar
    }

    fn reader_sheet_natural_h(&self) -> f32 {
        let d = self.density;
        let rows = self.reader_sheet_rows_list();
        self.reader_sheet_head() + rows.iter().map(|&r| self.sheet_row_h(r)).sum::<f32>() + 12.0 * d + 8.0 * d
    }

    pub fn reader_sheet_rect(&self) -> Rect {
        let d = self.density;
        let nat_h = self.reader_sheet_natural_h();
        let avail = (self.width - self.left_ins - self.right_ins).max(1.0);
        let w = (avail - 16.0 * d).min(440.0 * d);
        if self.desktop {
            // A computer's panel hangs from the settings button, its right edge on the button's.
            let b = self.reader_settings_button();
            let x = (b.x + b.w - w).clamp(8.0 * d, (self.width - w - 8.0 * d).max(8.0 * d));
            let y = b.y + b.h + 8.0 * d;
            let max_h = (self.height - self.bot_ins - 8.0 * d - y).max(self.reader_sheet_head() + 44.0 * d);
            return Rect::new(x, y, w, nat_h.min(max_h));
        }
        let bottom = self.height - self.bot_ins - 8.0 * d;
        let max_h = (bottom - (self.top_ins + 8.0 * d)).max(self.reader_sheet_head() + 44.0 * d);
        let h = nat_h.min(max_h);
        Rect::new(self.left_ins + (avail - w) * 0.5, bottom - h, w, h)
    }

    pub fn reader_sheet_max_scroll(&self) -> f32 {
        (self.reader_sheet_natural_h() - self.reader_sheet_rect().h).max(0.0)
    }

    pub fn reader_sheet_list_bounds(&self) -> (f32, f32) {
        let p = self.reader_sheet_rect();
        let d = self.density;
        (p.y + self.reader_sheet_head(), p.y + p.h - 8.0 * d)
    }

    /// Group labels separate the controls. Only the action footer needs a divider.
    pub fn reader_sheet_gap_before(&self, row: SheetRow) -> bool {
        let has_save = self.reader.as_ref().is_some_and(|r| r.pages.get(r.current_page).is_some());
        if has_save { row == SheetRow::SavePage } else { row == SheetRow::AllSettings }
    }

    pub fn reader_sheet_rows(&self) -> Vec<(Rect, SheetRow)> {
        let d = self.density;
        let p = self.reader_sheet_rect();
        let scroll = self.reader_sheet_scroll.clamp(0.0, self.reader_sheet_max_scroll());
        let mut y = p.y + self.reader_sheet_head() - scroll;
        let mut out = Vec::new();
        for row in self.reader_sheet_rows_list() {
            if self.reader_sheet_gap_before(row) {
                y += 12.0 * d;
            }
            let h = self.sheet_row_h(row);
            out.push((Rect::new(p.x, y, p.w, h), row));
            y += h;
        }
        out
    }

    pub fn open_reader_settings(&mut self) {
        self.reader_sheet_open = true;
        self.reader_sheet_scroll = 0.0;
    }

    /// A tap anywhere while the list is open: a line does its thing, outside closes it.
    pub(crate) fn reader_sheet_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if !self.reader_sheet_rect().contains(x, y) || (self.modern() && self.reader_sheet_bar().close.contains(x, y)) {
            self.reader_sheet_open = false;
            return;
        }
        let (top, foot) = self.reader_sheet_list_bounds();
        if y < top || y > foot {
            return;
        }
        let Some(row) = self.reader_sheet_rows().into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, r)| r) else {
            return;
        };
        match row {
            SheetRow::GroupLayout | SheetRow::GroupDisplay => {}
            SheetRow::Mode(m) => self.set_reader_mode(m, db),
            SheetRow::MakeDefault => {
                let Some(m) = self.reader.as_ref().map(|r| r.mode) else { return };
                self.settings.default_reader_mode = m;
                let _ = db.save_settings(&self.settings);
                self.toast(crate::i18n::interpolate(self.tr("New series now open in {mode}"), &[("mode", self.tr(m.label()))]));
            }
            SheetRow::Sharpen => self.toggle_npu_upscale(db),
            SheetRow::KeepAwake => {
                self.settings.keep_screen_on = !self.settings.keep_screen_on;
                let _ = db.save_settings(&self.settings);
                self.cmds.push(AppCmd::SetKeepScreenOn(self.settings.keep_screen_on));
            }
            SheetRow::SavePage => {
                self.reader_sheet_open = false;
                self.save_current_reader_page();
            }
            SheetRow::AllSettings => {
                self.reader_sheet_open = false;
                self.push_screen(Screen::SettingsSub(SettingsSection::Reader));
            }
        }
    }

    /// Builds a filesystem-safe filename stem (`{prefix}_p{page:03}`) for a saved reader page.
    pub fn page_save_name(title: &str, chapter: &str, page_num_1based: usize) -> String {
        fn clean_part(s: &str) -> String {
            let mut out = String::new();
            let mut prev_sep = false;
            for ch in s.chars() {
                let illegal = ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|');
                if illegal || ch.is_whitespace() {
                    if !prev_sep && !out.is_empty() {
                        out.push('_');
                    }
                    prev_sep = true;
                } else {
                    out.push(ch);
                    prev_sep = false;
                }
            }
            out.trim_matches(|c: char| c == '.' || c == '_' || c.is_whitespace()).to_string()
        }
        let t = clean_part(title);
        let c = clean_part(chapter);
        let combined = match (t.is_empty(), c.is_empty()) {
            (false, false) => format!("{t}_{c}"),
            (false, true) => t,
            (true, false) => c,
            (true, true) => String::new(),
        };
        let mut prefix: String = combined.chars().take(80).collect();
        prefix = prefix.trim_matches(|ch: char| ch == '.' || ch == '_').to_string();
        if prefix.is_empty() {
            prefix = "holo_manga".to_string();
        }
        format!("{prefix}_p{:03}", page_num_1based.max(1))
    }

    /// Emits `AppCmd::SavePageImage` for the reader's current page (or toasts if none is open).
    pub fn save_current_reader_page(&mut self) {
        let Some(r) = self.reader.as_ref() else {
            self.toast(self.tr("No page to save"));
            return;
        };
        let Some(p) = r.pages.get(r.current_page) else {
            self.toast(self.tr("No page to save"));
            return;
        };
        let chapter = r.chapter().map(|c| c.name.as_str()).unwrap_or("");
        let suggested_name = Self::page_save_name(&r.manga.title, chapter, r.current_page + 1);
        self.cmds.push(AppCmd::SavePageImage {
            source_id: r.manga.source_id,
            page_index: r.current_page as i32,
            page_url: p.url.clone(),
            image_url: p.image_url.clone(),
            suggested_name,
        });
    }

    /// Shows the confirmation or failure toast after saving a page image finishes.
    pub fn on_page_saved(&mut self, place: Option<&str>, error: Option<&str>) {
        if let Some(e) = error.filter(|s| !s.is_empty()) {
            self.toast(crate::i18n::interpolate(self.tr("Couldn't save page: {error}"), &[("error", e)]));
        } else if let Some(p) = place.filter(|s| !s.is_empty()) {
            self.toast(crate::i18n::interpolate(self.tr("Saved page to {place}"), &[("place", p)]));
        } else {
            self.toast(self.tr("Saved page image"));
        }
    }

    /// Reads this series in `mode` from now on, staying on the same page.
    pub fn set_reader_mode(&mut self, mode: ReaderMode, db: &MangaDb) {
        let Some(r) = self.reader.as_mut() else { return };
        if r.mode == mode {
            return;
        }
        r.mode = mode;
        r.zoom = 1.0;
        r.pan_x = 0.0;
        r.pan_y = 0.0;
        // The strip is scrolled, not paged: have it open at the page that was showing.
        r.strip_scroll = 0.0;
        r.strip_max_scroll = 0.0;
        r.strip_vel = 0.0;
        r.next_chapter = None;
        r.strip_chapter_end_y = 0.0;
        r.next_strip_start_y = None;
        r.strip_pull_top = 0.0;
        r.strip_anchor = (mode == ReaderMode::Webtoon && r.current_page > 0).then_some(r.current_page);
        let manga_id = r.manga.id;
        let _ = db.set_manga_reader_mode(manga_id, Some(mode));
        if mode == ReaderMode::Webtoon {
            self.queue_reader_preloads();
        }
    }
}
