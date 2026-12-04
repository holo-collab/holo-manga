//! One palette for every colour and shape the screens draw with. Classic is today's look;
//! Modern comes in a dark and a light version.

use manga_core::model::Look;
use manga_core::ui::AppState;
use manga_platform::fonts::Weight;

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
    /// The floating bottom bar's surface and how solid it is (Modern phone).
    pub nav_bar: u32,
    pub nav_bar_alpha: f32,
    /// The bar's hairline edge (colour, alpha); frosted glass uses a stronger one.
    pub nav_edge: u32,
    pub nav_edge_alpha: f32,
    pub nav_edge_glass_alpha: f32,
    /// The chosen tab's pill, as a share of the accent.
    pub nav_pill_alpha: f32,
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
    /// The size and weight of every kind of text in this look.
    pub ty: &'static TypeScale,
}

/// The kinds of text the screens draw. Every call asks for a role, never a raw size or
/// weight, so one kind of text looks the same on every screen. (The reader and the video
/// player keep their own sizes.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A main tab's title (Library, More, Browse).
    PageTitle,
    /// A sub-page's title (Appearance, a series' sources).
    SubTitle,
    /// The big line of an empty state, a dialog or a card.
    Heading,
    /// The app name over the side list.
    Wordmark,
    /// The small label that opens a group of rows.
    SectionLabel,
    /// The name on a list row or card.
    RowTitle,
    /// The grey line under a row name.
    RowDesc,
    /// A value shown at the right of a row ("3x", "Off").
    RowValue,
    /// A plain sentence in the middle of a page.
    Body,
    /// A series name under (or over) its cover on a phone.
    CoverTitle,
    /// The same on a computer, where covers are bigger.
    CoverTitleWide,
    /// Words on a chip, a pill or a segmented switch.
    Chip,
    /// Words on a button or a text action.
    Button,
    /// Words on the big button of a setup page.
    PrimaryButton,
    /// Words on a tab or a switch of a header.
    TabLabel,
    /// Words under a bottom-bar or side-rail icon.
    NavLabel,
    /// A row of the side list.
    SideItem,
    /// The row of the side list that is open now.
    SideItemOn,
    /// The little count or tag drawn on a cover or beside a name.
    Badge,
    /// Small grey facts: times, sites, notes.
    Meta,
}

pub const ROLE_COUNT: usize = 20;

/// One role's size (in dp, multiply by the density) and weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: Weight,
}

const fn ts(size: f32, weight: Weight) -> TextStyle {
    TextStyle { size, weight }
}

/// A look's text styles, one per [Role], in the order of the enum.
#[derive(Clone, Copy, Debug)]
pub struct TypeScale {
    styles: [TextStyle; ROLE_COUNT],
}

impl TypeScale {
    pub fn get(&self, role: Role) -> TextStyle {
        self.styles[role as usize]
    }
    /// The size in dp.
    pub fn size(&self, role: Role) -> f32 {
        self.styles[role as usize].size
    }
    pub fn weight(&self, role: Role) -> Weight {
        self.styles[role as usize].weight
    }
}

/// Modern, from the mockup boards: bold only for page titles and badges, medium for
/// names, chips, buttons and labels, regular for the grey lines.
pub const MODERN_TYPE: TypeScale = TypeScale {
    styles: [
        ts(28.0, Weight::Bold),    // PageTitle
        ts(22.0, Weight::Bold),    // SubTitle
        ts(17.0, Weight::Medium),  // Heading
        ts(17.0, Weight::Medium),  // Wordmark
        ts(12.0, Weight::Medium),  // SectionLabel
        ts(15.0, Weight::Medium),  // RowTitle
        ts(13.0, Weight::Regular), // RowDesc
        ts(13.0, Weight::Medium),  // RowValue
        ts(15.0, Weight::Regular), // Body
        ts(12.5, Weight::Medium),  // CoverTitle
        ts(13.0, Weight::Medium),  // CoverTitleWide
        ts(13.0, Weight::Medium),  // Chip
        ts(13.0, Weight::Medium),  // Button
        ts(16.0, Weight::Medium),  // PrimaryButton
        ts(13.0, Weight::Medium),  // TabLabel
        ts(10.5, Weight::Medium),  // NavLabel
        ts(15.0, Weight::Medium),  // SideItem
        ts(15.0, Weight::Medium),  // SideItemOn
        ts(11.0, Weight::Bold),    // Badge
        ts(12.0, Weight::Regular), // Meta
    ],
};

/// Classic keeps its sizes. Bold stays on titles and on the words of bars and tabs.
pub const CLASSIC_TYPE: TypeScale = TypeScale {
    styles: [
        ts(18.0, Weight::Bold),    // PageTitle
        ts(17.0, Weight::Bold),    // SubTitle
        ts(17.0, Weight::Bold),    // Heading
        ts(18.0, Weight::Regular), // Wordmark
        ts(12.0, Weight::Medium),  // SectionLabel
        ts(15.0, Weight::Medium),  // RowTitle
        ts(12.0, Weight::Regular), // RowDesc
        ts(13.0, Weight::Medium),  // RowValue
        ts(15.0, Weight::Regular), // Body
        ts(12.0, Weight::Medium),  // CoverTitle
        ts(13.0, Weight::Medium),  // CoverTitleWide
        ts(12.0, Weight::Medium),  // Chip
        ts(13.0, Weight::Medium),  // Button
        ts(16.0, Weight::Medium),  // PrimaryButton
        ts(13.0, Weight::Bold),    // TabLabel
        ts(11.0, Weight::Bold),    // NavLabel
        ts(15.0, Weight::Regular), // SideItem
        ts(15.0, Weight::Bold),    // SideItemOn
        ts(11.0, Weight::Bold),    // Badge
        ts(11.0, Weight::Regular), // Meta
    ],
};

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
    nav_bar: 0x141414,
    nav_bar_alpha: 1.0,
    nav_edge: 0x262626,
    nav_edge_alpha: 1.0,
    nav_edge_glass_alpha: 1.0,
    nav_pill_alpha: 0.0,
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
    ty: &CLASSIC_TYPE,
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
    nav_idle: 0x9AA3B0,
    nav_bar: 0x1B2029,
    nav_bar_alpha: 0.94,
    nav_edge: 0xFFFFFF,
    nav_edge_alpha: 0.06,
    nav_edge_glass_alpha: 0.12,
    nav_pill_alpha: 0.14,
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
    ty: &MODERN_TYPE,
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
    nav_bar: 0xFFFFFF,
    nav_bar_alpha: 0.96,
    nav_edge: 0x11151C,
    nav_edge_alpha: 0.06,
    nav_edge_glass_alpha: 0.12,
    nav_pill_alpha: 0.11,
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
    ty: &MODERN_TYPE,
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

impl Palette {
    /// A role's size in pixels at this density.
    pub fn px(&self, role: Role, d: f32) -> f32 {
        self.ty.size(role) * d
    }
    pub fn weight(&self, role: Role) -> Weight {
        self.ty.weight(role)
    }
}

/// The text styles the screens draw with right now.
pub fn type_scale(st: &AppState) -> &'static TypeScale {
    palette(st).ty
}

/// The size (dp) of a sub-page title: `base` if its width at `base` (`w_base`, pixels) fits
/// `room` (pixels), else two smaller, else four smaller. The same stepping as the main
/// header's title; the caller measures once and caches.
pub fn sub_title_dp(base: f32, w_base: f32, room: f32) -> f32 {
    if w_base <= room {
        base
    } else if w_base * (base - 2.0) / base <= room {
        base - 2.0
    } else {
        base - 4.0
    }
}

/// The key a measured title width is remembered under. The look (round or square) and the
/// role's size are in it, so switching Classic and Modern on the same screen measures again
/// instead of reusing the other look's width.
pub fn title_width_key(kind: &str, title: &str, room: f32, d: f32, round: bool, size_dp: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (kind, title, room.to_bits(), d.to_bits(), round, size_dp.to_bits()).hash(&mut h);
    h.finish()
}

/// Room (pixels) for a sub-page title: from the back button to the controls on the right.
pub fn sub_title_room(width: f32, d: f32, right_pad: f32) -> f32 {
    (width - 52.0 * d - right_pad).max(60.0)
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

    use Role::*;
    const R: Weight = Weight::Regular;
    const M: Weight = Weight::Medium;
    const B: Weight = Weight::Bold;

    fn all_roles() -> [Role; ROLE_COUNT] {
        [PageTitle, SubTitle, Heading, Wordmark, SectionLabel, RowTitle, RowDesc, RowValue, Body, CoverTitle, CoverTitleWide, Chip, Button, PrimaryButton, TabLabel, NavLabel, SideItem, SideItemOn, Badge, Meta]
    }

    #[test]
    fn every_role_has_its_own_slot() {
        for (i, role) in all_roles().into_iter().enumerate() {
            assert_eq!(role as usize, i);
        }
    }

    #[test]
    fn modern_type_follows_the_boards() {
        // Sizes and weights from Main, Light, Appearance and Desk-Modern (the boards'
        // 600 is drawn as medium: the fonts have no semi-bold).
        for (name, p) in [("dark", &MODERN_DARK), ("light", &MODERN_LIGHT)] {
            let want = [
                (PageTitle, 28.0, B), (SubTitle, 22.0, B), (Heading, 17.0, M), (Wordmark, 17.0, M),
                (SectionLabel, 12.0, M), (RowTitle, 15.0, M), (RowDesc, 13.0, R), (RowValue, 13.0, M),
                (Body, 15.0, R), (CoverTitle, 12.5, M), (CoverTitleWide, 13.0, M), (Chip, 13.0, M),
                (Button, 13.0, M), (PrimaryButton, 16.0, M), (TabLabel, 13.0, M), (NavLabel, 10.5, M),
                (SideItem, 15.0, M), (SideItemOn, 15.0, M), (Badge, 11.0, B), (Meta, 12.0, R),
            ];
            for (role, size, weight) in want {
                assert_eq!(p.ty.get(role), TextStyle { size, weight }, "{name} {role:?}");
            }
        }
    }

    #[test]
    fn modern_is_bold_only_for_titles_and_badges() {
        for role in all_roles() {
            let bold = MODERN_DARK.ty.weight(role) == B;
            assert_eq!(bold, matches!(role, PageTitle | SubTitle | Badge), "{role:?}");
        }
    }

    #[test]
    fn classic_type_keeps_its_sizes_and_bold_words() {
        let want = [
            (PageTitle, 18.0, B), (SubTitle, 17.0, B), (Heading, 17.0, B), (Wordmark, 18.0, R),
            (SectionLabel, 12.0, M), (RowTitle, 15.0, M), (RowDesc, 12.0, R), (RowValue, 13.0, M),
            (Body, 15.0, R), (CoverTitle, 12.0, M), (CoverTitleWide, 13.0, M), (Chip, 12.0, M),
            (Button, 13.0, M), (PrimaryButton, 16.0, M), (TabLabel, 13.0, B), (NavLabel, 11.0, B),
            (SideItem, 15.0, R), (SideItemOn, 15.0, B), (Badge, 11.0, B), (Meta, 11.0, R),
        ];
        for (role, size, weight) in want {
            assert_eq!(CLASSIC.ty.get(role), TextStyle { size, weight }, "classic {role:?}");
        }
    }

    #[test]
    fn the_palette_hands_out_the_scale_of_its_look() {
        assert_eq!(CLASSIC.px(PageTitle, 2.0), 36.0);
        assert_eq!(MODERN_LIGHT.px(PageTitle, 2.0), 56.0);
        assert_eq!(MODERN_DARK.weight(RowTitle), M);
        assert!(std::ptr::eq(MODERN_DARK.ty, MODERN_LIGHT.ty));
    }

    #[test]
    fn sub_titles_step_down_to_fit_the_room_the_controls_leave() {
        // Width of a title at `dp`, about half an em per letter.
        let w = |title: &str, dp: f32, d: f32| title.chars().count() as f32 * 0.46 * dp * d;
        let cases = [
            ("Appearance", 0.0), ("Categories", 68.0 + 16.0), ("Move library to another source", 16.0),
            ("Extension repositories", 68.0 + 16.0), ("Translation details", 16.0),
        ];
        for width in [330.0_f32, 360.0, 412.0] {
            for d in [1.0_f32, 1.3] {
                for (title, pad) in cases {
                    let room = sub_title_room(width * d, d, (pad + if pad > 16.0 { 0.0 } else { 0.0 }) * d);
                    let dp = sub_title_dp(22.0, w(title, 22.0, d), room);
                    assert!([22.0, 20.0, 18.0].contains(&dp), "{title} {dp}");
                    // Fits unless it is already at the smallest step.
                    assert!(dp == 18.0 || w(title, dp, d) <= room, "{title} at {width} dp x{d}: {dp}");
                    // Never smaller than needed.
                    if dp < 22.0 {
                        assert!(w(title, dp + 2.0, d) > room, "{title} at {width}: {dp} is too small");
                    }
                }
            }
        }
        assert_eq!(sub_title_dp(22.0, w("Appearance", 22.0, 1.0), sub_title_room(412.0, 1.0, 16.0)), 22.0);
        assert_eq!(sub_title_dp(22.0, w("Move library to another source", 22.0, 1.0), sub_title_room(330.0, 1.0, 16.0)), 18.0);
        assert_eq!(sub_title_dp(22.0, w("Move library to another source", 22.0, 1.0), sub_title_room(360.0, 1.0, 16.0)), 20.0);
        assert_eq!(sub_title_dp(22.0, w("Extension repositories", 22.0, 1.0), sub_title_room(330.0, 1.0, 84.0)), 18.0);
    }

    #[test]
    fn a_title_width_is_remembered_per_look() {
        let k = |round: bool, size: f32| title_width_key("sub", "Appearance", 300.0, 2.0, round, size);
        assert_eq!(k(true, 22.0), k(true, 22.0));
        assert_ne!(k(true, 22.0), k(false, 22.0));
        assert_ne!(k(false, 17.0), k(true, 22.0));
        // Same screen, same room: Classic's key differs from both Modern looks' (which
        // share a scale).
        assert_ne!(title_width_key("main", "Library", 300.0, 2.0, false, CLASSIC_TYPE.size(PageTitle)), title_width_key("main", "Library", 300.0, 2.0, true, MODERN_TYPE.size(PageTitle)));
    }

    #[test]
    fn the_language_chip_sizes_sit_on_the_chip_scale() {
        // Both chips are drawn at the Chip size; the hit area (core) is worked out from
        // the same constants, so what is drawn and what can be tapped agree. Classic draws
        // a size smaller, which only makes the hit area a little wide.
        assert_eq!(manga_core::ui::LANG_CHIP_EM, MODERN_TYPE.size(Chip));
        assert_eq!(manga_core::ui::LANG_RESULTS_CHIP_EM, MODERN_TYPE.size(Chip));
        assert!(CLASSIC_TYPE.size(Chip) <= manga_core::ui::LANG_CHIP_EM);
    }

    #[test]
    fn the_light_bar_is_white_and_the_dark_bar_is_raised() {
        // The light bar must not share the grey of idle controls (raised).
        assert_eq!(MODERN_LIGHT.nav_bar, 0xFFFFFF);
        assert_ne!(MODERN_LIGHT.nav_bar, MODERN_LIGHT.raised);
        assert_eq!(MODERN_DARK.nav_bar, MODERN_DARK.raised);
        assert_eq!([MODERN_DARK.nav_bar_alpha, MODERN_LIGHT.nav_bar_alpha], [0.94, 0.96]);
        assert_eq!([MODERN_DARK.nav_pill_alpha, MODERN_LIGHT.nav_pill_alpha], [0.14, 0.11]);
        // Idle and chosen words are readable on the bar (the bar is nearly solid).
        for p in [MODERN_DARK, MODERN_LIGHT] {
            assert!(contrast(p.nav_idle, p.nav_bar) >= 4.5);
            assert!(contrast(p.accent, p.nav_bar) >= 4.5);
        }
        // Classic keeps its square full-width bar colours.
        assert_eq!([CLASSIC.nav_bar, CLASSIC.nav_edge], [0x141414, 0x262626]);
    }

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
