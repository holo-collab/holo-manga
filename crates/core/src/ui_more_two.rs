//! On a computer, in the Modern look, the More tab and the Settings page are one page of two
//! columns, as macOS System Settings is: a list on the left (the switches, the pages that open
//! on their own, then the Settings sections), the chosen section on the right.
//!
//! The right column IS the section's own page (`Screen::SettingsSub`), laid out in the room the
//! list leaves, and the list is drawn at negative page positions beside it (as the opened Fold
//! does for Settings alone), so every menu, panel and click of a section works as it does on
//! the narrow page. One rule, `more_two_col`, says when this page is showing.

use super::glass_parts::{self as gp, HeaderKind, Trailing};
use super::ui_settings_wide::WIDE_SECTIONS;
use super::*;

/// The list's strip, margins included, in dp. Wide enough for "Reading isn't added to
/// history" (196 dp of words, the longest note in it) beside its switch, with a little over.
pub const MORE_PANE_W_DP: f32 = 344.0;
/// The least the section's column is wide for the two-column page to be used.
pub const MORE_COLUMN_MIN_DP: f32 = 360.0;
/// The most the section's column is wide: 720 dp of cards (plus the page's own margins).
pub const MORE_COLUMN_MAX_DP: f32 = 720.0;
/// A switch row (single line), page row (title + subtitle), and section row (title only).
const SWITCH_ROW_DP: f32 = gp::ROW_MIN_ONE_DP;
const PAGE_ROW_DP: f32 = gp::ROW_MIN_TWO_DP;
const SECTION_ROW_DP: f32 = 44.0;
/// The grey heading over the sections ("Settings") and the breathing room under it.
const HEADING_DP: f32 = 24.0;
const HEADING_GAP_DP: f32 = 8.0;
/// Space between rows, and between the three groups.
const ROW_GAP_DP: f32 = 4.0;
const GROUP_GAP_DP: f32 = 18.0;
/// The list's room: from the strip's left edge, and short of the section's page.
const LIST_LEFT_DP: f32 = 16.0;
const LIST_RIGHT_DP: f32 = 8.0;
/// Inside a list row: the space at each side, the icon, and the space round the words.
const ROW_PAD_DP: f32 = 12.0;
const ROW_ICON_DP: f32 = 24.0;
const ROW_SPACE_DP: f32 = 10.0;

/// What a row of the list is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoreItem {
    /// A switch that works in place.
    Switch(MoreRow),
    /// A row that opens a page of its own.
    Page(MoreRow),
    /// A Settings section, shown on the right.
    Section(SettingsSection),
}

/// One row of the list, in page positions (left of 0), as scrolled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoreListRow {
    pub item: MoreItem,
    pub rect: Rect,
    /// 0 for the switches, 1 for the pages, 2 for the sections.
    pub group: u8,
}

/// The list's items in order, each with its group.
fn items() -> impl Iterator<Item = (MoreItem, u8)> {
    use MoreRow::*;
    [DownloadedOnly, Incognito]
        .into_iter()
        .map(|r| (MoreItem::Switch(r), 0))
        .chain([PrivateLibrary, Statistics, Categories, SwitchSources, Downloads, Addons, Translations].into_iter().map(|r| (MoreItem::Page(r), 1)))
        .chain(WIDE_SECTIONS.into_iter().map(|s| (MoreItem::Section(s), 2)))
}

impl AppState {
    /// A computer's window in the Modern look with the room for the side panel, the list and a
    /// section's column at least 360 dp wide (a window from 984 dp): where More and Settings are
    /// one page. (Whatever screen is showing.) Between 900 and 984 dp the old pages stay: a
    /// column that narrow cut the look tiles and the notes.
    pub fn more_two_layout(&self) -> bool {
        if !(self.desktop && self.modern() && self.settings_one_page()) {
            return false;
        }
        let d = self.density.max(0.01);
        let room = self.window_width / d - ui_parts::DESK_SIDE_DP - ui_parts::MARGIN_DP - MORE_PANE_W_DP;
        room >= MORE_COLUMN_MIN_DP
    }

    /// The two-column page is showing: the layout has it, and the screen is the More tab, the
    /// Settings page or one of its sections (the AI service form included).
    pub fn more_two_col(&self) -> bool {
        self.more_two_layout() && (matches!(self.screen, Screen::Main(MainTab::More) | Screen::Settings | Screen::SettingsSub(_)) || self.more_page_in_col())
    }

    /// The page a row of the list opens in the right column (the five pages of the list that
    /// are not Settings sections), or `None` for any other screen.
    pub(crate) fn more_page_row(screen: &Screen) -> Option<MoreRow> {
        match screen {
            Screen::PrivateLibrary => Some(MoreRow::PrivateLibrary),
            Screen::Categories => Some(MoreRow::Categories),
            Screen::MigrateList => Some(MoreRow::SwitchSources),
            Screen::Downloads => Some(MoreRow::Downloads),
            Screen::Addons => Some(MoreRow::Addons),
            Screen::Translations => Some(MoreRow::Translations),
            Screen::Statistics | Screen::StatisticsList(_) => Some(MoreRow::Statistics),
            _ => None,
        }
    }

    /// One of the list's own pages is the screen, opened from the list (the More tab is all that
    /// is under it): it sits in the right column. Opened from anywhere else (a title's menu, a
    /// link in a message) it is the whole page, as before.
    fn more_page_in_col(&self) -> bool {
        Self::more_page_row(&self.screen).is_some() && matches!(self.back_stack.as_slice(), [(Screen::Main(MainTab::More), _)])
    }

    /// The screen is what the right column shows for a row of the list (a section or one of
    /// the pages), on the two-column page.
    pub(crate) fn more_screen_in_col(&self) -> bool {
        self.more_two_col() && (matches!(self.screen, Screen::SettingsSub(s) if Self::in_more_list(s)) || self.more_page_in_col())
    }

    /// The list's row that is chosen: the page on the right, else the last section.
    pub fn more_chosen(&self) -> MoreItem {
        match Self::more_page_row(&self.screen) {
            Some(row) if self.more_two_col() => MoreItem::Page(row),
            _ => MoreItem::Section(self.settings_pane),
        }
    }

    /// Runs `open` (which pushes one of the list's pages), and when the list's right column is
    /// what is showing, makes the page take the column's place rather than stack on it: only
    /// the More tab stays under it, so the list stays and Back is a section's Back. Opened
    /// from anywhere else it is pushed as always.
    pub(crate) fn open_in_more_col(&mut self, open: impl FnOnce(&mut Self)) {
        let in_col = self.more_screen_in_col() || (self.more_two_col() && matches!(self.screen, Screen::SettingsSub(SettingsSection::AiService | SettingsSection::DiySync | SettingsSection::LanTransfer)));
        open(self);
        if in_col && Self::more_page_row(&self.screen).is_some() && matches!(self.back_stack.first(), Some((Screen::Main(MainTab::More), _))) {
            self.back_stack.truncate(1);
            self.refresh_secure_screen();
        }
    }

    /// Puts `next` (a section or one of the pages) in the right column in place of what is
    /// there, with the list staying: no page is pushed, the AI service form's step is dropped.
    pub(crate) fn more_show_in_col(&mut self, next: Screen) {
        if matches!(self.screen, Screen::SettingsSub(SettingsSection::AiService | SettingsSection::DiySync | SettingsSection::LanTransfer)) && matches!(self.back_stack.last(), Some((Screen::SettingsSub(_), _))) {
            self.back_stack.pop();
        }
        if self.screen == next {
            return;
        }
        self.screen = next.clone();
        if let Screen::SettingsSub(sec) = next {
            self.settings_pane = sec;
        }
        self.scroll_y = 0.0;
        self.fling_vel = 0.0;
        self.close_inline_search();
        self.lib_sheet_open = false;
        self.clear_private_armed = false;
        self.refresh_secure_screen();
        self.sync_inline_search();
    }

    /// A section the list shows on the right (the AI service form is a page of Translation).
    pub(crate) fn in_more_list(sec: SettingsSection) -> bool {
        WIDE_SECTIONS.contains(&sec)
    }

    /// The page's own column: the room the list leaves, up to the cap.
    pub(crate) fn more_column_width(&self, frame_room: f32) -> f32 {
        // Downloads and Categories flow their cards into columns as the room allows (two from
        // 800 dp); every other page is one column of cards.
        let cap = if matches!(self.screen, Screen::Downloads | Screen::Categories) { ui_flow::PAGE_MAX_DP } else { MORE_COLUMN_MAX_DP };
        ui_flow::page_width((frame_room - self.pane_left()).max(1.0), self.density, true, cap)
    }

    /// The tab or the Settings page, on a window with the two columns, becomes the section last
    /// looked at, with the More tab under it (so Back from the page, and the lit tab, are as
    /// they were); a section of the list is the one remembered.
    pub(crate) fn more_page_sync(&mut self) {
        if !self.more_two_layout() {
            return;
        }
        match self.screen {
            Screen::Main(MainTab::More) => {
                self.back_stack.push((Screen::Main(MainTab::More), 0.0));
                self.screen = Screen::SettingsSub(self.settings_pane);
                self.scroll_y = 0.0;
                self.fling_vel = 0.0;
            }
            Screen::Settings => self.screen = Screen::SettingsSub(self.settings_pane),
            _ => {}
        }
        if let Screen::SettingsSub(sec) = self.screen {
            if Self::in_more_list(sec) {
                self.settings_pane = sec;
            }
        }
    }

    /// The page itself is on the screen with nothing under it but the tab: Back leaves it.
    pub(crate) fn more_page_is_root(&self) -> bool {
        self.more_screen_in_col() && matches!(self.back_stack.as_slice(), [(Screen::Main(MainTab::More), _)])
    }

    /// The list's name, over it.
    pub fn more_list_title(&self) -> &'static str {
        "More"
    }

    fn more_list_top(&self) -> f32 {
        self.header_bottom() + gp::PAGE_TOP_DP * self.density
    }

    /// Each row's `(item, group, top, height)` from the list's first row, before scrolling, and
    /// the whole list's height.
    fn more_list_layout(&self) -> (Vec<(MoreItem, u8, f32, f32)>, f32) {
        let (rows, _, total) = self.more_list_layout_h();
        (rows, total)
    }

    /// The layout with the top of the sections' heading.
    fn more_list_layout_h(&self) -> (Vec<(MoreItem, u8, f32, f32)>, f32, f32) {
        let d = self.density;
        let mut y = 0.0;
        let mut prev = 0u8;
        let mut heading = 0.0;
        let mut out = Vec::with_capacity(15);
        for (i, (item, group)) in items().enumerate() {
            if i > 0 {
                y += if group != prev { GROUP_GAP_DP } else { ROW_GAP_DP } * d;
                if group != prev && group == 2 {
                    heading = y;
                    y += (HEADING_DP + HEADING_GAP_DP) * d;
                }
            }
            prev = group;
            let h = match item {
                MoreItem::Switch(_) => SWITCH_ROW_DP,
                MoreItem::Page(_) => PAGE_ROW_DP,
                MoreItem::Section(_) => SECTION_ROW_DP,
            } * d;
            out.push((item, group, y, h));
            y += h;
        }
        (out, heading, y)
    }

    /// The grey heading over the sections, in page positions as scrolled, in the rows' own
    /// left edge.
    pub fn more_list_heading(&self) -> Option<Rect> {
        if !self.more_two_col() {
            return None;
        }
        let d = self.density;
        let x = -MORE_PANE_W_DP * d + LIST_LEFT_DP * d + ROW_PAD_DP * d;
        let w = (MORE_PANE_W_DP - LIST_LEFT_DP - LIST_RIGHT_DP - 2.0 * ROW_PAD_DP) * d;
        Some(Rect::new(x, self.more_list_top() - self.settings_list_scroll + self.more_list_layout_h().1, w, HEADING_DP * d))
    }

    /// True when the window rectangle is a row of the computer's side panel (Modern): the
    /// pointer's light is a capsule, fainter than the chosen one.
    pub fn is_side_row_spot(&self, window_rect: Rect) -> bool {
        self.desktop && self.modern() && self.side_frame() > 0.0 && window_rect.x + window_rect.w <= self.side_frame() + 0.5
    }

    /// True when the window rectangle is a row of the list (the pointer's light is a capsule).
    pub fn is_more_list_spot(&self, window_rect: Rect) -> bool {
        self.more_two_col() && window_rect.x >= self.side_frame() && window_rect.x + window_rect.w <= self.side_frame() + self.pane_left() + 0.5
    }

    /// The parts of a list row `rc` (any kind): the icon, the words' room and the end part. The
    /// list is narrower than a page, so its rows keep a little less space round their parts.
    pub fn more_list_grid(rc: Rect, end: gp::RowEnd, d: f32) -> gp::RowGrid {
        let (pad, space, s) = (ROW_PAD_DP * d, ROW_SPACE_DP * d, ROW_ICON_DP * d);
        let (cy, right) = (rc.y + rc.h * 0.5, rc.x + rc.w);
        let lead = Rect::new(rc.x + pad, cy - s * 0.5, s, s);
        let end_rect = match end {
            gp::RowEnd::Switch => Some(Rect::new(right - pad - gp::SWITCH_W_DP * d, cy - gp::SWITCH_H_DP * d * 0.5, gp::SWITCH_W_DP * d, gp::SWITCH_H_DP * d)),
            gp::RowEnd::Glyph => {
                let b = gp::END_BOX_DP * d;
                Some(Rect::new(right - pad + 12.0 * d - b, cy - b * 0.5, b, b))
            }
            _ => None,
        };
        let text_x = lead.x + s + space;
        let stop = end_rect.map_or(right - pad, |e| e.x - space);
        gp::RowGrid { lead: Some(lead), text_x, text_w: (stop - text_x).max(0.0), end: end_rect }
    }

    /// The list's rows, in page positions (left of 0), top to bottom, as scrolled.
    pub fn more_list_rows(&self) -> Vec<MoreListRow> {
        if !self.more_two_col() {
            return Vec::new();
        }
        let d = self.density;
        let x = -MORE_PANE_W_DP * d + LIST_LEFT_DP * d;
        let w = (MORE_PANE_W_DP - LIST_LEFT_DP - LIST_RIGHT_DP) * d;
        let top = self.more_list_top() - self.settings_list_scroll;
        self.more_list_layout().0.into_iter().map(|(item, group, y, h)| MoreListRow { item, rect: Rect::new(x, top + y, w, h), group }).collect()
    }

    /// How far the list can scroll (0 when all of it fits).
    pub(crate) fn more_list_max_scroll(&self) -> f32 {
        if !self.more_two_col() {
            return 0.0;
        }
        let content = self.more_list_layout().1 + (gp::PAGE_TOP_DP + 24.0) * self.density;
        (content - (self.page_bottom() - self.header_bottom())).max(0.0)
    }

    /// The header over the list: its name, no Back (it is a tab's page).
    pub(crate) fn more_list_header(&self) -> gp::HeaderRects {
        let d = self.density;
        gp::header(HeaderKind::Tab, -MORE_PANE_W_DP * d, MORE_PANE_W_DP * d, gp::header_cy(self.top_ins, d), d, Trailing::None)
    }

    /// A click on the list at page position (x, y).
    pub(crate) fn more_list_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if y < self.header_bottom() {
            return;
        }
        let Some(row) = self.more_list_rows().into_iter().find(|r| r.rect.contains(x, y)) else { return };
        match row.item {
            MoreItem::Switch(r) | MoreItem::Page(r) => self.more_row_act(r, db),
            MoreItem::Section(sec) => self.more_show_in_col(Screen::SettingsSub(sec)),
        }
    }

    /// The list's rows that can be clicked, in page positions, for the pointer's light: the
    /// chosen section is not one.
    pub(crate) fn more_list_spots(&self) -> Vec<Rect> {
        self.more_list_rows().into_iter().filter(|r| r.item != self.more_chosen()).map(|r| r.rect).collect()
    }

    /// The glass row that opens or flips what a row of More stands for: the one place both the
    /// narrow More page and the list read.
    pub(crate) fn more_row_act(&mut self, row: MoreRow, db: &MangaDb) {
        match row {
            MoreRow::DownloadedOnly => {
                self.settings.downloaded_only = !self.settings.downloaded_only;
                let _ = db.save_settings(&self.settings);
            }
            MoreRow::Incognito => {
                self.settings.incognito_mode = !self.settings.incognito_mode;
                let _ = db.save_settings(&self.settings);
                self.emit_lan_cache_config(None);
                self.toast(if self.settings.incognito_mode { self.tr("Incognito mode enabled (history paused)") } else { self.tr("Incognito mode disabled") });
            }
            MoreRow::PrivateLibrary => {
                if self.private_unlocked {
                    self.reload_private_library(db);
                    self.private_count = self.private_library.len();
                    self.open_in_more_col(|st| st.push_screen(Screen::PrivateLibrary));
                } else {
                    self.request_private_unlock(PendingPrivateAction::OpenPrivateLibrary);
                }
            }
            MoreRow::Categories => {
                self.categories = db.list_categories().unwrap_or_default();
                self.open_in_more_col(|st| st.push_screen(Screen::Categories));
            }
            MoreRow::SwitchSources => {
                self.open_in_more_col(|st| st.open_migrate_list());
                self.maybe_auto_sync_if_stale(crate::db_sync::now_ms().max(0) as u64, 3_000, db);
            }
            MoreRow::Downloads => self.open_in_more_col(|st| st.open_downloads()),
            MoreRow::Addons => self.open_in_more_col(|st| st.open_addons()),
            MoreRow::Translations => self.open_in_more_col(|st| st.open_translations(db)),
            MoreRow::Statistics => self.open_statistics(db),
            MoreRow::Settings => self.push_screen(Screen::Settings),
            MoreRow::About => self.push_screen(Screen::SettingsSub(SettingsSection::About)),
        }
    }
}
