//! The chapter list of the reader and the episode list of the player: the panel that grows out
//! of the list button (a sheet along the bottom on a phone). Only the rows in view are drawn;
//! every place comes from `manga_core::ui` (`jump_layout`, `jump_row_rect`), the same the taps use.

use crate::glass::Fill;
use crate::list_part::{draw_list, ListLine, ListSpec};
use crate::media_draw::{media_inks, media_pal};
use manga_core::ui::glass_parts as gp;
use manga_core::ui::{AppState, PanelKind};
use manga_draw::batch::Batch;
use manga_platform::render::Renderer;

/// The panel as part of a reader or player frame: the glass that grows from the button, and the
/// rows inside it. Nothing is drawn while it is closed.
pub(crate) fn draw_jump_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = crate::grow::view_of(st, PanelKind::Jump) else { return };
    let from = batch.len();
    if st.jump_open {
        crate::grow::flat_lenses(|| draw_jump_content(gl, r, batch, st));
    }
    // Solid: the bars are still drawn behind it and must not show through the words.
    crate::grow::finish(batch, st, &view, from, crate::grow::Frame { pal: media_pal(st), fill: Fill::Solid, under: 0 });
}

/// What is inside the panel at its finished place: the shared list part, fed with the rows.
fn draw_jump_content(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let (Some(l), Some(list)) = (st.jump_layout(), st.jump_rows()) else { return };
    let pal = media_pal(st);
    let (ink, soft) = media_inks(st);
    let rows = &list.rows;
    let line = |i: usize| {
        let c = &rows[i];
        ListLine { name: &c.name, sub: &c.sub, current: c.current, read: c.read, downloaded: c.downloaded, heading: c.heading }
    };
    let spec = ListSpec { title: list.title, count: &list.count, frame: gp::ListFrame { panel: l.panel, bar: l.bar, head: l.head, list: l.list }, row_h: l.row_h, scroll: st.jump_scroll, rows: rows.len(), line: &line };
    draw_list(gl, r, batch, st, pal, ink, soft, &spec);
}
