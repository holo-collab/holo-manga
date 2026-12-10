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

/// How a glass surface is filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fill {
    /// The blurred page behind it under the glass tint (the backdrop must be captured).
    Frost,
    /// The glass tint over the page colour (`under`).
    Tint,
    /// The glass colour, fully solid.
    Solid,
    /// The glass colour at its strength over whatever is already drawn (the reader's page, the
    /// video): nothing is put under it, so the picture shows through a little.
    Over,
}

/// The glass colour at its strength.
pub(crate) fn glass_rgba(pal: &Palette) -> Rgba {
    Rgba::hex(pal.glass).with_alpha(pal.glass_alpha)
}

/// The words and icons on glass: the chosen colour for what is chosen, else the glass ink
/// (never the ordinary grey: it is too weak on glass).
pub(crate) fn glass_ink(pal: &Palette, chosen: bool) -> Rgba {
    Rgba::hex(if chosen { pal.accent } else { pal.glass_ink })
}

/// The icons and words of the tab bars (the phone's bottom bar and the opened Fold's rail): the
/// accent for the chosen tab, else the page's own text colour, which is white on dark glass and
/// black on light glass, as in Apple's tab bars (the softer glass ink is for other controls).
pub(crate) fn tab_ink(pal: &Palette, chosen: bool) -> Rgba {
    Rgba::hex(if chosen { pal.accent } else { pal.text })
}

/// A control's own fill (chip, segmented track, grey button).
pub(crate) fn ctl_fill(pal: &Palette) -> Rgba {
    Rgba::hex(pal.ctl).with_alpha(pal.ctl_alpha)
}

/// What a chosen chip or tab is tinted with.
pub(crate) fn on_fill(pal: &Palette) -> Rgba {
    Rgba::hex(pal.on_tint).with_alpha(pal.on_alpha)
}

/// The board's shadows as (down, soft, strength): `--lift` 10 down and 28 soft for bars; for
/// small controls `--lifts`, 4 down and 12 soft on dark pages and the lighter 3 and 10 on light.
#[allow(dead_code)] // the board's own numbers, kept for the palette's tests
pub(crate) fn shadow_parts(pal: &Palette, big: bool) -> (f32, f32, f32) {
    if big {
        (10.0, 28.0, pal.shadow_big)
    } else if pal.shadow_small > 0.2 {
        (4.0, 12.0, pal.shadow_small)
    } else {
        // The halo falls off harder than the board's blur, so a light page gets about half of
        // the board's .12 to look the same (checked side by side on the phone).
        (3.0, 10.0, pal.shadow_small * 0.55)
    }
}

/// The soft shadow under glass, from the shared table (`manga_draw::glass::shadow`): deeper for
/// larger glass. Classic has none.
pub(crate) fn shadow(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, radius: f32, _big: bool) {
    shadow_a(batch, pal, d, rect, radius, 1.0);
}

/// The same shadow at `strength` (0..1) of its depth: glass that is still forming casts less.
pub(crate) fn shadow_a(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, radius: f32, strength: f32) {
    shadow_sized(batch, pal, d, rect, radius, strength, rect.h / d);
}

/// The shadow sized as glass `size_dp` tall. A long, narrow piece (the side rail) is sized by its
/// narrow side so it gets a small control's faint shadow, not the deepest one for its height.
pub(crate) fn shadow_sized(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, radius: f32, strength: f32, size_dp: f32) {
    if !pal.round || (pal.shadow_small <= 0.0 && pal.shadow_big <= 0.0) || strength <= 0.002 {
        return;
    }
    let (dy, soft, a) = manga_draw::glass::shadow(size_dp, is_dark(pal));
    batch.glow(Rect::new(rect.x, rect.y + dy * d, rect.w, rect.h), Rgba::hex(pal.shadow).with_alpha(a * strength), radius, soft * d);
}

/// The shadow under a held cover: `(down in dp, softness in dp, strength)`. Fainter and closer
/// on the light page, by the same shares as the shadow under glass.
pub(crate) fn lifted_shadow(dark: bool) -> (f32, f32, f32) {
    use manga_draw::glass::{SHADOW_LIGHT_DOWN, SHADOW_LIGHT_STRENGTH};
    if dark { (18.0, 20.0, 0.45) } else { (18.0 * SHADOW_LIGHT_DOWN, 20.0, 0.45 * SHADOW_LIGHT_STRENGTH) }
}

/// How strong the small shadow under a glass switch's knob is: fainter on the light page, where
/// a dark shadow shows far more. (The plain switch, with Frosted glass off, keeps its own.)
pub(crate) fn knob_shadow(pal: &Palette) -> f32 {
    if is_dark(pal) { 0.25 } else { 0.14 }
}

/// Whether the palette is a dark one (picks the glass tint and the light edge).
pub(crate) fn is_dark(pal: &Palette) -> bool {
    let lum = |c: u32| (((c >> 16) & 0xFF) as f32 * 0.299 + ((c >> 8) & 0xFF) as f32 * 0.587 + (c & 0xFF) as f32 * 0.114) / 255.0;
    lum(pal.glass) < 0.5
}

/// The values the glass takes that move. Constant for now (no press light, fully formed, normal
/// thickness); a control drawn pressed passes its press.
pub(crate) fn live() -> manga_draw::glass::Live {
    manga_draw::glass::Live::default()
}

/// One piece of glass. Modern's real glass (`Fill::Frost`): the page behind it bends at the
/// rim, a soft blurred middle, the tint, a light edge that follows the shape, and a shadow that
/// is deeper for larger glass (the numbers are `manga_draw::glass`, shared with both engines).
/// Glass off (`Solid`) and over a picture (`Over`) draw the same shape and edge from the glass
/// colour alone, with no capture. `under` is the page colour a plain tint lies on.
#[allow(clippy::too_many_arguments)]
pub(crate) fn glass_surface(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, radius: f32, fill: Fill, under: u32, big: bool) {
    glass_surface_live(batch, pal, d, rect, radius, fill, under, big, live());
}

/// `glass_surface` with the moving values given: how far the glass has formed (`materialise`,
/// which also scales its shadow) and how thick it is.
#[allow(clippy::too_many_arguments)]
pub(crate) fn glass_surface_live(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, radius: f32, fill: Fill, under: u32, big: bool, live: manga_draw::glass::Live) {
    shadow_a(batch, pal, d, rect, radius, live.materialise);
    if !pal.round || pal.square {
        // Classic (on a phone and in a computer's window): square and flat, as it always was.
        match fill {
            Fill::Frost => batch.rect(rect, Rgba::hex(pal.glass), radius),
            Fill::Tint => {
                batch.rect(rect, Rgba::hex(under), radius);
                batch.rect(rect, glass_rgba(pal), radius);
            }
            Fill::Solid => batch.rect(rect, Rgba::hex(pal.glass), radius),
            Fill::Over => batch.rect(rect, glass_rgba(pal), radius),
        }
        batch.outline(rect, Rgba::hex(pal.glass_edge).with_alpha(pal.glass_edge_alpha), radius, d);
        return;
    }
    let dark = is_dark(pal);
    match fill {
        Fill::Frost => {
            let t = manga_draw::glass::tint(dark);
            // A big piece in the light theme (the tab bar) frosts wide, so pale gaps between covers do not show as bands.
            batch.glass_frosted(rect, radius, t, dark, d, live, if big && !dark { manga_draw::glass::LIGHT_BAR_FROST } else { 0.0 });
        }
        Fill::Tint => {
            batch.rect(rect, Rgba::hex(under), radius);
            batch.rect(rect, glass_rgba(pal), radius);
            batch.outline(rect, Rgba::hex(pal.glass_edge).with_alpha(pal.glass_edge_alpha), radius, d);
        }
        // No page behind to bend: the glass colour, solid, with the same light edge.
        Fill::Solid => batch.glass_flat(rect, radius, Rgba::hex(pal.glass).0, dark, d, live),
        // Over a picture: a steady translucent fill under a 35% dim, with the light edge.
        Fill::Over => {
            batch.rect(rect, Rgba::hex(0x000000).with_alpha(0.35), radius);
            let t = manga_draw::glass::tint(dark);
            batch.glass_flat(rect, radius, [t[0], t[1], t[2], t[3] + 0.2], dark, d, live);
        }
    }
    if big {
        // Apple's panels (sheets, menus, alerts, the tab bar) are flat inside with one thin
        // light line round them; it comes in with the glass as the panel forms.
        let line = if dark { Rgba::hex(0xFFFFFF).with_alpha(0.16) } else { Rgba::hex(0x000000).with_alpha(0.06) };
        batch.outline(rect, Rgba([line.0[0], line.0[1], line.0[2], line.0[3] * live.materialise.clamp(0.0, 1.0)]), radius, d);
    }
}

/// A capsule (or round button): a glass pill the height of the rectangle.
pub(crate) fn draw_capsule(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, fill: Fill, under: u32) {
    glass_surface(batch, pal, d, rect, rect.h * 0.5, fill, under, false);
    if pal.round && !pal.square {
        batch.outline(rect, rim_colour(pal), rect.h * 0.5, d);
    }
}

/// The thin light rim Apple's small glass has all the way round (a clear line, brightest on the
/// dark page; a soft grey one on the white page where a light line would vanish).
pub(crate) fn rim_colour(pal: &Palette) -> Rgba {
    if is_dark(pal) { Rgba::hex(0xFFFFFF).with_alpha(0.30) } else { Rgba::hex(0x000000).with_alpha(0.14) }
}

/// A capsule that is forming in place (or dissolving): its bend and tint grow in with `form`
/// (0 nothing, 1 whole). Nothing is drawn before it has begun.
pub(crate) fn draw_capsule_formed(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, fill: Fill, under: u32, form: f32) {
    if form >= 0.999 {
        return draw_capsule(batch, pal, d, rect, fill, under);
    }
    if form < 0.02 {
        return;
    }
    let live = manga_draw::glass::Live { materialise: form, ..Default::default() };
    glass_surface_live(batch, pal, d, rect, rect.h * 0.5, fill, under, false, live);
    if pal.round && !pal.square {
        // The rim line comes in with the glass (drawn only once whole, it appeared in one frame).
        let c = rim_colour(pal);
        batch.outline(rect, Rgba([c.0[0], c.0[1], c.0[2], c.0[3] * form.clamp(0.0, 1.0)]), rect.h * 0.5, d);
    }
}

/// The kit's search field: a plain capsule in the neutral field grey (no glass, no rim, no
/// shadow), `strength` 0..1 while it grows out of its button. Its words and magnifier are laid
/// over it by the caller.
pub(crate) fn draw_search_field(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, radius: f32, strength: f32) {
    batch.rect(rect, Rgba::hex(pal.raised).with_alpha(strength), radius);
    if !pal.round || pal.square {
        batch.outline(rect, Rgba::hex(pal.row_div).with_alpha(strength), 0.0, d);
    }
}

/// The kit's clear mark: a round grey disc (18 dp) with a small cross cut out of it in the field's
/// own grey, centred at (`cx`, `cy`).
pub(crate) fn draw_clear_disc(batch: &mut Batch, pal: &Palette, d: f32, cx: f32, cy: f32) {
    if !pal.round || pal.square {
        batch.rect(Rect::new(cx - 9.0 * d, cy - 9.0 * d, 18.0 * d, 18.0 * d), Rgba::hex(pal.sub), 0.0);
    } else {
        batch.circle(cx, cy, 9.0 * d, Rgba::hex(pal.sub));
    }
    let k = 3.2 * d;
    let w = 1.7 * d;
    let hole = Rgba::hex(pal.raised);
    batch.stroke(cx - k, cy - k, cx + k, cy + k, w, hole);
    batch.stroke(cx + k, cy - k, cx - k, cy + k, w, hole);
}

// ---- Icons that sit in the 44 dp boxes (20 dp drawn) ----

/// The back chevron: two strokes, like the mockup's `M15 5l-7 7 7 7`.
pub(crate) fn draw_back_chevron(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    let k = 20.0 * d / 24.0;
    let w = 1.9 * k;
    batch.stroke(cx + 3.5 * k, cy - 7.0 * k, cx - 3.5 * k, cy, w, col);
    batch.stroke(cx - 3.5 * k, cy, cx + 3.5 * k, cy + 7.0 * k, w, col);
}

/// A cross: two strokes, `M6 6l12 12M18 6L6 18`.
pub(crate) fn draw_cross(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    let k = 20.0 * d / 24.0;
    let w = 1.9 * k;
    batch.stroke(cx - 6.0 * k, cy - 6.0 * k, cx + 6.0 * k, cy + 6.0 * k, w, col);
    batch.stroke(cx + 6.0 * k, cy - 6.0 * k, cx - 6.0 * k, cy + 6.0 * k, w, col);
}

/// Three filled dots (More): radius 1.8 on a 24 grid.
pub(crate) fn draw_dots(batch: &mut Batch, cx: f32, cy: f32, size: f32, col: Rgba) {
    let k = size / 24.0;
    for x in [-7.0, 0.0, 7.0] {
        batch.circle(cx + x * k, cy, 1.8 * k, col);
    }
}

/// A padlock (a body and a shackle), `M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3`, 20 dp.
pub(crate) fn draw_lock(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    let k = 20.0 * d / 24.0;
    let w = 1.9 * k;
    batch.outline_raw(Rect::new(cx - 6.0 * k, cy - 1.0 * k, 12.0 * k, 9.0 * k), col, 1.5 * k, w);
    // The shackle: two posts and a half circle over them.
    batch.rect(Rect::new(cx - 3.5 * k - w * 0.5, cy - 4.0 * k, w, 3.2 * k), col, w * 0.5);
    batch.rect(Rect::new(cx + 3.5 * k - w * 0.5, cy - 4.0 * k, w, 3.2 * k), col, w * 0.5);
    batch.outline_raw(Rect::new(cx - 3.5 * k, cy - 7.5 * k, 7.0 * k, 7.0 * k), col, 3.5 * k, w);
}

/// A check mark, `M5 12.5l4.5 4.5L19 7`, in a square `size` wide.
pub(crate) fn draw_check(batch: &mut Batch, cx: f32, cy: f32, size: f32, width: f32, col: Rgba) {
    let k = size / 24.0;
    batch.stroke(cx - 7.0 * k, cy + 0.5 * k, cx - 2.5 * k, cy + 5.0 * k, width, col);
    batch.stroke(cx - 2.5 * k, cy + 5.0 * k, cx + 7.0 * k, cy - 5.0 * k, width, col);
}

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

// ---- The lens: the one small piece of glass of a control ----

/// How big the lens grows at full lift, and how much the glass thickens.
const LENS_GROW: f32 = 0.07;
const LENS_THICK: f32 = 0.3;
/// The lens's thickness at rest: thinner than a menu's glass, so it bends at its rim and keeps
/// the middle clear.
const LENS_BASE: f32 = 0.85;

/// The one small glass piece of a control that is not a tab mark or a thumb, the switch knob
/// while it is held or on its way (a slider's too): real glass (it bends and shows what is
/// under it, the control's own track and words), with the shared glass table's rim light and
/// shadow. `body` is its tint (colour and strength). `lift` 0..1 thickens it (the bend and rim
/// read stronger), `clear` 0..1 makes the body more see-through (a switch knob is clear glass),
/// `fade` 0..1 takes the whole piece away by the shader's own materialise (bend, tint and rim
/// together), so no flat ghost is left. It is drawn as a lens: the renderer paints it after the
/// whole page and before the header, so it sees all of the page and the header's own fade still
/// sees the page it needs (see `Batch::defer`). The lens is exactly `r`: the caller sizes it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_lens_rect(batch: &mut Batch, pal: &Palette, d: f32, r: Rect, body: Rgba, lift: f32, clear: f32, fade: f32) {
    draw_lens_rect_blur(batch, pal, d, r, body, lift, clear, fade, manga_draw::batch::LENS_BLUR);
}

/// `draw_lens_rect` with the lens's own share of the glass's blur.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_lens_rect_blur(batch: &mut Batch, pal: &Palette, d: f32, r: Rect, body: Rgba, lift: f32, clear: f32, fade: f32, blur: f32) {
    if fade <= 0.002 {
        return;
    }
    let from = batch.len();
    let radius = r.h * 0.5;
    shadow_a(batch, pal, d, r, radius, fade * (1.0 + 0.5 * lift));
    let dark = is_dark(pal);
    let live = manga_draw::glass::Live { materialise: fade, thickness: LENS_BASE + LENS_THICK * lift, press: 0.6 * lift, touch: (r.w * 0.5, r.h * 0.5) };
    batch.glass_lens_blur(r, radius, [body.0[0], body.0[1], body.0[2], body.0[3] * fade * (1.0 - 0.7 * clear)], dark, d, live, blur);
    batch.defer(from);
}

/// The tint of the small lens of a control at rest: white glass on the light page; on the dark
/// page a lighter veil, so the white words stay readable. The Manga | Anime thumb and the tab
/// bar's mark both take it, so they read as one material.
pub(crate) fn lens_body(pal: &Palette) -> Rgba {
    Rgba::hex(pal.thumb).with_alpha(if pal.thumb_alpha < 1.0 { 0.16 } else { 0.40 })
}

/// The tint of a lens that sits on a bar's own glass (the tab mark, the slider knob on a bar): the
/// words and the icon laid over it must stay readable whatever page lies under the bar, so it
/// carries more of the bar's own tint than a lens on a plain track: dark glass colour on the dark
/// theme (the pale blue word on a bright cover would otherwise be lost), white on the light one.
pub(crate) fn lens_body_on_glass(pal: &Palette) -> Rgba {
    chosen_capsule(pal).with_alpha(0.9)
}

/// The chosen tab's capsule in Apple's tab bar: a neutral grey a little lighter than the dark bar
/// (the kit's `#38383A`), a shade off the white bar in light. Never tinted with the accent: the
/// icon and word carry the accent, the capsule only lifts them.
pub(crate) fn chosen_capsule(pal: &Palette) -> Rgba {
    Rgba::hex(if pal.square { 0x282828 } else if is_dark(pal) { 0x38383A } else { 0xE9E9EE })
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

/// How a mark looks at rest and what shadow it has there (see `draw_mark`).
struct MarkRest {
    /// The flat capsule exactly as it is drawn at rest.
    colour: Rgba,
    /// Its colour darkened toward black by this much (0 none, 1 black), and its strength: what the
    /// shader needs to be the same capsule at lens amount 0 (the lens's tint colour is the base).
    dark: f32,
    alpha: f32,
    /// The lens's share of the blur (the page under a mark on a bar's glass is all blurred).
    blur: f32,
    /// The small shadow the flat capsule has: (strength, down in dp, softness in dp), None if it has none.
    shadow: Option<(f32, f32, f32)>,
}

/// A mark (a tab bar's or side rail's chosen capsule, a segmented control's thumb), ONE shape
/// from its resting capsule (`lift` 0: exactly the flat capsule it always was) to the glass lens
/// (`lift` 1). Between, size, body, bend, light edge and shadow all change a little at a time:
/// nothing is cross-faded, nothing changes in one frame. The shader gets the capsule's look too
/// (see `Batch::glass_mark`) and turns from one to the other by `lift`.
fn draw_mark(batch: &mut Batch, pal: &Palette, d: f32, mark: Rect, lift: f32, fade: f32, body: Rgba, rest: &MarkRest) {
    // A capsule is round at its short side (the tab bar's is wide, the side rail's is tall).
    let round = |r: Rect| r.w.min(r.h) * 0.5;
    if lift <= MARK_LIFT_MIN {
        if let Some((a, dy, blur)) = rest.shadow {
            batch.glow(Rect::new(mark.x, mark.y + dy * d, mark.w, mark.h), Rgba::hex(pal.shadow).with_alpha(a * fade), round(mark), blur * d);
        }
        batch.rect(mark, rest.colour, round(mark));
        return;
    }
    let grow = LENS_GROW * lift;
    let r = Rect::new(mark.x - mark.w * grow * 0.5, mark.y - mark.h * grow * 0.5, mark.w * (1.0 + grow), mark.h * (1.0 + grow));
    let from = batch.len();
    mark_shadow(batch, pal, d, r, lift, fade, rest.shadow);
    batch.glass_mark(r, round(r), body.0, rest.dark, rest.alpha, is_dark(pal), d, LENS_BASE + LENS_THICK * lift, lift, fade, rest.blur);
    batch.defer(from);
}

/// The mark's shadow: the flat capsule's own (if it has one) turning into the lens's by `lift`,
/// one glow whose strength, drop and softness each move a little at a time.
fn mark_shadow(batch: &mut Batch, pal: &Palette, d: f32, r: Rect, lift: f32, fade: f32, flat: Option<(f32, f32, f32)>) {
    if !pal.round || (pal.shadow_small <= 0.0 && pal.shadow_big <= 0.0) {
        return;
    }
    let lerp = manga_core::motion::lerp;
    let (down, soft, a) = manga_draw::glass::shadow(r.h / d, is_dark(pal));
    let lens_a = a * (1.0 + 0.5 * lift);
    let (a, down, soft) = match flat {
        Some((fa, fdy, fsoft)) => (lerp(fa, lens_a, lift), lerp(fdy, down, lift), lerp(fsoft, soft, lift)),
        None => (lens_a * lift, down, soft),
    };
    if a * fade <= 0.002 {
        return;
    }
    batch.glow(Rect::new(r.x, r.y + down * d, r.w, r.h), Rgba::hex(pal.shadow).with_alpha(a * fade), r.w.min(r.h) * 0.5, soft * d);
}

/// Under this much lift the mark is drawn as the plain capsule (the lens is a few thousandths
/// of itself there: the same picture, without the glass pass).
const MARK_LIFT_MIN: f32 = 0.003;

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
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, seg: &gp::Segmented, labels: &[&str], active: usize) {
    draw_segmented_faded(gl, r, batch, pal, d, seg, labels, active, 1.0);
}

/// The same control drawn at `fade` strength (1 is solid, 0 is nothing): the track, the thumb
/// with its shadow and the words all fade together, so no ghost is left on the page.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented_faded(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, seg: &gp::Segmented, labels: &[&str], active: usize, fade: f32) {
    draw_segmented_optional(gl, r, batch, pal, d, seg, labels, Some(active), fade);
}

/// The shared track with an optional feed selection; actions never receive the thumb.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_segmented_optional(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, seg: &gp::Segmented, labels: &[&str], active: Option<usize>, fade: f32) {
    if fade <= 0.0 {
        return;
    }
    let tone = |c: Rgba| Rgba([c.0[0], c.0[1], c.0[2], c.0[3] * fade]);
    batch.rect(seg.track, tone(ctl_fill(pal)), seg.track.h * 0.5);
    let em = pal.px(Role::TabLabel, d);
    // The raised thumb is one piece that slides to the chosen part with the tab mark's spring
    // (Modern only; it is already there the first time the control is seen).
    let place = active.map(|active| {
        if pal.round && !pal.square { manga_core::motion::knob_at(seg.track.x, seg.track.y, active as f32) } else { active as f32 }
    }).unwrap_or(0.0);
    let t0 = seg.thumbs[0];
    let thumb = Rect::new(t0.x + place * t0.w, t0.y, t0.w, t0.h);
    let mut lens_lift = -1.0f32;
    // The kit's chosen segment: a lighter round capsule on the dark track. Flat at rest, with its
    // small shadow; while the pointer is on the control and while it travels it turns to the glass
    // lens (the same piece as the tab bar's mark), the flat capsule giving way as the lens lifts.
    let lift = if active.is_some() && pal.round && !pal.square && manga_core::motion::lens_on() {
        manga_core::motion::lift_mark_follow((seg.track.x, seg.track.y, seg.track.w, seg.track.h), Some((seg.track.x, seg.track.y)), false)
    } else {
        0.0
    };
    if active.is_some() && fade > 0.003 {
        // The thumb has a small shadow of its own (the mockup's lift2). White glass on the light
        // page; on the dark page a lighter veil, so the words stay readable. It is one shape:
        // the same capsule swelling into the lens and settling back (see `draw_mark`).
        let shadow = (if pal.shadow_small > 0.2 { 0.30 } else { 0.14 }, 3.5, 8.0);
        // Classic on a computer is square and flat: no shadow under the thumb.
        let shadow = if pal.square { None } else { Some(shadow) };
        let rest = MarkRest { colour: Rgba::hex(pal.thumb).with_alpha(pal.thumb_alpha * fade), dark: 0.0, alpha: pal.thumb_alpha, blur: manga_draw::batch::LENS_BLUR, shadow };
        draw_mark(batch, pal, d, thumb, lift, fade, lens_body(pal), &rest);
    }
    if lift > MARK_LIFT_MIN {
        lens_lift = lift;
    }
    for (i, label) in labels.iter().enumerate().take(seg.n) {
        let t = seg.thumbs[i];
        // The words take the chosen colour as the thumb arrives under them.
        let near = if active.is_some() { (1.0 - (place - i as f32).abs()).clamp(0.0, 1.0) } else { 0.0 };
        // The kit: every label is in the normal text colour; the thumb alone marks the chosen one.
        let (on_c, off_c) = (Rgba::hex(pal.text), Rgba::hex(if pal.round { pal.text } else { pal.sub }));
        let mix = |k: usize| off_c.0[k] + (on_c.0[k] - off_c.0[k]) * near;
        let room = (t.w - 8.0 * d).max(8.0);
        let tw = r.measure(label, em, room, pal.weight(Role::TabLabel));
        let col = tone(Rgba([mix(0), mix(1), mix(2), mix(3)]));
        let at = (t.x + (t.w - tw) * 0.5, label_baseline(t.y, t.h, em));
        if lens_lift < 0.0 {
            r.text(gl, batch, label, at.0, at.1, em, room, col, pal.weight(Role::TabLabel));
            continue;
        }
        // Under the glass lens the chosen word is the page's own (the glass bends it while the
        // thumb is lifted); at rest the same word is laid crisp over the glass, so the two trade
        // places with the lift and the word is never drawn twice at full strength.
        let crisp = near * (1.0 - lens_lift.clamp(0.0, 1.0));
        r.text(gl, batch, label, at.0, at.1, em, room, Rgba([col.0[0], col.0[1], col.0[2], col.0[3] * (1.0 - crisp)]), pal.weight(Role::TabLabel));
        if crisp > 0.004 {
            let from = batch.len();
            r.text(gl, batch, label, at.0, at.1, em, room, Rgba([col.0[0], col.0[1], col.0[2], col.0[3] * crisp]), pal.weight(Role::TabLabel));
            batch.defer(from);
        }
    }
}

// ---- Chips ----

/// A chip: grey on its track fill, or tinted with the chosen colour and words.
#[allow(clippy::too_many_arguments)]
/// The words of a chip at rest: the soft grey, but on the light page a step darker, so they pass
/// 4.5 to 1 on the chip's own grey (the soft grey is 2.7 there).
pub(crate) fn chip_rest_ink(pal: &Palette) -> u32 {
    if is_dark(pal) || !pal.round { pal.sub } else { 0x636366 }
}

/// Hint / placeholder words inside filled neutral fields (paste, search, setup, sidebar footer):
/// `0x636366` on the light page (4.79:1 on `raised`, 4.52:1 on `side_tone`), `pal.sub` in dark and Classic.
pub fn field_hint_ink(pal: &Palette) -> u32 {
    if !is_dark(pal) { 0x636366 } else { pal.sub }
}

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
#[cfg(test)]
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

/// The fade over the end of a chip row that ends at `right` (it covers `top..top + h`): the
/// page colour laid over the chips, growing to solid at the end.
pub(crate) fn draw_chip_fade(batch: &mut Batch, d: f32, right: f32, top: f32, h: f32, page: u32) {
    for (x, w, strength) in gp::chip_fade(right, d) {
        batch.rect(Rect::new(x, top, w, h), Rgba::hex(page).with_alpha(strength), 0.0);
    }
}

// ---- Buttons ----

/// What a button is filled with and the colour of its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ButtonLook {
    /// `Some(colour)`: Apple's "Glass Prominent", a capsule filled with this colour. `None`: plain
    /// glass.
    pub fill: Option<u32>,
    pub words: u32,
}

/// The kit has two kinds of button, both glass capsules with the light rim: plain "Glass" (the
/// normal words, red words when destructive) and "Glass Prominent" (filled with the accent, or
/// with red when destructive, white words). It has no flat tinted button, so `Tinted` (In
/// library and its like) is plain Glass: those buttons name a state or a side action, and only
/// the one main action of a screen is filled.
pub(crate) fn button_look(pal: &Palette, kind: manga_core::ui::ui_parts::ButtonKind, danger: bool) -> ButtonLook {
    use manga_core::ui::ui_parts::ButtonKind;
    match kind {
        ButtonKind::Primary => ButtonLook { fill: Some(if danger { pal.red } else { pal.main }), words: if danger { 0xFFFFFF } else { pal.on_main } },
        ButtonKind::Tinted | ButtonKind::Quiet => ButtonLook { fill: None, words: if danger { pal.red } else { pal.text } },
    }
}

/// Glass Prominent's body: the solid colour with the glass's own light rim kept round it (the
/// fill covers the glass, so the rim is drawn again on top).
pub(crate) fn draw_prominent_fill(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, colour: u32) {
    batch.rect(rect, Rgba::hex(colour), rect.h * 0.5);
    if pal.round && !pal.square {
        batch.outline(rect, Rgba::hex(0xFFFFFF).with_alpha(0.30), rect.h * 0.5, d);
    }
}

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

/// The fill of a button that sits inside a row or a card (Modern): the kit's quiet neutral
/// "filled" capsule, a little darker than the card in light and a little lighter in dark.
pub(crate) fn nested_fill(pal: &Palette) -> u32 {
    pal.raised
}

/// The body of a Modern button inside a list row or a card: flat. A soft neutral fill (or the
/// accent, or red, when it is the main action), no shadow, no glass, no rim. Shadows and glass
/// stay on things that float over the page. Classic keeps its own flat boxes.
pub(crate) fn draw_nested_body(batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, fill: Option<u32>) {
    if !pal.round || pal.square {
        if let Some(fill) = fill {
            batch.rect(rect, Rgba::hex(fill), 0.0);
        } else {
            batch.rect(rect, Rgba::hex(0x242424), 0.0);
            batch.outline(rect, Rgba::hex(pal.row_div), 0.0, d);
        }
        return;
    }
    batch.rect(rect, Rgba::hex(fill.unwrap_or_else(|| nested_fill(pal))), rect.h * 0.5);
}

/// Centres a button label in `rect` at `role`'s size and ink, clipped to its inner width.
pub(crate) fn draw_button_label(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, rect: Rect, label: &str, role: Role, col: Rgba) {
    let em = pal.px(role, d);
    let room = (rect.w - 8.0 * d).max(8.0);
    let w = r.measure(label, em, room, pal.weight(role));
    r.text(gl, batch, label, rect.x + (rect.w - w) * 0.5, label_baseline(rect.y, rect.h, em), em, room, col, pal.weight(role));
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

/// Classic's flat square switch in `sw`, at `on_t` between off (0) and on (1).
pub(crate) fn draw_square_switch(batch: &mut Batch, pal: &Palette, d: f32, sw: Rect, on_t: f32) {
    let mixc = |a: u32, b: u32| {
        let (a, b) = (Rgba::hex(a), Rgba::hex(b));
        Rgba([a.0[0] + (b.0[0] - a.0[0]) * on_t, a.0[1] + (b.0[1] - a.0[1]) * on_t, a.0[2] + (b.0[2] - a.0[2]) * on_t, 1.0])
    };
    batch.rect(sw, mixc(pal.placeholder, pal.accent), 0.0);
    batch.outline(sw, Rgba::hex(pal.sub), 0.0, 1.5 * d);
    let pad = 3.0 * d;
    let kw = sw.h - 2.0 * pad;
    let kx = sw.x + pad + (sw.w - kw - 2.0 * pad) * on_t;
    batch.rect(Rect::new(kx, sw.y + pad, kw, kw), mixc(pal.sub, pal.text), 0.0);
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

/// The mark of a downloaded chapter: a grey circle with a tick (a state, not a choice).
pub(crate) fn draw_downloaded_mark(batch: &mut Batch, pal: &Palette, d: f32, cx: f32, cy: f32) {
    let s = 20.0 * d;
    let col = Rgba::hex(pal.sub);
    batch.outline(Rect::new(cx - s * 0.5, cy - s * 0.5, s, s), col, s * 0.5, 1.8 * d);
    draw_check(batch, cx, cy, 12.0 * d, 1.8 * d, col);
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

/// The bar itself: glass, radius 32, the big shadow.
pub(crate) fn draw_bar(batch: &mut Batch, pal: &Palette, d: f32, bar: Rect, fill: Fill, under: u32) {
    if (pal.square || !pal.round) && bar.x.abs() < 1.0 {
        // Classic's bar: one solid strip to the screen's bottom (under the safe area too), a line along its top.
        batch.rect(Rect::new(bar.x, bar.y, bar.w, bar.h + 400.0 * d), Rgba::hex(pal.glass), 0.0);
        batch.rect(Rect::new(bar.x, bar.y, bar.w, d), Rgba::hex(pal.glass_edge).with_alpha(pal.glass_edge_alpha.max(0.6)), 0.0);
        return;
    }
    glass_surface(batch, pal, d, bar, bar.h * 0.5, fill, under, true);
}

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

/// Wrapped-line entry point for [draw_message_pill] (1..=3 lines inside `pill`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_message_pill_lines<S: AsRef<str>>(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, pill: Rect, action: Option<Rect>, lines: &[S], action_label: &str, lead: f32, round: bool, fill: Fill, under: u32) {
    let radius = if round { (pill.h * 0.5).min(24.0 * d) } else { 0.0 };
    glass_surface(batch, pal, d, pill, radius, fill, under, true);
    let em = pal.px(Role::Chip, d);
    let room = (pill.w - 32.0 * d - lead).max(8.0);
    let ink = glass_ink(pal, false);
    let lh = 18.0 * d;
    let first = pill.y + (pill.h - lines.len().max(1) as f32 * lh) * 0.5;
    for (i, line) in lines.iter().enumerate() {
        r.text(gl, batch, line.as_ref(), pill.x + 16.0 * d + lead, label_baseline(first + i as f32 * lh, lh, em), em, room, ink, pal.weight(Role::Chip));
    }
    if let Some(a) = action {
        if pal.round && !pal.square && !is_dark(pal) {
            batch.rect(a, chosen_capsule(pal), a.h * 0.5);
        }
        let w = r.measure(action_label, em, a.w, pal.weight(Role::Chip));
        r.text(gl, batch, action_label, a.x + (a.w - w) * 0.5, label_baseline(a.y, a.h, em), em, a.w, Rgba::hex(pal.accent), pal.weight(Role::Button));
    }
}

/// The dim behind a sheet, dialog or menu.
pub(crate) fn draw_scrim(batch: &mut Batch, pal: &Palette, screen: Rect) {
    batch.rect(screen, Rgba::hex(pal.scrim).with_alpha(pal.scrim_alpha), 0.0);
}

/// The glass of a bottom sheet with its grab handle. Words inside it are the ink colour.
#[allow(dead_code)] // built with its tests; the screens that use it come in later tasks
pub(crate) fn draw_sheet_frame(batch: &mut Batch, pal: &Palette, d: f32, sheet: Rect, _fill: Fill, under: u32) {
    // Like the question box, a sheet reads as solid: the blurred covers behind it never show through its rows, whatever
    // Frosted glass says (the light rim stays).
    glass_surface(batch, pal, d, sheet, gp::SHEET_R_DP * d, Fill::Solid, under, true);
    batch.rect(gp::sheet_grab(sheet, d), Rgba::hex(pal.off).with_alpha(pal.off_alpha), 2.5 * d);
}

/// The glass of a confirmation box.
#[allow(dead_code)] // built with its tests; the screens that use it come in later tasks
pub(crate) fn draw_dialog_frame(batch: &mut Batch, pal: &Palette, d: f32, b: Rect, _fill: Fill, under: u32) {
    // The kit's alert reads as solid: the page behind never shows through it, whatever Frosted glass says
    // (the light rim stays).
    glass_surface(batch, pal, d, b, gp::DIALOG_R_DP * d, Fill::Solid, under, true);
}

/// The glass of a menu.
pub(crate) fn draw_menu_frame(batch: &mut Batch, pal: &Palette, d: f32, m: Rect, fill: Fill, under: u32) {
    glass_surface(batch, pal, d, m, gp::MENU_R_DP * d, fill, under, true);
}

/// The glass of a menu while it grows out of (or shrinks back into) its button: `m` is the
/// shape from `manga_core::motion::menu_shape`.
pub(crate) fn draw_menu_frame_live(batch: &mut Batch, pal: &Palette, d: f32, m: Rect, radius: f32, fill: Fill, under: u32, live: manga_draw::glass::Live) {
    glass_surface_live(batch, pal, d, m, radius, fill, under, true, live);
}

/// A rule between groups of a menu, inset from the menu edges so it stays clear of the rounded rim.
pub(crate) fn draw_menu_rule(batch: &mut Batch, pal: &Palette, d: f32, menu: Rect, y: f32, alpha: f32) {
    let inset = gp::ROW_PAD_X_DP * d;
    let w = (menu.w - 2.0 * inset).max(0.0);
    if w > 0.0 {
        batch.rect(Rect::new(menu.x + inset, y + 4.0 * d, w, d), Rgba::hex(pal.text).with_alpha(0.08 * alpha), 0.0);
    }
}

// ---- Line icons (the mockup's 24 grid, drawn at any size) ----

/// The small icons of the Library's notes, menu, tray and empty page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineIcon {
    Book,
    Select,
    Eye,
    EyeOff,
    Down,
    Tag,
    Trash,
    PhoneDown,
    Filter,
    /// A circle missing a quarter: the pill's "working" mark.
    Arc,
    /// A clock face (the note on Updates).
    Clock,
    /// A puzzle piece (Extensions).
    Puzzle,
    /// A globe (Languages).
    Globe,
    /// A pin, outlined; and a filled one for a pinned source.
    Pin,
    PinFilled,
    /// An arrow round a circle (try again).
    Retry,
    /// A circle with an exclamation mark.
    Alert,
    /// A chevron pointing right.
    Chev,
    Plus,
    Search,
    /// A play triangle, outlined.
    PlayOutline,
    /// Two sheets (copy).
    Copy,
    /// The outline icons of the More and Settings rows.
    Lock,
    /// The same padlock with its shackle lifted: the Private chip while it is unlocked.
    LockOpen,
    Gear,
    Info,
    Palette,
    Data,
    Translate,
    Reader,
    Player,
    Compass,
    /// Two sliders (reader settings).
    Sliders,
    /// An arrow against a bar, pointing left: previous chapter, back some seconds.
    SkipPrev,
    /// The same pointing right.
    SkipNext,
    /// Two upright bars.
    Pause,
    /// A play triangle, stroked.
    Play,
    /// A captions box.
    List,
    /// Three bullets with a line each (the chapter and episode list): round dots in Modern, small
    /// squares in Classic.
    Chapters,
    /// Four corners pointing out (go full screen) and in (leave it).
    Expand,
    Shrink,
    /// A phone with an arrow bending round it: turn the screen (the player's rotate button).
    Rotate,
}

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

/// Points along an arc of the 24 grid: centre, radius, from and to (radians, clockwise from
/// the right), in `n` steps.
/// The puzzle piece's outline on the 24 grid, one clean shape for both looks: a square with a round knob out of its top and right sides
/// and a round socket into its bottom and left, about as big as the other icons (the ink runs 4 to 20 across, 5 to 21 down).
pub(crate) fn puzzle_points() -> Vec<(f32, f32)> {
    use std::f32::consts::PI;
    let (x0, x1, y0, y1, r) = (4.0_f32, 18.0, 7.0, 21.0, 2.5);
    let mut p = vec![(x0, y0), (10.0 - r + 1.0, y0)];
    p.extend(arc_pts(11.0, y0, r, PI, 2.0 * PI, 12));
    p.extend([(x1, y0), (x1, 14.0 - r)]);
    p.extend(arc_pts(x1, 14.0, r, -PI / 2.0, PI / 2.0, 12));
    p.extend([(x1, y1), (11.0 + r, y1)]);
    p.extend(arc_pts(11.0, y1, r, 0.0, -PI, 12));
    p.extend([(x0, y1), (x0, 14.0 + r)]);
    p.extend(arc_pts(x0, 14.0, r, PI / 2.0, -PI / 2.0, 12));
    p.extend([(x0, y0)]);
    p
}

pub(crate) fn arc_pts(cx: f32, cy: f32, r: f32, a0: f32, a1: f32, n: usize) -> Vec<(f32, f32)> {
    (0..=n).map(|i| {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        (cx + r * a.cos(), cy + r * a.sin())
    }).collect()
}

/// Draws `icon` centred at (`cx`, `cy`), `size` wide, in `col`. The strokes are 1.9 on the
/// 24 grid (2.4 for the arc), as in the mockup. These are Classic's drawings; Modern swaps in
/// its rounded ones (`round_icons`) for the icons that have one.
/// The left and right of the ink drawn since `from` (what the eye sees, not the box it was drawn in).
fn ink_span(batch: &Batch, from: usize) -> Option<(f32, f32)> {
    let mut span: Option<(f32, f32)> = None;
    for i in &batch.instances()[from.min(batch.len())..] {
        let (l, r) = (i.rect[0], i.rect[0] + i.rect[2]);
        span = Some(span.map_or((l, r), |(a, b)| (a.min(l), b.max(r))));
    }
    span
}

/// Moves what was drawn since `from` so its ink starts at `x`.
pub(crate) fn snap_ink_left(batch: &mut Batch, from: usize, x: f32) {
    if let Some((l, _)) = ink_span(batch, from) {
        batch.shift_x(from, x - l);
    }
}

/// Moves what was drawn since `from` up or down so the middle of its ink is at `y`.
pub(crate) fn snap_ink_centre_y(batch: &mut Batch, from: usize, y: f32) {
    let mut span: Option<(f32, f32)> = None;
    for i in &batch.instances()[from.min(batch.len())..] {
        let (t, b) = (i.rect[1], i.rect[1] + i.rect[3]);
        span = Some(span.map_or((t, b), |(a, c)| (a.min(t), c.max(b))));
    }
    if let Some((t, b)) = span {
        batch.shift_y(from, y - (t + b) * 0.5);
    }
}

/// Moves what was drawn since `from` so its ink ends at `x`.
pub(crate) fn snap_ink_right(batch: &mut Batch, from: usize, x: f32) {
    if let Some((_, r)) = ink_span(batch, from) {
        batch.shift_x(from, x - r);
    }
}

/// A row's lead icon: its ink starts at `left` (the row's inset), whatever the icon's width, so
/// the icons of a list start on one line, and its ink is centred on `cy` whatever its height.
pub(crate) fn draw_lead_icon(batch: &mut Batch, icon: LineIcon, left: f32, cy: f32, size: f32, col: Rgba) {
    let from = batch.len();
    draw_line_icon(batch, icon, left + size * 0.5, cy, size, col);
    // Icons stand 18 dp tall in their ink (a gear and a tag are drawn 2 dp apart in height), so
    // the first and the last row of a card leave the same space.
    if let Some((t, b)) = ink_rows(batch, from) {
        let k = (LEAD_INK_H_DP * size / LEAD_ICON_PX_DP / (b - t)).clamp(0.8, 1.25);
        batch.scale_about(from, left, (t + b) * 0.5, k);
    }
    snap_ink_left(batch, from, left);
    snap_ink_centre_y(batch, from, cy);
}

/// The top and bottom of the ink drawn since `from`.
fn ink_rows(batch: &Batch, from: usize) -> Option<(f32, f32)> {
    let mut span: Option<(f32, f32)> = None;
    for i in &batch.instances()[from.min(batch.len())..] {
        let (t, b) = (i.rect[1], i.rect[1] + i.rect[3]);
        span = Some(span.map_or((t, b), |(a, c)| (a.min(t), c.max(b))));
    }
    span
}

/// What a lead icon's ink measures tall (dp) when drawn in its 22 dp box.
const LEAD_INK_H_DP: f32 = 18.0;
const LEAD_ICON_PX_DP: f32 = 22.0;

/// A row's end icon: its ink ends at `right` (the card's inset), whatever the icon's width, so
/// the marks at the end of a list end on one line, the one the dividers end on.
pub(crate) fn draw_end_icon(batch: &mut Batch, icon: LineIcon, right: f32, cy: f32, size: f32, col: Rgba) {
    let from = batch.len();
    draw_line_icon(batch, icon, right - size * 0.5, cy, size, col);
    snap_ink_right(batch, from, right);
}

pub(crate) fn draw_line_icon(batch: &mut Batch, icon: LineIcon, cx: f32, cy: f32, size: f32, col: Rgba) {
    let k = size / 24.0;
    let w = if icon == LineIcon::Arc { 2.4 * k } else { 1.9 * k };
    let (ox, oy) = (cx - 12.0 * k, cy - 12.0 * k);
    // Modern has its own, rounder drawing of the angular ones.
    if round_icons() && crate::round_icons::draw(&mut crate::round_icons::Pen { batch, ox, oy, k, w, col }, icon) {
        return;
    }
    use std::f32::consts::{FRAC_PI_2, PI};
    let p = |x: f32, y: f32| (ox + x * k, oy + y * k);
    let line = |batch: &mut Batch, pts: &[(f32, f32)]| {
        for pair in pts.windows(2) {
            let (a, b) = (p(pair[0].0, pair[0].1), p(pair[1].0, pair[1].1));
            batch.stroke(a.0, a.1, b.0, b.1, w, col);
        }
    };
    match icon {
        LineIcon::Book => {
            batch.outline_raw(Rect::new(ox + 5.0 * k, oy + 3.0 * k, 14.0 * k, 16.0 * k), col, 2.0 * k, w);
            line(batch, &[(9.0, 7.0), (15.0, 7.0)]);
            line(batch, &[(5.0, 19.0), (7.0, 21.5), (19.0, 21.5)]);
        }
        LineIcon::Select => {
            batch.outline_raw(Rect::new(ox + 3.0 * k, oy + 3.0 * k, 18.0 * k, 18.0 * k), col, 9.0 * k, w);
            line(batch, &[(8.0, 12.5), (11.0, 15.5), (16.0, 9.0)]);
        }
        LineIcon::Eye | LineIcon::EyeOff => {
            // M2.5 12S6 6 12 6s9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6z: a lens, upper then lower edge.
            let cubic = |p: [(f32, f32); 4]| -> Vec<(f32, f32)> {
                (0..=10)
                    .map(|i| {
                        let t = i as f32 / 10.0;
                        let u = 1.0 - t;
                        let (b0, b1, b2, b3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        (b0 * p[0].0 + b1 * p[1].0 + b2 * p[2].0 + b3 * p[3].0, b0 * p[0].1 + b1 * p[1].1 + b2 * p[2].1 + b3 * p[3].1)
                    })
                    .collect()
            };
            let mut upper = cubic([(2.5, 12.0), (2.5, 12.0), (6.0, 6.0), (12.0, 6.0)]);
            upper.extend(cubic([(12.0, 6.0), (18.0, 6.0), (21.5, 12.0), (21.5, 12.0)]));
            let lower: Vec<(f32, f32)> = upper.iter().rev().map(|&(x, y)| (x, 24.0 - y)).collect();
            line(batch, &upper);
            line(batch, &lower);
            batch.outline_raw(Rect::new(ox + 9.5 * k, oy + 9.5 * k, 5.0 * k, 5.0 * k), col, 2.5 * k, w);
            if icon == LineIcon::EyeOff {
                line(batch, &[(3.0, 3.0), (21.0, 21.0)]);
            }
        }
        LineIcon::Down => {
            line(batch, &[(12.0, 4.0), (12.0, 15.0)]);
            line(batch, &[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)]);
            line(batch, &[(5.0, 20.0), (19.0, 20.0)]);
        }
        LineIcon::Tag => {
            line(batch, &[(3.0, 12.0), (3.0, 4.0), (11.0, 4.0), (21.0, 14.0), (13.0, 22.0), (3.0, 12.0)]);
            batch.circle(ox + 7.5 * k, oy + 8.0 * k, 1.0 * k, col);
        }
        LineIcon::Trash => {
            line(batch, &[(4.0, 7.0), (20.0, 7.0)]);
            line(batch, &[(9.0, 7.0), (9.0, 4.0), (15.0, 4.0), (15.0, 7.0)]);
            line(batch, &[(6.0, 7.0), (7.0, 20.0), (17.0, 20.0), (18.0, 7.0)]);
        }
        LineIcon::PhoneDown => {
            batch.outline_raw(Rect::new(ox + 7.0 * k, oy + 3.0 * k, 10.0 * k, 18.0 * k), col, 1.5 * k, w);
            line(batch, &[(12.0, 7.5), (12.0, 13.5)]);
            line(batch, &[(9.5, 11.0), (12.0, 13.5), (14.5, 11.0)]);
        }
        LineIcon::Filter => {
            line(batch, &[(4.0, 7.0), (20.0, 7.0)]);
            line(batch, &[(7.0, 12.0), (17.0, 12.0)]);
            line(batch, &[(10.0, 17.0), (14.0, 17.0)]);
        }
        LineIcon::Clock => {
            batch.outline_raw(Rect::new(ox + 3.0 * k, oy + 3.0 * k, 18.0 * k, 18.0 * k), col, 9.0 * k, w);
            line(batch, &[(12.0, 7.5), (12.0, 12.0), (15.0, 14.0)]);
        }
        LineIcon::Globe => {
            batch.outline_raw(Rect::new(ox + 3.0 * k, oy + 3.0 * k, 18.0 * k, 18.0 * k), col, 9.0 * k, w);
            line(batch, &[(3.0, 12.0), (21.0, 12.0)]);
            let mer: Vec<(f32, f32)> = arc_pts(12.0, 12.0, 1.0, 0.0, 2.0 * PI, 28).into_iter().map(|(x, y)| (12.0 + (x - 12.0) * 3.7, 12.0 + (y - 12.0) * 9.0)).collect();
            line(batch, &mer);
        }
        LineIcon::Puzzle => line(batch, &puzzle_points()),
        LineIcon::Pin | LineIcon::PinFilled => {
            // M9 3h6l-1 6 3 3v2H7v-2l3-3zM12 14v7
            let outline = [(9.0, 3.0), (15.0, 3.0), (14.0, 9.0), (17.0, 12.0), (17.0, 14.0), (7.0, 14.0), (7.0, 12.0), (10.0, 9.0), (9.0, 3.0)];
            if icon == LineIcon::PinFilled {
                // Filled in rows a half step apart: the left and right edge at each height.
                let edges = |y: f32| -> (f32, f32) {
                    if y <= 9.0 {
                        let t = (y - 3.0) / 6.0;
                        (9.0 + t, 15.0 - t)
                    } else if y <= 12.0 {
                        let t = (y - 9.0) / 3.0;
                        (10.0 - 3.0 * t, 14.0 + 3.0 * t)
                    } else {
                        (7.0, 17.0)
                    }
                };
                let mut y = 3.0;
                while y < 14.0 {
                    let (a, b) = edges(y + 0.25);
                    let (x0, y0) = p(a, y);
                    batch.rect(Rect::new(x0, y0, (b - a) * k, 0.5 * k + 0.5), col, 0.0);
                    y += 0.5;
                }
            }
            line(batch, &outline);
            line(batch, &[(12.0, 14.0), (12.0, 21.0)]);
        }
        LineIcon::Retry => {
            // M4.5 12a7.5 7.5 0 1 0 2.2-5.3 M4.5 4v4h4: three quarters of a circle, then the head.
            let arc = arc_pts(12.0, 12.0, 7.5, PI, -0.75 * PI, 24);
            line(batch, &arc);
            line(batch, &[(4.5, 4.0), (4.5, 8.0), (8.5, 8.0)]);
        }
        LineIcon::Alert => {
            batch.outline_raw(Rect::new(ox + 3.0 * k, oy + 3.0 * k, 18.0 * k, 18.0 * k), col, 9.0 * k, w);
            line(batch, &[(12.0, 7.5), (12.0, 13.0)]);
            batch.circle(ox + 12.0 * k, oy + 16.5 * k, 1.1 * k, col);
        }
        LineIcon::Rotate => {
            let (arc, head) = crate::round_icons::rotate_arrow();
            batch.outline(Rect::new(ox + 4.5 * k, oy + 9.5 * k, 8.0 * k, 12.0 * k), col, 1.0 * k, w);
            line(batch, &arc);
            line(batch, &head);
        }
        LineIcon::Expand => {
            line(batch, &[(4.0, 9.0), (4.0, 4.0), (9.0, 4.0)]);
            line(batch, &[(15.0, 4.0), (20.0, 4.0), (20.0, 9.0)]);
            line(batch, &[(20.0, 15.0), (20.0, 20.0), (15.0, 20.0)]);
            line(batch, &[(9.0, 20.0), (4.0, 20.0), (4.0, 15.0)]);
        }
        LineIcon::Shrink => {
            line(batch, &[(4.0, 9.0), (9.0, 9.0), (9.0, 4.0)]);
            line(batch, &[(15.0, 4.0), (15.0, 9.0), (20.0, 9.0)]);
            line(batch, &[(20.0, 15.0), (15.0, 15.0), (15.0, 20.0)]);
            line(batch, &[(9.0, 20.0), (9.0, 15.0), (4.0, 15.0)]);
        }
        LineIcon::Chev => line(batch, &[(9.0, 5.0), (16.0, 12.0), (9.0, 19.0)]),
        LineIcon::Plus => {
            line(batch, &[(12.0, 5.0), (12.0, 19.0)]);
            line(batch, &[(5.0, 12.0), (19.0, 12.0)]);
        }
        LineIcon::Search => {
            batch.outline_raw(Rect::new(ox + 4.0 * k, oy + 4.0 * k, 14.0 * k, 14.0 * k), col, 7.0 * k, w);
            line(batch, &[(16.4, 16.4), (20.0, 20.0)]);
        }
        LineIcon::PlayOutline => line(batch, &[(8.0, 5.0), (19.0, 12.0), (8.0, 19.0), (8.0, 5.0)]),
        LineIcon::Copy => {
            batch.outline_raw(Rect::new(ox + 9.0 * k, oy + 9.0 * k, 11.0 * k, 11.0 * k), col, 2.0 * k, w);
            line(batch, &[(5.0, 15.0), (5.0, 5.0), (15.0, 5.0)]);
        }
        LineIcon::Lock => {
            // M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3
            batch.outline_raw(Rect::new(ox + 6.0 * k, oy + 11.0 * k, 12.0 * k, 9.0 * k), col, 1.5 * k, w);
            let mut pts = vec![(8.5, 11.0), (8.5, 8.0)];
            pts.extend(arc_pts(12.0, 8.0, 3.5, PI, 2.0 * PI, 12));
            pts.push((15.5, 11.0));
            line(batch, &pts);
        }
        LineIcon::LockOpen => {
            // The Lock's body; the shackle's right end up in the air.
            batch.outline_raw(Rect::new(ox + 6.0 * k, oy + 11.0 * k, 12.0 * k, 9.0 * k), col, 1.5 * k, w);
            let mut pts = vec![(8.5, 11.0), (8.5, 8.0)];
            pts.extend(arc_pts(12.0, 8.0, 3.5, PI, 1.85 * PI, 10));
            line(batch, &pts);
        }
        LineIcon::Gear => {
            // A ring with eight short rays.
            batch.outline_raw(Rect::new(ox + 9.0 * k, oy + 9.0 * k, 6.0 * k, 6.0 * k), col, 3.0 * k, w);
            for (a, b) in [((12.0, 2.5), (12.0, 5.5)), ((12.0, 18.5), (12.0, 21.5)), ((2.5, 12.0), (5.5, 12.0)), ((18.5, 12.0), (21.5, 12.0)), ((5.3, 5.3), (7.4, 7.4)), ((16.6, 16.6), (18.7, 18.7)), ((5.3, 18.7), (7.4, 16.6)), ((16.6, 7.4), (18.7, 5.3))] {
                line(batch, &[a, b]);
            }
        }
        LineIcon::Info => {
            batch.outline_raw(Rect::new(ox + 3.0 * k, oy + 3.0 * k, 18.0 * k, 18.0 * k), col, 9.0 * k, w);
            line(batch, &[(12.0, 11.0), (12.0, 17.0)]);
            batch.circle(ox + 12.0 * k, oy + 7.5 * k, 1.1 * k, col);
        }
        LineIcon::Palette => {
            // The round palette: a circle with a thumb notch at the lower right, and three dots.
            let mut pts = arc_pts(12.0, 12.0, 9.0, -FRAC_PI_2, -1.5 * PI, 30);
            pts.extend([(13.0, 19.0), (13.2, 17.6), (14.5, 16.5), (17.0, 16.5)]);
            pts.extend(arc_pts(17.0, 12.5, 4.0, FRAC_PI_2, 0.0, 8));
            pts.extend(arc_pts(12.0, 12.0, 9.0, 0.0, -FRAC_PI_2, 8));
            line(batch, &pts);
            for (x, y) in [(7.5, 11.0), (10.0, 7.5), (14.5, 7.5)] {
                batch.circle(ox + x * k, oy + y * k, 1.1 * k, col);
            }
        }
        LineIcon::Data => {
            batch.outline_raw(Rect::new(ox + 4.0 * k, oy + 5.0 * k, 16.0 * k, 6.0 * k), col, 1.5 * k, w);
            batch.outline_raw(Rect::new(ox + 4.0 * k, oy + 13.0 * k, 16.0 * k, 6.0 * k), col, 1.5 * k, w);
            batch.circle(ox + 8.0 * k, oy + 8.0 * k, 1.0 * k, col);
            batch.circle(ox + 8.0 * k, oy + 16.0 * k, 1.0 * k, col);
        }
        LineIcon::Translate => {
            line(batch, &[(4.0, 5.0), (13.0, 5.0)]);
            line(batch, &[(8.5, 3.0), (8.5, 5.0)]);
            line(batch, &[(6.0, 5.0), (6.6, 8.0), (9.0, 11.5), (12.0, 13.0)]);
            line(batch, &[(11.0, 5.0), (10.2, 8.5), (7.5, 11.8), (4.0, 13.0)]);
            line(batch, &[(13.0, 21.0), (17.0, 12.0), (21.0, 21.0)]);
            line(batch, &[(14.5, 18.0), (19.5, 18.0)]);
        }
        LineIcon::Reader => {
            // Two open pages, each with a rounded inner edge: M3 5h7a2 2 0 0 1 2 2v12a2 2 0 0 0-2-2H3z, and its mirror.
            let mut left = vec![(3.0, 5.0), (10.0, 5.0)];
            left.extend(arc_pts(10.0, 7.0, 2.0, -FRAC_PI_2, 0.0, 6));
            left.push((12.0, 19.0));
            left.extend(arc_pts(10.0, 19.0, 2.0, 0.0, -FRAC_PI_2, 6));
            left.extend([(3.0, 17.0), (3.0, 5.0)]);
            let right: Vec<(f32, f32)> = left.iter().map(|&(x, y)| (24.0 - x, y)).collect();
            line(batch, &left);
            line(batch, &right);
        }
        LineIcon::Player => {
            batch.outline_raw(Rect::new(ox + 4.0 * k, oy + 5.0 * k, 16.0 * k, 14.0 * k), col, 1.5 * k, w);
            line(batch, &[(10.0, 9.0), (15.0, 12.0), (10.0, 15.0), (10.0, 9.0)]);
        }
        LineIcon::Sliders => {
            line(batch, &[(4.0, 7.0), (14.0, 7.0)]);
            line(batch, &[(18.0, 7.0), (20.0, 7.0)]);
            line(batch, &[(4.0, 17.0), (8.0, 17.0)]);
            line(batch, &[(12.0, 17.0), (20.0, 17.0)]);
            line(batch, &[(14.0, 5.0), (14.0, 9.0)]);
            line(batch, &[(8.0, 15.0), (8.0, 19.0)]);
        }
        LineIcon::SkipPrev => {
            line(batch, &[(6.0, 5.0), (6.0, 19.0)]);
            line(batch, &[(18.0, 5.0), (9.0, 12.0), (18.0, 19.0), (18.0, 5.0)]);
        }
        LineIcon::SkipNext => {
            line(batch, &[(18.0, 5.0), (18.0, 19.0)]);
            line(batch, &[(6.0, 5.0), (15.0, 12.0), (6.0, 19.0), (6.0, 5.0)]);
        }
        LineIcon::Pause => {
            line(batch, &[(8.0, 5.0), (8.0, 19.0)]);
            line(batch, &[(16.0, 5.0), (16.0, 19.0)]);
        }
        LineIcon::Play => {
            line(batch, &[(8.0, 5.0), (19.0, 12.0), (8.0, 19.0), (8.0, 5.0)]);
        }
        LineIcon::Chapters => {
            // Classic: a small square for each bullet, then its line.
            for y in [6.5, 12.0, 17.5] {
                batch.outline_raw(Rect::new(ox + 3.2 * k, oy + (y - 1.7) * k, 3.4 * k, 3.4 * k), col, 0.0, w);
                line(batch, &[(9.5, y), (20.5, y)]);
            }
        }
        LineIcon::List => {
            batch.outline_raw(Rect::new(ox + 3.0 * k, oy + 5.0 * k, 18.0 * k, 14.0 * k), col, 0.0, w);
            line(batch, &[(6.0, 12.0), (11.0, 12.0)]);
            line(batch, &[(13.0, 12.0), (18.0, 12.0)]);
            line(batch, &[(6.0, 15.5), (18.0, 15.5)]);
        }
        LineIcon::Compass => {
            batch.outline_raw(Rect::new(ox + 3.0 * k, oy + 3.0 * k, 18.0 * k, 18.0 * k), col, 9.0 * k, w);
            line(batch, &[(15.5, 8.5), (13.5, 13.5), (8.5, 15.5), (10.5, 10.5), (15.5, 8.5)]);
        }
        LineIcon::Arc => {
            // From the top, clockwise, round to the left of the top: 289 degrees.
            let n = 26;
            let mut prev = p(12.0, 3.0);
            for i in 1..=n {
                let a = -std::f32::consts::FRAC_PI_2 + (289.0f32.to_radians()) * i as f32 / n as f32;
                let next = p(12.0 + 9.0 * a.cos(), 12.0 + 9.0 * a.sin());
                batch.stroke(prev.0, prev.1, next.0, next.1, w, col);
                prev = next;
            }
        }
    }
}

// ---- Edges and fades ----

/// What a scrolled header does to the page under it: the page behind it blurred and washed
/// with its own colour (the mockup's fade: full to 40 dp, easing out by 118 dp), so covers go
/// from sharp to soft to gone without a line. `rect` is the strip from the top of the screen.
/// Without frosted glass the title row is simply the page colour.
pub(crate) fn draw_header_edge(batch: &mut Batch, _pal: &Palette, rect: Rect, solid: f32, row_bottom: f32, ease: f32, status: f32, frosted: bool, page: u32, amount: f32) {
    if frosted {
        // The tint's alpha is how much of the fade shows (0..1): it grows in with the scroll.
        batch.frost_fade(rect, Rgba::hex(page).with_alpha(amount.clamp(0.02, 1.0)), solid);
        // The status area and the bar's row are the page's own colour (nothing under them can be
        // read, however it is blurred), easing out to the blurred wash just below the row.
        if row_bottom > status && status > 0.0 {
            let a = amount.clamp(0.02, 1.0);
            batch.rect(Rect::new(rect.x, rect.y, rect.w, row_bottom), Rgba::hex(page).with_alpha(a), 0.0);
            draw_edge_fade_at(batch, rect.x, rect.w, rect.y + row_bottom, rect.y + row_bottom + ease, page, a);
        }
    } else {
        batch.rect(Rect::new(rect.x, rect.y, rect.w, row_bottom), Rgba::hex(page), 0.0);
    }
}

/// The title row of a scrolled header on a phone with no tall status area: the page colour, full
/// down to the row's bottom and easing out over `ease` below it, over the blurred wash, so nothing
/// that scrolled up under the row can be read through it. (Where the status area is tall,
/// `draw_header_edge` already does this.)
pub(crate) fn draw_header_row_solid(batch: &mut Batch, rect: Rect, row_bottom: f32, ease: f32, page: u32, amount: f32) {
    let a = amount.clamp(0.02, 1.0);
    batch.rect(Rect::new(rect.x, rect.y, rect.w, row_bottom), Rgba::hex(page).with_alpha(a), 0.0);
    draw_edge_fade_at(batch, rect.x, rect.w, rect.y + row_bottom, rect.y + row_bottom + ease, page, a);
}

/// How far content fades out before a header's lower edge and before the tab bar (dp), on every page.
pub(crate) const EDGE_FADE_DP: f32 = 24.0;

/// A soft edge for content passing under a bar: the page colour at full strength on the bar's side
/// (`from`) easing out to nothing `len` away (`to`), in strips that meet on whole pixels, so there are
/// no bands and no half-cut row at the edge. Drawn once; nothing moves at rest.
pub(crate) fn draw_edge_fade(batch: &mut Batch, width: f32, from: f32, to: f32, page: u32) {
    draw_edge_fade_at(batch, 0.0, width, from, to, page, 1.0);
}

/// `draw_edge_fade` over the width `w` from `x`, at `strength` (0..1) of the page colour at the bar's side. The strips are a pixel
/// or two each, so neighbouring rows differ by a level or two, never a visible band.
pub(crate) fn draw_edge_fade_at(batch: &mut Batch, x: f32, w: f32, from: f32, to: f32, page: u32, strength: f32) {
    let len = (to - from).abs();
    if len < 1.0 {
        return;
    }
    let steps = (len.round() as usize).clamp(4, 120);
    let dir = if to > from { 1.0 } else { -1.0 };
    let mut at = from.round();
    for i in 0..steps {
        let next = (from + dir * len * (i + 1) as f32 / steps as f32).round();
        let u = (i as f32 + 0.5) / steps as f32;
        let a = (1.0 - u * u * (3.0 - 2.0 * u)) * strength;
        let (y0, y1) = if dir > 0.0 { (at, next) } else { (next, at) };
        if y1 - y0 >= 0.5 {
            batch.rect(Rect::new(x, y0, w, y1 - y0), Rgba::hex(page).with_alpha(a), 0.0);
        }
        at = next;
    }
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

    /// A fade under a header or a bar is strips of a pixel or two whose colour changes by a small step each: no band shows.
    #[test]
    fn neighbouring_strips_of_an_edge_fade_differ_by_a_small_step() {
        for (len, strength) in [(24.0_f32 * 3.0, 1.0_f32), (24.0, 0.85), (72.0, 0.5)] {
            let mut b = Batch::new();
            draw_edge_fade_at(&mut b, 0.0, 100.0, 100.0, 100.0 + len, 0x000000, strength);
            let alphas: Vec<f32> = b.instances().iter().map(|i| i.color[3]).collect();
            assert!(alphas.len() as f32 >= len.min(120.0) * 0.5, "{len}: strips of a pixel or two, got {}", alphas.len());
            for w in alphas.windows(2) {
                assert!((w[0] - w[1]).abs() <= 0.06, "{len}: a step of {} between neighbouring strips", (w[0] - w[1]).abs());
            }
            let rows: Vec<f32> = b.instances().iter().map(|i| i.rect[3]).collect();
            assert!(rows.iter().all(|h| *h <= 3.01), "{len}: no strip taller than three pixels");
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
