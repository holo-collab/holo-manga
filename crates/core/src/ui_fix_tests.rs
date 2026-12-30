//! Covers lost from the atlas, endless browse, updates by day, library update
//! progress, and page download progress / retry.

use super::*;

fn browse_state() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.open_source(SourceInfo { id: 7, name: "Src".into(), supports_latest: true, ..Default::default() });
    st.on_source_feed_loaded(7, 1, vec![MangaItem { source_id: 7, url: "/a".into(), ..Default::default() }], true, None, &db);
    st.cmds.clear();
    (db, st)
}

fn fetch_feed_pages(st: &AppState) -> Vec<i32> {
    st.cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::FetchSourceFeed { page, .. } => Some(*page),
            _ => None,
        })
        .collect()
}

#[test]
fn loaded_cover_can_be_requested_again_after_leaving_the_atlas() {
    let mut st = AppState::new(3.0);
    st.request_cover_if_needed(1, "cov:1:/a", "https://x/a.jpg");
    st.on_cover_result("cov:1:/a", true);
    st.cmds.clear();
    st.request_cover_if_needed(1, "cov:1:/a", "https://x/a.jpg");
    assert_eq!(st.cmds.len(), 1, "a cover pushed out of the atlas must be fetched again");
}

#[test]
fn a_cover_with_no_room_in_the_store_is_not_asked_for_again_until_something_changes() {
    let mut st = AppState::new(3.0);
    st.request_cover_if_needed(1, "cov:1:/a", "https://x/a.jpg");
    st.on_cover_unplaced("cov:1:/a");
    st.cmds.clear();
    for _ in 0..5 {
        st.request_cover_if_needed(1, "cov:1:/a", "https://x/a.jpg");
    }
    assert!(st.cmds.is_empty(), "asked again with nowhere to put it");
    st.cover_room_changed();
    st.request_cover_if_needed(1, "cov:1:/a", "https://x/a.jpg");
    assert_eq!(st.cmds.len(), 1, "asked again once there may be room");
}

#[test]
fn touching_the_page_gives_covers_with_no_room_another_go() {
    let db = crate::db::MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.request_cover_if_needed(1, "cov:1:/a", "https://x/a.jpg");
    st.on_cover_unplaced("cov:1:/a");
    // TouchMove (kind 1) must NOT clear unplaced_covers at 120 Hz while dragging.
    st.on_touch(1, 10.0, 10.0, 0, &db);
    st.cmds.clear();
    st.request_cover_if_needed(1, "cov:1:/a", "https://x/a.jpg");
    assert_eq!(st.cmds.len(), 0);
    // TouchUp (kind 2) retries covers once the gesture ends.
    st.on_touch(2, 10.0, 10.0, 16, &db);
    st.cmds.clear();
    st.request_cover_if_needed(1, "cov:1:/a", "https://x/a.jpg");
    assert_eq!(st.cmds.len(), 1);
}

#[test]
fn failed_cover_waits_before_retrying() {
    let mut st = AppState::new(3.0);
    st.clock_ms = 1_000;
    st.request_cover_if_needed(1, "cov:1:/a", "https://x/a.jpg");
    st.on_cover_result("cov:1:/a", false);
    st.cmds.clear();
    st.request_cover_if_needed(1, "cov:1:/a", "https://x/a.jpg");
    assert!(st.cmds.is_empty(), "no retry straight away");
    st.clock_ms = 1_000 + 31_000;
    st.request_cover_if_needed(1, "cov:1:/a", "https://x/a.jpg");
    assert_eq!(st.cmds.len(), 1, "retried after the wait");
}

#[test]
fn browse_keeps_one_page_ahead_and_asks_once() {
    let (_db, mut st) = browse_state();
    st.max_scroll = 5000.0;
    st.scroll_y = 0.0;
    st.maybe_load_more_browse(2000.0);
    assert_eq!(fetch_feed_pages(&st), vec![2], "page 2 while page 1 is read");
    st.maybe_load_more_browse(2000.0);
    assert_eq!(fetch_feed_pages(&st), vec![2], "not twice while loading");
}

#[test]
fn browse_fills_a_short_first_page_and_stops_on_error() {
    let (db, mut st) = browse_state();
    st.max_scroll = 0.0;
    st.maybe_load_more_browse(2000.0);
    assert_eq!(fetch_feed_pages(&st), vec![2], "a page shorter than the screen loads the next one");
    st.cmds.clear();
    st.on_source_feed_loaded(7, 2, vec![], true, Some("HTTP 500".into()), &db);
    st.maybe_load_more_browse(2000.0);
    assert!(fetch_feed_pages(&st).is_empty(), "an error must not loop");
    st.retry_browse();
    assert_eq!(fetch_feed_pages(&st), vec![2], "retry asks for the page that failed");
}

#[test]
fn tapping_empty_space_in_browse_does_not_load_more() {
    let (db, mut st) = browse_state();
    st.max_scroll = 5000.0;
    st.on_touch(0, 540.0, 2300.0, 0, &db);
    st.on_touch(2, 540.0, 2300.0, 50, &db);
    assert!(fetch_feed_pages(&st).is_empty());
}

#[test]
fn day_labels() {
    let day = 86_400_000i64;
    let now = 20_000 * day + 10 * 3_600_000; // 2024-10-04 10:00 UTC (Fri)
    assert_eq!(day_label(now - 3_600_000, now, 0), "Today");
    assert_eq!(day_label(now - day, now, 0), "Yesterday");
    assert_eq!(day_label(now - 3 * day, now, 0), "3 days ago");
    assert_eq!(day_label(now - 30 * day, now, 0), "Sep 4, 2024");
    assert_eq!(day_label(now + day, now, 0), "Tomorrow");
    assert_eq!(day_label(now + 2 * day, now, 0), "Sun, Oct 6");
    assert_eq!(day_label(now + 3 * day, now, 0), "Mon, Oct 7");
    assert_eq!(day_label(now + 7 * day, now, 0), "Fri, Oct 11");
    assert_eq!(day_label(now + 30 * day, now, 0), "Nov 3, 2024");
    // 23:30 UTC yesterday is already today at UTC+7
    assert_eq!(day_label(now - 11 * 3_600_000 + 30 * 60_000, now, 7 * 3_600_000), "Today");
    // 23:30 UTC today is already tomorrow at UTC+7
    assert_eq!(day_label(now + 13 * 3_600_000 + 30 * 60_000, now, 7 * 3_600_000), "Tomorrow");
    // 23:30 UTC tomorrow is already Sun, Oct 6 at UTC+7
    assert_eq!(day_label(now + 37 * 3_600_000 + 30 * 60_000, now, 7 * 3_600_000), "Sun, Oct 6");
}

#[test]
fn updates_rows_put_a_header_before_each_day() {
    let day = 86_400_000i64;
    let mut st = AppState::new(1.0);
    st.clock_ms = (20_000 * day + 10 * 3_600_000) as u64;
    let now = st.clock_ms as i64;
    let e = |t: i64, manga_id: i64| UpdateEntry { date_fetch_ms: t, manga_id, ..Default::default() };
    st.updates = vec![e(now - 1000, 1), e(now - 2000, 2), e(now - day, 1), e(now - 3 * day, 1)];
    let rows: Vec<UpdatesRow> = st.updates_layout(0.0).into_iter().map(|(_, _, r)| r).collect();
    assert_eq!(
        rows,
        vec![
            UpdatesRow::Note,
            UpdatesRow::Header("Today".into()),
            UpdatesRow::Item(0),
            UpdatesRow::Item(1),
            UpdatesRow::Header("Yesterday".into()),
            UpdatesRow::Item(2),
            UpdatesRow::Header("3 days ago".into()),
            UpdatesRow::Item(3),
        ]
    );
}

fn library_with(db: &MangaDb, n: usize) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    for i in 0..n {
        db.upsert_manga(&MangaItem {
            source_id: 5,
            url: format!("/m/{i}"),
            title: format!("Manga {i}"),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    }
    st.load_from_db(db);
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), ..Default::default() }];
    st
}

fn progress_cmds(st: &AppState) -> Vec<(usize, usize)> {
    st.cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::LibraryUpdateProgress { done, total, .. } => Some((*done, *total)),
            _ => None,
        })
        .collect()
}

#[test]
fn library_update_reports_progress_and_a_summary() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 2);
    // Mark titles as previously checked so newly arriving chapters count as updates.
    for m in &st.library {
        db.sync_chapters(m.id, &[], 1).unwrap();
    }
    assert_eq!(st.queue_library_sync(), 2);
    assert_eq!(progress_cmds(&st), vec![(0, 2)]);
    assert_eq!(st.queue_library_sync(), 0, "a second press while running starts nothing");
    st.cmds.clear();

    let ch = |u: &str| ChapterItem { url: u.into(), name: u.into(), ..Default::default() };
    st.on_chapters_loaded(5, "/m/0", vec![ch("/c1"), ch("/c2")], None, 1, &db);
    assert_eq!(progress_cmds(&st), vec![(1, 2)]);
    st.on_chapters_loaded(5, "/m/1", vec![], Some("HTTP 503".into()), 2, &db);
    assert_eq!(progress_cmds(&st), vec![(1, 2)], "the last one ends with a summary instead");
    let done = st.cmds.iter().find_map(|c| match c {
        AppCmd::LibraryUpdateDone { new_chapters, failed, .. } => Some((*new_chapters, *failed)),
        _ => None,
    });
    assert_eq!(done, Some((2, 1)));
    assert!(st.lib_sync.is_none());
    assert_eq!(st.updates.len(), 2, "the updates list is refreshed at the end");
}

#[test]
fn a_library_update_error_does_not_land_on_another_manga_page() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 2);
    let open = db.get_manga_by_source_url(5, "/m/0").unwrap().unwrap();
    st.open_manga_detail(open, &db);
    st.queue_library_sync();
    st.on_chapters_loaded(5, "/m/1", vec![], Some("HTTP 503".into()), 2, &db);
    assert!(st.detail_error.is_none());
    assert!(st.detail_loading, "the open page is still waiting for its own chapters");
}

fn reader_with_pages(db: &MangaDb) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    let m = db
        .upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "M".into(), ..Default::default() })
        .unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/c".into(), name: "1".into(), ..Default::default() }], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    let pages = (0..3).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c", pages, None, 1, db);
    st.cmds.clear();
    st
}

fn fail_reader_page(st: &mut AppState, key: &str, error: &str) {
    for attempt in 0..3 {
        st.on_page_failed(key, 0, error.into());
        if attempt < 2 {
            st.clock_ms += 10_000;
            st.tick_indicator(st.clock_ms);
        }
    }
    st.cmds.clear();
}

#[test]
fn page_progress_and_failure_are_kept_and_retry_fetches_again() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    let key = st.reader.as_ref().unwrap().page_key(0);
    st.on_page_progress(&key, 0, 40);
    assert_eq!(st.reader.as_ref().unwrap().page_progress.get(&0), Some(&40));
    fail_reader_page(&mut st, &key, "HTTP 404");
    let r = st.reader.as_ref().unwrap();
    assert_eq!(r.page_errors.get(&0).map(String::as_str), Some("HTTP 404"));
    assert!(!r.page_progress.contains_key(&0));
    st.retry_reader_page(0);
    let r = st.reader.as_ref().unwrap();
    assert!(r.page_errors.is_empty());
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageImage { page_index: 0, .. })));
}

#[test]
fn progress_for_another_chapter_is_ignored() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.on_page_failed("pg:9:/other:0", 0, "x".into());
    assert!(st.reader.as_ref().unwrap().page_errors.is_empty());
}

#[test]
fn quick_taps_turn_pages_and_never_zoom() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.reader.as_mut().unwrap().mode = ReaderMode::Ltr;
    for (i, t) in [(0u64, 1000u64), (1, 1100)] {
        let _ = i;
        st.on_touch(0, 1000.0, 1200.0, t, &db);
        st.on_touch(2, 1000.0, 1200.0, t + 40, &db);
    }
    let r = st.reader.as_ref().unwrap();
    assert_eq!(r.zoom, 1.0, "quick taps on the edge must not zoom");
    assert_eq!(r.current_page, 2, "both taps turn a page");
}

#[test]
fn tapping_retry_on_a_failed_page_fetches_it_again() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    let key = st.reader.as_ref().unwrap().page_key(0);
    fail_reader_page(&mut st, &key, "HTTP 500");
    let b = st.reader_retry_rect();
    let (x, y) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1040, &db);
    assert!(st.reader.as_ref().unwrap().page_errors.is_empty());
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageImage { page_index: 0, .. })));
}

#[test]
fn double_tap_in_the_middle_zooms_and_a_single_tap_there_toggles_the_bars_later() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.reader.as_mut().unwrap().mode = ReaderMode::Ltr;
    let hud0 = st.reader.as_ref().unwrap().hud_visible;
    st.on_touch(0, 540.0, 1200.0, 1000, &db);
    st.on_touch(2, 540.0, 1200.0, 1040, &db);
    assert_eq!(st.reader.as_ref().unwrap().hud_visible, hud0, "waits to see if a second tap follows");
    st.on_touch(0, 540.0, 1200.0, 1150, &db);
    st.on_touch(2, 540.0, 1200.0, 1190, &db);
    let r = st.reader.as_ref().unwrap();
    assert!(r.zoom > 1.5, "double tap in the middle zooms");
    assert_eq!(r.hud_visible, hud0, "a double tap does not flash the bars");
    assert_eq!(r.current_page, 0);

    st.on_touch(0, 540.0, 1200.0, 3000, &db);
    st.on_touch(2, 540.0, 1200.0, 3040, &db);
    st.on_touch(0, 540.0, 1200.0, 3100, &db);
    st.on_touch(2, 540.0, 1200.0, 3140, &db);
    assert_eq!(st.reader.as_ref().unwrap().zoom, 1.0, "double tap again zooms out");

    st.on_touch(0, 540.0, 1200.0, 5000, &db);
    st.on_touch(2, 540.0, 1200.0, 5040, &db);
    st.tick_taps(5100);
    assert_eq!(st.reader.as_ref().unwrap().hud_visible, hud0);
    st.tick_taps(5400);
    assert_eq!(st.reader.as_ref().unwrap().hud_visible, !hud0, "a lone tap in the middle toggles the bars");
}

#[test]
fn an_edge_tap_right_after_a_middle_tap_still_turns_the_page() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.reader.as_mut().unwrap().mode = ReaderMode::Ltr;
    st.on_touch(0, 540.0, 1200.0, 1000, &db);
    st.on_touch(2, 540.0, 1200.0, 1040, &db);
    st.on_touch(0, 1000.0, 1200.0, 1100, &db);
    st.on_touch(2, 1000.0, 1200.0, 1140, &db);
    let r = st.reader.as_ref().unwrap();
    assert_eq!(r.current_page, 1);
    assert_eq!(r.zoom, 1.0);
}

// --- Going back keeps the list where it was; updates taps; pull to refresh ---

fn library_and_manga(db: &MangaDb) -> (AppState, MangaItem) {
    let st = library_with(db, 3);
    let m = db.get_manga_by_source_url(5, "/m/1").unwrap().unwrap();
    let ch = |u: &str| ChapterItem { url: u.into(), name: u.into(), ..Default::default() };
    db.sync_chapters(m.id, &[ch("/c1"), ch("/c2")], 1).unwrap();
    (st, m)
}

#[test]
fn back_from_a_manga_page_returns_to_the_same_library_position() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = library_and_manga(&db);
    st.screen = Screen::Main(MainTab::Library);
    st.scroll_y = 900.0;
    st.open_manga_detail(m, &db);
    assert_eq!(st.scroll_y, 0.0, "a new page starts at the top");
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert_eq!(st.scroll_y, 900.0);
}

#[test]
fn back_from_the_reader_restores_the_manga_page_then_the_list() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = library_and_manga(&db);
    st.screen = Screen::PrivateLibrary;
    st.scroll_y = 700.0;
    st.open_manga_detail(m.clone(), &db);
    st.scroll_y = 350.0;
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    assert_eq!(st.screen, Screen::Reader);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.scroll_y, 350.0);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::PrivateLibrary);
    assert_eq!(st.scroll_y, 700.0);
}

fn updates_with_one_entry(db: &MangaDb) -> AppState {
    let (mut st, _m) = library_and_manga(db);
    st.updates = db.list_updates(120, 0).unwrap();
    st.updates.truncate(1); // one new chapter: a plain row, not a card
    st.clock_ms = 2;
    st.screen = Screen::Main(MainTab::Updates);
    st
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 10_000, db);
    st.on_touch(2, x, y, 10_040, db);
}

#[test]
fn updates_cover_opens_the_manga_page() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = updates_with_one_entry(&db);
    let p = st.updates_row_parts(0).expect("a row");
    tap(&mut st, &db, p.thumb.x + p.thumb.w * 0.5, p.row.y + p.row.h * 0.5);
    assert_eq!(st.screen, Screen::MangaDetail);
}

#[test]
fn updates_title_opens_the_reader() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = updates_with_one_entry(&db);
    let p = st.updates_row_parts(0).expect("a row");
    tap(&mut st, &db, p.text_x + 30.0, p.row.y + p.row.h * 0.5);
    assert_eq!(st.screen, Screen::Reader);
}

#[test]
fn pulling_down_at_the_top_of_a_manga_page_refreshes_it() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = library_and_manga(&db);
    st.open_manga_detail(m, &db);
    st.on_manga_details_loaded(st.detail_manga.clone().unwrap(), None, &db);
    st.detail_loading = false;
    st.cmds.clear();
    let d = st.density;
    st.on_touch(0, 500.0, 600.0, 1000, &db);
    for i in 1..=10 {
        st.on_touch(1, 500.0, 600.0 + i as f32 * 15.0 * d, 1000 + i * 16, &db);
    }
    assert!(st.pull_dist > 0.0, "the pull shows while dragging");
    st.on_touch(2, 500.0, 600.0 + 150.0 * d, 1200, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));
    assert_eq!(st.pull_dist, 0.0);
}

#[test]
fn a_short_pull_or_a_pull_from_lower_down_does_not_refresh() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = library_and_manga(&db);
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.cmds.clear();
    let d = st.density;
    st.on_touch(0, 500.0, 600.0, 1000, &db);
    st.on_touch(1, 500.0, 600.0 + 30.0 * d, 1016, &db);
    st.on_touch(2, 500.0, 600.0 + 30.0 * d, 1032, &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })), "too short");

    st.max_scroll = 2000.0;
    st.scroll_y = 400.0;
    st.on_touch(0, 500.0, 600.0, 2000, &db);
    for i in 1..=10 {
        st.on_touch(1, 500.0, 600.0 + i as f32 * 15.0 * d, 2000 + i * 16, &db);
    }
    st.on_touch(2, 500.0, 600.0 + 150.0 * d, 2200, &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })), "that drag scrolls the page up instead");
}

// --- Webtoon detection ---

fn open_manga_reader(db: &MangaDb, genre: &str, reader_mode: Option<&str>, last_page: i32) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.default_reader_mode = ReaderMode::Rtl;
    let m = db
        .upsert_manga(&MangaItem { source_id: 9, url: "/w".into(), title: "W".into(), genre: genre.into(), ..Default::default() })
        .unwrap();
    if let Some(mode) = reader_mode {
        db.set_manga_reader_mode(m.id, Some(ReaderMode::from_str(mode))).unwrap();
    }
    db.sync_chapters(m.id, &[ChapterItem { url: "/c".into(), name: "1".into(), ..Default::default() }], 1).unwrap();
    let mut chs = db.list_chapters(m.id).unwrap();
    chs[0].last_page_read = last_page;
    let m = db.get_manga_by_id(m.id).unwrap().unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    let pages = (0..6).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c", pages, None, 1, db);
    st
}

fn mode(st: &AppState) -> ReaderMode {
    st.reader.as_ref().unwrap().mode
}

#[test]
fn webtoon_tags_open_in_webtoon_mode() {
    let db = MangaDb::open_in_memory().unwrap();
    let st = open_manga_reader(&db, "Action, Manhwa, Fantasy", None, 0);
    assert_eq!(mode(&st), ReaderMode::Webtoon);
    let db = MangaDb::open_in_memory().unwrap();
    let st = open_manga_reader(&db, "Long Strip, Romance", None, 0);
    assert_eq!(mode(&st), ReaderMode::Webtoon);
}

#[test]
fn ordinary_manga_and_full_colour_manga_stay_paged() {
    let db = MangaDb::open_in_memory().unwrap();
    let st = open_manga_reader(&db, "Action, Shounen, Full Color", None, 0);
    assert_eq!(mode(&st), ReaderMode::Rtl);
}

#[test]
fn a_mode_you_chose_wins_over_detection() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = open_manga_reader(&db, "Manhwa", Some("ltr"), 0);
    assert_eq!(mode(&st), ReaderMode::Ltr);
    let key = |st: &AppState, i| st.reader.as_ref().unwrap().page_key(i);
    for i in 0..3 {
        let k = key(&st, i);
        st.on_page_size(&k, i as i32, 800, 6000, &db);
    }
    assert_eq!(mode(&st), ReaderMode::Ltr, "tall pages don't override a chosen mode either");
}

#[test]
fn detection_can_be_switched_off() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.settings.auto_webtoon = false;
    st.settings.default_reader_mode = ReaderMode::Rtl;
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/w".into(), genre: "Manhwa".into(), ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/c".into(), name: "1".into(), ..Default::default() }], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    assert_eq!(mode(&st), ReaderMode::Rtl);
}

#[test]
fn tall_pages_switch_to_webtoon_and_remember_it() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = open_manga_reader(&db, "Action", None, 0);
    assert_eq!(mode(&st), ReaderMode::Rtl);
    let k0 = st.reader.as_ref().unwrap().page_key(0);
    st.on_page_size(&k0, 0, 800, 6000, &db);
    assert_eq!(mode(&st), ReaderMode::Rtl, "one tall page isn't enough to be sure");
    let k1 = st.reader.as_ref().unwrap().page_key(1);
    st.on_page_size(&k1, 1, 720, 4000, &db);
    assert_eq!(mode(&st), ReaderMode::Webtoon);
    let id = st.reader.as_ref().unwrap().manga.id;
    assert_eq!(db.get_manga_by_id(id).unwrap().unwrap().reader_mode.as_deref(), Some(ReaderMode::Webtoon.as_str()));
}

#[test]
fn book_shaped_pages_stay_paged() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = open_manga_reader(&db, "", None, 0);
    for i in 0..4 {
        let k = st.reader.as_ref().unwrap().page_key(i);
        st.on_page_size(&k, i as i32, 1000, 1450, &db);
    }
    // a double-page spread now and then is wide, not tall
    let k = st.reader.as_ref().unwrap().page_key(4);
    st.on_page_size(&k, 4, 2000, 1450, &db);
    assert_eq!(mode(&st), ReaderMode::Rtl);
}

#[test]
fn webtoon_resumes_at_the_saved_page_until_you_touch() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = open_manga_reader(&db, "Manhwa", None, 3);
    assert_eq!(st.reader.as_ref().unwrap().strip_anchor, Some(3));
    st.on_touch(0, 500.0, 1200.0, 1000, &db);
    assert_eq!(st.reader.as_ref().unwrap().strip_anchor, None, "your own scrolling takes over");
}

#[test]
fn switching_to_webtoon_mid_chapter_keeps_the_page() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = open_manga_reader(&db, "", None, 2);
    for i in 2..4 {
        let k = st.reader.as_ref().unwrap().page_key(i);
        st.on_page_size(&k, i as i32, 800, 6000, &db);
    }
    assert_eq!(mode(&st), ReaderMode::Webtoon);
    assert_eq!(st.reader.as_ref().unwrap().strip_anchor, Some(2));
}

#[test]
fn tag_and_site_rules_follow_tachiyomi_sy() {
    // a "Manga" tag wins over everything
    assert!(!webtoon_by_tags_or_source("Manga, Webtoon", ""));
    assert!(webtoon_by_tags_or_source("Romance, Webtoon", ""));
    assert!(webtoon_by_tags_or_source("Long Strip", ""));
    assert!(webtoon_by_tags_or_source("Drama, Manhwa", ""));
    // manhua and comics read as pages
    assert!(!webtoon_by_tags_or_source("Manhua, Cultivation", ""));
    assert!(!webtoon_by_tags_or_source("Comic", ""));
    // known sites when the tags don't say
    assert!(webtoon_by_tags_or_source("", "Hiperdex"));
    assert!(webtoon_by_tags_or_source("Romance", "Toonily"));
    assert!(webtoon_by_tags_or_source("", "Webtoons.com"));
    assert!(!webtoon_by_tags_or_source("", "MangaDex"));
    assert!(!webtoon_by_tags_or_source("Action, Shounen", "Weeb Central"));
}

#[test]
fn a_manhwa_site_opens_in_webtoon_mode() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.settings.default_reader_mode = ReaderMode::Rtl;
    st.sources = vec![SourceInfo { id: 9, name: "Hiperdex".into(), ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/h".into(), ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/c".into(), name: "1".into(), ..Default::default() }], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    assert_eq!(mode(&st), ReaderMode::Webtoon);
}

// --- Extensions list: updates on top, built once and reused while scrolling ---

fn ext(name: &str, code: i64, installed: i64, sids: &[i64]) -> RepoExtension {
    RepoExtension {
        name: name.into(),
        pkg: format!("pkg.{name}"),
        lang: "en".into(),
        code,
        installed_code: installed,
        source_ids: sids.to_vec(),
        ..Default::default()
    }
}

fn ext_state() -> AppState {
    let mut st = AppState::new(3.0);
    st.ext_lang_filter = "ALL".into();
    st.library = vec![
        MangaItem { source_id: 50, ..Default::default() },
        MangaItem { source_id: 50, ..Default::default() },
    ];
    st.repo_extensions = vec![
        ext("Alpha", 1, 0, &[]),
        ext("Needed", 1, 0, &[50]),
        ext("Current", 3, 3, &[]),
        ext("Outdated", 5, 4, &[]),
        ext("Beta", 1, 0, &[]),
    ];
    st
}

#[test]
fn extensions_with_an_update_come_first() {
    let st = ext_state();
    let names: Vec<String> = st.filtered_repo_extensions().into_iter().map(|e| e.name).collect();
    assert_eq!(names, vec!["Outdated", "Current", "Needed", "Alpha", "Beta"]);
}

#[test]
fn extension_list_is_reused_until_something_changes() {
    let mut st = ext_state();
    let a = st.extensions_view();
    let b = st.extensions_view();
    assert!(std::sync::Arc::ptr_eq(&a, &b), "scrolling must not rebuild the list");
    assert_eq!(a.iter().find(|(e, _)| e.name == "Needed").map(|(_, n)| *n), Some(2));
    st.ext_query = "alp".into();
    let c = st.extensions_view();
    assert_eq!(c.len(), 1);
    st.repo_extensions[0].installed_code = 1;
    st.ext_query.clear();
    let d = st.extensions_view();
    assert!(!std::sync::Arc::ptr_eq(&a, &d), "installing something rebuilds it");
}

#[test]
fn library_search_matches_tags_and_description() {
    let db = MangaDb::open_in_memory().unwrap();
    for (url, title, genre, desc) in [
        ("/a", "Alpha", "Romance, School Life", "A quiet story."),
        ("/b", "Beta", "Action", "A ninja hides in Tokyo."),
        ("/c", "Gamma", "Comedy", "Nothing to see."),
    ] {
        db.upsert_manga(&MangaItem {
            source_id: 1,
            url: url.into(),
            title: title.into(),
            genre: genre.into(),
            description: desc.into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    }
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    let titles = |st: &AppState| st.visible_library().into_iter().map(|m| m.title).collect::<Vec<_>>();
    st.library_query = "school life".into();
    assert_eq!(titles(&st), vec!["Alpha"]);
    st.library_query = "NINJA".into();
    assert_eq!(titles(&st), vec!["Beta"], "the description is searched too");
}

#[test]
#[ignore = "timing only: cargo test -p manga-core --release extension_list_cost -- --ignored --nocapture"]
fn extension_list_cost() {
    let mut st = AppState::new(3.0);
    st.ext_lang_filter = "EN".into();
    st.sources = (0..150).map(|i| SourceInfo { id: i, ..Default::default() }).collect();
    st.library = (0..382).map(|i| MangaItem { source_id: i % 300, ..Default::default() }).collect();
    st.repo_extensions = (0..1729)
        .map(|i| RepoExtension {
            name: format!("Ext {i}"),
            pkg: format!("eu.kanade.tachiyomi.extension.en.e{i}"),
            lang: if i % 3 == 0 { "en".into() } else { "ja".into() },
            code: 10,
            installed_code: if i % 40 == 0 { 9 } else { 0 },
            source_ids: vec![i as i64, i as i64 + 5000],
            ..Default::default()
        })
        .collect();
    // what every frame used to do: the full list plus three library scans per extension
    let t = std::time::Instant::now();
    for _ in 0..20 {
        let list = st.filtered_repo_extensions();
        for e in &list {
            std::hint::black_box(st.needed_manga_count(e) + st.needed_manga_count(e) + st.needed_manga_count(e));
        }
    }
    let old = t.elapsed().as_secs_f64() * 1000.0 / 20.0;
    let _ = st.extensions_view();
    let t = std::time::Instant::now();
    for _ in 0..20 {
        std::hint::black_box(st.extensions_view());
    }
    let new = t.elapsed().as_secs_f64() * 1000.0 / 20.0;
    println!("per frame: old-style {old:.2} ms, now {new:.3} ms (a 120 Hz frame is 8.3 ms)");
}

// --- Page bar: drag to a page, and it follows the reading direction ---

fn reader_two_chapters(db: &MangaDb, mode_: ReaderMode) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.auto_webtoon = false;
    st.settings.default_reader_mode = mode_;
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), ..Default::default() }).unwrap();
    let ch = |u: &str| ChapterItem { url: u.into(), name: u.into(), ..Default::default() };
    db.sync_chapters(m.id, &[ch("/c2"), ch("/c1")], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 1);
    let pages = (0..10).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c1", pages, None, 1, db);
    st.reader.as_mut().unwrap().hud_visible = true;
    st.cmds.clear();
    st
}

fn page(st: &AppState) -> usize {
    st.reader.as_ref().unwrap().current_page
}

#[test]
fn dragging_the_bar_goes_to_that_page_ltr() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_two_chapters(&db, ReaderMode::Ltr);
    let bar = st.reader_bar();
    let y = bar.y + bar.h * 0.5;
    st.on_touch(0, bar.x, y, 1000, &db);
    assert_eq!(page(&st), 0);
    st.on_touch(1, bar.x + bar.w * 0.5, y, 1050, &db);
    assert_eq!(page(&st), 5, "the page follows the finger while dragging");
    st.on_touch(1, bar.x + bar.w, y, 1100, &db);
    st.on_touch(2, bar.x + bar.w, y, 1150, &db);
    let r = st.reader.as_ref().unwrap();
    assert_eq!(r.current_page, 9);
    assert_eq!(r.page_drag_x, 0.0, "dragging the bar must not swipe the page");
    assert!(r.hud_visible, "and must not hide the bars");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageImage { page_index: 9, .. })), "pages load where you stop");
}

#[test]
fn the_bar_runs_right_to_left_for_rtl() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_two_chapters(&db, ReaderMode::Rtl);
    let bar = st.reader_bar();
    let y = bar.y + bar.h * 0.5;
    st.on_touch(0, bar.x + bar.w - 1.0, y, 1000, &db);
    assert!(st.scrubbing);
    assert_eq!(page(&st), 0, "page 1 sits at the right end");
    st.on_touch(1, bar.x, y, 1050, &db);
    st.on_touch(2, bar.x, y, 1100, &db);
    assert_eq!(page(&st), 9);
}

#[test]
fn rtl_puts_next_chapter_on_the_left() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_two_chapters(&db, ReaderMode::Rtl);
    let (l, rr) = (st.reader_chapter_button(true), st.reader_chapter_button(false));
    let y = l.y + l.h * 0.5;
    let (lx, rx) = (l.x + l.w * 0.5, rr.x + rr.w * 0.5);
    st.on_touch(0, lx, y, 1000, &db);
    st.on_touch(2, lx, y, 1040, &db);
    assert_eq!(st.reader.as_ref().unwrap().chapter_idx, 0, "left is NEXT in right-to-left");

    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_two_chapters(&db, ReaderMode::Ltr);
    st.on_touch(0, rx, y, 1000, &db);
    st.on_touch(2, rx, y, 1040, &db);
    assert_eq!(st.reader.as_ref().unwrap().chapter_idx, 0, "right is NEXT in left-to-right");
}

#[test]
fn dragging_the_bar_in_webtoon_mode_moves_the_strip() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_two_chapters(&db, ReaderMode::Webtoon);
    let bar = st.reader_bar();
    let y = bar.y + bar.h * 0.5;
    st.on_touch(0, bar.x, y, 1000, &db);
    st.on_touch(1, bar.x + bar.w * 0.5, y, 1050, &db);
    st.on_touch(2, bar.x + bar.w * 0.5, y, 1100, &db);
    let r = st.reader.as_ref().unwrap();
    assert_eq!(r.current_page, 5);
    assert_eq!(r.strip_anchor, Some(5));
}

#[test]
fn dragging_from_page_14_to_70_loads_only_around_70() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.auto_webtoon = false;
    st.settings.default_reader_mode = ReaderMode::Ltr;
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/c".into(), name: "1".into(), ..Default::default() }], 1).unwrap();
    let mut chs = db.list_chapters(m.id).unwrap();
    chs[0].last_page_read = 13;
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    let pages = (0..100).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c", pages, None, 1, &db);
    st.reader.as_mut().unwrap().hud_visible = true;
    st.cmds.clear();

    let bar = st.reader_bar();
    let y = bar.y + bar.h * 0.5;
    let x_for = |p: usize| bar.x + bar.w * p as f32 / 99.0;
    st.on_touch(0, x_for(13), y, 1000, &db);
    for (i, p) in (14..=69).enumerate() {
        st.on_touch(1, x_for(p), y, 1010 + i as u64 * 10, &db);
    }
    let fetched = |st: &AppState| {
        let mut v: Vec<i32> = st
            .cmds
            .iter()
            .filter_map(|c| match c {
                AppCmd::FetchPageImage { page_index, .. } => Some(*page_index),
                _ => None,
            })
            .collect();
        v.sort();
        v
    };
    assert!(fetched(&st).is_empty(), "nothing loads while the finger moves");
    st.on_touch(2, x_for(69), y, 2000, &db);
    assert_eq!(st.reader.as_ref().unwrap().current_page, 69, "page 70");
    assert_eq!(fetched(&st), (67..=73).collect::<Vec<_>>(), "only mobile-bounded pages 68-74 load");
}

#[test]
fn reader_opens_with_the_bars_hidden() {
    let db = MangaDb::open_in_memory().unwrap();
    let st = reader_with_pages(&db);
    assert!(!st.reader.as_ref().unwrap().hud_visible, "page number, chapter and layout bars start hidden");
}

fn library_with_duplicate_chapters(dedup: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = db.load_settings();
    s.dedup_chapters = dedup;
    db.save_settings(&s).unwrap();
    let m = db.upsert_manga(&MangaItem { source_id: 1, url: "/m".into(), title: "M".into(), ..Default::default() }).unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
    let ch = |url: &str, name: &str, num: f32, scan: &str| ChapterItem {
        url: url.into(),
        name: name.into(),
        chapter_number: num,
        scanlator: scan.into(),
        ..Default::default()
    };
    let chapters = vec![
        ch("/1a", "Ch. 1", 1.0, "A"),
        ch("/1b", "Ch. 1", 1.0, "B"),
        ch("/2a", "Ch. 2", 2.0, "A"),
        ch("/2b", "Ch. 2", 2.0, "B"),
        ch("/3a", "Chapter 3", -1.0, "A"),
        ch("/3b", "Ch. 3", 3.0, "B"),
        ch("/x", "Extra", -1.0, "A"),
    ];
    db.sync_chapters(m.id, &chapters, 1).unwrap();
    let read_one = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.url == "/1a").unwrap();
    db.set_chapter_read(read_one.id, true).unwrap();
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    (db, st)
}

#[test]
fn library_unread_badge_skips_duplicate_chapters_when_dedup_is_on() {
    let (_db, st) = library_with_duplicate_chapters(true);
    let m = &st.library[0];
    assert_eq!(m.unread_count, 3, "chapter 2, chapter 3 and Extra; chapter 1 was read in one copy");
    assert_eq!(m.total_chapters, 4);
}

#[test]
fn library_unread_badge_counts_every_copy_when_dedup_is_off() {
    let (_db, st) = library_with_duplicate_chapters(false);
    let m = &st.library[0];
    assert_eq!(m.unread_count, 6);
    assert_eq!(m.total_chapters, 7);
}

#[test]
fn turning_dedup_on_updates_the_library_badges() {
    let (db, mut st) = library_with_duplicate_chapters(false);
    st.set_dedup_chapters(true, &db);
    assert_eq!(st.library[0].unread_count, 3);
}

#[test]
fn library_list_is_rebuilt_at_most_every_1500ms_during_an_update() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 3);
    st.queue_library_sync();
    let ch = |u: &str| ChapterItem { url: u.into(), name: u.into(), ..Default::default() };
    let unread = |st: &AppState, url: &str| st.library.iter().find(|m| m.url == url).unwrap().unread_count;
    st.clock_ms = 10_000;
    st.on_chapters_loaded(5, "/m/0", vec![ch("/a1"), ch("/a2")], None, 1, &db);
    assert_eq!(unread(&st, "/m/0"), 2, "the first answer shows straight away");
    st.clock_ms = 10_500;
    st.on_chapters_loaded(5, "/m/1", vec![ch("/b1")], None, 2, &db);
    assert_eq!(unread(&st, "/m/1"), 0, "too soon after the last rebuild");
    st.clock_ms = 10_600;
    st.on_chapters_loaded(5, "/m/2", vec![ch("/c1")], None, 3, &db);
    assert_eq!(unread(&st, "/m/1"), 1, "the end of the update rebuilds the list");
    assert_eq!(unread(&st, "/m/2"), 1);
}

/// Four library manga: /m/0 completed, /m/1 with an unread chapter, /m/2 never started,
/// /m/3 ongoing, started and fully read.
fn library_for_skips(db: &MangaDb) -> AppState {
    let mut st = library_with(db, 4);
    let id = |u: &str| db.get_manga_by_source_url(5, u).unwrap().unwrap().id;
    let ch = |u: &str| ChapterItem { url: u.into(), name: u.into(), ..Default::default() };
    let mut done = MangaItem { status: 2, ..db.get_manga_by_id(id("/m/0")).unwrap().unwrap() };
    done.in_library = true;
    db.upsert_manga(&done).unwrap();
    for (u, chs, read) in [("/m/0", vec!["/a"], true), ("/m/1", vec!["/b1", "/b2"], false), ("/m/2", vec!["/c"], false), ("/m/3", vec!["/d"], true)] {
        let mid = id(u);
        db.sync_chapters(mid, &chs.iter().map(|c| ch(c)).collect::<Vec<_>>(), 1).unwrap();
        let list = db.list_chapters(mid).unwrap();
        if read {
            for c in &list {
                db.set_chapter_read(c.id, true).unwrap();
            }
        } else if u == "/m/1" {
            db.set_chapter_read(list[0].id, true).unwrap();
        }
    }
    st.load_from_db(db);
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), ..Default::default() }];
    st
}

fn queued_urls(st: &AppState) -> Vec<String> {
    let mut v: Vec<String> = st
        .cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::FetchChapters { manga_url, .. } => Some(manga_url.clone()),
            _ => None,
        })
        .collect();
    v.sort();
    v
}

#[test]
fn library_update_checks_everything_by_default() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_for_skips(&db);
    assert_eq!(st.queue_library_sync(), 4);
}

#[test]
fn library_update_skips_completed_manga_when_asked() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_for_skips(&db);
    st.settings.update_skip_completed = true;
    st.queue_library_sync();
    assert_eq!(queued_urls(&st), vec!["/m/1", "/m/2", "/m/3"]);
}

#[test]
fn library_update_skips_unstarted_manga_when_asked() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_for_skips(&db);
    st.settings.update_skip_not_started = true;
    st.queue_library_sync();
    assert_eq!(queued_urls(&st), vec!["/m/0", "/m/1", "/m/3"]);
}

#[test]
fn library_update_skips_manga_with_unread_chapters_when_asked() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_for_skips(&db);
    st.settings.update_skip_unread = true;
    st.queue_library_sync();
    assert_eq!(queued_urls(&st), vec!["/m/0", "/m/3"]);
}

#[test]
fn update_skip_settings_are_saved() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = db.load_settings();
    s.update_skip_completed = true;
    s.update_skip_not_started = true;
    s.update_skip_unread = true;
    db.save_settings(&s).unwrap();
    let back = db.load_settings();
    assert!(back.update_skip_completed && back.update_skip_not_started && back.update_skip_unread);
}

#[test]
fn library_settings_rows_toggle_the_update_skips() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_for_skips(&db);
    st.screen = Screen::SettingsSub(SettingsSection::Library);
    for (i, (row, check)) in [(4usize, 0usize), (5, 1), (6, 2)].into_iter().enumerate() {
        let r = st.settings_row_rect(SettingsSection::Library, row);
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let t = 10_000 + i as u64 * 1_000;
        st.on_touch(0, x, y, t, &db);
        st.on_touch(2, x, y, t + 40, &db);
        let s = db.load_settings();
        let got = [s.update_skip_completed, s.update_skip_not_started, s.update_skip_unread];
        assert!(got[check], "row {row} switches its setting on");
    }
}

const KEIYOUSHI: &str = "https://github.com/keiyoushi/extensions/raw/repo/index.pb";

#[test]
fn repo_names_come_from_the_github_owner_and_project() {
    assert_eq!(repo_label(KEIYOUSHI), "keiyoushi/extensions");
    assert_eq!(repo_label("https://raw.githubusercontent.com/yuzono/cursed-manga-repo/repo/index.min.json"), "yuzono/cursed-manga-repo");
    assert_eq!(repo_label("https://example.com/tachi/index.min.json"), "example.com");
}

fn repos_state() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    db.add_repo(KEIYOUSHI, "repo").unwrap();
    db.add_repo("https://github.com/yuzono/cursed-manga-repo/raw/repo", "repo").unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    let ext = |pkg: &str, base: &str| RepoExtension { pkg: pkg.into(), name: pkg.into(), repo_base_url: base.into(), ..Default::default() };
    st.repo_extensions = vec![
        ext("a", "https://github.com/keiyoushi/extensions/raw/repo"),
        ext("b", "https://github.com/keiyoushi/extensions/raw/repo"),
        ext("c", "https://github.com/yuzono/cursed-manga-repo/raw/repo"),
    ];
    st.push_screen(Screen::Extensions);
    st.cmds.clear();
    (db, st)
}

#[test]
fn each_repo_shows_how_many_extensions_it_has() {
    let (_db, st) = repos_state();
    assert_eq!(st.repo_extension_count(&st.repos[0]), 2);
    assert_eq!(st.repo_extension_count(&st.repos[1]), 1, "a repo saved without index.pb still matches");
}

#[test]
fn sibling_lists_in_same_folder_keep_distinct_counts_and_do_not_overwrite_each_other() {
    let main_url = "https://raw.githubusercontent.com/holo-collab/holo-ext-convert/repo/index.json";
    let adult_url = "https://raw.githubusercontent.com/holo-collab/holo-ext-convert/repo/index-adult.json";
    let base = "https://raw.githubusercontent.com/holo-collab/holo-ext-convert/repo";

    let db = MangaDb::open_in_memory().unwrap();
    db.add_repo(main_url, "holo-collab/holo-ext-convert").unwrap();
    db.add_repo(adult_url, "holo-collab/holo-ext-convert").unwrap();

    let mut st = AppState::new(3.0);
    st.load_from_db(&db);

    let mk = |pkg: &str, kind: i32| RepoExtension {
        pkg: pkg.into(),
        name: pkg.into(),
        repo_base_url: base.into(),
        kind,
        ..Default::default()
    };

    // Load main list (2 manga + 1 anime), then sibling adult list (2 manga) from the same base folder.
    st.on_repo_list_loaded(main_url, vec![mk("m1", 0), mk("m2", 0), mk("a1", 1)], &db, 100);
    st.on_repo_list_loaded(adult_url, vec![mk("n1", 0), mk("n2", 0)], &db, 101);

    assert_eq!(st.repo_extensions.len(), 5, "loading index-adult.json must not wipe index.json");
    assert_eq!(st.repo_extension_count(&st.repos[0]), 3);
    assert_eq!(st.repo_extension_count(&st.repos[1]), 2);
    assert_eq!(st.repo_kind_label(&st.repos[0]), "Manga + anime");
    assert_eq!(st.repo_kind_label(&st.repos[1]), "Manga");

    // Simulate relaunch with legacy cached rows that lack `repo_url`.
    let legacy_main = vec![mk("m1", 0), mk("m2", 0), mk("a1", 1)];
    let legacy_adult = vec![mk("n1", 0), mk("n2", 0)];
    db.save_repo_list(main_url, &legacy_main, 100).unwrap();
    db.save_repo_list(adult_url, &legacy_adult, 101).unwrap();
    let mut relaunched = AppState::new(3.0);
    relaunched.load_from_db(&db);
    assert_eq!(relaunched.repo_extensions.len(), 5);
    assert_eq!(relaunched.repo_extension_count(&relaunched.repos[0]), 3);
    assert_eq!(relaunched.repo_extension_count(&relaunched.repos[1]), 2);
    assert_eq!(relaunched.repo_kind_label(&relaunched.repos[0]), "Manga + anime");
    assert_eq!(relaunched.repo_kind_label(&relaunched.repos[1]), "Manga");

    // Editing the adult repo must only drop the adult repo's extensions, not the main repo's.
    relaunched.editing_repo = Some(relaunched.repos[1].id);
    relaunched.on_prompt_result(PROMPT_EDIT_REPO, "https://example.org/other/index.json".into(), &db);
    assert_eq!(relaunched.repo_extension_count(&relaunched.repos[0]), 3);
    assert_eq!(relaunched.repo_extensions.len(), 3);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect, t: u64) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.clock_ms = t;
    st.on_touch(0, x, y, t, db);
    st.on_touch(2, x, y, t + 40, db);
}

#[test]
fn removing_a_repo_takes_two_taps() {
    let (db, mut st) = repos_state();
    let b = st.repo_remove_rect(0);
    tap_rect(&mut st, &db, b, 10_000);
    assert_eq!(db.list_repos().unwrap().len(), 2, "one tap only asks for a second");
    tap_rect(&mut st, &db, b, 11_000);
    assert_eq!(db.list_repos().unwrap().len(), 1);
    assert!(db.list_repos().unwrap()[0].url.contains("yuzono"));
}

#[test]
fn a_late_second_tap_does_not_remove_the_repo() {
    let (db, mut st) = repos_state();
    let b = st.repo_remove_rect(0);
    tap_rect(&mut st, &db, b, 10_000);
    tap_rect(&mut st, &db, b, 20_000);
    assert_eq!(db.list_repos().unwrap().len(), 2, "the first tap expired, so this one asks again");
}

#[test]
fn refresh_fetches_only_that_repo() {
    let (db, mut st) = repos_state();
    let b = st.repo_refresh_rect(1);
    tap_rect(&mut st, &db, b, 10_000);
    let urls: Vec<_> = st.cmds.iter().filter_map(|c| match c {
        AppCmd::FetchRepoIndex { repo_url } => Some(repo_url.clone()),
        _ => None,
    }).collect();
    assert_eq!(urls, vec!["https://github.com/yuzono/cursed-manga-repo/raw/repo".to_string()]);
}

#[test]
fn tapping_a_repo_card_elsewhere_does_nothing() {
    let (db, mut st) = repos_state();
    let card = st.repo_card_rect(0);
    let r = Rect::new(card.x + 10.0, card.y + 10.0, 20.0, 20.0);
    tap_rect(&mut st, &db, r, 10_000);
    assert_eq!(db.list_repos().unwrap().len(), 2);
    assert!(st.cmds.iter().all(|c| !matches!(c, AppCmd::FetchRepoIndex { .. })));
}

#[test]
fn closing_web_view_reloads_a_list_that_failed() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.open_source(SourceInfo { id: 7, name: "Src".into(), ..Default::default() });
    st.on_source_feed_loaded(7, 1, vec![], false, Some("Cloudflare: open WebView".into()), &db);
    st.cmds.clear();
    st.on_webview_closed();
    assert_eq!(fetch_feed_pages(&st), vec![1], "the first page is asked for again");
    assert!(st.browse_error.is_none());
    assert!(st.browse_loading);
}

#[test]
fn closing_web_view_retries_the_failed_next_page() {
    let (db, mut st) = browse_state();
    st.load_more_browse();
    st.on_source_feed_loaded(7, 2, vec![], false, Some("HTTP 403".into()), &db);
    st.cmds.clear();
    st.on_webview_closed();
    assert_eq!(fetch_feed_pages(&st), vec![2]);
}

#[test]
fn closing_web_view_leaves_a_working_list_alone() {
    let (_db, mut st) = browse_state();
    st.on_webview_closed();
    assert!(fetch_feed_pages(&st).is_empty());
}

#[test]
fn closing_web_view_refreshes_a_failed_manga_page() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    let m = db.upsert_manga(&MangaItem { source_id: 7, url: "/m".into(), title: "M".into(), ..Default::default() }).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.detail_error = Some("Cloudflare".into());
    st.cmds.clear();
    st.on_webview_closed();
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));
}

/// A manga with no description has its chapter list drawn right under the
/// action bar; a tap on the first row must open that row.
#[test]
fn a_short_manga_page_opens_the_chapter_tapped() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2160.0;
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "K".into(), ..Default::default() }).unwrap();
    let chs = [("/c2", "Ch.2", 2.0), ("/c1", "Ch.1", 1.0)]
        .map(|(u, n, k)| ChapterItem { url: u.into(), name: n.into(), chapter_number: k, ..Default::default() });
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.open_manga_detail(m, &db);
    // The first chapter row, where the page's layout puts it.
    let row = st.title_row_rect(0).expect("the first row is on a short page");
    let (x, y) = (row.x + 60.0, row.y + row.h * 0.5);
    st.on_touch(0, x, y, 0, &db);
    st.on_touch(2, x, y, 40, &db);
    assert_eq!(st.screen, Screen::Reader);
    let ch = st.reader.as_ref().and_then(|r| r.chapter()).map(|c| c.name.clone());
    assert_eq!(ch.as_deref(), Some("Ch.2"), "the row drawn first is the one opened");
}

pub(crate) fn one_history_entry(db: &MangaDb) {
    let m = db.upsert_manga(&MangaItem { source_id: 1, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/c1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }], 1000).unwrap();
    let c = db.list_chapters(m.id).unwrap();
    db.update_chapter_progress(c[0].id, m.id, 3, 10, false, 2000, true).unwrap();
}

/// Answers the shared question that is up: its red button (`yes`) or Cancel. Panics when no
/// question is up, so a test cannot pass by never asking.
pub(crate) fn answer_question(st: &mut AppState, db: &MangaDb, yes: bool) {
    let (_, [cancel, go]) = st.history_dialog_rects().expect("a question is up");
    let r = if yes { go } else { cancel };
    st.on_touch(0, r.x + r.w * 0.5, r.y + r.h * 0.5, 9000, db);
    st.on_touch(2, r.x + r.w * 0.5, r.y + r.h * 0.5, 9040, db);
}

#[test]
fn clearing_history_asks_in_the_shared_question_and_only_its_red_button_clears() {
    let db = MangaDb::open_in_memory().unwrap();
    one_history_entry(&db);
    let mut st = AppState::new(1.5);
    st.width = 540.0;
    st.height = 1200.0;
    st.history = db.list_history(120, 0).unwrap();
    st.clear_history_asked(&db, false);
    assert_eq!(db.list_history(10, 0).unwrap().len(), 1, "asking clears nothing");
    let d = st.history_dialog.clone().expect("a real question, not a message");
    assert!(d.title.ends_with('?') && d.title.contains("manga"), "{}", d.title);
    assert_eq!(d.go, "Clear");
    answer_question(&mut st, &db, false);
    assert!(st.history_dialog.is_none());
    assert_eq!(db.list_history(10, 0).unwrap().len(), 1, "Cancel keeps it");
    st.clear_history_asked(&db, false);
    answer_question(&mut st, &db, true);
    assert!(db.list_history(10, 0).unwrap().is_empty());
    assert!(st.history.is_empty());
    assert!(st.history_dialog.is_none());
}

#[test]
fn leaving_a_strip_saves_the_page_it_was_scrolled_to() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    let r = st.reader.as_mut().unwrap();
    r.mode = ReaderMode::Webtoon;
    // Scrolling the strip only moves the page shown; nothing was saved on the way.
    r.current_page = 1;
    let (manga, chapter) = (r.manga.id, r.chapters[0].id);
    st.handle_back(&db);
    let saved = db.list_chapters(manga).unwrap().into_iter().find(|c| c.id == chapter).unwrap();
    assert_eq!(saved.last_page_read, 1, "the place is kept");
    assert_eq!(db.list_history(10, 0).unwrap().len(), 1, "and it shows in History");
}

#[test]
fn choosing_the_long_strip_mid_chapter_stays_on_the_page_being_read() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.reader.as_mut().unwrap().current_page = 2;
    st.set_reader_mode(ReaderMode::Webtoon, &db);
    let r = st.reader.as_ref().unwrap();
    assert_eq!(r.strip_anchor, Some(2), "the strip opens at the page that was open");
    // Going back to pages leaves no anchor behind.
    st.set_reader_mode(ReaderMode::Rtl, &db);
    assert_eq!(st.reader.as_ref().unwrap().strip_anchor, None);
    assert_eq!(st.reader.as_ref().unwrap().current_page, 2);
}

#[test]
fn closing_the_app_keeps_the_page_being_read() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    let r = st.reader.as_mut().unwrap();
    r.mode = ReaderMode::Webtoon;
    r.current_page = 2;
    let manga = r.manga.id;
    st.on_closing(&db);
    assert_eq!(db.list_chapters(manga).unwrap()[0].last_page_read, 2);
}

#[test]
fn chapter_edges_say_first_and_last_in_plain_words() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.reader.as_mut().unwrap().mode = ReaderMode::Ltr;
    st.reader_switch_chapter(1, 0, &db);
    assert_eq!(Some(st.toast_msg.as_str()), Some("First chapter"));
    st.reader_switch_chapter(-1, 0, &db);
    assert_eq!(Some(st.toast_msg.as_str()), Some("Last chapter"));
    st.reader.as_mut().unwrap().mode = ReaderMode::Rtl;
    st.reader_switch_chapter(1, 0, &db);
    let t = st.toast_msg.clone();
    assert!(t.starts_with("This is the first chapter") && t.contains("right to left") && t.contains("left side to go forward"), "{t}");
}

#[test]
fn a_failed_download_says_where_to_look() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = library_and_manga(&db);
    let ch = db.list_chapters(m.id).unwrap().remove(0);
    st.open_manga_detail(m, &db);
    st.downloading_chapters.insert(ch.id, (0, 0));
    st.on_chapter_download_done(ch.id, String::new(), Some("HTTP 404".into()), &db);
    assert!(st.toast_msg.starts_with("Download failed: HTTP 404") && st.toast_msg.ends_with("See More > Downloads"), "{}", st.toast_msg);
}

#[test]
fn first_chapter_ever_shows_where_to_tap_once() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.reader.as_mut().unwrap().hint = true;
    st.settings.reader_hint_seen = false;
    st.reader.as_mut().unwrap().mode = ReaderMode::Rtl;
    let zones = st.reader_hint_zones();
    let labels: Vec<&str> = zones.iter().map(|z| z.1.as_str()).collect();
    assert_eq!(labels, ["Next page", "Menu", "Previous page"], "right to left: left side goes forward");
    assert!(zones[0].0.x < 1.0 && zones[2].0.x > 700.0);
    // The first tap only puts the guide away; it doesn't turn the page.
    st.on_touch(0, 50.0, 1200.0, 1000, &db);
    st.on_touch(2, 50.0, 1200.0, 1040, &db);
    assert!(st.reader_hint_zones().is_empty());
    assert_eq!(st.reader.as_ref().unwrap().current_page, 0);
    assert!(db.load_settings().reader_hint_seen, "remembered for next time");
    // Never again, even in a new chapter.
    let m = st.reader.as_ref().unwrap().manga.clone();
    let chs = st.reader.as_ref().unwrap().chapters.clone();
    st.open_reader(m, chs, 0);
    assert!(st.reader_hint_zones().is_empty());
}

#[test]
fn left_to_right_guide_points_forward_on_the_right() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.reader.as_mut().unwrap().hint = true;
    st.reader.as_mut().unwrap().mode = ReaderMode::Ltr;
    let zones = st.reader_hint_zones();
    let labels: Vec<&str> = zones.iter().map(|z| z.1.as_str()).collect();
    assert_eq!(labels, ["Previous page", "Menu", "Next page"]);
    st.reader.as_mut().unwrap().mode = ReaderMode::Webtoon;
    let zones = st.reader_hint_zones();
    let labels: Vec<&str> = zones.iter().map(|z| z.1.as_str()).collect();
    assert_eq!(labels, ["Menu"]);
}

#[test]
fn swiping_or_scrolling_reader_dismisses_hint_and_still_moves() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.reader.as_mut().unwrap().hint = true;
    st.settings.reader_hint_seen = false;
    st.reader.as_mut().unwrap().mode = ReaderMode::Rtl;
    assert!(!st.reader_hint_zones().is_empty());

    // Horizontal swipe right in RTL advances to page 1 AND dismisses the tap-zone guide.
    st.on_touch(0, 200.0, 1000.0, 1000, &db);
    st.on_touch(1, 520.0, 1000.0, 1040, &db);
    assert!(st.reader_hint_zones().is_empty(), "swiping dismisses the reader hint immediately");
    assert!(db.load_settings().reader_hint_seen, "dismissal is persisted to settings");
    st.on_touch(2, 760.0, 1000.0, 1080, &db);
    assert_eq!(st.reader.as_ref().unwrap().current_page, 1, "the swipe still turns the page");

    // Webtoon vertical scroll also dismisses the hint immediately while scrolling.
    st.reader.as_mut().unwrap().mode = ReaderMode::Webtoon;
    st.reader.as_mut().unwrap().strip_max_scroll = 5000.0;
    st.reader.as_mut().unwrap().strip_scroll = 0.0;
    st.reader.as_mut().unwrap().hint = true;
    st.settings.reader_hint_seen = false;
    let _ = db.save_settings(&st.settings);

    st.on_touch(0, 500.0, 1400.0, 2000, &db);
    st.on_touch(1, 500.0, 1100.0, 2040, &db);
    st.on_touch(2, 500.0, 900.0, 2080, &db);
    assert!(st.reader_hint_zones().is_empty(), "webtoon scroll dismisses the reader hint");
    assert!(db.load_settings().reader_hint_seen, "webtoon dismissal is persisted");
    assert!(st.reader.as_ref().unwrap().strip_scroll > 0.0, "webtoon strip still scrolled");
}

// --- The Start button stays off the chapter rows; messages sit above it ---

#[test]
fn wide_window_puts_the_start_button_under_the_cover() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = library_and_manga(&db);
    st.desktop = true;
    st.density = 1.5;
    st.width = 1280.0 * 1.5;
    st.height = 820.0 * 1.5;
    st.open_manga_detail(m, &db);
    assert!(st.detail_is_two_pane());
    let b = st.detail_fab_rect().unwrap();
    assert!(b.x + b.w <= st.detail_left_pane_w(), "stays in the left panel, away from the chapter rows");
    assert!(b.w > 200.0 * 1.5, "a full-width button there");
    assert!(st.detail_fab_label().starts_with("Start reading · "), "{}", st.detail_fab_label());
}

#[test]
fn long_messages_and_errors_stay_up_longer() {
    assert_eq!(AppState::toast_secs("Added to library"), 3);
    let long = "Couldn't reach the translation service. Check the address in Settings and try again later.";
    assert!(AppState::toast_secs(long) >= 6, "{}", AppState::toast_secs(long));
    assert!(AppState::toast_secs("Download failed: HTTP 404") >= 6, "errors get time to be read");
    assert!(AppState::toast_secs(&"x".repeat(2000)) <= 10);
}

// --- Deleting a download or a category asks first ---

#[test]
fn the_green_tick_asks_before_deleting_a_download() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = library_and_manga(&db);
    let ch = db.list_chapters(m.id).unwrap().remove(0);
    db.set_chapter_downloaded(ch.id, "/dl/c1").unwrap();
    st.open_manga_detail(m.clone(), &db);
    let ch = st.detail_chapters.iter().find(|c| c.id == ch.id).unwrap().clone();
    st.width = 540.0;
    st.height = 1200.0;
    st.cmds.clear();
    st.on_download_button(&ch, &db, 1000);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::DeleteDownloadedChapter { .. })), "the tick only asks");
    let d = st.history_dialog.clone().expect("a real question, not a message");
    assert!(d.title.starts_with("Delete this downloaded") && d.title.ends_with('?'), "{}", d.title);
    answer_question(&mut st, &db, false);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::DeleteDownloadedChapter { .. })), "Cancel keeps the download");
    st.on_download_button(&ch, &db, 2000);
    answer_question(&mut st, &db, true);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::DeleteDownloadedChapter { .. })));
}

#[test]
fn a_tap_on_another_chapter_does_not_confirm_the_first() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = library_and_manga(&db);
    let chs = db.list_chapters(m.id).unwrap();
    for c in &chs {
        db.set_chapter_downloaded(c.id, &format!("/dl/{}", c.id)).unwrap();
    }
    st.open_manga_detail(m, &db);
    let (a, b) = (st.detail_chapters[0].clone(), st.detail_chapters[1].clone());
    st.cmds.clear();
    st.width = 540.0;
    st.height = 1200.0;
    st.on_download_button(&a, &db, 1000);
    st.on_download_button(&b, &db, 1100);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::DeleteDownloadedChapter { .. })));
    answer_question(&mut st, &db, true);
    let gone = st.cmds.iter().filter(|c| matches!(c, AppCmd::DeleteDownloadedChapter { .. })).count();
    assert_eq!(gone, 1, "the answer is about the chapter asked last, and only it");
    assert_eq!(db.list_chapters(a.manga_id).unwrap().iter().filter(|c| c.downloaded_path.is_empty()).count(), 1);
}

fn tap_at(st: &mut AppState, db: &MangaDb, x: f32, y: f32, t: u64) {
    st.on_touch(0, x, y, t, db);
    st.on_touch(2, x, y, t + 40, db);
}

/// The categories page with "Reading" and "Later", and the titles' first one filed under Reading.
fn categories_page(db: &MangaDb) -> AppState {
    let (mut st, m) = library_and_manga(db);
    let reading = db.add_category("Reading").unwrap();
    db.add_category("Later").unwrap();
    db.set_manga_category(m.id, reading).unwrap();
    st.categories = db.list_categories().unwrap();
    st.screen = Screen::Categories;
    st.scroll_y = 0.0;
    st
}

fn open_row_menu(st: &mut AppState, db: &MangaDb, row: usize) {
    let dots = st.category_dots(row);
    tap_at(st, db, dots.x + dots.w * 0.5, dots.y + dots.h * 0.5, 1000);
    assert!(matches!(st.cover_menu.as_ref().map(|m| &m.target), Some(MenuFor::Category(_))), "the three dots open the row's menu");
}

fn menu_line(st: &AppState, act: CoverAct) -> Rect {
    st.cover_menu_layout().unwrap().items.iter().find(|(_, a)| *a == act).map(|(r, _)| *r).expect("the line")
}

#[test]
fn a_categorys_three_dots_offer_rename_and_delete() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = categories_page(&db);
    open_row_menu(&mut st, &db, 0);
    let labels: Vec<_> = st.cover_menu_items().iter().map(|e| (e.label.clone(), e.danger)).collect();
    assert_eq!(labels, vec![("Rename".to_string(), false), ("Delete".to_string(), true)]);
    // Anywhere else closes it without doing anything.
    let low = st.height - 5.0;
    tap_at(&mut st, &db, 5.0, low, 2000);
    assert!(st.cover_menu.is_none());
    assert_eq!(db.list_categories().unwrap().len(), 2);
}

#[test]
fn renaming_a_category_asks_for_the_new_name_in_the_shared_box_and_keeps_its_titles() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = categories_page(&db);
    let id = st.categories[0].id;
    let old = st.categories[0].name.clone();
    st.cmds.clear();
    open_row_menu(&mut st, &db, 0);
    let r = menu_line(&st, CoverAct::RenameCategory);
    tap_at(&mut st, &db, r.x + r.w * 0.5, r.y + r.h * 0.5, 3000);
    assert!(st.cover_menu.is_none());
    let asked: Vec<_> = st.cmds.iter().filter_map(|c| if let AppCmd::ShowTextPrompt { kind, title, initial, .. } = c { Some((*kind, title.clone(), initial.clone())) } else { None }).collect();
    assert_eq!(asked, vec![(PROMPT_RENAME_CATEGORY, "Rename category".to_string(), old.clone())], "the box opens with the current name");

    st.on_prompt_result(PROMPT_RENAME_CATEGORY, "  Currently reading ".into(), &db);
    let names: Vec<_> = db.list_categories().unwrap().iter().map(|c| c.name.clone()).collect();
    assert!(names.contains(&"Currently reading".to_string()) && !names.contains(&old), "{names:?}");
    assert_eq!(st.categories.iter().map(|c| c.name.clone()).collect::<Vec<_>>(), db.list_categories().unwrap().iter().map(|c| c.name.clone()).collect::<Vec<_>>(), "the page shows it");
    assert_eq!(db.list_categories().unwrap().iter().find(|c| c.id == id).unwrap().name, "Currently reading", "same category, same id");
    assert_eq!(st.toast_msg, "Renamed to \"Currently reading\"");
    let kept = db.list_library(None, "", 0).unwrap().iter().filter(|m| m.category_id == id).count();
    assert_eq!(kept, 1, "its titles stay in it");
}

#[test]
fn a_name_another_category_has_is_refused_and_the_same_name_changes_nothing() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = categories_page(&db);
    let (first, second) = (st.categories[0].clone(), st.categories[1].clone());
    for who in [&first, &second] {
        st.renaming_category = Some(who.id);
        st.on_prompt_result(PROMPT_RENAME_CATEGORY, if who.id == first.id { second.name.clone() } else { second.name.clone() }, &db);
    }
    let now = db.list_categories().unwrap();
    assert_eq!((now[0].name.as_str(), now[1].name.as_str()), (first.name.as_str(), second.name.as_str()), "nothing changed");
    st.toast_msg.clear();
    st.renaming_category = Some(first.id);
    st.on_prompt_result(PROMPT_RENAME_CATEGORY, second.name.clone(), &db);
    assert_eq!(st.toast_msg, format!("\"{}\" is taken", second.name));
    // An empty name asks nothing of the library.
    st.renaming_category = Some(first.id);
    st.on_prompt_result(PROMPT_RENAME_CATEGORY, "   ".into(), &db);
    assert_eq!(db.list_categories().unwrap()[0].name, first.name);
}

#[test]
fn deleting_a_category_asks_in_the_shared_question_and_the_titles_stay() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = categories_page(&db);
    let id = st.categories[0].id;
    let name = st.categories[0].name.clone();
    let titles = db.list_library(None, "", 0).unwrap().len();
    open_row_menu(&mut st, &db, 0);
    let r = menu_line(&st, CoverAct::DeleteCategory);
    tap_at(&mut st, &db, r.x + r.w * 0.5, r.y + r.h * 0.5, 3000);
    assert_eq!(db.list_categories().unwrap().len(), 2, "the menu line only asks");
    assert_eq!(st.history_dialog.as_ref().map(|d| (d.title.clone(), d.go.clone())), Some((format!("Delete \"{name}\"?"), "Delete".to_string())));
    // Cancel keeps it.
    let (_, [cancel, go]) = st.history_dialog_rects().unwrap();
    tap_at(&mut st, &db, cancel.x + cancel.w * 0.5, cancel.y + cancel.h * 0.5, 4000);
    assert!(st.history_dialog.is_none());
    assert_eq!(db.list_categories().unwrap().len(), 2);
    // Ask again and go on.
    open_row_menu(&mut st, &db, 0);
    let r = menu_line(&st, CoverAct::DeleteCategory);
    tap_at(&mut st, &db, r.x + r.w * 0.5, r.y + r.h * 0.5, 5000);
    tap_at(&mut st, &db, go.x + go.w * 0.5, go.y + go.h * 0.5, 6000);
    assert!(db.list_categories().unwrap().iter().all(|c| c.id != id));
    assert_eq!(db.list_library(None, "", 0).unwrap().len(), titles, "the titles stay in the library");
    assert!(db.list_library(None, "", 0).unwrap().iter().all(|m| m.category_id != id));
}

#[test]
fn history_cover_opens_the_title_page_and_the_row_resumes() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = library_and_manga(&db);
    let ch = db.list_chapters(m.id).unwrap().remove(0);
    db.update_chapter_progress(ch.id, m.id, 2, 10, false, 5_000, true).unwrap();
    st.history = db.list_history(120, 0).unwrap();
    st.screen = Screen::Main(MainTab::History);
    st.scroll_y = 0.0;
    let p = st.history_row_parts(0).expect("a row");
    let y = p.row.y + p.row.h * 0.5;
    let cover_x = p.thumb.x + p.thumb.w * 0.5;
    st.on_touch(0, cover_x, y, 1000, &db);
    st.on_touch(2, cover_x, y, 1040, &db);
    assert_eq!(st.screen, Screen::MangaDetail, "the cover opens the title's page");
    st.screen = Screen::Main(MainTab::History);
    st.settings.reader_hint_seen = true;
    st.on_touch(0, p.text_x + 30.0, y, 2000, &db);
    st.on_touch(2, p.text_x + 30.0, y, 2040, &db);
    assert_eq!(st.screen, Screen::Reader, "the rest of the row carries on reading");
}

#[test]
fn a_source_that_failed_to_load_offers_a_retry_button() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.open_source(SourceInfo { id: 7, name: "Src".into(), supports_latest: true, ..Default::default() });
    st.on_source_feed_loaded(7, 1, vec![], false, Some("HTTP 503".into()), &db);
    st.cmds.clear();
    let b = st.browse_error_buttons().into_iter().find(|(_, b)| *b == ErrButton::TryAgain).map(|(r, _)| r).expect("a button when nothing loaded");
    st.on_touch(0, b.x + 5.0, b.y + 5.0, 1000, &db);
    st.on_touch(2, b.x + 5.0, b.y + 5.0, 1040, &db);
    assert!(st.browse_error.is_none());
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFeed { .. })), "asks the source again");
    assert!(st.browse_error_buttons().into_iter().find(|(_, b)| *b == ErrButton::TryAgain).map(|(r, _)| r).is_none(), "gone while it loads");
}

fn manga_and_anime_history(db: &MangaDb) {
    for (kind, url) in [(0, "/m"), (1, "/a")] {
        let m = db
            .upsert_manga(&MangaItem { source_id: 1, url: url.into(), title: url.into(), in_library: true, kind, ..Default::default() })
            .unwrap();
        db.sync_chapters(m.id, &[ChapterItem { url: format!("{url}/c1"), name: "1".into(), ..Default::default() }], 1000).unwrap();
        let c = db.list_chapters(m.id).unwrap();
        db.update_chapter_progress(c[0].id, m.id, 3, 10, false, 2000, true).unwrap();
    }
}

#[test]
fn the_history_tab_clears_only_the_history_it_shows() {
    let db = MangaDb::open_in_memory().unwrap();
    manga_and_anime_history(&db);
    let mut st = AppState::new(1.5);
    assert_eq!(st.kind(), 0);
    st.width = 540.0;
    st.height = 1200.0;
    st.clear_history_asked(&db, false);
    let d = st.history_dialog.clone().expect("asks");
    assert!(d.title.contains("manga") && d.text.contains('1'), "{d:?}");
    answer_question(&mut st, &db, true);
    assert!(db.list_history(10, 0).unwrap().is_empty(), "the manga history went");
    assert_eq!(db.list_history(10, 1).unwrap().len(), 1, "the anime history stays");
}

#[test]
fn clearing_everything_names_the_real_total() {
    let db = MangaDb::open_in_memory().unwrap();
    manga_and_anime_history(&db);
    let mut st = AppState::new(1.5);
    st.history = db.list_history(120, 0).unwrap();
    st.width = 540.0;
    st.height = 1200.0;
    st.clear_history_asked(&db, true);
    let d = st.history_dialog.clone().expect("asks");
    assert!(d.text.contains('2'), "both manga and anime counted: {d:?}");
    answer_question(&mut st, &db, true);
    assert!(db.list_history(10, 0).unwrap().is_empty() && db.list_history(10, 1).unwrap().is_empty());
}

#[test]
fn the_bottom_bar_stays_under_the_keyboard_unless_the_platform_says_the_page_shows_through() {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.screen = Screen::Main(MainTab::Library);
    st.keyboard_h = 800.0;
    assert!(st.phone_layout() && !st.use_nav_rail(), "a phone shape");
    assert!(!st.bottom_bar_hidden_by_keyboard(), "the default is what every shipped platform did before");
    st.keyboard_shows_page = true;
    assert!(st.bottom_bar_hidden_by_keyboard(), "iPhone's keyboard lets the page show through");
    st.keyboard_h = 0.0;
    assert!(!st.bottom_bar_hidden_by_keyboard(), "no keyboard, the bar is there");
}

#[test]
fn closing_web_view_while_the_first_page_is_still_loading_asks_again() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.open_source(SourceInfo { id: 7, name: "Src".into(), ..Default::default() });
    assert!(st.browse_loading);
    st.cmds.clear();
    st.on_webview_done();
    assert_eq!(fetch_feed_pages(&st), vec![1], "the person passed the check in the web view: ask again with what it left");
    assert!(st.browse_loading);
    // The answer of the first, older request fails after the person passed the check: it must not
    // replace the page that is being loaded again.
    st.on_source_feed_loaded(7, 1, vec![], false, Some("Cloudflare protection (403)".into()), &db);
    assert!(st.browse_loading, "still waiting for the second answer");
    assert!(st.browse_error.is_none());
    st.on_source_feed_loaded(7, 1, vec![MangaItem { source_id: 7, url: "/a".into(), ..Default::default() }], false, None, &db);
    assert_eq!(st.browse_items.len(), 1);
    assert!(st.browse_error.is_none());
}

#[test]
fn an_older_failure_arriving_after_the_new_answer_is_ignored_once() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.open_source(SourceInfo { id: 7, name: "Src".into(), ..Default::default() });
    st.on_webview_done();
    st.on_source_feed_loaded(7, 1, vec![MangaItem { source_id: 7, url: "/a".into(), ..Default::default() }], false, None, &db);
    st.on_source_feed_loaded(7, 1, vec![], false, Some("Cloudflare protection (403)".into()), &db);
    assert_eq!(st.browse_items.len(), 1, "the titles stay");
    assert!(st.browse_error.is_none());
    // A later real failure is shown again.
    st.set_browse_feed(BrowseFeed::Popular, String::new());
    st.on_source_feed_loaded(7, 1, vec![], false, Some("Cloudflare protection (403)".into()), &db);
    assert!(st.browse_error.is_some());
}

#[test]
fn closing_web_view_on_a_page_that_is_not_loading_and_not_failed_does_nothing_more() {
    let (_db, mut st) = browse_state();
    st.on_webview_done();
    assert!(fetch_feed_pages(&st).is_empty());
    assert!(!st.browse_loading);
}

#[test]
fn an_evicted_picture_is_requested_again_but_pending_and_failed_pages_are_not() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    let key = st.reader.as_ref().unwrap().page_key(0);
    st.reconcile_reader_pictures(|_| false);
    assert!(st.cmds.is_empty());
    st.on_page_arrived(&key, 0);
    st.reconcile_reader_pictures(|_| false);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageImage { page_index: 0, .. })));
    st.cmds.clear();
    st.on_page_failed(&key, 0, "failed".into());
    st.reconcile_reader_pictures(|_| false);
    assert!(st.cmds.is_empty());
}

#[test]
fn lost_page_requests_retry_with_backoff_then_stop_with_retry_available() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    for attempt in 0..3 {
        st.clock_ms += 180_000;
        st.tick_indicator(st.clock_ms);
        assert_eq!(st.reader.as_ref().unwrap().page_errors.contains_key(&0), attempt == 2);
        st.cmds.clear();
        st.queue_reader_preloads();
        assert!(st.cmds.is_empty(), "navigation must respect backoff");
        st.clock_ms += 10_000;
        st.tick_indicator(st.clock_ms);
    }
    st.cmds.clear();
    st.clock_ms += 180_000;
    st.tick_indicator(st.clock_ms);
    st.queue_reader_preloads();
    assert!(st.cmds.is_empty(), "retry budget must be finite");
    assert!(st.reader.as_ref().unwrap().page_errors.contains_key(&0));
    st.retry_reader_page(0);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageImage { page_index: 0, .. })));
}

#[test]
fn a_failed_page_retries_without_navigation_and_success_clears_its_timer() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    let key = st.reader.as_ref().unwrap().page_key(0);
    st.on_page_failed(&key, 0, "failed".into());
    st.clock_ms += 10_000;
    st.tick_indicator(st.clock_ms);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageImage { page_index: 0, .. })));
    st.on_page_arrived(&key, 0);
    st.cmds.clear();
    st.clock_ms += 180_000;
    st.tick_indicator(st.clock_ms);
    assert!(!st.reader.as_ref().unwrap().page_errors.contains_key(&0));
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageImage { page_index: 0, .. })));
}

#[test]
fn a_lost_page_list_finishes_with_a_chapter_error() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.retry_reader_chapter();
    st.reader.as_mut().unwrap().pages.clear();
    st.clock_ms += 180_000;
    st.tick_indicator(st.clock_ms);
    assert!(!st.reader.as_ref().unwrap().loading_pages);
    assert!(st.reader_chapter_failure().is_some());
}

#[test]
fn page_retry_timers_wake_even_when_the_error_card_has_no_spinner() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    let key = st.reader.as_ref().unwrap().page_key(0);
    st.on_page_failed(&key, 0, "failed".into());
    st.indicator_drawn = false;
    assert!(st.indicator_wake_ms().is_some());
}

#[test]
fn a_late_failure_does_not_replace_an_arrived_picture() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    let key = st.reader.as_ref().unwrap().page_key(0);
    st.on_page_arrived(&key, 0);
    st.on_page_failed(&key, 0, "late failure".into());
    st.clock_ms += 10_000;
    st.tick_indicator(st.clock_ms);
    assert!(!st.reader.as_ref().unwrap().page_errors.contains_key(&0));
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageImage { page_index: 0, .. })));
}

#[test]
fn jumping_far_requests_the_current_page_before_its_neighbors() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.on_page_list_loaded(9, "/c", (0..100).map(|index| PageInfo {
        index, url: format!("/page/{index}"), image_url: String::new(),
    }).collect(), None, 0, &db);
    st.cmds.clear();
    st.reader.as_mut().unwrap().current_page = 80;
    st.queue_reader_preloads();
    assert!(matches!(st.cmds.first(), Some(AppCmd::FetchPageImage { page_index: 80, .. })));
}

#[test]
fn a_small_picture_cache_does_not_refetch_evicted_preloads_forever() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    let keys: Vec<_> = (0..3).map(|idx| st.reader.as_ref().unwrap().page_key(idx)).collect();
    for (idx, key) in keys.iter().enumerate() { st.on_page_arrived(key, idx as i32); }
    st.reconcile_reader_pictures(|key| key != keys[2]);
    assert!(st.cmds.is_empty(), "missing offscreen preloads wait until wanted");
    st.reader.as_mut().unwrap().current_page = 2;
    st.reconcile_reader_pictures(|key| key != keys[2]);
    assert!(st.cmds.iter().any(|cmd| matches!(cmd, AppCmd::FetchPageImage { page_index: 2, .. })));
}

#[test]
fn missing_neighbours_wait_for_navigation_and_current_reloads_are_rate_limited() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    let keys: Vec<_> = (0..3).map(|idx| st.reader.as_ref().unwrap().page_key(idx)).collect();
    for (idx, key) in keys.iter().enumerate() { st.on_page_arrived(key, idx as i32); }
    for _ in 0..100 {
        st.reconcile_reader_pictures(|key| key == keys[0]);
    }
    assert!(st.cmds.is_empty(), "a rejected neighbour must not be requested again");
    st.reader.as_mut().unwrap().current_page = 1;
    st.reconcile_reader_pictures(|key| key == keys[0]);
    assert_eq!(st.cmds.iter().filter(|cmd| matches!(cmd, AppCmd::FetchPageImage { .. })).count(), 1);
    st.cmds.clear();
    st.on_page_arrived(&keys[1], 1);
    for _ in 0..100 {
        st.reconcile_reader_pictures(|_| false);
    }
    assert!(st.cmds.is_empty(), "success without retention must not bypass the reload interval");
    assert_eq!(st.indicator_wake_ms(), Some(st.clock_ms + PAGE_PICTURE_RELOAD_INTERVAL_MS));
    st.clock_ms += PAGE_PICTURE_RELOAD_INTERVAL_MS;
    st.tick_indicator(st.clock_ms);
    st.reconcile_reader_pictures(|_| false);
    assert_eq!(st.cmds.iter().filter(|cmd| matches!(cmd, AppCmd::FetchPageImage { page_index: 1, .. })).count(), 1);
}

#[test]
fn library_search_prioritises_titles_in_both_sort_directions() {
    let mut st = AppState::new(1.0);
    st.library_query = "Wind".into();
    st.library = vec![
        MangaItem { title: "A".into(), description: "wind".into(), ..Default::default() },
        MangaItem { title: "Winter wind".into(), ..Default::default() },
        MangaItem { title: "Z".into(), genre: "Wind".into(), ..Default::default() },
    ];
    for asc in [true, false] {
        st.settings.library_sort_asc = asc;
        let matches = st.visible_library();
        assert_eq!(matches.len(), 3);
        assert_eq!(matches[0].title, "Winter wind");
    }
}

#[test]
fn opening_cached_title_uses_storage_without_spinner_and_manual_refresh_still_fetches() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    let m = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/m/cached".into(),
            title: "Cached Title".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();

    // First open with no chapters yet fetches details and chapters with spinner.
    st.open_manga_detail(m.clone(), &db);
    assert!(st.detail_loading, "unpopulated title should show loading state");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchMangaDetails { .. })));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));

    // Once chapters are cached in storage, re-opening opens immediately with no fetch or spinner.
    db.sync_chapters(
        m.id,
        &[ChapterItem { url: "/c/1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }],
        1_000,
    )
    .unwrap();
    st.cmds.clear();
    st.open_manga_detail(m, &db);
    assert!(!st.detail_loading, "cached title should not show loading spinner on open");
    assert_eq!(st.detail_chapters.len(), 1);
    assert!(
        !st.cmds.iter().any(|c| matches!(c, AppCmd::FetchMangaDetails { .. } | AppCmd::FetchChapters { .. })),
        "cached title should not hit the source on open: {:?}",
        st.cmds
    );

    // Explicit pull-to-refresh / Refresh still fetches from the source.
    st.refresh_detail_manga();
    assert!(st.detail_loading);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchMangaDetails { .. })));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));
}

#[test]
fn backup_restore_actively_prefetches_covers_and_retries_after_extension_and_webview() {
    let mut src_db = MangaDb::open_in_memory().unwrap();
    for i in 0..4 {
        src_db
            .upsert_manga(&MangaItem {
                source_id: 5,
                url: format!("/m/{i}"),
                title: format!("Manga {i}"),
                thumbnail_url: format!("https://cdn.example/m{i}.jpg"),
                in_library: true,
                kind: 0,
                ..Default::default()
            })
            .unwrap();
    }
    for i in 0..2 {
        src_db
            .upsert_manga(&MangaItem {
                source_id: 99,
                url: format!("/a/{i}"),
                title: format!("Anime {i}"),
                thumbnail_url: format!("https://i.animepahe.si/a{i}.jpg"),
                in_library: true,
                kind: 1,
                ..Default::default()
            })
            .unwrap();
    }
    let backup_path = std::env::temp_dir().join(format!("holo-restore-cover-prefetch-{}.tachibk", std::process::id()));
    let _ = std::fs::remove_file(&backup_path);
    crate::backup::create_tachibk_file_with(&src_db, &backup_path, false, &[]).unwrap();

    let mut db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.settings.setup_done = true;
    st.clock_ms = 1_000;
    // Simulate a stale prior failure before restore.
    st.cover_failures.insert("cov:99:/a/0".into(), (3, st.clock_ms + 300_000));

    st.restore_backup(&mut db, &backup_path, false);
    let _ = std::fs::remove_file(&backup_path);
    assert!(st.cover_failures.is_empty(), "restore clears stale cover backoff");

    // Bounded wave: first 2 library covers immediately queued in flight, remaining 4 buffered.
    let first_wave: Vec<String> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::FetchCoverImage { cover_key, .. } => Some(cover_key),
            _ => None,
        })
        .collect();
    assert_eq!(first_wave.len(), 2);
    assert_eq!(st.cover_prefetch_queue.len(), 4);

    // Finish waves -> remaining 4 pump automatically (both Manga and Anime sides covered).
    let mut second_wave = Vec::new();
    let mut wave = first_wave;
    while !wave.is_empty() {
        for k in &wave {
            st.on_cover_result(k, true);
        }
        wave = st
            .take_cmds()
            .into_iter()
            .filter_map(|c| match c {
                AppCmd::FetchCoverImage { cover_key, .. } => Some(cover_key),
                _ => None,
            })
            .collect();
        if !wave.is_empty() {
            second_wave = wave.clone();
        }
    }
    assert_eq!(second_wave.len(), 2);
    assert!(st.cover_prefetch_queue.is_empty());

    // Simulate the 2 AnimePahe covers failing because the extension wasn't installed yet.
    for k in &second_wave {
        st.on_cover_result(k, false);
    }
    assert!(st.cover_failures.contains_key("cov:99:/a/0"));
    assert!(st.cover_failures.contains_key("cov:99:/a/1"));

    // Installing/loading source 99 clears backoff and automatically re-prefetches both anime covers
    // even while the UI is still on the Manga tab (`pending_source_covers`).
    st.on_sources_loaded(vec![SourceInfo {
        id: 99,
        name: "AnimePahe".into(),
        lang: "en".into(),
        base_url: "https://animepahe.si".into(),
        kind: 1,
        ..Default::default()
    }]);
    let after_ext: Vec<String> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::FetchCoverImage { cover_key, .. } => Some(cover_key),
            _ => None,
        })
        .collect();
    assert!(after_ext.contains(&"cov:99:/a/0".to_string()));
    assert!(after_ext.contains(&"cov:99:/a/1".to_string()));

    // Now switch to Anime tab and simulate Cloudflare failure followed by WebView solve.
    st.set_media_kind(MediaKind::Anime, &db);
    st.on_cover_result("cov:99:/a/0", false);
    st.on_cover_result("cov:99:/a/1", false);
    st.take_cmds();
    st.on_webview_closed();
    let after_wv: Vec<String> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::FetchCoverImage { cover_key, .. } => Some(cover_key),
            _ => None,
        })
        .collect();
    assert!(after_wv.contains(&"cov:99:/a/0".to_string()));
    assert!(after_wv.contains(&"cov:99:/a/1".to_string()));
}

#[test]
fn background_cover_prefetch_stays_off_gpu_until_requested_and_source_clear_is_scoped() {
    let mut st = AppState::new(2.0);
    st.clock_ms = 10_000;
    // Queue a background prefetch for source 10.
    st.cover_prefetch_queue.push_back((10, "cov:10:/m/1".into(), "https://x.test/1.jpg".into()));
    st.pump_cover_prefetch();
    assert!(st.is_cover_prefetch_only("cov:10:/m/1"));

    // Once an active screen draws the slot and asks for it, it is promoted to visible.
    st.request_cover_if_needed(10, "cov:10:/m/1", "https://x.test/1.jpg");
    assert!(!st.is_cover_prefetch_only("cov:10:/m/1"));
    st.on_cover_result("cov:10:/m/1", true);
    assert!(!st.cover_wanted_visible.contains("cov:10:/m/1"));

    // Per-source failure clear leaves unrelated blocked hosts in backoff.
    st.cover_failures.insert("cov:10:/m/1".into(), (2, st.clock_ms + 60_000));
    st.cover_failures.insert("cov:20:/blocked/1".into(), (3, st.clock_ms + 300_000));
    let mut only_10 = std::collections::HashSet::new();
    only_10.insert(10);
    st.clear_cover_failures_for_sources(&only_10);
    assert!(!st.cover_failures.contains_key("cov:10:/m/1"));
    assert!(st.cover_failures.contains_key("cov:20:/blocked/1"));
}

#[test]
fn priority_page_keys_follow_reading_mode_and_dual_page() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.on_page_list_loaded(
        9,
        "/c",
        (0..12)
            .map(|index| PageInfo { index, url: format!("/page/{index}"), image_url: String::new() })
            .collect(),
        None,
        0,
        &db,
    );
    let r = st.reader.as_mut().unwrap();
    r.current_page = 4;
    r.mode = ReaderMode::Ltr;
    let expected_single: Vec<String> = [4, 5, 6, 3, 7, 8, 2].iter().map(|&i| r.page_key(i)).collect();
    assert_eq!(r.priority_page_keys(false), expected_single);

    let expected_dual: Vec<String> = [4, 5, 6, 7, 2, 3, 8, 9].iter().map(|&i| r.page_key(i)).collect();
    assert_eq!(r.priority_page_keys(true), expected_dual);

    r.mode = ReaderMode::Webtoon;
    assert_eq!(r.priority_page_keys(false), expected_single);
}

#[test]
fn warm_reader_next_pages_requeues_evicted_forward_pages_once_and_respects_cooldown() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_with_pages(&db);
    st.on_page_list_loaded(
        9,
        "/c",
        (0..6)
            .map(|index| PageInfo { index, url: format!("/page/{index}"), image_url: String::new() })
            .collect(),
        None,
        0,
        &db,
    );
    let keys: Vec<_> = (0..6).map(|i| st.reader.as_ref().unwrap().page_key(i)).collect();
    for (idx, k) in keys.iter().enumerate() {
        st.on_page_arrived(k, idx as i32);
    }
    st.cmds.clear();
    // Simulate pages 1 and 2 evicted from GPU cache when stepping onto page 0.
    st.warm_reader_next_pages(|k| k == keys[0]);
    let got: Vec<i32> = st
        .cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::FetchPageImage { page_index, .. } => Some(*page_index),
            _ => None,
        })
        .collect();
    assert!(got.contains(&1) && got.contains(&2), "expected forward pages 1 & 2 re-queued, got {got:?}");
    // Calling again before reload cooldown expires must not spam re-fetches.
    st.cmds.clear();
    st.on_page_arrived(&keys[1], 1);
    st.on_page_arrived(&keys[2], 2);
    st.warm_reader_next_pages(|k| k == keys[0]);
    assert!(st.cmds.is_empty(), "cooldown must prevent immediate re-fetch loops");
    // Stationary reconcile_reader_pictures still does not refetch missing offscreen preloads.
    assert!(st.reader.as_ref().unwrap().page_reload_after.contains_key(&1));
}
