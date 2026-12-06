//! Settings in two panes on the wide touch layout: the list of sections on the left, the chosen
//! section's page on the right. The folded phone, Classic and the computer keep what they had.

use super::*;

const D: f32 = 2.5;

fn app(win_dp: f32, height_dp: f32, look: Look, desktop: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.desktop = desktop;
    st.width = win_dp * D;
    st.height = height_dp * D;
    st.set_window_width(win_dp * D);
    st.top_ins = 24.0 * D;
    st.bot_ins = 16.0 * D;
    st.clock_ms = 1_796_328_000_000;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = true;
    st.screen = Screen::Main(MainTab::More);
    st.cmds.clear();
    st.set_window_width(win_dp * D);
    st.fit_frame();
    (db, st)
}

fn fold() -> (MangaDb, AppState) {
    app(691.0, 829.0, Look::Modern, false)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    // (x, y) are page positions; the host sends window positions.
    let wx = x + st.frame_shift();
    st.on_touch(0, wx, y, 1000, db);
    st.on_touch(2, wx, y, 1040, db);
}

fn centre(r: Rect) -> (f32, f32) {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

#[test]
fn the_wide_touch_rule_holds_on_the_fold_and_nowhere_else() {
    let (_db, st) = fold();
    assert!(st.wide_touch(), "the opened Fold, Modern, rail on");
    let (_db, st) = app(1000.0, 700.0, Look::Modern, false);
    assert!(st.wide_touch(), "a tablet");
    let (_db, st) = app(390.0, 800.0, Look::Modern, false);
    assert!(!st.wide_touch(), "the folded phone");
    let (_db, st) = app(1000.0, 700.0, Look::Classic, false);
    assert!(!st.wide_touch(), "Classic");
    let (_db, st) = app(1400.0, 800.0, Look::Modern, true);
    assert!(!st.wide_touch(), "a computer");
    let (_db, st) = app(620.0, 829.0, Look::Modern, false);
    assert!(!st.wide_touch(), "552 dp beside the rail is under the 560 dp the rule asks");
}

#[test]
fn opening_settings_on_the_fold_shows_the_first_section_beside_the_list() {
    let (_db, mut st) = fold();
    st.push_screen(Screen::Settings);
    st.fit_frame();
    assert!(st.settings_two_pane());
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance), "the first section is already open");
    let (rail, pane) = (RAIL_GLASS_W_DP * D, SETTINGS_PANE_W_DP * D);
    assert_eq!(st.side_frame(), rail, "the rail is still the rail");
    assert_eq!(st.pane_left(), pane);
    assert_eq!(st.frame_shift(), rail + pane);
    assert!((st.width + rail + pane - st.window_w()).abs() < 1.0, "the section's page is what the rail and the list leave");
    let rows = st.settings_list_rows();
    assert_eq!(rows.len(), SettingsSection::HUB.len(), "every section of the Settings page is in the list");
    for (i, r) in rows.iter().enumerate() {
        assert!(r.x >= -pane - 0.01 && r.x + r.w <= 0.01, "row {i} is in the list's strip: {r:?}");
        assert!(r.h >= 44.0 * D, "row {i} is at least 44 dp tall");
        if i > 0 {
            assert!(r.y >= rows[i - 1].y + rows[i - 1].h - 0.01, "row {i} does not overlap the one above");
        }
    }
    let hb = st.header_bottom();
    assert!(rows[0].y >= hb, "the list starts under the header");
    assert!(rows.last().unwrap().y + rows.last().unwrap().h <= st.height, "all seven fit a tall screen");
}

#[test]
fn the_folded_phone_the_narrow_window_classic_and_the_computer_keep_their_settings_page() {
    for (w, h, look, desk) in [(390.0, 800.0, Look::Modern, false), (620.0, 829.0, Look::Modern, false), (691.0, 829.0, Look::Classic, false), (1400.0, 800.0, Look::Classic, true), (800.0, 800.0, Look::Modern, true)] {
        let (_db, mut st) = app(w, h, look, desk);
        st.push_screen(Screen::Settings);
        st.fit_frame();
        assert!(!st.settings_two_pane(), "{w} dp {look:?} desktop {desk}");
        assert_eq!(st.pane_left(), 0.0);
        assert!(st.settings_list_rows().is_empty());
        if !desk {
            assert_eq!(st.screen, Screen::Settings, "the phone's page of sections, one at a time");
            assert!((st.width + st.side_frame() - st.window_w()).abs() < 1.0);
        }
    }
}

#[test]
fn tapping_a_section_swaps_the_right_pane_and_back_leaves_settings() {
    let (db, mut st) = fold();
    st.push_screen(Screen::Settings);
    st.fit_frame();
    let depth = st.back_stack.len();
    let rows = st.settings_list_rows();
    for (i, sec) in SettingsSection::HUB.iter().enumerate() {
        let (x, y) = centre(rows[i]);
        tap(&mut st, &db, x, y);
        st.fit_frame();
        assert_eq!(st.screen, Screen::SettingsSub(*sec), "a tap on row {i} opens {sec:?} on the right");
        assert_eq!(st.back_stack.len(), depth, "no page is pushed");
        assert_eq!(st.scroll_y, 0.0);
    }
    st.handle_back(&db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Main(MainTab::More), "Back from Settings leaves Settings whichever section shows");
}

#[test]
fn the_back_button_is_at_the_top_of_the_list_and_the_right_pane_has_the_sections_name_only() {
    let (db, mut st) = fold();
    st.push_screen(Screen::Settings);
    st.fit_frame();
    let back = st.settings_list_back();
    assert!(back.w >= 44.0 * D && back.h >= 44.0 * D, "a 44 dp button: {back:?}");
    assert!(back.x < 0.0 && back.x + back.w <= 0.0, "it is above the list, left of the section's page");
    assert!(back.y + back.h <= st.header_bottom());
    assert_eq!(st.back_rect(), Some(back), "the page's Back is that button");
    let (hk, _) = st.header_spec().unwrap();
    assert_eq!(hk, glass_parts::HeaderKind::Tab, "the section's heading has no Back of its own");
    // Reading, then Back by a tap on the button.
    let (x, y) = centre(back);
    tap(&mut st, &db, x, y);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Main(MainTab::More));
}

#[test]
fn a_link_to_a_section_opens_it_on_the_right_and_keeps_the_list() {
    let (_db, mut st) = fold();
    st.push_screen(Screen::SettingsSub(SettingsSection::Player));
    st.fit_frame();
    assert!(st.settings_two_pane());
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Player));
    assert_eq!(st.settings_pane, SettingsSection::Player);
    // Settings again shows the last one.
    let (_db, mut st2) = fold();
    st2.push_screen(Screen::SettingsSub(SettingsSection::Reader));
    st2.fit_frame();
    st2.handle_back(&_db);
    st2.push_screen(Screen::Settings);
    st2.fit_frame();
    assert_eq!(st2.screen, Screen::SettingsSub(SettingsSection::Reader));
}

#[test]
fn the_ai_service_form_and_about_open_as_their_own_page_beside_the_rail_only() {
    let (_db, mut st) = fold();
    st.push_screen(Screen::SettingsSub(SettingsSection::AiService));
    st.fit_frame();
    assert!(!st.settings_two_pane());
    assert_eq!(st.pane_left(), 0.0);
    assert!((st.width + st.side_frame() - st.window_w()).abs() < 1.0);
    st.screen = Screen::SettingsSub(SettingsSection::About);
    st.fit_frame();
    assert!(!st.settings_two_pane());
}

#[test]
fn every_row_of_every_section_is_in_the_right_pane_and_does_what_it_does_on_the_phone() {
    let fp = |st: &AppState| format!("{:?} | {:?}", st.settings, st.cmds);
    for sec in SettingsSection::HUB {
        let (db, probe) = fold();
        let n = probe.settings_rows(sec).len();
        for idx in 0..n {
            // The phone: the row's own tap.
            let (_d, mut phone) = app(390.0, 800.0, Look::Modern, false);
            phone.screen = Screen::SettingsSub(sec);
            phone.fit_frame();
            phone.settings_row_tap(sec, idx, &db);
            // The wide pane: a touch on the row where it is.
            let (_d2, mut st) = fold();
            st.push_screen(Screen::SettingsSub(sec));
            st.fit_frame();
            let r = st.settings_row_rect(sec, idx);
            assert!(r.x >= -0.01 && r.x + r.w <= st.width + 0.01, "{sec:?} row {idx} is inside the right pane: {r:?}");
            assert!(r.h >= 44.0 * D - 0.01, "{sec:?} row {idx} is tall enough to tap");
            // A row below the fold of the screen is reached by scrolling, as on the phone.
            if r.y + r.h > st.height {
                st.scroll_y = (r.y + r.h - st.height + 40.0 * D).min(st.max_scroll.max(1000.0));
            }
            let r = st.settings_row_rect(sec, idx);
            let (x, y) = centre(r);
            tap(&mut st, &db, x, y);
            let (a, b) = (fp(&phone), fp(&st));
            assert_eq!(a, b, "{sec:?} row {idx}: the same thing happens");
        }
    }
}

#[test]
fn a_short_screen_scrolls_the_list_by_itself_and_the_page_stays() {
    let (db, mut st) = app(800.0, 380.0, Look::Modern, false);
    assert!(st.wide_touch(), "a phone on its side keeps the rail");
    st.push_screen(Screen::Settings);
    st.fit_frame();
    let max = st.settings_list_max_scroll();
    assert!(max > 0.0, "seven rows do not fit 380 dp: {max}");
    let rows = st.settings_list_rows();
    let (x, y) = centre(rows[0]);
    let (wx, hb) = (x + st.frame_shift(), st.header_bottom());
    st.on_touch(0, wx, y + 150.0, 1000, &db);
    st.on_touch(1, wx, y + 100.0, 1016, &db);
    st.on_touch(1, wx, y + 20.0, 1032, &db);
    st.on_touch(2, wx, y + 20.0, 1048, &db);
    assert!(st.settings_list_scroll > 0.0, "the list followed the finger");
    assert_eq!(st.scroll_y, 0.0, "the section's page did not");
    assert_eq!(st.fling_vel, 0.0);
    assert!(hb > 0.0);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance), "a drag is not a tap");
    // The page's own drag scrolls the page.
    let px = 100.0 * D + st.frame_shift();
    st.on_touch(0, px, 600.0, 2000, &db);
    st.on_touch(1, px, 500.0, 2016, &db);
    st.on_touch(1, px, 300.0, 2032, &db);
    st.on_touch(2, px, 300.0, 2048, &db);
    assert!(st.settings_list_scroll <= max + 0.01);
}

#[test]
fn unfolding_inside_a_section_brings_the_list_and_folding_takes_it_away() {
    let (db, mut st) = app(390.0, 800.0, Look::Modern, false);
    st.push_screen(Screen::Settings);
    st.push_screen(Screen::SettingsSub(SettingsSection::Reader));
    st.fit_frame();
    assert!(!st.settings_two_pane());
    st.set_window_width(691.0 * D);
    st.height = 829.0 * D;
    st.fit_frame();
    assert!(st.settings_two_pane());
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Reader));
    // Back leaves Settings, not just the section.
    st.handle_back(&db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Main(MainTab::More), "Back left Settings");
}
