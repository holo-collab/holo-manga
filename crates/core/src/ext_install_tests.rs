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
    assert_ne!(st.toast_msg, "Weeb Central is up to date", "no false answer: its sites are not known yet");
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
    assert_eq!(st.toast_msg, "Couldn't install Weeb Central. Nothing changed.");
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
    assert_eq!(st.toast_msg, "Couldn't update Weeb Central. Nothing changed.");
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

/// Taps the more button of `pkg`'s row; returns the row, its text button and its more button.
fn tap_more(st: &mut AppState, pkg: &str, db: &MangaDb) -> (Rect, Rect, Rect) {
    let filtered = st.filtered_repo_extensions();
    let counts = if st.glass_page() { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
    let i = filtered.iter().position(|e| e.pkg == pkg).unwrap();
    let (fx, fw) = st.ext_item_frame(i, counts);
    let row_top = st.ext_list_start() + st.ext_item_y(i, counts);
    let (main, more) = st.ext_row_buttons(fx, fw, row_top, true);
    let more = more.expect("an installed row has the more button");
    let row = Rect::new(fx, row_top, fw, st.ext_row_dp() * st.density);
    st.cmds.clear();
    st.handle_tap(more.x + more.w * 0.5, st.ext_body_top() + more.y + more.h * 0.5, 0, db);
    (row, main, more)
}

#[test]
fn every_installed_extension_has_a_reachable_remove_behind_its_more_button_in_both_looks() {
    for (modern, desktop) in [(true, false), (false, false), (true, true), (false, true)] {
        let tag = format!("modern={modern} desktop={desktop}");
        let mut st = page_on(modern, desktop, &[5, 3, 0]);
        let db = MangaDb::open_in_memory().unwrap();
        let installed_pkgs: Vec<String> = st.repo_extensions.iter().filter(|e| e.installed_code > 0).map(|e| e.pkg.clone()).collect();
        let mut seen = 0;
        for pkg in installed_pkgs {
            let (row, main, more) = tap_more(&mut st, &pkg, &db);
            seen += 1;
            let d = st.density;
            assert!((main.x - (more.x + more.w) - crate::ui::EXT_ROW_MORE_GAP_DP * d).abs() < 0.5, "{tag}: gap between the buttons");
            let card = st.ext_row_card(row.x, row.w, row.y);
            assert!(main.x + main.w <= card.x + card.w - 8.0 * d, "{tag}: the text button sits inside its card");
            assert!(main.x + main.w <= card.x + card.w, "{tag}");
            assert!(more.y - row.y >= 8.0 * d && row.y + row.h - (more.y + more.h) >= 8.0 * d, "{tag}: room above and below");
            assert!(st.ext_row_buttons(row.x, row.w, row.y, false).0 == main, "{tag}: the text button is where an uninstalled row's is");
            let m = st.cover_menu.clone().unwrap_or_else(|| panic!("{tag}: the more button opens a menu"));
            assert!(matches!(m.target, MenuFor::Extension(_)));
            let labels: Vec<&str> = m.entries.iter().map(|e| e.label.as_str()).collect();
            let update = st.repo_extensions.iter().find(|e| e.pkg == pkg).map(|e| e.code > e.installed_code).unwrap();
            assert_eq!(labels, if update { vec!["Open", "Remove"] } else { vec!["Remove"] }, "{tag}");
            assert!(m.entries.last().unwrap().danger, "Remove is red");
            assert!(st.modal_shape().is_some_and(|(k, _)| k == ModalKind::ExtMenu));
            // The menu grows from the three dots: its right edge is the row's right inset (where the
            // text button ends), its top is just under the dots (or its bottom just over them), and it
            // is only as wide as a short line needs.
            let dots_y = st.ext_body_top() + more.y;
            let lay = m.layout.menu;
            assert!((lay.x + lay.w - (main.x + main.w)).abs() <= 3.0 * d, "{tag}: the menu's right edge {} is not the row's right inset {}", lay.x + lay.w, main.x + main.w);
            let below = lay.y - (dots_y + more.h);
            let above = dots_y - (lay.y + lay.h);
            assert!((0.0..=12.0 * d).contains(&below) || (0.0..=12.0 * d).contains(&above), "{tag}: the menu is not next to the dots (below {below}, above {above})");
            assert!(lay.w <= 200.0 * d && lay.x >= st.content_left(), "{tag}: width {}", lay.w);
            let (r, _) = *m.layout.items.last().unwrap();
            st.handle_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, 0, &db);
            assert!(st.cover_menu.is_none());
            assert!(remove_cmds(&st).is_empty(), "{tag}: asking removes nothing");
            let dlg = st.history_dialog.clone().expect("the question");
            assert_eq!(dlg.go, "Remove");
            assert!(dlg.title.starts_with("Remove "));
            let (_, [cancel, go]) = st.history_dialog_rects().unwrap();
            st.handle_tap(cancel.x + cancel.w * 0.5, cancel.y + cancel.h * 0.5, 0, &db);
            assert!(st.history_dialog.is_none() && remove_cmds(&st).is_empty(), "{tag}: Cancel leaves everything");
            tap_more(&mut st, &pkg, &db);
            let (r, _) = *st.cover_menu.clone().unwrap().layout.items.last().unwrap();
            st.handle_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, 0, &db);
            st.handle_tap(go.x + go.w * 0.5, go.y + go.h * 0.5, 0, &db);
            assert_eq!(remove_cmds(&st), vec![pkg.clone()], "{tag}");
            st.on_extension_removed(&pkg, true, "");
            assert_eq!(st.repo_extensions.iter().find(|e| e.pkg == pkg).unwrap().installed_code, 0);
        }
        assert_eq!(seen, 2, "{tag}");
        assert!(st.ext_row_buttons(0.0, 400.0, 0.0, false).1.is_none(), "a row that is not installed has no more button");
    }
}

#[test]
fn the_menu_of_a_row_with_an_update_waiting_has_open_then_remove_and_open_works() {
    let mut st = page(true, &[3]);
    st.sources = vec![SourceInfo { id: 1, name: "Site 0".into(), pkg_name: "p.site0".into(), lang: "en".into(), ..Default::default() }];
    let db = MangaDb::open_in_memory().unwrap();
    tap_more(&mut st, "p.site0", &db);
    let m = st.cover_menu.clone().unwrap();
    assert_eq!(m.entries.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(), vec!["Open", "Remove"]);
    let (r, _) = m.layout.items[0];
    st.handle_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, 0, &db);
    assert_eq!(st.active_source.as_ref().map(|s| s.id), Some(1));
}

#[test]
fn configurable_extension_menu_exposes_settings_and_opens_them() {
    for (modern, desktop) in [(true, false), (false, false), (true, true), (false, true)] {
        let tag = format!("modern={modern} desktop={desktop}");
        // Site 0 is up to date (installed=5, code=5); Site 1 has an update waiting (installed=3, code=5).
        let mut st = page_on(modern, desktop, &[5, 3]);
        st.sources = vec![
            SourceInfo { id: 11, name: "Site 0".into(), pkg_name: "p.site0".into(), lang: "en".into(), configurable: true, ..Default::default() },
            SourceInfo { id: 12, name: "Site 1".into(), pkg_name: "p.site1".into(), lang: "en".into(), configurable: true, ..Default::default() },
        ];
        let db = MangaDb::open_in_memory().unwrap();

        // Up-to-date configurable extension: Settings, then red Remove with divider.
        tap_more(&mut st, "p.site0", &db);
        let m = st.cover_menu.clone().unwrap();
        let labels: Vec<&str> = m.entries.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, vec!["Settings", "Remove"], "{tag}");
        assert!(!m.entries[0].danger && m.entries[1].danger && m.entries[1].rule_before, "{tag}");
        st.cmds.clear();
        let (r, _) = m.layout.items[0];
        st.handle_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, 0, &db);
        assert!(st.cover_menu.is_none(), "{tag}");
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenSourceSettings { source_id: 11 })), "{tag}: {:?}", st.cmds.len());

        // Configurable extension with an update waiting: Open, Settings, then red Remove.
        tap_more(&mut st, "p.site1", &db);
        let m = st.cover_menu.clone().unwrap();
        let labels: Vec<&str> = m.entries.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, vec!["Open", "Settings", "Remove"], "{tag}");
        assert!(m.entries[2].danger && m.entries[2].rule_before, "{tag}");
        st.cmds.clear();
        let (r, _) = m.layout.items[1];
        st.handle_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, 0, &db);
        assert!(st.cover_menu.is_none(), "{tag}");
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenSourceSettings { source_id: 12 })), "{tag}: {:?}", st.cmds.len());
    }
}

#[test]
fn a_note_gives_a_reason_only_when_a_person_can_act_on_it() {
    let mut st = AppState::new(3.0);
    st.repo_extensions = vec![ext(26, 27)];
    st.on_extension_installed(PKG, false, "the phone has no room left for the file");
    assert_eq!(st.toast_msg, "Couldn't update Weeb Central: no storage space. Nothing changed.");
    st.on_extension_installed(PKG, false, "Unable to resolve host \"x\": No address associated with hostname");
    assert_eq!(st.toast_msg, "Couldn't update Weeb Central: no connection. Nothing changed.");
    st.on_extension_installed(PKG, false, "/data/user/0/app/files/exts/x.part: open failed: EACCES");
    assert!(!st.toast_msg.contains('/') && !st.toast_msg.contains("EACCES"), "{}", st.toast_msg);
}

#[test]
fn an_extension_from_android_says_where_to_remove_it() {
    let mut st = page(true, &[5]);
    st.on_extension_removed("p.site0", false, "it was installed through Android, so remove it in Android's app settings");
    assert_eq!(st.toast_msg, "Site 0 came from Android. Remove it in Android's app settings.");
}

#[test]
fn a_row_puts_its_version_first_and_shows_both_when_an_update_waits() {
    let e = |installed: i64| RepoExtension { name: "X".into(), pkg: "p.x".into(), lang: "all".into(), code: 6, version: "1.6.6".into(), installed_code: installed, ..Default::default() };
    assert_eq!(AppState::ext_row_subtitle(&e(6), 0), "v1.6.6 · Multiple languages");
    assert_eq!(AppState::ext_row_subtitle(&e(4), 0), "v1.6.4 → v1.6.6 · Multiple languages");
    assert_eq!(AppState::ext_row_subtitle(&e(0), 0), "v1.6.6 · Multiple languages");
}

#[test]
fn the_alert_before_a_removal_is_a_title_and_the_two_buttons() {
    let mut st = page(true, &[5]);
    let e = st.repo_extensions[0].clone();
    st.ask_remove_extension(&e);
    let d = st.history_dialog.clone().unwrap();
    assert_eq!((d.title.as_str(), d.text.as_str(), d.go.as_str()), ("Remove Site 0?", "", "Remove"));
    // No room is kept for a sentence that is not there.
    let (b, _) = st.history_dialog_rects().unwrap();
    let with_a_line = super::glass_parts::dialog(st.width, st.height, 1, st.density).0;
    assert!(b.h < with_a_line.h, "box {} px high, a box with a line is {}", b.h, with_a_line.h);
}

#[test]
fn a_failed_remove_says_what_failed_and_that_nothing_changed() {
    let mut st = page(true, &[5]);
    st.confirm_remove_extension("p.site0");
    assert_eq!(remove_cmds(&st).len(), 1);
    st.on_extension_removed("p.site0", false, "the file is in use and could not be deleted");
    assert_eq!(st.toast_msg, "Couldn't remove Site 0. Nothing changed.");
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
fn a_site_that_answers_with_nothing_and_no_reason_says_so_in_a_few_words() {
    let mut st = page(true, &[5]);
    let db = MangaDb::open_in_memory().unwrap();
    let src = SourceInfo { id: 9, name: "MangaDex".into(), pkg_name: "p.site0".into(), lang: "en".into(), ..Default::default() };
    st.open_source(src);
    st.on_source_feed_loaded(9, 1, Vec::new(), false, None, &db);
    let (head, why) = st.browse_error_words().expect("words, not a blank page");
    assert_eq!(head, "MangaDex · English");
    assert_eq!(why, "No titles");
}

#[test]
fn a_source_whose_extension_is_gone_says_it_is_not_installed() {
    let mut st = page(true, &[5]);
    let db = MangaDb::open_in_memory().unwrap();
    st.open_source(SourceInfo { id: 9, name: "MangaDex".into(), pkg_name: "p.site0".into(), lang: "en".into(), ..Default::default() });
    st.on_source_feed_loaded(9, 1, Vec::new(), false, Some("This extension isn't installed any more".into()), &db);
    let (head, why) = st.browse_error_words().unwrap();
    assert_eq!(head, "Cannot open");
    assert_eq!(why, "Extension is not installed");
}

fn source_of(e: &RepoExtension) -> SourceInfo {
    SourceInfo { id: 5, name: "Weeb Central".into(), pkg_name: e.pkg.clone(), lang: "en".into(), ..Default::default() }
}

#[test]
fn open_right_after_an_install_goes_to_the_site_as_soon_as_the_list_of_sites_has_it() {
    let mut st = AppState::new(3.0);
    st.repo_extensions = vec![ext(0, 27)];
    st.tap_repo_extension(ext(0, 27));
    st.on_extension_installed(PKG, true, "27");
    // The row says Open now, but the list of installed sites has not come yet.
    let screen = st.screen.clone();
    st.tap_repo_extension(st.repo_extensions[0].clone());
    assert_eq!(st.screen, screen, "stays where it is, no search and no wrong message");
    assert_ne!(st.toast_msg, "Weeb Central is up to date");
    assert!(st.active_source.is_none());
    st.on_sources_loaded(vec![source_of(&ext(27, 27))]);
    assert_eq!(st.active_source.as_ref().map(|s| s.id), Some(5), "its list opens when the sites arrive");
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFeed { source_id: 5, .. })));
}

#[test]
fn a_list_of_sites_that_arrives_without_the_extension_says_it_has_no_site() {
    let mut st = AppState::new(3.0);
    st.repo_extensions = vec![ext(27, 27)];
    st.tap_repo_extension(ext(27, 27));
    st.on_sources_loaded(Vec::new());
    assert_eq!(st.toast_msg, "Weeb Central has no site to open");
    assert_ne!(st.screen, Screen::SourceBrowse);
    // And it is a one-time wait: a later list does not open anything by itself.
    st.on_sources_loaded(vec![source_of(&ext(27, 27))]);
    assert!(st.active_source.is_none());
}

#[test]
fn a_page_left_before_the_list_arrives_is_not_followed() {
    let mut st = AppState::new(3.0);
    st.repo_extensions = vec![ext(27, 27)];
    st.screen = Screen::Main(MainTab::Browse);
    st.tap_repo_extension(ext(27, 27));
    st.screen = Screen::Main(MainTab::Library);
    st.on_sources_loaded(vec![source_of(&ext(27, 27))]);
    assert!(st.active_source.is_none(), "the person went elsewhere");
}

#[test]
fn converted_build_updates_follow_checksums_only_at_equal_codes() {
    for (installed, code, own, listed, update) in [
        (5, 5, Some("old"), Some("new"), true),
        (5, 5, Some("same"), Some("same"), false),
        (5, 5, None, Some("new"), false),
        (5, 5, Some("old"), None, false),
        (5, 5, Some(""), Some("new"), false),
        (5, 5, Some("old"), Some(""), false),
        (5, 6, None, None, true),
        (6, 5, Some("old"), Some("new"), false),
    ] {
        let mut st = AppState::new(1.0);
        let mut e = ext(installed, code);
        e.installed_sha256 = own.map(str::to_string);
        e.unpacked_sha256 = listed.map(str::to_string);
        st.repo_extensions = vec![e.clone()];
        assert_eq!(e.has_update(), update);
        assert_eq!(st.extension_updates().len(), usize::from(update));
        assert_eq!(st.extensions_dot(), update);
        assert_eq!(st.browse_tab_label(BrowseSubTab::Extensions), if update { "Extensions 1" } else { "Extensions" });
        st.tap_repo_extension(e);
        assert_eq!(installs(&st), usize::from(update));
    }
}

#[test]
fn converted_build_is_updated_by_update_all_and_cleared_by_installed_file_report() {
    let mut st = AppState::new(1.0);
    let mut e = ext(5, 5);
    e.installed_version = e.version.clone();
    e.unpacked_sha256 = Some("new".into());
    st.repo_extensions = vec![e.clone()];
    st.on_installed_checksums([(PKG.to_string(), "old".to_string())].into_iter().collect());
    let view = st.extensions_view();
    assert!(view[0].0.has_update());
    assert_eq!(AppState::ext_row_subtitle(&st.repo_extensions[0], 0), format!("v{} · English", e.version));
    st.update_all_extensions();
    assert_eq!(installs(&st), 1);
    st.on_extension_installed(PKG, false, "network");
    assert_eq!(st.extension_updates().len(), 1);
    st.update_all_extensions();
    st.on_extension_installed(PKG, true, "5");
    // Only the installed file report can confirm which build took effect.
    st.on_installed_checksums([(PKG.to_string(), "new".to_string())].into_iter().collect());
    assert!(st.extension_updates().is_empty());
    assert!(!st.extensions_view()[0].0.has_update());
    st.merge_repo_extensions(vec![e]);
    assert!(st.extension_updates().is_empty());
    st.on_installed_checksums(Default::default());
    assert!(st.repo_extensions[0].installed_sha256.is_none());
}

#[test]
fn package_host_reports_leave_converted_checksums_absent() {
    let e: RepoExtension = serde_json::from_str(r#"{
        "name":"Site", "pkg":"p.site", "apk":"site.apk", "lang":"en",
        "code":5, "version":"1.5", "nsfw":0, "repo_base_url":"https://repo.example",
        "installed_code":5
    }"#).unwrap();
    assert!(e.installed_sha256.is_none());
    assert!(e.unpacked_sha256.is_none());
    assert!(!e.has_update());
    let mut st = AppState::new(1.0);
    st.repo_extensions = vec![e];
    st.on_installed_versions([("p.site".to_string(), 4)].into_iter().collect());
    assert_eq!(st.extension_updates().len(), 1);
    st.on_installed_versions([("p.site".to_string(), 5)].into_iter().collect());
    assert!(st.extension_updates().is_empty());
}

#[test]
fn converted_extensions_keep_wasm_over_apk_and_surface_ios_reasons() {
    let wasm = RepoExtension {
        name: "Asura Scans".into(),
        pkg: "eu.kanade.tachiyomi.extension.en.asurascans".into(),
        apk: "https://holo.example/asura.wasm.gz".into(),
        code: 106072,
        repo_base_url: "https://holo.example".into(),
        ..Default::default()
    };
    let apk = RepoExtension {
        name: "Asura Scans".into(),
        pkg: "eu.kanade.tachiyomi.extension.en.asurascans".into(),
        apk: "https://keiyoushi.example/asura.apk".into(),
        code: 106099,
        repo_base_url: "https://keiyoushi.example".into(),
        ..Default::default()
    };

    // On iOS (`converted_extensions = true`), `.apk` must never overwrite `.wasm(.gz)`.
    let mut ios = AppState::new(3.0);
    ios.converted_extensions = true;
    ios.merge_repo_extensions(vec![wasm.clone()]);
    ios.merge_repo_extensions(vec![apk.clone()]);
    assert_eq!(ios.repo_extensions.len(), 1);
    assert_eq!(ios.repo_extensions[0].apk, wasm.apk);

    // Reverse load order: `.wasm.gz` arriving after `.apk` replaces it.
    let mut ios2 = AppState::new(3.0);
    ios2.converted_extensions = true;
    ios2.merge_repo_extensions(vec![apk.clone()]);
    ios2.merge_repo_extensions(vec![wasm.clone()]);
    assert_eq!(ios2.repo_extensions[0].apk, wasm.apk);

    // On Android/Desktop (`converted_extensions = false`), `.apk` stays preferred over `.wasm`.
    let mut desk = AppState::new(1.0);
    desk.merge_repo_extensions(vec![apk.clone()]);
    desk.merge_repo_extensions(vec![wasm.clone()]);
    assert_eq!(desk.repo_extensions[0].apk, apk.apk);

    // On iOS, `.js` / `.js.gz` converted modules are treated identically to `.wasm`: they beat
    // `.apk` and upgrade older `.wasm` entries with lower version codes.
    let jsc = RepoExtension {
        apk: "https://holo.example/asura.js.gz".into(),
        code: 106073,
        ..wasm.clone()
    };
    ios.merge_repo_extensions(vec![jsc.clone()]);
    assert_eq!(ios.repo_extensions.len(), 1);
    assert_eq!(ios.repo_extensions[0].apk, jsc.apk);
    desk.merge_repo_extensions(vec![jsc]);
    assert_eq!(desk.repo_extensions[0].apk, apk.apk);

    // Actionable iOS install failure reasons are surfaced in the toast.
    ios.on_extension_installed("x.apk", false, "this extension has no iPhone version");
    assert_eq!(ios.toast_msg, "Couldn't install apk: no iPhone version. Nothing changed.");
    ios.on_extension_installed("x.wasm", false, "it needs a newer version of the app");
    assert_eq!(ios.toast_msg, "Couldn't install wasm: needs a newer app version. Nothing changed.");
}

#[test]
fn hybrid_android_accepts_both_apk_and_js_and_tracks_formats_separately() {
    let apk = RepoExtension {
        name: "MangaDex".into(),
        pkg: "eu.kanade.tachiyomi.extension.en.mangadex".into(),
        apk: "https://keiyoushi.example/mangadex.apk".into(),
        lang: "en".into(),
        version: "1.4.206".into(),
        code: 206,
        source_ids: vec![12345],
        repo_base_url: "https://keiyoushi.example".into(),
        ..Default::default()
    };
    let js = RepoExtension {
        name: "MangaDex".into(),
        pkg: "eu.kanade.tachiyomi.extension.en.mangadex".into(),
        apk: "https://holo.example/mangadex.js.gz".into(),
        lang: "en".into(),
        version: "1.4.205".into(),
        code: 205,
        source_ids: vec![12345],
        repo_base_url: "https://holo.example".into(),
        unpacked_sha256: Some("sha_new".into()),
        ..Default::default()
    };
    let wasm = RepoExtension {
        apk: "https://holo.example/mangadex.wasm.gz".into(),
        ..js.clone()
    };

    let mut st = AppState::new(3.0);
    st.hybrid_extensions = true;
    assert!(st.is_compatible_ext(&apk));
    assert!(st.is_compatible_ext(&js));
    assert!(!st.is_compatible_ext(&wasm), "retired wasm stays rejected on hybrid Android");

    st.merge_repo_extensions(vec![apk.clone(), js.clone(), wasm]);
    assert_eq!(st.repo_extensions.len(), 2, "both APK and JS entries coexist for the same pkg");

    // Installing the JS variant marks ONLY the JS row installed, not the APK row.
    st.on_hybrid_installed_versions(
        HashMap::new(),
        [(js.pkg.clone(), 205)].into_iter().collect(),
        [(js.pkg.clone(), "1.4.205".into())].into_iter().collect(),
        [(js.pkg.clone(), "sha_old".into())].into_iter().collect(),
    );
    let js_row = st.repo_extensions.iter().find(|e| AppState::is_js_ext(e)).unwrap();
    let apk_row = st.repo_extensions.iter().find(|e| !AppState::is_js_ext(e)).unwrap();
    assert_eq!(js_row.installed_code, 205);
    assert!(js_row.has_update(), "JS sha mismatch flags update on JS row only");
    assert_eq!(apk_row.installed_code, 0, "APK row stays uninstalled");
    assert!(!apk_row.has_update());

    // Subtitle distinguishes JS vs APK on hybrid Android.
    let sub_js = st.ext_row_subtitle_fit_for(js_row, 0, 500.0, &mut |s| s.len() as f32 * 6.0);
    let sub_apk = st.ext_row_subtitle_fit_for(apk_row, 0, 500.0, &mut |s| s.len() as f32 * 6.0);
    assert!(sub_js.ends_with("· JS"), "got {sub_js}");
    assert!(sub_apk.ends_with("· APK"), "got {sub_apk}");

    // When neither is installed and library needs source 12345, missing_extensions deduplicates
    // to a single entry (preferring JS for silent in-app install).
    st.on_hybrid_installed_versions(HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
    st.library.push(MangaItem { id: 1, source_id: 12345, title: "Test".into(), in_library: true, ..Default::default() });
    let missing = st.missing_extensions();
    assert_eq!(missing.len(), 1);
    assert!(AppState::is_js_ext(&missing[0].0));
}
