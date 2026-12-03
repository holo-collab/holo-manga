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
