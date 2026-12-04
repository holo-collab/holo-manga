//! Browse > Sources: one row per site with its languages as chips, the last used site and
//! pinned sites on top, a pin on every row, and "Add more sources" at the end.

use super::*;

fn src(id: i64, name: &str, lang: &str) -> SourceInfo {
    SourceInfo { id, name: name.into(), lang: lang.into(), supports_latest: true, configurable: true, ..Default::default() }
}

fn browse() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.sources = vec![src(1, "MangaDex", "en"), src(2, "MangaDex", "all"), src(3, "Asura Scans", "en"), src(4, "Cubari", "en")];
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Sources;
    (db, st)
}

fn names(st: &AppState) -> Vec<String> {
    st.source_rows()
        .into_iter()
        .map(|(_, _, r)| match r {
            SourceRow::Header(h) => format!("# {h}"),
            SourceRow::Site(ids) => st.sources.iter().find(|s| s.id == ids[0]).unwrap().name.clone(),
            SourceRow::AddMore => "+".into(),
        })
        .collect()
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn row_rect(st: &AppState, name: &str) -> (usize, Rect) {
    let i = names(st).iter().position(|n| n == name).unwrap();
    let (y, h, _) = st.source_rows()[i].clone();
    (i, Rect::new(st.content_left(), st.sources_list_top() + y, st.content_width(), h))
}

#[test]
fn one_row_per_site() {
    let (_db, st) = browse();
    assert_eq!(names(&st), ["# English (3)", "Asura Scans", "Cubari", "MangaDex", "+"]);
}

#[test]
fn languages_are_chips_that_open_that_language() {
    let (db, mut st) = browse();
    let (i, _) = row_rect(&st, "MangaDex");
    let chips = st.source_chips(i);
    assert_eq!(chips.iter().map(|(_, l, _)| l.as_str()).collect::<Vec<_>>(), ["EN", "ALL"]);
    let (r, _, id) = chips[1].clone();
    assert_eq!(id, Some(2));
    tap(&mut st, &db, r);
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert_eq!(st.active_source.as_ref().unwrap().id, 2);
}

#[test]
fn the_row_opens_the_site_and_it_goes_on_top() {
    let (db, mut st) = browse();
    let (_, r) = row_rect(&st, "MangaDex");
    tap(&mut st, &db, Rect::new(r.x + 200.0, r.y, 1.0, r.h * 0.4));
    assert_eq!(st.active_source.as_ref().unwrap().id, 1, "English first");
    assert_eq!(db.load_settings().recent_sources.first(), Some(&1), "remembered");
    st.handle_back(&db);
    assert_eq!(names(&st), ["# Last used", "MangaDex", "# English (2)", "Asura Scans", "Cubari", "+"]);
}

#[test]
fn the_pin_keeps_a_site_on_top() {
    let (db, mut st) = browse();
    let (i, _) = row_rect(&st, "Cubari");
    let pin = st.source_buttons(i).into_iter().find(|(_, b)| *b == SourceButton::Pin).unwrap().0;
    tap(&mut st, &db, pin);
    assert_eq!(st.toast_msg, "Pinned Cubari to the top");
    assert_eq!(db.load_settings().pinned_sources, [4]);
    assert_eq!(names(&st), ["# Pinned", "Cubari", "# English (2)", "Asura Scans", "MangaDex", "+"]);
    let (i, _) = row_rect(&st, "Cubari");
    let pin = st.source_buttons(i).into_iter().find(|(_, b)| *b == SourceButton::Pin).unwrap().0;
    tap(&mut st, &db, pin);
    assert_eq!(st.toast_msg, "Unpinned Cubari");
    assert!(st.settings.pinned_sources.is_empty());
}

#[test]
fn the_cog_opens_the_site_settings() {
    let (db, mut st) = browse();
    let (i, _) = row_rect(&st, "Asura Scans");
    let cog = st.source_buttons(i).into_iter().find(|(_, b)| *b == SourceButton::Settings).unwrap().0;
    tap(&mut st, &db, cog);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenSourceSettings { source_id: 3 })));
}

#[test]
fn add_more_sources_opens_extensions() {
    let (db, mut st) = browse();
    let (_, r) = row_rect(&st, "+");
    tap(&mut st, &db, r);
    assert_eq!(st.browse_subtab, BrowseSubTab::Extensions);
}

#[test]
fn pin_and_cog_say_what_they_do_under_the_pointer() {
    let (_db, mut st) = browse();
    st.desktop = true;
    let (i, _) = row_rect(&st, "Cubari");
    let spots = st.hover_spots();
    let tip = |b: SourceButton| {
        let r = st.source_buttons(i).into_iter().find(|(_, k)| *k == b).unwrap().0;
        spots.iter().find(|s| s.rect == r).map(|s| s.tip)
    };
    assert_eq!(tip(SourceButton::Pin), Some("Pin to the top"));
    assert_eq!(tip(SourceButton::Settings), Some("Site settings"));
    assert_eq!(tip(SourceButton::Latest), Some("Newest titles"));
}

#[test]
fn many_languages_fold_into_a_more_chip() {
    let (db, mut st) = browse();
    st.settings.source_langs.clear();
    let langs = ["en", "all", "ar", "ca", "ceb", "cs", "da", "de", "es", "fr", "ja", "ko"];
    for (n, l) in langs.iter().enumerate() {
        st.sources.push(src(100 + n as i64, "Hitomi", l));
    }
    let (i, _) = row_rect(&st, "Hitomi");
    let chips = st.source_chips(i);
    let first_button = st.source_buttons(i).iter().map(|(r, _)| r.x).fold(f32::MAX, f32::min);
    assert!(chips.iter().all(|(r, _, _)| r.x + r.w <= first_button), "chips stop before the buttons");
    let (more, label, act) = chips.last().cloned().unwrap();
    assert_eq!(act, None);
    assert_eq!(label, format!("+{}", langs.len() - (chips.len() - 1)));
    let h0 = st.source_rows()[i].1;
    tap(&mut st, &db, more);
    let chips = st.source_chips(i);
    assert_eq!(chips.len(), langs.len() + 1, "every language, then Less");
    assert_eq!(chips.last().unwrap().1, "Less");
    assert!(st.source_rows()[i].1 > h0, "the row grows to hold them");
    assert_eq!(st.screen, Screen::Main(MainTab::Browse), "nothing opened");
    let less = chips.last().unwrap().0;
    tap(&mut st, &db, less);
    assert_eq!(st.source_rows()[i].1, h0);
}

#[test]
fn site_results_follow_the_library_layout() {
    // With "Comfort" picked for the Library, titles go under the covers in site results
    // too, and tapping a title opens that series.
    let (db, mut st) = browse();
    st.settings.library_display = LibraryDisplay::ComfortableGrid;
    let src0 = st.sources[0].clone();
    st.open_source_with_feed(src0, BrowseFeed::Popular);
    st.browse_loading = false;
    st.browse_items = (0..6).map(|i| MangaItem { source_id: 1, url: format!("/m{i}"), title: format!("Title {i}"), ..Default::default() }).collect();
    assert!(st.browse_comfortable());
    let grid_top = st.header_bottom() + st.browse_bar_h();
    let card = st.grid_card_rect(0, grid_top, true);
    let g = st.grid_metrics(true);
    let label_y = card.y + g.cover_h + g.below * 0.5;
    tap(&mut st, &db, Rect::new(card.x + card.w * 0.5, label_y, 1.0, 1.0));
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().title, "Title 0");
}

#[test]
fn the_loading_footer_sits_under_the_last_title() {
    let (_db, mut st) = browse();
    st.settings.library_display = LibraryDisplay::ComfortableGrid;
    st.browse_items = (0..3).map(|i| MangaItem { url: format!("/m{i}"), ..Default::default() }).collect();
    let card = st.grid_card_rect(2, 0.0, true);
    assert!(st.browse_footer_y(0.0) >= card.y + card.h + st.grid_metrics(true).below);
}

#[test]
fn filter_is_a_button_apart_from_the_feed_tabs() {
    let (db, mut st) = browse();
    let src0 = st.sources[0].clone();
    st.open_source_with_feed(src0, BrowseFeed::Popular);
    let (popular, latest, filter) = st.browse_bar_parts();
    assert!(popular.x + popular.w <= latest.x && latest.x + latest.w < filter.x, "two tabs, then the button");
    tap(&mut st, &db, latest);
    assert_eq!(st.browse_feed, BrowseFeed::Latest);
    tap(&mut st, &db, popular);
    assert_eq!(st.browse_feed, BrowseFeed::Popular);
    tap(&mut st, &db, filter);
    assert_eq!(st.screen, Screen::SourceFilters, "Filter opens the filters");
}

#[test]
fn the_extensions_tab_counts_waiting_updates() {
    let (_db, mut st) = browse();
    let ext = |pkg: &str, code: i64, installed: i64, kind: i32| RepoExtension { pkg: pkg.into(), code, installed_code: installed, kind, ..Default::default() };
    st.repo_extensions = vec![ext("a", 5, 4, 0), ext("b", 5, 5, 0), ext("c", 3, 0, 0), ext("d", 9, 2, 0), ext("e", 9, 2, 1)];
    assert_eq!(st.browse_tab_label(BrowseSubTab::Extensions), "Extensions 2", "manga side: a and d");
    assert_eq!(st.browse_tab_label(BrowseSubTab::Sources), "Sources");
    st.repo_extensions.clear();
    assert_eq!(st.browse_tab_label(BrowseSubTab::Extensions), "Extensions");
}

#[test]
fn each_side_keeps_its_own_last_used() {
    let (db, mut st) = browse();
    st.sources.push(SourceInfo { id: 50, name: "AnimeSite".into(), lang: "en".into(), kind: 1, ..Default::default() });
    st.settings.media_kind = MediaKind::Anime;
    let (_, r) = row_rect(&st, "AnimeSite");
    tap(&mut st, &db, Rect::new(r.x + 200.0, r.y, 1.0, r.h * 0.4));
    st.handle_back(&db);
    st.settings.media_kind = MediaKind::Manga;
    let (_, r) = row_rect(&st, "Cubari");
    tap(&mut st, &db, Rect::new(r.x + 200.0, r.y, 1.0, r.h * 0.4));
    st.handle_back(&db);
    assert_eq!(names(&st)[..2], ["# Last used", "Cubari"]);
    st.settings.media_kind = MediaKind::Anime;
    assert_eq!(names(&st)[..2], ["# Last used", "AnimeSite"], "the anime side still has its own");
}

#[test]
fn a_fresh_install_hides_adult_sources() {
    let db = MangaDb::open_in_memory().unwrap();
    assert!(!db.load_settings().show_nsfw_sources, "off until asked for");
    let mut s = db.load_settings();
    s.show_nsfw_sources = true;
    db.save_settings(&s).unwrap();
    assert!(db.load_settings().show_nsfw_sources, "an install that chose keeps its choice");
}

#[test]
fn adult_sources_the_library_uses_stay_visible() {
    let (_db, mut st) = browse();
    st.settings.show_nsfw_sources = false;
    st.sources.push(SourceInfo { id: 60, name: "Adult".into(), lang: "en".into(), is_nsfw: true, ..Default::default() });
    st.sources.push(SourceInfo { id: 61, name: "Adult Two".into(), lang: "en".into(), is_nsfw: true, ..Default::default() });
    st.library = vec![MangaItem { source_id: 60, title: "Restored".into(), in_library: true, ..Default::default() }];
    let shown: Vec<String> = st.filtered_sources().into_iter().map(|s| s.name).collect();
    assert!(shown.contains(&"Adult".to_string()), "the library reads from it");
    assert!(!shown.contains(&"Adult Two".to_string()));
}

#[test]
fn a_site_the_extension_list_calls_all_ages_shows_even_if_its_files_say_18_plus() {
    // MangaDex marks itself 18+ inside its files while the list marks it for all ages;
    // hiding it right after installing it from that list makes it look broken.
    let (_db, mut st) = browse();
    st.settings.show_nsfw_sources = false;
    st.sources.push(SourceInfo { id: 70, name: "FlaggedDex".into(), lang: "en".into(), is_nsfw: true, pkg_name: "eu.kanade.tachiyomi.extension.all.mangadex".into(), ..Default::default() });
    st.sources.push(SourceInfo { id: 71, name: "Adult".into(), lang: "en".into(), is_nsfw: true, pkg_name: "eu.kanade.tachiyomi.extension.en.adult".into(), ..Default::default() });
    st.repo_extensions = vec![
        RepoExtension { pkg: "eu.kanade.tachiyomi.extension.all.mangadex".into(), nsfw: 0, ..Default::default() },
        RepoExtension { pkg: "eu.kanade.tachiyomi.extension.en.adult".into(), nsfw: 1, ..Default::default() },
    ];
    let shown: Vec<String> = st.filtered_sources().into_iter().map(|s| s.name).collect();
    assert!(shown.contains(&"FlaggedDex".to_string()));
    assert!(!shown.contains(&"Adult".to_string()));
}

#[test]
fn the_extension_lists_verdict_is_remembered_for_the_next_start() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    let flagged = SourceInfo { id: 70, name: "FlaggedDex".into(), lang: "en".into(), is_nsfw: true, pkg_name: "pkg.flagged".into(), ..Default::default() };
    st.on_sources_loaded(vec![flagged.clone()]);
    st.merge_repo_extensions(vec![RepoExtension { pkg: "pkg.flagged".into(), nsfw: 0, ..Default::default() }]);
    st.save_settings_if_changed(&db);

    // Next start: the list hasn't been fetched yet.
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    st.on_sources_loaded(vec![flagged]);
    let shown: Vec<String> = st.filtered_sources().into_iter().map(|s| s.name).collect();
    assert!(shown.contains(&"FlaggedDex".to_string()));
}

#[test]
fn the_anime_side_offers_the_address_box_when_only_a_manga_list_is_added() {
    let (db, mut st) = browse();
    st.browse_subtab = BrowseSubTab::Extensions;
    st.repos = vec![ExtensionRepo { id: 1, url: "https://k/repo/index.min.json".into(), name: "k".into() }];
    st.repo_extensions = vec![RepoExtension { pkg: "m".into(), repo_base_url: "https://k/repo".into(), kind: 0, ..Default::default() }];
    let has_box = |st: &AppState| st.ext_top_rows().iter().any(|(_, _, r)| matches!(r, ExtRow::RepoCard));
    assert!(!has_box(&st), "the manga side already has its list");
    st.set_media_kind(MediaKind::Anime, &db);
    assert!(has_box(&st), "no anime list yet: show where to paste one");
    st.repo_extensions.push(RepoExtension { pkg: "a".into(), repo_base_url: "https://a/repo".into(), kind: 1, ..Default::default() });
    st.repos.push(ExtensionRepo { id: 2, url: "https://a/repo/index.min.json".into(), name: "a".into() });
    assert!(!has_box(&st));
}

#[test]
fn an_empty_search_says_when_the_match_is_a_hidden_18_plus_site() {
    let (db, mut st) = browse();
    st.set_media_kind(MediaKind::Anime, &db);
    st.browse_subtab = BrowseSubTab::Extensions;
    st.repo_extensions = vec![
        RepoExtension { name: "AnimePahe".into(), pkg: "a.animepahe".into(), nsfw: 1, kind: 1, ..Default::default() },
        RepoExtension { name: "AniZone".into(), pkg: "a.anizone".into(), kind: 1, ..Default::default() },
    ];
    st.ext_query = "animepahe".into();
    assert!(st.filtered_repo_extensions().is_empty());
    let why = st.ext_empty_reason().unwrap();
    assert!(why.contains("AnimePahe") && why.contains("18+") && why.contains("Settings"), "{why}");
    st.ext_query = "nothing".into();
    assert_eq!(st.ext_empty_reason().unwrap(), "No extension's name matches \"nothing\".");
    st.ext_query = "anizone".into();
    assert_eq!(st.ext_empty_reason(), None, "a list with rows needs no reason");
}

#[test]
fn the_empty_list_reason_is_not_covered_by_the_repositories_row() {
    let (_db, mut st) = browse();
    st.browse_subtab = BrowseSubTab::Extensions;
    st.repo_extensions = vec![RepoExtension { name: "MangaDex".into(), pkg: "m".into(), ..Default::default() }];
    st.ext_query = "nothing".into();
    let d = st.density;
    assert!(st.ext_manage_row_y(0) >= st.ext_list_start() + 56.0 * d, "room for the sentence");
}

#[test]
fn a_lists_repo_json_is_kept_for_backups() {
    let (db, mut st) = browse();
    let url = "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.json";
    st.on_repo_meta(url, r#"{"meta":{"name":"Keiyoushi","website":"https://keiyoushi.github.io","signingKeyFingerprint":"9add"}}"#, &db);
    assert_eq!(db.repo_metas().get("https://raw.githubusercontent.com/keiyoushi/extensions/repo").map(|m| m.signing_key.as_str()), Some("9add"));
    st.on_repo_meta(url, "404: Not Found", &db);
    assert_eq!(db.repo_metas().len(), 1, "a failed fetch keeps what was known");
    assert_eq!(repo_meta_url(url), "https://raw.githubusercontent.com/keiyoushi/extensions/repo/repo.json");
}

/// A backup puts manga lists where Mihon keeps them and anime lists where Aniyomi does, so the
/// side a list serves is saved once its extensions are known.
#[test]
fn a_loaded_list_remembers_which_side_it_serves() {
    let (db, mut st) = browse();
    let manga = "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.json";
    let anime = "https://raw.githubusercontent.com/yuzono/anime-repo/repo/index.min.json";
    let waiting = "https://example.org/repo/index.min.json";
    for url in [manga, anime, waiting] {
        db.add_repo(url, "").unwrap();
    }
    st.repos = db.list_repos().unwrap();
    let ext = |pkg: &str, url: &str, kind: i32| RepoExtension { pkg: pkg.into(), repo_base_url: repo_base(url).into(), kind, ..Default::default() };
    st.merge_repo_extensions(vec![ext("a", manga, 0), ext("b", anime, 1)]);
    st.remember_repo_sides(&db);
    let sides = db.repo_sides();
    assert_eq!((sides[manga], sides[anime], sides[waiting]), (1, 2, 0), "a list not loaded yet stays unknown");
}
