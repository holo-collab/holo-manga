//! The card between chapters: paging past the last page says what was finished and what is
//! next, warns when a chapter number is skipped, and offers to keep a series read from Browse.

use super::*;

/// The reader on the last page (page 5 of 5) of the first of `numbers`' chapters.
fn reader(numbers: &[i32], in_library: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.reader_hint_seen = true;
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "M".into(), in_library, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = numbers
        .iter()
        .rev()
        .map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Ch {n}"), chapter_number: *n as f32, ..Default::default() })
        .collect();
    db.sync_chapters(m.id, &chs, 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    let first = chs.len() - 1;
    st.open_reader(m, chs, first);
    let url = format!("/c{}", numbers[0]);
    let list = (0..5).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, &url, list, None, 1, &db);
    let r = st.reader.as_mut().unwrap();
    r.mode = ReaderMode::Ltr;
    r.current_page = 4;
    st.cmds.clear();
    (db, st)
}

fn chapter(st: &AppState) -> String {
    st.reader.as_ref().unwrap().chapter().unwrap().name.clone()
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect, now: u64) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

#[test]
fn paging_past_the_last_page_shows_what_was_finished_and_what_is_next() {
    let (db, mut st) = reader(&[1, 2], true);
    assert!(st.reader_step_page(1, 10, &db));
    let card = st.chapter_card().expect("a card");
    assert_eq!((card.finished.as_str(), card.next.as_deref()), ("Ch 1", Some("Ch 2")));
    assert_eq!(chapter(&st), "Ch 1", "still in the finished chapter");
    st.reader_step_page(1, 20, &db);
    assert!(st.chapter_card().is_none());
    assert_eq!(chapter(&st), "Ch 2", "paging on opens the next one");
}

#[test]
fn paging_back_from_the_card_returns_to_the_last_page() {
    let (db, mut st) = reader(&[1, 2], true);
    st.reader_step_page(1, 10, &db);
    st.reader_step_page(-1, 20, &db);
    assert!(st.chapter_card().is_none());
    assert_eq!((chapter(&st), st.reader.as_ref().unwrap().current_page), ("Ch 1".to_string(), 4));
}

#[test]
fn the_card_button_opens_the_next_chapter() {
    let (db, mut st) = reader(&[1, 2], true);
    st.reader_step_page(1, 10, &db);
    let (b, _) = st.chapter_card_buttons().into_iter().find(|(_, k)| *k == CardButton::ReadNext).unwrap();
    tap(&mut st, &db, b, 1000);
    assert_eq!(chapter(&st), "Ch 2");
}

#[test]
fn a_skipped_chapter_number_is_pointed_out() {
    let (db, mut st) = reader(&[1, 3], true);
    st.reader_step_page(1, 10, &db);
    assert_eq!(st.chapter_card().unwrap().gap.as_deref(), Some("Chapter 2 seems to be missing"));
    let (db2, mut st2) = reader(&[1, 2], true);
    st2.reader_step_page(1, 10, &db2);
    assert_eq!(st2.chapter_card().unwrap().gap, None);
    let _ = db;
}

#[test]
fn a_series_read_from_browse_can_be_kept_from_the_card() {
    let (db, mut st) = reader(&[1, 2], false);
    st.reader_step_page(1, 10, &db);
    assert!(st.chapter_card().unwrap().offer_library);
    let (b, _) = st.chapter_card_buttons().into_iter().find(|(_, k)| *k == CardButton::AddToLibrary).unwrap();
    tap(&mut st, &db, b, 1000);
    let id = st.reader.as_ref().unwrap().manga.id;
    assert!(db.get_manga_by_id(id).unwrap().unwrap().in_library);
    assert!(!st.chapter_card().unwrap().offer_library, "offered once kept");
    assert_eq!(st.toast_msg, "Added to your library");
}

#[test]
fn after_the_last_chapter_the_card_says_so() {
    let (db, mut st) = reader(&[1], true);
    st.reader_step_page(1, 10, &db);
    let card = st.chapter_card().unwrap();
    assert_eq!(card.next, None);
    assert!(st.chapter_card_buttons().iter().all(|(_, k)| *k != CardButton::ReadNext));
}

#[test]
fn the_page_count_steps_aside_for_the_card() {
    let (db, mut st) = reader(&[1, 2], true);
    st.reader_step_page(1, 10, &db);
    assert_eq!(st.reader_page_label(false), "");
}

fn webtoon_reader(numbers: &[i32], in_library: bool) -> (MangaDb, AppState) {
    let (db, mut st) = reader(numbers, in_library);
    {
        let r = st.reader.as_mut().unwrap();
        r.mode = ReaderMode::Webtoon;
        r.current_page = 0;
        r.strip_max_scroll = 10_000.0;
        r.strip_chapter_end_y = 8_000.0;
        r.next_strip_start_y = Some(8_500.0);
    }
    st.queue_reader_preloads();
    (db, st)
}

#[test]
fn webtoon_scroll_preloads_and_promotes_into_the_next_chapter_across_drag_fling_and_keys() {
    let (db, mut st) = webtoon_reader(&[1, 2, 3], true);
    assert!(
        st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageList { chapter_url, .. } if chapter_url == "/c2")),
        "short webtoon preloads next chapter page list right away"
    );
    let ch2_pages: Vec<PageInfo> = (0..4).map(|i| PageInfo { index: i, url: format!("/c2p{i}"), image_url: format!("https://x/c2/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c2", ch2_pages, None, 10, &db);
    assert_eq!(st.reader.as_ref().unwrap().next_chapter.as_ref().unwrap().pages.len(), 4);
    assert_eq!(st.webtoon_footer().unwrap().state, WebtoonNextState::Ready);

    // Dragging down smoothly past next_strip_start_y (8500) promotes Ch 2 cleanly with zero jump.
    {
        let r = st.reader.as_mut().unwrap();
        r.strip_scroll = 8_400.0;
    }
    st.cmds.clear();
    st.on_touch(0, 500.0, 1200.0, 100, &db);
    st.on_touch(1, 500.0, 950.0, 116, &db); // dy = -250 -> strip_scroll reaches 8650 >= 8500 -> promoted!
    assert_eq!(chapter(&st), "Ch 2");
    let r = st.reader.as_ref().unwrap();
    assert!((r.strip_scroll - 150.0).abs() < 0.01, "scroll continues into Ch 2 at exact delta: {}", r.strip_scroll);
    assert!((r.strip_max_scroll - 1_500.0).abs() < 0.01, "max_scroll remains shifted cleanly until next draw");
    let chs = db.list_chapters(r.manga.id).unwrap();
    assert!(chs.iter().find(|c| c.name == "Ch 1").unwrap().read, "Ch 1 marked read in DB");
    assert!(
        st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageList { chapter_url, .. } if chapter_url == "/c3")),
        "promoting Ch 2 immediately starts preloading Ch 3"
    );

    // Also verify fling glide promotes into Ch 3 cleanly.
    let ch3_pages: Vec<PageInfo> = (0..5).map(|i| PageInfo { index: i, url: format!("/c3p{i}"), image_url: format!("https://x/c3/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c3", ch3_pages, None, 20, &db);
    {
        let r = st.reader.as_mut().unwrap();
        r.strip_scroll = 4_900.0;
        r.strip_max_scroll = 9_000.0;
        r.strip_chapter_end_y = 4_800.0;
        r.next_strip_start_y = Some(5_000.0);
        r.strip_vel = -12_000.0;
    }
    st.touch.active = false;
    st.step_scroll_by(0.016);
    st.flush_reader_progress(30, &db);
    assert_eq!(chapter(&st), "Ch 3", "fling glide continues seamlessly into Ch 3");
    let chs = db.list_chapters(st.reader.as_ref().unwrap().manga.id).unwrap();
    assert!(chs.iter().find(|c| c.name == "Ch 2").unwrap().read, "Ch 2 marked read in DB after fling");
}

#[test]
fn webtoon_keyboard_scroll_error_retry_and_top_pull_to_previous_work() {
    let (db, mut st) = webtoon_reader(&[1, 2], false);
    // Simulate Ch 2 failing to load: footer shows Error + Retry button.
    st.on_page_list_loaded(9, "/c2", Vec::new(), Some("timeout".into()), 10, &db);
    assert!(matches!(st.webtoon_footer().unwrap().state, WebtoonNextState::Error(_)));
    st.reader.as_mut().unwrap().strip_scroll = 0.0;
    st.cmds.clear();
    // Place footer at screen y so tap hits RetryNext.
    st.reader.as_mut().unwrap().strip_chapter_end_y = 200.0;
    let footer = st.webtoon_footer().unwrap();
    let (btn, _) = st.webtoon_footer_buttons(&footer, 200.0).into_iter().find(|(_, b)| *b == WebtoonFooterButton::RetryNext).unwrap();
    tap(&mut st, &db, btn, 200);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageList { chapter_url, .. } if chapter_url == "/c2")));

    // Once Ch 2 loads, Space key scrolls past next_strip_start_y into Ch 2.
    let ch2_pages: Vec<PageInfo> = (0..4).map(|i| PageInfo { index: i, url: format!("/c2p{i}"), image_url: format!("https://x/c2/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c2", ch2_pages, None, 25, &db);
    {
        let r = st.reader.as_mut().unwrap();
        r.strip_scroll = 1_500.0;
        r.strip_max_scroll = 8_000.0;
        r.strip_chapter_end_y = 2_000.0;
        r.next_strip_start_y = Some(2_400.0);
    }
    assert!(st.reader_key(ReaderKey::Space, 30, &db));
    assert_eq!(chapter(&st), "Ch 2");

    // Pulling down at top (strip_scroll == 0) returns to Ch 1 at its end.
    {
        let r = st.reader.as_mut().unwrap();
        r.strip_scroll = 0.0;
        r.strip_pull_top = 0.0;
    }
    st.on_touch(0, 500.0, 400.0, 500, &db);
    st.on_touch(1, 500.0, 820.0, 520, &db);
    assert!(st.reader.as_ref().unwrap().strip_pull_top >= st.pull_threshold());
    st.on_touch(2, 500.0, 820.0, 540, &db);
    assert_eq!(chapter(&st), "Ch 1");
    assert!(st.reader.as_ref().unwrap().open_at_end);
}
