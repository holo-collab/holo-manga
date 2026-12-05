//! The Add-ons page and the question Delete asks, in both looks. Every place comes from
//! `manga_core::ui` (see `ui_addons.rs`), so a tap lands where a thing is drawn.

use manga_core::addons::AddonButton;
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind};
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::draw_ui::{bg, control_glass, wrap_lines};
use crate::glass;
use crate::palette::{palette, Role};
use crate::parts::draw_button;

/// The page: one card per add-on this device can use. Modern's cards are rounded glass,
/// Classic's are flat; the words, bar and buttons are the same.
pub(crate) fn draw_addons(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    st.max_scroll = st.addons_max_scroll();
    let (em_t, em_d) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    let bar_on = if pal.round { pal.switch_on } else { pal.accent };
    for row in st.addon_rows() {
        let card = row.card;
        if card.y + card.h < hb || card.y > st.height {
            continue;
        }
        batch.rect(card, Rgba::hex(pal.card), pal.r_card * d);
        let a = row.addon;
        // The name, then what it is for on up to two lines.
        r.text(gl, batch, a.name(), row.text_x, label_baseline(card.y + 12.0 * d, 22.0 * d, em_t), em_t, row.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let desc = wrap_lines(r, a.what(), em_d, row.text_w, 2, pal.weight(Role::RowDesc));
        for (i, line) in desc.iter().enumerate() {
            let top = card.y + (36.0 + i as f32 * gp::ROW_DESC_LINE_DP) * d;
            r.text(gl, batch, line, row.text_x, label_baseline(top, gp::ROW_DESC_LINE_DP * d, em_d), em_d, row.text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        }
        // A download's bar, from the bytes that have arrived.
        if let Some(share) = st.addon_share(a) {
            batch.rect(row.bar, Rgba::hex(pal.track).with_alpha(pal.track_alpha), row.bar.h * 0.5);
            batch.rect(Rect::new(row.bar.x, row.bar.y, row.bar.w * share.max(0.015), row.bar.h), Rgba::hex(bar_on), row.bar.h * 0.5);
        }
        // The bottom line: the state's words on the left, the button on the right.
        let (words, bad) = st.addon_state_line(a);
        let line_right = row.buttons.first().map_or(card.x + card.w, |(b, _)| b.x) - 12.0 * d;
        let room = (line_right - row.text_x).max(20.0 * d);
        let col = if bad { Rgba::hex(pal.red) } else { Rgba::hex(pal.sub) };
        let (btn_top, btn_h) = row.buttons.first().map_or((card.y + card.h - 48.0 * d, 36.0 * d), |(b, _)| (b.y, b.h));
        // Long words (a reason) take two lines.
        let lines = wrap_lines(r, &words, em_d, room, 2, pal.weight(Role::RowDesc));
        let block = lines.len() as f32 * gp::ROW_DESC_LINE_DP * d;
        let first = btn_top + (btn_h - block) * 0.5;
        for (i, line) in lines.iter().enumerate() {
            let top = first + i as f32 * gp::ROW_DESC_LINE_DP * d;
            r.text(gl, batch, line, row.text_x, label_baseline(top, gp::ROW_DESC_LINE_DP * d, em_d), em_d, room, col, pal.weight(Role::RowDesc));
        }
        for (rect, b) in &row.buttons {
            let (kind, danger) = match b {
                AddonButton::Download | AddonButton::TryAgain => (ButtonKind::Primary, false),
                AddonButton::Cancel => (ButtonKind::Tinted, false),
                AddonButton::Delete => (ButtonKind::Quiet, true),
            };
            draw_button(gl, r, batch, pal, d, *rect, b.label(), kind, danger);
        }
    }
}

/// The box that asks before an add-on is deleted: a dim over the page, the title and what
/// will stop working, then Cancel and Delete (the red one).
pub(crate) fn draw_addon_dialog(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some((b, [cancel, delete])) = st.addon_dialog_rects() else { return };
    let Some(a) = st.addons.asking_delete else { return };
    let (title, text) = a.delete_question();
    let pal = palette(st);
    let d = st.density;
    glass::draw_scrim(batch, pal, Rect::new(0.0, 0.0, st.width, st.height));
    if pal.round {
        glass::draw_dialog_frame(batch, pal, d, b, control_glass(st), bg(st));
    } else {
        batch.rect(b, Rgba::hex(pal.menu), 0.0);
        batch.outline(b, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, d);
    }
    let ink = glass::glass_ink(pal, false);
    let (tem, bem) = (pal.px(Role::SubTitle, d), pal.px(Role::Meta, d));
    let room = b.w - 40.0 * d;
    let tw = r.measure(&title, tem, room, pal.weight(Role::SubTitle));
    r.text(gl, batch, &title, b.x + (b.w - tw) * 0.5, label_baseline(b.y + 22.0 * d, 21.0 * d, tem), tem, room, Rgba::hex(pal.text), pal.weight(Role::SubTitle));
    for (i, line) in wrap_lines(r, text, bem, room, 3, pal.weight(Role::Meta)).iter().enumerate() {
        let lw = r.measure(line, bem, room, pal.weight(Role::Meta));
        let top = b.y + (22.0 + 21.0 + 6.0) * d + i as f32 * gp::ROW_DESC_LINE_DP * d;
        r.text(gl, batch, line, b.x + (b.w - lw) * 0.5, label_baseline(top, gp::ROW_DESC_LINE_DP * d, bem), bem, room, ink, pal.weight(Role::Meta));
    }
    draw_button(gl, r, batch, pal, d, cancel, "Cancel", ButtonKind::Quiet, false);
    draw_button(gl, r, batch, pal, d, delete, "Delete", ButtonKind::Quiet, true);
}
