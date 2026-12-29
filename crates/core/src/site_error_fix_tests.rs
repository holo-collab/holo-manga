//! The failure page tells what happened in a few words, with one Try again button and the
//! rest behind three dots; an empty answer keeps its reason for the technical details.

use super::*;

fn blank_page(modern: bool) -> AppState {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    if modern {
        st.settings.look = Look::Modern;
        st.settings.setup_done = true;
        st.top_ins = 72.0;
        st.bot_ins = 48.0;
    }
    st.repo_extensions = vec![RepoExtension { name: "MangaDex".into(), pkg: "p.dex".into(), version: "1.6.6".into(), code: 6, installed_code: 6, ..Default::default() }];
    st.open_source(SourceInfo { id: 9, name: "MangaDex".into(), pkg_name: "p.dex".into(), lang: "de".into(), base_url: "https://mangadex.org".into(), supports_latest: true, ..Default::default() });
    st.on_source_feed_loaded(9, 1, Vec::new(), false, None, &db);
    st
}

#[test]
fn an_empty_answer_keeps_which_list_language_and_version_for_the_details() {
    let st = blank_page(true);
    let raw = st.browse_error.clone().unwrap();
    for part in ["MangaDex", "de", "1.6.6", "Popular"] {
        assert!(raw.contains(part), "{part} missing from the details: {raw}");
    }
}

#[test]
fn the_reason_is_one_short_line_with_no_sentence() {
    for raw in ["timeout", "HTTP 403", "HTTP 429", "Unexpected JSON token", "This extension isn't installed any more", "java.lang.NoClassDefFoundError: x/Y"] {
        let mut st = blank_page(true);
        st.browse_error = Some(raw.into());
        let (head, why) = st.browse_error_words().unwrap();
        assert!(why.chars().count() <= 32 && !why.contains('.') && !why.contains(','), "{raw}: {why}");
        assert!(!head.contains('.'), "{head}");
    }
    let mut st = blank_page(true);
    st.browse_error = Some("java.lang.NoClassDefFoundError: x/Y".into());
    assert_eq!(st.browse_error_words().unwrap().1, "Extension could not be loaded");
    st.browse_error = Some("timeout".into());
    assert_eq!(st.browse_error_words().unwrap().1, "No connection");
    st.browse_error = Some("HTTP 403".into());
    assert_eq!(st.browse_error_words().unwrap().1, "Site refused the request");
}

#[test]
fn one_button_and_three_dots_on_one_row_in_both_looks() {
    for modern in [true, false] {
        let st = blank_page(modern);
        let bs = st.browse_error_buttons();
        assert_eq!(bs.len(), 3, "Try again, dots and All sources, modern {modern}");
        assert_eq!(bs[0].1, ErrButton::TryAgain);
        assert_eq!(bs[1].1, ErrButton::More);
        assert_eq!(bs[2].1, ErrButton::AllSources);
        assert_eq!(bs[0].0.y, bs[1].0.y, "Retry and dots stay on one row, modern {modern}");
        assert!(bs[0].0.x + bs[0].0.w < bs[1].0.x, "side by side");
    }
}

#[test]
fn the_dots_hold_open_in_browser_and_technical_details() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = blank_page(true);
    let dots = st.browse_error_buttons()[1].0;
    st.on_touch(0, dots.x + 5.0, dots.y + 5.0, 1000, &db);
    st.on_touch(2, dots.x + 5.0, dots.y + 5.0, 1040, &db);
    let menu = st.cover_menu.clone().expect("the dots open a menu");
    let labels: Vec<&str> = menu.entries.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, ["Open in browser", "Technical details"]);
    // Technical details shows the raw reason.
    let line = menu.layout.items[1].0;
    st.on_touch(0, line.x + 5.0, line.y + 5.0, 2000, &db);
    st.on_touch(2, line.x + 5.0, line.y + 5.0, 2040, &db);
    assert!(st.browse_error_details_open && st.cover_menu.is_none());
    // Open in browser opens the site.
    let dots = st.browse_error_buttons()[1].0;
    st.on_touch(0, dots.x + 5.0, dots.y + 5.0, 3000, &db);
    st.on_touch(2, dots.x + 5.0, dots.y + 5.0, 3040, &db);
    let line = st.cover_menu.clone().unwrap().layout.items[0].0;
    st.cmds.clear();
    st.on_touch(0, line.x + 5.0, line.y + 5.0, 4000, &db);
    st.on_touch(2, line.x + 5.0, line.y + 5.0, 4040, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenWebView { url, .. } if url == "https://mangadex.org")));
}

#[test]
fn a_really_empty_list_names_the_site_and_language_and_says_only_no_titles() {
    let st = blank_page(true);
    assert_eq!(st.browse_error_words().unwrap(), ("MangaDex · German".to_string(), "No titles".to_string()));
    // A long site name leaves the language alone so the headline is never cut.
    let mut st = blank_page(true);
    st.active_source.as_mut().unwrap().name = "Kun Manga Online Reader Hub".into();
    assert_eq!(st.browse_error_words().unwrap().0, "German");
}

fn dex_sources(langs: &[&str]) -> Vec<SourceInfo> {
    langs.iter().enumerate().map(|(i, l)| SourceInfo { id: 100 + i as i64, name: "MangaDex".into(), pkg_name: "p.dex".into(), lang: (*l).into(), ..Default::default() }).collect()
}

fn opened_lang(st: &mut AppState) -> String {
    let ext = RepoExtension { name: "MangaDex".into(), pkg: "p.dex".into(), installed_code: 6, code: 6, ..Default::default() };
    st.tap_open_extension(ext);
    st.active_source.as_ref().unwrap().lang.clone()
}

#[test]
fn with_all_languages_a_multi_language_extension_opens_its_all_languages_list() {
    // The phone lists a package's sources sorted by language code, so Afrikaans comes first.
    let mut st = AppState::new(3.0);
    st.sources = dex_sources(&["af", "all", "ar", "de", "en", "id"]);
    st.settings.source_langs.clear();
    assert_eq!(opened_lang(&mut st), "all");
}

#[test]
fn without_an_all_list_it_opens_the_device_language_then_english_then_the_first() {
    let mut st = AppState::new(3.0);
    st.sources = dex_sources(&["af", "ar", "de", "en", "id"]);
    st.settings.source_langs.clear();
    st.system_lang = "id".into();
    assert_eq!(opened_lang(&mut st), "id");
    st.system_lang = "ja".into();
    assert_eq!(opened_lang(&mut st), "en");
    st.sources = dex_sources(&["af", "ar", "de"]);
    assert_eq!(opened_lang(&mut st), "af");
}

#[test]
fn chosen_languages_win_in_the_order_they_were_chosen() {
    let mut st = AppState::new(3.0);
    st.sources = dex_sources(&["af", "all", "de", "en", "id"]);
    st.settings.source_langs = vec!["id".into(), "en".into()];
    assert_eq!(opened_lang(&mut st), "id");
    st.settings.source_langs = vec!["fr".into()];
    // None of them is in the extension: still something opens.
    assert_eq!(opened_lang(&mut st), "all");
}

#[test]
fn source_failure_opens_only_its_saved_titles_without_a_migration_request() {
    for modern in [false, true] {
        let mut st = blank_page(modern);
        st.library = vec![
            MangaItem { id: 2, source_id: 9, ..Default::default() },
            MangaItem { id: 3, source_id: 10, ..Default::default() },
        ];
        st.migrate_selected.insert(3);
        st.cmds.clear();
        let (b, _) = st.browse_error_buttons().into_iter().find(|(_, k)| *k == ErrButton::SwitchSource).unwrap();
        assert!(st.browse_error_details_rect().unwrap().y >= b.y + b.h);
        assert!(st.browse_error_tap(b.x + b.w / 2.0, b.y + b.h / 2.0));
        assert_eq!(st.screen, Screen::MigrateSource);
        assert!(st.migrate_selected.is_empty());
        assert_eq!(st.migrate_source_mangas().iter().map(|m| m.id).collect::<Vec<_>>(), vec![2]);
        assert!(st.cmds.is_empty());
    }
}


#[test]
fn source_toolbar_menu_reviews_saved_titles_even_without_an_error() {
    for modern in [false, true] {
        let mut st = blank_page(modern);
        st.browse_error = None;
        st.library = vec![MangaItem { id: 2, source_id: 9, ..Default::default() }];
        st.open_site_error_menu(Rect::new(500.0, 20.0, 44.0, 44.0));
        let labels = st.cover_menu_items().into_iter().map(|i| i.label).collect::<Vec<_>>();
        assert!(labels.iter().any(|l| l == "Switch source (1)"));
        let item = st.cover_menu_layout().unwrap().items.iter().find(|(_, a)| *a == CoverAct::SwitchSource).unwrap().0;
        let db = MangaDb::open_in_memory().unwrap();
        st.cover_menu_tap(item.x + 2.0, item.y + 2.0, &db);
        assert_eq!(st.screen, Screen::MigrateSource);
        assert_eq!(st.migrate_source_mangas().iter().map(|m| m.id).collect::<Vec<_>>(), vec![2]);
    }
}

#[test]
fn an_empty_source_list_has_a_visible_all_sources_action() {
    let mut st = blank_page(true);
    st.browse_error = Some(format!("{}: Source · English · Popular · 1", EMPTY_ANSWER));
    let (r, _) = st.browse_error_buttons().into_iter().find(|(_, b)| *b == ErrButton::AllSources).unwrap();
    assert!(st.browse_error_tap(r.x + r.w / 2.0, r.y + r.h / 2.0));
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    assert_eq!(st.browse_subtab, BrowseSubTab::Sources);
}


#[test]
fn the_modern_source_header_exposes_the_saved_title_overflow() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = blank_page(true);
    st.browse_error = None;
    st.library = vec![MangaItem { id: 2, source_id: 9, ..Default::default() }];
    let more = st.header_rects().boxes[2];
    st.handle_tap(more.x + more.w * 0.5, more.y + more.h * 0.5, 0, &db);
    assert!(st.cover_menu_items().iter().any(|i| i.label == "Switch source (1)"));
}

#[test]
fn source_header_three_dot_menu_exposes_extension_settings_when_configurable() {
    let db = MangaDb::open_in_memory().unwrap();
    for modern in [true, false] {
        let mut st = blank_page(modern);
        if !modern {
            st.settings.look = Look::Classic;
        }
        st.browse_error = None;
        st.active_source.as_mut().unwrap().configurable = true;
        assert!(st.active_source_has_menu());
        let h = st.header_rects();
        assert_eq!(h.n_boxes, 3, "header shows three-dot overflow for configurable source (modern={modern})");
        let more = h.boxes[2];
        st.handle_tap(more.x + more.w * 0.5, more.y + more.h * 0.5, 0, &db);
        let labels: Vec<String> = st.cover_menu_items().into_iter().map(|i| i.label).collect();
        assert_eq!(labels, vec!["Settings", "Open in browser"], "modern={modern}");
        let item = st.cover_menu_layout().unwrap().items.iter().find(|(_, a)| *a == CoverAct::Settings).unwrap().0;
        st.cmds.clear();
        st.cover_menu_tap(item.x + 2.0, item.y + 2.0, &db);
        assert!(st.cover_menu.is_none());
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenSourceSettings { source_id: 9 })), "modern={modern}");
    }
}
