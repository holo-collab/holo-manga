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
