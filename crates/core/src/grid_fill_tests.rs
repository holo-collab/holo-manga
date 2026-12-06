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
    for look in [Look::Modern] {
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

// ---- The wide touch layout: covers keep a folded phone's width and the row fills ----

fn fold_lib(room_dp: f32, cols: u32) -> AppState {
    let mut st = AppState::new(2.5);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.library_columns = cols;
    st.height = 830.0 * 2.5;
    st.screen = Screen::Main(MainTab::Library);
    st.set_window_width((room_dp + RAIL_GLASS_W_DP) * 2.5);
    st.width = room_dp * 2.5;
    st.fit_frame();
    st
}

#[test]
fn the_opened_fold_shows_five_covers_across_each_about_a_folded_phones_cover() {
    let st = fold_lib(599.0, 3);
    assert!(st.wide_touch());
    let g = st.grid_metrics(false);
    assert_eq!(st.grid_cols(), 5, "5 across on the Fold");
    let w = g.card_w / 2.5;
    assert!((100.0..=115.0).contains(&w), "a cover is {w} dp wide");
    let last = st.grid_card_rect(4, 0.0, false);
    assert!((st.content_width() - (last.x + last.w) - g.pad).abs() < 0.5, "the row is filled to the margin");
}

#[test]
fn a_tablet_shows_more_covers_by_the_same_rule_and_the_setting_scales_it() {
    let (fold, tablet) = (fold_lib(599.0, 3), fold_lib(908.0, 3));
    assert!(tablet.grid_cols() > fold.grid_cols(), "{} against {}", tablet.grid_cols(), fold.grid_cols());
    let w = tablet.grid_metrics(false).card_w / 2.5;
    assert!((100.0..=130.0).contains(&w), "a tablet cover is {w} dp wide");
    // The Display setting still wins: bigger covers with 2 per row, smaller with 4.
    let (two, four) = (fold_lib(599.0, 2), fold_lib(599.0, 4));
    assert!(two.grid_cols() < fold.grid_cols() && fold.grid_cols() < four.grid_cols(), "{} {} {}", two.grid_cols(), fold.grid_cols(), four.grid_cols());
}

#[test]
fn a_folded_phone_and_a_computer_and_classic_keep_the_columns_they_had() {
    let mut st = AppState::new(2.5);
    st.settings.look = Look::Modern;
    st.width = 390.0 * 2.5;
    st.screen = Screen::Main(MainTab::Library);
    assert!(!st.wide_touch());
    assert_eq!(st.grid_cols(), 3);
    // 600 dp and over without the rail keeps its old rule (the setting plus two).
    st.width = 700.0 * 2.5;
    assert_eq!(st.grid_cols(), 5);
    let mut st = fold_lib(599.0, 3);
    st.settings.look = Look::Classic;
    let m = { let mut m = fold_lib(599.0, 3); m.settings.look = Look::Modern; m };
    assert_eq!((st.wide_touch(), st.grid_cols()), (m.wide_touch(), m.grid_cols()), "Classic has Modern\'s columns");
}

#[test]
fn search_results_rows_show_more_covers_across_not_bigger_ones() {
    let mut st = fold_lib(599.0, 3);
    st.screen = Screen::GlobalSearch;
    st.fit_frame();
    assert!(st.wide_touch() && st.glass_page());
    let w = st.search_card_w() / 2.5;
    assert!((100.0..=115.0).contains(&w), "a result cover is {w} dp wide");
    let per_row = ((st.width - 32.0 * 2.5 + 10.0 * 2.5) / (st.search_card_w() + 10.0 * 2.5)).round();
    assert_eq!(per_row, 5.0);
    // A folded phone keeps three across.
    let mut ph = AppState::new(2.5);
    ph.settings.look = Look::Modern;
    ph.width = 390.0 * 2.5;
    ph.screen = Screen::GlobalSearch;
    assert!((ph.search_card_w() - (390.0 * 2.5 - 32.0 * 2.5 - 20.0 * 2.5) / 3.0).abs() < 0.01);
}
