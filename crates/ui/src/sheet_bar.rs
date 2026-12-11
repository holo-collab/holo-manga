//! The header every glass sheet shares, as the kit draws it: a short grabber, a round glass X at
//! the left and the sheet's title beside it. Each sheet draws its own words under it.

use crate::glass::Fill;
use crate::palette::{Palette, Role};
use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::{glass_parts as gp, AppState};
use manga_draw::batch::Batch;
use manga_draw::Rgba;
use manga_platform::render::Renderer;

pub(crate) use holo_glass::lists::{draw_sheet_bar_chrome, BarEnds};

/// Draws the header `bar` (from `gp::sheet_bar`) with `title`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_sheet_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, bar: &gp::SheetBar, title: &str, fill: Fill, under: u32) {
    draw_sheet_bar_with(gl, r, batch, st, pal, bar, title, fill, under, BarEnds::default());
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_sheet_bar_with(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, bar: &gp::SheetBar, title: &str, fill: Fill, under: u32, ends: BarEnds) {
    let d = st.density;
    draw_sheet_bar_chrome(batch, pal, d, bar, fill, under, ends);
    let em = pal.px(Role::Heading, d);
    let w = pal.weight(Role::Heading);
    if r.measure(title, em, f32::MAX, w) <= bar.title_w {
        r.text(gl, batch, title, bar.title_x, label_baseline(bar.close.y, bar.close.h, em), em, bar.title_w, Rgba::hex(pal.text), w);
    } else {
        let lines = crate::draw_ui::wrap_lines(r, title, em, bar.title_w, 2, w);
        let pitch = 20.0 * d;
        let top = bar.close.y + (bar.close.h - lines.len() as f32 * pitch) * 0.5;
        for (i, line) in lines.iter().enumerate() {
            r.text(gl, batch, line, bar.title_x, label_baseline(top + i as f32 * pitch, pitch, em), em, bar.title_w, Rgba::hex(pal.text), w);
        }
    }
}
