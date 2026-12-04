//! The look and the first-start guide settings: who gets Modern, and who stays on Classic.

use super::*;

#[test]
fn a_fresh_install_starts_modern_with_the_guide() {
    let db = MangaDb::open_in_memory().unwrap();
    assert!(db.is_fresh());
    let s = db.load_settings();
    assert_eq!(s.look, Look::Modern);
    assert_eq!(s.theme_mode, ThemeMode::System);
    assert!(!s.frosted_glass);
    assert!(!s.setup_done);
}

#[test]
fn an_existing_library_skips_the_guide_and_stays_classic() {
    let db = MangaDb::open_in_memory().unwrap();
    db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    db.add_repo("https://example.org/index.min.json", "Example").unwrap();
    assert!(!db.is_fresh());
    let s = db.load_settings();
    assert_eq!(s.look, Look::Classic);
    assert!(s.setup_done);
    assert!(!s.new_look_note_seen);
    assert_eq!(db.list_repos().unwrap().len(), 1);
    assert_eq!(db.list_library(None, "", 0).unwrap().len(), 1);
}

#[test]
fn look_settings_survive_a_restart() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = db.load_settings();
    s.look = Look::Modern;
    s.theme_mode = ThemeMode::Light;
    s.frosted_glass = true;
    s.setup_done = true;
    s.setup_page = 3;
    s.new_look_note_seen = true;
    db.save_settings(&s).unwrap();
    let b = db.load_settings();
    assert_eq!(b.look, Look::Modern);
    assert_eq!(b.theme_mode, ThemeMode::Light);
    assert!(b.frosted_glass);
    assert!(b.setup_done);
    assert_eq!(b.setup_page, 3);
    assert!(b.new_look_note_seen);
}

#[test]
fn follow_system_uses_the_systems_choice() {
    let mut st = AppState::new(3.0);
    st.settings.look = Look::Modern;
    st.settings.theme_mode = ThemeMode::System;
    st.system_dark = false;
    assert!(!st.dark());
    st.system_dark = true;
    assert!(st.dark());
    st.settings.theme_mode = ThemeMode::Light;
    assert!(!st.dark());
    st.settings.theme_mode = ThemeMode::Dark;
    st.system_dark = false;
    assert!(st.dark());
    st.settings.look = Look::Classic;
    st.settings.theme_mode = ThemeMode::Light;
    assert!(st.dark());
}

#[test]
fn a_tap_lands_on_the_drawn_category_tab() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.show_category_tabs = true;
    st.categories = vec![Category { id: 11, name: "Reading".into(), sort_order: 1 }, Category { id: 12, name: "Later".into(), sort_order: 2 }];
    let y = st.header_bottom() + 10.0;
    st.cat_tab_hits = vec![Rect::new(20.0, y - 20.0, 100.0, 60.0), Rect::new(120.0, y - 20.0, 300.0, 60.0), Rect::new(420.0, y - 20.0, 150.0, 60.0)];
    st.active_category = None;
    st.on_touch(0, 500.0, y, 0, &db);
    st.on_touch(2, 500.0, y, 30, &db);
    assert_eq!(st.active_category, Some(11));
    // A tap past the last drawn tab changes nothing.
    st.on_touch(0, 900.0, y, 100, &db);
    st.on_touch(2, 900.0, y, 130, &db);
    assert_eq!(st.active_category, Some(11));
}

fn strip_state(overflow: bool) -> (AppState, f32) {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.show_category_tabs = true;
    st.categories = vec![Category { id: 11, name: "Reading".into(), sort_order: 1 }, Category { id: 12, name: "Later".into(), sort_order: 2 }];
    let y = st.header_bottom() + 10.0;
    let none = Rect::new(0.0, 0.0, 0.0, 0.0);
    st.cat_strip_overflow = overflow;
    st.cat_tab_hits = if overflow {
        vec![Rect::new(110.0, y - 20.0, 300.0, 60.0), Rect::new(410.0, y - 20.0, 300.0, 60.0), Rect::new(710.0, y - 20.0, 250.0, 60.0), none]
    } else {
        vec![Rect::new(0.0, y - 20.0, 200.0, 60.0), Rect::new(200.0, y - 20.0, 300.0, 60.0), Rect::new(500.0, y - 20.0, 200.0, 60.0), Rect::new(700.0, y - 20.0, 200.0, 60.0)]
    };
    (st, y)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 0, db);
    st.on_touch(2, x, y, 30, db);
}

#[test]
fn arrows_only_show_when_the_tabs_overflow() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, y) = strip_state(false);
    st.cat_first = 0;
    // Far left selects the tab drawn there; far right (past the last tab) does nothing.
    tap(&mut st, &db, 5.0, y);
    assert_eq!(st.active_category, None);
    st.active_category = Some(12);
    tap(&mut st, &db, 1075.0, y);
    assert_eq!(st.active_category, Some(12));
    assert_eq!(st.cat_first, 0);
    tap(&mut st, &db, 5.0, y);
    assert_eq!(st.cat_first, 0);
    assert_eq!(st.active_category, None);
}

#[test]
fn the_right_arrow_steps_to_the_next_tab_when_they_overflow() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, y) = strip_state(true);
    st.cat_first = 0;
    tap(&mut st, &db, 1075.0, y);
    assert_eq!(st.cat_first, 1);
    // Once the last tab is fully drawn, the arrow stops stepping.
    st.cat_tab_hits[3] = Rect::new(710.0, y - 20.0, 250.0, 60.0);
    tap(&mut st, &db, 1075.0, y);
    assert_eq!(st.cat_first, 1);
    tap(&mut st, &db, 5.0, y);
    assert_eq!(st.cat_first, 0);
}
