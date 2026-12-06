//! A library update keeps the reason each title failed, and Updates links to them.

use super::*;

fn library_with(db: &MangaDb, n: usize) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    for i in 0..n {
        db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Manga {i}"), in_library: true, ..Default::default() })
            .unwrap();
    }
    st.load_from_db(db);
    st.sources = vec![SourceInfo { id: 5, name: "Five".into(), lang: "en".into(), ..Default::default() }];
    st
}

fn run_update(st: &mut AppState, db: &MangaDb, fails: &[(usize, &str)], n: usize) {
    st.queue_library_sync();
    for i in 0..n {
        let err = fails.iter().find(|f| f.0 == i).map(|f| f.1.to_string());
        let chapters = if err.is_some() { vec![] } else { vec![ChapterItem { url: format!("/m/{i}/1"), name: "1".into(), ..Default::default() }] };
        st.on_chapters_loaded(5, &format!("/m/{i}"), chapters, err, 1, db);
    }
}

#[test]
fn failures_keep_their_reason() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 3);
    run_update(&mut st, &db, &[(0, "HTTP error 403"), (2, "HTTP error 403")], 3);
    assert!(st.lib_sync.is_none());
    let groups = st.update_error_groups();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].0, "HTTP error 403");
    let mut titles: Vec<String> = groups[0].1.iter().map(|e| e.title.clone()).collect();
    titles.sort();
    assert_eq!(titles, vec!["Manga 0", "Manga 2"]);
    assert_eq!(groups[0].1[0].source, "Five (EN)");
}

#[test]
fn updates_screen_links_to_the_errors() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 2);
    run_update(&mut st, &db, &[(1, "timeout")], 2);
    st.switch_main_tab(MainTab::Updates, &db);
    let d = st.density;
    let cell = st.updates_cells(0.0).into_iter().find(|c| c.row == UpdatesRow::Errors).expect("a line says some failed");
    st.handle_tap(st.width * 0.5, st.page_top() + cell.y + cell.h * 0.5 - st.scroll_y, 0, &db);
    assert_eq!(st.screen, Screen::UpdateErrors);
    // A title in the list opens its page.
    let y = st.header_bottom() + st.update_error_rows()[1].0 + 10.0 * d;
    st.handle_tap(st.width * 0.5, y, 0, &db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().map(|m| m.title.as_str()), Some("Manga 1"));
}

#[test]
fn a_new_update_starts_with_no_errors() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 2);
    run_update(&mut st, &db, &[(1, "timeout")], 2);
    assert_eq!(st.update_errors.len(), 1);
    run_update(&mut st, &db, &[], 2);
    assert!(st.update_errors.is_empty());
    st.switch_main_tab(MainTab::Updates, &db);
    assert_eq!(st.updates_banner_h(), 0.0);
}

#[test]
fn the_summary_says_where_to_look() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 2);
    run_update(&mut st, &db, &[(1, "timeout")], 2);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::LibraryUpdateDone { failed: 1, .. })));
}
