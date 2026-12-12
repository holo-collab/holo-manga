//! Languages: one list, chosen on its own page from every language the
//! installed sources and extensions use, and kept between runs.

use super::*;

fn src(id: i64, name: &str, lang: &str) -> SourceInfo {
    SourceInfo { id, name: name.into(), lang: lang.into(), ..Default::default() }
}

fn state() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.sources = vec![src(1, "Eng", "en"), src(2, "Jap", "ja"), src(3, "Kor", "ko"), src(4, "Kor2", "ko"), src(5, "Multi", "all")];
    st.repo_extensions = vec![RepoExtension { name: "Fr".into(), pkg: "x.fr".into(), lang: "fr".into(), code: 1, ..Default::default() }];
    st.cmds.clear();
    (db, st)
}

fn codes(st: &AppState) -> Vec<Option<String>> {
    st.language_rows().into_iter().map(|r| r.code).collect()
}

fn tap_lang(st: &mut AppState, db: &MangaDb, code: Option<&str>) {
    let i = st.language_rows().iter().position(|r| r.code.as_deref() == code).expect("language listed");
    let y = st.header_bottom() + (i as f32 + 0.5) * LANG_ROW_H * st.density - st.scroll_y;
    st.handle_tap(st.width * 0.5, y, 0, db);
}

#[test]
fn english_is_the_first_choice() {
    let st = AppState::new(3.0);
    assert_eq!(st.settings.source_langs, vec!["en".to_string(), "all".to_string()]);
    assert_eq!(st.lang_label(), "EN");
}

#[test]
fn the_page_lists_every_language_in_use() {
    let (_db, mut st) = state();
    st.open_language_picker();
    assert_eq!(st.screen, Screen::Languages);
    let c = codes(&st);
    assert_eq!(c[0], None, "All languages comes first");
    for want in ["en", "ja", "ko", "all", "fr"] {
        assert!(c.contains(&Some(want.to_string())), "{want} listed: {c:?}");
    }
    let ko = st.language_rows().into_iter().find(|r| r.code.as_deref() == Some("ko")).unwrap();
    assert_eq!((ko.name.as_str(), ko.count), ("Korean", 2));
}

#[test]
fn ticking_a_language_adds_its_sources() {
    let (db, mut st) = state();
    st.open_language_picker();
    tap_lang(&mut st, &db, Some("ko"));
    let ids: Vec<i64> = st.all_searchable_sources().iter().map(|s| s.id).collect();
    assert!(ids.contains(&3) && ids.contains(&4) && ids.contains(&1));
    assert!(!ids.contains(&2), "Japanese not ticked");
    assert_eq!(st.lang_label(), "EN +1");
    tap_lang(&mut st, &db, Some("en"));
    assert!(!st.all_searchable_sources().iter().any(|s| s.id == 1), "English unticked");
}

#[test]
fn all_languages_shows_every_source() {
    let (db, mut st) = state();
    st.open_language_picker();
    tap_lang(&mut st, &db, None);
    assert_eq!(st.all_searchable_sources().len(), 5);
    assert_eq!(st.lang_label(), "All");
    tap_lang(&mut st, &db, Some("ja"));
    let mut ids: Vec<i64> = st.all_searchable_sources().iter().map(|s| s.id).collect();
    ids.sort();
    assert_eq!(ids, vec![2, 5], "picking one after All keeps that language plus generic/multi sources");
}

#[test]
fn the_choice_is_kept() {
    let (db, mut st) = state();
    st.open_language_picker();
    tap_lang(&mut st, &db, Some("ko"));
    assert_eq!(db.load_settings().source_langs, vec!["en".to_string(), "all".to_string(), "ko".to_string()]);
}

#[test]
fn leaving_the_page_searches_again_with_the_new_languages() {
    let (db, mut st) = state();
    st.start_global_search("solo".into());
    st.open_language_picker();
    tap_lang(&mut st, &db, Some("ko"));
    st.cmds.clear();
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::GlobalSearch);
    let asked: Vec<i64> =
        st.cmds.iter().filter_map(|c| match c { AppCmd::FetchGlobalSearch { source_id, .. } => Some(*source_id), _ => None }).collect();
    assert!(asked.contains(&3) && asked.contains(&4), "{asked:?}");
}

#[test]
fn extensions_follow_the_same_languages() {
    let (db, mut st) = state();
    st.ext_lang_filter = "LANG".into();
    assert!(st.filtered_repo_extensions().is_empty(), "French not ticked");
    st.open_language_picker();
    tap_lang(&mut st, &db, Some("fr"));
    assert_eq!(st.filtered_repo_extensions().len(), 1);
}

#[test]
fn a_tap_on_a_gliding_list_only_stops_it() {
    let (db, mut st) = state();
    st.open_language_picker();
    let before = st.settings.source_langs.clone();
    st.fling_vel = 4000.0;
    let y = st.header_bottom() + 2.5 * LANG_ROW_H * st.density;
    st.on_touch(0, 500.0, y, 0, &db);
    st.on_touch(2, 500.0, y, 40, &db);
    assert_eq!(st.settings.source_langs, before, "nothing ticked");
    assert_eq!(st.fling_vel, 0.0, "the list stopped");
    st.on_touch(0, 500.0, y, 400, &db);
    st.on_touch(2, 500.0, y, 440, &db);
    assert_ne!(st.settings.source_langs, before, "a tap on a still list ticks");
}

#[test]
fn names_sort_without_regard_to_capitals() {
    let (_db, mut st) = state();
    st.sources.push(src(8, "Cv", "cv"));
    st.sources.push(src(9, "Ca", "ca"));
    let names: Vec<String> = st.language_rows().into_iter().map(|r| r.name).collect();
    let cat = names.iter().position(|n| n == "Catalan").unwrap();
    let cv = names.iter().position(|n| n == "Chuvash").unwrap();
    assert!(cat < cv, "{names:?}");
}

#[test]
fn a_language_can_be_found_by_typing() {
    let (_db, mut st) = state();
    st.open_language_picker();
    st.on_inline_search_changed("kor".into());
    let names: Vec<String> = st.language_rows().into_iter().map(|r| r.name).collect();
    assert_eq!(names, vec!["Korean".to_string()]);
    st.on_inline_search_changed("FR".into());
    assert_eq!(st.language_rows()[0].name, "French", "the code works too");
}

#[test]
fn searching_the_source_list_keeps_to_the_ticked_languages() {
    let (_db, mut st) = state();
    st.source_query = "kor".into();
    assert!(st.filtered_sources().is_empty(), "Korean not ticked");
    st.settings.source_langs.push("ko".into());
    assert_eq!(st.filtered_sources().len(), 2);
}

/// A 360dp-wide phone with three languages ticked: "Language: EN +2" is wider than the
/// chip used to be, so the chip grows to the left and all of it still opens the picker.
fn narrow_with_three_languages() -> (MangaDb, AppState) {
    let (db, mut st) = state();
    st.width = 1080.0;
    st.settings.source_langs = vec!["en".into(), "all".into(), "ja".into(), "ko".into()];
    assert_eq!(st.lang_label(), "EN +2");
    (db, st)
}

#[test]
fn the_whole_of_a_longer_results_chip_opens_the_languages() {
    let (db, mut st) = narrow_with_three_languages();
    st.start_global_search("solo".into());
    st.close_inline_search();
    let d = st.density;
    if st.glass_page() {
        // The glass page's language chip is the third, after All sources and Pinned: its far end counts.
        let c = st.search_scope_chips()[2];
        st.handle_tap(c.x + c.w - 4.0 * d, st.header_bottom() + 22.0 * d, 0, &db);
    } else {
        st.handle_tap(116.0 * d, st.header_bottom() + 22.0 * d, 0, &db);
    }
    assert_eq!(st.screen, Screen::Languages);
}

#[test]
fn the_chip_is_sized_for_its_label() {
    let (_db, mut st) = narrow_with_three_languages();
    let long = st.lang_chip_dp(10.0);
    st.settings.source_langs = vec!["en".into()];
    let short = st.lang_chip_dp(10.0);
    assert!(long > short, "{long} vs {short}");
    assert!(st.lang_chip_dp(11.5) > short, "bigger text, bigger chip");
}

/// A state where nothing is installed in English or Multiple languages (the page used to list a
/// language only while something used it or it was ticked).
fn only_japanese() -> (MangaDb, AppState) {
    let (db, mut st) = state();
    st.sources = vec![src(2, "Jap", "ja")];
    st.repo_extensions.clear();
    (db, st)
}

#[test]
fn english_and_multiple_languages_stay_listed_while_all_is_ticked() {
    let (db, mut st) = only_japanese();
    st.open_language_picker();
    assert!(codes(&st).contains(&Some("en".into())) && codes(&st).contains(&Some("all".into())), "listed at first");
    tap_lang(&mut st, &db, None);
    assert_eq!(st.lang_label(), "All");
    let c = codes(&st);
    assert!(c.contains(&Some("en".into())), "English stays listed: {c:?}");
    assert!(c.contains(&Some("all".into())), "Multiple languages stays listed: {c:?}");
}

#[test]
fn every_row_reads_as_covered_while_all_is_ticked() {
    let (db, mut st) = only_japanese();
    st.open_language_picker();
    tap_lang(&mut st, &db, None);
    assert!(st.language_rows().iter().all(|r| r.selected), "All covers every language");
}

#[test]
fn unticking_all_brings_back_the_earlier_choices() {
    let (db, mut st) = state();
    st.settings.source_langs = vec!["en".into(), "all".into(), "ko".into()];
    st.open_language_picker();
    tap_lang(&mut st, &db, None);
    assert!(st.settings.source_langs.is_empty());
    tap_lang(&mut st, &db, None);
    assert_eq!(st.settings.source_langs, vec!["en".to_string(), "all".to_string(), "ko".to_string()]);
    assert_eq!(st.lang_label(), "EN +1");
    // Kept between runs, too: All, then close and open the app again, then untick.
    tap_lang(&mut st, &db, None);
    let mut again = AppState::new(3.0);
    again.load_from_db(&db);
    assert!(again.settings.source_langs.is_empty());
    again.open_language_picker();
    let i = again.language_rows().iter().position(|r| r.code.is_none()).unwrap();
    let y = again.header_bottom() + (i as f32 + 0.5) * LANG_ROW_H * again.density;
    again.width = 1080.0;
    again.height = 2400.0;
    again.handle_tap(again.width * 0.5, y, 0, &db);
    assert_eq!(again.settings.source_langs, vec!["en".to_string(), "all".to_string(), "ko".to_string()]);
}

#[test]
fn unticking_all_with_nothing_remembered_goes_back_to_the_first_choice() {
    let (db, mut st) = state();
    st.settings.source_langs.clear();
    st.open_language_picker();
    tap_lang(&mut st, &db, None);
    assert_eq!(st.settings.source_langs, vec!["en".to_string(), "all".to_string()]);
}

#[test]
fn generic_languages_stay_included_while_conflicting_languages_stay_blocked() {
    let (_db, mut st) = state();
    st.settings.source_langs = vec!["en".into(), "ja".into()];
    st.sources = vec![
        src(10, "E-Hentai", "en"),
        src(11, "E-Hentai", "ja"),
        src(12, "E-Hentai", "none"),
        src(13, "E-Hentai", "other"),
        src(14, "E-Hentai", "es"),
        src(15, "OtherExt", "all"),
        src(16, "OtherExt", "none"),
        src(17, "OtherExt", "other"),
        src(18, "OtherExt", ""),
        src(19, "OtherExt", "de"),
        src(20, "OtherExt", "fr"),
    ];
    st.repo_extensions = vec![
        RepoExtension { name: "EH None".into(), pkg: "p.eh.none".into(), lang: "none".into(), code: 1, ..Default::default() },
        RepoExtension { name: "Other Site".into(), pkg: "p.other".into(), lang: "other".into(), code: 1, ..Default::default() },
        RepoExtension { name: "Spanish Site".into(), pkg: "p.es".into(), lang: "es".into(), code: 1, ..Default::default() },
    ];

    let mut search_ids: Vec<i64> = st.all_searchable_sources().into_iter().map(|s| s.id).collect();
    search_ids.sort();
    assert_eq!(search_ids, vec![10, 11, 12, 13, 15, 16, 17, 18], "en/ja + none/other/all included; es/de/fr blocked");

    let browse_ids: Vec<i64> = st.filtered_sources().into_iter().map(|s| s.id).collect();
    for id in [10, 11, 12, 13, 15, 16, 17, 18] {
        assert!(browse_ids.contains(&id), "source {id} missing from filtered_sources: {browse_ids:?}");
    }
    for id in [14, 19, 20] {
        assert!(!browse_ids.contains(&id), "conflicting source {id} leaked into filtered_sources: {browse_ids:?}");
    }

    st.ext_lang_filter = "LANG".into();
    let ext_pkgs: Vec<String> = st.filtered_repo_extensions().into_iter().map(|e| e.pkg).collect();
    assert!(ext_pkgs.contains(&"p.eh.none".to_string()));
    assert!(ext_pkgs.contains(&"p.other".to_string()));
    assert!(!ext_pkgs.contains(&"p.es".to_string()));
}
