//! The empty pages: one tile, one 17 line, one grey 15 line and at most one 44 grey button,
//! the same part on Library, Updates, History and Browse, drawn and tapped on the same
//! rectangles.

use super::*;
use glass_parts as gp;

const W: f32 = 1080.0;
const H: f32 = 2532.0;

fn phone(look: Look, tab: MainTab) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.screen = Screen::Main(tab);
    st.cmds.clear();
    (db, st)
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

#[test]
fn updates_with_nothing_new_says_so_and_offers_a_check() {
    let (_db, mut st) = phone(Look::Modern, MainTab::Updates);
    st.library.push(MangaItem::default());
    assert_eq!(st.updates_empty_page().unwrap().title, "Check for new chapters");
    st.updates_checked_ms = 1000;
    let p = st.updates_empty_page().expect("no updates: the empty page");
    assert_eq!(p.title, "No new chapters");
    assert!(p.text.is_empty() && p.layout.text.h == 0.0, "a heading and a button; no sentence");
    assert_eq!(p.button.as_deref(), Some("Check now"));
}

#[test]
fn the_anime_side_of_updates_talks_about_episodes() {
    let (db, mut st) = phone(Look::Modern, MainTab::Updates);
    st.set_media_kind(MediaKind::Anime, &db);
    assert_eq!(st.updates_empty_page().unwrap().title, "Add anime to see updates");
    st.library.push(MangaItem { kind: 1, ..Default::default() });
    assert_eq!(st.updates_empty_page().unwrap().title, "Check for new episodes");
    st.updates_checked_ms = 1000;
    assert_eq!(st.updates_empty_page().unwrap().title, "No new episodes");
}

#[test]
fn updates_with_rows_has_no_empty_page() {
    let (_db, mut st) = phone(Look::Modern, MainTab::Updates);
    st.updates = vec![UpdateEntry { manga_title: "A".into(), chapter_name: "Chapter 1".into(), ..Default::default() }];
    assert!(st.updates_empty_page().is_none());
}

#[test]
fn history_with_nothing_read_says_so() {
    let (_db, mut st) = phone(Look::Modern, MainTab::History);
    let p = st.history_empty_page().expect("no history: the empty page");
    assert_eq!(p.title, "Nothing read yet");
    assert_eq!(p.button.as_deref(), Some("Open Library"));
}

#[test]
fn history_on_the_anime_side_says_watched() {
    let (db, mut st) = phone(Look::Modern, MainTab::History);
    st.set_media_kind(MediaKind::Anime, &db);
    assert_eq!(st.history_empty_page().unwrap().title, "Nothing watched yet");
}

#[test]
fn browse_with_no_sources_says_so_and_has_the_extensions_button() {
    let (_db, st) = phone(Look::Modern, MainTab::Browse);
    let p = st.browse_empty_page().expect("no sources: the empty page");
    assert_eq!(p.title, "No sources yet");
    assert_eq!(p.button.as_deref(), Some("Extensions"));
}

#[test]
fn browse_with_a_source_has_no_empty_page() {
    let (_db, mut st) = phone(Look::Modern, MainTab::Browse);
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.settings.source_langs = vec!["en".into()];
    assert!(st.browse_empty_page().is_none());
}

#[test]
fn browse_with_only_local_source_offers_import_and_add_source() {
    let (db, mut st) = phone(Look::Modern, MainTab::Browse);
    st.sources = vec![SourceInfo { id: LOCAL_SOURCE_ID, name: "Local source".into(), is_local: true, ..Default::default() }];
    let p = st.browse_empty_page().expect("the local source row becomes an import call to action");
    assert_eq!(p.title, "Import your comics");
    assert_eq!(p.button.as_deref(), Some(if cfg!(target_os = "ios") { "Import files" } else { "Choose folder" }));
    assert_eq!(p.second_button.as_deref(), Some("Add source"));
    tap_rect(&mut st, &db, p.layout.open);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickLocalFolder)));
    let p = st.browse_empty_page().unwrap();
    tap_rect(&mut st, &db, p.layout.second);
    assert_eq!(st.browse_subtab, BrowseSubTab::Extensions);
}

#[test]
fn browse_with_only_local_novels_places_empty_state_below_card() {
    let (db, mut st) = phone(Look::Modern, MainTab::Browse);
    st.width = 1080.0;
    st.height = 2160.0;
    st.density = 3.0;
    st.set_media_kind(MediaKind::Novel, &db);
    st.sources = vec![SourceInfo {
        id: crate::model::LOCAL_NOVEL_SOURCE_ID,
        name: "Local novels".into(),
        is_local: true,
        kind: MediaKind::Novel.as_i32(),
        ..Default::default()
    }];
    let list_h = st.source_cells_cached().iter().map(|c| c.y + c.h).fold(0.0f32, f32::max);
    let card_bottom = st.sources_list_top() + list_h;
    let p = st.browse_empty_page().expect("local novel empty page");
    assert_eq!(p.title, "Import your novels");
    assert!(
        p.layout.icon.y >= card_bottom,
        "empty state icon y={} overlaps local novels card bottom={card_bottom}",
        p.layout.icon.y
    );
}

#[test]
fn empty_local_source_explains_import_and_manual_rescan() {
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = phone(look, MainTab::Browse);
        st.screen = Screen::SourceBrowse;
        st.active_source = Some(SourceInfo { id: LOCAL_SOURCE_ID, name: "Local source".into(), is_local: true, ..Default::default() });
        let p = st.local_empty_page().expect("empty local source has its own page");
        assert_eq!(p.title, "No comics here yet");
        assert_eq!(p.button.as_deref(), Some(if cfg!(target_os = "ios") { "Import files" } else { "Choose folder" }));
        assert_eq!(p.second_button.as_deref(), Some("Rescan"));
        assert!(st.local_empty_tap(p.layout.open.x + p.layout.open.w * 0.5, p.layout.open.y + p.layout.open.h * 0.5));
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickLocalFolder)));
        let p = st.local_empty_page().unwrap();
        assert!(st.local_empty_tap(p.layout.second.x + p.layout.second.w * 0.5, p.layout.second.y + p.layout.second.h * 0.5));
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFeed { source_id: LOCAL_SOURCE_ID, .. })));
    }
}

#[test]
fn a_search_that_finds_no_source_is_not_called_no_sources_yet() {
    let (_db, mut st) = phone(Look::Modern, MainTab::Browse);
    st.sources = vec![SourceInfo { id: 5, name: "Alpha".into(), lang: "en".into(), ..Default::default() }];
    st.settings.source_langs = vec!["en".into()];
    st.source_query = "zzz".into();
    let p = st.browse_empty_page().expect("nothing matches");
    assert_eq!(p.title, "Nothing matches");
    assert_eq!(p.button, None);
}

#[test]
fn every_empty_page_is_laid_out_by_the_same_part() {
    for look in [Look::Modern, Look::Classic] {
        let (_d1, up) = phone(look, MainTab::Updates);
        let (_d2, hi) = phone(look, MainTab::History);
        let (_d3, br) = phone(look, MainTab::Browse);
        let (_d4, li) = phone(look, MainTab::Library);
        let d = 3.0;
        let a = up.updates_empty_page().unwrap().layout;
        let b = hi.history_empty_page().unwrap().layout;
        let c = br.browse_empty_page().unwrap().layout;
        let modern = true; // Classic has the same places as Modern
        for e in [a, b, c] {
            // Modern: the kit's circle (56) and wide capsules at the bottom; Classic: a 64 tile.
            let icon = if modern { 56.0 } else { 64.0 };
            assert!((e.icon.w - icon * d).abs() < 0.01 && (e.icon.h - icon * d).abs() < 0.01, "{look:?}: the symbol's {icon} dp shape");
            assert!((e.title.h - 21.0 * d).abs() < 0.01, "{look:?}: the 17 line sits in 21");
            assert!(e.icon.x + e.icon.w * 0.5 - (up.content_left() + up.content_width() * 0.5) < 0.01, "{look:?}: centred");
            let want = if modern { gp::BTN_MAIN_DP * d } else { ui_parts::button_h_dp(ui_parts::ButtonSize::Standard, false) * d };
            assert!((e.open.h - want).abs() < 0.01, "{look:?}: the one button, {} vs {}", e.open.h, want);
            if e.second.h > 0.0 {
                assert!((e.second.h - want).abs() < 0.01, "{look:?}: a second button is the same size");
            }
            {
                let bar = up.bottom_bar_top();
                assert!(e.second.y + e.second.h.max(e.open.h) <= bar, "the block ends above the bar");
                assert!((e.open.x - (up.content_left() + 16.0 * d)).abs() < 0.01 && (e.open.w - (up.content_width() - 32.0 * d)).abs() < 0.01, "a wide capsule");
                assert!(e.text.y + e.text.h < e.open.y, "the words are above the buttons");
                assert!((e.open.y - (e.text.y + e.text.h + 24.0 * d)).abs() < 0.01, "{look:?}: 24 under the words");
            }
        }
        if look == Look::Modern {
            // The Library's page is the same part with its two buttons: the main one first.
            let l = li.empty_library_layout().expect("an empty library");
            assert!((l.icon.w - 56.0 * d).abs() < 0.01 && (l.title.h - 21.0 * d).abs() < 0.01);
            assert!((l.open.h - gp::BTN_MAIN_DP * d).abs() < 0.01 && (l.second.h - gp::BTN_MAIN_DP * d).abs() < 0.01);
            assert!((l.second.y - (l.open.y + l.open.h + 12.0 * d)).abs() < 0.01, "the main action first");
        }
    }
}

#[test]
fn the_button_taps_on_the_rectangle_it_is_drawn_in() {
    // Browse: Extensions opens the extensions page.
    let (db, mut st) = phone(Look::Modern, MainTab::Browse);
    let r = st.browse_empty_page().unwrap().layout.open;
    tap_rect(&mut st, &db, Rect::new(r.x, r.y - 20.0, r.w, 10.0));
    assert_ne!(st.browse_subtab, BrowseSubTab::Extensions, "above the button does nothing");
    tap_rect(&mut st, &db, r);
    assert_eq!(st.browse_subtab, BrowseSubTab::Extensions);

    // History: Open Library goes to the Library.
    let (db, mut st) = phone(Look::Modern, MainTab::History);
    let r = st.history_empty_page().unwrap().layout.open;
    tap_rect(&mut st, &db, r);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));

    // Updates with no saved titles leads to Browse.
    let (db, mut st) = phone(Look::Modern, MainTab::Updates);
    let r = st.updates_empty_page().unwrap().layout.open;
    tap_rect(&mut st, &db, r);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    assert!(st.lib_sync.is_none());
}

#[test]
fn check_now_starts_the_same_check_as_pulling_down() {
    let (db, mut st) = phone(Look::Modern, MainTab::Updates);
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    let _ = m;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.load_from_db(&db);
    st.settings.setup_done = true;
    st.cmds.clear();
    let r = st.updates_empty_page().unwrap().layout.open;
    tap_rect(&mut st, &db, r);
    assert!(st.lib_sync.is_some(), "the check started");
}

#[test]
fn browse_with_no_sources_also_offers_read_my_own_files() {
    let (db, mut st) = phone(Look::Modern, MainTab::Browse);
    let p = st.browse_empty_page().unwrap();
    assert_eq!(p.second_button.as_deref(), Some("Read my own files"));
    assert!((p.layout.second.h - 48.0 * 3.0).abs() < 0.01);
    tap_rect(&mut st, &db, p.layout.second);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickLocalFolder)));
}

#[test]
fn the_empty_library_is_the_same_part_in_classic_and_on_a_wide_desktop() {
    let (db, mut st) = phone(Look::Classic, MainTab::Library);
    let e = st.empty_library_layout().expect("Classic has the shared empty page too");
    assert!((e.open.h - gp::BTN_MAIN_DP * 3.0).abs() < 0.01 && (e.second.h - gp::BTN_MAIN_DP * 3.0).abs() < 0.01, "Classic has Modern's button heights");
    tap_rect(&mut st, &db, e.open);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));

    let (_db, mut st) = phone(Look::Modern, MainTab::Library);
    st.desktop = true;
    st.width = 1600.0 * 3.0;
    st.window_width = 1600.0;
    st.height = 900.0 * 3.0;
    let e = st.empty_library_layout().expect("desktop too");
    assert!(e.open.w <= 440.0 * 3.0 + 0.01, "a column, not the whole window: {}", e.open.w / 3.0);
}

fn extensions_page(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = phone(look, MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Extensions;
    st.repos.clear();
    (db, st)
}

#[test]
fn the_extensions_page_with_no_lists_says_so_and_offers_to_add_one_in_both_looks() {
    for look in [Look::Modern, Look::Classic] {
        let (_db, st) = extensions_page(look);
        let p = st.extensions_empty_page().expect("no lists: the empty page");
        assert_eq!(p.title, "No extension lists yet");
        assert!(p.text.is_empty() && p.layout.text.h == 0.0, "a heading and a button; no sentence");
        assert_eq!(p.button.as_deref(), Some("Add a list"));
        assert!(p.second_button.is_none());
    }
}

#[test]
fn the_extensions_page_keeps_its_rows_when_a_list_exists_or_it_is_not_the_page_shown() {
    let (_db, mut st) = extensions_page(Look::Modern);
    st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Example".into() }];
    let p = st.extensions_empty_page().expect("a list exists but nothing is loaded: the empty block, with Refresh and the lists");
    assert_eq!((p.title.as_str(), p.button.as_deref(), p.second_button.as_deref()), ("No extensions found", Some("Refresh"), Some("Extension repositories")));
    st.repos.clear();
    st.browse_subtab = BrowseSubTab::Sources;
    assert!(st.extensions_empty_page().is_none(), "the sources page has its own");
    let (_db, mut st) = phone(Look::Modern, MainTab::Library);
    st.browse_subtab = BrowseSubTab::Extensions;
    assert!(st.extensions_empty_page().is_none(), "only on Browse");
}

#[test]
fn the_add_a_list_button_opens_the_repositories_page() {
    let (db, mut st) = extensions_page(Look::Modern);
    let p = st.extensions_empty_page().unwrap();
    tap_rect(&mut st, &db, p.layout.open);
    assert_eq!(st.screen, Screen::Extensions);
}

#[test]
fn import_shortcut_only_appears_in_the_public_manga_library() {
    for look in [Look::Classic, Look::Modern] {
        let (db, mut st) = phone(look, MainTab::Library);
        let e = st.empty_library_layout().unwrap();
        let b = st.library_import_button(&e).unwrap();
        assert!(b.y > e.second.y + e.second.h);
        tap_rect(&mut st, &db, b);
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickLocalFolder)));
        st.set_media_kind(MediaKind::Anime, &db);
        assert!(st.library_import_button(&e).is_none());
    }
}

#[test]
fn source_search_with_no_results_shows_empty_page_and_clear_search_reloads_popular() {
    let (db, mut st) = phone(Look::Modern, MainTab::Browse);
    let src = SourceInfo { id: 5, name: "HentaiFox".into(), lang: "en".into(), ..Default::default() };
    st.sources = vec![src.clone()];
    st.open_source_search(src, "nonexistent_xyz".into());
    st.cmds.clear();
    st.on_source_feed_loaded(5, 1, Vec::new(), false, None, &db);

    assert!(st.browse_error.is_none(), "in-source search empty is not a site error");
    let p = st.source_empty_page().expect("empty search shows an empty state instead of blank");
    assert_eq!(p.title, "No results");
    assert_eq!(p.button.as_deref(), Some("Clear search"));
    assert!(p.layout.icon.y >= st.header_bottom() + st.browse_bar_h(), "below the feed bar");

    tap_rect(&mut st, &db, p.layout.open);
    assert_eq!(st.browse_feed, BrowseFeed::Popular);
    assert!(st.browse_query.is_empty());
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFeed { source_id: 5, feed: BrowseFeed::Popular, .. })));
}

#[test]
fn filtered_source_browse_with_no_results_offers_reset_filters() {
    let (db, mut st) = phone(Look::Modern, MainTab::Browse);
    let src = SourceInfo { id: 5, name: "HentaiFox".into(), lang: "en".into(), ..Default::default() };
    st.sources = vec![src.clone()];
    st.open_source(src);
    let def = vec![SourceFilter::Checkbox { name: "Only".into(), state: false }];
    st.browse_filters_default = def.clone();
    st.browse_filters = vec![SourceFilter::Checkbox { name: "Only".into(), state: true }];
    st.browse_filters_applied = true;
    st.set_browse_feed(BrowseFeed::Search, String::new());
    st.cmds.clear();
    st.on_source_feed_loaded(5, 1, Vec::new(), false, None, &db);

    let p = st.source_empty_page().expect("filtered empty shows reset");
    assert_eq!(p.title, "No results");
    assert_eq!(p.button.as_deref(), Some("Reset filters"));

    tap_rect(&mut st, &db, p.layout.open);
    assert_eq!(st.browse_filters, def);
    assert!(!st.browse_filters_applied);
    assert_eq!(st.browse_feed, BrowseFeed::Popular);
}

#[test]
fn unfiltered_popular_empty_keeps_site_error_note() {
    let (db, mut st) = phone(Look::Modern, MainTab::Browse);
    let src = SourceInfo { id: 5, name: "Example".into(), lang: "en".into(), ..Default::default() };
    st.sources = vec![src.clone()];
    st.open_source(src);
    st.on_source_feed_loaded(5, 1, Vec::new(), false, None, &db);

    assert!(st.browse_error.as_deref().is_some_and(|e| e.starts_with(EMPTY_ANSWER)));
    assert!(st.source_empty_page().is_none());
}
