//! The search box: it stays while a search is applied, and closing it clears the search.

use super::*;

fn state_with_library() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for t in ["Solo Leveling", "Frieren"] {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/{t}"), title: t.into(), ..Default::default() }).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.sources = vec![SourceInfo { id: 5, name: "Five".into(), lang: "en".into(), ..Default::default() }];
    st.switch_main_tab(MainTab::Library, &db);
    st.cmds.clear();
    (db, st)
}

/// The last show/hide sent for the box: (shown, text, keyboard up).
fn last_box(st: &AppState) -> Option<(bool, String, bool)> {
    st.cmds.iter().rev().find_map(|c| match c {
        AppCmd::ShowInlineSearch { show, initial, focus, .. } => Some((*show, initial.clone(), *focus)),
        _ => None,
    })
}

fn titles(st: &AppState) -> Vec<String> {
    st.visible_library().iter().map(|m| m.title.clone()).collect()
}

#[test]
fn closing_the_box_clears_the_search() {
    let (db, mut st) = state_with_library();
    st.open_inline_search(String::new(), "Search library...");
    st.on_inline_search_changed("solo".into());
    assert_eq!(titles(&st), vec!["Solo Leveling"]);
    st.handle_back(&db);
    assert!(!st.search_active);
    assert_eq!(last_box(&st).map(|b| b.0), Some(false));
    assert_eq!(titles(&st).len(), 2, "nothing stays filtered once the box is gone");
}

#[test]
fn the_back_arrow_in_the_box_clears_it_too() {
    let (db, mut st) = state_with_library();
    st.open_inline_search(String::new(), "Search library...");
    st.on_inline_search_changed("solo".into());
    st.handle_tap(20.0 * st.density, st.top_ins + 27.0 * st.density, 0, &db);
    assert!(!st.search_active);
    assert_eq!(titles(&st).len(), 2);
}

#[test]
fn pressing_search_hides_only_the_keyboard() {
    let (_db, mut st) = state_with_library();
    st.open_inline_search(String::new(), "Search library...");
    st.on_inline_search_submit("solo".into());
    assert!(st.search_active);
    assert_eq!(last_box(&st), Some((true, "solo".into(), false)));
}

#[test]
fn the_box_comes_back_with_the_search() {
    let (db, mut st) = state_with_library();
    st.open_inline_search(String::new(), "Search library...");
    st.on_inline_search_changed("solo".into());
    let m = st.visible_library()[0].clone();
    st.open_manga_detail(m, &db);
    assert_eq!(last_box(&st).map(|b| b.0), Some(false), "hidden on the manga's page");
    st.cmds.clear();
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert_eq!(last_box(&st), Some((true, "solo".into(), false)));
    assert_eq!(titles(&st), vec!["Solo Leveling"]);
}

#[test]
fn switching_tabs_and_back_keeps_the_box_with_its_search() {
    let (db, mut st) = state_with_library();
    st.open_inline_search(String::new(), "Search library...");
    st.on_inline_search_changed("solo".into());
    st.switch_main_tab(MainTab::History, &db);
    assert!(!st.search_active);
    st.switch_main_tab(MainTab::Library, &db);
    assert_eq!(last_box(&st), Some((true, "solo".into(), false)));
}

#[test]
fn browse_magnifier_opens_search_all_sources() {
    let (db, mut st) = state_with_library();
    st.switch_main_tab(MainTab::Browse, &db);
    st.browse_subtab = BrowseSubTab::Sources;
    let b = st.header_rects().boxes[0];
    st.handle_tap(b.x + b.w * 0.5, b.y + b.h * 0.5, 0, &db);
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!(last_box(&st), Some((true, String::new(), true)), "empty box, keyboard up");
    assert!(st.source_query.is_empty(), "the sources list is not filtered");
}

#[test]
fn search_all_sources_keeps_its_box() {
    let (db, mut st) = state_with_library();
    st.switch_main_tab(MainTab::Browse, &db);
    st.start_global_search("solo".into());
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!(last_box(&st), Some((true, "solo".into(), false)));
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse), "back leaves the page");
    assert_eq!(last_box(&st).map(|b| b.0), Some(false));
}

#[test]
fn closing_a_source_search_goes_back_to_popular() {
    let (db, mut st) = state_with_library();
    st.open_source(st.sources[0].clone());
    st.open_inline_search(String::new(), "Search source...");
    st.on_inline_search_submit("solo".into());
    assert_eq!(st.browse_feed, BrowseFeed::Search);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::SourceBrowse, "first back closes the search, not the source");
    assert_eq!(st.browse_feed, BrowseFeed::Popular);
    assert!(!st.search_active);
}

// ---- The search-all-sources page ----

fn page_state() -> (MangaDb, AppState) {
    let (db, mut st) = state_with_library();
    st.sources = vec![
        SourceInfo { id: 5, name: "Five".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 6, name: "Six".into(), lang: "en".into(), ..Default::default() },
    ];
    st.settings.source_langs.clear();
    st.switch_main_tab(MainTab::Browse, &db);
    st.start_global_search("solo".into());
    (db, st)
}

fn found(source: i64, n: usize) -> Vec<MangaItem> {
    (0..n).map(|i| MangaItem { source_id: source, url: format!("/s{source}/{i}"), title: format!("Hit {i}"), ..Default::default() }).collect()
}

fn group(st: &AppState, id: i64) -> SearchGroup {
    st.global_results.iter().find(|g| g.source_id == id).cloned().unwrap()
}

/// Where row `want` of the page sits on screen.
fn row_y(st: &AppState, want: impl Fn(&SearchRow) -> bool) -> f32 {
    let (y, h, _) = st.search_page_layout(false).into_iter().find(|r| want(&r.2)).unwrap();
    st.header_bottom() + y + h * 0.5 - st.scroll_y
}

#[test]
fn answers_to_an_older_search_are_ignored() {
    let (_db, mut st) = page_state();
    st.start_global_search("frieren".into());
    st.on_global_search_loaded(5, "solo", found(5, 3), None);
    assert!(group(&st, 5).loading, "still waiting for the new search");
    st.on_global_search_loaded(5, "frieren", found(5, 3), None);
    assert_eq!(group(&st, 5).items.len(), 3);
}

#[test]
fn a_failed_source_says_why() {
    let (_db, mut st) = page_state();
    st.on_global_search_loaded(6, "solo", vec![], Some("Timed out after 20 s".into()));
    let g = group(&st, 6);
    assert!(!g.loading);
    assert_eq!(g.error.as_deref(), Some("Timed out after 20 s"));
}

#[test]
fn sources_with_results_come_first() {
    let (_db, mut st) = page_state();
    st.on_global_search_loaded(6, "solo", found(6, 2), None);
    assert_eq!(st.global_results[0].source_id, 6);
    st.on_global_search_loaded(5, "solo", vec![], None);
    assert_eq!(st.global_results.iter().map(|g| g.source_id).collect::<Vec<_>>(), vec![6, 5]);
}

#[test]
fn a_row_of_results_swipes_sideways() {
    let (db, mut st) = page_state();
    st.on_global_search_loaded(5, "solo", found(5, 12), None);
    let y = row_y(&st, |r| matches!(r, SearchRow::Carousel(_)));
    st.on_touch(0, 900.0, y, 0, &db);
    st.on_touch(1, 700.0, y + 5.0, 16, &db);
    st.on_touch(1, 500.0, y + 8.0, 32, &db);
    st.on_touch(2, 500.0, y + 8.0, 48, &db);
    assert!(st.search_row_offset(5) > 300.0, "moved {}", st.search_row_offset(5));
    assert_eq!(st.scroll_y, 0.0, "the page did not scroll");
    assert_eq!(st.screen, Screen::GlobalSearch, "a swipe opens nothing");
}

#[test]
fn search_row_flick_glides_freely_and_catches_without_opening_title() {
    let (db, mut st) = page_state();
    st.on_global_search_loaded(5, "solo", found(5, 16), None);
    let y = row_y(&st, |r| matches!(r, SearchRow::Carousel(_)));

    // Flick left across source 5's carousel -> smooth 120Hz inertial glide.
    st.on_touch(0, 900.0, y, 0, &db);
    st.on_touch(1, 760.0, y + 3.0, 16, &db);
    st.on_touch(1, 600.0, y + 5.0, 32, &db);
    st.on_touch_up_with_vel(600.0, y + 5.0, -3500.0, 0.0, 40, &db);
    let at_lift = st.search_row_offset(5);
    assert!(at_lift > 250.0, "initial drag moved: {at_lift}");
    assert!(st.search_row_fling.is_some(), "horizontal fling velocity started");
    assert!(st.needs_scroll_frame(), "120Hz loop runs while search row glides");
    for _ in 0..30 {
        st.step_scroll_by(1.0 / 120.0);
    }
    let mid = st.search_row_offset(5);
    assert!(mid > at_lift + 250.0, "row glided freely after lift: {at_lift} -> {mid}");

    // Tapping the gliding row stops it cleanly without opening a cover underneath.
    st.on_touch(0, 500.0, y, 300, &db);
    st.on_touch(2, 500.0, y, 330, &db);
    assert!(st.search_row_fling.is_none(), "touch stopped the glide");
    assert_eq!(st.screen, Screen::GlobalSearch, "catching a fast horizontal glide must not open a title");

    // Reversing after over-dragging past the left edge moves immediately (zero dead-zone).
    st.search_row_offsets.insert(5, 0.0);
    st.on_touch(0, 300.0, y, 500, &db);
    st.on_touch(1, 700.0, y, 516, &db); // over-drag past left edge 0
    assert_eq!(st.search_row_offset(5), 0.0);
    st.on_touch(1, 560.0, y, 532, &db); // reverse -140 px left immediately
    assert!(
        (st.search_row_offset(5) - 140.0).abs() < 1.0,
        "must move immediately off left edge without dead-zone, got {}",
        st.search_row_offset(5)
    );
    st.on_touch(2, 560.0, y, 700, &db);
}

#[test]
fn a_cover_opens_its_manga() {
    let (db, mut st) = page_state();
    st.on_global_search_loaded(5, "solo", found(5, 4), None);
    let y = row_y(&st, |r| matches!(r, SearchRow::Carousel(_)));
    let x = st.search_card_x(1) + 20.0 * st.density;
    st.handle_tap(x, y, 0, &db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().map(|m| m.title.as_str()), Some("Hit 1"));
}

#[test]
fn a_source_heading_opens_that_source_with_the_search() {
    let (db, mut st) = page_state();
    st.on_global_search_loaded(5, "solo", found(5, 4), None);
    let y = row_y(&st, |r| matches!(r, SearchRow::Header(_)));
    st.handle_tap(st.width * 0.5, y, 0, &db);
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert_eq!(st.browse_feed, BrowseFeed::Search);
    assert_eq!(st.browse_query, "solo");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFeed { source_id: 5, query, .. } if query == "solo")));
}

// ---- Browsing a source: the next page is always one ahead ----

fn page_asks(st: &AppState) -> Vec<i32> {
    st.cmds.iter().filter_map(|c| match c { AppCmd::FetchSourceFeed { page, .. } => Some(*page), _ => None }).collect()
}

fn browsing() -> (MangaDb, AppState) {
    let (db, mut st) = state_with_library();
    let src = st.sources[0].clone();
    st.open_source(src);
    st.on_source_feed_loaded(5, 1, found(5, 20), true, None, &db);
    st.cmds.clear();
    (db, st)
}

#[test]
fn the_second_page_loads_while_the_first_is_read() {
    let (_db, mut st) = browsing();
    st.max_scroll = 3000.0; // twenty results run well past the screen
    st.maybe_load_more_browse(1000.0);
    assert_eq!(page_asks(&st), vec![2], "page 2 asked for at once");
}

#[test]
fn the_third_page_waits_until_the_second_comes_into_view() {
    let (db, mut st) = browsing();
    st.max_scroll = 3000.0;
    st.maybe_load_more_browse(1000.0);
    st.on_source_feed_loaded(5, 2, found(5, 20), true, None, &db);
    st.cmds.clear();
    st.max_scroll = 7000.0; // forty results: page 2 starts half way, at 4000
    st.maybe_load_more_browse(1000.0);
    assert!(page_asks(&st).is_empty(), "page 2 not in view yet");
    st.scroll_y = 3100.0;
    st.maybe_load_more_browse(1000.0);
    assert_eq!(page_asks(&st), vec![3]);
}

fn ink_cmds(st: &AppState) -> Vec<(u32, u32)> {
    st.cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::SearchBoxInk { text, hint } => Some((*text, *hint)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_typing_box_is_told_its_ink_and_told_again_only_when_the_look_changes() {
    let mut st = AppState::new(3.0);
    st.settings.look = Look::Modern;
    st.settings.theme_mode = ThemeMode::Dark;
    st.note_search_ink();
    let dark = ink_cmds(&st);
    assert_eq!(dark.len(), 1, "told once at the start");
    st.note_search_ink();
    assert_eq!(ink_cmds(&st).len(), 1, "nothing changed, nothing sent");
    st.settings.theme_mode = ThemeMode::Light;
    st.note_search_ink();
    let all = ink_cmds(&st);
    assert_eq!(all.len(), 2);
    assert_ne!(all[1], dark[0], "light ink differs from dark ink");
    // Dark words on a light page: the text is darker than the hint's page-white.
    assert!(all[1].0 & 0xFF < 0x80, "light theme text is dark: {:06X}", all[1].0);
    assert!(dark[0].0 & 0xFF > 0x80, "dark theme text is light: {:06X}", dark[0].0);
    st.settings.look = Look::Classic;
    st.note_search_ink();
    let all = ink_cmds(&st);
    assert_eq!(all.len(), 3, "Classic is dark whatever the theme says");
    assert!(all[2].0 & 0xFF > 0x80);
    st.forget_bars();
    st.note_search_ink();
    assert_eq!(ink_cmds(&st).len(), 4, "a new window is told again");
}

// ---- Back from a source opened out of the search-all-sources page ----

fn from_all_sources() -> (MangaDb, AppState) {
    let (db, mut st) = state_with_library();
    st.switch_main_tab(MainTab::Browse, &db);
    st.start_global_search("solo".into());
    st.scroll_y = 240.0;
    st.open_source_search(st.sources[0].clone(), "solo".into());
    st.cmds.clear();
    (db, st)
}

fn assert_on_all_sources(st: &AppState) {
    assert_eq!(st.screen, Screen::GlobalSearch, "back lands on the all-sources results");
    assert_eq!(st.global_query, "solo");
    assert_eq!(last_box(st), Some((true, "solo".into(), false)), "the box still shows the same words");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchGlobalSearch { .. })), "no new search is started");
    assert_eq!(st.scroll_y, 240.0, "the results stay where they were scrolled");
}

#[test]
fn back_from_a_source_opened_from_all_sources_returns_to_the_results() {
    let (db, mut st) = from_all_sources();
    assert_eq!(st.screen, Screen::SourceBrowse);
    st.handle_back(&db);
    assert_on_all_sources(&st);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse), "the next back leaves the results as before");
}

#[test]
fn the_boxs_back_arrow_from_such_a_source_returns_to_the_results() {
    let (db, mut st) = from_all_sources();
    st.handle_tap(20.0 * st.density, st.top_ins + 27.0 * st.density, 0, &db);
    assert_on_all_sources(&st);
}

#[test]
fn back_after_a_title_opened_from_that_source_still_returns_to_the_results() {
    let (db, mut st) = from_all_sources();
    let m = MangaItem { source_id: 5, url: "/solo".into(), title: "Solo Leveling".into(), ..Default::default() };
    st.open_manga_detail(m, &db);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert!(st.search_active, "the source page still shows its search");
    st.cmds.clear();
    st.handle_back(&db);
    assert_on_all_sources(&st);
}

#[test]
fn changed_words_in_such_a_source_keep_todays_back() {
    let (db, mut st) = from_all_sources();
    st.on_inline_search_changed("frieren".into());
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert_eq!(st.browse_feed, BrowseFeed::Popular);
    assert!(!st.search_active);
}

#[test]
fn a_source_opened_from_the_list_keeps_todays_back_even_with_same_words() {
    let (db, mut st) = state_with_library();
    st.global_query = "solo".into();
    st.open_source(st.sources[0].clone());
    st.open_inline_search(String::new(), "Search source...");
    st.on_inline_search_submit("solo".into());
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert_eq!(st.browse_feed, BrowseFeed::Popular);
}

#[test]
fn the_migrate_search_page_has_no_source_to_open_and_back_leaves_it() {
    let (db, mut st) = state_with_library();
    st.switch_main_tab(MainTab::Browse, &db);
    let prev = st.screen.clone();
    st.push_screen(Screen::MigrateSearch);
    st.handle_back(&db);
    assert_eq!(st.screen, prev);
}

#[test]
fn a_failed_source_line_says_the_fault_once_in_plain_words() {
    use super::ui_search_page::search_failure_words;
    assert_eq!(search_failure_words("Failed to connect to api.mangadex.org/104.20.1.1:443"), "Couldn't reach this site");
    assert_eq!(search_failure_words("timeout"), "Couldn't reach this site");
    for e in ["x.invalid: Name or service not known", "x.invalid: nodename nor servname provided, or not known", "x.invalid: No such host is known", "Connection refused: connect", "x.invalid: NXDOMAIN"] {
        assert_eq!(search_failure_words(e), "Couldn't reach this site", "{e}");
    }
    assert_eq!(search_failure_words("Failed: parse error at line 3"), "Couldn't search: parse error at line 3");
    assert_eq!(search_failure_words("Cloudflare check needed"), "Couldn't search: Cloudflare check needed");
    assert_eq!(search_failure_words("Failed to read the page"), "Couldn't read the page");
    for e in ["Failed to connect", "Failed: Failed to connect x", "boom"] {
        assert_eq!(search_failure_words(e).to_lowercase().matches("fail").count(), 0, "{e}");
    }
    assert_eq!(
        search_failure_words("HOLO_BROWSER_CHALLENGE \"https://animepahe.pw/api?m=search&q=Dan%20Da%20Dan\""),
        "Needs browser check · Tap to verify"
    );
}

#[test]
fn migration_search_ranks_and_filters_unrelated_popularity_noise_while_keeping_romaji() {
    use super::ui_search_page::rank_search_items;
    let mk = |title: &str| MangaItem { source_id: 1, title: title.into(), url: format!("/{title}"), ..Default::default() };

    // AniHQ returning popular anime matching "da" before "Dandadan"
    let anihq = vec![
        mk("Dungeon ni Deai wo Motomeru no wa Machigatteiru Darou ka V: Houjou no Megami-hen"),
        mk("Overflow"),
        mk("Dungeon ni Deai wo Motomeru no wa Machigatteiru Darou ka IV: Shin Shou Yakusai-hen"),
        mk("Dandadan"),
        mk("Meitantei Conan"),
    ];
    let mig = rank_search_items("Dan da dan", anihq.clone(), true);
    assert_eq!(mig.iter().map(|m| m.title.as_str()).collect::<Vec<_>>(), vec!["Dandadan"]);

    let global = rank_search_items("Dan da dan", anihq, false);
    assert_eq!(global[0].title, "Dandadan", "Global search promotes exact match to first slot");
    assert_eq!(global.len(), 5, "Global search keeps full list");

    // Anikoto returning "Dandadan" + "Dan Da Dan Season 2" + incidental "dan" collisions + unrelated "Ellcia" & "Zillion"
    let anikoto = vec![
        mk("Dandadan"),
        mk("Dan Da Dan Season 2"),
        mk("Wandance"),
        mk("Dan Doh!!"),
        mk("Dandelion"),
        mk("Space Dandy"),
        mk("Hana Yori Dango"),
        mk("Ellcia"),
        mk("Zillion"),
    ];
    let mig_ak = rank_search_items("Dan Da Dan", anikoto, true);
    assert_eq!(mig_ak.iter().map(|m| m.title.as_str()).collect::<Vec<_>>(), vec!["Dandadan", "Dan Da Dan Season 2"]);

    // Romaji-only source for an English query: never hide all results
    let romaji = vec![mk("Shingeki no Kyojin"), mk("Shingeki no Kyojin Season 2")];
    let mig_romaji = rank_search_items("Attack on Titan", romaji, true);
    assert_eq!(mig_romaji.len(), 2, "romaji results stay visible when no English title closely matches");
}

#[test]
fn tapping_browser_challenge_row_in_migrate_search_opens_webview_root_and_retries_on_done() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.converted_extensions = true;
    st.width = 412.0;
    st.height = 892.0;
    st.density = 1.0;
    st.screen = Screen::MigrateSearch;
    st.migrate_query = "Dan Da Dan".into();
    st.migrate_results = vec![SearchGroup {
        source_id: 99,
        name: "AnimePahe (EN)".into(),
        loading: false,
        items: Vec::new(),
        error: Some("HOLO_BROWSER_CHALLENGE \"https://animepahe.pw/api?m=search&q=Dan%20Da%20Dan\"".into()),
    }];

    // Locate the failed SearchRow::Line(0) and tap it
    let line_y = st
        .search_page_layout(true)
        .into_iter()
        .find_map(|(ry, rh, row)| matches!(row, SearchRow::Line(0)).then_some(st.header_bottom() + ry + rh * 0.5))
        .expect("challenge line present");
    st.cmds.clear();
    st.on_touch(0, 200.0, line_y, 10, &db);
    st.on_touch(2, 200.0, line_y, 40, &db);

    // Never toasts raw HOLO_BROWSER_CHALLENGE; opens site root WebView instead!
    assert!(st.active_toast().is_none(), "must not toast raw HOLO_BROWSER_CHALLENGE");
    assert!(st.browser_check_layout().is_none(), "search results stay visible behind WebView");
    assert!(
        st.cmds.iter().any(|c| matches!(c, AppCmd::OpenWebView { url, .. } if url == "https://animepahe.pw/")),
        "expected OpenWebView to site root, got {:?}",
        st.cmds
    );

    // Completing WebView check marks AnimePahe loading again and retries only that source
    st.cmds.clear();
    assert!(st.on_browser_check_done("https://animepahe.pw/"));
    assert!(st.migrate_results[0].loading);
    assert!(st.migrate_results[0].error.is_none());
    assert!(
        st.cmds.iter().any(|c| matches!(c, AppCmd::FetchMigrateMatch { source_id: 99, query } if query == "Dan Da Dan")),
        "expected FetchMigrateMatch retry, got {:?}",
        st.cmds
    );
}
