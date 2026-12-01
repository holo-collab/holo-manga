//! The search box: it stays while a search is applied, and closing it clears the search.

use super::*;

fn state_with_library() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for t in ["Solo Leveling", "Frieren"] {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/{t}"), title: t.into(), ..Default::default() }).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.sources = vec![SourceInfo { id: 5, name: "Five".into(), lang: "en".into(), ..Default::default() }];
    st.switch_main_tab(MainTab::Library, &db);
    st.cmds.clear();
    (db, st)
}

/// The last show/hide sent for the box: (shown, text, keyboard up).
fn last_box(st: &AppState) -> Option<(bool, String, bool)> {
    st.cmds.iter().rev().find_map(|c| match c {
        AppCmd::ShowInlineSearch { show, initial, focus, .. } => Some((*show, initial.clone(), *focus)),
        _ => None,
    })
}

fn titles(st: &AppState) -> Vec<String> {
    st.visible_library().iter().map(|m| m.title.clone()).collect()
}

#[test]
fn closing_the_box_clears_the_search() {
    let (db, mut st) = state_with_library();
    st.open_inline_search(String::new(), "Search library...");
    st.on_inline_search_changed("solo".into());
    assert_eq!(titles(&st), vec!["Solo Leveling"]);
    st.handle_back(&db);
    assert!(!st.search_active);
    assert_eq!(last_box(&st).map(|b| b.0), Some(false));
    assert_eq!(titles(&st).len(), 2, "nothing stays filtered once the box is gone");
}

#[test]
fn the_back_arrow_in_the_box_clears_it_too() {
    let (db, mut st) = state_with_library();
    st.open_inline_search(String::new(), "Search library...");
    st.on_inline_search_changed("solo".into());
    st.handle_tap(20.0 * st.density, st.top_ins + 27.0 * st.density, 0, &db);
    assert!(!st.search_active);
    assert_eq!(titles(&st).len(), 2);
}

#[test]
fn pressing_search_hides_only_the_keyboard() {
    let (_db, mut st) = state_with_library();
    st.open_inline_search(String::new(), "Search library...");
    st.on_inline_search_submit("solo".into());
    assert!(st.search_active);
    assert_eq!(last_box(&st), Some((true, "solo".into(), false)));
}

#[test]
fn the_box_comes_back_with_the_search() {
    let (db, mut st) = state_with_library();
    st.open_inline_search(String::new(), "Search library...");
    st.on_inline_search_changed("solo".into());
    let m = st.visible_library()[0].clone();
    st.open_manga_detail(m, &db);
    assert_eq!(last_box(&st).map(|b| b.0), Some(false), "hidden on the manga's page");
    st.cmds.clear();
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert_eq!(last_box(&st), Some((true, "solo".into(), false)));
    assert_eq!(titles(&st), vec!["Solo Leveling"]);
}

#[test]
fn switching_tabs_and_back_keeps_the_box_with_its_search() {
    let (db, mut st) = state_with_library();
    st.open_inline_search(String::new(), "Search library...");
    st.on_inline_search_changed("solo".into());
    st.switch_main_tab(MainTab::History, &db);
    assert!(!st.search_active);
    st.switch_main_tab(MainTab::Library, &db);
    assert_eq!(last_box(&st), Some((true, "solo".into(), false)));
}

#[test]
fn browse_magnifier_opens_search_all_sources() {
    let (db, mut st) = state_with_library();
    st.switch_main_tab(MainTab::Browse, &db);
    st.browse_subtab = BrowseSubTab::Sources;
    let d = st.density;
    st.handle_tap(st.width - 112.0 * d, st.top_ins + 27.0 * d, 0, &db);
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!(last_box(&st), Some((true, String::new(), true)), "empty box, keyboard up");
    assert!(st.source_query.is_empty(), "the sources list is not filtered");
}

#[test]
fn search_all_sources_keeps_its_box() {
    let (db, mut st) = state_with_library();
    st.switch_main_tab(MainTab::Browse, &db);
    st.start_global_search("solo".into());
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!(last_box(&st), Some((true, "solo".into(), false)));
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse), "back leaves the page");
    assert_eq!(last_box(&st).map(|b| b.0), Some(false));
}

#[test]
fn closing_a_source_search_goes_back_to_popular() {
    let (db, mut st) = state_with_library();
    st.open_source(st.sources[0].clone());
    st.open_inline_search(String::new(), "Search source...");
    st.on_inline_search_submit("solo".into());
    assert_eq!(st.browse_feed, BrowseFeed::Search);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::SourceBrowse, "first back closes the search, not the source");
    assert_eq!(st.browse_feed, BrowseFeed::Popular);
    assert!(!st.search_active);
}
