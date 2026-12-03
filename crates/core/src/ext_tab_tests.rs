//! The Extensions tab: updates waiting get one strip with "Update all", rows say the
//! language in words, three plain chips, and the repo page is one row away.

use super::*;

fn ext(name: &str, lang: &str, installed: i64, code: i64) -> RepoExtension {
    RepoExtension {
        name: name.into(),
        pkg: format!("eu.kanade.tachiyomi.extension.{lang}.{}", name.to_lowercase().replace(' ', "")),
        apk: format!("{}.apk", name.to_lowercase()),
        lang: lang.into(),
        code,
        version: format!("1.4.{code}"),
        repo_base_url: "https://repo.example".into(),
        installed_code: installed,
        ..Default::default()
    }
}

fn state() -> AppState {
    let mut st = AppState::new(1.0);
    st.width = 400.0;
    st.height = 800.0;
    st.browse_subtab = BrowseSubTab::Extensions;
    st.screen = Screen::Main(MainTab::Browse);
    st.repos = vec![ExtensionRepo { url: "https://repo.example/index.min.json".into(), ..Default::default() }];
    st.repo_extensions = vec![
        ext("Asura", "en", 5, 7),
        ext("Bato", "all", 3, 3),
        ext("Comick", "en", 2, 4),
        ext("Dex", "en", 0, 9),
    ];
    st.ext_lang_filter = "ALL".into();
    st
}

fn db() -> MangaDb {
    MangaDb::open_in_memory().unwrap()
}

fn installs(st: &AppState) -> Vec<String> {
    st.cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::InstallExtension { pkg_name, .. } => Some(pkg_name.clone()),
            _ => None,
        })
        .collect()
}

fn row_y(st: &AppState, want: ExtRow) -> (f32, f32) {
    st.ext_top_rows().into_iter().find(|(_, _, r)| *r == want).map(|(y, h, _)| (y, h)).expect("row present")
}

#[test]
fn update_all_updates_only_the_installed_ones_that_have_a_newer_version() {
    let mut st = state();
    assert_eq!(st.extension_updates().len(), 2);
    st.update_all_extensions();
    let mut got = installs(&st);
    got.sort();
    assert_eq!(got, vec!["eu.kanade.tachiyomi.extension.en.asura", "eu.kanade.tachiyomi.extension.en.comick"]);
    assert_eq!(st.toast_msg, "Updating 2 extensions...");
    st.update_all_extensions();
    assert_eq!(installs(&st).len(), 2, "a second tap while they install sends nothing new");
}

#[test]
fn the_updates_strip_shows_only_when_updates_wait_and_its_button_updates_all() {
    let mut st = state();
    let (y, h) = row_y(&st, ExtRow::Updates);
    let top = st.ext_body_top();
    st.handle_tap(st.width - 40.0, top + y + h * 0.5, 0, &db());
    assert_eq!(installs(&st).len(), 2);

    let mut st = state();
    for e in st.repo_extensions.iter_mut() {
        e.installed_code = e.code.min(e.installed_code.max(0));
        if e.installed_code > 0 {
            e.installed_code = e.code;
        }
    }
    assert!(st.ext_top_rows().iter().all(|(_, _, r)| *r != ExtRow::Updates));
}

#[test]
fn the_three_chips_read_as_words_and_count_what_is_installed() {
    let st = state();
    let labels: Vec<String> = EXT_CHIPS.iter().map(|c| st.ext_chip_label(c)).collect();
    assert_eq!(labels, vec!["My languages", "All", "Installed (3)"]);
}

#[test]
fn tapping_my_languages_twice_does_not_open_the_language_page() {
    let mut st = state();
    st.ext_lang_filter = "LANG".into();
    let (y, h) = row_y(&st, ExtRow::Chips);
    let top = st.ext_body_top();
    st.handle_tap(st.content_left() + 30.0, top + y + h * 0.5, 0, &db());
    assert_eq!(st.ext_lang_filter, "LANG");
    assert_eq!(st.screen, Screen::Main(MainTab::Browse), "stays on the tab");
}

#[test]
fn a_row_says_the_language_in_words_with_its_version() {
    assert_eq!(AppState::ext_row_subtitle(&ext("Asura", "en", 0, 206), 0), "English · v1.4.206");
    assert_eq!(AppState::ext_row_subtitle(&ext("Bato", "all", 0, 3), 0), "Multiple languages · v1.4.3");
    assert_eq!(
        AppState::ext_row_subtitle(&ext("Asura", "en", 0, 206), 3),
        "Needed for 3 of your titles · English · v1.4.206"
    );
}

#[test]
fn the_last_row_opens_the_extension_repositories_page() {
    let mut st = state();
    let n = st.filtered_repo_extensions().len();
    let y = st.ext_manage_row_y(n);
    let top = st.ext_body_top();
    st.scroll_y = 0.0;
    st.handle_tap(st.content_left() + 50.0, top + y + 20.0, 0, &db());
    assert_eq!(st.screen, Screen::Extensions);
}

#[test]
fn the_header_button_opens_languages_and_no_longer_adds_a_repo() {
    let mut st = state();
    st.handle_tap(st.width - 30.0, st.top_ins + 20.0, 0, &db());
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { .. })));
    assert_eq!(st.screen, Screen::Languages);
}
