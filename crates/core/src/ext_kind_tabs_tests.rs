//! The Extensions page has the Manga | Anime tabs inside it (first row, kept while searching), so the
//! side is switched right there and the typed text stays; the two sides stay separate lists.

use super::*;

fn ext(name: &str, kind: i32) -> RepoExtension {
    RepoExtension {
        name: name.into(),
        pkg: format!("eu.kanade.tachiyomi.{}.{}", if kind == 1 { "animeextension.en" } else { "extension.en" }, name.to_lowercase()),
        lang: "en".into(),
        kind,
        code: 1,
        version: "1.4.1".into(),
        repo_base_url: "https://repo.example".into(),
        ..Default::default()
    }
}

fn state() -> (AppState, MangaDb) {
    let mut st = AppState::new(1.0);
    st.width = 400.0;
    st.height = 800.0;
    st.browse_subtab = BrowseSubTab::Extensions;
    st.screen = Screen::Main(MainTab::Browse);
    st.repos = vec![ExtensionRepo { url: "https://repo.example/index.min.json".into(), ..Default::default() }];
    st.repo_extensions = vec![ext("MangaPahe", 0), ext("Pillow", 0), ext("AnimePahe", 1), ext("AnimeGG", 1), ext("Paheless", 1)];
    st.ext_lang_filter = "ALL".into();
    (st, MangaDb::open_in_memory().unwrap())
}

fn names(st: &AppState) -> Vec<String> {
    st.filtered_repo_extensions().into_iter().map(|e| e.name).collect()
}

fn tab_rect(st: &AppState) -> Rect {
    let (y, h) = st.ext_top_rows().into_iter().find(|(_, _, r)| *r == ExtRow::KindTabs).map(|(y, h, _)| (y, h)).expect("the tabs are the page's row");
    Rect::new(st.content_left() + 16.0 * st.density, st.page_top() + y - st.scroll_y, st.content_width() - 32.0 * st.density, h)
}

fn tap_tab(st: &mut AppState, db: &MangaDb, anime: bool) {
    let r = tab_rect(st);
    let x = r.x + r.w * if anime { 0.75 } else { 0.25 };
    st.handle_tap(x, r.y + r.h * 0.5, 0, db);
}

#[test]
fn the_tabs_are_the_pages_first_row() {
    let (st, _db) = state();
    assert_eq!(st.ext_top_rows().first().map(|r| r.2), Some(ExtRow::KindTabs));
}

#[test]
fn switching_the_tab_changes_the_list_and_keeps_what_was_typed() {
    let (mut st, db) = state();
    st.open_inline_search(String::new(), "Search extensions...");
    st.on_inline_search_changed("pahe".into());
    assert_eq!(names(&st), vec!["MangaPahe"], "the Manga side: one match");
    tap_tab(&mut st, &db, true);
    assert_eq!(st.media_kind(), MediaKind::Anime);
    assert_eq!(st.ext_query, "pahe", "the typed text is kept");
    assert!(st.search_active);
    let got = names(&st);
    assert!(got.contains(&"AnimePahe".to_string()) && got.contains(&"Paheless".to_string()) && !got.contains(&"MangaPahe".to_string()), "{got:?}");
    tap_tab(&mut st, &db, false);
    assert_eq!(names(&st), vec!["MangaPahe"], "and back: still the same text, the other list");
}

#[test]
fn the_two_sides_stay_separate_lists_with_their_own_counts() {
    let (mut st, db) = state();
    assert_eq!(names(&st).len(), 2);
    tap_tab(&mut st, &db, true);
    assert_eq!(names(&st).len(), 3);
    assert!(names(&st).iter().all(|n| !n.starts_with("Manga") && n != "Pillow"), "no mixing");
}

#[test]
fn the_apps_main_switch_follows_the_tab_and_the_tab_follows_the_main_switch() {
    let (mut st, db) = state();
    tap_tab(&mut st, &db, true);
    assert_eq!(st.kind(), 1, "the main Manga | Anime setting is the tab's");
    st.set_media_kind(MediaKind::Manga, &db);
    assert_eq!(names(&st), vec!["MangaPahe", "Pillow"], "the tab shows the main switch's side");
}

#[test]
fn leaving_the_extensions_page_still_clears_a_search_typed_for_the_other_side() {
    let (mut st, db) = state();
    st.ext_query = "pahe".into();
    st.browse_subtab = BrowseSubTab::Sources;
    st.set_media_kind(MediaKind::Anime, &db);
    assert!(st.ext_query.is_empty());
}

#[test]
fn repositories_hide_the_extensions_search_and_back_restores_it() {
    for desktop in [false, true] {
        for look in [Look::Classic, Look::Modern] {
            let (mut st, db) = state();
            st.desktop = desktop;
            st.settings.look = look;
            st.open_inline_search(String::new(), "Search extensions...");
            st.on_inline_search_changed("pahe".into());
            st.cmds.clear();

            st.open_extension_repos();

            assert_eq!(st.screen, Screen::Extensions);
            assert_eq!(st.ext_query, "pahe");
            assert_eq!(st.screen_search(), None);
            assert!(!st.search_active);
            assert!(!st.search_whole() && !st.search_morphing());
            assert!(st.search_wait.is_none());
            assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ShowInlineSearch { show: false, .. })));
            assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. })));

            st.cmds.clear();
            st.handle_back(&db);

            assert!(st.ext_page_open());
            assert_eq!(st.ext_query, "pahe");
            assert!(st.search_active);
            assert_eq!(st.search_text, "pahe");
            assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, focus: false, initial, .. } if initial == "pahe")));
        }
    }
}

#[test]
fn extensions_search_stays_with_the_list_when_opening_languages_or_a_source() {
    for desktop in [false, true] {
        for languages in [false, true] {
            let (mut st, db) = state();
            st.desktop = desktop;
            st.open_inline_search(String::new(), "Search extensions...");
            st.on_inline_search_changed("pahe".into());
            st.cmds.clear();

            if languages {
                st.open_language_picker();
                assert_eq!(st.screen, Screen::Languages);
                assert_eq!(st.screen_search(), Some((String::new(), "Find a language...")));
            } else {
                let extension = st.repo_extensions.first().unwrap().clone();
                st.sources.push(SourceInfo { pkg_name: extension.pkg.clone(), ..Default::default() });
                st.open_repo_extension(&extension);
                assert_eq!(st.screen, Screen::SourceBrowse);
                assert_eq!(st.screen_search(), Some((String::new(), "Search source...")));
            }

            assert_eq!(st.ext_query, "pahe");
            assert!(!st.search_active);
            assert!(!st.search_whole() && !st.search_morphing());
            assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. })));

            st.handle_back(&db);

            assert!(st.ext_page_open());
            assert!(st.search_active);
            assert_eq!(st.search_text, "pahe");
            assert_eq!(st.ext_query, "pahe");
        }
    }
}

#[test]
fn ext_kind_tabs_rect_matches_top_rows_and_suffix_checks_are_ci() {
    let (mut st, _db) = state();
    for look in [Look::Modern, Look::Classic] {
        st.settings.look = look;
        let expected = tab_rect(&st);
        let got = st.ext_kind_tabs_rect().expect("KindTabs rect");
        assert!((got.x - expected.x).abs() < 0.01 && (got.y - expected.y).abs() < 0.01, "{look:?}: {got:?} != {expected:?}");
        assert!((got.w - expected.w).abs() < 0.01 && (got.h - expected.h).abs() < 0.01, "{look:?}: {got:?} != {expected:?}");
    }
    let js_upper = RepoExtension { apk: "https://ex.test/foo.JS.GZ?v=1#hash".into(), ..ext("Foo", 0) };
    let wasm_upper = RepoExtension { apk: "https://ex.test/foo.WASM?v=2".into(), ..ext("Bar", 0) };
    let apk_ext = RepoExtension { apk: "https://ex.test/foo.apk".into(), ..ext("Baz", 0) };
    let short_ext = RepoExtension { apk: "a".into(), ..ext("Qux", 0) };
    assert!(AppState::is_js_ext(&js_upper));
    assert!(AppState::is_converted_ext(&js_upper));
    assert!(!AppState::is_js_ext(&wasm_upper));
    assert!(AppState::is_converted_ext(&wasm_upper));
    assert!(!AppState::is_js_ext(&apk_ext));
    assert!(!AppState::is_converted_ext(&apk_ext));
    assert!(!AppState::is_js_ext(&short_ext));
    assert!(!AppState::is_converted_ext(&short_ext));
}
