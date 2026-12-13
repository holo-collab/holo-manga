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
    crate::pages_draw::note_alert_title(r, st, title);
    let (top, room) = st.question_area();
    let t = st.text_box_rects_titled(title, message, room).moved(top);
    draw_text_dialog_at(gl, r, batch, st, t, title, message, true);
    t
}

/// The phone's own question box (an open `st.phone_prompt`), over everything else: the same
/// parts as the computer's, placed above the keyboard. The letters are the phone's own typing
/// line laid over the field, so none are drawn here.
pub fn draw_phone_prompt(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(p) = st.phone_prompt.as_ref() else { return };
    crate::pages_draw::note_alert_title(r, st, p.title());
    let Some(t) = st.phone_prompt_rects() else { return };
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
    // This layer is drawn over the finished window, with nothing captured behind it: the panel is
    // the glass colour, solid, with Frosted glass on or off. Classic's is the alert's own square flat
    // panel with its plain edge (no accent outline: the alert has none).
    crate::parts::draw_dialog_frame(batch, pal, d, t.panel, glass::Fill::Solid, crate::draw_ui::bg(st));
    let pad = gp::DIALOG_PAD_DP * d;
    let room = t.panel.w - 2.0 * pad;
    let (tem, bem) = (pal.px(Role::Heading, d), pal.px(Role::Body, d));
    let title_lines = crate::draw_ui::wrap_lines(r, title, tem, room, 2, pal.weight(Role::Heading));
    st.note_dialog_title_lines(title, room / d, title_lines.len().max(1));
    for (i, tline) in title_lines.iter().enumerate() {
        let h = if title_lines.len() > 1 { gp::ALERT_LINE_DP } else { 22.0 };
        let ty = t.panel.y + (gp::DIALOG_TOP_DP + i as f32 * gp::ALERT_LINE_DP) * d;
        r.text(gl, batch, tline, t.panel.x + pad, label_baseline(ty, h * d, tem), tem, room, Rgba::hex(pal.text), pal.weight(Role::Heading));
    }
    let extra_title_dp = title_lines.len().saturating_sub(1) as f32 * gp::ALERT_LINE_DP;
    if !message.is_empty() {
        let top = t.panel.y + (gp::DIALOG_TOP_DP + 22.0 + extra_title_dp + 6.0) * d;
        let ink = if error { pal.error_text } else { pal.sub };
        let lines = crate::draw_ui::wrap_lines(r, message, bem, room, AppState::TEXT_BOX_MAX_LINES, pal.weight(Role::Body));
        st.note_dialog_lines(message, room / d, lines.len());
        for (i, line) in lines.iter().enumerate() {
            let y = top + i as f32 * gp::ALERT_LINE_DP * d;
            r.text(gl, batch, line, t.panel.x + pad, label_baseline(y, gp::ALERT_LINE_DP * d, bem), bem, room, Rgba::hex(ink), pal.weight(Role::Body));
        }
    }
    // The field: Modern's filled capsule; Classic's a flat dark well with the accent line under it.
    crate::parts::draw_text_field(batch, pal, d, t.field, t.field.h * 0.5, 1.0);
    // The buttons are the alert's own in every look (Classic's square flat ones included).
    crate::parts::draw_secondary_button(gl, r, batch, pal, d, t.cancel, st.tr("Cancel"));
    // In big-screen mode a button is plain until the highlight is on it (the window draws that).
    if st.big_on() {
        crate::parts::draw_secondary_button(gl, r, batch, pal, d, t.ok, st.tr("OK"));
    } else {
        crate::grow::flat_lenses(|| crate::parts::draw_button(gl, r, batch, pal, d, t.ok, st.tr("OK"), manga_core::ui::ui_parts::ButtonKind::Primary, false));
    }
}
