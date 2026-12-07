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
    assert_eq!(st.toast_msg, "Couldn't install Weeb Central: HTTP 404 from repo.example. Nothing changed.");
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

const PKG: &str = "eu.kanade.tachiyomi.extension.en.weebcentral";

#[test]
fn after_an_update_the_row_reads_installed_not_update() {
    let mut st = AppState::new(3.0);
    st.repo_extensions = vec![ext(26, 27)];
    st.tap_repo_extension(ext(26, 27));
    // The phone read the version of the file it loaded and says so.
    st.on_extension_installed(PKG, true, "27");
    let e = &st.repo_extensions[0];
    assert_eq!(e.installed_code, 27);
    assert!(st.extension_updates().is_empty(), "no update is offered any more");
    assert_eq!(st.toast_msg, "Weeb Central updated to v1.4.27");
}

#[test]
fn an_update_that_did_not_take_does_not_claim_success() {
    let mut st = AppState::new(3.0);
    st.repo_extensions = vec![ext(26, 27)];
    st.on_extension_installed(PKG, true, "26");
    assert!(!st.toast_msg.contains("updated to"), "{}", st.toast_msg);
    assert_eq!(st.repo_extensions[0].installed_code, 26);
}

#[test]
fn a_failed_update_says_what_failed_and_that_nothing_changed() {
    let mut st = AppState::new(3.0);
    st.repo_extensions = vec![ext(26, 27)];
    st.on_extension_installed(PKG, false, "HTTP 404 from repo.example");
    assert_eq!(st.toast_msg, "Couldn't update Weeb Central: HTTP 404 from repo.example. Nothing changed.");
    assert_eq!(st.repo_extensions[0].installed_code, 26);
}

/// Walks the Extensions page the way a finger does: finds every installed row's Remove button.
fn page(modern: bool, installed: &[i64]) -> AppState {
    page_on(modern, false, installed)
}

fn page_on(modern: bool, desktop: bool, installed: &[i64]) -> AppState {
    let mut st = AppState::new(1.0);
    st.desktop = desktop;
    st.width = if desktop { 1100.0 } else { 400.0 };
    st.height = 800.0;
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Extensions;
    st.settings.look = if modern { Look::Modern } else { Look::Classic };
    st.repos = vec![ExtensionRepo { url: "https://repo.example/index.min.json".into(), ..Default::default() }];
    st.repo_extensions = installed
        .iter()
        .enumerate()
        .map(|(i, &c)| RepoExtension { name: format!("Site {i}"), pkg: format!("p.site{i}"), code: 5, version: "1".into(), installed_code: c, lang: "en".into(), repo_base_url: "https://repo.example".into(), ..Default::default() })
        .collect();
    st.ext_lang_filter = "ALL".into();
    st
}

fn remove_cmds(st: &AppState) -> Vec<String> {
    st.cmds.iter().filter_map(|c| if let AppCmd::RemoveExtension { pkg_name } = c { Some(pkg_name.clone()) } else { None }).collect()
}

#[test]
fn every_installed_extension_has_a_reachable_remove_in_both_looks() {
    for (modern, desktop) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut st = page_on(modern, desktop, &[5, 3, 0]);
        let db = MangaDb::open_in_memory().unwrap();
        let installed_pkgs: Vec<String> = st.repo_extensions.iter().filter(|e| e.installed_code > 0).map(|e| e.pkg.clone()).collect();
        let mut seen = 0;
        for pkg in installed_pkgs {
            // Rows move when one is removed: find this one again each time.
            let filtered = st.filtered_repo_extensions();
            let counts = if st.glass_page() { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
            let i = filtered.iter().position(|e| e.pkg == pkg).unwrap();
            let ext = filtered[i].clone();
            let (fx, fw) = st.ext_item_frame(i, counts);
            let row_top = st.ext_list_start() + st.ext_item_y(i, counts);
            let (main, remove) = st.ext_row_buttons(fx, fw, row_top, true);
            let rb = remove.expect("every installed row has Remove");
            seen += 1;
            assert!(rb.y >= row_top && rb.y + rb.h <= row_top + st.ext_row_dp() * st.density, "inside its row, modern={modern} desktop={desktop}");
            assert!(rb.y >= main.y + main.h, "under the main button, not on it");
            assert!(st.ext_row_buttons(fx, fw, row_top, false).1.is_none(), "a row that is not installed has none");
            let (tx, ty) = (rb.x + rb.w * 0.5, st.ext_body_top() + rb.y + rb.h * 0.5);
            st.cmds.clear();
            st.handle_tap(tx, ty, 0, &db);
            assert!(remove_cmds(&st).is_empty(), "the first tap only asks");
            assert!(st.ext_remove_pending(&ext.pkg));
            assert_eq!(st.ext_remove_label(&ext.pkg), "Confirm");
            st.handle_tap(tx, ty, 0, &db);
            assert_eq!(remove_cmds(&st), vec![ext.pkg.clone()], "modern={modern} desktop={desktop}");
            st.on_extension_removed(&ext.pkg, true, "");
            assert_eq!(st.repo_extensions.iter().find(|e| e.pkg == ext.pkg).unwrap().installed_code, 0);
            assert_eq!(st.toast_msg, format!("{} removed", ext.name));
        }
        assert_eq!(seen, 2, "modern={modern} desktop={desktop}");
    }
}

#[test]
fn a_remove_tap_left_alone_expires_and_a_failure_is_said() {
    let mut st = page(true, &[5]);
    let ext = st.repo_extensions[0].clone();
    st.tap_remove_extension(&ext);
    st.clock_ms += 11_000;
    assert!(!st.ext_remove_pending(&ext.pkg));
    st.tap_remove_extension(&ext);
    st.tap_remove_extension(&ext);
    assert_eq!(remove_cmds(&st).len(), 1);
    st.on_extension_removed(&ext.pkg, false, "the file is in use and could not be deleted");
    assert_eq!(st.toast_msg, "Couldn't remove Site 0: the file is in use and could not be deleted. Nothing changed.");
    assert_eq!(st.repo_extensions[0].installed_code, 5);
}

#[test]
fn a_package_removed_outside_the_app_stops_reading_installed() {
    let mut st = page(true, &[5, 5]);
    st.sources = vec![SourceInfo { id: 1, name: "Site 0".into(), pkg_name: "p.site0".into(), lang: "en".into(), ..Default::default() }];
    // The phone reports what is really loaded: only site1 is.
    st.on_installed_versions([("p.site1".to_string(), 5)].into_iter().collect());
    let code = |pkg: &str| st.repo_extensions.iter().find(|e| e.pkg == pkg).unwrap().installed_code;
    assert_eq!(code("p.site0"), 0, "gone from the phone: offered as Install again, not Open");
    assert_eq!(code("p.site1"), 5);
}

#[test]
fn a_version_changed_outside_the_app_is_read_from_the_loaded_file() {
    let mut st = page(true, &[5]);
    st.on_installed_versions([("p.site0".to_string(), 3)].into_iter().collect());
    assert_eq!(st.repo_extensions[0].installed_code, 3);
    assert_eq!(st.extension_updates().len(), 1, "the list has 5, the loaded file is 3: Update is offered");
}

#[test]
fn opening_the_extensions_page_asks_for_a_fresh_look_at_what_is_installed() {
    let mut st = page(true, &[5]);
    st.cmds.clear();
    st.open_extensions_tab();
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CheckExtensions)));
}

#[test]
fn a_site_that_answers_with_nothing_and_no_reason_says_so_in_a_sentence() {
    let mut st = page(true, &[5]);
    let db = MangaDb::open_in_memory().unwrap();
    let src = SourceInfo { id: 9, name: "MangaDex".into(), pkg_name: "p.site0".into(), lang: "en".into(), ..Default::default() };
    st.open_source(src);
    st.on_source_feed_loaded(9, 1, Vec::new(), false, None, &db);
    let (head, tip) = st.browse_error_words().expect("a sentence, not a blank page");
    assert_eq!(head, "MangaDex gave no titles");
    assert!(tip.contains("Remove it and Install it again"), "{tip}");
}

#[test]
fn a_source_whose_extension_is_gone_says_it_is_not_installed() {
    let mut st = page(true, &[5]);
    let db = MangaDb::open_in_memory().unwrap();
    st.open_source(SourceInfo { id: 9, name: "MangaDex".into(), pkg_name: "p.site0".into(), lang: "en".into(), ..Default::default() });
    st.on_source_feed_loaded(9, 1, Vec::new(), false, Some("This extension isn't installed any more".into()), &db);
    let (head, tip) = st.browse_error_words().unwrap();
    assert_eq!(head, "This extension isn't installed any more");
    assert!(tip.contains("Install it again"));
}
