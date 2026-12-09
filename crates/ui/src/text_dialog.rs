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
    let t = gp::text_dialog_in(st.window_w(), (st.height - st.keyboard_h).max(1.0), !message.is_empty(), st.density, st.box_btn_pad_dp());
    draw_text_dialog_at(gl, r, batch, st, t, title, message, true);
    t
}

/// The phone's own question box (an open `st.phone_prompt`), over everything else: the same
/// parts as the computer's, placed above the keyboard. The letters are the phone's own typing
/// line laid over the field, so none are drawn here.
pub fn draw_phone_prompt(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let (Some(p), Some(t)) = (st.phone_prompt.as_ref(), st.phone_prompt_rects()) else { return };
    draw_text_dialog_at(gl, r, batch, st, t, p.title(), p.message(), p.is_error());
}

/// The box in the places `t` gives. `error`: the message line is red (why the last try failed),
/// otherwise it is the grey hint under the title. Modern's alert is rounded glass colour with a
/// filled rounded field, a grey Cancel and a filled OK; Classic's is square and flat: its panel
/// and edge, a flat field with the accent line under it, square flat buttons.
#[allow(clippy::too_many_arguments)]
pub fn draw_text_dialog_at(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, t: gp::TextDialog, title: &str, message: &str, error: bool) {
    let pal = palette(st);
    let d = st.density;
    glass::draw_scrim(batch, pal, Rect::new(0.0, 0.0, st.window_w(), st.height));
    if !pal.square {
        // This layer is drawn over the finished window, with nothing captured behind it: the panel
        // is the glass colour, solid, with Frosted glass on or off.
        glass::draw_dialog_frame(batch, pal, d, t.panel, glass::Fill::Solid, crate::draw_ui::bg(st));
    } else {
        batch.rect(t.panel, Rgba::hex(pal.menu), 0.0);
        batch.outline(t.panel, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }
    let pad = gp::DIALOG_PAD_DP * d;
    let room = t.panel.w - 2.0 * pad;
    let (tem, bem) = (pal.px(Role::Heading, d), pal.px(Role::Body, d));
    r.text(gl, batch, title, t.panel.x + pad, label_baseline(t.panel.y + gp::DIALOG_TOP_DP * d, 22.0 * d, tem), tem, room, Rgba::hex(pal.text), pal.weight(Role::Heading));
    if !message.is_empty() {
        let top = t.panel.y + (gp::DIALOG_TOP_DP + 22.0 + 6.0) * d;
        let ink = if error { pal.error_text } else { pal.sub };
        let lines = crate::draw_ui::wrap_lines(r, message, bem, room, 2, pal.weight(Role::Body));
        st.note_dialog_lines(message, room / d, lines.len());
        for (i, line) in lines.iter().enumerate() {
            let y = top + i as f32 * gp::ALERT_LINE_DP * d;
            r.text(gl, batch, line, t.panel.x + pad, label_baseline(y, gp::ALERT_LINE_DP * d, bem), bem, room, Rgba::hex(ink), pal.weight(Role::Body));
        }
    }
    if !pal.square {
        glass::draw_search_field(batch, pal, d, t.field, t.field.h * 0.5, 1.0);
        glass::draw_secondary_button(gl, r, batch, pal, d, t.cancel, "Cancel");
        // In big-screen mode a button is plain until the highlight is on it (the window draws that).
        if st.big_on() {
            glass::draw_secondary_button(gl, r, batch, pal, d, t.ok, "OK");
        } else {
            crate::grow::flat_lenses(|| glass::draw_button(gl, r, batch, pal, d, t.ok, "OK", manga_core::ui::ui_parts::ButtonKind::Primary, false));
        }
    } else {
        // A dark well with the accent line under it; Cancel a flat lighter square.
        batch.rect(t.field, Rgba::hex(pal.bg), 0.0);
        batch.rect(Rect::new(t.field.x, t.field.y + t.field.h - 2.0 * d, t.field.w, 2.0 * d), Rgba::hex(pal.accent), 0.0);
        batch.rect(t.cancel, Rgba::hex(pal.div), 0.0);
        let em = pal.px(Role::Button, d);
        let lw = r.measure("Cancel", em, t.cancel.w, pal.weight(Role::Button));
        r.text(gl, batch, "Cancel", t.cancel.x + (t.cancel.w - lw) * 0.5, label_baseline(t.cancel.y, t.cancel.h, em), em, t.cancel.w, Rgba::hex(pal.text), pal.weight(Role::Button));
        if st.big_on() {
            batch.rect(t.ok, Rgba::hex(pal.div), 0.0);
            let ow = r.measure("OK", em, t.ok.w, pal.weight(Role::Button));
            r.text(gl, batch, "OK", t.ok.x + (t.ok.w - ow) * 0.5, label_baseline(t.ok.y, t.ok.h, em), em, t.ok.w, Rgba::hex(pal.text), pal.weight(Role::Button));
        } else {
            // Square like Cancel (this window is drawn outside the page's square mode) and the same size of words.
            batch.rect(t.ok, Rgba::hex(pal.accent), 0.0);
            let ow = r.measure("OK", em, t.ok.w, pal.weight(Role::Button));
            r.text(gl, batch, "OK", t.ok.x + (t.ok.w - ow) * 0.5, label_baseline(t.ok.y, t.ok.h, em), em, t.ok.w, Rgba::hex(pal.on_accent), pal.weight(Role::Button));
        }
    }
}
