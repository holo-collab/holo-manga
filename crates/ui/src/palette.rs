//! One palette for every colour and shape the screens draw with. Classic is today's look;
//! Modern comes in a dark and a light version.

use manga_core::model::Look;
use manga_core::ui::AppState;

/// Colours are 0xRRGGBB. Radii are in dp (multiply by the screen density).
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: u32,
    /// The background in the desktop window.
    pub bg_desktop: u32,
    pub bar: u32,
    pub card: u32,
    pub raised: u32,
    pub div: u32,
    pub accent: u32,
    /// Text and icons drawn on the accent colour.
    pub on_accent: u32,
    pub text: u32,
    pub sub: u32,
    pub dim: u32,
    pub green: u32,
    pub orange: u32,
    pub red: u32,
    /// Cover and thumbnail placeholders, and the fill of switches and tick boxes.
    pub placeholder: u32,
    /// Popup menus.
    pub menu: u32,
    /// A strip set just below the page colour (info panels, the private library strip).
    pub surface_lo: u32,
    /// The thin line between list rows.
    pub row_div: u32,
    /// The blue-tinted notice banner.
    pub info_bg: u32,
    /// The warm-tinted "needs attention" card.
    pub warn_bg: u32,
    /// The message pop-up at the bottom.
    pub toast: u32,
    /// The hover tip.
    pub tooltip: u32,
    /// A switch's outline when off.
    pub switch_off: u32,
    /// A switch's knob when off.
    pub switch_off_knob: u32,
    /// Icons and labels of tabs that are not selected.
    pub nav_idle: u32,
    pub error_text: u32,
    pub warn_text: u32,
    /// The empty part of a progress bar, drawn at `track_alpha`.
    pub track: u32,
    pub track_alpha: f32,
    pub r_cover: f32,
    pub r_card: f32,
    pub r_button: f32,
    pub r_sheet: f32,
    /// Chips, pills and icon buttons are fully round.
    pub round: bool,
    /// Tint laid over blurred pictures when frosted glass is on (r, g, b, alpha).
    pub glass_tint: [f32; 4],
}

pub const CLASSIC: Palette = Palette {
    bg: 0x0C0C0C,
    bg_desktop: 0x000000,
    bar: 0x141414,
    card: 0x181818,
    raised: 0x181818,
    div: 0x262626,
    accent: 0x33B5E5,
    on_accent: 0x000000,
    text: 0xF5F5F5,
    sub: 0x9A9A9A,
    dim: 0x626262,
    green: 0x99CC00,
    orange: 0xFFBB33,
    red: 0xFF4444,
    placeholder: 0x222222,
    menu: 0x1A1A1A,
    surface_lo: 0x111111,
    row_div: 0x1E1E1E,
    info_bg: 0x132229,
    warn_bg: 0x1E1A12,
    toast: 0x202020,
    tooltip: 0x2A2A2A,
    switch_off: 0x444444,
    switch_off_knob: 0x555555,
    nav_idle: 0xC8C8C8,
    error_text: 0xE57373,
    warn_text: 0xE0A040,
    track: 0xFFFFFF,
    track_alpha: 0.12,
    r_cover: 0.0,
    r_card: 0.0,
    r_button: 0.0,
    r_sheet: 0.0,
    round: false,
    glass_tint: [18.0 / 255.0, 22.0 / 255.0, 29.0 / 255.0, 0.52],
};

pub const MODERN_DARK: Palette = Palette {
    bg: 0x0E1116,
    bg_desktop: 0x0B0D11,
    bar: 0x0E1116,
    card: 0x171B22,
    raised: 0x1B2029,
    div: 0x232934,
    accent: 0x4CB8F0,
    on_accent: 0x06121B,
    text: 0xF2F4F7,
    sub: 0xA4ACB9,
    dim: 0x6B7482,
    green: 0x99CC00,
    orange: 0xFFBB33,
    red: 0xFF4444,
    placeholder: 0x1B2029,
    menu: 0x1B2029,
    surface_lo: 0x0B0D11,
    row_div: 0x1A1F28,
    info_bg: 0x10222E,
    warn_bg: 0x211C12,
    toast: 0x232934,
    tooltip: 0x232934,
    switch_off: 0x4A5362,
    switch_off_knob: 0x5C6676,
    nav_idle: 0xC4CAD4,
    error_text: 0xE57373,
    warn_text: 0xE0A040,
    track: 0xFFFFFF,
    track_alpha: 0.12,
    r_cover: 14.0,
    r_card: 18.0,
    r_button: 27.0,
    r_sheet: 24.0,
    round: true,
    glass_tint: [18.0 / 255.0, 22.0 / 255.0, 29.0 / 255.0, 0.52],
};

pub const MODERN_LIGHT: Palette = Palette {
    bg: 0xF4F6F9,
    bg_desktop: 0xEEF1F5,
    bar: 0xF4F6F9,
    card: 0xFFFFFF,
    raised: 0xE6EAF0,
    div: 0xE1E5EB,
    accent: 0x0076B5,
    on_accent: 0xFFFFFF,
    text: 0x11151C,
    sub: 0x5A6372,
    dim: 0x7C8594,
    green: 0x3D7A00,
    orange: 0xB25F00,
    red: 0xC62828,
    placeholder: 0xE6EAF0,
    menu: 0xFFFFFF,
    surface_lo: 0xEAEDF2,
    row_div: 0xE9ECF1,
    info_bg: 0xDCEEF8,
    warn_bg: 0xFBF0DC,
    toast: 0xFFFFFF,
    tooltip: 0xFFFFFF,
    switch_off: 0x9AA3B0,
    switch_off_knob: 0x7C8594,
    nav_idle: 0x5A6372,
    error_text: 0xC62828,
    warn_text: 0x8F4E00,
    track: 0x000000,
    track_alpha: 0.12,
    r_cover: 14.0,
    r_card: 18.0,
    r_button: 27.0,
    r_sheet: 24.0,
    round: true,
    glass_tint: [248.0 / 255.0, 250.0 / 255.0, 252.0 / 255.0, 0.60],
};

/// The palette the screens draw with right now.
pub fn palette(st: &AppState) -> &'static Palette {
    if st.settings.look == Look::Classic {
        &CLASSIC
    } else if st.dark() {
        &MODERN_DARK
    } else {
        &MODERN_LIGHT
    }
}

fn linear(c: u32, shift: u32) -> f32 {
    let v = ((c >> shift) & 0xFF) as f32 / 255.0;
    if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn luminance(c: u32) -> f32 {
    0.2126 * linear(c, 16) + 0.7152 * linear(c, 8) + 0.0722 * linear(c, 0)
}

/// The WCAG contrast ratio between two colours: 1 (same) up to 21 (black on white).
pub fn contrast(a: u32, b: u32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_keeps_todays_colours() {
        let c = CLASSIC;
        assert_eq!(
            [c.bg, c.bg_desktop, c.bar, c.card, c.raised, c.div, c.accent, c.on_accent, c.text, c.sub, c.dim, c.green, c.orange, c.red],
            [0x0C0C0C, 0x000000, 0x141414, 0x181818, 0x181818, 0x262626, 0x33B5E5, 0x000000, 0xF5F5F5, 0x9A9A9A, 0x626262, 0x99CC00, 0xFFBB33, 0xFF4444]
        );
        assert_eq!(
            [c.placeholder, c.menu, c.surface_lo, c.row_div, c.info_bg, c.warn_bg, c.toast, c.tooltip, c.switch_off, c.switch_off_knob, c.nav_idle, c.error_text, c.warn_text, c.track],
            [0x222222, 0x1A1A1A, 0x111111, 0x1E1E1E, 0x132229, 0x1E1A12, 0x202020, 0x2A2A2A, 0x444444, 0x555555, 0xC8C8C8, 0xE57373, 0xE0A040, 0xFFFFFF]
        );
        assert_eq!([c.r_cover, c.r_card, c.r_button, c.r_sheet], [0.0; 4]);
        assert!(!c.round);
    }

    #[test]
    fn modern_text_is_readable_on_every_surface() {
        for (name, p) in [("dark", MODERN_DARK), ("light", MODERN_LIGHT)] {
            for surface in [p.bg, p.card, p.raised] {
                for text in [p.text, p.sub] {
                    let c = contrast(text, surface);
                    assert!(c >= 4.5, "{name}: {text:06X} on {surface:06X} is {c:.2}");
                }
            }
            let c = contrast(p.on_accent, p.accent);
            assert!(c >= 4.5, "{name}: on-accent is {c:.2}");
            for surface in [p.bg, p.card, p.menu, p.toast, p.tooltip] {
                let c = contrast(p.accent, surface);
                assert!(c >= 4.5, "{name}: accent on {surface:06X} is {c:.2}");
            }
            for surface in [p.menu, p.toast, p.tooltip, p.surface_lo, p.info_bg, p.warn_bg, p.placeholder] {
                for text in [p.text, p.sub] {
                    let c = contrast(text, surface);
                    assert!(c >= 4.5, "{name}: {text:06X} on {surface:06X} is {c:.2}");
                }
            }
            for surface in [p.bg, p.card, p.raised] {
                for text in [p.error_text, p.warn_text] {
                    let c = contrast(text, surface);
                    assert!(c >= 4.5, "{name}: {text:06X} on {surface:06X} is {c:.2}");
                }
            }
            for surface in [p.bg, p.bar] {
                let c = contrast(p.nav_idle, surface);
                assert!(c >= 4.5, "{name}: nav idle on {surface:06X} is {c:.2}");
            }
            for surface in [p.bg, p.card] {
                let c = contrast(p.accent, surface);
                assert!(c >= 4.5, "{name}: accent on {surface:06X} is {c:.2}");
            }
        }
    }
}
