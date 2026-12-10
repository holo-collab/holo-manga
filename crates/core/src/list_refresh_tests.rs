use super::*;

fn state() -> AppState {
    let mut st = AppState::new(1.0);
    st.repos = vec![ExtensionRepo { url: "https://list.example/index.json".into(), ..Default::default() }];
    st
}

fn entry() -> RepoExtension {
    RepoExtension { pkg: "test.reader".into(), name: "Reader".into(), lang: "en".into(), code: 2,
        version: "current".into(), unpacked_sha256: Some("published".into()),
        repo_base_url: "https://list.example".into(), ..Default::default() }
}

fn fetches(st: &AppState) -> usize {
    st.cmds.iter().filter(|c| matches!(c, AppCmd::FetchRepoIndex { .. })).count()
}

#[test]
fn cached_checksums_and_update_offers_survive_relaunch() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = state();
    db.add_repo(&st.repos[0].url, "List").unwrap();
    let url = st.repos[0].url.clone();
    st.on_repo_list_loaded(&url, vec![entry()], &db, 100);
    let mut relaunched = AppState::new(1.0);
    relaunched.load_from_db(&db);
    relaunched.on_installed_versions(HashMap::from([("test.reader".into(), 2)]));
    relaunched.on_installed_checksums(HashMap::from([("test.reader".into(), "installed".into())]));
    assert_eq!(relaunched.repo_extensions[0].unpacked_sha256.as_deref(), Some("published"));
    assert_eq!(relaunched.repo_extensions[0].code, 2);
    assert_eq!(relaunched.repo_extensions[0].version, "current");
    assert_eq!(relaunched.repo_extensions[0].installed_sha256.as_deref(), Some("installed"));
    assert_eq!(relaunched.extension_updates().len(), 1);
    assert!(relaunched.extensions_dot());
}

#[test]
fn first_open_fetches_once_even_with_fresh_cached_rows() {
    let mut st = state();
    st.repo_extensions = vec![entry()];
    st.open_extensions_tab();
    st.open_extensions_tab();
    assert_eq!(fetches(&st), 1);
    st.on_setup_repo_loaded("https://list.example/index.json", None);
    st.refresh_repo_lists(AppState::repo_now(), false);
    assert_eq!(fetches(&st), 1);
}

#[test]
fn freshness_and_failure_backoff_keep_rows_and_page_state() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = state();
    let url = st.repos[0].url.clone();
    st.refresh_repo_lists(100, false);
    st.on_repo_list_loaded(&url, vec![entry()], &db, 100);
    st.on_setup_repo_loaded(&url, None);
    st.cmds.clear();
    st.refresh_repo_lists(101, false);
    assert_eq!(fetches(&st), 0);
    st.settings.auto_update_hours = 12;
    let stale = 100 + 12 * 3600;
    st.scroll_y = 80.0;
    st.ext_query = "Reader".into();
    st.refresh_repo_lists(stale, false);
    assert_eq!(fetches(&st), 1);
    assert_eq!(st.repo_extensions.len(), 1);
    st.on_setup_repo_loaded(&url, Some("offline".into()));
    st.refresh_repo_lists(stale + 1, false);
    assert_eq!(fetches(&st), 1);
    assert_eq!(st.repo_extensions.len(), 1);
    st.refresh_repo_lists(stale + 3600, false);
    assert_eq!(fetches(&st), 2);
    let mut updated = entry();
    updated.unpacked_sha256 = Some("replacement".into());
    st.on_repo_list_loaded(&url, vec![updated], &db, stale + 3600);
    st.on_setup_repo_loaded(&url, None);
    assert_eq!(st.scroll_y, 80.0);
    assert_eq!(st.ext_query, "Reader");
    assert_eq!(st.repo_extensions[0].unpacked_sha256.as_deref(), Some("replacement"));
}

#[test]
fn incognito_defers_automatic_lists() {
    let mut st = state();
    st.settings.incognito_mode = true;
    st.refresh_repo_lists(100, false);
    assert_eq!(fetches(&st), 0);
    st.settings.incognito_mode = false;
    st.refresh_repo_lists(101, false);
    assert_eq!(fetches(&st), 1);
}

#[test]
fn explicit_refresh_shares_the_per_list_inflight_guard() {
    let mut st = state();
    st.repos.push(ExtensionRepo { url: "https://other.example/index.json".into(), ..Default::default() });
    st.refresh_repo_lists(100, false);
    st.refresh_repo_lists(100, true);
    assert_eq!(fetches(&st), 2);
    st.on_setup_repo_loaded("https://list.example/index.json", Some("offline".into()));
    st.refresh_repo_lists(101, true);
    assert_eq!(fetches(&st), 3);
}

#[test]
fn refreshed_checksum_updates_the_section_and_badge() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = state();
    let url = st.repos[0].url.clone();
    st.on_installed_versions(HashMap::from([("test.reader".into(), 2)]));
    st.on_installed_checksums(HashMap::from([("test.reader".into(), "published".into())]));
    st.on_repo_list_loaded(&url, vec![entry()], &db, 100);
    assert!(st.extension_updates().is_empty());
    assert!(!st.extensions_dot());
    st.ext_lang_filter = "ALL".into();
    st.ext_query = "Reader".into();
    st.scroll_y = 80.0;
    st.refresh_repo_lists(101, false);
    assert_eq!(st.filtered_repo_extensions().len(), 1);
    let mut updated = entry();
    updated.unpacked_sha256 = Some("replacement".into());
    st.on_repo_list_loaded(&url, vec![updated], &db, 101);
    st.on_setup_repo_loaded(&url, None);
    assert_eq!(st.extension_updates().len(), 1);
    assert!(st.extensions_dot());
    assert_eq!(st.filtered_repo_extensions().len(), 1);
    assert_eq!(st.ext_query, "Reader");
    assert_eq!(st.scroll_y, 80.0);
}
