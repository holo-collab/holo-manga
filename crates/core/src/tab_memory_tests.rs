//! Coming back to a main tab puts you where you were in it, not at the top.

use super::*;

fn state() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.switch_main_tab(MainTab::History, &db);
    (db, st)
}

#[test]
fn a_tab_keeps_its_place() {
    let (db, mut st) = state();
    st.scroll_y = 500.0;
    st.switch_main_tab(MainTab::Updates, &db);
    assert_eq!(st.scroll_y, 0.0);
    st.scroll_y = 120.0;
    st.switch_main_tab(MainTab::History, &db);
    assert_eq!(st.scroll_y, 500.0);
    st.switch_main_tab(MainTab::Updates, &db);
    assert_eq!(st.scroll_y, 120.0);
}

#[test]
fn tapping_the_tab_you_are_on_goes_to_the_top() {
    let (db, mut st) = state();
    st.scroll_y = 500.0;
    st.switch_main_tab(MainTab::History, &db);
    assert_eq!(st.scroll_y, 0.0);
}

#[test]
fn the_place_under_an_inner_screen_is_kept() {
    let (db, mut st) = state();
    st.switch_main_tab(MainTab::Library, &db);
    st.scroll_y = 300.0;
    st.push_screen(Screen::Downloads);
    st.scroll_y = 40.0;
    st.switch_main_tab(MainTab::Updates, &db);
    st.switch_main_tab(MainTab::Library, &db);
    assert_eq!(st.screen, Screen::Downloads, "the page that was open comes back");
    assert_eq!(st.scroll_y, 40.0);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert_eq!(st.scroll_y, 300.0);
}

#[test]
fn manga_and_anime_keep_their_own_places() {
    let (db, mut st) = state();
    st.scroll_y = 500.0;
    st.switch_main_tab(MainTab::Updates, &db);
    st.settings.media_kind = MediaKind::Anime;
    st.switch_main_tab(MainTab::History, &db);
    assert_eq!(st.scroll_y, 0.0, "the anime history has its own place");
}
