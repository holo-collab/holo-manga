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
    // 1280 points less the 80-point rail leaves 1200: six cards with their gaps.
    assert_eq!(library(true, 1280.0).grid_cols(), 6);
    assert_eq!(library(true, 1920.0).grid_cols(), 10);
    assert_eq!(library(true, 500.0).grid_cols(), 2, "a narrow window, no rail");
}

#[test]
fn the_phone_keeps_its_own_column_setting() {
    let st = library(false, 1280.0);
    assert_eq!(st.grid_cols(), (st.settings.library_columns.clamp(2, 5) as usize + 2).min(6));
}
