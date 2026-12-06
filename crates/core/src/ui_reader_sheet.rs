//! The reader's settings: one button in the top bar opens a list with every reading mode
//! (for this series), "Use for every series", and switches for sharpening and keeping the
//! screen on. The list sits along the bottom, where a thumb reaches.

use super::*;

/// One line in the reader's settings list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetRow {
    Mode(ReaderMode),
    MakeDefault,
    Sharpen,
    KeepAwake,
}

impl SheetRow {
    /// The small grey words under a mode's name.
    pub fn hint(self) -> &'static str {
        match self {
            SheetRow::Mode(ReaderMode::Rtl) => "Japanese manga",
            SheetRow::Mode(ReaderMode::Ltr) => "Comics",
            SheetRow::Mode(ReaderMode::Webtoon) => "Webtoons: scroll down",
            SheetRow::Mode(ReaderMode::DualPage) => "Side by side, right to left",
            SheetRow::MakeDefault => "",
            SheetRow::Sharpen => "Clearer pages, a little slower",
            SheetRow::KeepAwake => "While a chapter is open",
        }
    }
}

const MODES: [ReaderMode; 4] = [ReaderMode::Rtl, ReaderMode::Ltr, ReaderMode::Webtoon, ReaderMode::DualPage];

impl AppState {
    /// The settings button at the right end of the reader's top bar.
    pub fn reader_settings_button(&self) -> Rect {
        self.reader_top_buttons(false).settings
    }

    fn reader_sheet_rows_list(&self) -> Vec<SheetRow> {
        let Some(r) = self.reader.as_ref() else { return Vec::new() };
        let mut rows: Vec<SheetRow> = MODES.iter().map(|&m| SheetRow::Mode(m)).collect();
        if r.mode != self.settings.default_reader_mode {
            rows.push(SheetRow::MakeDefault);
        }
        rows.push(SheetRow::Sharpen);
        rows.push(SheetRow::KeepAwake);
        rows
    }

    fn sheet_row_h(&self, row: SheetRow) -> f32 {
        (if row == SheetRow::MakeDefault { 48.0 } else { 56.0 }) * self.density
    }

    /// The whole list's panel, title included.
    /// The height of the sheet's header: Modern's is the kit's (grabber, round X, title), Classic's
    /// one line of words.
    pub fn reader_sheet_head(&self) -> f32 {
        if self.modern() { glass_parts::SHEET_BAR_DP * self.density } else { 44.0 * self.density }
    }

    /// The header's parts in Modern (the round X closes the sheet).
    pub fn reader_sheet_bar(&self) -> glass_parts::SheetBar {
        glass_parts::sheet_bar(self.reader_sheet_rect(), self.density)
    }

    pub fn reader_sheet_rect(&self) -> Rect {
        let d = self.density;
        let rows = self.reader_sheet_rows_list();
        let h = self.reader_sheet_head() + rows.iter().map(|&r| self.sheet_row_h(r)).sum::<f32>() + 12.0 * d + 8.0 * d;
        let w = (self.width - 16.0 * d).min(440.0 * d);
        let bottom = self.height - self.bot_ins - 8.0 * d;
        Rect::new((self.width - w) * 0.5, bottom - h, w, h)
    }

    /// Each line of the list and where it is. The switches follow a gap after the modes.
    pub fn reader_sheet_rows(&self) -> Vec<(Rect, SheetRow)> {
        let d = self.density;
        let p = self.reader_sheet_rect();
        let mut y = p.y + self.reader_sheet_head();
        let mut out = Vec::new();
        for row in self.reader_sheet_rows_list() {
            if row == SheetRow::Sharpen {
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
    }

    /// A tap anywhere while the list is open: a line does its thing, outside closes it.
    pub(crate) fn reader_sheet_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if !self.reader_sheet_rect().contains(x, y) || (self.modern() && self.reader_sheet_bar().close.contains(x, y)) {
            self.reader_sheet_open = false;
            return;
        }
        let Some(row) = self.reader_sheet_rows().into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, r)| r) else {
            return;
        };
        match row {
            SheetRow::Mode(m) => self.set_reader_mode(m, db),
            SheetRow::MakeDefault => {
                let Some(m) = self.reader.as_ref().map(|r| r.mode) else { return };
                self.settings.default_reader_mode = m;
                let _ = db.save_settings(&self.settings);
                self.toast(format!("New series now open in {}", m.label()));
            }
            SheetRow::Sharpen => self.toggle_npu_upscale(db),
            SheetRow::KeepAwake => {
                self.settings.keep_screen_on = !self.settings.keep_screen_on;
                let _ = db.save_settings(&self.settings);
                self.cmds.push(AppCmd::SetKeepScreenOn(self.settings.keep_screen_on));
            }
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
        let manga_id = r.manga.id;
        let _ = db.set_manga_reader_mode(manga_id, Some(mode));
    }
}
