//! Installing an extension: one tap does one thing, the button shows it is busy,
//! and the result names the extension and says why when it failed.

use super::*;

fn ext(installed: i64, code: i64) -> RepoExtension {
    RepoExtension {
        name: "Weeb Central".into(),
        pkg: "eu.kanade.tachiyomi.extension.en.weebcentral".into(),
        apk: "weebcentral.apk".into(),
        lang: "en".into(),
        code,
        version: "1.4.27".into(),
        repo_base_url: "https://repo.example".into(),
        installed_code: installed,
        ..Default::default()
    }
}

fn installs(st: &AppState) -> usize {
    st.cmds.iter().filter(|c| matches!(c, AppCmd::InstallExtension { .. })).count()
}

#[test]
fn an_up_to_date_extension_is_not_downloaded_again() {
    let mut st = AppState::new(3.0);
    st.repo_extensions = vec![ext(27, 27)];
    st.tap_repo_extension(ext(27, 27));
    assert_eq!(installs(&st), 0);
    assert_eq!(st.toast_msg, "Weeb Central is up to date");
}

#[test]
fn the_button_says_installing_until_the_answer_comes() {
    let mut st = AppState::new(3.0);
    st.repo_extensions = vec![ext(26, 27)];
    st.tap_repo_extension(ext(26, 27));
    assert_eq!(installs(&st), 1);
    assert!(st.ext_installing.contains("eu.kanade.tachiyomi.extension.en.weebcentral"));
    st.tap_repo_extension(ext(26, 27));
    assert_eq!(installs(&st), 1, "a second tap while busy does nothing");
    st.on_extension_installed("eu.kanade.tachiyomi.extension.en.weebcentral", true, "");
    assert!(st.ext_installing.is_empty());
    assert_eq!(st.toast_msg, "Weeb Central updated to v1.4.27");
}

#[test]
fn a_failed_install_names_the_extension_and_the_reason() {
    let mut st = AppState::new(3.0);
    st.repo_extensions = vec![ext(0, 27)];
    st.tap_repo_extension(ext(0, 27));
    st.on_extension_installed("eu.kanade.tachiyomi.extension.en.weebcentral", false, "HTTP 404 from repo.example");
    assert!(st.ext_installing.is_empty());
    assert_eq!(st.toast_msg, "Couldn't install Weeb Central: HTTP 404 from repo.example");
}

#[test]
fn searching_extensions_looks_through_all_of_them_whatever_chip_is_picked() {
    let mut st = AppState::new(3.0);
    let mut dex = ext(0, 3);
    dex.name = "MangaDex".into();
    dex.pkg = "eu.kanade.tachiyomi.extension.all.mangadex".into();
    dex.lang = "all".into();
    st.repo_extensions = vec![ext(27, 27), dex];
    st.ext_lang_filter = "INST".into();
    assert_eq!(st.filtered_repo_extensions().len(), 1, "the chip alone shows the installed one");
    st.ext_query = "mangadex".into();
    let found = st.filtered_repo_extensions();
    assert_eq!(found.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["MangaDex"], "a search isn't hidden by the chip");
}

#[test]
fn an_installed_extension_s_button_opens_its_source() {
    let mut st = AppState::new(3.0);
    let e = ext(27, 27);
    st.sources = vec![SourceInfo { id: 5, name: "Weeb Central".into(), pkg_name: e.pkg.clone(), lang: "en".into(), ..Default::default() }];
    st.repo_extensions = vec![e.clone()];
    st.tap_repo_extension(e);
    assert_eq!(installs(&st), 0);
    assert_eq!(st.active_source.as_ref().map(|s| s.id), Some(5), "straight to its manga");
}
