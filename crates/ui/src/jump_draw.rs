//! The chapter list of the reader and the episode list of the player: the panel that grows out
//! of the list button (a sheet along the bottom on a phone). Only the rows in view are drawn;
//! every place comes from `manga_core::ui` (`jump_layout`, `jump_row_rect`), the same the taps use.
//!
//! The same panel, with the version pick's rows, hangs over a title's page (or any page) before
//! the player opens: while the versions are fetched it holds the standard indicator and a line
//! of words, then the versions, or a sentence and a Retry row.

use crate::draw_ui::{bg, control_glass, draw_wait_label};
use crate::glass::{self, Fill};
use crate::list_part::{draw_list, ListLine, ListSpec};
use crate::media_draw::{media_inks, media_pal};
use crate::palette::{palette, Palette};
use manga_core::ui::glass_parts as gp;
use manga_core::ui::{AppState, PanelKind, Screen};
use manga_draw::batch::Batch;
use manga_draw::Rgba;
use manga_platform::render::Renderer;

/// The panel as part of a reader or player frame: the glass that grows from the button, and the
/// rows inside it. Nothing is drawn while it is closed.
pub(crate) fn draw_jump_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = crate::grow::view_of(st, PanelKind::Jump) else { return };
    let from = batch.len();
    if st.jump_open {
        let (ink, soft) = media_inks(st);
        crate::grow::flat_lenses(|| draw_jump_content(gl, r, batch, st, media_pal(st), ink, soft, Fill::Solid, 0, &mut false));
    }
    // Solid: the bars are still drawn behind it and must not show through the words.
    crate::grow::finish(batch, st, &view, from, crate::grow::Frame { pal: media_pal(st), fill: Fill::Solid, under: 0 });
}

/// The version pick as part of a page's frame: the glass that grows over the page, in the page's
/// own palette and glass. Nothing is drawn while it is closed, or over a reader or player.
pub(crate) fn draw_pick_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    if matches!(st.screen, Screen::Reader | Screen::Player) {
        return;
    }
    let Some(view) = crate::grow::view_of(st, PanelKind::Jump) else { return };
    let from = batch.len();
    let mut waiting = false;
    if st.jump_open {
        let pal = palette(st);
        let (ink, soft) = (Rgba::hex(pal.text), if pal.round { Rgba::hex(pal.sub) } else { glass::glass_ink(pal, false) });
        crate::grow::flat_lenses(|| draw_jump_content(gl, r, batch, st, pal, ink, soft, control_glass(st), bg(st), &mut waiting));
    }
    crate::grow::finish(batch, st, &view, from, crate::grow::page_frame(st));
    // The indicator turns: the host keeps drawing for as long as it is shown.
    st.indicator_drawn |= waiting;
}

/// What is inside the panel at its finished place: the shared list part, fed with the rows (or,
/// while something is fetched, the indicator and its words).
#[allow(clippy::too_many_arguments)]
fn draw_jump_content(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, ink: Rgba, soft: Rgba, bar_fill: Fill, bar_under: u32, animating: &mut bool) {
    let (Some(l), Some(list)) = (st.jump_layout(), st.jump_rows()) else { return };
    let rows = &list.rows;
    let wrap = list.note;
    let line = |i: usize| {
        let c = &rows[i];
        ListLine { name: &c.name, sub: &c.sub, current: c.current, read: c.read, downloaded: c.downloaded, heading: c.heading, wrap: wrap && c.heading, lang: &c.lang, error: false, big: false, reserve: 0.0, cover: None, end: crate::list_part::ListEnd::None, quiet: false }
    };
    let spec = ListSpec {
        title: list.title,
        count: &list.count,
        frame: gp::ListFrame { panel: l.panel, bar: l.bar, head: l.head, list: l.list },
        row_h: l.row_h,
        scroll: st.jump_scroll - st.jump_pad(),
        rows: rows.len(),
        line: &line,
        bar_fill,
        bar_under,
        ends: Default::default(),
    };
    draw_list(gl, r, batch, st, pal, ink, soft, &spec);
    if let Some(words) = list.waiting {
        // The kit's "spinner with a label", centred in the body of the panel (as tall as a long list).
        let (cx, cy) = (l.list.x + l.list.w * 0.5, l.list.y + l.list.h * 0.5);
        draw_wait_label(gl, r, batch, pal, animating, st.spin_phase(), st.density, cx, cy, words, l.list.w - 2.0 * gp::SIDE_DP * st.density);
    }
}
