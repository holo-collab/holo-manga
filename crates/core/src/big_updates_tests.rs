//! Big-screen Updates and Browse: the merged list, what each button does, the site grid.

use super::big_samples::{big_sample, big_setup, BigKind};
use super::big_updates::{seed_updates, SeedTitle};
use super::*;

fn sample(kind: BigKind) -> (MangaDb, AppState) {
    big_sample(kind, big_setup(1280.0, 800.0)).expect("the sample is built")
}

fn press(st: &mut AppState, db: &MangaDb, b: PadButton) {
    assert!(st.big_press(b, 0, db), "{b:?} was not used");
}

/// An Updates page holding just these titles.
fn page(titles: &[SeedTitle]) -> (MangaDb, AppState) {
    let (db, mut st) = sample(BigKind::UpdatesEmpty);
    seed_updates(&db, st.clock_ms as i64, titles);
    st.bs_updates_reload(&db);
    (db, st)
}

fn titles(st: &AppState) -> Vec<(&str, i32)> {
    st.big.updates.rows.iter().map(|r| (r.title.as_str(), r.kind)).collect()
}

#[test]
fn updates_mix_both_sides_newest_first_grouped_by_day() {
    let (_db, st) = sample(BigKind::Updates);
    let got: Vec<i32> = st.big.updates.rows.iter().map(|r| r.kind).collect();
    assert_eq!(got, [0, 1, 0, 1, 0, 0, 1, 0, 1, 0], "{:?}", titles(&st));
    let names: Vec<&str> = st.big.updates.rows.iter().take(7).map(|r| r.title.as_str()).collect();
    assert_eq!(
        names,
        ["Title one", "A longer placeholder title", "Title three", "Placeholder eight", "Title six", "Another long placeholder name", "Title nine"]
    );
    assert_eq!(st.big.updates.groups, [("Today".to_string(), 4), ("Yesterday".to_string(), 3), ("3 days ago".to_string(), 3)]);
    let r = &st.big.updates.rows[1];
    assert_eq!((r.sub.as_str(), r.new), ("Episode 8 · 3 hours ago", true));
    let r = &st.big.updates.rows[3];
    assert!(!r.new, "all read: no NEW mark");
    // A title with three new chapters in one day says how many.
    assert_eq!(st.big.updates.rows[9].sub, "3 new chapters · 3 days ago");
}

#[test]
fn two_chapters_of_a_title_on_a_day_make_one_row() {
    let (_db, st) = sample(BigKind::Updates);
    let rows: Vec<_> = st.big.updates.rows.iter().filter(|r| r.title == "Another long placeholder name").collect();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].sub.starts_with("Chapters 33 and 34"), "{}", rows[0].sub);
    assert!(rows[0].new);
}

#[test]
fn a_on_an_update_opens_its_earliest_unread_chapter() {
    // Chapter 5 read, 6 and 7 not: 6 is the one to open.
    let (db, mut st) = page(&[(0, "Reader test", &[("Chapter 7", 1, false), ("Chapter 6", 2, false), ("Chapter 5", 3, true)])]);
    assert_eq!(st.big.updates.rows.len(), 1);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::Reader);
    assert_eq!(st.reader.as_ref().unwrap().chapter().unwrap().name, "Chapter 6");
    // An anime row opens the player.
    let (db, mut st) = page(&[(1, "Show test", &[("Episode 2", 1, false), ("Episode 1", 2, true)])]);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::Player);
    assert_eq!(st.player.as_ref().unwrap().episodes[st.player.as_ref().unwrap().episode_idx].name, "Episode 2");
    // Everything read: the title's page.
    let (db, mut st) = page(&[(0, "Done test", &[("Chapter 2", 1, true), ("Chapter 1", 2, true)])]);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().title, "Done test");
}

#[test]
fn x_on_updates_starts_the_check() {
    let (db, mut st) = page(&[(0, "Check test", &[("Chapter 7", 1, false)])]);
    st.on_sources_loaded(vec![SourceInfo { id: 5, name: "Sample Reader".into(), lang: "en".into(), ..Default::default() }]);
    st.reload_library(&db);
    st.take_cmds();
    press(&mut st, &db, PadButton::X);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::FetchChapters { source_id: 5, .. })));
    assert!(st.lib_sync.is_some());
    assert_eq!(st.toast_msg, "Checking 1 manga for new chapters. Anime is checked from the Anime tab");
}

#[test]
fn an_empty_updates_page_has_a_check_button() {
    let (db, mut st) = sample(BigKind::UpdatesEmpty);
    let t = st.big_targets();
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].rect, st.bs_state_button());
    press(&mut st, &db, PadButton::A);
    assert!(!st.toast_msg.is_empty(), "the press says something");
    assert_eq!(st.big_hints().iter().map(|h| h.1).collect::<Vec<_>>(), ["Check", "Check for updates", "Menu"]);
}

#[test]
fn updates_hints_follow_the_brief() {
    let (_db, st) = sample(BigKind::Updates);
    assert_eq!(
        st.big_hints(),
        [(PadButton::A, "Open"), (PadButton::X, "Check for updates"), (PadButton::Y, "Options"), (PadButton::Menu, "Menu")]
    );
    let (_db, st) = sample(BigKind::Browse);
    assert_eq!(st.big_hints(), [(PadButton::A, "Open"), (PadButton::X, "Search"), (PadButton::Y, "Extensions"), (PadButton::Menu, "Menu")]);
    let (_db, st) = sample(BigKind::Site);
    assert_eq!(
        st.big_hints(),
        [(PadButton::A, "Open"), (PadButton::B, "Back"), (PadButton::X, "Search"), (PadButton::Y, "Options"), (PadButton::Menu, "Menu")]
    );
}

#[test]
fn browse_lists_manga_sites_then_anime_sites() {
    let (_db, st) = sample(BigKind::Browse);
    let lay = st.bs_browse_layout();
    let ids: Vec<i64> = lay.tiles.iter().map(|t| t.source.id).collect();
    let mut want: Vec<i64> = st.filtered_sources_of(0).iter().map(|s| s.id).collect();
    assert_eq!(want.len(), 7);
    let anime: Vec<i64> = st.filtered_sources_of(1).iter().map(|s| s.id).collect();
    assert_eq!(anime.len(), 3);
    want.extend(anime);
    assert_eq!(ids, want);
    assert!(lay.tiles[..7].iter().all(|t| t.source.kind == 0) && lay.tiles[7..].iter().all(|t| t.source.kind == 1));
    assert_eq!(lay.labels.iter().map(|l| l.0).collect::<Vec<_>>(), ["MANGA SITES", "ANIME SITES"]);
    assert!(lay.tiles[7].rect.y > lay.tiles[6].rect.y + lay.tiles[6].rect.h, "anime tiles come under the manga ones");
    assert!(lay.labels[1].1.y > lay.tiles[6].rect.y + lay.tiles[6].rect.h);
    // The first screen's tiles are targets.
    let t = st.big_targets();
    assert_eq!(t.first().map(|t| t.id as i64), Some(lay.tiles[0].source.id));
}

/// Scrolls the page down just enough so the tile for `id` sits in the visible content area,
/// then taps it.
fn tap_site(st: &mut AppState, db: &MangaDb, id: i64) {
    let max = st.bs_browse_scroll_room().max;
    st.big.scroll = max;
    st.big.scroll_to = max;
    let r = st.bs_browse_layout().tiles.into_iter().find(|t| t.source.id == id).unwrap().rect;
    assert!(st.big_tap(r.x + r.w / 2.0, r.y + r.h / 2.0, 0, db), "the tile was not under the point");
}

#[test]
fn browse_renders_compact_two_column_rows_with_dpad_navigation() {
    let (db, mut st) = sample(BigKind::Browse);
    let lay = st.bs_browse_layout();
    assert!(lay.tiles.len() >= 10);
    // Compact row geometry: wider than tall (no tall portrait empty boxes).
    for tile in &lay.tiles {
        assert!(tile.rect.h < tile.rect.w, "expected compact horizontal row, got {:?}", tile.rect);
    }
    // Two columns in the first manga row share the same y coordinate without overlapping.
    let a = &lay.tiles[0].rect;
    let b = &lay.tiles[1].rect;
    assert!((a.y - b.y).abs() < 0.01, "col 0 and col 1 must align vertically");
    assert!(a.x + a.w < b.x, "col 0 and col 1 must not overlap");

    // Focus starts on tile 0; Right moves to col 1 (tile 1), Left moves back to col 0 (tile 0).
    let first = st.big_focus_target().unwrap().id;
    assert_eq!(first, lay.tiles[0].source.id as u64);
    press(&mut st, &db, PadButton::Pad(Dir::Right));
    assert_eq!(st.big_focus_target().unwrap().id, lay.tiles[1].source.id as u64);
    press(&mut st, &db, PadButton::Pad(Dir::Left));
    assert_eq!(st.big_focus_target().unwrap().id, lay.tiles[0].source.id as u64);

    // Move down through manga rows into the ANIME SITES section and open with A.
    for _ in 0..4 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    let anime_focus = st.big_focus_target().unwrap().id;
    let anime_ids: Vec<u64> = lay.tiles.iter().filter(|t| t.source.kind == 1).map(|t| t.source.id as u64).collect();
    assert!(anime_ids.contains(&anime_focus), "expected D-pad Down to reach anime sites, got {anime_focus}");
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::SourceBrowse);
}

#[test]
fn opening_an_anime_site_from_the_manga_side_switches_the_side() {
    let (db, mut st) = sample(BigKind::Browse);
    assert_eq!(st.settings.media_kind, MediaKind::Manga);
    tap_site(&mut st, &db, 202);
    assert_eq!(st.settings.media_kind, MediaKind::Anime);
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert_eq!(st.active_source.as_ref().unwrap().id, 202);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::FetchSourceFeed { source_id: 202, page: 1, .. })));
    // And the other way round.
    let (db, mut st) = sample(BigKind::Browse);
    st.set_media_kind(MediaKind::Anime, &db);
    st.big.scroll = 0.0;
    st.big.scroll_to = 0.0;
    let (r, first) = {
        let lay = st.bs_browse_layout();
        (lay.tiles[0].rect, lay.tiles[0].source.id)
    };
    assert!(st.big_tap(r.x + 5.0, r.y + 5.0, 0, &db));
    assert_eq!(st.settings.media_kind, MediaKind::Manga);
    assert_eq!(st.active_source.as_ref().unwrap().id, first);
}

#[test]
fn torrentio_tile_only_with_the_addon() {
    use crate::addons::{is_torrentio_source, torrentio_sources};
    let (_db, mut st) = sample(BigKind::Browse);
    assert!(!st.torrentio_ready);
    let mut list = super::big_browse::sample_sites();
    list.extend(torrentio_sources());
    st.on_sources_loaded(list.clone());
    assert!(st.bs_browse_layout().tiles.iter().all(|t| !is_torrentio_source(t.source.id)));
    st.torrentio_ready = true;
    st.on_sources_loaded(list);
    assert!(st.bs_browse_layout().tiles.iter().any(|t| is_torrentio_source(t.source.id)));
}

#[test]
fn no_sites_shows_a_button_that_opens_the_extensions_page() {
    let (db, mut st) = sample(BigKind::BrowseNoSites);
    assert_eq!(st.big_targets().len(), 1);
    press(&mut st, &db, PadButton::A);
    assert!(st.ext_page_open(), "the normal app's Extensions page of Browse");
    assert_eq!(st.big_page(), Some(BigPage::Kept));
}

/// The Extensions page offers the extension: some control the highlight reaches installs it,
/// and B comes back to the sites.
#[test]
fn an_extension_can_be_installed_with_the_highlight_alone() {
    use crate::model::RepoExtension;
    let ext = || RepoExtension {
        name: "Placeholder Site".into(),
        pkg: "eu.example.placeholder".into(),
        apk: "placeholder.apk".into(),
        lang: "en".into(),
        code: 1,
        version: "1.0".into(),
        repo_base_url: "https://example.invalid/repo".into(),
        ..Default::default()
    };
    let open = || {
        let (db, mut st) = sample(BigKind::BrowseNoSites);
        press(&mut st, &db, PadButton::A);
        assert!(st.ext_page_open());
        st.merge_repo_extensions(vec![ext()]);
        st.take_cmds();
        (db, st)
    };
    let (db, mut st) = open();
    let n = st.big_targets().len();
    assert!(n > 3, "the page has things to reach: {n}");
    let list = st.filtered_repo_extensions();
    let counts = if st.glass_page() { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
    let (fx, fw) = st.ext_item_frame(0, counts);
    let (button, _) = st.ext_row_buttons(fx, fw, st.ext_list_start() + st.ext_item_y(0, counts), false);
    let (button_x, button_y) = (button.x + button.w * 0.5, button.y + st.page_top() - st.scroll_y + button.h * 0.5);
    let button_target = st.big_targets().into_iter().find(|t| {
        ((t.rect.x + t.rect.w * 0.5) - button_x).abs() < 0.5
            && ((t.rect.y + t.rect.h * 0.5) - button_y).abs() < 0.5
    }).expect("the Install button is a controller target");
    st.big_focus_on(button_target);
    st.big_press(PadButton::A, 0, &db);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::InstallExtension { pkg_name, .. } if pkg_name == &list[0].pkg)), "A on the highlighted Install button installs the extension");
    // The highlight gets to every control by moving.
    let (db, mut st) = open();
    let rects: Vec<Rect> = st.big_targets().iter().map(|t| t.rect).collect();
    let ok = super::big_nav::reachable(0, &rects);
    assert!(ok.iter().all(|r| *r), "every control of the Extensions page is reachable: {ok:?}");
    // B leaves the Extensions page for the sites.
    st.big_back(&db);
    for _ in 0..2 {
        if st.big_page() == Some(BigPage::Browse) {
            break;
        }
        st.big_back(&db);
    }
    assert_eq!(st.big_page(), Some(BigPage::Browse));
    assert!(!st.ext_page_open());
}

#[test]
fn browse_offers_the_extensions_page_on_y_even_with_sites_installed() {
    let (db, mut st) = sample(BigKind::Browse);
    assert!(st.big_hints().iter().any(|h| h.0 == PadButton::Y && h.1 == "Extensions"));
    press(&mut st, &db, PadButton::Y);
    assert!(st.ext_page_open());
    assert_eq!(st.big_page(), Some(BigPage::Kept));
}

fn feed_pages(cmds: &[AppCmd]) -> Vec<i32> {
    cmds.iter().filter_map(|c| if let AppCmd::FetchSourceFeed { page, .. } = c { Some(*page) } else { None }).collect()
}

#[test]
fn the_site_grid_loads_more_near_its_end() {
    let (db, mut st) = sample(BigKind::Site);
    st.browse_items = super::big_browse::sample_items(101, 60);
    st.browse_has_next = true;
    st.take_cmds();
    // Ten rows of six. Going down one row at a time asks for the next page only once the
    // highlight is in the last two rows.
    let mut asked_at = None;
    for _ in 0..12 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
        st.big.scroll = st.big.scroll_to; // the page has finished easing
        let row = st.big_focus_target().unwrap().id as usize / 6;
        let pages = feed_pages(&st.take_cmds());
        if !pages.is_empty() {
            assert_eq!(pages, [2]);
            asked_at = Some(row);
            break;
        }
    }
    assert_eq!(asked_at, Some(8), "asked on the ninth of ten rows");
    assert!(st.browse_loading);
    assert_eq!(st.browse_page, 2);
    // Not twice while it loads.
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    assert!(feed_pages(&st.take_cmds()).is_empty());
}

#[test]
fn the_site_failed_state_retries() {
    let (db, mut st) = sample(BigKind::SiteFailed);
    assert_eq!(st.big_targets().len(), 1);
    press(&mut st, &db, PadButton::A);
    assert_eq!(feed_pages(&st.take_cmds()), [1]);
    assert!(st.browse_error.is_none() && st.browse_loading);
}

#[test]
fn site_tiles_open_the_title_and_x_searches_the_site() {
    let (db, mut st) = sample(BigKind::Site);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().title, "Sample title 1");
    let (db, mut st) = sample(BigKind::SiteEmpty);
    assert_eq!(st.big_targets().len(), 1);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::GlobalSearch);
}

#[test]
fn coming_back_from_a_reader_shows_the_read_marks_at_once() {
    let (db, mut st) = page(&[(0, "Reader test", &[("Chapter 7", 1, false), ("Chapter 6", 2, true)])]);
    assert!(st.big.updates.rows[0].new);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::Reader);
    // The reader saves the chapter as read while it is open.
    for u in db.list_updates(10, 0).unwrap() {
        db.set_chapter_read(u.chapter_id, true).unwrap();
    }
    assert!(st.big_back(&db));
    assert_eq!(st.big_page(), Some(BigPage::Updates));
    assert!(!st.big.updates.rows[0].new, "the NEW mark is gone as soon as the page is back, before any button");
}

#[test]
fn a_page_that_arrives_with_the_highlight_already_near_the_end_asks_for_the_next_once() {
    let (db, mut st) = sample(BigKind::Site);
    let src = st.active_source.clone().unwrap().id;
    let items = |n: usize| super::big_browse::sample_items(src, n);
    // A short first page: the highlight is on its last row from the start, with no press.
    st.on_source_feed_loaded(src, 1, items(6), true, None, &db);
    assert_eq!(feed_pages(&st.take_cmds()), [2], "the highlight is on the last row: the next page is asked for by itself");
    assert!(st.browse_loading);
    // Not again while it loads.
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    assert!(feed_pages(&st.take_cmds()).is_empty());
    // A page that fails does not start an endless loop of asking.
    st.on_source_feed_loaded(src, 2, Vec::new(), true, Some("HTTP 503".into()), &db);
    assert!(feed_pages(&st.take_cmds()).is_empty());
    // The last page ends it.
    st.on_source_feed_loaded(src, 2, items(6), false, None, &db);
    assert!(feed_pages(&st.take_cmds()).is_empty());
}
#[test]
fn the_extensions_page_can_switch_between_manga_and_anime_in_big_screen_mode() {
    use crate::model::RepoExtension;
    let (db, mut st) = sample(BigKind::BrowseNoSites);
    // Walking to Browse over the Anime tab leaves the app on the anime side.
    st.set_media_kind(MediaKind::Anime, &db);
    press(&mut st, &db, PadButton::A);
    assert!(st.ext_page_open());
    let ext = |pkg: &str, kind: i32| RepoExtension {
        name: pkg.into(),
        pkg: pkg.into(),
        apk: "p.apk".into(),
        lang: "all".into(),
        code: 1,
        version: "1".into(),
        repo_base_url: "http://x".into(),
        kind,
        ..Default::default()
    };
    st.merge_repo_extensions(vec![ext("p.manga", 0), ext("p.anime", 1)]);
    assert_eq!(
        st.filtered_repo_extensions().iter().map(|e| e.pkg.as_str()).collect::<Vec<_>>(),
        ["p.anime"],
        "starts on Anime extensions"
    );

    // KindTabs exposes the inactive half as a focusable target (Manga left when on Anime, Anime right when on Manga).
    let kind_target = |st: &AppState| -> Target {
        let (ry, rh, _) = st.ext_top_rows().into_iter().find(|r| r.2 == ExtRow::KindTabs).expect("KindTabs row");
        let y0 = st.page_top() + ry - st.scroll_y;
        st.big_targets()
            .into_iter()
            .find(|t| t.rect.y + t.rect.h > y0 && t.rect.y < y0 + rh)
            .expect("KindTabs target present")
    };
    let manga_tab = kind_target(&st);

    // Activating the Manga target switches to Manga extensions cleanly.
    st.big_focus_on(manga_tab);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.media_kind(), MediaKind::Manga);
    assert_eq!(
        st.filtered_repo_extensions().iter().map(|e| e.pkg.as_str()).collect::<Vec<_>>(),
        ["p.manga"]
    );

    // Now the inactive half is Anime (to the right of the Manga half); activating it switches back.
    let anime_tab = kind_target(&st);
    assert_eq!(manga_tab.rect.y, anime_tab.rect.y);
    assert!(anime_tab.rect.x > manga_tab.rect.x);
    st.big_focus_on(anime_tab);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.media_kind(), MediaKind::Anime);
    assert_eq!(
        st.filtered_repo_extensions().iter().map(|e| e.pkg.as_str()).collect::<Vec<_>>(),
        ["p.anime"]
    );
}

#[test]
fn a_site_search_shows_its_words_on_a_line_of_its_own_and_no_host_box() {
    let (_db, mut st) = sample(BigKind::SiteSearched);
    assert_eq!(st.bs_site_query(), Some("jan"));
    assert!(st.bs_site_query_room() > 0.0);
    st.take_cmds();
    st.sync_inline_search();
    assert!(!st.search_active, "the host's text box is not laid over a site page in this mode");
    assert!(st.take_cmds().iter().all(|c| !matches!(c, AppCmd::ShowInlineSearch { show: true, .. })));
    let (_db, plain) = sample(BigKind::Site);
    assert_eq!(plain.bs_site_query_room(), 0.0);
    assert!(st.bs_site_tile_rect(0).y > plain.bs_site_tile_rect(0).y);
}

#[test]
fn on_a_searched_site_x_edits_the_words_and_b_still_leaves_the_page() {
    let (db, mut st) = sample(BigKind::SiteSearched);
    assert!(st.bs_site_query_words().unwrap().contains("Sample Reader"), "the heading names the site");
    assert!(st.big_hints().iter().any(|h| *h == (PadButton::X, "Edit search")));
    assert!(st.big_hints().iter().any(|h| h.0 == PadButton::B));
    press(&mut st, &db, PadButton::X);
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!(st.global_query, "jan");
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, initial, .. } if initial == "jan")));
    // B from the results leaves the page, as before.
    let (db, mut st) = sample(BigKind::SiteSearched);
    let before = st.back_stack.len();
    press(&mut st, &db, PadButton::B);
    assert!(st.back_stack.len() < before && st.screen != Screen::SourceBrowse);
}
