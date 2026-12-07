//! The loading parts, drawn the way Apple's kit draws them (measured from its pictures in
//! `apple-kit/Progress_Indicators_*`) and as Classic's flat square twin.
//!
//! * The activity indicator: eight rounded spokes round a hollow middle, the head spoke at 60%
//!   and each one behind it 7.5 points weaker, down to 9%. Kit sizes (outer diameter): small 14,
//!   regular 20, large 35 dp. Dark pages draw it in `#EBEBF5`, light ones in `#3C3C43`.
//! * The progress bar: 4 dp high, a fully rounded track (grey at 36% dark, 20% light) and an
//!   accent fill, no knob. A bar with nothing done shows its track only.
//! * Classic: eight small flat accent squares round the same hollow, stepping slowly (four steps a
//!   second, one under Reduce motion), and a square flat bar. No shadow, glass or easing.
//!
//! Nothing is allocated: the spokes are computed in place. The turn comes from the app's
//! indicator clock (`AppState::spin_phase`), which the frame clock moves.

use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};

use crate::palette::{over, Palette};

/// Spokes in the kit's indicator.
pub(crate) const SPOKES: usize = 8;
/// The kit's three sizes: outer diameter in dp.
pub(crate) const SMALL_DP: f32 = 14.0;
pub(crate) const REGULAR_DP: f32 = 20.0;
pub(crate) const LARGE_DP: f32 = manga_core::ui::glass_parts::SPINNER_LARGE_DP;
/// The progress bar's height in dp (Modern) and Classic's thinner one.
pub(crate) const BAR_DP: f32 = 4.0;
pub(crate) const CLASSIC_BAR_DP: f32 = 3.0;
/// Where a spoke starts and how thick it is, as shares of the outer radius.
const INNER: f32 = 0.30;
const THICK: f32 = 0.27;
/// The head spoke's strength and the step down for each one behind it, the weakest allowed.
const HEAD_ALPHA: f32 = 0.60;
const STEP_ALPHA: f32 = 0.0745;
const LEAST_ALPHA: f32 = 0.09;
/// Steps a second of Modern's indicator and of Classic's.
const MODERN_STEPS_S: f32 = manga_core::ui::glass_parts::INDICATOR_STEPS_S;
const CLASSIC_STEPS_S: f32 = 4.0;
/// The bar's grey: the kit's secondary fill (120, 120, 128) at this strength.
const TRACK: u32 = 0x787880;
const TRACK_DARK: f32 = 0.36;
const TRACK_LIGHT: f32 = 0.20;

/// How strong the spoke `age` steps behind the head is (0 = the head).
pub(crate) fn spoke_alpha(age: usize) -> f32 {
    (HEAD_ALPHA - STEP_ALPHA * age as f32).max(LEAST_ALPHA)
}

/// Which spoke is the head at `phase` seconds, at `per_s` steps a second.
pub(crate) fn head_step(phase: f32, per_s: f32) -> usize {
    (phase.max(0.0) * per_s) as usize % SPOKES
}

/// The ink of the kit's indicator on a page of this palette.
pub(crate) fn ink(pal: &Palette) -> u32 {
    let l = |sh: u32| ((pal.bg >> sh) & 0xFF) as u32;
    if l(16) + l(8) + l(0) < 3 * 128 {
        0xEBEBF5
    } else {
        0x3C3C43
    }
}

/// True where the kit's round look is drawn (Modern), false for Classic's flat one.
fn kit(pal: &Palette) -> bool {
    pal.round && !pal.square
}

/// An activity indicator of outer `diameter` (px) centred on (`cx`, `cy`), turned to `phase`.
pub(crate) fn draw_activity(batch: &mut Batch, pal: &Palette, phase: f32, cx: f32, cy: f32, diameter: f32) {
    let r = diameter * 0.5;
    if kit(pal) {
        let head = head_step(phase, MODERN_STEPS_S);
        let w = (r * THICK).max(1.5);
        let ink = ink(pal);
        for i in 0..SPOKES {
            let a = i as f32 / SPOKES as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let (c, s) = (a.cos(), a.sin());
            // Round caps stand half a width past the ends, so the ends sit that far in.
            let (r0, r1) = (r * INNER + w * 0.5, r - w * 0.5);
            // One solid colour per spoke (the ink at its strength over the page): the dots a
            // stroke is made of show no bumps where they overlap.
            let col = over(ink, spoke_alpha((head + SPOKES - i) % SPOKES), pal.bg);
            batch.stroke(cx + c * r0, cy + s * r0, cx + c * r1, cy + s * r1, w, Rgba::hex(col));
        }
    } else {
        let head = head_step(phase, CLASSIC_STEPS_S);
        let side = (r * 0.36).max(2.0);
        for i in 0..SPOKES {
            let a = i as f32 / SPOKES as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let ring = r - side * 0.5;
            let col = over(pal.accent, spoke_alpha((head + SPOKES - i) % SPOKES) / HEAD_ALPHA, pal.bg);
            batch.rect(Rect::new(cx + a.cos() * ring - side * 0.5, cy + a.sin() * ring - side * 0.5, side, side), Rgba::hex(col), 0.0);
        }
    }
}

/// The pull-to-refresh form of the indicator: the first `fill` (0 to 1) of its spokes are lit
/// as the page is pulled, the rest stay faint. Round in Modern, square in Classic.
pub(crate) fn draw_pull_ring(batch: &mut Batch, pal: &Palette, fill: f32, cx: f32, cy: f32, diameter: f32) {
    let lit = (fill.clamp(0.0, 1.0) * SPOKES as f32).round() as usize;
    let r = diameter * 0.5;
    for i in 0..SPOKES {
        let a = i as f32 / SPOKES as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let (c, s) = (a.cos(), a.sin());
        let strength = if i < lit { HEAD_ALPHA } else { LEAST_ALPHA };
        if kit(pal) {
            let w = (r * THICK).max(1.5);
            let col = over(ink(pal), strength, pal.bg);
            batch.stroke(cx + c * (r * INNER + w * 0.5), cy + s * (r * INNER + w * 0.5), cx + c * (r - w * 0.5), cy + s * (r - w * 0.5), w, Rgba::hex(col));
        } else {
            let side = (r * 0.36).max(2.0);
            let ring = r - side * 0.5;
            let col = over(pal.accent, strength / HEAD_ALPHA, pal.bg);
            batch.rect(Rect::new(cx + c * ring - side * 0.5, cy + s * ring - side * 0.5, side, side), Rgba::hex(col), 0.0);
        }
    }
}

/// A progress bar in `bar` (its height is the bar's), `frac` 0 to 1 done.
pub(crate) fn draw_bar(batch: &mut Batch, pal: &Palette, bar: Rect, frac: f32) {
    let frac = frac.clamp(0.0, 1.0);
    if kit(pal) {
        let dark = ink(pal) == 0xEBEBF5;
        batch.rect(bar, Rgba::hex(TRACK).with_alpha(if dark { TRACK_DARK } else { TRACK_LIGHT }), bar.h * 0.5);
        if frac > 0.0 {
            // A rounded fill is never shorter than it is high.
            batch.rect(Rect::new(bar.x, bar.y, (bar.w * frac).max(bar.h), bar.h), Rgba::hex(pal.accent), bar.h * 0.5);
        }
    } else {
        batch.rect(bar, Rgba::hex(pal.accent).with_alpha(0.18), 0.0);
        if frac > 0.0 {
            batch.rect(Rect::new(bar.x, bar.y, bar.w * frac, bar.h), Rgba::hex(pal.accent), 0.0);
        }
    }
}
