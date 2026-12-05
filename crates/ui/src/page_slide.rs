//! Opening and leaving a page (Modern): the page that comes in slides from the right while the
//! one it covers drifts left and fades, and the other way on Back. Only the page moves; the
//! glass controls (header, bars) are drawn after it and stay where they are. The old page is the
//! last frame's picture of it (what was drawn before its controls), kept while no slide is on.

use manga_core::ui::AppState;
use manga_draw::batch::{Batch, Instance};
use manga_draw::{Rect, Rgba};
use crate::palette::palette;
use std::cell::RefCell;

thread_local! {
    static OLD_PAGE: RefCell<Vec<Instance>> = const { RefCell::new(Vec::new()) };
}

/// Called once per frame when the page and its controls are drawn: puts the slide in, or, when
/// no slide is on, keeps this frame's page as the one a later slide will start from.
pub(crate) fn finish(batch: &mut Batch, st: &AppState) {
    batch.mark_controls();
    if !palette(st).round {
        return;
    }
    OLD_PAGE.with(|old| match st.page_slide_now(st.width) {
        Some(s) => {
            let old = old.borrow();
            batch.slide_page(&old, s.old_dx, s.old_a, s.new_dx, s.new_a);
            // Under both pages: their own colour fading must not show the window behind.
            let under = Rgba::hex(crate::draw_ui::bg(st));
            batch.rect_first(Rect::new(0.0, 0.0, st.width, st.height), under, 0.0);
        }
        None => {
            let mut old = old.borrow_mut();
            old.clear();
            old.extend_from_slice(batch.page_part());
        }
    });
}
