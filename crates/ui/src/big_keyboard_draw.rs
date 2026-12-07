//! Big-screen mode: the on-screen keyboard. A panel of keys at the foot, over the page, above
//! the hints strip. Every key is the shared key part; the lit one is filled blue (and the
//! highlight's frame is drawn round it by the shared frame). It draws no text the person typed:
//! the field that shows it (dots for a password) belongs to the host.

use manga_core::ui::big_parts::*;
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::Rgba;
use manga_platform::render::Renderer;

use crate::big_parts_draw as parts;

pub(crate) fn draw(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let Some(kb) = st.big.keyboard.clone() else { return };
    let s = st.bs_scale();
    let g = keyboard_geom(st.window_w(), st.height);
    batch.rect(g.panel, Rgba::hex(BG), 0.0);
    batch.outline(g.panel, Rgba::hex(LINE), 0.0, 2.0 * s);
    let focus = st.big_focus_target().map(|t| t.id);
    for k in st.big_keyboard_keys() {
        let lit = focus == Some(k.id);
        parts::key_cap(gl, r, batch, st, k.rect, &k.label, lit);
        // Shift is on for the next letter: a blue outline marks it when it is not the lit key.
        if kb.shift && !lit && k.label == "SHIFT" {
            batch.outline(k.rect, Rgba::hex(ACCENT), 0.0, 2.0 * s);
        }
    }
    #[cfg(test)]
    stand_in_field(gl, r, batch, st, &kb);
}

/// Tests only: a dialog's field with its dots, where the host's dialog would show one over the
/// keyboard (the search page draws its own box).
#[cfg(test)]
fn stand_in_field(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, kb: &manga_core::ui::big_keyboard::Keyboard) {
    use manga_core::ui::KeyboardFor;
    if kb.for_ != KeyboardFor::Dialog {
        return;
    }
    let s = st.bs_scale();
    let f = keyboard_geom(st.window_w(), st.height).field;
    batch.rect(f, Rgba::hex(BG), 0.0);
    batch.outline(f, Rgba::hex(ACCENT), 0.0, 2.0 * s);
    let px = BsText::Field.px(s);
    let inset = grid_geom(st.window_w(), st.height).gap_x;
    let dots = if kb.secret { "\u{2022}".repeat(7) } else { "word".to_string() };
    parts::text(gl, r, batch, st, BsText::Field, &dots, f.x + inset, parts::centred(f.y + f.h / 2.0, px), f.w - 2.0 * inset, TEXT);
}
