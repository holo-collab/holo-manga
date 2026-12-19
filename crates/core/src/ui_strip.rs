//! Modern's category chips slide sideways under a finger (or the mouse wheel); there are no
//! arrows. The drawing side sets `cat_total_w` and `cat_chip_spans`.

use super::*;

impl AppState {
    /// The strip's place on screen.
    pub fn cat_strip_rect(&self) -> Rect {
        // The phone Library's chips scroll with the page; their 48 dp band is 6 above them.
        let top = self.flow_strip_top().unwrap_or_else(|| self.header_bottom());
        Rect::new(self.content_left(), top, self.content_width() - self.continue_reserve(), self.cat_strip_h())
    }

    /// True when the sliding strip is on screen: Modern, the library, with category tabs.
    pub fn cat_strip_slides(&self) -> bool {
        self.modern() && self.screen == Screen::Main(MainTab::Library) && self.has_category_tabs() && !self.search_active
    }

    /// How far the strip can slide.
    pub fn cat_max_scroll(&self) -> f32 {
        (self.cat_total_w - (self.content_width() - self.continue_reserve())).max(0.0)
    }

    pub(super) fn cat_strip_hit(&self, x: f32, y: f32) -> bool {
        // Only the part under the header is on show: chips hidden behind it take no drags.
        self.cat_strip_slides() && y >= self.header_bottom() && self.cat_strip_rect().contains(x, y)
    }

    /// A drag that started on the strip. Who owns the gesture is decided once, when it first
    /// moves: the strip if it went mostly sideways and the chips overflow, else the page (the
    /// chips are the first row of the scrolling page, so a wheel turned or a finger dragged up
    /// or down over them scrolls it). It is kept that way to the end: a strip slide never flings
    /// the page and a page scroll never slides the strip. Uses incremental deltas after commit
    /// so reversing at either edge responds immediately with zero dead-zone.
    pub(super) fn drag_cat_strip(&mut self, x: f32, y: f32, step_dx: f32) -> bool {
        if self.cat_drag_start.is_none() {
            return false;
        }
        let (dx, dy) = (x - self.touch.start_x, y - self.touch.start_y);
        let mut first_commit = false;
        if self.cat_gesture.is_none() {
            let sideways = dx.abs() > dy.abs() && self.cat_max_scroll() > 0.0;
            self.cat_gesture = Some(sideways);
            first_commit = sideways;
        }
        if self.cat_gesture != Some(true) {
            return false;
        }
        let delta = if first_commit { dx } else { step_dx };
        self.cat_scroll = (self.cat_scroll - delta).clamp(0.0, self.cat_max_scroll());
        true
    }

    /// Advances inertial 120 Hz horizontal glide for Modern's category chip strip.
    pub(super) fn step_cat_strip_fling(&mut self, dt: f32) {
        if !self.cat_strip_slides() {
            self.cat_scroll_vel = 0.0;
            return;
        }
        if self.touch.active {
            return;
        }
        let max = self.cat_max_scroll();
        if self.cat_scroll_vel.abs() > 14.0 && max > 0.0 {
            self.cat_scroll = (self.cat_scroll - ui_touch::glide_distance(self.cat_scroll_vel, dt)).clamp(0.0, max);
            self.cat_scroll_vel = ui_touch::glide_step(self.cat_scroll_vel, dt, self.density);
            if self.cat_scroll <= 0.0 || self.cat_scroll >= max {
                self.cat_scroll_vel = 0.0;
            }
        } else {
            self.cat_scroll_vel = 0.0;
        }
    }
}
