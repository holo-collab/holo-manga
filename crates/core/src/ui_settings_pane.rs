//! Settings in two panes on the wide touch layout (the opened Fold, a tablet): the list of
//! sections on the left, the chosen section's page on the right. The right pane IS the
//! section's own page (`Screen::SettingsSub`), laid out in the room the list leaves; the list
//! is drawn at negative page positions, beside it, so every menu, panel and tap of the page
//! works as it does on a phone.

use super::glass_parts::{self as gp, HeaderKind, Trailing};
use super::*;

/// The list of sections, with its margin, in dp.
pub const SETTINGS_PANE_W_DP: f32 = 230.0;
/// A row of the list: 56 dp tall (over the 44 dp a finger needs), 4 dp apart.
pub const SETTINGS_LIST_ROW_DP: f32 = gp::ROW_MIN_ONE_DP;
const LIST_GAP_DP: f32 = 4.0;
/// The list's own room: from the strip's left edge, and short of the section's page.
const LIST_LEFT_DP: f32 = 16.0;
const LIST_RIGHT_DP: f32 = 8.0;

impl AppState {
    /// A section of the Settings page's list (the sections `SettingsSection::HUB` has); the AI
    /// service form and About open as pages of their own.
    pub(crate) fn in_settings_list(sec: SettingsSection) -> bool {
        SettingsSection::HUB.contains(&sec)
    }

    /// The sections of the Settings list on this platform.
    pub fn hub_sections(&self) -> Vec<SettingsSection> {
        SettingsSection::hub_for(&self.platform_lacks)
    }

    /// The room beside the rail is wide enough for two panes: measured on the window, not on
    /// the page (which the list narrows).
    pub fn pane_room_ok(&self) -> bool {
        self.modern()
            && !self.desktop
            && self.window_width > 0.0
            && self.phone_rail_layout()
            && (self.window_width - RAIL_GLASS_W_DP * self.density) / self.density.max(1.0) >= 560.0
    }

    /// The Settings page (or one of its sections) with room for two panes.
    pub fn settings_two_pane(&self) -> bool {
        let on_settings = match self.screen {
            Screen::Settings => true,
            Screen::SettingsSub(sec) => Self::in_settings_list(sec),
            _ => false,
        };
        on_settings && self.rail_on() && self.pane_room_ok()
    }

    /// How much of the page's left the list of sections takes (pixels), 0 when it is not there.
    pub fn pane_left(&self) -> f32 {
        if self.more_two_col() {
            MORE_PANE_W_DP * self.density
        } else if self.settings_two_pane() {
            SETTINGS_PANE_W_DP * self.density
        } else {
            0.0
        }
    }

    /// Settings, on a screen that can show two panes, is the open section; a section of the
    /// list remembers itself, so Settings opens on the last one shown.
    pub(crate) fn settings_pane_sync(&mut self) {
        // A computer's two-column More page has its own rule.
        self.more_page_sync();
        if self.screen == Screen::Settings && self.rail_on() && self.pane_room_ok() {
            self.screen = Screen::SettingsSub(self.settings_pane);
        }
        if let Screen::SettingsSub(sec) = self.screen {
            if Self::in_settings_list(sec) {
                self.settings_pane = sec;
            }
        }
    }

    /// The list's first row starts here (page position), before scrolling.
    fn list_top(&self) -> f32 {
        self.header_bottom() + gp::PAGE_TOP_DP * self.density
    }

    fn list_content_h(&self) -> f32 {
        let n = self.hub_sections().len() as f32;
        (n * SETTINGS_LIST_ROW_DP + (n - 1.0) * LIST_GAP_DP + gp::PAGE_TOP_DP + 16.0) * self.density
    }

    /// The list's rows, in page positions (left of 0), top to bottom, as scrolled.
    pub fn settings_list_rows(&self) -> Vec<Rect> {
        if !self.settings_two_pane() {
            return Vec::new();
        }
        let d = self.density;
        let x = -SETTINGS_PANE_W_DP * d + LIST_LEFT_DP * d;
        let w = (SETTINGS_PANE_W_DP - LIST_LEFT_DP - LIST_RIGHT_DP) * d;
        let top = self.list_top() - self.settings_list_scroll;
        (0..self.hub_sections().len()).map(|i| Rect::new(x, top + i as f32 * (SETTINGS_LIST_ROW_DP + LIST_GAP_DP) * d, w, SETTINGS_LIST_ROW_DP * d)).collect()
    }

    /// How far the list can be scrolled (0 when all of it fits).
    pub fn settings_list_max_scroll(&self) -> f32 {
        if self.more_two_col() {
            return self.more_list_max_scroll();
        }
        if !self.settings_two_pane() {
            return 0.0;
        }
        (self.list_content_h() - (self.page_bottom() - self.header_bottom())).max(0.0)
    }

    /// A finger moved the list by `dy` pixels.
    pub(crate) fn settings_list_drag(&mut self, dy: f32) {
        self.settings_list_scroll = (self.settings_list_scroll - dy).clamp(0.0, self.settings_list_max_scroll());
    }

    /// The touch began on the list or its header (left of the section's page).
    pub(crate) fn touch_on_settings_list(&self, x: f32) -> bool {
        (self.settings_two_pane() || self.more_two_col()) && x < 0.0
    }

    /// A tap on the list at page position (x, y): that section opens on the right.
    pub(crate) fn settings_list_tap(&mut self, x: f32, y: f32) -> bool {
        if !self.touch_on_settings_list(x) || y < self.header_bottom() {
            return false;
        }
        let Some(i) = self.settings_list_rows().iter().position(|r| r.contains(x, y)) else { return true };
        let sec = self.hub_sections()[i];
        if self.screen != Screen::SettingsSub(sec) {
            self.screen = Screen::SettingsSub(sec);
            self.settings_pane = sec;
            self.scroll_y = 0.0;
            self.fling_vel = 0.0;
            self.close_inline_search();
        }
        true
    }

    /// The header of the list: the Back button and the page's name ("Settings"), in page
    /// positions (left of 0).
    pub fn settings_list_header(&self) -> gp::HeaderRects {
        if self.more_two_col() {
            return self.more_list_header();
        }
        let d = self.density;
        gp::header(HeaderKind::Opened, -SETTINGS_PANE_W_DP * d, SETTINGS_PANE_W_DP * d, gp::header_cy(self.top_ins, d), d, Trailing::None)
    }

    /// The Back button of the two-pane Settings page, in page positions.
    pub fn settings_list_back(&self) -> Rect {
        self.settings_list_header().lead.unwrap_or_default()
    }
}
