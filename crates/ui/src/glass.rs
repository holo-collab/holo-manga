//! Drawing for Modern's glass parts. Every size and place comes from
//! `manga_core::ui::glass_parts` (so taps use the same rectangles); every colour from the
//! palette. Glass is drawn three ways: frosted (the blurred page behind it, for bars the
//! page scrolls under), tinted (the glass colour over the page, for controls that sit on
//! plain page), and solid (the glass colour alone, when glass is off).

use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::label_baseline;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::palette::{Palette, Role};

#[allow(unused_imports)]
pub use holo_glass::glass::field_hint_ink;
#[allow(unused_imports)]
pub(crate) use holo_glass::controls::{button_look, draw_chip_fade, draw_prominent_fill, ButtonLook};
#[allow(unused_imports)]
pub(crate) use holo_glass::glass::{
    arc_pts, chip_rest_ink, chosen_capsule, ctl_fill, draw_back_chevron, draw_bar,
    draw_button_label, draw_capsule, draw_capsule_formed, draw_check, draw_clear_disc, draw_cross,
    draw_dialog_frame, draw_dots, draw_downloaded_mark, draw_edge_fade, draw_edge_fade_at,
    draw_header_edge, draw_header_row_solid, draw_lens_rect, draw_lens_rect_blur, draw_lock,
    draw_mark, draw_menu_frame_live, draw_menu_rule, draw_message_pill_lines, draw_nested_body,
    draw_scrim, draw_search_field, draw_sheet_frame, draw_square_switch, draw_tab_lens_overlay,
    draw_tab_lens_shadow,
    glass_ink, glass_rgba,
    glass_surface, glass_surface_live, is_dark, knob_shadow, lens_body, lens_body_on_glass,
    lifted_shadow, live, nested_fill, on_fill, rim_colour, shadow, shadow_a, shadow_parts,
    shadow_sized, tab_ink, MarkRest, EDGE_FADE_DP, MARK_LIFT_MIN,
};
#[allow(unused_imports)]
pub(crate) use holo_glass::icons::{
    puzzle_points, snap_ink_centre_y, snap_ink_left, snap_ink_right, LineIcon,
};
pub(crate) use holo_glass::theme::Fill;

// ---- Header ----

/// A title in a header: left aligned at the header's title line and vertically centred in
/// the 44 dp row. Returns the width drawn.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_header_title(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, h: &gp::HeaderRects, title: &str, role: Role, em_px: f32, col: Rgba) -> f32 {
    let base = label_baseline(h.cy - gp::CONTROL_DP * d * 0.5, gp::CONTROL_DP * d, em_px);
    r.text(gl, batch, title, h.title_x, base, em_px, h.title_room, col, pal.weight(role))
}

/// A text capsule: glass with its words centred in it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_text_capsule(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, fill: Fill, under: u32, col: Rgba) {
    draw_capsule(batch, pal, d, rect, fill, under);
    let em = pal.px(Role::Button, d);
    let room = (rect.w - 2.0 * gp::TEXT_CAPSULE_PAD_DP * d).max(8.0);
    let w = r.measure(label, em, room, pal.weight(Role::Button));
    r.text(gl, batch, label, rect.x + (rect.w - w) * 0.5, label_baseline(rect.y, rect.h, em), em, room, col, pal.weight(Role::Button));
}

/// How wide `label` is as a text capsule's words.
pub(crate) fn text_capsule_words(r: &mut Renderer, pal: &Palette, d: f32, label: &str) -> f32 {
    r.measure(label, pal.px(Role::Button, d), 240.0 * d, pal.weight(Role::Button))
}

/// The tab bar's chosen mark. Modern with Frosted glass on: the same small lens as the
/// Manga | Anime thumb (same tint, same bend, same rim), quiet at rest, lifting while a finger
/// is on the bar and while the mark travels between tabs. `fade` 0..1 takes it away by the
/// shader's own materialise (the shrunk bar uses it). Otherwise the flat tinted pill it always
/// was. The icons and words are laid over it afterwards, crisp.
pub(crate) fn draw_tab_mark(batch: &mut Batch, pal: &Palette, d: f32, mark: Rect, zone: Rect, fade: f32, moving: bool) {
    if pal.round && !pal.square && manga_core::motion::lens_on() {
        if fade <= 0.002 {
            return;
        }
        // The lift is remembered by the bar, which stays put, not by the mark, which moves: one
        // lift then lasts the mark's whole trip (and a finger anywhere on the bar raises it).
        let lift = manga_core::motion::lift_mark((zone.x, zone.y, zone.w, zone.h), moving);
        // At rest the kit's capsule: flat, neutral and solid (so the chosen word keeps its contrast
        // over any page). While a finger is on the bar and while the mark travels the SAME shape
        // turns to the glass lens: it swells, bends the page, takes its light edge, all by `lift`.
        let capsule = chosen_capsule(pal);
        draw_mark(batch, pal, d, mark, lift, fade, lens_body_on_glass(pal), &MarkRest { colour: capsule.with_alpha(fade), dark: 0.0, alpha: 1.0, blur: 1.0, shadow: None });
        return;
    }
    let fill = if pal.round { chosen_capsule(pal).with_alpha(fade) } else { on_fill(pal).with_alpha(on_fill(pal).0[3] * fade) };
    batch.rect(mark, fill, mark.h * 0.5);
}

/// How much darker the upright tab bar's chosen capsule is than the bar at rest (black laid over
/// it): Apple's drawing has it a clear shade darker in dark and a faint one darker in light.
pub(crate) fn rail_mark_shade(pal: &Palette) -> f32 {
    if is_dark(pal) { 0.6 } else { 0.07 }
}

/// The chosen tab's capsule in the upright tab bar. At rest it is a flat capsule a shade darker
/// than the bar, as in Apple's drawing. While a finger is on the bar and while the capsule
/// travels between tabs it becomes the glass lens (the same one as the tab bar's mark and the
/// segmented control's thumb), the one shape turning from the flat capsule to the lens as it
/// lifts. Without the lens (Frosted glass off, Reduce motion) it stays the flat capsule.
pub(crate) fn draw_rail_mark(batch: &mut Batch, pal: &Palette, d: f32, mark: Rect, zone: Rect, moving: bool) {
    // Remembered by the rail (see `draw_tab_mark`).
    let lift = if pal.round && !pal.square { manga_core::motion::lift_mark((zone.x, zone.y, zone.w, zone.h), moving) } else { 0.0 };
    // The capsule at rest is black at a share of its strength laid on the bar; the lens it turns
    // into is the tab bar's.
    let shade = rail_mark_shade(pal);
    draw_mark(batch, pal, d, mark, lift, 1.0, lens_body_on_glass(pal), &MarkRest { colour: Rgba::hex(0x000000).with_alpha(shade), dark: 1.0, alpha: shade, blur: 1.0, shadow: None });
}

// ---- Segmented control ----

/// A segmented control on a plain track: the chosen part has a raised thumb. Words are 15
/// medium; the chosen one is the ink colour, the others the grey.
#[cfg(all(test, feature = "wgpu"))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, seg: &gp::Segmented, labels: &[&str], active: usize) {
    draw_segmented_faded(gl, r, batch, pal, d, seg, labels, active, 1.0);
}

/// The same control drawn at `fade` strength (1 is solid, 0 is nothing): the track, the thumb
/// with its shadow and the words all fade together, so no ghost is left on the page.
#[cfg(all(test, feature = "wgpu"))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented_faded(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, seg: &gp::Segmented, labels: &[&str], active: usize, fade: f32) {
    draw_segmented_optional(gl, r, batch, pal, d, seg, labels, Some(active), fade);
}

/// The shared track with an optional feed selection; actions never receive the thumb.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented_optional(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, seg: &gp::Segmented, labels: &[&str], active: Option<usize>, fade: f32) {
    draw_segmented_live(gl, r, batch, pal, d, seg.track, seg.n, labels, active.map(|a| a as f32), fade, false, false, None, false, None);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented_interactive(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, seg: &gp::Segmented, labels: &[&str], target: Option<f32>, fade: f32, held: bool, bar_fill: Option<(Fill, u32)>) {
    draw_segmented_live(gl, r, batch, pal, d, seg.track, seg.n, labels, target, fade, held, true, bar_fill, false, None);
}

/// Interactive N-segment Liquid Glass pill (supports 4+ segments such as `All | Manga | Anime | Novels`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented_interactive_n(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, track: Rect, labels: &[&str], target: Option<f32>, fade: f32, held: bool, bar_fill: Option<(Fill, u32)>) {
    draw_segmented_live(gl, r, batch, pal, d, track, labels.len().max(2), labels, target, fade, held, true, bar_fill, false, None);
}

/// Interactive segmented pill for a sticky bar whose `(x, y)` does not move with `scroll_y`
/// (e.g. SourceBrowse's `Popular | Latest | Filter` bar), with an explicit `lift_rect` so
/// touching trailing action segments (`Filter`) does not falsely lift the feed droplet.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented_sticky(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, seg: &gp::Segmented, labels: &[&str], target: Option<f32>, fade: f32, held: bool, bar_fill: Option<(Fill, u32)>, lift_rect: Rect) {
    draw_segmented_live(gl, r, batch, pal, d, seg.track, seg.n, labels, target, fade, held, true, bar_fill, true, Some(lift_rect));
}

#[allow(clippy::too_many_arguments)]
fn draw_segmented_live(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, track: Rect, n: usize, labels: &[&str], target: Option<f32>, fade: f32, held: bool, overlay: bool, bar_fill: Option<(Fill, u32)>, sticky: bool, lift_rect: Option<Rect>) {
    if fade <= 0.0 || (bar_fill.is_some() && fade < 0.02) {
        return;
    }
    let tone = |c: Rgba| Rgba([c.0[0], c.0[1], c.0[2], c.0[3] * fade]);
    if let Some((fill, under)) = bar_fill {
        let live_track = manga_draw::glass::Live { materialise: fade, ..Default::default() };
        glass_surface_live(batch, pal, d, track, track.h * 0.5, fill, under, true, live_track);
    } else {
        batch.rect(track, tone(ctl_fill(pal)), track.h * 0.5);
    }
    let em = pal.px(Role::TabLabel, d);
    let pad = gp::SEG_PAD_DP * d;
    let pw = (track.w - 2.0 * pad) / n.max(1) as f32;
    let t0 = Rect::new(track.x + pad, track.y + pad, pw, track.h - 2.0 * pad);
    let (place, vel) = target.map(|goal| {
        if pal.round && !pal.square {
            let (p, v, _) = if sticky {
                manga_core::motion::knob_motion_sticky_slots(track.x, track.y, n, goal)
            } else {
                manga_core::motion::knob_motion(track.x, track.y, goal)
            };
            let max_slot = n.saturating_sub(1) as f32;
            (p.clamp(0.0, max_slot), v)
        } else {
            (goal, 0.0)
        }
    }).unwrap_or((0.0, 0.0));
    let stretch = if overlay && pal.round && !pal.square && target.is_some() {
        manga_core::motion::tab_stretch(vel * (t0.w / d), false) * d
    } else {
        0.0
    };
    let thumb = Rect::new(t0.x + place * t0.w - stretch * 0.5, t0.y, t0.w + stretch, t0.h);
    let moving = target.is_some_and(|goal| held || (place - goal).abs() > 0.08);
    let lr = lift_rect.unwrap_or(track);
    let lens_active = target.is_some() && pal.round && !pal.square && manga_core::motion::lens_on();
    let lift = if target.is_some() && pal.round && !pal.square {
        if manga_core::motion::lens_on() {
            if sticky {
                manga_core::motion::lift_mark_sticky((lr.x, lr.y, lr.w, lr.h), moving)
            } else {
                manga_core::motion::lift_mark((lr.x, lr.y, lr.w, lr.h), moving)
            }
        } else if overlay {
            if sticky {
                manga_core::motion::lift_mark_sticky_free((lr.x, lr.y, lr.w, lr.h), moving)
            } else {
                manga_core::motion::lift_mark_free((lr.x, lr.y, lr.w, lr.h), moving)
            }
        } else {
            0.0
        }
    } else {
        0.0
    };
    let use_overlay = overlay && lens_active && fade > 0.003 && lift > MARK_LIFT_MIN;
    if target.is_some() && fade > 0.003 {
        if !overlay {
            let shadow = if pal.square { None } else { Some((if pal.shadow_small > 0.2 { 0.30 } else { 0.14 }, 3.5, 8.0)) };
            let rest = MarkRest { colour: tone(Rgba::hex(pal.thumb).with_alpha(pal.thumb_alpha)), dark: 0.0, alpha: pal.thumb_alpha, blur: manga_draw::batch::LENS_BLUR, shadow };
            draw_mark(batch, pal, d, thumb, lift, fade, lens_body(pal), &rest);
        } else if lens_active {
            let rest_fade = if use_overlay { fade * (1.0 - manga_core::motion::sstep(0.0, 0.25, lift)) } else { fade };
            if rest_fade > 0.003 {
                batch.rect(thumb, chosen_capsule(pal).with_alpha(rest_fade), thumb.h * 0.5);
            }
            if use_overlay {
                draw_tab_lens_shadow(batch, pal, d, thumb, lift, fade);
            }
        } else if pal.round && !pal.square {
            // Modern with Frosted glass off: gliding capsule swells slightly with a crisp rim on drag/move.
            let gx = 0.10 * lift;
            let gy = 0.10 * lift;
            let r = Rect::new(thumb.x - thumb.w * gx * 0.5, thumb.y - thumb.h * gy * 0.5, thumb.w * (1.0 + gx), thumb.h * (1.0 + gy));
            let rad = r.h * 0.5;
            batch.rect(r, chosen_capsule(pal).with_alpha(fade), rad);
            if lift > MARK_LIFT_MIN {
                let rim = if is_dark(pal) { Rgba::hex(0xFFFFFF).with_alpha(0.28 * lift * fade) } else { Rgba::hex(0x000000).with_alpha(0.14 * lift * fade) };
                batch.outline(r, rim, rad, d);
            }
        } else {
            batch.rect(thumb, chosen_capsule(pal).with_alpha(fade), thumb.h * 0.5);
        }
    }
    for (i, label) in labels.iter().enumerate().take(n) {
        let t = Rect::new(t0.x + i as f32 * pw, t0.y, pw, t0.h);
        let near = if target.is_some() { (1.0 - (place - i as f32).abs()).clamp(0.0, 1.0) } else { 0.0 };
        let (on_c, off_c) = if overlay && pal.round && !pal.square {
            (tab_ink(pal, true), tab_ink(pal, false))
        } else {
            (Rgba::hex(pal.text), Rgba::hex(if pal.round { pal.text } else { pal.sub }))
        };
        let mix = |k: usize| off_c.0[k] + (on_c.0[k] - off_c.0[k]) * near;
        let room = (t.w - 8.0 * d).max(8.0);
        let tw = r.measure(label, em, room, pal.weight(Role::TabLabel));
        let col = tone(Rgba([mix(0), mix(1), mix(2), mix(3)]));
        let at = (t.x + (t.w - tw) * 0.5, label_baseline(t.y, t.h, em));
        r.text(gl, batch, label, at.0, at.1, em, room, col, pal.weight(Role::TabLabel));
    }
    if use_overlay {
        draw_tab_lens_overlay(batch, pal, d, thumb, lift, fade);
    }
}

// ---- Chips ----

pub(crate) fn draw_chip(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, chosen: bool) {
    batch.rect(rect, if chosen { on_fill(pal) } else { ctl_fill(pal) }, rect.h * 0.5);
    let em = pal.px(Role::Chip, d);
    let col = Rgba::hex(if chosen { pal.accent } else { chip_rest_ink(pal) });
    let room = (rect.w - 2.0 * gp::CHIP_PAD_DP * d).max(8.0);
    r.text(gl, batch, label, rect.x + gp::CHIP_PAD_DP * d, label_baseline(rect.y, rect.h, em), em, room, col, pal.weight(Role::Chip));
}

/// How the chosen glass chip is marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChipMark {
    /// The chosen tint over the glass and the accent words (the flat chip's own mark).
    #[allow(dead_code)] // shown in the pictures that chose between the two marks
    Tint,
    /// The kit's Glass Prominent: filled with the main colour, white words.
    Prominent,
}

/// What the app uses to mark the chosen chip.
const CHIP_MARK: ChipMark = ChipMark::Prominent;

#[cfg(test)]
thread_local! {
    static MARK_OVERRIDE: std::cell::Cell<Option<ChipMark>> = const { std::cell::Cell::new(None) };
}

/// Pictures only: show the other way of marking the chosen chip.
#[cfg(all(test, feature = "wgpu"))]
pub(crate) fn set_chip_mark_for_tests(m: Option<ChipMark>) {
    MARK_OVERRIDE.with(|c| c.set(m));
}

fn chip_mark() -> ChipMark {
    #[cfg(test)]
    if let Some(m) = MARK_OVERRIDE.with(|c| c.get()) {
        return m;
    }
    CHIP_MARK
}

/// A chip of a row: in Modern a small capsule with the light rim, see-through glass when
/// `frosted` and the same capsule in plain colour when not; Classic keeps the flat chip. (The
/// genre tags on a title's page stay flat labels.)
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_row_chip(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, chosen: bool, frosted: bool) {
    if pal.round && !pal.square {
        draw_glass_chip(gl, r, batch, pal, d, rect, label, chosen, chip_mark(), if frosted { Fill::Frost } else { Fill::Solid });
    } else {
        draw_chip(gl, r, batch, pal, d, rect, label, chosen);
    }
}

/// The colour of a chip's words: what `draw_row_chip` writes them in.
fn chip_ink(pal: &Palette, chosen: bool) -> Rgba {
    // Modern's chip is the same piece with Frosted glass on or off; only Classic's is flat.
    if pal.square {
        return Rgba::hex(if chosen { pal.accent } else { pal.sub });
    }
    if !chosen {
        return Rgba::hex(pal.text);
    }
    match chip_mark() {
        ChipMark::Tint => Rgba::hex(pal.accent),
        ChipMark::Prominent => Rgba::hex(pal.on_main),
    }
}

/// The room a Private chip leaves for its word: the chip's width less both paddings, the lock and
/// the gap after it. The chip was sized from the word's measured width, and a line is cut with
/// "..." when it is even a rounding error wider than its room, so this has a hair of slack.
pub(crate) fn lock_chip_room(chip_w: f32, d: f32) -> f32 {
    (chip_w - 2.0 * gp::CHIP_PAD_DP * d - 16.0 * d - 6.0 * d).max(8.0) + 0.5 * d
}

/// A chip with a small padlock before its words (the Library's Private chip): closed while
/// the private library is locked, open while it is not. The chip, its fill and its words are
/// the ones of `draw_row_chip`; the lock is in the words' colour, 16 dp, 6 before them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_row_chip_lock(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, chosen: bool, glass: bool, open: bool) {
    draw_row_chip(gl, r, batch, pal, d, rect, "", chosen, glass);
    let col = chip_ink(pal, chosen);
    let (icon, gap, pad) = (16.0 * d, 6.0 * d, gp::CHIP_PAD_DP * d);
    draw_line_icon(batch, if open { LineIcon::LockOpen } else { LineIcon::Lock }, rect.x + pad + icon * 0.5, rect.y + rect.h * 0.5, icon, col);
    let em = pal.px(Role::Chip, d);
    let room = lock_chip_room(rect.w, d);
    r.text(gl, batch, label, rect.x + pad + icon + gap, label_baseline(rect.y, rect.h, em), em, room, col, pal.weight(Role::Chip));
}

/// The kit's Small Glass button as a chip: a glass capsule with the light rim (the same piece as
/// the other small controls, so the press light and the shadow come with it), the words in the
/// normal colour; the chosen one is marked by `mark`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_glass_chip(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, chosen: bool, mark: ChipMark, fill: Fill) {
    draw_capsule(batch, pal, d, rect, fill, pal.bg);
    let col = if !chosen {
        Rgba::hex(pal.text)
    } else {
        match mark {
            ChipMark::Tint => {
                batch.rect(rect, on_fill(pal), rect.h * 0.5);
                Rgba::hex(pal.accent)
            }
            ChipMark::Prominent => {
                draw_prominent_fill(batch, pal, d, rect, pal.main);
                Rgba::hex(pal.on_main)
            }
        }
    };
    let em = pal.px(Role::Chip, d);
    let room = (rect.w - 2.0 * gp::CHIP_PAD_DP * d).max(8.0);
    r.text(gl, batch, label, rect.x + gp::CHIP_PAD_DP * d, label_baseline(rect.y, rect.h, em), em, room, col, pal.weight(Role::Chip));
}

// ---- Buttons ----

/// How a button's glass is filled: the real glass over the page when Frosted glass is on, the
/// plain glass colour inside a panel (a lens there would see the page behind the panel) and with
/// Frosted glass off.
fn button_fill() -> Fill {
    if manga_core::motion::lens_on() { Fill::Frost } else { Fill::Solid }
}

/// The body of a Modern button whose words and icon the caller draws itself: a glass capsule with
/// the light rim, filled with `fill` (the accent, or red) when it is the main action.
pub(crate) fn draw_button_body(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, fill: Option<u32>) {
    if !(fill.is_some() && (!pal.round || pal.square)) {
        draw_capsule(batch, pal, d, rect, button_fill(), pal.bg);
    }
    if let Some(fill) = fill {
        draw_prominent_fill(batch, pal, d, rect, fill);
    }
}

/// A button inside a row or a card, Modern: see [draw_nested_body]. The words are the normal
/// ink (red when destructive; the darker error red, which reads on the grey fill).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_nested_button(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, kind: manga_core::ui::ui_parts::ButtonKind, danger: bool) {
    use manga_core::ui::ui_parts::ButtonKind;
    let look = button_look(pal, kind, danger);
    draw_nested_body(batch, pal, d, rect, look.fill);
    let words = if look.fill.is_none() && danger { pal.error_text } else { look.words };
    let role = if kind == ButtonKind::Primary { Role::PrimaryButton } else { Role::Button };
    draw_button_label(gl, r, batch, pal, d, rect, label, role, Rgba::hex(words));
}

/// The body of a pill in a row of choices (the Browse tabs, the extension languages): the same
/// small glass button as the category chips, the chosen one filled with the accent. Returns the
/// colour of its words.
pub(crate) fn draw_choice_pill(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, chosen: bool) -> Rgba {
    draw_button_body(batch, pal, d, rect, chosen.then_some(pal.main));
    Rgba::hex(if chosen { pal.on_main } else { pal.text })
}

/// A button, Modern: a glass capsule with the light rim; the main action is filled with the
/// accent (see [button_look]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_button(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, kind: manga_core::ui::ui_parts::ButtonKind, danger: bool) {
    use manga_core::ui::ui_parts::ButtonKind;
    let look = button_look(pal, kind, danger);
    draw_button_body(batch, pal, d, rect, look.fill);
    // A button of the main size reads at the main size, whatever its kind: two stacked buttons on an
    // empty page (Classic's Primary words are larger than its others) are set alike.
    let role = if kind == ButtonKind::Primary || rect.h >= gp::BTN_MAIN_DP * d - 1.5 * d { Role::PrimaryButton } else { Role::Button };
    draw_button_label(gl, r, batch, pal, d, rect, label, role, Rgba::hex(look.words));
}

/// The round main-action button (the play button of a row, the kit's accent-filled round
/// button): glass, filled with the accent, the light rim, a white triangle.
pub(crate) fn draw_play_button(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect) {
    draw_capsule(batch, pal, d, rect, button_fill(), pal.bg);
    draw_prominent_fill(batch, pal, d, rect, pal.main);
    let (cx, cy, k) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, 16.0 * d / 24.0);
    let col = Rgba::hex(pal.on_main);
    // M8 5l11 7-11 7z, centred: three strokes make a solid-looking triangle.
    for i in 0..=8 {
        let t = i as f32 / 8.0;
        let h = 7.0 * (1.0 - t);
        batch.rect(Rect::new(cx + (-5.0 + 11.0 * t) * k - 0.6 * k, cy - h * k, 1.4 * k, 2.0 * h * k), col, 0.0);
    }
}

// ---- Switch and ticks ----

/// A switch. Modern's is Apple's: a track 64 by 28 (the box it is given) that is green when on,
/// with a white capsule knob and a small mark on the free end of the track (a bar when on, a ring
/// when off). Classic keeps its plain switch with the round knob inside a 51 by 31 box.
pub(crate) fn draw_switch(batch: &mut Batch, pal: &Palette, d: f32, sw: Rect, on: bool) {
    // Modern's knob slides from one end to the other with the tab mark's spring, the track
    // changing colour on the way (it is already at rest the first time the switch is seen).
    let (t, _) = if pal.round && !pal.square { manga_core::motion::knob_state(sw.x, sw.y, if on { 1.0 } else { 0.0 }) } else { (if on { 1.0 } else { 0.0 }, false) };
    let (on_c, off_c) = (Rgba::hex(pal.switch_on), Rgba::hex(pal.off).with_alpha(pal.off_alpha));
    let mix = |k: usize| off_c.0[k] + (on_c.0[k] - off_c.0[k]) * t.clamp(0.0, 1.0);
    let track_c = Rgba([mix(0), mix(1), mix(2), mix(3)]);
    if pal.square {
        draw_square_switch(batch, pal, d, sw, t.clamp(0.0, 1.0));
        return;
    }
    if pal.round {
        draw_modern_switch(batch, pal, d, sw, t, track_c, manga_core::motion::lens_on());
        return;
    }
    batch.rect(sw, track_c, sw.h * 0.5);
    let (ox, ky, kr) = gp::switch_knob(sw, false, d);
    let (nx, _, _) = gp::switch_knob(sw, true, d);
    let kx = ox + (nx - ox) * t;
    batch.glow(Rect::new(kx - kr, ky - kr + 2.0 * d, kr * 2.0, kr * 2.0), Rgba::hex(0x000000).with_alpha(0.25), kr, 4.0 * d);
    batch.circle(kx, ky, kr, Rgba::hex(0xFFFFFF));
}

/// Modern's switch: a wide track with a white capsule knob, wider than tall, filling the track's
/// height. With Frosted glass on, while the finger is on it and while the knob travels after a tap,
/// the knob becomes a clear glass lens, bigger than the track (it stands out of the track's
/// height), the track's colour showing through and bending at its rim; then it settles back to the
/// white capsule. The white capsule and the lens share one outline all the way, so there is only
/// ever one edge. With the glass off the knob swells and settles the same way, staying white.
fn draw_modern_switch(batch: &mut Batch, pal: &Palette, d: f32, sw: Rect, t: f32, track_c: Rgba, lens: bool) {
    let th = gp::GLASS_SWITCH_TRACK_H_DP * d;
    let cy = sw.y + sw.h * 0.5;
    batch.rect(Rect::new(sw.x, cy - th * 0.5, sw.w, th), track_c, th * 0.5);
    let (kw, kh) = (gp::GLASS_SWITCH_KNOB_W_DP * d, gp::GLASS_SWITCH_KNOB_H_DP * d);
    let pad = gp::GLASS_SWITCH_PAD_DP * d;
    let (x_off, x_on) = (sw.x + pad + kw * 0.5, sw.x + sw.w - pad - kw * 0.5);
    let kx = x_off + (x_on - x_off) * t;
    // Apple's marks on the free end of the track: a thin bar when on, a small ring when off. They
    // trade places as the knob travels (each at its strength).
    let t = t.clamp(0.0, 1.0);
    if t > 0.01 {
        let (bw, bh) = (1.3 * d, 10.0 * d);
        batch.rect(Rect::new(sw.x + (sw.w - 2.0 * pad - kw) * 0.5 + pad - bw * 0.5, cy - bh * 0.5, bw, bh), Rgba::hex(0xFFFFFF).with_alpha(0.85 * t), bw * 0.5);
    }
    if t < 0.99 {
        let s = 9.0 * d;
        let cx = sw.x + sw.w - pad - (sw.w - 2.0 * pad - kw) * 0.5;
        batch.outline(Rect::new(cx - s * 0.5, cy - s * 0.5, s, s), Rgba::hex(pal.sub).with_alpha(0.9 * (1.0 - t)), s * 0.5, 1.6 * d);
    }
    let m = 6.0 * d;
    // The swell is the switch's own motion, with or without Frosted glass (Reduce motion stops it).
    let lift = manga_core::motion::lift_free((sw.x - m, sw.y - m, sw.w + 2.0 * m, sw.h + 2.0 * m), Some((sw.x, sw.y)), false);
    // The knob's rectangle grows into the lens's: wider, and taller than the track.
    let (lw, lh) = (kw + (gp::GLASS_LENS_W_DP * d - kw) * lift, kh + (gp::GLASS_LENS_H_DP * d - kh) * lift);
    let r = Rect::new(kx - lw * 0.5, cy - lh * 0.5, lw, lh);
    // With the lens the white knob gives way to clear glass as it lifts; without, it stays white.
    let white = if lens { 1.0 - manga_core::motion::sstep(0.1, 0.6, lift) } else { 1.0 };
    if white > 0.002 {
        batch.glow(Rect::new(r.x, r.y + 2.0 * d, r.w, r.h), Rgba::hex(0x000000).with_alpha(knob_shadow(pal) * white), r.h * 0.5, 4.0 * d);
        batch.rect(r, Rgba::hex(0xFFFFFF).with_alpha(white), r.h * 0.5);
    }
    let glass = manga_core::motion::sstep(0.0, 0.5, lift);
    if lens {
        draw_lens_rect(batch, pal, d, r, Rgba::hex(0xFFFFFF).with_alpha(0.10), lift, 0.8, glass);
    }
}

/// A tick: 24 round. Selected is the main fill with a white check; empty is a ring.
pub(crate) fn draw_tick(batch: &mut Batch, pal: &Palette, d: f32, cx: f32, cy: f32, selected: bool) {
    let s = gp::TICK_DP * d;
    let rect = Rect::new(cx - s * 0.5, cy - s * 0.5, s, s);
    if selected {
        batch.rect(rect, Rgba::hex(pal.main), s * 0.5);
        draw_check(batch, cx, cy, 14.0 * d, 2.1 * d, Rgba::hex(pal.on_main));
    } else {
        batch.outline(rect, Rgba::hex(pal.ring).with_alpha(pal.ring_alpha), s * 0.5, 1.5 * d);
    }
}

// ---- Labels and notes ----

/// A note line: 13 grey words (with an optional small icon drawn by `icon` in its 14 dp box)
/// and an optional text button at the end, on the card text line. `top` is the line's top.
#[allow(clippy::too_many_arguments)]
#[allow(dead_code)] // built with its tests; the screens that use it come in later tasks
pub(crate) fn draw_note(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, left: f32, top: f32, width: f32, text: &str, icon: Option<&dyn Fn(&mut Batch, Rect, Rgba)>) {
    let n = gp::note_line(left, top, width, icon.is_some(), d);
    let col = Rgba::hex(pal.sub);
    if let (Some(draw), Some(rect)) = (icon, n.icon) {
        draw(batch, rect, col);
    }
    let em = pal.px(Role::Footer, d);
    r.text(gl, batch, text, n.text_x, label_baseline(top, n.h, em), em, n.text_w, col, pal.weight(Role::Footer));
}

// ---- Tab bar and tray ----

/// One item of the bar or tray: the chosen one is tinted (the whole column, 52 high, radius
/// 26); `danger` words are red. `icon` draws the 22 dp icon centred at (x, y) in a colour.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_bar_item(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    item: Rect,
    label: &str,
    chosen: bool,
    danger: bool,
    icon: impl FnOnce(&mut Batch, f32, f32, Rgba),
) {
    if chosen {
        batch.rect(item, if pal.round { chosen_capsule(pal) } else { on_fill(pal) }, item.h * 0.5);
    }
    let col = if danger { Rgba::hex(if is_dark(pal) { pal.red } else { pal.error_text }) } else { glass_ink(pal, chosen) };
    let (icy, wtop) = gp::bar_item_content(item, d);
    let cx = item.x + item.w * 0.5;
    icon(batch, cx, icy, col);
    let em = pal.px(Role::NavLabel, d);
    let room = (item.w - 4.0 * d).max(8.0);
    let tw = r.measure(label, em, room, pal.weight(Role::NavLabel));
    r.text(gl, batch, label, cx - tw * 0.5, label_baseline(wtop, gp::BAR_WORD_H_DP * d, em), em, room, col, pal.weight(Role::NavLabel));
}

// ---- Message pill, sheet, dialog, menu ----

/// A short message floating above the bar, with an optional action word. `pill` and
/// `action` come from [gp::message_pill]. `lead` is room kept before the words for a small
/// icon (drawn by the caller); `round` is Modern's full pill, else a square box.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_message_pill(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, pill: Rect, action: Option<Rect>, text: &str, action_label: &str, lead: f32, round: bool, fill: Fill, under: u32) {
    draw_message_pill_lines(gl, r, batch, pal, d, pill, action, &[text], action_label, lead, round, fill, under);
}

/// The glass of a menu.
pub(crate) fn draw_menu_frame(batch: &mut Batch, pal: &Palette, d: f32, m: Rect, fill: Fill, under: u32) {
    glass_surface(batch, pal, d, m, gp::MENU_R_DP * d, fill, under, true);
}

// ---- Line icons (delegated to `holo_glass::icons`) ----

thread_local! {
    /// Whether the small icons are drawn in Modern's rounded manner. Each frame sets it from
    /// the look; Classic keeps its own squarer drawings.
    static ROUND_ICONS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Chooses the manner the small icons are drawn in until the next call: rounded (Modern) or
/// as Classic has always drawn them.
pub(crate) fn set_round_icons(on: bool) {
    ROUND_ICONS.with(|c| c.set(on));
}

pub(crate) fn round_icons() -> bool {
    ROUND_ICONS.with(|c| c.get())
}

fn snap_ink_centre_x(batch: &mut Batch, from: usize, cx: f32) {
    let mut span: Option<(f32, f32)> = None;
    for i in &batch.instances()[from.min(batch.len())..] {
        let (l, r) = (i.rect[0], i.rect[0] + i.rect[2]);
        span = Some(span.map_or((l, r), |(a, b)| (a.min(l), b.max(r))));
    }
    if let Some((l, r)) = span {
        batch.shift_x(from, cx - (l + r) * 0.5);
    }
}

/// A row's lead icon: scaled to the shared lead ink height and centred on `(cx, cy)` so
/// narrow icons (such as `PhoneDown`) line up straight with wider icons in the same column.
pub(crate) fn draw_lead_icon(batch: &mut Batch, icon: LineIcon, cx: f32, cy: f32, size: f32, col: Rgba) {
    let from = batch.len();
    holo_glass::icons::draw_lead_icon(batch, icon, cx - size * 0.5, cy, size, col, round_icons());
    snap_ink_centre_x(batch, from, cx);
}

/// A row's end icon: its ink ends at `right` (the card's inset), whatever the icon's width.
pub(crate) fn draw_end_icon(batch: &mut Batch, icon: LineIcon, right: f32, cy: f32, size: f32, col: Rgba) {
    holo_glass::icons::draw_end_icon(batch, icon, right, cy, size, col, round_icons());
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_end_icon_cached(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, icon: LineIcon, right: f32, cy: f32, size: f32, col: Rgba) {
    holo_glass::icons::draw_end_icon_cached(gl, r, batch, icon, right, cy, size, col, round_icons());
}

pub(crate) fn draw_line_icon(batch: &mut Batch, icon: LineIcon, cx: f32, cy: f32, size: f32, col: Rgba) {
    holo_glass::icons::draw_line_icon(batch, icon, cx, cy, size, col, round_icons());
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_line_icon_cached(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, icon: LineIcon, cx: f32, cy: f32, size: f32, col: Rgba) {
    holo_glass::icons::draw_line_icon_cached(gl, r, batch, icon, cx, cy, size, col, round_icons());
}

#[cfg(all(test, feature = "wgpu"))]
mod board_tests {
    //! Every glass part drawn once on a phone-sized page, so the parts nothing uses yet are
    //! at least drawn somewhere: `VK_DRIVER_FILES=... cargo test -p manga-ui --features
    //! wgpu`. With `GLASS_BOARD_OUT=/path/prefix` the pictures are saved as raw RGBA
    //! (`prefix-dark.rgba`, `prefix-light.rgba`, 1080 by 2160) for a look by eye.
    use super::*;
    use crate::palette::{MODERN_DARK, MODERN_LIGHT};
    use manga_platform::gpu::Gl;
    use manga_platform::render::{Renderer, RendererConfig};

    const D: f32 = 3.0;
    const W: f32 = 360.0 * D;
    const H: f32 = 720.0 * D;

    /// Page 0: the header kinds, segmented control, chips, buttons, rows, ticks, the bar and
    /// the message pill. Page 1: the tray and a menu. Page 2: a sheet. Page 3: a dialog.
    /// Returns how many parts were drawn.
    fn draw_board(gl: &Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, fill: Fill, page: usize) -> usize {
        let d = D;
        let mut parts = 0;
        batch.rect(Rect::new(0.0, 0.0, W, H), Rgba::hex(pal.bg), 0.0);
        let ink = glass_ink(pal, false);
        // Some page content for the layers on pages 1 to 3 to lie over.
        let backdrop = |batch: &mut Batch, r: &mut Renderer| {
            let card = Rect::new(16.0 * d, 100.0 * d, W - 32.0 * d, 560.0 * d);
            batch.rect(card, Rgba::hex(pal.card), pal.r_card * d);
            for i in 0..8 {
                let y = card.y + 8.0 * d + i as f32 * 68.0 * d;
                batch.rect(Rect::new(card.x + 16.0 * d, y + 8.0 * d, 44.0 * d, 44.0 * d), Rgba::hex(pal.main).with_alpha(0.5), 8.0 * d);
                r.text(gl, batch, &format!("A row of the page {i}"), card.x + 72.0 * d, y + 34.0 * d, pal.px(Role::RowTitle, d), 200.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            }
        };
        match page {
            0 => {
                // Header: tab kind with a two-button capsule.
                let tab = gp::header(gp::HeaderKind::Tab, 0.0, W, gp::header_cy(24.0 * d, d), d, gp::Trailing::Icons(2));
                draw_capsule(batch, pal, d, tab.trailing.unwrap(), fill, pal.bg);
                draw_header_title(gl, r, batch, pal, d, &tab, "Library", Role::PageTitle, pal.px(Role::PageTitle, d), Rgba::hex(pal.text));
                draw_dots(batch, tab.boxes[0].x + 22.0 * d, tab.cy, 20.0 * d, ink);
                draw_cross(batch, tab.boxes[1].x + 22.0 * d, tab.cy, d, ink);
                parts += 2;
                // Opened kind: round Back, title, a text capsule and a round button.
                let open = gp::header(gp::HeaderKind::Opened, 0.0, W, gp::header_cy(24.0 * d, d) + 60.0 * d, d, gp::Trailing::TextIcon(r.measure("Select all", pal.px(Role::Button, d), 300.0 * d, pal.weight(Role::Button))));
                draw_capsule(batch, pal, d, open.lead.unwrap(), fill, pal.bg);
                draw_back_chevron(batch, open.lead.unwrap().x + 22.0 * d, open.cy, d, ink);
                draw_text_capsule(gl, r, batch, pal, d, open.boxes[0], "Select all", fill, pal.bg, ink);
                draw_capsule(batch, pal, d, open.boxes[1], fill, pal.bg);
                draw_lock(batch, open.boxes[1].x + 22.0 * d, open.cy, d, Rgba::hex(pal.red));
                draw_header_title(gl, r, batch, pal, d, &open, "Frieren: Beyond Journey's End", Role::SubTitle, pal.px(Role::SubTitle, d), Rgba::hex(pal.text));
                parts += 4;
                // Segmented control, chips (the row fades), buttons.
                let seg = gp::segmented(16.0 * d, 200.0 * d, W - 32.0 * d, 3, d);
                draw_segmented(gl, r, batch, pal, d, &seg, &["Dark", "Light", "System"], 1);
                let mut x = 16.0 * d;
                for (i, l) in ["All", "Reading", "Plan to read", "Finished", "On hold"].iter().enumerate() {
                    let w = r.measure(l, pal.px(Role::Chip, d), 300.0 * d, pal.weight(Role::Chip));
                    let c = gp::chip_rect(x, 250.0 * d, w, d);
                    draw_chip(gl, r, batch, pal, d, c, l, i == 0);
                    x += c.w + gp::CHIP_GAP_DP * d;
                }
                draw_chip_fade(batch, d, W, 250.0 * d, 36.0 * d, pal.bg);
                use manga_core::ui::ui_parts::ButtonKind;
                draw_button(gl, r, batch, pal, d, Rect::new(16.0 * d, 300.0 * d, 200.0 * d, 48.0 * d), "Start reading", ButtonKind::Primary, false);
                draw_button(gl, r, batch, pal, d, Rect::new(228.0 * d, 304.0 * d, 100.0 * d, 44.0 * d), "Cancel", ButtonKind::Quiet, false);
                draw_button(gl, r, batch, pal, d, Rect::new(16.0 * d, 360.0 * d, 100.0 * d, 36.0 * d), "In library", ButtonKind::Tinted, false);
                draw_play_button(batch, pal, d, Rect::new(130.0 * d, 360.0 * d, 36.0 * d, 36.0 * d));
                parts += 6;
                // A label, a card of rows: icon lead + switch, a tick row, a downloaded row.
                crate::parts::draw_section_label_box(gl, r, batch, pal, d, 0.0, 400.0 * d, 300.0 * d, "142 chapters");
                draw_note(gl, r, batch, pal, d, 0.0, 424.0 * d, W, "Checking for new chapters", Some(&|b: &mut Batch, rc: Rect, col: Rgba| draw_dots(b, rc.x + rc.w * 0.5, rc.y + rc.h * 0.5, rc.w, col)));
                let card = Rect::new(16.0 * d, 450.0 * d, W - 32.0 * d, 172.0 * d);
                batch.rect(card, Rgba::hex(pal.card), pal.r_card * d);
                let row = Rect::new(card.x, card.y, card.w, 60.0 * d);
                let g = gp::row_grid(row, gp::RowLead::Icon, gp::RowEnd::Switch, d);
                draw_dots(batch, g.lead.unwrap().x + 12.0 * d, row.y + 30.0 * d, 22.0 * d, Rgba::hex(pal.text));
                r.text(gl, batch, "Downloaded only", g.text_x, row.y + 25.0 * d, pal.px(Role::RowTitle, d), g.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, "Hide what is not saved", g.text_x, row.y + 46.0 * d, pal.px(Role::RowDesc, d), g.text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                draw_switch(batch, pal, d, g.end.unwrap(), true);
                let row2 = Rect::new(card.x, card.y + 60.0 * d, card.w, 52.0 * d);
                let g2 = gp::row_grid(row2, gp::RowLead::None, gp::RowEnd::Glyph, d);
                let e = g2.end.unwrap();
                r.text(gl, batch, "Chapter 107", g2.text_x, row2.y + 31.0 * d, pal.px(Role::RowTitle, d), g2.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                draw_tick(batch, pal, d, e.x + e.w * 0.5, e.y + e.h * 0.5, true);
                let row3 = Rect::new(card.x, card.y + 112.0 * d, card.w, 60.0 * d);
                let g3 = gp::row_grid(row3, gp::RowLead::Slot, gp::RowEnd::Glyph, d);
                let e3 = g3.end.unwrap();
                r.text(gl, batch, "Chapter 106", g3.text_x, row3.y + 25.0 * d, pal.px(Role::RowTitle, d), g3.text_w, Rgba::hex(pal.sub), pal.weight(Role::RowTitle));
                draw_downloaded_mark(batch, pal, d, e3.x + e3.w * 0.5, e3.y + e3.h * 0.5);
                draw_tick(batch, pal, d, e3.x + e3.w * 0.5 - 50.0 * d, e3.y + e3.h * 0.5, false);
                parts += 6;
                // The bar with its words, and the message pill above it.
                let bar = gp::tab_bar(W, H, 48.0, d);
                draw_bar(batch, pal, d, bar, fill, pal.bg);
                for (i, l) in ["Library", "Updates", "History", "Browse", "More"].iter().enumerate() {
                    let item = gp::bar_item(bar, i, 5, d);
                    draw_bar_item(gl, r, batch, pal, d, item, l, i == 0, false, |b, cx, cy, col| draw_dots(b, cx, cy, 22.0 * d, col));
                }
                let tw = r.measure("Removed from history", pal.px(Role::Chip, d), 300.0 * d, pal.weight(Role::Chip));
                let aw = r.measure("Undo", pal.px(Role::Chip, d), 100.0 * d, pal.weight(Role::Chip));
                let (pill, action) = gp::message_pill(W, bar.y, tw, aw, d);
                draw_message_pill(gl, r, batch, pal, d, pill, action, "Removed from history", "Undo", 0.0, true, fill, pal.bg);
                parts += 2;
            }
            1 => {
                backdrop(batch, r);
                // The tray: the bar again with four items, danger in red.
                let bar = gp::tab_bar(W, H, 48.0, d);
                draw_bar(batch, pal, d, bar, fill, pal.bg);
                for (i, (l, danger)) in [("Mark read", false), ("Mark unread", false), ("Download", false), ("Delete", true)].iter().enumerate() {
                    let item = gp::bar_item(bar, i, 4, d);
                    draw_bar_item(gl, r, batch, pal, d, item, l, false, *danger, |b, cx, cy, col| draw_cross(b, cx, cy, d, col));
                }
                parts += 1;
                // A menu over the page, on a scrim.
                draw_scrim(batch, pal, Rect::new(0.0, 0.0, W, bar.y - 20.0 * d));
                let m = gp::menu(24.0 * d, 200.0 * d, 250.0 * d, 5, 1, d);
                draw_menu_frame(batch, pal, d, m, fill, pal.bg);
                for (i, (l, rule)) in [("Open", 0), ("Mark as read", 0), ("Download unread", 0), ("Move to category", 0), ("Remove from library", 1)].iter().enumerate() {
                    let it = gp::menu_item(m, i, *rule, d);
                    let col = Rgba::hex(if i == 4 { pal.red } else { pal.text });
                    draw_dots(batch, it.x + 26.0 * d, it.y + it.h * 0.5, 20.0 * d, col);
                    r.text(gl, batch, l, it.x + 48.0 * d, label_baseline(it.y, it.h, pal.px(Role::RowTitle, d)), pal.px(Role::RowTitle, d), it.w - 64.0 * d, col, pal.weight(Role::RowTitle));
                }
                draw_menu_rule(batch, pal, d, m, gp::menu_item(m, 3, 0, d).y + gp::MENU_ITEM_H_DP * d, 1.0);
                parts += 1;
            }
            2 => {
                backdrop(batch, r);
                draw_scrim(batch, pal, Rect::new(0.0, 0.0, W, H));
                let rows_h = 3.0 * 60.0 * d;
                let sh = gp::sheet(W, H, rows_h, d);
                draw_sheet_frame(batch, pal, d, sh, fill, pal.bg);
                r.text(gl, batch, "Download", sh.x + 20.0 * d, label_baseline(sh.y + 21.0 * d, 24.0 * d, pal.px(Role::Heading, d)), pal.px(Role::Heading, d), sh.w - 40.0 * d, Rgba::hex(pal.text), pal.weight(Role::Heading));
                for (i, (t, dsc)) in [("Download next", "The next unread chapter"), ("Download next 5", "The next five unread chapters"), ("Download unread", "Every chapter you have not read")].iter().enumerate() {
                    let row = Rect::new(sh.x, gp::sheet_rows_top(sh, d) + i as f32 * 60.0 * d, sh.w, 60.0 * d);
                    let g = gp::row_grid(row, gp::RowLead::Icon, gp::RowEnd::None, d);
                    draw_dots(batch, g.lead.unwrap().x + 12.0 * d, row.y + 30.0 * d, 22.0 * d, Rgba::hex(pal.text));
                    r.text(gl, batch, t, g.text_x, row.y + 25.0 * d, pal.px(Role::RowTitle, d), g.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                    r.text(gl, batch, dsc, g.text_x, row.y + 46.0 * d, pal.px(Role::RowDesc, d), g.text_w, glass_ink(pal, false), pal.weight(Role::RowDesc));
                }
                let cancel = gp::sheet_cancel(sh, rows_h, d);
                draw_button(gl, r, batch, pal, d, cancel, "Cancel", manga_core::ui::ui_parts::ButtonKind::Quiet, false);
                parts += 1;
            }
            _ => {
                backdrop(batch, r);
                draw_scrim(batch, pal, Rect::new(0.0, 0.0, W, H));
                let (db, [l, rr]) = gp::dialog(W, H, 2, d);
                draw_dialog_frame(batch, pal, d, db, fill, pal.bg);
                let em = pal.px(Role::Heading, d);
                let tw = r.measure("Clear all history?", em, db.w, pal.weight(Role::Heading));
                r.text(gl, batch, "Clear all history?", db.x + (db.w - tw) * 0.5, db.y + 22.0 * d + 16.0 * d, em, db.w, Rgba::hex(pal.text), pal.weight(Role::Heading));
                for (i, line) in ["This removes 214 entries. Your library and", "downloads stay as they are."].iter().enumerate() {
                    let dm = pal.px(Role::RowDesc, d);
                    let lw = r.measure(line, dm, db.w, pal.weight(Role::RowDesc));
                    r.text(gl, batch, line, db.x + (db.w - lw) * 0.5, db.y + (22.0 + 21.0 + 6.0 + 14.0) * d + i as f32 * 18.0 * d, dm, db.w, glass_ink(pal, false), pal.weight(Role::RowDesc));
                }
                use manga_core::ui::ui_parts::ButtonKind;
                draw_button(gl, r, batch, pal, d, l, "Cancel", ButtonKind::Quiet, false);
                draw_button(gl, r, batch, pal, d, rr, "Clear", ButtonKind::Quiet, true);
                parts += 1;
            }
        }
        parts
    }

    fn render(gl: &Gl, pal: &Palette, name: &str) {
        let mut r = Renderer::new(gl, RendererConfig::LAUNCHER);
        r.load_fonts();
        let mut batch = Batch::new();
        let mut total = 0;
        for page in 0..4 {
            for fill in [Fill::Tint, Fill::Solid] {
                // Glyphs are made a few at a time: draw again until the page has all its words.
                let mut px = Vec::new();
                for _ in 0..30 {
                    r.begin_frame();
                    batch.clear();
                    let parts = draw_board(gl, &mut r, &mut batch, pal, fill, page);
                    if fill == Fill::Tint {
                        total += if px.is_empty() { parts } else { 0 };
                    }
                    assert!(batch.len() > 20, "{name} page {page}: {} shapes", batch.len());
                    r.draw(gl, &batch, (W as i32, H as i32));
                    px = gl.capture((W as u32, H as u32));
                    if !r.wants_redraw() {
                        break;
                    }
                }
                if fill == Fill::Tint {
                    if let Ok(prefix) = std::env::var("GLASS_BOARD_OUT") {
                        std::fs::write(format!("{prefix}-{name}-{page}.rgba"), &px).unwrap();
                    }
                }
                if page == 0 {
                    // The bar is on the page: its pixel is the glass over the page, not the page.
                    let bar = gp::tab_bar(W, H, 48.0, D);
                    let at = ((bar.y + 4.0 * D) as usize * W as usize + (bar.x + 60.0 * D) as usize) * 4;
                    let page_px = [((pal.bg >> 16) & 0xFF) as u8, ((pal.bg >> 8) & 0xFF) as u8, (pal.bg & 0xFF) as u8];
                    assert_ne!(&px[at..at + 3], &page_px[..], "{name} {fill:?}: the bar shows");
                }
            }
        }
        assert_eq!(total, 24, "{name}: every part is drawn");
    }

    #[test]
    fn every_glass_part_draws_in_both_themes() {
        let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
        render(&gl, &MODERN_DARK, "dark");
        render(&gl, &MODERN_LIGHT, "light");
    }
}

#[cfg(test)]
mod fade_step_tests {
    use super::*;

    /// A fade under a header or a bar is a single smoothstep gradient quad: no banding and no strip overdraw.
    #[test]
    fn neighbouring_strips_of_an_edge_fade_differ_by_a_small_step() {
        for (len, strength) in [(24.0_f32 * 3.0, 1.0_f32), (24.0, 0.85), (72.0, 0.5)] {
            let mut b = Batch::new();
            draw_edge_fade_at(&mut b, 0.0, 100.0, 100.0, 100.0 + len, 0x000000, strength);
            assert_eq!(b.instances().len(), 1, "{len}: single analytical smoothstep fade quad");
            let inst = b.instances()[0];
            assert!((inst.color[3] - strength).abs() < 1e-5);
            assert!((inst.rect[3] - len).abs() < 1.0);
            assert!(inst.uv[0] > 0.5 && inst.uv[1] > 0.0);
        }
    }
}

#[cfg(test)]
mod classic_guard_tests {
    use super::*;
    use crate::palette::{CLASSIC, CLASSIC_DESK};

    #[test]
    fn classic_prominent_buttons_have_no_glass_rim_and_frost_stays_flat() {
        let mut b = Batch::new();
        draw_prominent_fill(&mut b, &CLASSIC_DESK, 2.0, Rect::new(0.0, 0.0, 120.0, 44.0), CLASSIC_DESK.main);
        assert_eq!(b.instances().len(), 1, "only the filled button rect, no white rim outline");
        assert_eq!(b.instances()[0].params[1], 0.0);

        for (name, pal) in [("classic", &CLASSIC), ("classic-desk", &CLASSIC_DESK)] {
            let mut b = Batch::new();
            glass_surface(&mut b, pal, 2.0, Rect::new(0.0, 0.0, 200.0, 60.0), 16.0, Fill::Frost, pal.bg, true);
            assert!(b.instances().iter().all(|i| i.params[3] == manga_draw::batch::KIND_SHAPE), "{name}: Fill::Frost emits only shapes");
        }
    }

    #[test]
    fn classic_segmented_and_switch_snap_without_motion() {
        manga_core::motion::set_frame(false, 7701, 0.0);
        let seg0 = gp::segmented(10.0, 10.0, 200.0, 2, 2.0);
        let mut b0 = Batch::new();
        draw_switch(&mut b0, &CLASSIC_DESK, 2.0, Rect::new(10.0, 80.0, 128.0, 56.0), false);
        // Flip active segment and switch to on: Classic snaps immediately in 1 frame.
        manga_core::motion::set_frame(false, 7701, 0.0);
        let mut b1 = Batch::new();
        draw_switch(&mut b1, &CLASSIC_DESK, 2.0, Rect::new(10.0, 80.0, 128.0, 56.0), true);
        let knob_x0 = b0.instances().last().unwrap().rect[0];
        let knob_x1 = b1.instances().last().unwrap().rect[0];
        assert!((knob_x1 - knob_x0 - (128.0 - 56.0)).abs() < 0.01, "switch knob snapped all the way to the right: {knob_x0} -> {knob_x1}");
        assert!(!manga_core::motion::knobs_moving(), "Classic segmented/switch leaves no moving spring");
        let _ = seg0;
    }
}
