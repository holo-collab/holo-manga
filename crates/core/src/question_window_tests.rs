//! A question on a computer is one box centred in the whole window, at most as wide as the text
//! question's, with its dim over all of the window (the page sits beside the side panel and may
//! stop short of the window's right edge).

use super::*;

fn desk(w_dp: f32, h_dp: f32, d: f32) -> AppState {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(d);
    st.desktop = true;
    st.height = h_dp * d;
    st.width = w_dp * d;
    st.settings.look = Look::Modern;
    st.set_window_width(w_dp * d);
    st.categories = vec![Category { id: 11, name: "Favourites".into(), sort_order: 0 }];
    st.screen = Screen::Main(MainTab::More);
    st.push_screen(Screen::Categories);
    st.fit_frame();
    st.history_dialog = Some(ui_history::HistoryDialog { count: 0, title: "Delete \"Favourites\"?".into(), text: String::new(), go: "Delete".into(), ext_pkg: None, library_id: None, category_id: Some(11), confirm: None });
    let _ = db;
    st
}

#[test]
fn the_delete_question_is_one_centred_box_of_the_shared_width_on_every_window_size() {
    for (w, h, d) in [(1280.0, 800.0, 1.0), (1920.0, 1080.0, 2.0), (3840.0, 2160.0, 1.0), (900.0, 700.0, 1.0)] {
        let st = desk(w, h, d);
        let (b, [cancel, go]) = st.history_dialog_rects().unwrap();
        let shift = st.frame_shift();
        assert!(shift > 0.0, "{w}: the page sits beside the side panel");
        // In the window's own positions the box is centred.
        let centre = b.x + shift + b.w * 0.5;
        assert!((centre - st.window_w() * 0.5).abs() < 1.0, "{w}: centred in the window, at {centre}");
        let want = (st.window_w() - 64.0 * d).min(glass_parts::TEXT_DIALOG_W_DP * d);
        assert!((b.w - want).abs() < 1.0, "{w}: {} wide, wanted {want}", b.w);
        assert!(b.w <= glass_parts::TEXT_DIALOG_W_DP * d + 0.5, "{w}: at most the text question's width");
        assert!(cancel.x >= b.x && go.x + go.w <= b.x + b.w + 0.5, "{w}: the buttons are inside the box");
        assert!((cancel.w - go.w).abs() < 0.5);
    }
}

#[test]
fn every_alert_shares_that_box_and_a_tap_outside_it_stays_in_the_page_positions() {
    let st = desk(1920.0, 1080.0, 2.0);
    let (a, _) = st.history_dialog_rects().unwrap();
    let text_q = glass_parts::text_dialog(st.window_w(), st.height, false, st.density);
    assert!((a.w - text_q.panel.w).abs() < 0.5, "the alert is as wide as the text question");
    assert_eq!(st.modal_rect(), Some(a));
}
