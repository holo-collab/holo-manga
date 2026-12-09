//! The numbers of Modern's glass (the approved "Subtle" look of the glass mockup), kept in one
//! table that both drawing engines take their shader constants from, so the two cannot drift.
//! Lengths are in dp (the shaders scale them by the screen's density).

/// The strength: 0.38 is Subtle, the default.
pub const K: f32 = 0.38;

/// `(name, value)`: every constant the glass shader reads. `consts_wgsl` and `consts_glsl` write
/// these out for the two shader languages.
pub const TABLE: &[(&str, f32)] = &[
    ("G_K", K),
    // The rim bevel: this share of the shorter side, kept between a minimum and a maximum.
    ("G_BEVEL_FRAC", 0.42),
    ("G_BEVEL_MIN", 9.0),
    ("G_BEVEL_MAX", 20.0),
    // How far the page sample moves toward the middle at the very rim.
    ("G_BEND", 26.0 * K),
    // How much of the middle is the blurred page (less at the rim, where it is sharper).
    ("G_BLUR_MIX", 0.88),
    ("G_BLUR_RIM", 0.25),
    // The colour boost.
    ("G_SAT", 1.0 + 0.35 * K),
    // The tint: larger glass is thicker (more tint), never more than the cap, thinner at the rim.
    ("G_TINT_BIG", 0.7),
    ("G_TINT_CAP", 0.8),
    ("G_TINT_RIM", 0.5),
    // The light edge, in the mockup's terms.
    ("G_RIM_POW", 3.0),
    // Glass at rest (not a lens): the edge light reaches this many dp in, at this share of its
    // strength, so the body is flat with one thin bright rim (Apple's kit).
    ("G_RIM_REACH", 4.0),
    ("G_RIM_REST", 0.35),
    ("G_RIM_BASE", 0.05),
    ("G_RIM_NEAR", 0.05),
    ("G_RIM_TOWARD", 0.55),
    ("G_RIM_AWAY", 0.22),
    ("G_RIM_LIGHT_THEME", 0.8),
    ("G_LIGHT_X", -0.55),
    ("G_LIGHT_Y", -0.83),
    // The dark return edge of the light theme.
    ("G_DARK_EDGE", 0.10),
    ("G_DARK_EDGE_POW", 6.0),
    // A tab mark (the capsule of the tab bar and of the side rail): as it turns from the flat
    // capsule into the lens, its press light comes up with its lens amount, to this much.
    ("G_MARK_PRESS", 0.6),
    // Press light.
    ("G_PRESS_BASE", 0.05),
    ("G_PRESS_GLOW", 0.30),
    ("G_PRESS_REACH", 40.0),
    ("G_PRESS_REACH_THICK", 30.0),
    // Glass this tall (dp) counts as large: the shadow and the tint are at their deepest.
    ("G_BIG_H", 200.0),
    // Large glass: from this height (dp) up to G_BIG_FULL the glass turns from the normal frost to
    // a heavy one (all blurred page, blurred again wide, this much tint), so that under a panel
    // of about 200 dp and taller the page's text can no longer be read, while its colours still
    // come through. Under it (buttons, the tab bar, thumbs) nothing changes.
    ("G_BIG_FROM", 100.0),
    // ... and from this height up the heavy frost is whole (a question with two buttons is
    // about 170 dp tall and must already hide the words under it).
    ("G_BIG_FULL", 160.0),
    ("G_BIG_TINT", 0.88),
    // Large glass also frosts much harder: the blurred page is averaged again over a disc
    // this many dp across its radius, so text under a panel melts instead of being painted over.
    ("G_BIG_FROST", 26.0),
    // The light theme's bars (about 60 dp tall, over the page's covers) take that wide frost too, at this share, from the first
    // height to the second (dp): the pale gaps between covers would otherwise show as bright bands through a narrow blur.
    ("G_LIGHT_FROST", 1.0),
    // ... and its tint comes this share of the way toward the large glass's.
    ("G_LIGHT_TINT_SHARE", 0.55),
    ("G_LIGHT_FROST_FROM", 40.0),
    ("G_LIGHT_FROST_FULL", 60.0),
    // The fade under a scrolled header (the mockup's `edge`): full to FADE_START_DP from the top
    // of the screen, easing to nothing at FADE_END_DP; at full it is this share of the page
    // mixed this far toward the page colour from the blurred page.
    ("G_FADE_STRENGTH", FADE_STRENGTH),
    ("G_FADE_PAGE_MIX", FADE_PAGE_MIX),
];

pub const FADE_START_DP: f32 = 40.0;
pub const FADE_END_DP: f32 = 118.0;
pub const FADE_STRENGTH: f32 = 0.85;
pub const FADE_PAGE_MIX: f32 = 0.55;
/// The bar row under the status area and a small gap under it, in dp: the fade is at full strength over it.
pub const FADE_BAR_ROW_DP: f32 = 66.0;

/// The fade for a status area `top_ins_dp` tall: `(height, solid)` in dp, the fade being full to
/// `solid` and easing to nothing at `height`. With a status area the full part covers it and the
/// bar's row under it; a computer (none) keeps the design's numbers.
pub fn fade_extent(top_ins_dp: f32) -> (f32, f32) {
    if top_ins_dp <= 0.0 {
        return (FADE_END_DP, FADE_START_DP);
    }
    let solid = top_ins_dp + FADE_BAR_ROW_DP;
    (solid + (FADE_END_DP - FADE_START_DP), solid)
}

/// How much of the page the fade replaces at `y_dp` from the top, for that status area.
pub fn fade_at_in(y_dp: f32, top_ins_dp: f32) -> f32 {
    let (end, start) = fade_extent(top_ins_dp);
    (1.0 - smoothstep(start, end, y_dp)) * FADE_STRENGTH
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of the page the fade replaces at `y` dp from the top of the screen: the mockup's
/// `(1 - smoothstep(40, 118, y)) * .85`. The shaders compute the same from the same constants.
pub fn fade_at(y_dp: f32) -> f32 {
    (1.0 - smoothstep(FADE_START_DP, FADE_END_DP, y_dp)) * FADE_STRENGTH
}

#[cfg(test)]
mod fade_tests {
    use super::*;

    /// The mockup's numbers worked out by hand from `(1 - smoothstep(40, 118, y)) * .85`.
    #[test]
    fn the_fade_follows_the_mockups_formula() {
        let mock = |y: f32| {
            let t = ((y - 40.0) / 78.0).clamp(0.0, 1.0);
            (1.0 - t * t * (3.0 - 2.0 * t)) * 0.85
        };
        for y in [0.0, 20.0, 40.0, 60.0, 80.0, 100.0, 118.0, 140.0] {
            assert!((fade_at(y) - mock(y)).abs() < 0.03, "y={y}");
        }
        assert_eq!(fade_at(0.0), 0.85);
        assert_eq!(fade_at(140.0), 0.0);
        assert!(fade_at(60.0) > 0.6 && fade_at(100.0) < 0.15);
    }

    /// The status area and the bar's row under it are never left with the page readable: the
    /// fade is at full strength over all of it, whatever the phone's status area height.
    #[test]
    fn the_fade_covers_the_status_area_and_the_bar_row_whatever_its_height() {
        for top in [24.0, 32.0, 40.0, 47.0, 54.0, 62.0, 70.0, 80.0] {
            let mut y = 0.0;
            while y < top + FADE_BAR_ROW_DP {
                assert!(fade_at_in(y, top) >= FADE_STRENGTH - 0.001, "status area {top} dp: weak fade at {y} dp");
                y += 1.0;
            }
            assert!(fade_at_in(top + FADE_BAR_ROW_DP + 80.0, top) < 0.01, "and it is gone further down");
        }
        assert_eq!(fade_extent(0.0), (FADE_END_DP, FADE_START_DP), "a computer is unchanged");
    }

    #[test]
    fn both_shader_languages_get_the_fade_numbers() {
        assert!(consts_wgsl().contains("G_FADE_STRENGTH: f32 = 0.85"));
        assert!(consts_glsl().contains("G_FADE_PAGE_MIX = 0.55"));
    }
}

/// The table as `const` lines of WGSL.
pub fn consts_wgsl() -> String {
    TABLE.iter().map(|(n, v)| format!("const {n}: f32 = {v:?};\n")).collect()
}

/// The table as `const` lines of GLSL ES.
pub fn consts_glsl() -> String {
    TABLE.iter().map(|(n, v)| format!("const float {n} = {v:?};\n")).collect()
}

/// The tint of the glass: dark neutral grey `(0.11, 0.11, 0.11)` at 0.49, light white at 0.53.
pub fn tint(dark: bool) -> [f32; 4] {
    if dark { [0.11, 0.11, 0.11, 0.49] } else { [1.0, 1.0, 1.0, 0.53] }
}

/// How large glass of this height counts, 0 (a button) to 1 (a menu or sheet).
pub fn big(h_dp: f32) -> f32 {
    (h_dp / 200.0).clamp(0.0, 1.0)
}

/// The shadow under glass of this height: `(down in dp, softness in dp, strength)`. Deeper for
/// larger glass.
///
/// A dark shadow shows far more on a pale page than on a dark one, so the light page gets a
/// fainter one that sits closer to the glass (the mockup board's strengths: about .07 under a
/// button, .13 under a menu).
pub fn shadow(h_dp: f32, dark: bool) -> (f32, f32, f32) {
    let big = big(h_dp);
    let (down, strength) = (5.0 + 9.0 * big, (0.20 + 0.22 * big) * (0.55 + 0.45 * K));
    let (near, faint) = if dark { (1.0, 1.0) } else { (SHADOW_LIGHT_DOWN, SHADOW_LIGHT_STRENGTH) };
    (down * near, 9.0 + 14.0 * big, strength * faint)
}

/// The light page's share of the dark page's shadow: how far down it falls, and how strong.
pub const SHADOW_LIGHT_DOWN: f32 = 0.6;
pub const SHADOW_LIGHT_STRENGTH: f32 = 0.42;

/// The live values a glass shape takes: constants for now, except where a control is already
/// drawn pressed. `press` 0..1 with the pointer at `touch` (shape-local px), `materialise` 0..1
/// (the glass forms by its bend and tint growing in), `thickness` 1..1.5.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Live {
    pub press: f32,
    pub touch: (f32, f32),
    pub materialise: f32,
    pub thickness: f32,
}

impl Default for Live {
    fn default() -> Live {
        Live { press: 0.0, touch: (0.0, 0.0), materialise: 1.0, thickness: 1.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_writes_every_constant_for_both_languages() {
        let (w, g) = (consts_wgsl(), consts_glsl());
        for (n, v) in TABLE {
            assert!(w.contains(&format!("const {n}: f32 = {v:?};")), "{n} missing in WGSL");
            assert!(g.contains(&format!("const float {n} = {v:?};")), "{n} missing in GLSL");
        }
        assert_eq!(w.lines().count(), TABLE.len());
    }

    #[test]
    fn the_numbers_are_the_approved_ones() {
        let get = |n: &str| TABLE.iter().find(|(k, _)| *k == n).unwrap().1;
        assert!((get("G_BEND") - 9.88).abs() < 0.01, "bend about 10 dp at the rim");
        assert!((get("G_SAT") - 1.133).abs() < 0.001);
        let (down, soft, s) = shadow(44.0, true);
        assert!(down > 5.0 && down < 8.0 && soft > 9.0 && s > 0.15 && s < 0.20);
        let (down_big, soft_big, s_big) = shadow(400.0, true);
        assert!((down_big - 14.0).abs() < 0.01 && (soft_big - 23.0).abs() < 0.01 && (s_big - 0.42 * 0.721).abs() < 0.01, "deeper for larger glass");
    }

    #[test]
    fn the_shadow_on_a_light_page_is_much_fainter_and_sits_closer() {
        // A dark shadow on a pale page shows far more than on a dark one, so the light page
        // gets the mockup board's strengths: about .066 under a button and .14 under a menu.
        for h in [44.0, 120.0, 400.0] {
            let (down_d, soft_d, s_d) = shadow(h, true);
            let (down_l, soft_l, s_l) = shadow(h, false);
            assert!(s_l < s_d * 0.5, "{h}: light {s_l} against dark {s_d}");
            assert!(down_l < down_d * 0.7, "{h}: it sits closer to the glass");
            assert_eq!(soft_l, soft_d, "{h}: as soft as before");
        }
        let (_, _, small) = shadow(44.0, false);
        let (_, _, big) = shadow(400.0, false);
        assert!((0.055..=0.08).contains(&small), "a button: {small}");
        assert!((0.12..=0.15).contains(&big), "a menu: {big}");
    }
}
