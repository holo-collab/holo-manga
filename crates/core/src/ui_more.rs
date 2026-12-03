//! The More tab's rows, in one list shared by drawing and taps.

use super::*;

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
const GAP: f32 = 12.0;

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
        let mut y = HEADER_H * d;
        for (gi, g) in groups.iter().enumerate() {
            if gi > 0 {
                y += GAP * d;
            }
            for row in g.iter() {
                out.push((y, ROW_H * d, *row));
                y += ROW_H * d;
            }
        }
        out
    }

    /// Where row `row` is on screen: `(top, height)`.
    pub fn more_row_y(&self, row: MoreRow) -> (f32, f32) {
        let (y, h) = self.more_layout().into_iter().find(|(_, _, r)| *r == row).map_or((0.0, 0.0), |(y, h, _)| (y, h));
        (self.header_bottom() + y - self.scroll_y, h)
    }

    pub(crate) fn more_tap(&mut self, y: f32, db: &MangaDb) {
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
