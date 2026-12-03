//! An empty side (Anime with no shows) offers to switch to the side that has titles.

use super::*;

fn state() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for t in ["A", "B"] {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/{t}"), title: t.into(), ..Default::default() }).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.set_media_kind(MediaKind::Anime, &db);
    st.switch_main_tab(MainTab::Library, &db);
    (db, st)
}

#[test]
fn an_empty_side_offers_the_other() {
    let (db, mut st) = state();
    assert!(st.library.is_empty());
    assert_eq!(st.other_side_label().as_deref(), Some("Switch to Manga · 2 titles"));
    let r = st.empty_library_buttons()[1];
    st.on_touch(0, r.x + r.w * 0.5, r.y + r.h * 0.5, 1000, &db);
    st.on_touch(2, r.x + r.w * 0.5, r.y + r.h * 0.5, 1030, &db);
    assert_eq!(st.kind(), 0);
    assert_eq!(st.library.len(), 2);
}

#[test]
fn with_nothing_anywhere_the_second_button_restores() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.switch_main_tab(MainTab::Library, &db);
    assert_eq!(st.other_side_label(), None);
    let r = st.empty_library_buttons()[1];
    st.on_touch(0, r.x + r.w * 0.5, r.y + r.h * 0.5, 1000, &db);
    st.on_touch(2, r.x + r.w * 0.5, r.y + r.h * 0.5, 1030, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickBackupToRestore { .. })));
}
