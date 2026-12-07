//! Big-screen mode: the side menu and the options lists. Both are a panel (the menu from the
//! left edge, a list from the right) with a head and rows; where everything sits comes from
//! `AppState::big_panel_layout`, the same answer the highlight's targets use. The page behind
//! is dimmed by the shared frame before this runs; nothing here dims again.

use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::Rect;
use manga_platform::render::Renderer;

use crate::big_parts_draw as parts;

pub(crate) fn draw(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let Some(l) = st.big_panel_layout() else { return };
    // The row that is lit is the one the highlight is on; settle it before drawing.
    let _ = st.big_focus_target();
    let lit = st.big_focus_rect();
    let g = manga_core::ui::big_parts::menu_geom(st.window_w(), st.height);
    parts::panel(batch, st, l.panel, l.right);
    let (x, w) = l.rows.first().map_or((l.panel.x, l.panel.w), |row| (row.0.x, row.0.w));
    parts::panel_head(gl, r, batch, st, Rect::new(x, g.head_y, w, 0.0), &l.head, !l.right);
    if let Some((words, area)) = &l.text {
        parts::wrapped_words(gl, r, batch, st, *area, words);
    }
    for (rect, label) in &l.rows {
        parts::menu_row(gl, r, batch, st, *rect, label, lit == Some(*rect));
    }
}
