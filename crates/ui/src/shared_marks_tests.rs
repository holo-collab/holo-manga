//! The marks every page shares are drawn by one part each, so a page cannot drift from the others:
//! the dot between the parts of a grey line has one space each side, and a chevron is the shared
//! chevron (no text glyph, no second drawing of it).

const DRAWING_SOURCES: [(&str, &str); 8] = [
    ("draw_ui.rs", include_str!("draw_ui.rs")),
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
