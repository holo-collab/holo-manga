//! The text box a computer asks with (a password, an address, a name) in Modern: Apple's alert
//! with a text field, drawn the same with Frosted glass on or off. The window's own prompt
//! (crates/desktop) draws the typing line inside the field; the places come from
//! `glass_parts::text_dialog`, which its clicks use too.

use manga_core::ui::{glass_parts as gp, AppState};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use manga_core::ui::ui_parts::label_baseline;
use crate::glass;
use crate::palette::{palette, Role};

/// Draws everything but the typing: the dim over the window, the panel, the title, the line
/// under it when there is one (why the last try failed), the field, Cancel and OK. Returns where
/// they are.
pub fn draw_text_dialog(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, title: &str, message: &str) -> gp::TextDialog {
    let pal = palette(st);
    let d = st.density;
    let t = gp::text_dialog(st.window_w(), st.height, !message.is_empty(), d);
    glass::draw_scrim(batch, pal, Rect::new(0.0, 0.0, st.window_w(), st.height));
    // This layer is drawn over the finished window, with nothing captured behind it: the panel
    // is the glass colour, solid, with Frosted glass on or off.
    glass::draw_dialog_frame(batch, pal, d, t.panel, glass::Fill::Solid, crate::draw_ui::bg(st));
    let pad = gp::DIALOG_PAD_DP * d;
    let room = t.panel.w - 2.0 * pad;
    let (tem, bem) = (pal.px(Role::Heading, d), pal.px(Role::Body, d));
    r.text(gl, batch, title, t.panel.x + pad, label_baseline(t.panel.y + pad, 22.0 * d, tem), tem, room, Rgba::hex(pal.text), pal.weight(Role::Heading));
    if !message.is_empty() {
        let top = t.panel.y + (gp::DIALOG_PAD_DP + 22.0 + 6.0) * d;
        r.text(gl, batch, message, t.panel.x + pad, label_baseline(top, gp::ALERT_LINE_DP * d, bem), bem, room, Rgba::hex(pal.error_text), pal.weight(Role::Body));
    }
    glass::draw_search_field(batch, pal, d, t.field, t.field.h * 0.5, 1.0);
    glass::draw_secondary_button(gl, r, batch, pal, d, t.cancel, "Cancel");
    crate::grow::flat_lenses(|| glass::draw_button(gl, r, batch, pal, d, t.ok, "OK", manga_core::ui::ui_parts::ButtonKind::Primary, false));
    t
}
