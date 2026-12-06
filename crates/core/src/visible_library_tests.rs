//! The visible library is worked out once and reused until something it depends on changes.

use super::*;
use std::sync::Arc;

fn item(id: i64, title: &str) -> MangaItem {
    MangaItem { id, source_id: 1, url: format!("/{id}"), title: title.into(), in_library: true, ..Default::default() }
}

fn state() -> AppState {
    let mut st = AppState::new(3.0);
    st.library = vec![item(1, "Bravo"), item(2, "Alpha"), item(3, "Charlie")];
    st
}

fn titles(st: &AppState) -> Vec<String> {
    st.visible_library().iter().map(|m| m.title.clone()).collect()
}

#[test]
fn the_visible_library_is_not_rebuilt_when_nothing_changed() {
    let st = state();
    let a = st.visible_library_shared();
    let built = st.library_rebuilds();
    let b = st.visible_library_shared();
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(st.visible_library_count(), 3);
    assert_eq!(st.library_rebuilds(), built);
    assert_eq!(built, 1);
}

#[test]
fn changing_the_search_updates_the_visible_library() {
    let mut st = state();
    assert_eq!(titles(&st).len(), 3);
    st.library_query = "alp".into();
    assert_eq!(titles(&st), vec!["Alpha"]);
    st.library_query.clear();
    assert_eq!(titles(&st).len(), 3);
}

#[test]
fn changing_the_category_updates_the_visible_library() {
    let mut st = state();
    let mut lib = st.library.clone();
    lib[0].category_id = 7;
    st.library = lib;
    assert_eq!(titles(&st).len(), 3);
    st.active_category = Some(7);
    assert_eq!(titles(&st), vec!["Bravo"]);
    st.active_category = None;
    assert_eq!(titles(&st).len(), 3);
}

#[test]
fn changing_the_sort_updates_the_visible_library() {
    let mut st = state();
    st.settings.library_sort = LibrarySort::Alphabetical;
    st.settings.library_sort_asc = true;
    assert_eq!(titles(&st), vec!["Alpha", "Bravo", "Charlie"]);
    st.settings.library_sort_asc = false;
    assert_eq!(titles(&st), vec!["Charlie", "Bravo", "Alpha"]);
}

#[test]
fn changing_a_filter_updates_the_visible_library() {
    let mut st = state();
    let mut lib = st.library.clone();
    lib[1].unread_count = 4;
    st.library = lib;
    assert_eq!(titles(&st).len(), 3);
    st.library_filter.unread_only = true;
    assert_eq!(titles(&st), vec!["Alpha"]);
    st.library_filter.unread_only = false;
    st.settings.downloaded_only = true;
    assert!(titles(&st).is_empty());
    st.downloaded_manga_ids.insert(3);
    assert_eq!(titles(&st), vec!["Charlie"]);
}

#[test]
fn adding_a_title_updates_the_visible_library() {
    let mut st = state();
    assert_eq!(st.visible_library_count(), 3);
    st.library.push(item(4, "Delta"));
    assert_eq!(st.visible_library_count(), 4);
    let mut lib = st.library.clone();
    lib[0].title = "Zulu".into();
    st.library = lib;
    assert_eq!(titles(&st).last().unwrap(), "Zulu");
    st.library = vec![item(9, "Only")];
    assert_eq!(titles(&st), vec!["Only"]);
}

#[test]
fn switching_manga_and_anime_updates_the_visible_library() {
    let db = MangaDb::open_in_memory().unwrap();
    for (t, kind) in [("Manga One", 0), ("Anime One", 1)] {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/{t}"), title: t.into(), kind, ..Default::default() }).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    assert_eq!(titles(&st), vec!["Manga One"]);
    st.set_media_kind(MediaKind::Anime, &db);
    assert_eq!(titles(&st), vec!["Anime One"]);
}

#[test]
fn the_private_list_follows_its_query_and_lock() {
    let mut st = AppState::new(3.0);
    st.private_library = vec![item(1, "Secret"), item(2, "Hidden")];
    st.private_vault_exists = true;
    st.private_chip = true;
    assert!(st.visible_library().is_empty(), "locked: nothing");
    st.private_unlocked = true;
    assert_eq!(st.visible_library().len(), 2);
    st.library_query = "sec".into();
    assert_eq!(st.visible_library().len(), 1);
    st.private_unlocked = false;
    assert!(st.visible_library().is_empty());
}

#[test]
fn adding_a_title_to_the_database_shows_after_a_reload() {
    let db = MangaDb::open_in_memory().unwrap();
    let add = |t: &str| {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/{t}"), title: t.into(), ..Default::default() }).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
    };
    add("First");
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    assert_eq!(titles(&st), vec!["First"]);
    add("Second");
    st.reload_library(&db);
    assert_eq!(titles(&st), vec!["First", "Second"]);
}
