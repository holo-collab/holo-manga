//! The More tab's rows, in one list shared by drawing and taps.

use super::*;
use std::borrow::Cow;
use ui_parts::{desc_lines, row_height_dp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoreRow {
    DownloadedOnly,
    Incognito,
    PrivateLibrary,
    Categories,
    DataStorage,
    Downloads,
    Translations,
    MoveLibrary,
    Settings,
    About,
}

const HEADER_H: f32 = 92.0;
const ROW_H: f32 = 58.0;
/// What each further line of a description adds to a row.
pub const DESC_LINE_DP: f32 = 17.0;
/// The Settings hub's rows are a little taller than More's.
const HUB_ROW_H: f32 = 68.0;
const GAP: f32 = 12.0;
/// The new-look note: its card, and the space it takes above the first row.
const NOTE_H: f32 = 60.0;
const NOTE_SPACE: f32 = 72.0;

impl AppState {
    /// The rows as drawn: `(y from the top of the page before scrolling, height, row)`.
    /// A 12-point gap with a line marks each new group.
    pub fn more_layout(&self) -> Vec<(f32, f32, MoreRow)> {
        use MoreRow::*;
        let d = self.density;
        let groups: [&[MoreRow]; 4] = [
            &[DownloadedOnly, Incognito],
            &[PrivateLibrary],
            &[Categories, DataStorage, Downloads, Translations, MoveLibrary],
            &[Settings, About],
        ];
        let mut out = Vec::new();
        let mut y = self.more_top();
        for (gi, g) in groups.iter().enumerate() {
            if gi > 0 {
                y += GAP * d;
            }
            for row in g.iter() {
                let h = row_height_dp(ROW_H, self.more_row_lines(*row), DESC_LINE_DP) * d;
                out.push((y, h, *row));
                y += h;
            }
        }
        out
    }

    /// A row's name and the grey line under it.
    pub fn more_row_text(&self, row: MoreRow) -> (&'static str, Cow<'static, str>) {
        use MoreRow::*;
        match row {
            DownloadedOnly => ("Downloaded only", "Show only titles with downloaded chapters".into()),
            Incognito => ("Incognito mode", "Reading isn't added to your history".into()),
            PrivateLibrary => (
                "Private Library",
                if !self.private_vault_exists {
                    if self.desktop { "Set up a password lock" } else { "Set up password & fingerprint lock" }.into()
                } else if self.private_unlocked {
                    format!("Unlocked · {} private manga", self.private_library.len()).into()
                } else if self.private_has_bio {
                    "Locked · Fingerprint & Password".into()
                } else {
                    "Locked · Password protected".into()
                },
            ),
            Categories => ("Categories", format!("{} custom categories", self.categories.len()).into()),
            DataStorage => ("Data and storage", "Save or restore a backup, free up space".into()),
            Downloads => ("Downloads", self.downloads_summary().into()),
            Translations => {
                let running = self.translating.len();
                ("Translations", if running > 0 { format!("{running} running · see progress and details").into() } else { "Progress, results, and why one failed".into() })
            }
            MoveLibrary => ("Move library to another source", "When a site closes or another has better copies".into()),
            Settings => ("Settings", "Appearance, Library, Reader, Player, Browse".into()),
            About => ("About", "Version 0.6.1".into()),
        }
    }

    /// Lines (1 or 2) the row's description takes: the room is the row's width less the
    /// icon on the left and the switch or arrow on the right.
    pub fn more_row_lines(&self, row: MoreRow) -> usize {
        let toggle = matches!(row, MoreRow::DownloadedOnly | MoreRow::Incognito);
        let avail = self.content_width() / self.density - 58.0 - if toggle { 72.0 } else { 34.0 };
        let em = if self.modern() { 13.0 } else { 12.0 };
        desc_lines(&self.more_row_text(row).1, em, avail)
    }

    /// Lines (1 or 2) the grey line of Settings hub row `i` takes.
    pub fn hub_row_lines(&self, i: usize) -> usize {
        let Some(sec) = SettingsSection::HUB.get(i) else { return 1 };
        let em = if self.modern() { 13.0 } else { 12.0 };
        desc_lines(sec.subtitle_for(self.desktop), em, self.width / self.density - 58.0 - 24.0)
    }

    /// Height of Settings hub row `i` on screen.
    pub fn hub_row_h(&self, i: usize) -> f32 {
        row_height_dp(HUB_ROW_H, self.hub_row_lines(i), DESC_LINE_DP) * self.density
    }

    /// Top of Settings hub row `i`, from the top of the list.
    pub fn hub_row_top(&self, i: usize) -> f32 {
        (0..i).map(|k| self.hub_row_h(k)).sum()
    }

    /// Total height of the Settings hub list.
    pub fn hub_total_h(&self) -> f32 {
        self.hub_row_top(SettingsSection::HUB.len())
    }

    /// Which hub row a point `rel_y` down the list (before scrolling) is in.
    pub fn hub_row_at(&self, rel_y: f32) -> Option<usize> {
        (0..SettingsSection::HUB.len()).find(|&i| rel_y >= self.hub_row_top(i) && rel_y < self.hub_row_top(i + 1))
    }

    /// Where the first row starts, before scrolling: under the header, and under the
    /// new-look note while it shows.
    pub fn more_top(&self) -> f32 {
        let note = if self.new_look_note_shown() { NOTE_SPACE } else { 0.0 };
        (HEADER_H + note) * self.density
    }

    /// Old libraries stay on Classic; they get one note on More about the new look. It goes
    /// once it has been closed or tapped, or once they are on Modern.
    pub fn new_look_note_shown(&self) -> bool {
        self.settings.look == Look::Classic && !self.settings.new_look_note_seen && self.screen == Screen::Main(MainTab::More)
    }

    /// The note's card on screen.
    pub fn new_look_note_rect(&self) -> Rect {
        let d = self.density;
        Rect::new(self.content_left() + 12.0 * d, self.header_bottom() + (HEADER_H + 6.0) * d - self.scroll_y, self.content_width() - 24.0 * d, NOTE_H * d)
    }

    /// The close mark on the note's right end (a roomy touch target).
    pub fn new_look_note_close_rect(&self) -> Rect {
        let r = self.new_look_note_rect();
        let s = 56.0 * self.density;
        Rect::new(r.x + r.w - s, r.y + (r.h - s) * 0.5, s, s)
    }

    fn mark_new_look_note_seen(&mut self, db: &MangaDb) {
        self.settings.new_look_note_seen = true;
        let _ = db.save_settings(&self.settings);
    }

    /// Where row `row` is on screen: `(top, height)`.
    pub fn more_row_y(&self, row: MoreRow) -> (f32, f32) {
        let (y, h) = self.more_layout().into_iter().find(|(_, _, r)| *r == row).map_or((0.0, 0.0), |(y, h, _)| (y, h));
        (self.header_bottom() + y - self.scroll_y, h)
    }

    pub(crate) fn more_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if self.new_look_note_shown() {
            let note = self.new_look_note_rect();
            if note.contains(x, y) {
                let close = self.new_look_note_close_rect();
                self.mark_new_look_note_seen(db);
                if !close.contains(x, y) {
                    self.push_screen(Screen::SettingsSub(SettingsSection::Appearance));
                }
                return;
            }
        }
        let rel_y = y - self.header_bottom() + self.scroll_y;
        let Some((_, _, row)) = self.more_layout().into_iter().find(|(ry, h, _)| rel_y >= *ry && rel_y < ry + h) else { return };
        match row {
            MoreRow::DownloadedOnly => {
                self.settings.downloaded_only = !self.settings.downloaded_only;
                let _ = db.save_settings(&self.settings);
            }
            MoreRow::Incognito => {
                self.settings.incognito_mode = !self.settings.incognito_mode;
                let _ = db.save_settings(&self.settings);
                self.toast(if self.settings.incognito_mode { "Incognito mode enabled (history paused)" } else { "Incognito mode disabled" });
            }
            MoreRow::PrivateLibrary => {
                if self.private_unlocked {
                    self.reload_private_library(db);
                    self.private_count = self.private_library.len();
                    self.push_screen(Screen::PrivateLibrary);
                } else {
                    self.request_private_unlock(PendingPrivateAction::OpenPrivateLibrary);
                }
            }
            MoreRow::Categories => {
                self.categories = db.list_categories().unwrap_or_default();
                self.push_screen(Screen::Categories);
            }
            MoreRow::DataStorage => self.push_screen(Screen::SettingsSub(SettingsSection::DataStorage)),
            MoreRow::Downloads => self.open_downloads(),
            MoreRow::Translations => self.open_translations(db),
            MoreRow::MoveLibrary => self.open_migrate_list(),
            MoreRow::Settings => self.push_screen(Screen::Settings),
            MoreRow::About => self.push_screen(Screen::SettingsSub(SettingsSection::About)),
        }
    }

    /// More > "Move library to another source": the sources your library uses.
    pub fn open_migrate_list(&mut self) {
        self.migrate_sources_selected.clear();
        self.push_screen(Screen::MigrateList);
    }

    /// The bar that moves every ticked source's titles at once.
    pub fn migrate_sources_bar_top(&self) -> f32 {
        self.height - self.bot_ins - 64.0 * self.density
    }

    /// A tap on the source list: the tick box on the right picks a whole source (the bar
    /// at the bottom then moves all its titles); with nothing ticked, a row opens its titles.
    pub(crate) fn migrate_list_tap(&mut self, x: f32, y: f32) {
        let d = self.density;
        if !self.migrate_sources_selected.is_empty() && y >= self.migrate_sources_bar_top() {
            self.start_bulk_migrate_sources();
            return;
        }
        let list = self.migrate_sources();
        let (sec_h, row_h) = (34.0 * d, 64.0 * d);
        let rel_y = y - self.header_bottom() + self.scroll_y;
        if rel_y < sec_h {
            return;
        }
        let Some(ms) = list.get(((rel_y - sec_h) / row_h) as usize) else { return };
        if x > self.width - 82.0 * d || !self.migrate_sources_selected.is_empty() {
            self.toggle_migrate_source_select(ms.source_id);
        } else {
            self.migrate_source_id = ms.source_id;
            self.migrate_source_name = ms.name.clone();
            self.push_screen(Screen::MigrateSource);
        }
    }
}
