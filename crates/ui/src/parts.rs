//! The shared parts the screens draw with: buttons, section labels, rows with a grey line
//! under the name, and the book mark of an empty cover. Sizes come from
//! `manga_core::ui::ui_parts`; text asks for a role. Classic gets square shapes (the
//! palette's radii are zero there), Modern full pills.

use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::palette::{Palette, Role};

/// Fully round in Modern, a plain box in Classic.
pub(crate) fn pill_r(pal: &Palette, h: f32) -> f32 {
    if pal.round { h * 0.5 } else { 0.0 }
}

/// A grouped card / container (`pal.r_card` in Modern, flat square in Classic).
pub(crate) fn draw_card(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect) {
    batch.rect(rect, Rgba::hex(pal.card), pal.r_card * d);
}

/// One rounded card behind `n` equal rows that run from `top` (screen position), inset `inset_dp` each side.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_list_card_at(batch: &mut Batch, pal: &Palette, d: f32, x: f32, w: f32, top: f32, n: usize, row_h: f32, inset_dp: f32) {
    if n > 0 {
        let inset = inset_dp * d;
        draw_card(batch, pal, d, Rect::new(x + inset, top, w - 2.0 * inset, n as f32 * row_h - d));
    }
}

/// One card behind each contiguous run of `(top, height, is_item)` rows, inset `inset_dp` each side.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_card_runs_at(
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    x: f32,
    w: f32,
    clip: (f32, f32),
    rows: impl Iterator<Item = (f32, f32, bool)>,
    inset_dp: f32,
) {
    let (cx, cw) = (x + inset_dp * d, w - 2.0 * inset_dp * d);
    let mut run: Option<(f32, f32)> = None;
    let flush = |batch: &mut Batch, run: Option<(f32, f32)>| {
        if let Some((a, b)) = run {
            if b >= clip.0 && a <= clip.1 {
                draw_card(batch, pal, d, Rect::new(cx, a, cw, b - a));
            }
        }
    };
    for (y, h, item) in rows {
        if item {
            run = Some(match run {
                Some((a, _)) => (a, y + h),
                None => (y, y + h),
            });
        } else {
            flush(batch, run.take());
        }
    }
    flush(batch, run);
}

/// A 1 dp hairline divider from `x0` to `x1` at `y`.
pub(crate) fn draw_divider(batch: &mut Batch, pal: &Palette, d: f32, x0: f32, x1: f32, y: f32) {
    if x1 > x0 {
        batch.rect(Rect::new(x0, y, x1 - x0, d), Rgba::hex(pal.row_div), 0.0);
    }
}

/// A divider inside `card` starting at `from_x` and stopping `ROW_PAD_X_DP` short of `card`'s right edge.
pub(crate) fn draw_card_divider_from(batch: &mut Batch, pal: &Palette, d: f32, card: Rect, y: f32, from_x: f32) {
    let right = card.x + card.w - manga_core::ui::glass_parts::ROW_PAD_X_DP * d;
    draw_divider(batch, pal, d, from_x, right, y);
}

/// A divider inside `card` inset `ROW_PAD_X_DP` from both left and right edges.
pub(crate) fn draw_card_divider(batch: &mut Batch, pal: &Palette, d: f32, card: Rect, y: f32) {
    draw_card_divider_from(batch, pal, d, card, y, card.x + manga_core::ui::glass_parts::ROW_PAD_X_DP * d);
}

/// A card divider above row top `y` (`y - d`), starting `div_x` dp from the card's left edge (`inset_dp` inside `x..x+w`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_row_divider_at(batch: &mut Batch, pal: &Palette, d: f32, x: f32, w: f32, div_x: f32, y: f32, inset_dp: f32) {
    let card = Rect::new(x + inset_dp * d, y - d, w - 2.0 * inset_dp * d, d);
    draw_card_divider_from(batch, pal, d, card, y - d, card.x + div_x * d);
}

/// Selected/chosen row highlight (`radius_dp` in Modern, flat square in Classic), optionally clipped to `(top, foot)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_row_highlight(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, fill: Rgba, radius_dp: f32, clip_y: Option<(f32, f32)>) {
    let (y0, y1) = match clip_y {
        Some((top, foot)) => (rect.y.max(top), (rect.y + rect.h).min(foot)),
        None => (rect.y, rect.y + rect.h),
    };
    if y1 <= y0 {
        return;
    }
    let round = if pal.round { radius_dp * d } else { 0.0 };
    let (rt, rb) = match clip_y {
        Some((top, foot)) => (if rect.y < top { 0.0 } else { round }, if rect.y + rect.h > foot { 0.0 } else { round }),
        None => (round, round),
    };
    batch.rect_tb(Rect::new(rect.x, y0, rect.w, y1 - y0), fill, rt, rb);
}

/// Grey of trailing row marks (`>` and up/down pick arrows).
pub(crate) fn row_mark_colour(pal: &Palette) -> Rgba {
    if pal.round && !pal.square {
        Rgba::hex(if crate::glass::is_dark(pal) { 0x5A5A5E } else { 0xC4C4C6 })
    } else {
        Rgba::hex(pal.sub)
    }
}

/// Thin `>` chevron 6.5 wide x 11.5 tall whose tip is at `tip_x`.
pub(crate) fn draw_chevron_tip(batch: &mut Batch, tip_x: f32, cy: f32, d: f32, col: Rgba) {
    batch.stroke(tip_x - 6.5 * d + 0.9 * d, cy - 5.75 * d + 0.9 * d, tip_x - 0.9 * d, cy, 1.8 * d, col);
    batch.stroke(tip_x - 0.9 * d, cy, tip_x - 6.5 * d + 0.9 * d, cy + 5.75 * d - 0.9 * d, 1.8 * d, col);
}

/// Chevron centred on `(cx, cy)` for rows without a row grid.
pub(crate) fn draw_chevron_right(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    draw_chevron_tip(batch, cx + 3.25 * d, cy, d, col);
}

/// Trailing row chevron in `row_mark_colour(pal)` inside `end`.
pub(crate) fn draw_row_chevron(batch: &mut Batch, pal: &Palette, d: f32, end: Rect) {
    draw_row_chevron_in(batch, d, end, row_mark_colour(pal));
}

/// Trailing row chevron in an explicit colour inside `end`.
pub(crate) fn draw_row_chevron_in(batch: &mut Batch, d: f32, end: Rect, col: Rgba) {
    draw_chevron_tip(batch, end.x + end.w - 12.0 * d, end.y + end.h * 0.5, d, col);
}

/// Draws the leading icon and trailing switch/chevron of a grid row.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_grid_ends(
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    g: &manga_core::ui::glass_parts::RowGrid,
    icon: Option<crate::glass::LineIcon>,
    icon_size_dp: f32,
    icon_col: Option<Rgba>,
    switch: Option<bool>,
) {
    if let (Some(l), Some(icon)) = (g.lead, icon) {
        let col = icon_col.unwrap_or_else(|| {
            let ink = if !pal.square { pal.text } else if switch == Some(false) { pal.sub } else { pal.accent };
            Rgba::hex(ink)
        });
        crate::glass::draw_lead_icon(batch, icon, l.x, l.y + l.h * 0.5, icon_size_dp * d, col);
    }
    let Some(e) = g.end else { return };
    match switch {
        Some(on) => draw_switch(batch, pal, d, e, on),
        None => draw_row_chevron(batch, pal, d, e),
    }
}

/// One switch drawing: Modern's animated capsule or Classic's flat square in `sw`.
pub(crate) fn draw_switch(batch: &mut Batch, pal: &Palette, d: f32, sw: Rect, on: bool) {
    if pal.round {
        crate::glass::draw_switch(batch, pal, d, sw, on);
    } else {
        crate::glass::draw_square_switch(batch, pal, d, sw, if on { 1.0 } else { 0.0 });
    }
}

/// One tick mark centred on `(cx, cy)`: Modern's 24 dp circle tick, or Classic's 20 dp square checkbox.
pub(crate) fn draw_tick(batch: &mut Batch, pal: &Palette, d: f32, cx: f32, cy: f32, selected: bool) {
    if pal.round {
        crate::glass::draw_tick(batch, pal, d, cx, cy, selected);
        return;
    }
    let s = 20.0 * d;
    let rect = Rect::new(cx - s * 0.5, cy - s * 0.5, s, s);
    if selected {
        batch.rect(rect, Rgba::hex(pal.accent), 0.0);
        crate::glass::draw_check(batch, cx, cy, 14.0 * d, 2.1 * d, Rgba::hex(pal.on_main));
    } else {
        batch.outline(rect, Rgba::hex(pal.sub), 0.0, 1.8 * d);
    }
}

/// A 21 dp circular check badge with a subtle tinted fill and outline around `(cx, cy)`.
pub(crate) fn draw_check_circle(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    batch.rect(Rect::new(cx - 10.5 * d, cy - 10.5 * d, 21.0 * d, 21.0 * d), col.with_alpha(0.18), 10.5 * d);
    batch.outline(Rect::new(cx - 10.5 * d, cy - 10.5 * d, 21.0 * d, 21.0 * d), col, 10.5 * d, 1.6 * d);
    crate::glass::draw_check(batch, cx, cy, 12.0 * d, 1.8 * d, col);
}

/// A rectangular checkbox (rounded by `round_dp` in Modern, square in Classic), filled with the accent
/// when checked or outlined in the muted grey when empty.
pub(crate) fn draw_checkbox(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, checked: bool, round_dp: f32) {
    let rad = if pal.round { round_dp * d } else { 0.0 };
    if checked {
        batch.rect(rect, Rgba::hex(pal.accent), rad);
        crate::glass::draw_check(batch, rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, rect.h * 0.82, 2.2 * d, Rgba::hex(pal.on_accent));
    } else {
        batch.outline(rect, Rgba::hex(pal.sub), rad, 1.8 * d);
    }
}

/// A tri-state or filter tick box at left edge `x` centred vertically on `cy`: empty (`0`), ticked (`1`),
/// or excluded red cross (`2`).
pub(crate) fn draw_tri_tick(batch: &mut Batch, pal: &Palette, x: f32, cy: f32, d: f32, state: i32) {
    let b = Rect::new(x, cy - 9.0 * d, 18.0 * d, 18.0 * d);
    let rad = if pal.round { 9.0 * d } else { 0.0 };
    match state {
        1 => {
            batch.rect(b, Rgba::hex(pal.accent), rad);
            crate::glass::draw_check(batch, x + 9.0 * d, cy, 13.0 * d, 2.2 * d, Rgba::hex(pal.on_main));
        }
        2 => {
            batch.rect(b, Rgba::hex(pal.error_text), rad);
            batch.stroke(x + 5.0 * d, cy - 4.0 * d, x + 13.0 * d, cy + 4.0 * d, 2.2 * d, Rgba::hex(pal.on_main));
            batch.stroke(x + 13.0 * d, cy - 4.0 * d, x + 5.0 * d, cy + 4.0 * d, 2.2 * d, Rgba::hex(pal.on_main));
        }
        _ => batch.outline(b, Rgba::hex(pal.sub), rad, 1.8 * d),
    }
}

/// A button: Primary is filled with the accent, Tinted is the accent at a low strength,
/// Quiet is grey (with red words when `danger`). The label is centred in the rectangle, in
/// the button text size. The words are cut to the room inside the button.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_button(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, kind: ButtonKind, danger: bool) {
    if pal.round {
        crate::glass::draw_button(gl, r, batch, pal, d, rect, label, kind, danger);
        return;
    }
    let (fill, text) = match kind {
        ButtonKind::Primary => (Rgba::hex(pal.accent), Rgba::hex(pal.on_accent)),
        ButtonKind::Tinted => (Rgba::hex(pal.accent).with_alpha(0.18), Rgba::hex(pal.accent)),
        ButtonKind::Quiet => (Rgba::hex(pal.raised), Rgba::hex(if danger { pal.error_text } else { pal.sub })),
    };
    batch.rect(rect, fill, pill_r(pal, rect.h));
    let role = if kind == ButtonKind::Primary || rect.h >= gp::BTN_MAIN_DP * d - 1.5 * d { Role::PrimaryButton } else { Role::Button };
    crate::glass::draw_button_label(gl, r, batch, pal, d, rect, label, role, text);
}

/// The neutral grey secondary button of an alert or question box (no glass, no rim, so nothing behind
/// the modal panel shows through).
pub(crate) fn draw_secondary_button(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str) {
    batch.rect(rect, Rgba::hex(if crate::glass::is_dark(pal) { 0x363639 } else { 0xE5E5EA }), rect.h * 0.5);
    let role = if rect.h >= gp::BTN_MAIN_DP * d - 1.5 * d { Role::PrimaryButton } else { Role::Button };
    crate::glass::draw_button_label(gl, r, batch, pal, d, rect, label, role, Rgba::hex(pal.text));
}

/// One shared text-field shell: Modern's neutral capsule (or `radius`), Classic's flat well with its
/// accent underline.
pub(crate) fn draw_text_field(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, radius: f32, strength: f32) {
    if !pal.square {
        crate::glass::draw_search_field(batch, pal, d, rect, radius, strength);
    } else {
        batch.rect(rect, Rgba::hex(pal.bg).with_alpha(strength), 0.0);
        batch.rect(Rect::new(rect.x, rect.y + rect.h - 2.0 * d, rect.w, 2.0 * d), Rgba::hex(pal.accent).with_alpha(strength), 0.0);
    }
}

/// The field a page shows where an address is pasted: the shared text-field capsule in Modern, a flat
/// card box in Classic, with the longest wording from `words` that fits whole.
pub(crate) fn draw_paste_field(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, words: &[&str]) {
    if pal.round && !pal.square {
        draw_text_field(batch, pal, d, rect, rect.h * 0.5, 1.0);
    } else {
        batch.rect(rect, Rgba::hex(pal.card), 0.0);
    }
    let (pad, em) = (gp::TEXT_FIELD_PAD_DP * d, gp::TEXT_FIELD_EM_DP * d);
    let room = rect.w - 2.0 * pad;
    let weight = pal.weight(Role::RowTitle);
    let shown = words.iter().find(|w| r.measure(w, em, f32::MAX, weight) <= room).unwrap_or(&words[words.len() - 1]);
    r.text(gl, batch, shown, rect.x + pad, label_baseline(rect.y, rect.h, em), em, room, Rgba::hex(crate::glass::field_hint_ink(pal)), weight);
}

/// A nested or bare button body with glass rim (delegating to `glass::draw_button_body`).
pub(crate) fn draw_button_body(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, fill: Option<u32>) {
    crate::glass::draw_button_body(batch, pal, d, rect, fill);
}

/// A button that sits inside a list row or a card. Modern's is flat (a quiet neutral fill, no
/// shadow, no glass, no rim: [crate::glass::draw_nested_button]); Classic's is the same box as
/// any button. Every nested button goes through here so the two cannot drift apart.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_nested_button(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, kind: ButtonKind, danger: bool) {
    if pal.round {
        crate::glass::draw_nested_button(gl, r, batch, pal, d, rect, label, kind, danger);
    } else {
        draw_button(gl, r, batch, pal, d, rect, label, kind, danger);
    }
}

/// A small grey capital label that opens a group. Not accent: blue means chosen or
/// tappable, and a label is neither.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_section_label(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, text: &str, x: f32, baseline: f32, max_w: f32) {
    let em = pal.px(Role::SectionLabel, d);
    if pal.round {
        // Modern: 13 semi-bold grey in plain words (the boards' labels are not capitals).
        r.text(gl, batch, text, x, baseline, em, max_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
        return;
    }
    let up = text.to_uppercase();
    r.text_spaced(gl, batch, &up, x, baseline, em, 0.7 * d, max_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
}

/// A section label placed inside the shared 18 dp label box at `left + LABEL_X_DP`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_section_label_box(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, left: f32, box_top: f32, max_w: f32, text: &str) {
    let em = pal.px(Role::SectionLabel, d);
    draw_section_label(gl, r, batch, pal, d, text, left + gp::LABEL_X_DP * d, label_baseline(box_top, gp::LABEL_H_DP * d, em), max_w);
}

/// Sets `text` on at most two lines in `w_px` with the real font: `(lines, byte offset of
/// the second line)`. Slices only, nothing is allocated.
pub(crate) fn wrap_two(r: &mut Renderer, text: &str, em_px: f32, w_px: f32, weight: manga_platform::fonts::Weight) -> (usize, usize) {
    if r.measure(text, em_px, w_px * 4.0, weight) <= w_px {
        return (1, 0);
    }
    // The longest run of whole words that fits; at least one word.
    let mut split = 0;
    for (i, c) in text.char_indices() {
        if c == ' ' && i > 0 {
            if r.measure(&text[..i], em_px, w_px * 4.0, weight) <= w_px {
                split = i + 1;
            } else {
                break;
            }
        }
    }
    if split == 0 {
        split = text.find(' ').map_or(text.len(), |i| i + 1);
    }
    (2, split.min(text.len()))
}

/// A Settings note broken into at most `max_lines` lines of whole words: each line's byte
/// range in `text`. The last line is what is left, and the text drawing cuts it with an
/// ellipsis if it is still too long. Empty text has no line.
pub(crate) fn wrap_note(r: &mut Renderer, text: &str, em_px: f32, w_px: f32, weight: manga_platform::fonts::Weight, max_lines: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let rest = &text[start..];
        if out.len() + 1 >= max_lines || r.measure(rest, em_px, w_px * 4.0, weight) <= w_px {
            out.push((start, text.len()));
            break;
        }
        // The longest run of whole words that fits; at least one word.
        let mut split = 0;
        for (i, c) in rest.char_indices() {
            if c == ' ' && i > 0 {
                if r.measure(&rest[..i], em_px, w_px * 4.0, weight) <= w_px {
                    split = i;
                } else {
                    break;
                }
            }
        }
        if split == 0 {
            split = rest.find(' ').unwrap_or(rest.len());
        }
        out.push((start, start + split));
        start += split;
        while text[start..].starts_with(' ') {
            start += 1;
        }
    }
    out
}

/// True when the last line of a wrapped note is still wider than its room (it will be cut).
#[cfg(test)]
pub(crate) fn note_is_cut(r: &mut Renderer, text: &str, lines: &[(usize, usize)], em_px: f32, w_px: f32, weight: manga_platform::fonts::Weight) -> bool {
    lines.last().is_some_and(|&(a, b)| r.measure(text[a..b].trim_end(), em_px, f32::MAX, weight) > w_px)
}

/// Measures every note of a page's rows (in the frame `fx`, `fw` wide) once, and remembers
/// each count in the state, where the rows' heights are worked out from it.
pub(crate) fn measure_notes(r: &mut Renderer, st: &manga_core::ui::AppState, pal: &Palette, rows: &[(String, String, manga_core::ui::SetRowKind)], fx: f32, fw: f32) {
    let d = st.density;
    for (title, note, kind) in rows {
        // The end word first: the room the note has depends on its real width.
        if let Some((word, em_dp, cap_dp)) = st.settings_end_word(kind) {
            if st.end_w_measured(word, em_dp).is_none() {
                let role = if matches!(kind, manga_core::ui::SetRowKind::Action(_)) && pal.round { Role::Button } else { Role::RowValue };
                let w = r.measure(word, pal.px(role, d), cap_dp * d, pal.weight(role));
                st.set_end_w_measured(word, em_dp, w);
            }
        }
        // The name: at most two lines.
        let name_room = st.settings_name_room_px(kind, fx, fw);
        if st.name_measured(title, name_room).is_none() {
            let lines = wrap_note(r, title, pal.px(Role::RowTitle, d), name_room, pal.weight(Role::RowTitle), manga_core::ui::NAME_MAX_LINES);
            st.set_name_measured(title, name_room, lines.len().max(1));
        }
        let room = st.settings_note_room_px(kind, fx, fw);
        if note.is_empty() || st.note_measured(note, room).is_some() {
            continue;
        }
        let lines = wrap_note(r, note, pal.px(Role::RowDesc, d), room, pal.weight(Role::RowDesc), manga_core::ui::NOTE_MAX_LINES);
        st.set_note_measured(note, room, lines.len().max(1));
    }
}

/// Measures a description once for its room and size, and remembers it in the state, where
/// the row layout reads it. Costs a lookup when it is already known.
pub(crate) fn measure_desc(r: &mut Renderer, st: &manga_core::ui::AppState, pal: &Palette, text: &str, w_px: f32) {
    if st.desc_measured(text, w_px).is_some() {
        return;
    }
    let (lines, split) = wrap_two(r, text, st.desc_em_px(), w_px, pal.weight(Role::RowDesc));
    st.set_desc_measured(text, w_px, lines, split);
}

/// A row's name and its grey line, which may use two lines before it is cut. `lines` and
/// `split` are the measured answer the row's height was made from.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_row_text(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, x: f32, top: f32, w: f32, title: &str, desc: &str, lines: usize, split: usize) {
    let (te, de) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    // Modern: the glass grid's rows (the name 15, the grey lines 13 on an 18 line, the block
    // centred in a row 60 high or as tall as its lines); Classic: where it always was.
    let (title_base, desc_base, line_h) = if pal.round {
        // A row with no grey line (52 high) centres its name alone.
        let n = if desc.is_empty() { 0 } else { lines.max(1) };
        let (t, ds) = manga_core::ui::glass_parts::row_baselines_for_em_dp(manga_core::ui::glass_parts::row_min_dp(n), n, te / d, de / d);
        (top + t * d, top + ds * d, manga_core::ui::glass_parts::ROW_DESC_LINE_DP * d)
    } else if desc.is_empty() {
        // No grey line: the name stands alone, in the middle of the row.
        (top + 34.0 * d, top + 44.0 * d, de * 1.3)
    } else {
        // Classic with no grey line: the name in the middle of its row (Classic uses Modern's 56 dp).
        let t = if desc.is_empty() { top + 28.0 * d + 0.36 * te } else { top + 25.0 * d };
        (t, top + 44.0 * d, de * 1.3)
    };
    r.text(gl, batch, title, x, title_base, te, w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    let col = Rgba::hex(pal.sub);
    if lines <= 1 || split == 0 || split >= desc.len() {
        r.text(gl, batch, desc, x, desc_base, de, w, col, pal.weight(Role::RowDesc));
    } else {
        r.text(gl, batch, desc[..split].trim_end(), x, desc_base, de, w, col, pal.weight(Role::RowDesc));
        r.text(gl, batch, &desc[split..], x, desc_base + line_h, de, w, col, pal.weight(Role::RowDesc));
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

/// Draws a cover or thumbnail: placeholder, book mark when the art is not in the atlas yet,
/// and the image itself at `rad` (square in Classic). Returns `true` if `key` was drawn.
pub(crate) fn draw_cover_thumb(r: &mut Renderer, batch: &mut Batch, pal: &Palette, rect: Rect, rad: f32, key: &str) -> bool {
    let rad = if pal.square || !pal.round { 0.0 } else { rad };
    batch.rect(rect, Rgba::hex(pal.placeholder), rad);
    if let Some(uv) = r.icon_uv(key) {
        batch.image(rect, uv, rad, 1.0);
        return true;
    }
    draw_book_mark(batch, pal, rect);
    false
}

/// A flat genre/tag chip (delegates to `glass::draw_chip`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_chip(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, chosen: bool) {
    crate::glass::draw_chip(gl, r, batch, pal, d, rect, label, chosen);
}

/// One shared chip entry point (delegating to glass row chip or flat Classic chip).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_row_chip(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, chosen: bool, frosted: bool) {
    crate::glass::draw_row_chip(gl, r, batch, pal, d, rect, label, chosen, frosted);
}

/// One shared locked chip entry point (a padlock before the label, delegating to `glass::draw_row_chip_lock`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_row_chip_lock(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, chosen: bool, glass: bool, open: bool) {
    crate::glass::draw_row_chip_lock(gl, r, batch, pal, d, rect, label, chosen, glass, open);
}

/// Horizontal overflow fade at the right edge of a scrollable chip strip.
pub(crate) fn draw_chip_fade(batch: &mut Batch, d: f32, right: f32, top: f32, h: f32, page: u32) {
    crate::glass::draw_chip_fade(batch, d, right, top, h, page);
}

/// Choice-pill background and ink color: Modern's glass pill, or Classic's flat underlined tab when `!pal.round`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_choice_pill(batch: &mut Batch, pal: &Palette, d: f32, glass_rect: Rect, flat_rect: Rect, chosen: bool, flat_bg: bool, flat_bar_h_dp: f32) -> Rgba {
    if pal.round {
        return crate::glass::draw_choice_pill(batch, pal, d, glass_rect, chosen);
    }
    if flat_bg {
        let bg = if chosen { Rgba::hex(pal.accent).with_alpha(0.24) } else { Rgba::hex(pal.card) };
        batch.rect(flat_rect, bg, 0.0);
    }
    if chosen {
        let bh = flat_bar_h_dp * d;
        batch.rect(Rect::new(flat_rect.x, flat_rect.y + flat_rect.h - bh, flat_rect.w, bh), Rgba::hex(pal.accent), 0.0);
    }
    Rgba::hex(if chosen { pal.accent } else { pal.sub })
}

/// A flat choice chip inside a card (no glass rim): accent-filled when `chosen` (dimmed when disabled).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_card_chip(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, chosen: bool, enabled: bool) {
    let (fill, ink) = if chosen && enabled {
        (Rgba::hex(pal.main), Rgba::hex(pal.on_main))
    } else if chosen {
        (Rgba::hex(pal.placeholder), Rgba::hex(pal.text).with_alpha(0.65))
    } else {
        (Rgba::hex(pal.placeholder), Rgba::hex(if enabled { pal.nav_idle } else { pal.sub }))
    };
    batch.rect(rect, fill, pill_r(pal, rect.h));
    crate::glass::draw_button_label(gl, r, batch, pal, d, rect, label, Role::Chip, ink);
}

/// Shared bottom sheet frame with grab handle (delegating to `glass::draw_sheet_frame`).
pub(crate) fn draw_sheet_frame(batch: &mut Batch, pal: &Palette, d: f32, sheet: Rect, fill: crate::glass::Fill, under: u32) {
    crate::glass::draw_sheet_frame(batch, pal, d, sheet, fill, under);
}

/// Shared modal dialog frame (delegating to `glass::draw_dialog_frame`).
pub(crate) fn draw_dialog_frame(batch: &mut Batch, pal: &Palette, d: f32, b: Rect, fill: crate::glass::Fill, under: u32) {
    crate::glass::draw_dialog_frame(batch, pal, d, b, fill, under);
}

/// Shared pop-up menu frame (delegating to `glass::draw_menu_frame`).
pub(crate) fn draw_menu_frame(batch: &mut Batch, pal: &Palette, d: f32, m: Rect, fill: crate::glass::Fill, under: u32) {
    crate::glass::draw_menu_frame(batch, pal, d, m, fill, under);
}

/// Shared live/morphing pop-up menu or panel frame (delegating to `glass::draw_menu_frame_live`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_menu_frame_live(batch: &mut Batch, pal: &Palette, d: f32, m: Rect, radius: f32, fill: crate::glass::Fill, under: u32, live: manga_draw::glass::Live) {
    crate::glass::draw_menu_frame_live(batch, pal, d, m, radius, fill, under, live);
}

/// Shared inset rule between pop-up menu groups (delegating to `glass::draw_menu_rule`).
pub(crate) fn draw_menu_rule(batch: &mut Batch, pal: &Palette, d: f32, menu: Rect, y: f32, alpha: f32) {
    crate::glass::draw_menu_rule(batch, pal, d, menu, y, alpha);
}

/// Centred heading (and optional muted sub-line) for simple empty states inside `area`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_empty_message(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, area: Rect, msg: &str, sub: &str) {
    let y = area.y + area.h * 0.40;
    let mw = r.measure(msg, pal.px(Role::Heading, d), area.w, pal.weight(Role::Heading));
    r.text(gl, batch, msg, area.x + (area.w - mw) * 0.5, y, pal.px(Role::Heading, d), area.w, Rgba::hex(pal.text), pal.weight(Role::Heading));
    if !sub.is_empty() {
        let sub_max = (area.w - 36.0 * d).max(20.0);
        let sw = r.measure(sub, pal.px(Role::RowDesc, d), sub_max, pal.weight(Role::RowDesc)).min(sub_max);
        r.text(gl, batch, sub, area.x + (area.w - sw) * 0.5, y + 26.0 * d, pal.px(Role::RowDesc, d), sub_max, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    }
}

/// One choice out of a few. Modern: a segmented control on a plain track with the chosen
/// part a raised thumb (see [crate::glass]); Classic: an outlined box with the chosen half
/// filled. `opts` are the options' rectangles, left to right (the same ones taps use); the
/// track runs from the first to the last. The labels are centred in their options.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, opts: &[Rect], labels: &[&str], active: usize) {
    draw_segmented_with_role(gl, r, batch, pal, d, opts, labels, Some(active), Role::Chip);
}

/// A segmented track whose feed thumb can be hidden while searching.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented_optional(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, opts: &[Rect], labels: &[&str], active: Option<usize>) {
    draw_segmented_with_role(gl, r, batch, pal, d, opts, labels, active, Role::TabLabel);
}

#[allow(clippy::too_many_arguments)]
fn draw_segmented_with_role(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, opts: &[Rect], labels: &[&str], active: Option<usize>, role: Role) {
    let (Some(first), Some(last)) = (opts.first(), opts.last()) else { return };
    let track = Rect::new(first.x, first.y, last.x + last.w - first.x, first.h);
    if pal.round {
        let seg = manga_core::ui::glass_parts::segmented(track.x, track.y, track.w, opts.len(), d);
        crate::glass::draw_segmented_optional(gl, r, batch, pal, d, &seg, labels, active, 1.0);
        return;
    }
    batch.outline(track, Rgba::hex(pal.accent), 0.0, d);
    let em = pal.px(role, d);
    for (i, (o, label)) in opts.iter().zip(labels).enumerate() {
        let on = Some(i) == active;
        if on {
            batch.rect(*o, Rgba::hex(pal.accent), 0.0);
        }
        let tw = r.measure(label, em, o.w - 8.0 * d, pal.weight(role));
        let col = if on { Rgba::hex(pal.on_accent) } else { Rgba::hex(pal.sub) };
        r.text(gl, batch, label, o.x + (o.w - tw) * 0.5, label_baseline(o.y, o.h, em), em, o.w - 8.0 * d, col, pal.weight(role));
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

/// Tests that use the real font through a real (off-screen) renderer. Run with
/// `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu`; without a graphics card
/// they say so and pass.
#[cfg(all(test, feature = "wgpu"))]
mod measured_tests {
    use super::*;
    use manga_core::model::Look;
    use manga_core::ui::{AppState, MainTab, MoreRow, Screen, SettingsSection};
    use manga_platform::gpu::Gl;
    use manga_platform::render::{Renderer, RendererConfig};

    fn phone(look: Look) -> AppState {
        let mut st = AppState::new(3.0);
        st.width = 1080.0;
        st.height = 2400.0;
        st.settings.look = look;
        st.screen = Screen::Main(MainTab::More);
        st
    }

    fn measure_all(r: &mut Renderer, st: &AppState, pal: &Palette) {
        for info in st.more_infos().iter() {
            measure_desc(r, st, pal, &info.desc, st.more_desc_width_in(info.row, info.fx, info.fw));
        }
    }

    #[test]
    fn rows_are_as_tall_as_the_lines_the_real_font_needs() {
        let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        for look in [Look::Modern, Look::Classic] {
            let one_line = true;
            let st = phone(look);
            let pal = crate::palette::palette(&st);
            // Classic needs its descriptions measured; Modern's one-line rows need nothing.
            // Classic has Modern's one-line rows now: nothing to measure before drawing.
            assert!(st.more_measured(), "{look:?}: measured before any drawing");
            measure_all(&mut r, &st, pal);
            assert!(st.more_measured() && st.hub_measured());
            let d = st.density;
            for info in st.more_infos().iter() {
                let w = st.more_desc_width_in(info.row, info.fx, info.fw);
                let em = st.desc_em_px();
                let weight = pal.weight(Role::RowDesc);
                let full = r.measure(&info.desc, em, w * 4.0, weight);
                // Modern: always one line (cut with an ellipsis), the row 60 high. Classic: one
                // line only if the whole text really fits; else two, and the second line is
                // what is left after the first, which fits or is the last line.
                if one_line {
                    // (A row with no grey line, like Settings and About, has none and is 52 high.)
                    assert_eq!(info.lines, if info.desc.is_empty() { 0 } else { 1 }, "{}", info.title);
                } else {
                    assert_eq!(info.lines == 1, full <= w, "{look:?} {}: {} px of {w}", info.title, full);
                }
                let want = if one_line { manga_core::ui::glass_parts::row_min_dp(info.lines) * d } else { 58.0 * d + (info.lines as f32 - 1.0) * 17.0 * d };
                assert_eq!(info.h, want, "{look:?} {}", info.title);
                if info.lines == 2 {
                    let first = r.measure(info.desc[..info.split].trim_end(), em, w * 4.0, weight);
                    assert!(first <= w, "{look:?} {}: first line {first} > {w}", info.title);
                }
            }
            // Heights add up with no blank gap: each row starts where the one above ends.
            let rows = st.more_infos();
            for pair in rows.windows(2) {
                let gap = pair[1].y - (pair[0].y + pair[0].h);
                assert!(gap == 0.0 || (gap - 12.0 * d).abs() < 0.01, "gap {gap}");
            }
            // The Settings hub, the same way.
            let hub = st.hub_info();
            for i in 0..st.hub_sections().len() {
                assert_eq!(hub.lines[i].0, 0, "hub rows carry no grey line");
                let want = manga_core::ui::glass_parts::row_min_dp(0) * d;
                assert_eq!(hub.tops[i + 1] - hub.tops[i], want);
            }
            // A tap in the last pixel row of the tallest More row still lands in it.
            let tall = rows.iter().max_by(|a, b| a.h.total_cmp(&b.h)).unwrap();
            assert_eq!(st.more_row_y(tall.row).1, tall.h);
            let _ = MoreRow::About;
        }
    }

    #[test]
    fn a_text_the_guess_calls_one_line_but_is_wide_gets_its_second_line() {
        let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        let st = phone(Look::Modern);
        let pal = crate::palette::palette(&st);
        // Capital W is much wider than the average letter the guess assumes.
        let text = "WWWWWWWW MMMMMMMM WWWW";
        let w = 15.0 * 13.0 * st.density; // the guess: 22 letters * 0.46 * 13 dp = 131 dp < 195 dp
        assert_eq!(manga_core::ui::ui_parts::desc_lines(text, 13.0, w / st.density), 1);
        let (lines, split) = wrap_two(&mut r, text, st.desc_em_px(), w, pal.weight(Role::RowDesc));
        assert_eq!(lines, 2, "the real font needs two lines");
        assert!(split > 0 && split < text.len());
        assert!(r.measure(text[..split].trim_end(), st.desc_em_px(), w * 4.0, pal.weight(Role::RowDesc)) <= w);
    }

    #[test]
    fn a_steady_frame_measures_and_builds_nothing_new() {
        let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        let st = phone(Look::Modern);
        let pal = crate::palette::palette(&st);
        measure_all(&mut r, &st, pal);
        let (a, generation) = (st.more_infos(), st.measure_gen.get());
        let h = st.hub_info();
        // Frames that change nothing: the same layout is handed back, nothing is measured.
        for _ in 0..5 {
            assert!(st.more_measured());
            assert!(std::rc::Rc::ptr_eq(&a, &st.more_infos()));
            assert!(std::rc::Rc::ptr_eq(&h, &st.hub_info()));
            measure_all(&mut r, &st, pal); // every lookup is a hit
            assert_eq!(st.measure_gen.get(), generation);
        }
        // A change that matters (the look) builds a new layout, and it needs measuring
        // again at the other look's size.
        let mut st2 = phone(Look::Classic);
        measure_all(&mut r, &st2, crate::palette::palette(&st2));
        let before = st2.more_infos();
        st2.settings.look = Look::Modern;
        assert!(!std::rc::Rc::ptr_eq(&before, &st2.more_infos()));
        assert!(st2.more_measured(), "Modern's one-line rows need no measuring");
    }
}

/// A row's baselines (dp from its top) for this look's type sizes, the block centred by its ink.
pub(crate) fn row_base(pal: &Palette, h: f32, desc_lines: usize) -> (f32, f32) {
    manga_core::ui::glass_parts::row_baselines_for_em_dp(h, desc_lines, pal.px(Role::RowTitle, 1.0), pal.px(Role::RowDesc, 1.0))
}
