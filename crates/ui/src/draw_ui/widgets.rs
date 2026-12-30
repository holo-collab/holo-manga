//! Shared draw helpers, geometric icons, wait indicators, text wrapping, and phrasing utilities.

use manga_core::i18n::interpolate;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind, SEP};
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;

use crate::glass::{self, LineIcon};
use crate::palette::{Palette, Role};
use crate::parts::draw_button;

use super::bg;

/// How far in from the page's sides Modern's grouped row cards sit.
pub(super) const PAGE_INSET: f32 = manga_core::ui::ui_parts::MARGIN_DP;
pub(super) const CARD_INSET: f32 = PAGE_INSET;
/// The page margin of the screens that have moved to the shared value (More, Settings,
/// Categories); their rows' content sits this much further in than the old inset left it.
pub(super) const INSET_SHIFT: f32 = manga_core::ui::ui_parts::OLD_ROW_SHIFT_DP;

/// The colour of a header or a bar along the edge. Classic has its own bar colour; Modern's
/// bars are the page itself (on the desktop, the window's own page colour).
pub(super) fn bar_fill(st: &AppState, pal: &Palette) -> u32 {
    if pal.round { bg(st) } else { pal.bar }
}

/// The light laid over a pressed or hovered button: square in Classic; in Modern as round as
/// the button is, up to a card's corner.
pub(super) fn wash_r(pal: &Palette, d: f32, r: Rect) -> f32 {
    if !pal.round {
        return 0.0;
    }
    let half = r.h.min(r.w) * 0.5;
    if (r.w - r.h).abs() < 1.5 * d { half } else { half.min(pal.r_card * d) }
}

/// A pill (or, in Classic, a plain box) for something `h` high.
pub(super) fn pill(pal: &Palette, h: f32) -> f32 {
    if pal.round { h * 0.5 } else { 0.0 }
}

/// Modern: a thumbnail's corner radius, the grid cover's radius scaled down to a thumbnail
/// `w` wide (a cover is about 90 dp across). Classic stays square.
pub(super) fn thumb_r(pal: &Palette, d: f32, w: f32) -> f32 {
    pal.r_cover * d * (w / (90.0 * d)).min(1.0)
}

/// `r` moved down by `dy`.
pub(super) fn shifted(r: Rect, dy: f32) -> Rect {
    Rect::new(r.x, r.y + dy, r.w, r.h)
}

/// Center point `(cx, cy)` of rectangle `r`.
pub(super) fn rect_center(r: Rect) -> (f32, f32) {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

// --- Loading & Progress Indicators ---

/// The loading spinner, in the kit's form in Modern and Classic's flat squares (see `loading`).
/// `diameter` is the outer size in px, `phase` the app's indicator clock (`AppState::spin_phase`,
/// moved by the frame clock). Marks the frame as animated so the host keeps drawing while it is
/// shown.
pub(crate) fn draw_spinner(batch: &mut Batch, pal: &Palette, animating: &mut bool, phase: f32, cx: f32, cy: f32, diameter: f32) {
    *animating = true;
    crate::loading::draw_activity(batch, pal, phase, cx, cy, diameter);
}

/// A progress bar, `frac` 0..1: the kit's thin rounded bar in Modern, a flat square one in
/// Classic. `h` is its height in px.
pub(super) fn draw_progress_bar(batch: &mut Batch, pal: &Palette, x: f32, y: f32, w: f32, h: f32, frac: f32) {
    crate::loading::draw_bar(batch, pal, Rect::new(x, y, w, h), frac);
}

/// A small indicator whose left edge is at `x`, centred on `cy`, to stand before words that say
/// something is loading. Returns how far the words move right to make room.
pub(crate) fn draw_wait_mark(batch: &mut Batch, pal: &Palette, animating: &mut bool, phase: f32, d: f32, x: f32, cy: f32) -> f32 {
    let dia = crate::loading::SMALL_DP * d;
    draw_spinner(batch, pal, animating, phase, x + dia * 0.5, cy, dia);
    dia + 8.0 * d
}

/// The kit's "spinner with a label": a regular indicator and grey words beside it, the pair
/// centred on (`cx`, `cy`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_wait_label(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, animating: &mut bool, phase: f32, d: f32, cx: f32, cy: f32, text: &str, room: f32) {
    let (em, weight) = (pal.px(Role::Body, d), pal.weight(Role::Body));
    let (dia, gap) = (crate::loading::REGULAR_DP * d, 8.0 * d);
    let tw = r.measure(text, em, (room - dia - gap).max(1.0), weight).min((room - dia - gap).max(1.0));
    let x0 = cx - (dia + gap + tw) * 0.5;
    draw_spinner(batch, pal, animating, phase, x0 + dia * 0.5, cy, dia);
    r.text(gl, batch, text, x0 + dia + gap, label_baseline(cy - 11.0 * d, 22.0 * d, em), em, tw + 2.0 * d, Rgba::hex(pal.sub), weight);
}

/// A page that isn't on screen yet: spinner, "Page 3 · 45%" and a bar, or the
/// error with a Retry button (at `retry`, when given).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_page_wait(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    animating: &mut bool,
    phase: f32,
    d: f32,
    cx: f32,
    cy: f32,
    page_no: usize,
    progress: Option<u8>,
    error: Option<&String>,
    retry: Option<Rect>,
    retry_label: &str,
    page_error_template: &str,
    page_label_template: &str,
) {
    let wide = 320.0 * d;
    if let Some(err) = error {
        let title = page_error_template.replace("{page_no}", &page_no.to_string());
        draw_centered_text(gl, r, batch, &title, cx - wide * 0.5, wide, cy - 12.0 * d, pal.px(Role::Heading, d), wide, Rgba::hex(pal.text), pal.weight(Role::Heading));
        let ew = r.measure(err, pal.px(Role::RowDesc, d), wide, pal.weight(Role::RowDesc)).min(wide);
        r.text(gl, batch, err, cx - ew * 0.5, cy + 14.0 * d, pal.px(Role::RowDesc, d), wide, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        if let Some(b) = retry {
            draw_button(gl, r, batch, pal, d, b, retry_label, ButtonKind::Tinted, false);
        }
        return;
    }
    draw_spinner(batch, pal, animating, phase, cx, cy - 22.0 * d, crate::loading::LARGE_DP * d);
    let lbl = match progress {
        Some(p) if p > 0 => format!("{}{SEP}{p}%", interpolate(page_label_template, &[("n", &page_no.to_string())])),
        _ => interpolate(page_label_template, &[("n", &page_no.to_string())]),
    };
    draw_centered_text(gl, r, batch, &lbl, cx - wide * 0.5, wide, cy + 20.0 * d, pal.px(Role::Body, d), wide, Rgba::hex(pal.sub), pal.weight(Role::Body));
    let bw = 160.0 * d;
    if pal.round && !pal.square {
        if let Some(p) = progress.filter(|p| *p > 0) {
            draw_progress_bar(batch, pal, cx - bw * 0.5, cy + 32.0 * d, bw, crate::loading::BAR_DP * d, p as f32 / 100.0);
        }
        return;
    }
    draw_progress_bar(batch, pal, cx - bw * 0.5, cy + 32.0 * d, bw, crate::loading::CLASSIC_BAR_DP * d, progress.unwrap_or(0) as f32 / 100.0);
}

// --- Geometric Dark Holo Icons & Controls ---

pub(super) fn draw_close_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    for step in -4..=4 {
        let s = step as f32 * 1.35 * d;
        batch.rect(Rect::new(cx + s - 1.1 * d, cy + s - 1.1 * d, 2.2 * d, 2.2 * d), col, 0.6 * d);
        batch.rect(Rect::new(cx + s - 1.1 * d, cy - s - 1.1 * d, 2.2 * d, 2.2 * d), col, 0.6 * d);
    }
}

/// The mark that removes or clears one thing in Modern, as the kit draws it: a round grey disc
/// (20 dp) with a small cross cut out of it. Classic keeps its bare cross.
pub(crate) fn draw_clear_mark(batch: &mut Batch, pal: &Palette, d: f32, cx: f32, cy: f32) {
    if pal.round && !pal.square {
        let r = 10.0 * d;
        batch.rect(Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r), Rgba::hex(pal.sub).with_alpha(if glass::is_dark(pal) { 0.5 } else { 1.0 }), r);
        let k = 3.2 * d;
        let col = Rgba::hex(pal.card);
        batch.stroke(cx - k, cy - k, cx + k, cy + k, 1.7 * d, col);
        batch.stroke(cx + k, cy - k, cx - k, cy + k, 1.7 * d, col);
    } else {
        let from = batch.len();
        glass::draw_cross(batch, cx, cy, d, Rgba::hex(pal.sub));
        glass::snap_ink_right(batch, from, cx + 10.0 * d);
    }
}

/// A magnifier: a ring with a straight handle running down to the right.
pub(crate) fn draw_search_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    let (gx, gy, r) = (cx - 1.8 * d, cy - 1.8 * d, 6.2 * d);
    batch.outline_raw(Rect::new(gx - r, gy - r, r * 2.0, r * 2.0), col, r, 2.0 * d);
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let (a, b) = (r + 0.4 * d, r + 6.4 * d);
    batch.stroke(gx + a * k, gy + a * k, gx + b * k, gy + b * k, 2.4 * d, col);
}

/// Up (`up == true`, `^`) or down (`up == false`, `v`) stroked chevron centred on `(cx, cy)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_chevron_v(batch: &mut Batch, cx: f32, cy: f32, half_w: f32, half_h: f32, stroke_w: f32, up: bool, col: Rgba) {
    let s = if up { -1.0 } else { 1.0 };
    batch.stroke(cx - half_w, cy - half_h * s, cx, cy + half_h * s, stroke_w, col);
    batch.stroke(cx, cy + half_h * s, cx + half_w, cy - half_h * s, stroke_w, col);
}

/// The mark at the end of a row that opens a pick list: a small chevron up over one down
/// (9 wide, 14 tall), grey, its right side 16 dp from the card's edge.
pub(crate) fn draw_row_updown(batch: &mut Batch, pal: &Palette, d: f32, end: Rect) {
    let right = end.x + end.w - 12.0 * d;
    let (cx, cy) = (right - 4.5 * d, end.y + end.h * 0.5);
    let col = crate::parts::row_mark_colour(pal);
    for s in [-1.0f32, 1.0] {
        let (tip_y, base_y) = (cy + s * 6.2 * d, cy + s * 2.0 * d);
        batch.stroke(cx - 3.6 * d, base_y, cx, tip_y, 1.8 * d, col);
        batch.stroke(cx, tip_y, cx + 3.6 * d, base_y, 1.8 * d, col);
    }
}

/// The x where a row's grey value ends: 8 dp before the mark that follows it.
pub(crate) fn row_value_right(end: Rect, d: f32, updown: bool) -> f32 {
    end.x + end.w - 12.0 * d - (if updown { 9.0 } else { 6.5 } + 8.0) * d
}

pub(crate) fn draw_filter_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    batch.rect(Rect::new(cx - 8.5 * d, cy - 5.5 * d, 17.0 * d, 2.0 * d), col, 0.8 * d);
    batch.rect(Rect::new(cx - 5.5 * d, cy - 0.5 * d, 11.0 * d, 2.0 * d), col, 0.8 * d);
    batch.rect(Rect::new(cx - 2.5 * d, cy + 4.5 * d, 5.0 * d, 2.0 * d), col, 0.8 * d);
}

/// The refresh mark on Modern's glass: a stroked arrow round a circle. (The ring-and-patches
/// icon below needs a flat colour behind it to cut its gaps, which glass does not have.)
pub(crate) fn draw_refresh_icon(batch: &mut Batch, pal: &Palette, cx: f32, cy: f32, d: f32, col: Rgba, bg: Rgba) {
    if pal.round {
        glass::draw_line_icon(batch, LineIcon::Retry, cx, cy, 20.0 * d, col);
    } else {
        draw_sync_icon(batch, cx, cy, d, col, bg);
    }
}

pub(crate) fn draw_sync_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba, bg: Rgba) {
    // Classic Dark Holo dual-arc circular sync/refresh icon
    let r = 7.4 * d;
    batch.outline_raw(Rect::new(cx - r, cy - r, r * 2.0, r * 2.0), col, r, 1.9 * d);
    // Cleanly break the ring into two opposing clockwise arcs
    batch.rect(Rect::new(cx + 4.2 * d, cy - 1.5 * d, 4.8 * d, 4.2 * d), bg, 0.0);
    batch.rect(Rect::new(cx - 9.0 * d, cy - 2.7 * d, 4.8 * d, 4.2 * d), bg, 0.0);
    // Top-right clockwise arrowhead (┘)
    batch.rect(Rect::new(cx + 2.2 * d, cy - 3.6 * d, 5.8 * d, 1.9 * d), col, 0.5 * d);
    batch.rect(Rect::new(cx + 6.1 * d, cy - 8.0 * d, 1.9 * d, 5.8 * d), col, 0.5 * d);
    // Bottom-left opposing arrowhead (┌)
    batch.rect(Rect::new(cx - 8.0 * d, cy + 1.7 * d, 5.8 * d, 1.9 * d), col, 0.5 * d);
    batch.rect(Rect::new(cx - 8.0 * d, cy + 2.2 * d, 1.9 * d, 5.8 * d), col, 0.5 * d);
}

/// Small notification dot on an icon corner, optionally surrounded by a knockout ring.
pub(super) fn draw_icon_badge_dot(batch: &mut Batch, cx: f32, cy: f32, d: f32, color: Rgba, ring_bg: Option<u32>) {
    if let Some(bg_hex) = ring_bg {
        batch.circle(cx, cy, 5.0 * d, Rgba::hex(bg_hex));
    }
    batch.circle(cx, cy, 4.0 * d, color);
}

#[derive(Clone, Copy)]
pub(super) enum MenuIcon {
    Download,
    Lock,
    Settings,
}

/// The translate circle on a chapter row: "TL" in a ring, its progress while
/// translating, green once translated.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_translate_circle(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, ch: &manga_core::model::ChapterItem, cx: f32, cy: f32, d: f32, text: Option<&str>) {
    let pal = crate::palette::palette(st);
    let em = pal.px(Role::Badge, d);
    let weight = pal.weight(Role::Badge);
    if let Some(&(done, total)) = st.translating.get(&ch.id) {
        let lbl = if total > 0 { format!("{done}/{total}") } else { "...".to_string() };
        let rect = Rect::new(cx - 22.0 * d, cy - 13.0 * d, 44.0 * d, 26.0 * d);
        let pr = if pal.round { rect.h * 0.5 } else { 0.0 };
        draw_pill_badge(gl, r, batch, rect, pr, Some(Rgba::hex(pal.accent).with_alpha(0.20)), Some((Rgba::hex(pal.accent), 1.0 * d)), &lbl, cy + 4.0 * d, em, 40.0 * d, Rgba::hex(pal.accent), weight);
        return;
    }
    let col = match text {
        Some("Translated") => Rgba::hex(pal.green),
        Some(_) => Rgba::hex(pal.accent),
        None => Rgba::hex(pal.sub),
    };
    let ring = Rect::new(cx - 12.0 * d, cy - 12.0 * d, 24.0 * d, 24.0 * d);
    let ring_r = if pal.round { ring.h * 0.5 } else { 0.0 };
    let fill = (text == Some("Translated")).then(|| col.with_alpha(0.22));
    draw_pill_badge(gl, r, batch, ring, ring_r, fill, Some((col, 1.6 * d)), "TL", cy + 3.6 * d, em, 22.0 * d, col, weight);
}

/// A cog: a ring with eight short teeth and a hole in the middle.
pub(super) fn draw_cog(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::FRAC_PI_4;
        let (c, s) = (a.cos(), a.sin());
        batch.stroke(cx + c * 5.5 * d, cy + s * 5.5 * d, cx + c * 8.6 * d, cy + s * 8.6 * d, 3.0 * d, col);
    }
    batch.outline(Rect::new(cx - 6.4 * d, cy - 6.4 * d, 12.8 * d, 12.8 * d), col, 6.4 * d, 3.6 * d);
}

/// A push pin, filled in `col`.
pub(super) fn draw_pin(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    batch.rect(Rect::new(cx - 3.6 * d, cy - 9.0 * d, 7.2 * d, 2.4 * d), col, 1.0 * d);
    batch.rect(Rect::new(cx - 2.4 * d, cy - 7.0 * d, 4.8 * d, 6.4 * d), col, 0.6 * d);
    batch.rect(Rect::new(cx - 5.6 * d, cy - 1.2 * d, 11.2 * d, 2.6 * d), col, 1.0 * d);
    batch.rect(Rect::new(cx - 0.8 * d, cy + 1.2 * d, 1.6 * d, 7.6 * d), col, 0.8 * d);
}

pub(super) fn draw_menu_icon(batch: &mut Batch, pal: &Palette, cx: f32, cy: f32, d: f32, kind: MenuIcon, col: Rgba) {
    match kind {
        MenuIcon::Download => {
            batch.rect(Rect::new(cx - 1.3 * d, cy - 8.0 * d, 2.6 * d, 9.5 * d), col, 0.6 * d);
            batch.rect(Rect::new(cx - 4.8 * d, cy - 0.5 * d, 9.6 * d, 2.2 * d), col, 0.6 * d);
            batch.rect(Rect::new(cx - 2.6 * d, cy + 1.4 * d, 5.2 * d, 2.0 * d), col, 0.6 * d);
            batch.rect(Rect::new(cx - 8.0 * d, cy + 6.2 * d, 16.0 * d, 2.2 * d), col, 0.8 * d);
            batch.rect(Rect::new(cx - 8.0 * d, cy + 3.0 * d, 2.2 * d, 5.2 * d), col, 0.6 * d);
            batch.rect(Rect::new(cx + 5.8 * d, cy + 3.0 * d, 2.2 * d, 5.2 * d), col, 0.6 * d);
        }
        MenuIcon::Lock => {
            batch.outline_raw(Rect::new(cx - 4.8 * d, cy - 8.5 * d, 9.6 * d, 9.5 * d), col, 4.8 * d, 1.8 * d);
            batch.rect(Rect::new(cx - 7.5 * d, cy - 1.5 * d, 15.0 * d, 10.5 * d), Rgba::hex(pal.bg), 2.0 * d);
            batch.outline_raw(Rect::new(cx - 7.5 * d, cy - 1.5 * d, 15.0 * d, 10.5 * d), col, 2.0 * d, 1.8 * d);
            batch.circle(cx, cy + 3.0 * d, 1.6 * d, col);
            batch.rect(Rect::new(cx - 0.9 * d, cy + 3.8 * d, 1.8 * d, 2.8 * d), col, 0.4 * d);
        }
        MenuIcon::Settings => draw_cog(batch, cx, cy, d, col),
    }
}

pub(super) fn draw_heart_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba, filled: bool) {
    if filled {
        batch.circle(cx - 4.0 * d, cy - 2.6 * d, 4.4 * d, col);
        batch.circle(cx + 4.0 * d, cy - 2.6 * d, 4.4 * d, col);
        for step in 0..6 {
            let s = step as f32;
            let hw = (8.2 - s * 1.35).max(1.2) * d;
            batch.rect(Rect::new(cx - hw, cy - 1.2 * d + s * 1.55 * d, hw * 2.0, 2.0 * d), col, 0.5 * d);
        }
    } else {
        batch.outline_raw(Rect::new(cx - 8.4 * d, cy - 7.0 * d, 8.8 * d, 8.8 * d), col, 4.4 * d, 1.7 * d);
        batch.outline_raw(Rect::new(cx - 0.4 * d, cy - 7.0 * d, 8.8 * d, 8.8 * d), col, 4.4 * d, 1.7 * d);
        for step in 0..5 {
            let s = step as f32 * 1.45 * d;
            batch.rect(Rect::new(cx - 7.0 * d + s, cy + 0.5 * d + s, 2.1 * d, 2.1 * d), col, 0.5 * d);
            batch.rect(Rect::new(cx + 4.9 * d - s, cy + 0.5 * d + s, 2.1 * d, 2.1 * d), col, 0.5 * d);
        }
    }
}

pub(super) fn draw_person_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    batch.circle(cx, cy - 2.6 * d, 2.4 * d, col);
    batch.rect(Rect::new(cx - 4.2 * d, cy + 1.0 * d, 8.4 * d, 3.6 * d), col, 2.0 * d);
}

// --- Shared Draw Helpers ---

/// Draws horizontally-centred text inside `[x, x + w]` at `baseline_y`.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_centered_text(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    text: &str,
    x: f32,
    w: f32,
    baseline_y: f32,
    em: f32,
    max_w: f32,
    col: Rgba,
    weight: Weight,
) {
    let tw = r.measure(text, em, max_w, weight);
    r.text(gl, batch, text, x + (w - tw) * 0.5, baseline_y, em, max_w, col, weight);
}

/// Draws a filled/outlined pill or badge with centred text.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_pill_badge(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    rect: Rect,
    radius: f32,
    fill: Option<Rgba>,
    outline: Option<(Rgba, f32)>,
    text: &str,
    baseline_y: f32,
    em: f32,
    max_w: f32,
    text_col: Rgba,
    weight: Weight,
) {
    if let Some(bg_col) = fill {
        batch.rect(rect, bg_col, radius);
    }
    if let Some((edge_col, edge_w)) = outline {
        batch.outline(rect, edge_col, radius, edge_w);
    }
    draw_centered_text(gl, r, batch, text, rect.x, rect.w, baseline_y, em, max_w, text_col, weight);
}

/// Draws a cover thumbnail via `parts::draw_cover_thumb`, requesting the cover if not cached yet.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_cover_thumb_or_request(
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    thumb: Rect,
    radius: f32,
    source_id: i64,
    key: &str,
    thumbnail_url: &str,
) {
    if !crate::parts::draw_cover_thumb(r, batch, pal, thumb, radius, key) {
        st.request_cover_if_needed(source_id, key, thumbnail_url);
    }
}

/// Draws a cover card placeholder (plus optional book mark) and cover image if cached,
/// otherwise requests the cover.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_cover_or_request(
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    rect: Rect,
    radius: f32,
    with_book_mark: bool,
    source_id: i64,
    key: &str,
    thumbnail_url: &str,
) {
    if let Some(uv) = r.icon_uv(key) {
        batch.image(rect, uv, radius, 1.0);
    } else {
        batch.rect(rect, Rgba::hex(pal.card), radius);
        if with_book_mark && pal.round {
            crate::parts::draw_book_mark(batch, pal, rect);
        }
        st.request_cover_if_needed(source_id, key, thumbnail_url);
    }
}

/// Draws a tinted letter avatar tile containing the first alphanumeric character of `name`.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_letter_tile(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    tile: Rect,
    radius: f32,
    color_hex: u32,
    name: &str,
) {
    batch.rect(tile, Rgba::hex(color_hex).with_alpha(0.18), radius);
    let mut ascii_buf = [0u8; 1];
    let mut owned = String::new();
    let letter: &str = match name.chars().find(|c| c.is_alphanumeric()) {
        Some(c) if c.is_ascii() => {
            ascii_buf[0] = c.to_ascii_uppercase() as u8;
            // SAFETY: ascii_buf[0] is guaranteed ASCII (< 0x80).
            std::str::from_utf8(&ascii_buf).unwrap_or("")
        }
        Some(c) => {
            owned.extend(c.to_uppercase());
            &owned
        }
        None => "",
    };
    draw_centered_text(gl, r, batch, letter, tile.x, tile.w, tile.y + tile.h * 0.5 + 7.0 * d, pal.px(Role::Heading, d), tile.w, Rgba::hex(color_hex), pal.weight(Role::Heading));
}

/// Sticky bottom action bar with optional top divider and either one full-width button or two
/// side-by-side equal-width buttons.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_bottom_action_bar(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    x: f32,
    w: f32,
    bar_top: f32,
    bar_bottom: f32,
    divider: bool,
    primary: (&str, ButtonKind),
    secondary: Option<(&str, ButtonKind)>,
) {
    draw_bottom_action_bar_ex(
        gl,
        r,
        batch,
        st,
        pal,
        x,
        w,
        bar_top,
        bar_bottom,
        divider,
        primary,
        secondary.map(|(l, k)| (l, k, false)),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_bottom_action_bar_ex(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    x: f32,
    w: f32,
    bar_top: f32,
    bar_bottom: f32,
    divider: bool,
    primary: (&str, ButtonKind),
    secondary: Option<(&str, ButtonKind, bool)>,
) {
    let d = st.density;
    batch.rect(Rect::new(x, bar_top, w, bar_bottom - bar_top), Rgba::hex(bar_fill(st, pal)), 0.0);
    if divider {
        batch.rect(Rect::new(x, bar_top, w, d), Rgba::hex(pal.div), 0.0);
    }
    let by = bar_top + 10.0 * d;
    let bh = 44.0 * d;
    if let Some((left_lbl, left_kind, left_danger)) = secondary {
        let half = w * 0.5;
        let bw = half - 24.0 * d;
        draw_button(gl, r, batch, pal, d, Rect::new(x + 16.0 * d, by, bw, bh), left_lbl, left_kind, left_danger);
        draw_button(gl, r, batch, pal, d, Rect::new(x + half + 8.0 * d, by, bw, bh), primary.0, primary.1, false);
    } else {
        draw_button(gl, r, batch, pal, d, Rect::new(x + 16.0 * d, by, w - 32.0 * d, bh), primary.0, primary.1, false);
    }
}

// --- Look Preview & Selection Card ---

/// A small picture of one look inside `c`, drawn with that look's own colours.
pub(crate) fn draw_look_preview(batch: &mut Batch, p: &Palette, c: Rect, d: f32, outer_r_px: f32) {
    let pv = Rect::new(c.x, c.y, c.w, c.h - 34.0 * d);
    let rad = if p.round { outer_r_px.max(p.r_card * 0.5 * d) } else { 0.0 };
    let rect = |batch: &mut Batch, r: Rect, col: Rgba, radius: f32| if p.round { batch.rect_raw(r, col, radius) } else { batch.rect(r, col, 0.0) };
    rect(batch, pv, Rgba::hex(p.bg), rad);
    let pad = 10.0 * d;
    // Top tabs.
    let (tw, th) = ((pv.w - pad * 2.0 - 12.0 * d) / 3.0, 12.0 * d);
    let tab_r = if p.round { th * 0.5 } else { 0.0 };
    if !p.round {
        batch.rect(Rect::new(pv.x, pv.y, pv.w, th + pad), Rgba::hex(p.bar), 0.0);
    }
    for i in 0..3 {
        let col = if i == 0 { p.accent } else { p.div };
        rect(batch, Rect::new(pv.x + pad + i as f32 * (tw + 6.0 * d), pv.y + pad * 0.5 + if p.round { pad * 0.5 } else { 0.0 }, tw, th), Rgba::hex(col), tab_r);
    }
    // A 3 by 2 grid of tiles.
    let gy = pv.y + pad + th + pad * 1.3;
    let bar_h = 14.0 * d;
    let gh = pv.y + pv.h - bar_h - pad * 1.6 - gy;
    let (gw, gap) = ((pv.w - pad * 2.0 - 12.0 * d) / 3.0, 6.0 * d);
    let tile_h = ((gh - gap) * 0.5).max(1.0);
    let tile_r = if p.round { p.r_cover * 0.35 * d } else { 0.0 };
    for row in 0..2 {
        for col in 0..3 {
            rect(batch, Rect::new(pv.x + pad + col as f32 * (gw + gap), gy + row as f32 * (tile_h + gap), gw, tile_h), Rgba::hex(p.placeholder), tile_r);
        }
    }
    // Bottom bar: full width in Classic, a floating pill in Modern.
    if p.round {
        rect(batch, Rect::new(pv.x + pad * 1.5, pv.y + pv.h - bar_h - pad * 0.8, pv.w - pad * 3.0, bar_h), Rgba::hex(p.raised), bar_h * 0.5);
    } else {
        batch.rect(Rect::new(pv.x, pv.y + pv.h - bar_h, pv.w, bar_h), Rgba::hex(p.bar), 0.0);
    }
}

/// Shared Classic/Modern look preview selection card used across Appearance, wide Settings, and Setup.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_look_card(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    preview_pal: &Palette,
    d: f32,
    card: Rect,
    name: &str,
    selected: bool,
    compact: bool,
    flat_bg: Option<u32>,
) {
    let rad = if flat_bg.is_some() { 0.0 } else { pal.r_card * d };
    if let Some(bg_hex) = flat_bg {
        batch.rect(card, Rgba::hex(bg_hex), 0.0);
    } else {
        crate::parts::draw_card(batch, pal, d, card);
    }
    if compact {
        let pad = if pal.round { 14.0 * d } else { 8.0 * d };
        let footer_h = 34.0 * d;
        let pv_scale = d * 0.62;
        let pv_h = card.h - pad - footer_h + 34.0 * pv_scale;
        draw_look_preview(batch, preview_pal, Rect::new(card.x + pad, card.y + pad, card.w - 2.0 * pad, pv_h), pv_scale, (rad - pad).max(0.0));
        let footer_y = card.y + card.h - footer_h;
        let em = pal.px(Role::RowDesc, d);
        r.text(gl, batch, name, card.x + 16.0 * d, label_baseline(footer_y, footer_h, em), em, card.w - 48.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        if selected {
            batch.outline(card, Rgba::hex(pal.accent), rad, 2.0 * d);
            crate::parts::draw_check_circle(batch, card.x + card.w - 22.0 * d, footer_y + footer_h * 0.5, d * 0.85, Rgba::hex(pal.accent));
        } else {
            batch.outline(card, Rgba::hex(pal.div), rad, d);
        }
    } else {
        let pad = 8.0 * d;
        let inner = Rect::new(card.x + pad, card.y + pad, card.w - 2.0 * pad, card.h - 2.0 * pad);
        draw_look_preview(batch, preview_pal, inner, d, 0.0);
        r.text(gl, batch, name, card.x + 14.0 * d, card.y + card.h - 14.0 * d, pal.px(Role::RowTitle, d), card.w - 56.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        if selected {
            batch.outline(card, Rgba::hex(pal.accent), rad, 2.0 * d);
            crate::parts::draw_check_circle(batch, card.x + card.w - 22.0 * d, card.y + card.h - 21.0 * d, d, Rgba::hex(pal.accent));
        } else {
            batch.outline(card, Rgba::hex(pal.div), rad, 1.0 * d);
        }
    }
}

// --- Text Wrapping & Phrasing ---

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_wrapped_text(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    text: &str,
    x: f32,
    y_first_baseline: f32,
    em_px: f32,
    line_h: f32,
    max_w: f32,
    max_lines: usize,
    color: Rgba,
    weight: Weight,
) -> usize {
    let lines = wrap_lines(r, text, em_px, max_w, max_lines, weight);
    for (i, line) in lines.iter().enumerate() {
        r.text(gl, batch, line, x, y_first_baseline + i as f32 * line_h, em_px, max_w, color, weight);
    }
    lines.len()
}

/// Splits text into at most `max_lines` lines that fit `max_w`; the last line keeps the rest.
pub(crate) fn wrap_lines(r: &mut Renderer, text: &str, em_px: f32, max_w: f32, max_lines: usize, weight: Weight) -> Vec<String> {
    if text.is_empty() || max_lines == 0 || max_w <= 4.0 {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::with_capacity(max_lines);
    let mut cur = String::new();
    let mut words = text.split_whitespace().peekable();
    while let Some(word) = words.next() {
        let candidate = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if r.measure(&candidate, em_px, max_w * 4.0, weight) <= max_w || cur.is_empty() {
            cur = candidate;
        } else {
            lines.push(cur);
            if lines.len() >= max_lines {
                cur = String::new();
                break;
            }
            cur = word.to_string();
        }
        if lines.len() + 1 == max_lines && words.peek().is_some() {
            for rem in words {
                cur.push(' ');
                cur.push_str(rem);
            }
            break;
        }
    }
    if !cur.is_empty() && lines.len() < max_lines {
        lines.push(cur);
    }
    lines
}

/// Wraps `text` to `max_w` without ever cutting it: a word longer than the line is broken by letter.
pub(crate) fn wrap_all(r: &mut Renderer, text: &str, em_px: f32, max_w: f32, weight: Weight) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for para in text.split('\n') {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if r.measure(&cand, em_px, max_w * 4.0, weight) <= max_w {
                cur = cand;
                continue;
            }
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            let mut piece = String::new();
            for ch in word.chars() {
                let mut t = piece.clone();
                t.push(ch);
                if r.measure(&t, em_px, max_w * 4.0, weight) > max_w && !piece.is_empty() {
                    out.push(std::mem::take(&mut piece));
                }
                piece.push(ch);
            }
            cur = piece;
        }
        out.push(cur);
    }
    while out.len() > 1 && out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out
}

/// "1 episode", "2 episodes".
#[cfg(test)]
pub(super) fn counted(n: i64, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

pub(super) fn counted_tr(st: &AppState, n: i64, anime: bool) -> String {
    let n_str = n.to_string();
    match (anime, n == 1) {
        (true, true) => st.tr("1 episode").into(),
        (true, false) => interpolate(st.tr("{n} episodes"), &[("n", &n_str)]),
        (false, true) => st.tr("1 chapter").into(),
        (false, false) => interpolate(st.tr("{n} chapters"), &[("n", &n_str)]),
    }
}

/// A reason in a few plain words starts with a capital.
pub(super) fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// Phone wording for a mouse: "Tap" becomes "Click" on the desktop.
pub(super) fn says(st: &AppState, phone: &str) -> String {
    if st.big_on() {
        st.neutral_words(phone)
    } else if st.desktop {
        phone.replace("Tap ", "Click ").replace("tap ", "click ")
    } else {
        phone.to_string()
    }
}
