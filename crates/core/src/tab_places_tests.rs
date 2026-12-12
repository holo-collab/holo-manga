//! Every main tab keeps its own place: the pages open in it, their scroll, the picked rows
//! and the loaded results. Leaving a tab and coming back lands on exactly that page without
//! asking the network again; a second press on the tab you are on goes to its first page.

use super::*;

fn state(desktop: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = desktop;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.width = if desktop { 1280.0 } else { 360.0 };
    st.window_width = st.width;
    st.height = 800.0;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://example.org".into(), ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/lib".into(), title: "Frieren".into(), in_library: true, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &chapter_list(30), 100).unwrap();
    st.load_from_db(&db);
    st.settings.setup_done = true;
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

fn chapter_list(n: i64) -> Vec<ChapterItem> {
    (1..=n).rev().map(|i| ChapterItem { url: format!("/c{i}"), name: format!("Chapter {i}"), chapter_number: i as f32, ..Default::default() }).collect()
}

fn items(n: usize) -> Vec<MangaItem> {
    (0..n).map(|i| MangaItem { source_id: 5, url: format!("/b{i}"), title: format!("Title {i}"), ..Default::default() }).collect()
}

fn asked(st: &AppState) -> bool {
    st.cmds.iter().any(|c| {
        matches!(c, AppCmd::FetchMangaDetails { .. } | AppCmd::FetchChapters { .. } | AppCmd::FetchSourceFeed { .. } | AppCmd::FetchGlobalSearch { .. } | AppCmd::FetchRepoIndex { .. } | AppCmd::CheckExtensions)
    })
}

/// Browse, the site, a title from its list with its chapters loaded, each page scrolled.
fn browse_site_title() -> (MangaDb, AppState) {
    let (db, mut st) = state(false);
    st.switch_main_tab(MainTab::Browse, &db);
    let src = st.sources[0].clone();
    st.open_source(src);
    st.on_source_feed_loaded(5, 1, items(40), true, None, &db);
    st.scroll_y = 420.0;
    st.max_scroll = 5000.0;
    let m = st.browse_items[3].clone();
    st.open_manga_detail(m, &db);
    let saved = st.detail_manga.clone().unwrap();
    db.sync_chapters(saved.id, &chapter_list(30), 1).unwrap();
    st.on_chapters_loaded(5, &saved.url, chapter_list(30), None, 5, &db);
    st.detail_loading = false;
    st.scroll_y = 260.0;
    st.max_scroll = 3000.0;
    st.chapter_selection = Some(ChapterSelection { ids: [st.detail_chapters[1].id, st.detail_chapters[2].id].into_iter().collect(), anchor: None, keep: true });
    st.cmds.clear();
    (db, st)
}

#[test]
fn browse_site_title_comes_back_whole_after_a_visit_to_another_tab() {
    for desktop in [false, true] {
        let (db, mut st) = browse_site_title();
        st.desktop = desktop;
        let title = st.detail_manga.clone().unwrap().url;
        let picked = st.chapter_selection.clone();
        st.chapter_selection = None;
        st.switch_main_tab(MainTab::Updates, &db);
        assert_eq!(st.screen, Screen::Main(MainTab::Updates));
        st.cmds.clear();
        st.switch_main_tab(MainTab::Browse, &db);
        assert_eq!(st.screen, Screen::MangaDetail, "desktop {desktop}");
        assert_eq!(st.detail_manga.as_ref().unwrap().url, title);
        assert_eq!(st.scroll_y, 260.0);
        assert_eq!(st.detail_chapters.len(), 30);
        assert!(!asked(&st), "{:?}", st.cmds);
        let _ = picked;
        // Back: the site's list as it was left.
        st.handle_back(&db);
        assert_eq!(st.screen, Screen::SourceBrowse);
        assert_eq!(st.scroll_y, 420.0);
        assert_eq!(st.browse_items.len(), 40);
        assert!(st.browse_has_next);
        assert!(!asked(&st), "{:?}", st.cmds);
        // Back again: Browse's first page.
        st.handle_back(&db);
        assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    }
}

#[test]
fn the_picked_chapters_are_still_picked_when_the_tab_returns() {
    let (db, mut st) = browse_site_title();
    let picked = st.chapter_selection.clone().unwrap();
    st.switch_main_tab(MainTab::Library, &db);
    let m = st.library[0].clone();
    st.open_manga_detail(m, &db);
    assert!(st.chapter_selection.is_none(), "another tab's title has none picked");
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.chapter_selection, Some(picked));
}

#[test]
fn pressing_the_tab_you_are_on_goes_to_its_first_page_at_the_top() {
    let (db, mut st) = browse_site_title();
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    assert_eq!(st.scroll_y, 0.0);
    assert!(st.back_stack.is_empty());
    // And the place is gone: away and back shows the first page.
    st.switch_main_tab(MainTab::Library, &db);
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
}

#[test]
fn a_library_title_keeps_its_place_and_does_not_leak_into_other_tabs() {
    let (db, mut st) = state(false);
    st.switch_main_tab(MainTab::Library, &db);
    let m = st.library[0].clone();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.scroll_y = 310.0;
    st.max_scroll = 2000.0;
    let title = st.detail_manga.clone().unwrap().url;
    st.switch_main_tab(MainTab::Updates, &db);
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse), "Browse has nothing open");
    st.cmds.clear();
    st.switch_main_tab(MainTab::Library, &db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().url, title);
    assert_eq!(st.scroll_y, 310.0);
    assert!(!asked(&st));
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

#[test]
fn a_settings_page_keeps_its_place() {
    let (db, mut st) = state(false);
    st.switch_main_tab(MainTab::More, &db);
    st.push_screen(Screen::SettingsSub(SettingsSection::Reader));
    st.scroll_y = 150.0;
    st.max_scroll = 900.0;
    st.switch_main_tab(MainTab::History, &db);
    st.switch_main_tab(MainTab::More, &db);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Reader));
    assert_eq!(st.scroll_y, 150.0);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::More));
}

#[test]
fn the_extensions_page_of_browse_is_where_browse_comes_back() {
    let (db, mut st) = state(false);
    st.switch_main_tab(MainTab::Browse, &db);
    st.open_extensions_tab();
    st.repo_extensions = vec![RepoExtension { name: "A".into(), pkg: "a".into(), lang: "en".into(), code: 1, ..Default::default() }];
    st.scroll_y = 90.0;
    st.max_scroll = 500.0;
    st.switch_main_tab(MainTab::Library, &db);
    st.cmds.clear();
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.browse_subtab, BrowseSubTab::Extensions);
    assert_eq!(st.scroll_y, 90.0);
    assert!(!asked(&st), "{:?}", st.cmds);
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.browse_subtab, BrowseSubTab::Sources);
}

#[test]
fn nothing_switches_while_a_sheet_an_alert_the_reader_or_the_player_is_open() {
    let (db, mut st) = browse_site_title();
    st.switch_main_tab(MainTab::Browse, &db); // first page
    let (db2, mut st2) = browse_site_title();
    let _ = db;
    // A sheet.
    st2.lib_sheet_open = true;
    st2.switch_main_tab(MainTab::Updates, &db2);
    assert_ne!(st2.screen, Screen::Main(MainTab::Updates));
    st2.lib_sheet_open = false;
    // An alert.
    st2.history_dialog = Some(ui_history::HistoryDialog { count: 1, title: "t".into(), text: "x".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
    st2.switch_main_tab(MainTab::Updates, &db2);
    assert_ne!(st2.screen, Screen::Main(MainTab::Updates));
    st2.history_dialog = None;
    // The reader and the player are screens of their own.
    for s in [Screen::Reader, Screen::Player] {
        let keep = st2.screen.clone();
        st2.screen = s;
        st2.switch_main_tab(MainTab::Updates, &db2);
        assert!(matches!(st2.screen, Screen::Reader | Screen::Player));
        st2.screen = keep;
    }
    let _ = st;
}

#[test]
fn what_a_hidden_tab_keeps_is_bounded() {
    let (db, mut st) = state(false);
    st.switch_main_tab(MainTab::Browse, &db);
    let src = st.sources[0].clone();
    st.open_source(src);
    st.on_source_feed_loaded(5, 1, items(2000), true, None, &db);
    st.browse_page = 40;
    for _ in 0..40 {
        st.push_screen(Screen::GlobalSearch);
        st.push_screen(Screen::SourceBrowse);
    }
    st.switch_main_tab(MainTab::Library, &db);
    st.switch_main_tab(MainTab::Browse, &db);
    assert!(st.browse_items.len() <= 600, "{}", st.browse_items.len());
    assert_eq!(st.browse_items.len() as i32, st.browse_page * 50, "whole pages: the next one follows");
    assert!(st.browse_has_next);
    assert!(st.back_stack.len() <= 16, "{}", st.back_stack.len());
    assert_eq!(st.back_stack[0].0, Screen::Main(MainTab::Browse), "the first page stays at the bottom");
}

#[test]
fn every_main_tab_keeps_a_title_opened_in_it() {
    for tab in [MainTab::Library, MainTab::Updates, MainTab::History] {
        let (db, mut st) = state(true);
        st.switch_main_tab(tab, &db);
        let m = st.library[0].clone();
        st.open_manga_detail(m, &db);
        st.detail_loading = false;
        st.scroll_y = 77.0;
        st.max_scroll = 800.0;
        st.switch_main_tab(MainTab::More, &db);
        st.switch_main_tab(tab, &db);
        assert_eq!(st.screen, Screen::MangaDetail, "{tab:?}");
        assert_eq!(st.scroll_y, 77.0);
    }
}

/// Opens `pages` from the More tab, leaves with the Back key, shows another tab and returns.
fn left_after_back(desktop: bool, pages: &[Screen], backs: usize) -> (MangaDb, AppState) {
    let (db, mut st) = state(desktop);
    st.switch_main_tab(MainTab::More, &db);
    for p in pages {
        st.push_screen(p.clone());
    }
    for _ in 0..backs {
        st.handle_back(&db);
    }
    (db, st)
}

#[test]
fn more_comes_back_on_the_settings_list_when_left_there_by_the_back_key() {
    let (db, mut st) = left_after_back(false, &[Screen::Settings, Screen::SettingsSub(SettingsSection::Reader)], 1);
    assert_eq!(st.screen, Screen::Settings);
    st.switch_main_tab(MainTab::History, &db);
    st.switch_main_tab(MainTab::More, &db);
    assert_eq!(st.screen, Screen::Settings);
}

#[test]
fn more_comes_back_on_its_top_page_when_left_there_by_the_back_key() {
    let (db, mut st) = left_after_back(false, &[Screen::Settings, Screen::SettingsSub(SettingsSection::Reader)], 2);
    assert_eq!(st.screen, Screen::Main(MainTab::More));
    st.switch_main_tab(MainTab::History, &db);
    st.switch_main_tab(MainTab::More, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::More));
}

/// More's pages (Settings and the rest) are the same on both sides, so the tab keeps one place
/// whichever of Manga or Anime was showing when it was left or entered.
#[test]
fn more_keeps_one_place_whichever_side_is_showing() {
    let (db, mut st) = state(false);
    // Left on the Settings list while Manga shows; Anime is chosen elsewhere; More is pressed.
    st.switch_main_tab(MainTab::More, &db);
    st.push_screen(Screen::Settings);
    st.switch_main_tab(MainTab::Library, &db);
    st.set_media_kind(MediaKind::Anime, &db);
    st.switch_main_tab(MainTab::More, &db);
    assert_eq!(st.screen, Screen::Settings, "left on the list, comes back on the list");
    // Left on its top page: it comes back on its top page, also after the side changed back.
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::More));
    st.switch_main_tab(MainTab::Library, &db);
    st.set_media_kind(MediaKind::Manga, &db);
    st.switch_main_tab(MainTab::More, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::More), "left on the top page, comes back on the top page");
    assert!(st.tab_stash.iter().all(|((t, _), _)| *t != MainTab::More), "nothing stale is left behind");
}

#[test]
fn a_title_kept_in_a_hidden_tab_shows_what_was_read_meanwhile() {
    let (db, mut st) = browse_site_title();
    let m = st.detail_manga.clone().unwrap();
    let (first, second) = (st.detail_chapters[0].clone(), st.detail_chapters[1].clone());
    // The person goes to another tab, reads a chapter to its end and a second one part way
    // (the same title, opened from there), and then presses Browse again.
    st.switch_main_tab(MainTab::Library, &db);
    db.update_chapter_progress(first.id, m.id, 9, 10, true, 5_000, true).unwrap();
    db.update_chapter_progress(second.id, m.id, 4, 10, false, 5_000, true).unwrap();
    st.switch_main_tab(MainTab::Browse, &db);
    assert_eq!(st.screen, Screen::MangaDetail, "the page that was open comes back");
    let a = st.detail_chapters.iter().find(|c| c.id == first.id).unwrap();
    let b = st.detail_chapters.iter().find(|c| c.id == second.id).unwrap();
    assert!(a.read, "the chapter read meanwhile is marked read");
    assert_eq!(b.last_page_read, 4, "the other keeps its page");
    assert!(!asked(&st), "nothing is asked of the network for it");
}

#[test]
fn opening_detail_after_library_search_from_browse_keeps_library_tab_active() {
    let (db, mut st) = browse_site_title();
    assert_eq!(st.home_tab(), MainTab::Browse);
    // From a title opened in Browse, start "Search my library" on a tag, then open a library title.
    st.run_title_search(TitleAct::SearchLibrary, "Frieren".into(), &db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    let lib_manga = st.library.first().cloned().unwrap();
    st.open_manga_detail(lib_manga, &db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.home_tab(), MainTab::Library);
    assert_eq!(st.bar_tab(), Some(MainTab::Library));
}

#[test]
fn locking_private_title_opened_from_browse_clears_back_stack_for_library() {
    let (db, mut st) = state(false);
    st.switch_main_tab(MainTab::Browse, &db);
    let src = st.sources[0].clone();
    st.open_source(src);
    let priv_m = db
        .upsert_manga(&MangaItem { source_id: 5, url: "/secret".into(), title: "Secret".into(), in_library: true, is_private: true, ..Default::default() })
        .unwrap();
    db.set_manga_private(priv_m.id, true, true).unwrap();
    st.private_unlocked = true;
    st.open_manga_detail(priv_m, &db);
    assert_eq!(st.home_tab(), MainTab::Browse);

    st.lock_private_library(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert!(st.back_stack.is_empty());

    let lib_manga = st.library.first().cloned().unwrap();
    st.open_manga_detail(lib_manga, &db);
    assert_eq!(st.home_tab(), MainTab::Library);
    assert_eq!(st.bar_tab(), Some(MainTab::Library));
}
