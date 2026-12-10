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
    /// The main action's fill (with white words on it) and the words on it. Classic: the
    /// accent and its words.
    pub main: u32,
    pub on_main: u32,
    /// A switch's fill when on. Off is `off` at `off_alpha`.
    pub switch_on: u32,
    pub off: u32,
    pub off_alpha: f32,
    /// An empty tick's ring.
    pub ring: u32,
    pub ring_alpha: f32,
    /// What chosen things (a chip, a tab, a tick's row) are tinted with, and how strongly.
    pub on_tint: u32,
    pub on_alpha: f32,
    /// A control's fill: a chip, a segmented track, a grey button (colour, strength). The
    /// chosen thumb of a segmented control lies on it.
    pub ctl: u32,
    pub ctl_alpha: f32,
    pub thumb: u32,
    pub thumb_alpha: f32,
    /// Glass: the fill and how solid it is, the words on it (never the ordinary grey), its
    /// edge (colour, strength) and the light along its top edge (strength).
    pub glass: u32,
    pub glass_alpha: f32,
    pub glass_ink: u32,
    pub glass_edge: u32,
    pub glass_edge_alpha: f32,
    pub glass_hi_alpha: f32,
    /// The shadow under glass: its colour and strength for small controls and for bars.
    pub shadow: u32,
    pub shadow_small: f32,
    pub shadow_big: f32,
    /// What dims the page behind a sheet or a dialog (colour, strength).
    pub scrim: u32,
    pub scrim_alpha: f32,
    /// How strongly a plate in the scrim's colour sits behind the lifted cover's name in the cover
    /// menu (0 where the dimmed page is dark enough for white words already).
    pub name_plate: f32,
    /// The page colour's strength in the fade behind the bars and in the frosted edge under a
    /// scrolled header (the mockup's `--fade`: 60% dark, 65% light). Classic has none.
    pub fade_alpha: f32,
    pub error_text: u32,
    pub warn_text: u32,
    /// The empty part of a progress bar, drawn at `track_alpha`.
    pub track: u32,
    pub track_alpha: f32,
    pub r_cover: f32,
    pub r_card: f32,
    pub r_button: f32,
    pub r_sheet: f32,
    /// Chips, pills and icon buttons are fully round, and the Modern layouts' drawing is used.
    pub round: bool,
    /// Every shape is drawn with square corners: Classic in a computer's window, which has
    /// Modern's places and sizes in Classic's flat style. (`round` is on there so the same
    /// drawing runs; this turns the rounding off.)
    pub square: bool,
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
    /// A title's big name at the top of its page (Modern 22; Classic keeps Heading's look).
    BigName,
    /// The small grey note under a card (Modern 15, as Apple's footer; Classic keeps Meta's look).
    Footer,
}

pub const ROLE_COUNT: usize = 22;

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

/// Modern, from Apple's kit: six sizes (34 large page title, 22 big name, 17 row names, values,
/// headings and opened-page titles, 15 buttons and footers, 13 grey lines and chips, 11 bar
/// words and badges); bold for titles, headings and badges (the kit's semibold), regular for
/// row names and values, medium for buttons. (22 is the title page's name, drawn by that page.)
pub const MODERN_TYPE: TypeScale = TypeScale {
    styles: [
        ts(34.0, Weight::Bold),    // PageTitle: a tab page's large title (Apple's 34 bold)
        ts(17.0, Weight::Bold),    // SubTitle: an opened page's title (Apple's 17 semibold; we have bold)
        ts(17.0, Weight::Bold),    // Heading: a dialog's or empty page's line
        ts(17.0, Weight::Medium),  // Wordmark
        ts(17.0, Weight::Bold),    // SectionLabel: the heading over a card (Apple's 17 semibold, grey)
        ts(17.0, Weight::Regular), // RowTitle: Apple's 17 regular
        ts(13.0, Weight::Regular), // RowDesc
        ts(17.0, Weight::Regular), // RowValue: the grey value at a row's end, as large as its name
        ts(15.0, Weight::Regular), // Body
        ts(13.0, Weight::Medium),  // CoverTitle
        ts(13.0, Weight::Medium),  // CoverTitleWide
        ts(13.0, Weight::Medium),  // Chip
        ts(15.0, Weight::Medium),  // Button
        ts(15.0, Weight::Medium),  // PrimaryButton
        ts(15.0, Weight::Medium),  // TabLabel: the words of a segmented control
        ts(11.0, Weight::Medium),  // NavLabel: under a bar icon
        ts(15.0, Weight::Medium),  // SideItem
        ts(15.0, Weight::Medium),  // SideItemOn
        ts(11.0, Weight::Bold),    // Badge
        ts(13.0, Weight::Regular), // Meta
        ts(22.0, Weight::Bold),    // BigName: a title's name on its page
        ts(15.0, Weight::Regular), // Footer: the grey note under a card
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
        ts(17.0, Weight::Bold),    // BigName
        ts(11.0, Weight::Regular), // Footer
    ],
};

pub const CLASSIC: Palette = Palette {
    bg: 0x0C0C0C,
    bg_desktop: 0x0C0C0C,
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
    row_div: 0x333333,
    info_bg: 0x132229,
    warn_bg: 0x1E1A12,
    toast: 0x202020,
    tooltip: 0x2A2A2A,
    switch_off: 0x444444,
    switch_off_knob: 0x555555,
    nav_idle: 0xC8C8C8,
    main: 0x33B5E5,
    on_main: 0x000000,
    switch_on: 0x33B5E5,
    off: 0x444444,
    off_alpha: 1.0,
    ring: 0x9A9A9A,
    ring_alpha: 1.0,
    on_tint: 0x33B5E5,
    on_alpha: 0.0,
    ctl: 0xFFFFFF,
    ctl_alpha: 0.07,
    thumb: 0xFFFFFF,
    thumb_alpha: 0.17,
    glass: 0x141414,
    glass_alpha: 1.0,
    glass_ink: 0xC8C8C8,
    glass_edge: 0x262626,
    glass_edge_alpha: 1.0,
    glass_hi_alpha: 0.0,
    shadow: 0x000000,
    shadow_small: 0.0,
    shadow_big: 0.0,
    scrim: 0x000000,
    scrim_alpha: 0.5,
    name_plate: 0.0,
    fade_alpha: 0.0,
    error_text: 0xE57373,
    warn_text: 0xE0A040,
    track: 0xFFFFFF,
    track_alpha: 0.12,
    r_cover: 0.0,
    r_card: 0.0,
    r_button: 0.0,
    r_sheet: 0.0,
    round: false,
    square: false,
    ty: &CLASSIC_TYPE,
};

/// Classic's type on Modern's layout: the same sizes, except the large title of a tab page, which
/// is Modern's 34 (an 18 would be lost over the big header and the Manga | Anime control).
pub const CLASSIC_FLAT_TYPE: TypeScale = {
    let mut styles = CLASSIC_TYPE.styles;
    styles[0] = ts(34.0, Weight::Bold);
    TypeScale { styles }
};

/// Classic on Modern's layout (every size): Classic's colours, type and flat fills in Modern's
/// places. `round` runs Modern's drawing, `square` turns every rounding off.
pub const CLASSIC_DESK: Palette = Palette {
    on_alpha: 0.18,
    round: true,
    square: true,
    ty: &CLASSIC_FLAT_TYPE,
    ..CLASSIC
};

pub const MODERN_DARK: Palette = Palette {
    bg: 0x000000,
    bg_desktop: 0x000000,
    bar: 0x000000,
    card: 0x1C1C1E,
    raised: 0x2C2C2E,
    div: 0x373739,
    accent: 0x0091FF,
    on_accent: 0xFFFFFF,
    text: 0xFFFFFF,
    sub: 0x98989F,
    dim: 0x636366,
    green: 0x99CC00,
    orange: 0xFFBB33,
    red: 0xFF4245,
    placeholder: 0x2C2C2E,
    menu: 0x2C2C2E,
    surface_lo: 0x0A0A0A,
    row_div: 0x373739,
    info_bg: 0x001D33,
    warn_bg: 0x1F1606,
    toast: 0x2C2C2E,
    tooltip: 0x2C2C2E,
    switch_off: 0x5A5A5E,
    switch_off_knob: 0x8E8E93,
    nav_idle: 0xEBEBEB,
    main: 0x0091FF,
    on_main: 0xFFFFFF,
    switch_on: 0x30D158,
    off: 0xFFFFFF,
    off_alpha: 0.35,
    ring: 0x8E8E93,
    ring_alpha: 1.0,
    on_tint: 0x0091FF,
    on_alpha: 0.16,
    ctl: 0xFFFFFF,
    ctl_alpha: 0.11,
    thumb: 0xFFFFFF,
    thumb_alpha: 0.37,
    glass: 0x1E1E1E,
    glass_alpha: 0.86,
    glass_ink: 0xFFFFFF,
    glass_edge: 0xFFFFFF,
    glass_edge_alpha: 0.20,
    glass_hi_alpha: 0.14,
    shadow: 0x000000,
    shadow_small: 0.32,
    shadow_big: 0.42,
    scrim: 0x000000,
    scrim_alpha: 0.5,
    name_plate: 0.0,
    fade_alpha: 0.60,
    error_text: 0xFF4245,
    warn_text: 0xE0A040,
    track: 0xFFFFFF,
    track_alpha: 0.20,
    r_cover: 12.0,
    r_card: 26.0,
    r_button: 27.0,
    r_sheet: 32.0,
    round: true,
    square: false,
    ty: &MODERN_TYPE,
};

pub const MODERN_LIGHT: Palette = Palette {
    bg: 0xF2F2F7,
    bg_desktop: 0xF2F2F7,
    bar: 0xF2F2F7,
    card: 0xFFFFFF,
    raised: 0xE5E5EA,
    div: 0xE0E0E0,
    accent: 0x0088FF,
    on_accent: 0xFFFFFF,
    text: 0x000000,
    sub: 0x8A8A8E,
    dim: 0xAEAEB2,
    green: 0x3D7A00,
    orange: 0xB25F00,
    red: 0xFF383C,
    placeholder: 0xE5E5EA,
    menu: 0xFFFFFF,
    surface_lo: 0xF0F0F5,
    row_div: 0xE0E0E0,
    info_bg: 0xD5E5F8,
    warn_bg: 0xFBF0DC,
    toast: 0xFFFFFF,
    tooltip: 0xFFFFFF,
    switch_off: 0xC7C7CC,
    switch_off_knob: 0xFFFFFF,
    nav_idle: 0x3C3C3C,
    main: 0x0088FF,
    on_main: 0xFFFFFF,
    switch_on: 0x34C759,
    off: 0x787880,
    off_alpha: 0.20,
    ring: 0xC7C7CC,
    ring_alpha: 1.0,
    on_tint: 0x0088FF,
    on_alpha: 0.12,
    ctl: 0x787880,
    ctl_alpha: 0.12,
    thumb: 0xFFFFFF,
    thumb_alpha: 1.0,
    glass: 0xFFFFFF,
    glass_alpha: 0.86,
    glass_ink: 0x1C1C1E,
    glass_edge: 0xFFFFFF,
    glass_edge_alpha: 0.9,
    glass_hi_alpha: 1.0,
    shadow: 0x000000,
    shadow_small: 0.12,
    shadow_big: 0.14,
    scrim: 0x000000,
    scrim_alpha: 0.35,
    name_plate: 0.75,
    fade_alpha: 0.65,
    error_text: 0xD70015,
    warn_text: 0x8F4E00,
    track: 0x000000,
    track_alpha: 0.12,
    r_cover: 12.0,
    r_card: 26.0,
    r_button: 27.0,
    r_sheet: 32.0,
    round: true,
    square: false,
    ty: &MODERN_TYPE,
};

/// The reader's and the video player's bars: always dark, whatever the look or theme. The glass
/// is the boards' `rgba(16,20,26,.82)`; the page shows through it a little.
pub const READER: Palette = Palette {
    glass: 0x101010,
    glass_alpha: 0.82,
    glass_ink: READER_INK_SOFT,
    shadow_big: 0.26,
    ..MODERN_DARK
};

/// The name on a reader bar, and its icons and handle.
pub const READER_INK: u32 = 0xFFFFFF;
/// The chapter line and the page count: the light grey that stays above 4.5 to 1 on the bar
/// over a white page.
pub const READER_INK_SOFT: u32 = 0xD1D1D6;
/// The filled part of a slider (3 to 1 or better on the bar over a white page).
pub const READER_SLIDER: u32 = 0x0091FF;
/// The empty part of a slider: white at this strength.
pub const READER_TRACK_ALPHA: f32 = 0.34;
/// The Skip intro button's fill, with white words.
pub const READER_MAIN: u32 = 0x0091FF;

/// `fg` at `alpha` over `bg`, as a colour.
pub fn over(fg: u32, alpha: f32, bg: u32) -> u32 {
    let mix = |sh: u32| (((fg >> sh) & 0xFF) as f32 * alpha + ((bg >> sh) & 0xFF) as f32 * (1.0 - alpha)).round() as u32;
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

/// The palette of what the reader says on its black page (a page that is loading, Retry, the
/// card between chapters): the look's own. Modern's is the reader's dark palette (no glass: this
/// is content).
pub fn reader_content_palette(st: &AppState) -> &'static Palette {
    if st.shown_look() == Look::Classic { &CLASSIC } else { &READER }
}

/// The palette the screens draw with right now.
pub fn palette(st: &AppState) -> &'static Palette {
    if st.shown_look() == Look::Classic {
        if st.classic_flat() { &CLASSIC_DESK } else { &CLASSIC }
    } else if st.dark() {
        &MODERN_DARK
    } else {
        &MODERN_LIGHT
    }
}

impl Palette {
    /// The ink of the lifted cover's name in the cover menu: white, on a plate in the scrim's colour
    /// where the dimmed page is light (see `name_plate`).
    pub fn cover_menu_name(&self) -> u32 {
        0xFFFFFF
    }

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
        [PageTitle, SubTitle, Heading, Wordmark, SectionLabel, RowTitle, RowDesc, RowValue, Body, CoverTitle, CoverTitleWide, Chip, Button, PrimaryButton, TabLabel, NavLabel, SideItem, SideItemOn, Badge, Meta, BigName, Footer]
    }

    #[test]
    fn the_reader_waiting_and_chapter_card_words_use_the_looks_own_palette() {
        let mut st = AppState::new(3.0);
        st.settings.look = Look::Modern;
        let m = reader_content_palette(&st);
        assert!(m.round, "Modern: round shapes");
        assert_eq!(m.ty.size(Heading), MODERN_DARK.ty.size(Heading), "Modern's type");
        assert_eq!(m.accent, MODERN_DARK.accent, "Modern's accent, not Holo blue");
        st.settings.look = Look::Classic;
        let c = reader_content_palette(&st);
        assert!(!c.round && c.accent == CLASSIC.accent, "Classic keeps its own");
    }

    #[test]
    fn every_role_has_its_own_slot() {
        for (i, role) in all_roles().into_iter().enumerate() {
            assert_eq!(role as usize, i);
        }
    }

    #[test]
    fn modern_type_is_six_sizes_from_the_glass_mockup() {
        // Sizes and weights from gen2.py (the boards' 600 is drawn as medium: the fonts have
        // no semi-bold): 26 page title, 22 big name, 17 opened-page title, 15 names and
        // buttons, 13 grey lines and chips, 11 bar words and badges.
        for (name, p) in [("dark", &MODERN_DARK), ("light", &MODERN_LIGHT)] {
            let want = [
                (PageTitle, 34.0, B), (SubTitle, 17.0, B), (Heading, 17.0, B), (Wordmark, 17.0, M),
                (SectionLabel, 17.0, B), (RowTitle, 17.0, R), (RowDesc, 13.0, R), (RowValue, 17.0, R),
                (Body, 15.0, R), (CoverTitle, 13.0, M), (CoverTitleWide, 13.0, M), (Chip, 13.0, M),
                (Button, 15.0, M), (PrimaryButton, 15.0, M), (TabLabel, 15.0, M), (NavLabel, 11.0, M),
                (SideItem, 15.0, M), (SideItemOn, 15.0, M), (Badge, 11.0, B), (Meta, 13.0, R), (BigName, 22.0, B), (Footer, 15.0, R),
            ];
            let mut sizes: Vec<f32> = Vec::new();
            for (role, size, weight) in want {
                assert_eq!(p.ty.get(role), TextStyle { size, weight }, "{name} {role:?}");
                if !sizes.contains(&size) {
                    sizes.push(size);
                }
            }
            sizes.sort_by(|a, b| b.total_cmp(a));
            assert_eq!(sizes, [34.0, 22.0, 17.0, 15.0, 13.0, 11.0], "{name}: only the six sizes");
        }
    }

    #[test]
    fn modern_is_bold_only_for_titles_headings_and_badges() {
        for role in all_roles() {
            let bold = MODERN_DARK.ty.weight(role) == B;
            assert_eq!(bold, matches!(role, PageTitle | SubTitle | Heading | SectionLabel | BigName | Badge), "{role:?}");
        }
    }

    #[test]
    fn classic_type_keeps_its_sizes_and_bold_words() {
        let want = [
            (PageTitle, 18.0, B), (SubTitle, 17.0, B), (Heading, 17.0, B), (Wordmark, 18.0, R),
            (SectionLabel, 12.0, M), (RowTitle, 15.0, M), (RowDesc, 12.0, R), (RowValue, 13.0, M),
            (Body, 15.0, R), (CoverTitle, 12.0, M), (CoverTitleWide, 13.0, M), (Chip, 12.0, M),
            (Button, 13.0, M), (PrimaryButton, 16.0, M), (TabLabel, 13.0, B), (NavLabel, 11.0, B),
            (SideItem, 15.0, R), (SideItemOn, 15.0, B), (Badge, 11.0, B), (Meta, 11.0, R), (BigName, 17.0, B), (Footer, 11.0, R),
        ];
        for (role, size, weight) in want {
            assert_eq!(CLASSIC.ty.get(role), TextStyle { size, weight }, "classic {role:?}");
        }
    }

    #[test]
    fn the_palette_hands_out_the_scale_of_its_look() {
        assert_eq!(CLASSIC.px(PageTitle, 2.0), 36.0);
        assert_eq!(MODERN_LIGHT.px(PageTitle, 2.0), 68.0);
        assert_eq!(MODERN_DARK.weight(RowTitle), R);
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

    /// `over` laid on `under` at strength `a`: what a see-through colour comes to.
    fn blend(over: u32, a: f32, under: u32) -> u32 {
        let mix = |sh: u32| (((over >> sh) & 0xFF) as f32 * a + ((under >> sh) & 0xFF) as f32 * (1.0 - a)).round() as u32;
        (mix(16) << 16) | (mix(8) << 8) | mix(0)
    }

    #[test]
    fn the_colours_are_apples_from_the_design_kit() {
        // The request was Apple's colours everywhere: pure black page in dark, neutral greys, one
        // bright blue for words and fills, Apple's red, green switches. Values from the kit.
        let d = MODERN_DARK;
        assert_eq!([d.bg, d.card, d.row_div, d.div, d.text, d.sub, d.red], [0x000000, 0x1C1C1E, 0x373739, 0x373739, 0xFFFFFF, 0x98989F, 0xFF4245]);
        assert_eq!([d.accent, d.main, d.on_tint, d.on_main, d.on_accent], [0x0091FF, 0x0091FF, 0x0091FF, 0xFFFFFF, 0xFFFFFF]);
        assert_eq!(d.switch_on, 0x30D158, "dark switch is green");
        let l = MODERN_LIGHT;
        assert_eq!([l.bg, l.card, l.row_div, l.text, l.sub, l.red], [0xF2F2F7, 0xFFFFFF, 0xE0E0E0, 0x000000, 0x8A8A8E, 0xFF383C]);
        assert_eq!([l.accent, l.main, l.on_tint], [0x0088FF; 3]);
        assert_eq!(l.switch_on, 0x34C759, "light switch is green");
        // Neutral everywhere: no blue left in the blacks, greys and glass of either theme (Apple's
        // own greys lean a hair blue, hence the small allowance).
        let grey = |c: u32| ((c >> 16) & 0xFF).abs_diff(c & 0xFF) <= 8;
        for (name, p) in [("dark", d), ("light", l)] {
            for (what, c) in [("bg", p.bg), ("bg_desktop", p.bg_desktop), ("bar", p.bar), ("card", p.card), ("raised", p.raised), ("div", p.div), ("row_div", p.row_div), ("text", p.text), ("dim", p.dim), ("placeholder", p.placeholder), ("menu", p.menu), ("surface_lo", p.surface_lo), ("toast", p.toast), ("tooltip", p.tooltip), ("glass", p.glass), ("glass_ink", p.glass_ink), ("shadow", p.shadow), ("scrim", p.scrim), ("nav_idle", p.nav_idle)] {
                assert!(grey(c), "{name}: {what} {c:06X} is tinted");
            }
        }
        // Glass in the draw crate is neutral too.
        let t = manga_draw::glass::tint(true);
        assert!((t[0] - t[2]).abs() < 0.01, "dark glass tint is neutral: {t:?}");
        // The reader and player bars: neutral dark glass, the same accent.
        assert!(grey(READER.glass) && READER_SLIDER == 0x0091FF && READER_MAIN == 0x0091FF);
        assert_eq!(CLASSIC.accent, 0x33B5E5, "Classic's palette is untouched (its own test pins every value)");
        // Cards take the kit's bigger corner; covers 12, sheets 32.
        assert_eq!([d.r_cover, d.r_card, d.r_sheet], [12.0, 26.0, 32.0]);
        assert_eq!([l.r_cover, l.r_card, l.r_sheet], [12.0, 26.0, 32.0]);
        // The header and bars are the page itself.
        assert_eq!([d.bar, l.bar], [d.bg, l.bg]);
        assert_eq!((CLASSIC.glass_alpha, CLASSIC.shadow_small, CLASSIC.shadow_big, CLASSIC.on_alpha), (1.0, 0.0, 0.0, 0.0));
        assert_eq!((CLASSIC.main, CLASSIC.on_main), (CLASSIC.accent, CLASSIC.on_accent), "Classic's main action is its accent");
    }

    #[test]
    fn words_on_glass_are_readable_over_the_page_and_over_bright_or_dark_art() {
        for (name, p, worst) in [("dark", MODERN_DARK, 0xFFFFFF), ("light", MODERN_LIGHT, 0x000000)] {
            // Over the page and over the worst art for this theme (white under dark glass,
            // black under light glass).
            for under in [p.bg, p.card, worst] {
                let glass = blend(p.glass, p.glass_alpha, under);
                let c = contrast(p.glass_ink, glass);
                assert!(c >= 4.5, "{name}: ink on glass over {under:06X} is {c:.2}");
                let c = contrast(p.accent, glass);
                // The chosen words sit on a tint as well; the mockup's own limit is 4.3 over pure black in light.
                assert!(c >= 2.5, "{name}: chosen words on glass over {under:06X} is {c:.2}");
            }
            // White words on the main fill, on the tick, on the switch's knob.
            assert!(contrast(p.on_main, p.main) >= 3.0, "{name}: on main");
            // Apple's own green track: the white knob shows against it at about 2 to 1.
            assert!(contrast(0xFFFFFF, p.switch_on) >= 1.8, "{name}: knob on the switch");
            // Delete red on the card and on glass.
            assert!(contrast(p.red, p.card) >= 3.0, "{name}: red on card");
            assert!(contrast(p.red, blend(p.glass, p.glass_alpha, p.bg)) >= 3.0, "{name}: red on glass");
            // The empty tick's ring and the off switch are visible on the card.
            assert!(contrast(blend(p.ring, p.ring_alpha, p.card), p.card) >= 1.5, "{name}: ring");
            assert!(contrast(blend(p.off, p.off_alpha, p.card), p.card) >= 1.2, "{name}: off switch (Apple's is as pale; the knob and its shadow carry it)");
        }
    }

    #[test]
    fn small_controls_use_the_boards_lifts_shadow_in_each_theme() {
        use crate::glass::shadow_parts;
        assert_eq!(shadow_parts(&MODERN_DARK, false), (4.0, 12.0, 0.32), "dark: 0 4px 12px .32");
        assert_eq!(shadow_parts(&MODERN_LIGHT, false), (3.0, 10.0, 0.12 * 0.55), "light: 3 down, 10 soft, lighter");
        assert_eq!(shadow_parts(&MODERN_LIGHT, true), (10.0, 28.0, 0.14), "bars keep --lift");
    }

    #[test]
    fn a_held_covers_shadow_is_fainter_and_closer_on_the_light_page() {
        use crate::glass::lifted_shadow;
        let ((down_d, soft_d, s_d), (down_l, soft_l, s_l)) = (lifted_shadow(true), lifted_shadow(false));
        assert_eq!((down_d, soft_d, s_d), (18.0, 20.0, 0.45), "the dark page keeps its shadow");
        assert!(s_l < 0.2 && down_l < 12.0 && soft_l == soft_d, "light: {down_l} down at {s_l}");
    }

    #[test]
    fn a_glass_switch_knobs_shadow_is_fainter_on_the_light_page() {
        use crate::glass::knob_shadow;
        assert_eq!(knob_shadow(&MODERN_DARK), 0.25, "the dark page keeps its shadow");
        assert!((0.10..=0.16).contains(&knob_shadow(&MODERN_LIGHT)), "light: {}", knob_shadow(&MODERN_LIGHT));
    }

    #[test]
    fn the_cover_menus_name_reads_on_the_scrim_in_every_theme() {
        for (name, p) in [("classic", CLASSIC), ("dark", MODERN_DARK), ("light", MODERN_LIGHT)] {
            let page = over(p.scrim, p.scrim_alpha, p.bg);
            let page = over(p.scrim, p.name_plate, page);
            let c = contrast(p.cover_menu_name(), page);
            assert!(c >= 4.5, "{name}: the cover menu's name is {c:.2}:1 on the dimmed page");
        }
    }

    #[test]
    fn the_typing_box_ink_is_the_palettes_text_colour_in_every_look() {
        use manga_core::model::ThemeMode;
        let mut st = AppState::new(3.0);
        for (look, mode) in [(Look::Classic, ThemeMode::Light), (Look::Modern, ThemeMode::Dark), (Look::Modern, ThemeMode::Light)] {
            st.settings.look = look;
            st.settings.theme_mode = mode;
            assert_eq!(st.search_ink().0, palette(&st).text, "{look:?} {mode:?}");
        }
    }

    #[test]
    fn classic_keeps_todays_colours() {
        let c = CLASSIC;
        assert_eq!(
            [c.bg, c.bg_desktop, c.bar, c.card, c.raised, c.div, c.accent, c.on_accent, c.text, c.sub, c.dim, c.green, c.orange, c.red],
            [0x0C0C0C, 0x0C0C0C, 0x141414, 0x181818, 0x181818, 0x262626, 0x33B5E5, 0x000000, 0xF5F5F5, 0x9A9A9A, 0x626262, 0x99CC00, 0xFFBB33, 0xFF4444]
        );
        assert_eq!(
            [c.placeholder, c.menu, c.surface_lo, c.row_div, c.info_bg, c.warn_bg, c.toast, c.tooltip, c.switch_off, c.switch_off_knob, c.nav_idle, c.error_text, c.warn_text, c.track],
            [0x222222, 0x1A1A1A, 0x111111, 0x333333, 0x132229, 0x1E1A12, 0x202020, 0x2A2A2A, 0x444444, 0x555555, 0xC8C8C8, 0xE57373, 0xE0A040, 0xFFFFFF]
        );
        assert_eq!([c.r_cover, c.r_card, c.r_button, c.r_sheet], [0.0; 4]);
        assert!(!c.round);
    }

    /// Author names on the title page are in the accent colour, on the page (Modern) or on the
    /// hero backdrop (Classic): readable in light and dark.
    #[test]
    fn author_names_in_the_accent_colour_are_readable_on_the_title_page() {
        for (name, p) in [("classic", CLASSIC), ("dark", MODERN_DARK), ("light", MODERN_LIGHT)] {
            for surface in [p.bg, p.surface_lo, p.card] {
                let c = contrast(p.accent, surface);
                assert!(c >= 3.0, "{name}: accent on {surface:06X} is {c:.2}");
            }
        }
    }

    #[test]
    fn modern_text_is_readable_on_every_surface() {
        for (name, p) in [("dark", MODERN_DARK), ("light", MODERN_LIGHT)] {
            for surface in [p.bg, p.card, p.raised] {
                for text in [p.text, p.sub] {
                    let c = contrast(text, surface);
                    // Apple's own grey words are about 3 to 1 on its pale page; the text itself stays at 4.5.
                    assert!(c >= if text == p.sub { 2.5 } else { 4.5 }, "{name}: {text:06X} on {surface:06X} is {c:.2}");
                }
            }
            let c = contrast(p.on_accent, p.accent);
            assert!(c >= 3.0, "{name}: on-accent is {c:.2}");
            let c = contrast(p.on_main, p.main);
            assert!(c >= 3.0, "{name}: on-main is {c:.2}");
            for surface in [p.bg, p.card, p.menu, p.toast, p.tooltip] {
                let c = contrast(p.accent, surface);
                assert!(c >= 3.0, "{name}: accent on {surface:06X} is {c:.2}");
            }
            for surface in [p.menu, p.toast, p.tooltip, p.surface_lo, p.info_bg, p.warn_bg, p.placeholder] {
                for text in [p.text, p.sub] {
                    let c = contrast(text, surface);
                    // Apple's own grey words are about 3 to 1 on its pale page; the text itself stays at 4.5.
                    assert!(c >= if text == p.sub { 2.5 } else { 4.5 }, "{name}: {text:06X} on {surface:06X} is {c:.2}");
                }
            }
            for surface in [p.bg, p.card, p.raised] {
                for text in [p.error_text, p.warn_text] {
                    let c = contrast(text, surface);
                    assert!(c >= 4.0, "{name}: {text:06X} on {surface:06X} is {c:.2}");
                }
            }
            for surface in [p.bg, p.bar] {
                let c = contrast(p.nav_idle, surface);
                assert!(c >= 4.5, "{name}: nav idle on {surface:06X} is {c:.2}");
            }
            // The mockup's grey words are readable on the page and on a card.
            for surface in [p.bg, p.card] {
                assert!(contrast(p.sub, surface) >= 2.5, "{name}: sub on {surface:06X}");
            }
            for surface in [p.bg, p.card] {
                let c = contrast(p.accent, surface);
                assert!(c >= 3.0, "{name}: accent on {surface:06X} is {c:.2}");
            }
        }
    }

    /// The reader and player bars lie on the page: worst cases are a white page (the lightest
    /// the bar can get) and a black one (the darkest).
    fn bar_over(page: u32) -> u32 {
        over(READER.glass, READER.glass_alpha, page)
    }

    #[test]
    fn the_reader_glass_is_the_boards_16_20_26_at_82_percent_and_always_dark() {
        assert_eq!((READER.glass, READER.glass_alpha), (0x101010, 0.82));
        assert_eq!(READER.glass_ink, READER_INK_SOFT);
        // Whatever the look or theme, the bars take these values.
        assert!(contrast(bar_over(0xFFFFFF), 0x000000) > 1.5, "even over white the bar stays dark");
    }

    #[test]
    fn the_reader_bar_text_passes_4_5_to_1_over_a_white_page_and_a_black_one() {
        for (name, page) in [("white", 0xFFFFFF_u32), ("black", 0x000000), ("grey", 0x808080)] {
            let bar = bar_over(page);
            for (what, ink) in [("name", READER_INK), ("chapter and numbers", READER_INK_SOFT), ("icons", READER_INK)] {
                let c = contrast(ink, bar);
                assert!(c >= 4.5, "{what} on the bar over a {name} page: {c:.2}");
            }
            let skip = contrast(0xFFFFFF, READER_MAIN);
            assert!(skip >= 3.0, "white on the Skip intro button: {skip:.2}");
        }
    }

    #[test]
    fn the_slider_fill_passes_3_to_1_on_the_bar_over_white_and_black() {
        for (name, page) in [("white", 0xFFFFFF_u32), ("black", 0x000000), ("grey", 0x808080)] {
            let bar = bar_over(page);
            let c = contrast(READER_SLIDER, bar);
            assert!(c >= 3.0, "slider fill on the bar over a {name} page: {c:.2}");
            // The empty part of the slider (white at 34%) is the track: it reads as a track.
            let track = over(0xFFFFFF, READER_TRACK_ALPHA, bar);
            assert!(contrast(track, bar) >= 1.5, "track on the bar over a {name} page");
            // The handle (white) is plain on it.
            assert!(contrast(0xFFFFFF, bar) >= 4.5);
        }
    }

    #[test]
    fn row_dividers_are_seen_on_the_card_in_every_look() {
        // Modern's divider over its card is about 1.4 to 1; Classic's is the same (it was 1.07).
        for (name, p) in [("classic", CLASSIC), ("dark", MODERN_DARK)] {
            let c = contrast(p.row_div, p.card);
            assert!(c >= 1.35, "{name}: the row divider {:06X} on the card {:06X} is {c:.2}", p.row_div, p.card);
        }
    }

    #[test]
    fn chip_words_pass_4_5_on_their_own_chip_in_every_look() {
        for (name, p) in [("classic", CLASSIC), ("dark", MODERN_DARK), ("light", MODERN_LIGHT)] {
            let chip = over(p.ctl, p.ctl_alpha, p.bg);
            let c = contrast(crate::glass::chip_rest_ink(&p), chip);
            assert!(c >= 4.5, "{name}: chip words {:06X} on {chip:06X} are {c:.2}", crate::glass::chip_rest_ink(&p));
        }
    }

    #[test]
    fn over_mixes_like_glass_over_the_page() {
        assert_eq!(over(0x000000, 0.5, 0xFFFFFF), 0x808080);
        assert_eq!(over(0x102030, 1.0, 0xFFFFFF), 0x102030);
        assert_eq!(over(0x102030, 0.0, 0xABCDEF), 0xABCDEF);
    }

    #[test]
    fn classic_controls_meet_wcag_contrast() {
        assert!(contrast(CLASSIC_DESK.on_main, CLASSIC_DESK.main) >= 4.5, "tick check on Classic accent");
        assert!(contrast(CLASSIC_DESK.sub, CLASSIC_DESK.card) >= 4.5, "chevrons and clear cross on Classic card");
        assert!(contrast(CLASSIC_DESK.row_div, CLASSIC_DESK.card) >= 1.25, "nested quiet button border stands out from Classic card");
    }

    #[test]
    fn modern_light_text_and_glass_controls_meet_wcag_contrast() {
        let hint = crate::glass::field_hint_ink(&MODERN_LIGHT);
        assert!(contrast(hint, MODERN_LIGHT.bg) >= 4.5, "light field hint {hint:06X} on bg");
        assert!(contrast(hint, MODERN_LIGHT.card) >= 4.5, "light field hint {hint:06X} on card");
        assert!(contrast(MODERN_LIGHT.error_text, MODERN_LIGHT.card) >= 4.5, "light error_text on card");
        assert!(contrast(MODERN_LIGHT.warn_text, MODERN_LIGHT.warn_bg) >= 4.5, "light warn_text on warn_bg");
        let frosted_dark = over(0xF8F8FA, 0.72, 0x000000);
        let g = crate::glass::glass_ink(&MODERN_LIGHT, false);
        let g_rgb = (((g.0[0] * 255.0).round() as u32) << 16) | (((g.0[1] * 255.0).round() as u32) << 8) | ((g.0[2] * 255.0).round() as u32);
        assert!(contrast(g_rgb, frosted_dark) >= 4.5, "glass_ink on light glass over black is {g_rgb:06X} on {frosted_dark:06X}");
    }
}
