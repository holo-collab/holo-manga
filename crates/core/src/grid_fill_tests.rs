//! The Library's covers fill the row at every window width: the gap between covers is the
//! normal gutter, never more, and the margins at both ends are the same.

use super::*;

fn desk_at(dp: f32, cols: u32, look: Look) -> AppState {
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.library_columns = cols;
    st.height = 900.0;
    st.screen = Screen::Main(MainTab::Library);
    st.set_window_width(dp);
    st.fit_frame();
    st
}

#[test]
fn covers_fill_the_row_with_the_normal_gutter_at_every_width_and_column_setting() {
    for look in [Look::Modern, Look::Classic] {
        for dp in [360.0, 411.0, 480.0, 600.0, 720.0, 840.0] {
            for cols in [2, 3, 4] {
                let st = desk_at(dp, cols, look);
                let g = st.grid_metrics(false);
                let n = st.grid_cols();
                let tag = format!("{look:?} {dp} dp, setting {cols}: {n} columns, cover {}, gap {}", g.card_w, g.gap_x);
                let (_, _, gutter, _) = if look == Look::Modern { (0.0, 0.0, 16.0, 0.0) } else { (0.0, 0.0, 8.0, 0.0) };
                assert!((g.gap_x - gutter).abs() < 0.01, "{tag}: the gap is the normal gutter");
                let first = st.grid_card_rect(0, 0.0, false);
                let last = st.grid_card_rect(n - 1, 0.0, false);
                let right = st.content_left() + st.content_width();
                assert!((first.x - st.content_left() - g.pad).abs() < 0.01, "{tag}");
                assert!((right - (last.x + last.w) - g.pad).abs() < 0.01, "{tag}: covers reach the right margin");
                assert!(g.card_w >= 100.0 && g.card_w <= 230.0, "{tag}: a sensible cover");
            }
        }
    }
}

#[test]
fn the_phones_own_layout_at_360_and_411_is_unchanged() {
    // The phone (not a computer window) keeps the columns setting: 16 dp margin, 12 dp gaps.
    for (dp, cols, card) in [(360.0_f32, 2, 158.0_f32), (360.0, 3, 101.333), (360.0, 4, 73.0), (411.0, 2, 183.5), (411.0, 3, 118.333), (411.0, 4, 85.75)] {
        let mut st = AppState::new(1.0);
        st.settings.look = Look::Modern;
        st.settings.setup_done = true;
        st.settings.library_columns = cols;
        st.width = dp;
        st.height = 800.0;
        st.screen = Screen::Main(MainTab::Library);
        assert!(!st.desktop);
        let g = st.grid_metrics(false);
        assert_eq!(st.grid_cols(), cols as usize);
        assert!((g.card_w - card).abs() < 0.01, "{dp} dp, {cols} columns: {}", g.card_w);
        assert_eq!((g.pad, g.gap_x), (16.0, 12.0));
    }
}
