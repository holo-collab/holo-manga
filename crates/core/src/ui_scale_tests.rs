//! Interface size: everything grows or shrinks together, and on Automatic the phone's
//! own text size setting decides.

use super::*;

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn automatic_follows_the_phone_text_size() {
    let mut st = AppState::new(3.0);
    assert!(close(st.density, 3.0));
    st.set_system_text_scale(1.3);
    assert!(close(st.density, 3.9));
}

#[test]
fn a_huge_phone_text_size_is_capped_so_screens_still_fit() {
    let mut st = AppState::new(3.0);
    st.set_system_text_scale(2.0);
    assert!(close(st.density, 3.0 * UI_SCALE_MAX));
    st.set_system_text_scale(0.5);
    assert!(close(st.density, 3.0 * UI_SCALE_MIN));
}

#[test]
fn a_chosen_size_wins_over_the_phone_setting() {
    let mut st = AppState::new(3.0);
    st.set_system_text_scale(1.3);
    st.settings.ui_scale = 1.15;
    st.apply_ui_scale();
    assert!(close(st.density, 3.45));
}

#[test]
fn a_new_screen_scale_keeps_the_chosen_size() {
    let mut st = AppState::new(1.0);
    st.settings.ui_scale = 1.3;
    st.set_base_density(2.0);
    assert!(close(st.density, 2.6));
}

#[test]
fn the_setting_steps_through_the_sizes_and_is_saved() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    let mut seen = vec![ui_scale_label(st.settings.ui_scale)];
    for _ in 0..UI_SCALES.len() {
        st.cycle_ui_scale(&db);
        seen.push(ui_scale_label(st.settings.ui_scale));
    }
    assert_eq!(seen, vec!["Automatic", "Small", "Normal", "Large", "Larger", "Automatic"]);
    st.cycle_ui_scale(&db);
    st.cycle_ui_scale(&db);
    st.cycle_ui_scale(&db);
    assert_eq!(ui_scale_label(db.load_settings().ui_scale), "Large");
    assert!(close(st.density, 2.0 * 1.15));
}

#[test]
fn the_saved_size_applies_when_the_app_starts() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = db.load_settings();
    s.ui_scale = 1.3;
    db.save_settings(&s).unwrap();
    let mut st = AppState::new(2.0);
    st.load_from_db(&db);
    assert!(close(st.density, 2.6));
}

#[test]
fn at_the_largest_size_on_a_small_phone_the_switch_stays_clear_of_the_icons() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2160.0;
    st.load_from_db(&db);
    st.set_system_text_scale(1.3);
    st.screen = Screen::Main(MainTab::Library);
    let d = st.density;
    let p = st.media_switch_rect();
    if st.media_switch_below() {
        assert!(p.y >= st.top_ins + 54.0 * d, "on its own row, under the icons");
        assert!(p.x + p.w <= st.width);
    } else {
        assert!(p.x + p.w <= st.width - 146.0 * d, "clear of the search, filter and refresh icons");
    }
    assert!(p.x >= st.content_left() + 12.0 * d);
}
