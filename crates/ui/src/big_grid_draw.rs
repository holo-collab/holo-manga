//! Big-screen mode: the home grid. Every title is a cover tile (the shared part), drawn only
//! when it reaches the content area; the empty library shows one block with a button.

use manga_core::ui::big_parts::*;
use manga_core::ui::{AppState, BigTab};
use manga_draw::batch::{Batch, KIND_GLYPH, KIND_IMAGE, KIND_SHAPE};
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;

use crate::big_parts_draw as parts;

pub(crate) fn draw(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    st.big_grid_arrive();
    let area = st.big_content_rect();
    // The empty block keeps the page's side margins; the tiles use the grid's own.
    let margin = hints_geom(st.window_w(), st.height).left;
    let block = Rect::new(area.x + margin, area.y, area.w - 2.0 * margin, area.h);
    let lib = st.visible_library_shared();
    if lib.is_empty() {
        let hit = st.big_focus_target().is_some();
        if st.lib_titles().is_empty() {
            let anime = st.big_tab() == Some(BigTab::Anime);
            let (line, sub, button) = manga_core::ui::big_grid::GRID_EMPTY;
            let sub = if anime { manga_core::ui::big_grid::GRID_EMPTY_ANIME_SUB } else { sub };
            parts::state_block(gl, r, batch, st, block, line, sub, Some((button, hit)));
        } else {
            let (line, sub) = manga_core::ui::big_grid::GRID_FILTERED;
            parts::state_block(gl, r, batch, st, block, line, sub, Some((manga_core::ui::big_grid::GRID_FILTERED_BUTTON, hit)));
        }
        return;
    }
    let focus = st.big_focus_target().map(|t| t.id);
    let s = st.bs_scale();
    let g = grid_geom(st.window_w(), st.height);
    let hl = hairline(s);
    let from = batch.len();
    for (i, item) in lib.iter().enumerate() {
        let rect = g.tile_rect(i, st.big.scroll);
        // Only the tiles that reach the content area (the bars draw over the edges).
        if rect.y + rect.h <= area.y || rect.y >= area.y + area.h {
            continue;
        }
        let focused = focus == Some(item.id as u64);
        let (mut slide, mut two_lines) = (0.0, false);
        if focused {
            let px = BsText::CoverTitle.px(s);
            let room = rect.w - 2.0 * hl - 20.0 * s;
            let wide = r.measure(&item.title, px, f32::MAX, Weight::Bold);
            st.big_grid_note_title(item.id as u64, (wide - room).max(0.0));
            if wide > room && st.reduced_motion() {
                two_lines = true;
            }
            slide = match st.big.grid.slide {
                Some((id, off, _)) if id == item.id as u64 => off,
                _ => 0.0,
            };
        }
        parts::cover_tile(gl, r, batch, st, rect, item, focused, slide, two_lines);
    }
    cut_to(batch, from, area.y, area.y + area.h);
}

/// Cuts what was drawn from `from` on at the lines `y0` and `y1`, so a row that is only partly
/// on screen shows as far as the top bar and the hints strip and nothing hangs out of the
/// window. Pictures and letters are cut with their share of the image; a box is cut to size;
/// a tile's thin outline is drawn again as its two sides (and the edge that is still in view)
/// so the cut does not add a line of its own.
pub(crate) fn cut_to(batch: &mut Batch, from: usize, y0: f32, y1: f32) {
    let mut lines: Vec<(Rect, Rgba)> = Vec::new();
    let end = batch.len();
    batch.map_range(from, end, |mut i| {
        let (top, h) = (i.rect[1], i.rect[3]);
        let (a, b) = (top.max(y0), (top + h).min(y1));
        if h <= 0.0 || (b - a - h).abs() < 0.001 {
            return i;
        }
        if b - a <= 0.0 {
            i.color = [0.0; 4];
            return i;
        }
        let kind = i.params[3];
        if kind == KIND_SHAPE && i.params[1] > 0.0 {
            // An outline: its sides and the edges still in view, as plain lines.
            let (x, w, bw) = (i.rect[0], i.rect[2], i.params[1]);
            let c = if i.color[3] > 0.0 { Rgba([i.color[0] / i.color[3], i.color[1] / i.color[3], i.color[2] / i.color[3], i.color[3]]) } else { Rgba([0.0; 4]) };
            lines.push((Rect::new(x, a, bw, b - a), c));
            lines.push((Rect::new(x + w - bw, a, bw, b - a), c));
            if top >= y0 {
                lines.push((Rect::new(x, top, w, bw), c));
            }
            if top + h <= y1 {
                lines.push((Rect::new(x, top + h - bw, w, bw), c));
            }
            i.color = [0.0; 4];
            return i;
        }
        if kind == KIND_GLYPH || kind == KIND_IMAGE {
            let (v0, v1) = (i.uv[1], i.uv[3]);
            i.uv[1] = v0 + (v1 - v0) * (a - top) / h;
            i.uv[3] = v0 + (v1 - v0) * (b - top) / h;
        }
        i.rect[1] = a;
        i.rect[3] = b - a;
        i
    });
    for (r, c) in lines {
        batch.rect(r, c, 0.0);
    }
}
