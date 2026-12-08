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
    /// the page and a page scroll never slides the strip.
    pub(super) fn drag_cat_strip(&mut self, x: f32, y: f32) -> bool {
        let Some(start) = self.cat_drag_start else { return false };
        let (dx, dy) = (x - self.touch.start_x, y - self.touch.start_y);
        let owner = *self.cat_gesture.get_or_insert(dx.abs() > dy.abs() && self.cat_max_scroll() > 0.0);
        if !owner {
            return false;
        }
        let amount = dx;
        self.cat_scroll = (start - amount).clamp(0.0, self.cat_max_scroll());
        true
    }
}
