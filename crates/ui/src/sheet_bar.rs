//! The header every glass sheet shares, as the kit draws it: a short grabber, a round glass X at
//! the left and the sheet's title beside it. Each sheet draws its own words under it.

use crate::glass::{self, Fill};
use crate::palette::{Palette, Role};
use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::{glass_parts as gp, AppState};
use manga_draw::batch::Batch;
use manga_draw::Rgba;
use manga_platform::render::Renderer;

/// Draws the header `bar` (from `gp::sheet_bar`) with `title`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_sheet_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, bar: &gp::SheetBar, title: &str, fill: Fill, under: u32) {
    let d = st.density;
    batch.rect(bar.grab, Rgba::hex(pal.off).with_alpha(pal.off_alpha), 2.5 * d);
    if pal.round {
        // The kit's X: a disc a shade lighter than the sheet (a soft grey one on a white sheet)
        // with the thin rim, not glass of its own, which reads as a hole in the sheet.
        let dark = glass::is_dark(pal);
        let disc = if dark { Rgba::hex(0xFFFFFF).with_alpha(0.09) } else { Rgba::hex(0x000000).with_alpha(0.06) };
        batch.rect(bar.close, disc, bar.close.h * 0.5);
        batch.outline(bar.close, if dark { Rgba::hex(0xFFFFFF).with_alpha(0.14) } else { Rgba::hex(0x000000).with_alpha(0.05) }, bar.close.h * 0.5, d);
        let _ = (fill, under);
    } else {
        glass::draw_capsule(batch, pal, d, bar.close, fill, under);
    }
    glass::draw_cross(batch, bar.close.x + bar.close.w * 0.5, bar.close.y + bar.close.h * 0.5, d, glass::glass_ink(pal, false));
    let em = pal.px(Role::Heading, d);
    r.text(gl, batch, title, bar.title_x, label_baseline(bar.close.y, bar.close.h, em), em, bar.title_w, Rgba::hex(pal.text), pal.weight(Role::Heading));
}
