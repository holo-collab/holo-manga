//! The header every glass sheet shares, as the kit draws it: a short grabber, a round glass X at
//! the left and the sheet's title beside it. Each sheet draws its own words under it.

use crate::glass::{self, Fill};
use crate::palette::{Palette, Role};
use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::{glass_parts as gp, AppState};
use manga_draw::batch::Batch;
use manga_draw::Rgba;
use manga_platform::render::Renderer;

/// What a page inside a sheet changes in the header: the round control at the left goes back
/// (a chevron) instead of closing (an X), and the three dots stand at the right.
#[derive(Clone, Copy, Default)]
pub(crate) struct BarEnds {
    pub back: bool,
    pub dots: Option<manga_draw::Rect>,
}

/// Draws the header `bar` (from `gp::sheet_bar`) with `title`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_sheet_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, bar: &gp::SheetBar, title: &str, fill: Fill, under: u32) {
    draw_sheet_bar_with(gl, r, batch, st, pal, bar, title, fill, under, BarEnds::default());
}

/// One of the header's round controls: the kit's disc a shade lighter than the sheet (Modern),
/// or the look's own capsule.
fn round_control(batch: &mut Batch, pal: &Palette, d: f32, rect: manga_draw::Rect, fill: Fill, under: u32) {
    if pal.round && !pal.square {
        // The kit's X: a disc a shade lighter than the sheet (a soft grey one on a white sheet)
        // with the thin rim, not glass of its own, which reads as a hole in the sheet.
        let dark = glass::is_dark(pal);
        let disc = if dark { Rgba::hex(0xFFFFFF).with_alpha(0.09) } else { Rgba::hex(0x000000).with_alpha(0.06) };
        batch.rect(rect, disc, rect.h * 0.5);
        batch.outline(rect, if dark { Rgba::hex(0xFFFFFF).with_alpha(0.14) } else { Rgba::hex(0x000000).with_alpha(0.05) }, rect.h * 0.5, d);
        let _ = (fill, under);
    } else {
        glass::draw_capsule(batch, pal, d, rect, fill, under);
    }
}

/// Draws the sheet bar's grabber handle, close/back button, and optional trailing dots button.
pub(crate) fn draw_sheet_bar_chrome(batch: &mut Batch, pal: &Palette, d: f32, bar: &gp::SheetBar, fill: Fill, under: u32, ends: BarEnds) {
    if bar.grab.w > 0.0 {
        batch.rect(bar.grab, Rgba::hex(pal.off).with_alpha(pal.off_alpha), 2.5 * d);
    }
    round_control(batch, pal, d, bar.close, fill, under);
    let ink = glass::glass_ink(pal, false);
    let (cx, cy) = (bar.close.x + bar.close.w * 0.5, bar.close.y + bar.close.h * 0.5);
    if ends.back {
        glass::draw_back_chevron(batch, cx, cy, d, ink);
    } else {
        glass::draw_cross(batch, cx, cy, d, ink);
    }
    if let Some(dots) = ends.dots {
        round_control(batch, pal, d, dots, fill, under);
        glass::draw_dots(batch, dots.x + dots.w * 0.5, dots.y + dots.h * 0.5, 24.0 * d, ink);
    }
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
