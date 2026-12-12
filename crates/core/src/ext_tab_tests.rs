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
fn a_row_says_the_language_in_words_with_its_version() {
    assert_eq!(AppState::ext_row_subtitle(&ext("Asura", "en", 0, 206), 0), "v1.4.206 · English");
    assert_eq!(AppState::ext_row_subtitle(&ext("Bato", "all", 0, 3), 0), "v1.4.3 · Multiple languages");
    assert_eq!(
        AppState::ext_row_subtitle(&ext("Asura", "en", 0, 206), 3),
        "Needed for 3 titles"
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

/// Taps row `name` of the list: `Some(true)` on its text button, `Some(false)` on its words.
fn tap_row(st: &mut AppState, name: &str, on_button: bool) {
    let filtered = st.filtered_repo_extensions();
    let idx = filtered.iter().position(|e| e.name == name).unwrap();
    let counts = if st.glass_page() { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
    let (fx, fw) = st.ext_item_frame(idx, counts);
    let row_top = st.ext_body_top() + st.ext_list_start() + st.ext_item_y(idx, counts);
    let (main, _) = st.ext_row_buttons(fx, fw, row_top, filtered[idx].installed_code > 0);
    let x = if on_button { main.x + main.w * 0.5 } else { fx + 60.0 * st.density };
    st.handle_tap(x, row_top + st.ext_row_dp() * st.density * 0.5, 0, &db());
}

#[test]
fn an_update_starts_only_from_its_button_not_from_the_rest_of_the_row() {
    for (w, desktop) in [(400.0, false), (1280.0, true)] {
        let mut st = state();
        st.desktop = desktop;
        st.width = w;
        st.window_width = w;
        st.fit_frame();
        // The row that has an update pending: its words open the extension, as on a current row.
        st.sources = vec![SourceInfo { id: 5, name: "Asura".into(), lang: "en".into(), pkg_name: st.repo_extensions[0].pkg.clone(), ..Default::default() }];
        tap_row(&mut st, "Asura", false);
        assert!(installs(&st).is_empty(), "width {w}: the name area started an update: {:?}", st.cmds);
        assert!(!st.ext_updating.contains(&st.repo_extensions[0].pkg), "width {w}");
        assert_eq!(st.screen, Screen::SourceBrowse, "it opened the extension");
        st.screen = Screen::Main(MainTab::Browse);
        st.back_stack.clear();
        st.browse_subtab = BrowseSubTab::Extensions;
        st.fit_frame();
        // The button starts it.
        tap_row(&mut st, "Asura", true);
        assert_eq!(installs(&st), vec![st.repo_extensions[0].pkg.clone()], "width {w}: the button updates");
        // A current row's words open it, as they did.
        st.cmds.clear();
        tap_row(&mut st, "Bato", false);
        assert!(installs(&st).is_empty(), "width {w}");
    }
}

#[test]
fn an_available_extension_installs_only_from_its_button_hit_area() {
    let mut st = state();
    let filtered = st.filtered_repo_extensions();
    let idx = filtered.iter().position(|e| e.name == "Dex").unwrap();
    let counts = if st.glass_page() { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
    let (fx, fw) = st.ext_item_frame(idx, counts);
    let row_top = st.ext_body_top() + st.ext_list_start() + st.ext_item_y(idx, counts);
    let (main, _) = st.ext_row_buttons(fx, fw, row_top, false);

    // The name/details area gives useful context and never starts a download.
    st.handle_tap(fx + 60.0 * st.density, row_top + st.ext_row_dp() * st.density * 0.5, 0, &db());
    assert!(installs(&st).is_empty());
    assert!(st.toast_msg.contains("Dex") && st.toast_msg.contains("Tap Install"), "{}", st.toast_msg);

    // The button's vertical hit padding matches the update button's 44 dp target.
    st.toast_msg.clear();
    st.handle_tap(main.x + main.w * 0.5, main.y - 3.0 * st.density, 0, &db());
    assert_eq!(installs(&st), vec![filtered[idx].pkg.clone()]);
}

#[test]
fn a_converted_build_uses_the_updates_strip_and_the_existing_row_button() {
    let mut st = state();
    let mut e = ext("Site", "en", 5, 5);
    e.installed_sha256 = Some("old".into());
    e.unpacked_sha256 = Some("current".into());
    st.repo_extensions = vec![e];
    st.fit_frame();
    assert!(st.ext_top_rows().iter().any(|(_, _, row)| *row == ExtRow::Updates));
    tap_row(&mut st, "Site", true);
    assert_eq!(installs(&st), vec![st.repo_extensions[0].pkg.clone()]);
    assert!(st.ext_updating.contains(&st.repo_extensions[0].pkg));
}
