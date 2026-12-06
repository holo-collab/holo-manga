//! Every page that is not one of the five main tabs has a visible Back button on a computer,
//! in the wide Modern window, the narrow Modern window and Classic, and a click on it goes back.

use super::*;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

/// A computer's window `w` dp wide in `look`.
fn app(w: f32, look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.height = 800.0;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://example.org".into(), ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/a".into(), title: "Frieren".into(), in_library: true, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/a/1".into(), name: "Chapter 1".into(), chapter_number: 1.0, ..Default::default() }], 100).unwrap();
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.set_window_width(w);
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

const LAYOUTS: [(&str, f32, Look); 4] = [
    ("wide Modern", 1280.0, Look::Modern),
    ("narrow Modern", 700.0, Look::Modern),
    ("wide Classic", 1280.0, Look::Classic),
    ("narrow Classic", 700.0, Look::Classic),
];

/// Every page that is opened from somewhere (not a main tab, not the reader, the player or
/// the first-start guide).
fn opened_pages() -> Vec<(&'static str, Screen)> {
    let mut v = vec![
        ("private library", Screen::PrivateLibrary),
        ("a source", Screen::SourceBrowse),
        ("global search", Screen::GlobalSearch),
        ("a title", Screen::MangaDetail),
        ("repositories", Screen::Extensions),
        ("categories", Screen::Categories),
        ("migrate: a source", Screen::MigrateSource),
        ("migrate: search", Screen::MigrateSearch),
        ("migrate: list", Screen::MigrateList),
        ("settings", Screen::Settings),
        ("update errors", Screen::UpdateErrors),
        ("source filters", Screen::SourceFilters),
        ("languages", Screen::Languages),
        ("bulk migrate", Screen::BulkMigrate),
        ("downloads", Screen::Downloads),
        ("translations", Screen::Translations),
        ("translation log", Screen::TranslationLog),
        ("translate models", Screen::TranslateModels),
        ("translate languages", Screen::TranslateLanguages),
    ];
    for sec in [
        SettingsSection::Appearance,
        SettingsSection::Library,
        SettingsSection::Reader,
        SettingsSection::Player,
        SettingsSection::Browse,
        SettingsSection::DataStorage,
        SettingsSection::Translation,
        SettingsSection::AiService,
        SettingsSection::About,
    ] {
        v.push(("a settings page", Screen::SettingsSub(sec)));
    }
    v
}

fn open(st: &mut AppState, screen: Screen) {
    st.screen = screen;
    st.back_stack = vec![(Screen::Main(MainTab::Library), 0.0)];
    st.scroll_y = 0.0;
    if st.screen == Screen::MangaDetail {
        st.detail_manga = st.library.first().cloned();
    }
}

#[test]
fn every_opened_page_has_a_back_button_that_goes_back() {
    for (look_name, w, look) in LAYOUTS {
        for (name, screen) in opened_pages() {
            let (db, mut st) = app(w, look);
            open(&mut st, screen.clone());
            // Modern's two-column page on a computer is a tab's page: no Back on it (Esc leaves).
            if st.more_two_col() && matches!(screen, Screen::SettingsSub(s) if AppState::in_more_list(s)) {
                assert!(st.back_rect().is_none(), "{name} in {look_name}: the two-column page has no Back");
                continue;
            }
            let b = st.back_rect().unwrap_or_else(|| panic!("{name} has no Back in {look_name}"));
            assert!(b.w > 0.0 && b.h > 0.0, "{name} in {look_name}: empty Back");
            let fx = st.frame_shift();
            tap(&mut st, &db, fx + b.x + b.w * 0.5, b.y + b.h * 0.5);
            assert_eq!(st.screen, Screen::Main(MainTab::Library), "a click on Back goes back from {name} in {look_name}");
        }
    }
}

#[test]
fn the_extensions_page_has_a_back_button_that_returns_to_the_sources() {
    for (look_name, w, look) in LAYOUTS {
        let (db, mut st) = app(w, look);
        st.screen = Screen::Main(MainTab::Browse);
        st.open_extensions_tab();
        assert!(st.ext_has_back(), "the Extensions page has Back in {look_name}");
        let b = st.back_rect().unwrap_or_else(|| panic!("no Back on Extensions in {look_name}"));
        let fx = st.frame_shift();
        tap(&mut st, &db, fx + b.x + b.w * 0.5, b.y + b.h * 0.5);
        assert_eq!(st.browse_subtab, BrowseSubTab::Sources, "Back leaves the Extensions page in {look_name}");
        assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    }
}

#[test]
fn the_five_main_tabs_have_no_back_button() {
    for (look_name, w, look) in LAYOUTS {
        for tab in MainTab::ALL {
            let (_db, mut st) = app(w, look);
            st.screen = Screen::Main(tab);
            assert!(st.back_rect().is_none(), "{tab:?} has no Back in {look_name}");
        }
    }
}

// ---- locking the private library leaves no way back to a private title ----

fn private_title_state() -> (MangaDb, AppState, MangaItem, MangaItem) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.settings.setup_done = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://example.org".into(), ..Default::default() }];
    let p = db.upsert_manga(&MangaItem { source_id: 5, url: "/p".into(), title: "Secret".into(), in_library: true, ..Default::default() }).unwrap();
    db.set_manga_private(p.id, true, true).unwrap();
    let p = db.get_manga_by_id(p.id).unwrap().unwrap();
    assert!(p.is_private);
    let q = db.upsert_manga(&MangaItem { source_id: 5, url: "/q".into(), title: "Public".into(), ..Default::default() }).unwrap();
    st.load_from_db(&db);
    st.set_window_width(1280.0);
    st.height = 800.0;
    st.fit_frame();
    st.private_unlocked = true;
    (db, st, p, q)
}

fn private_title_shown(st: &AppState) -> bool {
    st.screen == Screen::MangaDetail && st.detail_manga.as_ref().is_some_and(|m| m.is_private)
}

#[test]
fn private_title_does_not_come_back_through_back_after_lock() {
    let (db, mut st, p, q) = private_title_state();
    st.screen = Screen::MangaDetail;
    st.back_stack = vec![(Screen::Main(MainTab::Library), 0.0)];
    st.detail_manga = Some(p);
    // A tag, "Search all sources", then a result is opened.
    st.start_global_search("Romance".into());
    st.open_manga_detail(q, &db);
    st.lock_private_library(&db);
    st.handle_back(&db);
    st.handle_back(&db);
    assert!(!private_title_shown(&st), "a private title is shown after the lock");
    assert!(st.detail_return.iter().all(|(_, m)| !m.is_private), "a private title is still remembered");
}

#[test]
fn locking_keeps_the_other_titles_places_right_in_the_back_list() {
    let (db, mut st, p, q) = private_title_state();
    let b = db.upsert_manga(&MangaItem { source_id: 5, url: "/b".into(), title: "Earlier".into(), ..Default::default() }).unwrap();
    let c = db.upsert_manga(&MangaItem { source_id: 5, url: "/c".into(), title: "Latest".into(), ..Default::default() }).unwrap();
    let _ = q;
    // Library > Secret (private) > search > Earlier > search > Latest.
    st.screen = Screen::MangaDetail;
    st.back_stack = vec![(Screen::Main(MainTab::Library), 0.0)];
    st.detail_manga = Some(p);
    st.start_global_search("One".into());
    st.open_manga_detail(b.clone(), &db);
    st.start_global_search("Two".into());
    st.open_manga_detail(c, &db);
    assert_eq!(st.detail_return.len(), 2);
    st.lock_private_library(&db);
    // Back to the second search, back to Earlier's page.
    st.handle_back(&db);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().map(|m| m.title.clone()), Some("Earlier".to_string()), "wrong title after the places shifted");
    // Back, back: the private title's page is gone; the library tab is next.
    st.handle_back(&db);
    st.handle_back(&db);
    assert!(!private_title_shown(&st), "a private title is shown after the lock");
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

#[test]
fn locking_closes_the_open_search_menu_of_a_private_title() {
    let (db, mut st, p, _q) = private_title_state();
    st.screen = Screen::MangaDetail;
    st.back_stack = vec![(Screen::Main(MainTab::Library), 0.0)];
    st.detail_manga = Some(p);
    st.title_search = Some(TitleSearch { words: "Secret author".into(), author: true, anchor: Rect::default() });
    st.lock_private_library(&db);
    assert!(st.title_search.is_none());
    assert!(st.title_menu.is_none());
}
