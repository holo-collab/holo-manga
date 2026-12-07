//! Big-screen mode: the title page and the version list over it. Left: cover, name, facts,
//! description, the big Continue button and "Add to library"; right: the list head and the
//! rows. Every part is the shared one; where things sit comes from `title_geom` and
//! `versions_geom`, and the words from the core (`bs_title_left`, `bs_title_row_content`,
//! `bs_versions_view`), so what is drawn is what the highlight moves over.

use manga_core::ui::big_parts::*;
use manga_core::ui::big_title::{LIBRARY_ID, PRIMARY_ID, RETRY_ID};
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;

use crate::big_parts_draw as parts;

fn col(c: u32) -> Rgba {
    Rgba::hex(c)
}

/// The baseline of a line of `px` words that sits in a line box of height `lh` starting at `top`.
fn baseline(top: f32, lh: f32, px: f32) -> f32 {
    top + lh / 2.0 + px * 0.36
}

pub(crate) fn draw(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    use manga_core::ui::TitleBody;
    let _ = st.big_focus_target();
    let focus = st.big.focus;
    let room = st.bs_state_area();
    match st.title_body() {
        TitleBody::Loading => return parts::state_block(gl, r, batch, st, room, "Loading…", "", None),
        TitleBody::Failed => {
            let (line, sub) = st.title_error_words().unwrap_or_default();
            return parts::state_block(gl, r, batch, st, room, &line, &sub, Some(("Retry", focus == Some(RETRY_ID))));
        }
        TitleBody::Content => {}
    }
    let Some(left) = st.bs_title_left() else { return };
    let s = st.bs_scale();
    let hl = hairline(s);
    let g = st.bs_title_geom();

    // The cover, with the thin line round it.
    parts::cover_picture(r, batch, st, g.cover, &left.cover_key, left.source_id, &left.thumbnail_url);
    batch.outline(g.cover, col(TILE_LINE), 0.0, hl);

    // The name beside it, then the facts under the name.
    let px = BsText::Name.px(s);
    let lines = parts::wrap(r, &left.name, px, Weight::Bold, g.name_w, left.name_lines);
    for (i, l) in lines.iter().enumerate() {
        parts::text(gl, r, batch, st, BsText::Name, l, g.name_x, baseline(g.name_top + i as f32 * g.name_lh, g.name_lh, px), g.name_w, TEXT);
    }
    let fpx = BsText::Fact.px(s);
    for (i, f) in left.facts.iter().take(4).enumerate() {
        parts::text(gl, r, batch, st, BsText::Fact, f, g.name_x, baseline(g.facts_top + i as f32 * g.fact_lh, g.fact_lh, fpx), g.name_w, GREY);
    }

    // The description, cut to its lines.
    let dpx = BsText::Desc.px(s);
    let lines = parts::wrap(r, &left.desc, dpx, Weight::Regular, g.left_col.w, left.desc_lines);
    for (i, l) in lines.iter().enumerate() {
        parts::text(gl, r, batch, st, BsText::Desc, l, g.left_col.x, baseline(g.desc_top + i as f32 * g.desc_lh, g.desc_lh, dpx), g.left_col.w, TEXT_SOFT);
    }

    // The big button, what is left under it, and the library button.
    if let Some(label) = &left.primary {
        parts::big_button(gl, r, batch, st, g.primary, label, focus == Some(PRIMARY_ID));
        let spx = BsText::PrimarySub.px(s);
        let w = r.measure(&left.primary_sub, spx, g.primary.w, Weight::Regular).min(g.primary.w);
        parts::text(gl, r, batch, st, BsText::PrimarySub, &left.primary_sub, g.primary.x + (g.primary.w - w) / 2.0, g.primary_sub_y + spx * 0.95, g.primary.w, GREY);
    }
    parts::big_button(gl, r, batch, st, g.library, left.library, focus == Some(LIBRARY_ID));

    // The rows first; the head and the room above it then cover the ones scrolled past.
    let lay = st.bs_title_layout();
    for (i, id, rect) in &lay.rows {
        if let Some(content) = st.bs_title_row_content(*i) {
            parts::list_row(gl, r, batch, st, *rect, &content, focus == Some(*id));
        }
    }
    let top = st.big_content_rect().y;
    batch.rect(Rect::new(g.list.x, top, g.list.w, lay.area.y - top), col(BG), 0.0);
    let head = st.bs_title_head();
    let hpx = BsText::ListHead.px(s);
    let cell = Rect::new(g.list.x, g.list.y, g.list.w, g.list_head_h - hl);
    parts::text(gl, r, batch, st, BsText::ListHead, head.name, g.list.x, baseline(cell.y, cell.h, hpx), g.list.w * 0.6, TEXT);
    let cpx = BsText::ListCount.px(s);
    let cw = r.measure(&head.count, cpx, g.list.w * 0.4, Weight::Regular).min(g.list.w * 0.4);
    parts::text(gl, r, batch, st, BsText::ListCount, &head.count, g.list.x + g.list.w - cw, baseline(cell.y, cell.h, cpx), cw + 2.0, GREY);
    batch.rect(Rect::new(g.list.x, lay.area.y - hl, g.list.w, hl), col(TILE_LINE), 0.0);
}

/// The version list: a box in the middle with its head, the rows of the normal list, or the
/// wait, or the failure's sentence with a Retry row. The box is the same size in all three.
pub(crate) fn draw_versions(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let _ = st.big_focus_target();
    let focus = st.big.focus;
    let Some(v) = st.bs_versions_view() else { return };
    let s = st.bs_scale();
    let hl = hairline(s);
    let g = versions_geom(st.window_w(), st.height);
    batch.rect(v.panel, col(BG), 0.0);
    if let Some(words) = v.waiting {
        parts::state_block(gl, r, batch, st, v.list, words, "", None);
    }
    for row in &v.rows {
        // Rows scrolled past the room are left out; the head and the foot cover the part of a
        // row that is cut.
        if row.rect.y + row.rect.h <= v.list.y || row.rect.y >= v.list.y + v.list.h {
            continue;
        }
        if row.note {
            let px = BsText::StateLine.px(s);
            for (i, l) in parts::wrap(r, &row.label, px, Weight::Bold, row.rect.w, 3).iter().enumerate() {
                parts::text(gl, r, batch, st, BsText::StateLine, l, row.rect.x, baseline(row.rect.y + i as f32 * px * 1.4, px * 1.4, px), row.rect.w, TEXT);
            }
        } else {
            parts::menu_row(gl, r, batch, st, row.rect, &row.label, focus == Some(row.id));
        }
    }
    // Over what scrolled past: the head above the rows and the padding below them.
    batch.rect(Rect::new(v.panel.x, v.panel.y, v.panel.w, v.list.y - v.panel.y), col(BG), 0.0);
    let foot = v.list.y + v.list.h;
    batch.rect(Rect::new(v.panel.x, foot, v.panel.w, v.panel.y + v.panel.h - foot), col(BG), 0.0);
    let px = BsText::MenuHead.px(s);
    let hy = v.panel.y + g.head_y;
    parts::text(gl, r, batch, st, BsText::MenuHead, &v.head, v.list.x, hy + px * 0.95, v.list.w * 0.6, TEXT);
    let cpx = BsText::ListCount.px(s);
    let cw = r.measure(&v.count, cpx, v.list.w * 0.4, Weight::Regular).min(v.list.w * 0.4);
    parts::text(gl, r, batch, st, BsText::ListCount, &v.count, v.list.x + v.list.w - cw, hy + px * 0.95, cw + 2.0, GREY);
    batch.rect(Rect::new(v.panel.x + g.pad_x, v.panel.y + g.head_line_y, v.panel.w - 2.0 * g.pad_x, hl), col(TILE_LINE), 0.0);
    batch.outline(v.panel, col(ACCENT), 0.0, g.border);
}
