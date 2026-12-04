//! The shared parts the screens draw with: buttons, section labels, rows with a grey line
//! under the name, and the book mark of an empty cover. Sizes come from
//! `manga_core::ui::ui_parts`; text asks for a role. Classic gets square shapes (the
//! palette's radii are zero there), Modern full pills.

use manga_core::ui::ui_parts::{label_baseline, ButtonKind};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::palette::{Palette, Role};

/// Fully round in Modern, a plain box in Classic.
pub(crate) fn pill_r(pal: &Palette, h: f32) -> f32 {
    if pal.round { h * 0.5 } else { 0.0 }
}

/// A button: Primary is filled with the accent, Tinted is the accent at a low strength,
/// Quiet is grey (with red words when `danger`). The label is centred in the rectangle, in
/// the button text size. The words are cut to the room inside the button.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_button(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, kind: ButtonKind, danger: bool) {
    let (fill, text) = match kind {
        ButtonKind::Primary => (Rgba::hex(pal.accent), Rgba::hex(pal.on_accent)),
        ButtonKind::Tinted => (Rgba::hex(pal.accent).with_alpha(0.18), Rgba::hex(pal.accent)),
        ButtonKind::Quiet => (Rgba::hex(pal.raised), Rgba::hex(if danger { pal.error_text } else { pal.sub })),
    };
    batch.rect(rect, fill, pill_r(pal, rect.h));
    let role = if kind == ButtonKind::Primary && rect.h >= 50.0 * d { Role::PrimaryButton } else { Role::Button };
    let em = pal.px(role, d);
    let room = (rect.w - 8.0 * d).max(8.0);
    let lw = r.measure(label, em, room, pal.weight(role));
    r.text(gl, batch, label, rect.x + (rect.w - lw) * 0.5, label_baseline(rect.y, rect.h, em), em, room, text, pal.weight(role));
}

/// A small grey capital label that opens a group. Not accent: blue means chosen or
/// tappable, and a label is neither.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_section_label(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, text: &str, x: f32, baseline: f32, max_w: f32) {
    let em = pal.px(Role::SectionLabel, d);
    let up = text.to_uppercase();
    r.text_spaced(gl, batch, &up, x, baseline, em, 0.7 * d, max_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
}

/// A row's name and its grey line: the line may use two lines before it is cut, set from
/// `top` (the row's top). `lines` is what `ui_parts::desc_lines` said, the same number the
/// row's height was worked out from. Returns nothing; the rows' heights come from core.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_row_text(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, x: f32, top: f32, w: f32, title: &str, desc: &str, lines: usize) {
    let (te, de) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    let line_h = de * 1.3;
    r.text(gl, batch, title, x, top + 25.0 * d, te, w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    let base = top + 44.0 * d;
    if lines <= 1 {
        r.text(gl, batch, desc, x, base, de, w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    } else {
        let lines = crate::draw_ui::wrap_description(r, desc, de, w, lines, pal.weight(Role::RowDesc));
        for (i, l) in lines.iter().enumerate() {
            r.text(gl, batch, l, x, base + i as f32 * line_h, de, w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        }
    }
}

/// The mark on an empty cover or thumbnail: a small closed book, in the placeholder's
/// own tone. `rect` is the empty picture; the mark is a third of its shorter side.
pub(crate) fn draw_book_mark(batch: &mut Batch, pal: &Palette, rect: Rect) {
    let s = (rect.w.min(rect.h) * 0.34).clamp(6.0, 44.0);
    let (cx, cy) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
    let col = Rgba::hex(pal.sub).with_alpha(0.35);
    let (bw, bh) = (s * 0.74, s);
    let (x, y) = (cx - bw * 0.5, cy - bh * 0.5);
    let stroke = (s * 0.09).max(1.0);
    batch.outline(Rect::new(x, y, bw, bh), col, if pal.round { s * 0.12 } else { 0.0 }, stroke);
    batch.rect(Rect::new(x + bw * 0.24, y + bh * 0.26, bw * 0.52, stroke), col, 0.0);
}

/// One choice out of a few: a single raised track with the chosen option as an accent pill
/// inside it (Classic: an outlined box with the chosen half filled). `opts` are the
/// options' rectangles, left to right (the same ones taps use); the track runs from the
/// first to the last. The labels are centred in their options.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, opts: &[Rect], labels: &[&str], active: usize) {
    let (Some(first), Some(last)) = (opts.first(), opts.last()) else { return };
    let track = Rect::new(first.x, first.y, last.x + last.w - first.x, first.h);
    if pal.round {
        batch.rect(track, Rgba::hex(pal.raised), track.h * 0.5);
    } else {
        batch.outline(track, Rgba::hex(pal.accent), 0.0, d);
    }
    let em = pal.px(Role::Chip, d);
    for (i, (o, label)) in opts.iter().zip(labels).enumerate() {
        let on = i == active;
        if on {
            if pal.round {
                let inset = 3.0 * d;
                let p = Rect::new(o.x + inset, o.y + inset, o.w - 2.0 * inset, o.h - 2.0 * inset);
                batch.rect(p, Rgba::hex(pal.accent), p.h * 0.5);
            } else {
                batch.rect(*o, Rgba::hex(pal.accent), 0.0);
            }
        }
        let tw = r.measure(label, em, o.w - 8.0 * d, pal.weight(Role::Chip));
        let col = if on { Rgba::hex(pal.on_accent) } else { Rgba::hex(pal.sub) };
        r.text(gl, batch, label, o.x + (o.w - tw) * 0.5, label_baseline(o.y, o.h, em), em, o.w - 8.0 * d, col, pal.weight(Role::Chip));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::{CLASSIC, MODERN_DARK, MODERN_LIGHT};

    #[test]
    fn classic_parts_stay_square_and_modern_ones_are_pills() {
        for h in [36.0_f32, 40.0, 54.0, 100.0] {
            assert_eq!(pill_r(&CLASSIC, h), 0.0);
            assert_eq!(pill_r(&MODERN_DARK, h), h * 0.5);
            assert_eq!(pill_r(&MODERN_LIGHT, h), h * 0.5);
        }
        assert_eq!([CLASSIC.r_cover, CLASSIC.r_card, CLASSIC.r_button, CLASSIC.r_sheet], [0.0; 4]);
    }
}
