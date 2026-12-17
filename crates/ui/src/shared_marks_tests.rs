//! The marks every page shares are drawn by one part each, so a page cannot drift from the others:
//! the dot between the parts of a grey line has one space each side, and a chevron is the shared
//! chevron (no text glyph, no second drawing of it).

use manga_core::ui::glass_parts as gp;

const DRAWING_SOURCES: [(&str, &str); 18] = [
    ("draw_ui/mod.rs", include_str!("draw_ui/mod.rs")),
    ("draw_ui/widgets.rs", include_str!("draw_ui/widgets.rs")),
    ("draw_ui/chrome.rs", include_str!("draw_ui/chrome.rs")),
    ("draw_ui/tabs.rs", include_str!("draw_ui/tabs.rs")),
    ("draw_ui/browse.rs", include_str!("draw_ui/browse.rs")),
    ("draw_ui/migrate.rs", include_str!("draw_ui/migrate.rs")),
    ("draw_ui/title_classic.rs", include_str!("draw_ui/title_classic.rs")),
    ("draw_ui/settings.rs", include_str!("draw_ui/settings.rs")),
    ("draw_ui/reader.rs", include_str!("draw_ui/reader.rs")),
    ("draw_ui/player.rs", include_str!("draw_ui/player.rs")),
    ("draw_ui/setup.rs", include_str!("draw_ui/setup.rs")),
    ("pages_draw.rs", include_str!("pages_draw.rs")),
    ("library_draw.rs", include_str!("library_draw.rs")),
    ("parts.rs", include_str!("parts.rs")),
    ("glass.rs", include_str!("glass.rs")),
    ("settings_draw.rs", include_str!("settings_draw.rs")),
    ("title_draw.rs", include_str!("title_draw.rs")),
    ("media_draw.rs", include_str!("media_draw.rs")),
];

#[test]
fn the_dot_between_parts_of_a_line_has_one_space_each_side() {
    for (name, src) in DRAWING_SOURCES {
        for (n, line) in src.lines().enumerate() {
            assert!(!line.contains("  \u{b7}  ") && !line.contains("  \\u{b7}  ") && !line.contains("  \\u{00B7}  "), "{name}:{}: use ui_parts::SEP, not a double-spaced dot", n + 1);
        }
    }
}

#[test]
fn a_chevron_is_the_shared_one() {
    for (name, src) in DRAWING_SOURCES {
        for (n, line) in src.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            assert!(!code.contains("\"\u{203a}\"") && !code.contains("\"\\u{203a}\""), "{name}:{}: a chevron is drawn with draw_row_chevron, not typed as a letter", n + 1);
            assert!(!code.contains("fn draw_chevron_small") && !code.contains("fn chevron("), "{name}:{}: one chevron drawing only (draw_chevron_tip)", n + 1);
        }
    }
}

#[test]
fn a_chosen_row_in_modern_is_marked_by_the_shared_tick() {
    // The Languages rows, Appearance and the reader sheet all draw the same white check on the
    // main colour; a page that strokes its own check in the bar's ink gets a black tick on blue.
    let src = include_str!("draw_ui/browse.rs");
    let from = src.find("fn draw_languages").expect("draw_languages");
    let body = &src[from..(from + 6000).min(src.len())];
    assert!(body.contains("parts::draw_tick("), "Languages marks its chosen rows with parts::draw_tick in Modern");
}

#[test]
fn the_player_error_word_takes_the_looks_accent_not_classics_cyan() {
    let src = include_str!("draw_ui/player.rs");
    let at = src.find("let label = st.player_error_words().1;").expect("player error label");
    let next = &src[at..(at + 700).min(src.len())];
    assert!(next.contains("media_pal(st).accent") && !next.contains("0x33B5E5"), "the error card's action word uses the palette's accent");
}

#[test]
fn every_main_tab_sets_its_title_at_the_one_shared_size() {
    // Library, Updates and History size the title by the switch beside them; More has no switch and
    // must not fall back to the palette's 34: the title would jump when the tab changes.
    let src = include_str!("draw_ui/chrome.rs");
    assert!(src.contains("(gp::MAIN_TITLE_DP, h.title_room)"), "a main tab without a switch uses gp::MAIN_TITLE_DP");
    assert_eq!(gp::MAIN_TITLE_DP, 26.0);
}
