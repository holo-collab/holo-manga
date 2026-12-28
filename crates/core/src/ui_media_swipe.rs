//! A sideways swipe on the Library, Updates or History page switches Manga | Anime, as a tap on
//! the control does (the same `set_media_kind`, so its motion and Reduce motion are the tap's).
//! Swipe left goes to the right-hand choice (Anime), swipe right to the left-hand one (Manga).
//!
//! Who owns a touch is decided once, when it first moves past the slop: sideways if it went well
//! more sideways than up or down, else the page's own scroll (and the swipe stays out of it for
//! the rest of that touch). Phones and tablets only: a computer's sideways wheel looks like a
//! drag, so a computer's window keeps to the control. A touch that begins on the header, the tab bar or the chips (which
//! slide sideways themselves), or while a sheet, a menu, a search or picking is open, never
//! counts.

use super::*;

/// How far (dp) a swipe has to travel, or how far a quick flick, and how fast that flick is.
const SWIPE_DP: f32 = 64.0;
const FLICK_DP: f32 = 28.0;
const FLICK_SPEED_DP: f32 = 450.0;
/// Sideways has to beat vertical by this much, at the start and at the end.
const SIDEWAYS_RATIO: f32 = 2.0;

impl AppState {
    /// A touch that begins at (x, y) may turn into the swipe.
    pub(crate) fn media_swipe_allowed(&self, x: f32, y: f32) -> bool {
        // A computer's sideways wheel or trackpad arrives as a drag too: it must not switch the
        // side by accident, so a computer's window keeps to its control.
        !self.desktop
            && !self.in_gesture_strip(x)
            && matches!(self.screen, Screen::Main(MainTab::Library | MainTab::Updates | MainTab::History))
            && self.shows_media_switch()
            && self.media_swipe_open()
            && y >= self.header_bottom()
            && y < self.bottom_bar_top()
            && !(self.use_nav_rail() && x < self.nav_rail_width())
            && !self.on_glass_tab_bar(x, y)
            && !(self.cat_strip_slides() && self.cat_strip_rect().contains(x, y))
    }

    /// Nothing is open over the page: no sheet, menu, panel, dialog, search or picking.
    fn media_swipe_open(&self) -> bool {
        !(self.lib_sheet_open
            || self.migrate_confirm.is_some()
            || self.choice_menu.is_some()
            || self.cover_menu.is_some()
            || self.title_menu.is_some()
            || self.pop_ghost.is_some()
            || self.history_dialog.is_some()
            || self.search_active
            || self.selecting_titles()
            || self.touch.long_fired)
    }

    /// The finger moved past the slop: true when this touch is the swipe's (the page does not
    /// scroll or pull for it).
    pub(crate) fn media_swipe_move(&mut self, x: f32, y: f32) -> bool {
        if !self.media_swipe_start {
            return false;
        }
        let (dx, dy) = ((x - self.touch.start_x).abs(), (y - self.touch.start_y).abs());
        let open = self.media_swipe_open();
        let sideways = dx > SIDEWAYS_RATIO * dy;
        *self.media_swipe.get_or_insert(sideways && open)
    }

    /// The finger lifted: a swipe that went far or fast enough switches the control. True when
    /// the touch was the swipe's (it is never a tap or a glide, whatever it did).
    pub(crate) fn media_swipe_finish(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        let owned = self.media_swipe == Some(true);
        self.media_swipe = None;
        self.media_swipe_start = false;
        if !owned {
            return false;
        }
        let d = self.density;
        let (dx, dy) = (x - self.touch.start_x, y - self.touch.start_y);
        let far = dx.abs() >= SWIPE_DP * d;
        let quick = dx.abs() >= FLICK_DP * d && self.touch.vel_x.abs() >= FLICK_SPEED_DP * d && self.touch.vel_x.signum() == dx.signum();
        if (far || quick) && dx.abs() > SIDEWAYS_RATIO * dy.abs() && self.media_swipe_open() {
            let kinds = self.available_media_kinds();
            let cur = kinds.iter().position(|&k| k == self.media_kind()).unwrap_or(0) as i32;
            let step = if dx < 0.0 { 1 } else { -1 };
            let next = cur + step;
            if next >= 0 && (next as usize) < kinds.len() {
                self.set_media_kind(kinds[next as usize], db);
            }
        }
        true
    }
}
