//! The words the app shows: plain, in normal case, and saying what things do.

use super::*;

#[test]
fn tabs_are_written_in_normal_case() {
    let browse: Vec<&str> = BrowseSubTab::ALL.iter().map(|t| t.label()).collect();
    assert_eq!(browse, ["Sources", "Extensions", "Migrate"]);
    let sheet: Vec<&str> = LibSheetTab::ALL.iter().map(|t| t.label()).collect();
    assert_eq!(sheet, ["Filter", "Sort", "Display"]);
}

#[test]
fn reading_modes_say_which_way_the_pages_go() {
    assert_eq!(ReaderMode::Rtl.label(), "Right to left");
    assert_eq!(ReaderMode::Ltr.label(), "Left to right");
    assert_eq!(ReaderMode::DualPage.label(), "Two pages");
    assert_eq!(ReaderMode::Webtoon.label(), "Webtoon");
}

#[test]
fn the_library_count_says_titles() {
    assert_eq!(titles_label(1), "1 title");
    assert_eq!(titles_label(387), "387 titles");
}

fn reader_of(pages: usize, mode: ReaderMode, db: &MangaDb) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 2504.0;
    st.height = 2256.0;
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "M".into(), ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/c".into(), name: "1".into(), ..Default::default() }], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    let list = (0..pages).map(|i| PageInfo { index: i as i32, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c", list, None, 1, db);
    let r = st.reader.as_mut().unwrap();
    r.mode = mode;
    for i in 0..pages {
        r.page_sizes.insert(i, (836, 1200));
    }
    st
}

#[test]
fn two_pages_on_screen_are_counted_as_a_pair() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_of(52, ReaderMode::DualPage, &db);
    st.reader.as_mut().unwrap().current_page = 2;
    assert_eq!(st.reader_page_label(true), "Pages 3-4 of 52");
    assert_eq!(st.reader_page_label(false), "3-4 / 52");
    // The last page has no partner.
    st.reader.as_mut().unwrap().current_page = 51;
    assert_eq!(st.reader_page_label(true), "Page 52 of 52");
    // A wide picture already fills both halves on its own.
    let r = st.reader.as_mut().unwrap();
    r.current_page = 2;
    r.page_sizes.insert(3, (2400, 1200));
    assert_eq!(st.reader_page_label(false), "3 / 52");

    // One page at a time on a phone-wide screen.
    let mut one = reader_of(52, ReaderMode::Rtl, &db);
    one.width = 1080.0;
    one.reader.as_mut().unwrap().current_page = 2;
    assert_eq!(one.reader_page_label(true), "Page 3 of 52");
    assert_eq!(one.reader_page_label(false), "3 / 52");
}
