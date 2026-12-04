//! Modern's category chips slide sideways under a finger (or the mouse wheel); there are no
//! arrows. The drawing side sets `cat_total_w` and `cat_chip_spans`.

use super::*;

impl AppState {
    /// The strip's place on screen.
    pub fn cat_strip_rect(&self) -> Rect {
        Rect::new(self.content_left(), self.header_bottom(), self.content_width(), self.cat_strip_h())
    }

    /// True when the sliding strip is on screen: Modern, the library, with category tabs.
    pub fn cat_strip_slides(&self) -> bool {
        self.modern() && self.screen == Screen::Main(MainTab::Library) && self.has_category_tabs() && !self.search_active
    }

    /// How far the strip can slide.
    pub fn cat_max_scroll(&self) -> f32 {
        (self.cat_total_w - self.content_width()).max(0.0)
    }

    pub(super) fn cat_strip_hit(&self, x: f32, y: f32) -> bool {
        self.cat_strip_slides() && self.cat_strip_rect().contains(x, y)
    }

    /// A drag that started on the strip: it slides sideways (on the desktop, wheel turns
    /// come as drags, up or down, so either way slides it). A mostly vertical finger on a
    /// phone leaves the strip and scrolls the page as usual.
    pub(super) fn drag_cat_strip(&mut self, x: f32, y: f32) -> bool {
        let Some(start) = self.cat_drag_start else { return false };
        let (dx, dy) = (x - self.touch.start_x, y - self.touch.start_y);
        let amount = if self.desktop { dx + dy } else if dx.abs() >= dy.abs() { dx } else { return false };
        self.cat_scroll = (start - amount).clamp(0.0, self.cat_max_scroll());
        true
    }
}
