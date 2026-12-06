//! The words the app shows: plain, in normal case, and saying what things do.

use super::*;

#[test]
fn tabs_are_written_in_normal_case() {
    let browse: Vec<&str> = BrowseSubTab::ALL.iter().map(|t| t.label()).collect();
    assert_eq!(browse, ["Sources", "Extensions"]);
    let sheet: Vec<&str> = LibSheetTab::ALL.iter().map(|t| t.label()).collect();
    assert_eq!(sheet, ["Filter", "Sort", "Display"]);
}

#[test]
fn reading_modes_say_which_way_the_pages_go() {
    assert_eq!(ReaderMode::Rtl.label(), "Right to left");
    assert_eq!(ReaderMode::Ltr.label(), "Left to right");
    assert_eq!(ReaderMode::DualPage.label(), "Two pages");
    assert_eq!(ReaderMode::Webtoon.label(), "Long strip");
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

#[test]
fn a_chapter_from_a_site_not_installed_says_so_in_words() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_of(0, ReaderMode::Rtl, &db);
    st.backup_source_names.insert(9, "Weeb Central".into());
    st.on_page_list_loaded(9, "/c", Vec::new(), Some("Source 9 is not loaded".into()), 2, &db);
    let err = st.reader.as_ref().unwrap().error.clone().unwrap();
    assert_eq!(err, "Weeb Central isn't installed. Install it in Browse > Extensions to read this");
    assert_eq!(st.reader_page_label(true), "", "no \"Page 1 of 0\"");
}

#[test]
fn an_installed_site_keeps_its_own_error() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_of(0, ReaderMode::Rtl, &db);
    st.sources = vec![SourceInfo { id: 9, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.on_page_list_loaded(9, "/c", Vec::new(), Some("HTTP 503".into()), 2, &db);
    assert_eq!(st.reader.as_ref().unwrap().error.as_deref(), Some("HTTP 503"));
}

#[test]
fn a_chapter_that_will_not_load_says_so_plainly_without_the_server_address() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_of(0, ReaderMode::Rtl, &db);
    st.sources = vec![SourceInfo { id: 9, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.on_page_list_loaded(9, "/c", Vec::new(), Some("Failed to connect to api.mangadex.org/139.255.196.196:443".into()), 2, &db);
    let f = st.reader_chapter_failure().expect("a chapter that failed");
    assert_eq!(f.title, "Couldn't load this chapter");
    assert_eq!(f.detail, "Couldn't reach this site. Check your connection, then try again.");
    assert!(f.retry, "trying again can help here");
    assert!(!f.detail.chars().any(|c| c.is_ascii_digit()), "no address: {}", f.detail);
}

#[test]
fn a_chapter_failure_keeps_the_sites_own_short_answer_and_the_not_installed_sentence() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_of(0, ReaderMode::Rtl, &db);
    st.sources = vec![SourceInfo { id: 9, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.on_page_list_loaded(9, "/c", Vec::new(), Some("HTTP 503".into()), 2, &db);
    assert_eq!(st.reader_chapter_failure().unwrap().detail, "The site answered: HTTP 503");
    st.on_page_list_loaded(9, "/c", Vec::new(), Some("Failed to read the page list".into()), 2, &db);
    assert_eq!(st.reader_chapter_failure().unwrap().detail, "Couldn't read the page list");

    // A site that isn't installed: its sentence is the whole story, and Retry can't help.
    let mut gone = reader_of(0, ReaderMode::Rtl, &db);
    gone.backup_source_names.insert(9, "Weeb Central".into());
    gone.on_page_list_loaded(9, "/c", Vec::new(), Some("Source 9 is not loaded".into()), 2, &db);
    let f = gone.reader_chapter_failure().unwrap();
    assert_eq!(f.detail, "Weeb Central isn't installed. Install it in Browse > Extensions to read this");
    assert!(!f.retry);

    // Pages on screen, or still loading: nothing to say.
    let fine = reader_of(3, ReaderMode::Rtl, &db);
    assert!(fine.reader_chapter_failure().is_none());
}

#[test]
fn retry_on_a_failed_chapter_asks_the_site_for_it_again() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_of(0, ReaderMode::Rtl, &db);
    st.sources = vec![SourceInfo { id: 9, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.on_page_list_loaded(9, "/c", Vec::new(), Some("HTTP 503".into()), 2, &db);
    st.cmds.clear();
    let b = st.reader_retry_rect();
    let (x, y) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1040, &db);
    let r = st.reader.as_ref().unwrap();
    assert!(r.loading_pages, "the spinner is back");
    assert!(r.error.is_none());
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageList { source_id: 9, chapter_url } if chapter_url == "/c")));
}

#[test]
fn a_chapter_that_comes_back_with_no_pages_and_no_reason_still_says_so() {
    // A downloaded chapter whose folder is gone, or a site that answers with nothing: the
    // reader must not sit on a blank screen.
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader_of(0, ReaderMode::Rtl, &db);
    st.sources = vec![SourceInfo { id: 9, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.on_page_list_loaded(9, "/c", Vec::new(), None, 2, &db);
    let f = st.reader_chapter_failure().expect("an empty chapter is a failure too");
    assert_eq!(f.title, "Couldn't load this chapter");
    assert_eq!(f.detail, "No pages came back for it.");
    assert!(f.retry);
    // Still loading: nothing to say yet.
    let mut loading = reader_of(0, ReaderMode::Rtl, &db);
    loading.reader.as_mut().unwrap().loading_pages = true;
    assert!(loading.reader_chapter_failure().is_none());
}
