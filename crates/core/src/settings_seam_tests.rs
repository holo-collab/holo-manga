//! The narrow Settings pages and the wide one-page Settings are built by different code. Every
//! row a narrow page has must be on the wide page too: same name, same kind, same action.

use super::*;
use super::ui_settings_wide::WIDE_SECTIONS;

/// A computer window `w` dp wide showing `screen`, in Modern.
fn desk(w: f32, screen: Screen) -> AppState {
    desk_in(w, screen, Look::Modern)
}

fn desk_in(w: f32, screen: Screen, look: Look) -> AppState {
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.height = 900.0;
    st.screen = screen;
    st.set_window_width(w);
    st.fit_frame();
    st
}

fn fingerprint(st: &AppState) -> String {
    format!("{:?} | {:?} | {:?}", st.screen, st.settings, st.cmds)
}

#[test]
fn the_narrow_appearance_page_and_the_wide_one_have_the_same_switches() {
    let narrow = desk(480.0, Screen::SettingsSub(SettingsSection::Appearance));
    assert!(!narrow.settings_one_page(), "480 wide is the narrow, page-by-page Settings");
    // The narrow page's own rows outside `settings_rows`: Frosted glass and Reduce motion.
    assert!(narrow.frosted_row_rect().h > 0.0 && narrow.reduce_row_rect().h > 0.0);
    let wide = desk(1700.0, Screen::Settings);
    assert!(wide.settings_one_page());
    let lay = wide.settings_wide_layout();
    let a = lay.boxes.iter().find(|b| b.sec == SettingsSection::Appearance).unwrap();
    assert!(a.frosted.is_some(), "Frosted glass is on the wide page");
    let r = a.reduce.expect("Reduce motion is on the wide page");
    // It sits right under Frosted glass and above the first row.
    assert!(r.y >= a.frosted.unwrap().y + a.frosted.unwrap().h);
    assert!(r.y + r.h <= a.rows[0].y + 0.01);
    assert_eq!(wide.reduce_motion_text(), narrow.reduce_motion_text());
}

#[test]
fn a_tap_on_the_wide_reduce_motion_row_flips_it_and_keeps_it() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = desk(1700.0, Screen::Settings);
    let a = st.settings_wide_layout().boxes.iter().find(|b| b.sec == SettingsSection::Appearance).unwrap().clone();
    let r = a.reduce.unwrap();
    let before = st.reduced_motion();
    let (x, y) = (r.x + r.w * 0.5 + st.frame_shift(), r.y + r.h * 0.5 + st.header_bottom() - st.scroll_y);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
    assert_ne!(st.reduced_motion(), before);
    assert!(st.settings.reduce_chosen);
}

#[test]
fn every_row_of_every_narrow_section_is_on_the_wide_page_and_does_the_same() {
    let db = MangaDb::open_in_memory().unwrap();
    for sec in WIDE_SECTIONS {
        let narrow = desk(480.0, Screen::SettingsSub(sec));
        // The one page of every section: a computer window under 984 dp (from there the
        // two-column More page takes over), in either look.
        let wide = desk_in(940.0, Screen::Settings, Look::Classic);
        let (nrows, wrows) = (narrow.settings_rows(sec), wide.settings_rows(sec));
        assert_eq!(nrows, wrows, "{sec:?}: same names, notes and kinds");
        let lay = wide.settings_wide_layout();
        let b = lay.boxes.iter().find(|b| b.sec == sec).unwrap();
        assert_eq!(b.rows.len(), nrows.len(), "{sec:?}: a place for every row");
        for (i, rc) in b.rows.iter().enumerate() {
            let mut n = desk_in(480.0, Screen::SettingsSub(sec), Look::Classic);
            n.settings_row_tap(sec, i, &db);
            let mut w = desk_in(940.0, Screen::Settings, Look::Classic);
            let (x, y) = (rc.x + rc.w * 0.5, rc.y + rc.h * 0.5);
            // `settings_wide_tap` takes page positions relative to the header.
            w.scroll_y = 0.0;
            let yy = y + w.header_bottom();
            w.settings_wide_tap(x, yy, &db);
            let (mut nf, mut wf) = (fingerprint(&n), fingerprint(&w));
            // The screen differs only by where the row was tapped from.
            nf = nf.replacen(&format!("{:?}", n.screen), "", 1);
            wf = wf.replacen(&format!("{:?}", w.screen), "", 1);
            if matches!(n.screen, Screen::SettingsSub(_)) && matches!(w.screen, Screen::Settings) {
                assert_eq!(nf, wf, "{sec:?} row {i} ({}): same action", nrows[i].0);
            } else {
                assert_eq!(n.screen, w.screen, "{sec:?} row {i} ({}): opens the same page", nrows[i].0);
            }
        }
    }
}

#[test]
fn the_reduce_motion_note_stops_saying_it_follows_the_device_once_the_switch_was_used() {
    let db = MangaDb::open_in_memory().unwrap();
    for desktop in [true, false] {
        let mut st = AppState::new(1.0);
        st.desktop = desktop;
        assert!(st.reduce_motion_text().contains("Follows"), "before: it says the device decides");
        st.toggle_reduce_motion(&db);
        assert!(!st.reduce_motion_text().contains("Follows"), "{desktop}: {}", st.reduce_motion_text());
        assert!(st.reduce_motion_text().starts_with("No bouncing or sliding"));
        st.toggle_reduce_motion(&db);
        assert!(!st.reduce_motion_text().contains("Follows"), "off by hand says the same");
    }
}

#[test]
fn the_empty_categories_page_names_the_button_it_has() {
    let mut st = AppState::new(1.0);
    st.desktop = true;
    assert_eq!(st.categories_empty_words(), "Click Add above to organize your Library");
    st.desktop = false;
    assert_eq!(st.categories_empty_words(), "Tap Add above to organize your Library");
    assert_eq!(CATEGORIES_ADD_WORD, "Add", "the header's button");
}
