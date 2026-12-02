//! The desktop window's layout: the same screens, shaped for a wide window and a mouse.

use super::*;

fn library(desktop: bool, width_pts: f32) -> AppState {
    let mut st = AppState::new(1.5);
    st.desktop = desktop;
    st.width = width_pts * 1.5;
    st.height = 820.0 * 1.5;
    st
}

#[test]
fn desktop_cards_are_about_156_points_wide_so_a_wider_window_shows_more() {
    // 1280 points less the 232-point sidebar leaves 1048: five cards with their gaps.
    assert_eq!(library(true, 1280.0).grid_cols(), 5);
    assert_eq!(library(true, 1920.0).grid_cols(), 9);
    assert_eq!(library(true, 500.0).grid_cols(), 2, "a narrow window, no rail");
}

#[test]
fn the_phone_keeps_its_own_column_setting() {
    let st = library(false, 1280.0);
    assert_eq!(st.grid_cols(), (st.settings.library_columns.clamp(2, 5) as usize + 2).min(6));
}

#[test]
fn a_wide_desktop_window_has_the_labelled_sidebar_and_a_narrower_one_the_rail() {
    assert_eq!(library(true, 1280.0).nav_rail_width(), 232.0 * 1.5);
    assert_eq!(library(true, 800.0).nav_rail_width(), 80.0 * 1.5, "too narrow for labels beside icons");
    assert_eq!(library(false, 1280.0).nav_rail_width(), 80.0 * 1.5, "the phone keeps its rail");
}

#[test]
fn the_sidebar_lists_its_tabs_from_under_the_app_name() {
    let (start, item) = library(true, 1280.0).nav_rail_layout();
    assert_eq!((start, item), (72.0 * 1.5, 48.0 * 1.5));
}

#[test]
fn desktop_cards_sit_in_the_design_s_grid_with_room_for_two_title_lines_and_the_source() {
    let st = library(true, 1280.0);
    let g = st.grid_metrics(false);
    // (1048 - 2 * 32 - 4 * 20) / 5 = 180.8 points a card.
    assert!((g.card_w - 180.8 * 1.5).abs() < 0.01, "{}", g.card_w / 1.5);
    assert_eq!(g.below, 66.0 * 1.5, "titles go under the cover, even if the setting says compact");
    let r = st.grid_card_rect(6, 100.0, false);
    assert!((r.x - (232.0 + 32.0 + 180.8 + 20.0) * 1.5).abs() < 0.01, "second column");
    assert!((r.y - (100.0 + 24.0 * 1.5 + g.cover_h + g.below + 28.0 * 1.5)).abs() < 0.01, "second row");
}

#[test]
fn the_phone_grid_is_unchanged() {
    let st = library(false, 400.0);
    let g = st.grid_metrics(false);
    assert_eq!((g.pad, g.gap_x, g.below), (10.0 * 1.5, 10.0 * 1.5, 0.0));
    assert_eq!(st.grid_metrics(true).below, 36.0 * 1.5);
}

fn tap_more_row(desktop: bool, rows_down: f32) -> Screen {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(desktop, 1280.0);
    st.screen = Screen::Main(MainTab::More);
    let d = st.density;
    // Header, two toggles, gap, private library, gap, then the rest at 58 points each.
    let y = st.header_bottom() + 92.0 * d + 58.0 * d * 3.0 + 24.0 * d + 58.0 * d * rows_down + 20.0 * d;
    st.on_touch(0, 600.0, y, 0, &db);
    st.on_touch(2, 600.0, y, 40, &db);
    st.screen.clone()
}

#[test]
fn the_desktop_more_page_has_no_translations_row_so_settings_follows_data_and_storage() {
    // Row 0 here is Categories, 1 Data and storage; the next row down is Settings (after a gap on the phone too).
    assert!(matches!(tap_more_row(true, 2.0), Screen::Settings), "{:?}", tap_more_row(true, 2.0));
}

#[test]
fn the_phone_more_page_keeps_its_translations_row() {
    assert!(matches!(tap_more_row(false, 2.0), Screen::Translations), "{:?}", tap_more_row(false, 2.0));
}
