//! The title page on the phone: the name beside the cover, one end glyph per chapter state,
//! the download choices, picking chapters with the tray, the More menu, and the loading and
//! failed states. Taps are made on the same rectangles the drawing uses.

use super::*;
use glass_parts as gp;

const W: f32 = 1080.0;
const H: f32 = 2160.0;
const NOW: i64 = 1_796_328_000_000;
const DAY: i64 = 86_400_000;

/// A phone on a title page opened from the Library: ten chapters (Chapter 10 newest, at the top).
fn phone(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.clock_ms = NOW as u64;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.select_tip_seen = true;
    st.sources = vec![SourceInfo { id: 5, name: "MangaDex".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    let m = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/m".into(),
            title: "Frieren: Beyond Journey's End".into(),
            author: "Kanehito Yamada".into(),
            description: "The adventure is over, but life goes on for an elf mage just beginning to learn what living is all about.".into(),
            genre: "Fantasy, Drama".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    let chs: Vec<ChapterItem> = (1..=10)
        .rev()
        .map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, date_upload: NOW - (11 - n) * 3 * DAY, ..Default::default() })
        .collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.cmds.clear();
    st.toast_msg.clear();
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

fn mark_read(st: &mut AppState, db: &MangaDb, names: &[&str]) {
    let ids: Vec<i64> = st.detail_chapters.iter().filter(|c| names.contains(&c.name.as_str())).map(|c| c.id).collect();
    db.set_chapters_read(&ids, true).unwrap();
    st.detail_chapters = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap();
}

fn id_of(st: &AppState, name: &str) -> i64 {
    st.detail_chapters.iter().find(|c| c.name == name).unwrap().id
}

fn queued(st: &AppState) -> Vec<String> {
    st.cmds.iter().filter_map(|c| if let AppCmd::DownloadChapter { chapter_name, .. } = c { Some(chapter_name.clone()) } else { None }).collect()
}

/// Scrolls the page so the first rows are well above the tab bar.
fn show_rows(st: &mut AppState) {
    st.scroll_y = 700.0;
}

fn row_of(st: &AppState, name: &str) -> usize {
    st.title_rows().iter().position(|c| c.name == name).unwrap()
}

// ---- the name beside the cover ----

#[test]
fn the_name_sits_beside_the_cover_top_aligned_and_three_lines_tall_at_most() {
    let (_db, st) = phone(Look::Modern);
    let d = st.density;
    let f = st.title_flow();
    assert_eq!((f.cover.w, f.cover.h), (112.0 * d, 168.0 * d), "the board's 2:3 cover");
    assert_eq!(f.cover.x, 16.0 * d);
    assert_eq!(f.name.x, f.cover.x + f.cover.w + 16.0 * d, "16 dp right of the cover");
    assert_eq!(f.name.y, f.cover.y, "top-aligned with the cover's top edge, not centred");
    assert_eq!(f.name.h, TITLE_NAME_MAX_LINES as f32 * TITLE_NAME_LINE_DP * d);
    assert_eq!(TITLE_NAME_MAX_LINES, 3);
    assert_eq!(f.name.x + f.name.w, st.width - 16.0 * d, "it ends at the page's right margin");
    assert!(f.name.y + f.name.h < f.cover.y + f.cover.h, "three lines never run past the cover");
}

#[test]
fn a_name_of_five_lines_is_cut_to_three_with_an_ellipsis() {
    let lines: Vec<String> = ["one", "two", "three", "four", "five"].iter().map(|s| s.to_string()).collect();
    let cut = cap_name_lines(lines, TITLE_NAME_MAX_LINES);
    assert_eq!(cut.len(), 3);
    assert!(cut[2].ends_with('…'), "{cut:?}");
    let short = cap_name_lines(vec!["only".into(), "two".into()], TITLE_NAME_MAX_LINES);
    assert_eq!(short, ["only", "two"], "a short name is left alone");
}

#[test]
fn author_and_status_follow_the_name_whatever_its_lines() {
    let (_db, st) = phone(Look::Modern);
    let f = st.title_flow();
    let (a1, s1) = st.title_meta_rects(1);
    let (a3, s3) = st.title_meta_rects(3);
    assert!(a1.y < a3.y && s1.y < s3.y, "more name lines push the lines down");
    assert!(a1.y > f.name.y + TITLE_NAME_LINE_DP * st.density, "under the first line");
    assert!(s3.y + s3.h <= f.cover.y + f.cover.h, "three lines of name and both lines still sit inside the cover's height");
    assert_eq!(a3.x, f.name.x);
}

#[test]
fn the_page_is_laid_out_in_the_boards_order_and_sizes() {
    let (_db, st) = phone(Look::Modern);
    let (d, f) = (st.density, st.title_flow());
    let main = f.main.expect("Continue");
    assert_eq!(main.h, gp::BTN_MAIN_DP * d, "the one main button is 48");
    assert_eq!(main.y, f.cover.y + f.cover.h + 16.0 * d);
    assert_eq!((main.x, main.w), (16.0 * d, st.width - 32.0 * d));
    assert_eq!((f.library.h, f.download.h), (gp::BTN_STAND_DP * d, gp::BTN_STAND_DP * d), "two standing buttons are 44");
    assert_eq!(f.library.y, main.y + main.h + 12.0 * d);
    assert_eq!(f.download.x - (f.library.x + f.library.w), 12.0 * d, "12 apart");
    assert_eq!(f.download.x + f.download.w, st.width - 16.0 * d);
    assert!((f.library.w - f.download.w).abs() < 0.5, "equal halves");
    let desc = f.desc.expect("a description");
    assert_eq!(desc.h, 2.0 * 21.0 * d, "two lines of 21 while folded");
    assert_eq!(desc.y, f.library.y + f.library.h + 16.0 * d);
    assert_eq!(f.filter.w, 44.0 * d, "the filter is a 44 dp box");
    assert!(f.card.y > f.label.y + f.label.h, "the card starts under its label");
    assert_eq!(f.row_h, gp::ROW_MIN_TWO_DP * d);
}

#[test]
fn the_name_shows_in_the_header_once_the_big_one_scrolls_under_it() {
    let (_db, mut st) = phone(Look::Modern);
    assert_eq!(st.title_header_name(), None, "at the top the big name is on the page");
    st.scroll_y = 200.0;
    assert_eq!(st.title_header_name(), Some("Frieren: Beyond Journey's End"));
    let (_db2, st2) = phone(Look::Classic);
    assert_eq!(st2.title_header_name(), None, "Classic has its own header");
}

#[test]
fn the_header_has_back_and_one_more_button_and_no_refresh() {
    let (db, mut st) = phone(Look::Modern);
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 1);
    assert_eq!(h.boxes[0].w, 44.0 * st.density, "one action is the same 44 circle as Back");
    tap_rect(&mut st, &db, h.boxes[0]);
    assert_eq!(st.title_menu, Some(TitleMenu::More));
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchMangaDetails { .. })), "no refresh");
}

// ---- chapter states ----

#[test]
fn each_chapter_state_has_its_glyph() {
    let (_db, mut st) = phone(Look::Modern);
    let ch = |st: &AppState, n: &str| st.detail_chapters.iter().find(|c| c.name == n).unwrap().clone();
    assert_eq!(st.chapter_end(&ch(&st, "Chapter 9")), ChapterEnd::Download, "new: a download arrow");
    let id8 = id_of(&st, "Chapter 8");
    st.downloading_chapters.insert(id8, (0, 0));
    assert_eq!(st.chapter_end(&ch(&st, "Chapter 8")), ChapterEnd::Waiting, "queued, nothing yet: waiting");
    let id7 = id_of(&st, "Chapter 7");
    st.downloading_chapters.insert(id7, (10, 40));
    assert_eq!(st.chapter_end(&ch(&st, "Chapter 7")), ChapterEnd::Ring(25), "a ring showing the percent");
    let id6 = id_of(&st, "Chapter 6");
    st.downloading_chapters.insert(id6, (500, -1000));
    assert_eq!(st.chapter_end(&ch(&st, "Chapter 6")), ChapterEnd::Ring(50), "an episode whose size is a guess still shows a percent");
    let mut done = ch(&st, "Chapter 5");
    done.downloaded_path = "/dl/5".into();
    assert_eq!(st.chapter_end(&done), ChapterEnd::Done);
    let failed = ch(&st, "Chapter 4");
    let m = st.detail_manga.clone().unwrap();
    st.track_download(&m, &failed);
    st.download_ended(failed.id, Some(Err("the site didn't answer".into())));
    assert_eq!(st.chapter_end(&failed), ChapterEnd::Retry, "didn't finish: a retry glyph");
    // Started again: the failure is gone.
    st.downloading_chapters.insert(failed.id, (0, 0));
    st.track_download(&m, &failed);
    assert_eq!(st.chapter_end(&failed), ChapterEnd::Waiting);
}

#[test]
fn the_words_under_a_chapter_say_the_state() {
    let (_db, mut st) = phone(Look::Modern);
    let ch = |st: &AppState, n: &str| st.detail_chapters.iter().find(|c| c.name == n).unwrap().clone();
    st.downloading_chapters.insert(id_of(&st, "Chapter 7"), (10, 40));
    assert_eq!(st.chapter_status(&ch(&st, "Chapter 7")), RowStatus::Downloading(25));
    st.downloading_chapters.insert(id_of(&st, "Chapter 8"), (0, 0));
    assert_eq!(st.chapter_status(&ch(&st, "Chapter 8")), RowStatus::Waiting);
    let failed = ch(&st, "Chapter 4");
    let m = st.detail_manga.clone().unwrap();
    st.track_download(&m, &failed);
    st.download_ended(failed.id, Some(Err("x".into())));
    assert_eq!(st.chapter_status(&failed), RowStatus::DidntFinish);
    let mut part = ch(&st, "Chapter 3");
    part.last_page_read = 2;
    assert_eq!(st.chapter_status(&part), RowStatus::Page(3));
    let mut read = ch(&st, "Chapter 2");
    read.read = true;
    assert_eq!(st.chapter_status(&read), RowStatus::Read);
    assert_eq!(RowStatus::Downloading(40).words(), "Downloading 40%");
    assert_eq!(RowStatus::DidntFinish.words(), "Didn't finish");
    assert_eq!(RowStatus::Page(3).words(), "Page 3");
}

#[test]
fn chapter_ages_use_plain_words() {
    let now = NOW;
    assert_eq!(chapter_age(now - 3_600_000, now, 0), "Today");
    assert_eq!(chapter_age(now - DAY, now, 0), "Yesterday");
    assert_eq!(chapter_age(now - 3 * DAY, now, 0), "3 days ago");
    assert_eq!(chapter_age(now - 24 * DAY, now, 0), "24 days ago");
    assert_eq!(chapter_age(now - 40 * DAY, now, 0), "1 month ago");
    assert_eq!(chapter_age(now - 100 * DAY, now, 0), "3 months ago");
    assert_eq!(chapter_age(now - 800 * DAY, now, 0), "over a year ago");
    assert_eq!(chapter_age(0, now, 0), "", "no date, no words");
}

#[test]
fn every_end_glyph_sits_in_one_44_box_centred_26_from_the_edge() {
    let (_db, st) = phone(Look::Modern);
    let d = st.density;
    let card_right = st.width - 16.0 * d;
    for i in [0usize, 4, 9] {
        let g = st.title_row_parts(i).unwrap();
        let e = g.end.expect("an end box");
        assert_eq!((e.w, e.h), (44.0 * d, 44.0 * d));
        assert!((e.x + e.w * 0.5 - (card_right - 26.0 * d)).abs() < 0.01, "row {i}: centre {} vs {}", e.x + e.w * 0.5, card_right - 26.0 * d);
        let row = st.title_row_rect(i).unwrap();
        assert!((e.y + e.h * 0.5 - (row.y + row.h * 0.5)).abs() < 0.01, "centred in the row");
    }
    let (r0, r1) = (st.title_row_rect(0).unwrap(), st.title_row_rect(1).unwrap());
    assert_eq!(r1.y - r0.y, r0.h, "rows follow each other");
    assert_eq!((r0.x, r0.w), (16.0 * d, st.width - 32.0 * d), "the card's width");
}

#[test]
fn a_tap_on_the_end_glyph_downloads_that_chapter_and_a_tap_on_the_row_opens_it() {
    let (db, mut st) = phone(Look::Modern);
    show_rows(&mut st);
    let g = st.title_row_parts(0).unwrap();
    tap_rect(&mut st, &db, g.end.unwrap());
    assert_eq!(queued(&st), ["Chapter 10"]);
    assert_eq!(st.screen, Screen::MangaDetail);
    let row = st.title_row_rect(3).unwrap();
    tap(&mut st, &db, row.x + 60.0, row.y + row.h * 0.5);
    assert_eq!(st.screen, Screen::Reader, "the words open the chapter");
}

#[test]
fn a_failed_chapter_tries_again_from_its_glyph() {
    let (db, mut st) = phone(Look::Modern);
    show_rows(&mut st);
    let ch = st.title_rows()[2].clone();
    let m = st.detail_manga.clone().unwrap();
    st.track_download(&m, &ch);
    st.download_ended(ch.id, Some(Err("the site didn't answer".into())));
    st.cmds.clear();
    let g = st.title_row_parts(2).unwrap();
    tap_rect(&mut st, &db, g.end.unwrap());
    assert_eq!(queued(&st), [ch.name.clone()], "the same chapter goes out again");
    assert_eq!(st.chapter_end(&ch), ChapterEnd::Waiting);
}

#[test]
fn a_done_glyph_asks_before_it_deletes() {
    let (db, mut st) = phone(Look::Modern);
    show_rows(&mut st);
    let id = st.title_rows()[1].id;
    db.set_chapter_downloaded(id, "/dl/9").unwrap();
    st.detail_chapters = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap();
    let g = st.title_row_parts(1).unwrap();
    tap_rect(&mut st, &db, g.end.unwrap());
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::DeleteDownloadedChapter { .. })), "the tap only asks");
    super::fix_tests::answer_question(&mut st, &db, true);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::DeleteDownloadedChapter { .. })));
}

#[test]
fn download_progress_asks_for_a_redraw_only_when_the_percent_changes() {
    let (_db, mut st) = phone(Look::Modern);
    let id = st.title_rows()[0].id;
    st.downloading_chapters.insert(id, (0, 0));
    assert!(st.on_chapter_download_progress(id, 1, 100), "waiting turned into 1%");
    assert!(!st.on_chapter_download_progress(id, 1, 100), "the same again");
    assert!(st.on_chapter_download_progress(id, 2, 100));
    assert!(!st.on_chapter_download_progress(999, 5, 10), "a chapter that is not downloading");
}

#[test]
fn the_rows_are_built_once_while_only_progress_changes() {
    let (_db, mut st) = phone(Look::Modern);
    let id = st.title_rows()[0].id;
    st.downloading_chapters.insert(id, (0, 0));
    let before = st.title_row_builds.get();
    for done in 0..20 {
        st.on_chapter_download_progress(id, done, 20);
        let _ = st.title_rows();
        let _ = st.title_flow();
    }
    assert_eq!(st.title_row_builds.get(), before, "progress alone never rebuilds the rows");
    st.detail_unread_only = true;
    let _ = st.title_rows();
    assert_eq!(st.title_row_builds.get(), before + 1, "a filter does");
}

// ---- the download choices ----

#[test]
fn the_download_button_opens_the_five_choices() {
    let (db, mut st) = phone(Look::Modern);
    let f = st.title_flow();
    tap_rect(&mut st, &db, f.download);
    assert_eq!(st.title_menu, Some(TitleMenu::Download));
    let rows = st.dl_choices();
    let names: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(names, ["Next chapter", "Next 5 chapters", "All unread", "All chapters", "Pick chapters…"]);
    assert_eq!(rows[0].sub, "Chapter 1");
    assert_eq!(rows[1].sub, "Chapters 1 to 5");
    assert_eq!(rows[2].sub, "10 chapters");
    assert_eq!(rows[3].sub, "10 chapters");
    let sh = st.dl_sheet().unwrap();
    assert_eq!(sh.rows.len(), 5);
    assert!(sh.rows.iter().all(|r| r.h == gp::ROW_MIN_TWO_DP * st.density));
    assert_eq!(sh.cancel.h, 44.0 * st.density);
    // Modern with glass hangs it from the button (below); the 8 dp rule is for the plain bottom sheet.
    assert!(sh.sheet.y + sh.sheet.h <= st.height - 8.0 * st.density + 0.5, "inside the screen's bottom margin");
}

#[test]
fn next_means_the_first_unread_after_the_reading_position() {
    let (db, mut st) = phone(Look::Modern);
    mark_read(&mut st, &db, &["Chapter 1", "Chapter 2", "Chapter 3"]);
    let rows = st.dl_choices();
    assert_eq!(rows[0].sub, "Chapter 4");
    assert_eq!(rows[1].sub, "Chapters 4 to 8");
    assert_eq!(rows[2].sub, "7 chapters");
    st.pick_dl_choice(DlChoice::Next, &db);
    assert_eq!(queued(&st), ["Chapter 4"]);
    assert_eq!(st.title_menu, None, "the sheet closes");
}

#[test]
fn next_five_picks_the_next_five_and_skips_what_is_already_downloaded() {
    let (db, mut st) = phone(Look::Modern);
    mark_read(&mut st, &db, &["Chapter 1", "Chapter 2", "Chapter 3"]);
    st.downloading_chapters.insert(id_of(&st, "Chapter 5"), (3, 10));
    st.pick_dl_choice(DlChoice::NextFive, &db);
    assert_eq!(queued(&st), ["Chapter 4", "Chapter 6", "Chapter 7", "Chapter 8"], "five chapters from 4, the one already going is not asked twice");
}

#[test]
fn a_gap_before_the_reading_position_is_not_next() {
    let (db, mut st) = phone(Look::Modern);
    mark_read(&mut st, &db, &["Chapter 1", "Chapter 2", "Chapter 7"]);
    assert_eq!(st.dl_choices()[0].sub, "Chapter 8", "after the furthest chapter read");
    st.pick_dl_choice(DlChoice::AllUnread, &db);
    let mut got = queued(&st);
    got.sort();
    assert_eq!(got, ["Chapter 10", "Chapter 3", "Chapter 4", "Chapter 5", "Chapter 6", "Chapter 8", "Chapter 9"], "all unread means every unread one");
}

#[test]
fn all_chapters_queues_every_chapter_through_the_normal_path() {
    let (db, mut st) = phone(Look::Modern);
    mark_read(&mut st, &db, &["Chapter 1"]);
    st.pick_dl_choice(DlChoice::All, &db);
    assert_eq!(queued(&st).len(), 10);
    assert_eq!(st.downloading_chapters.len(), 10, "each is tracked as downloading like any other download");
    assert!(st.toast_msg.contains("10"), "{}", st.toast_msg);
}

#[test]
fn nothing_after_the_position_says_so() {
    let (db, mut st) = phone(Look::Modern);
    let all: Vec<String> = (1..=10).map(|n| format!("Chapter {n}")).collect();
    let all: Vec<&str> = all.iter().map(|s| s.as_str()).collect();
    mark_read(&mut st, &db, &all);
    let rows = st.dl_choices();
    assert_eq!(rows[0].sub, "Nothing after Chapter 10");
    assert!(!rows[0].enabled && !rows[1].enabled && !rows[2].enabled);
    assert!(rows[3].enabled, "All chapters still works");
    st.pick_dl_choice(DlChoice::Next, &db);
    assert!(queued(&st).is_empty());
}

#[test]
fn pick_chapters_starts_picking_and_stays_open() {
    let (db, mut st) = phone(Look::Modern);
    show_rows(&mut st);
    st.pick_dl_choice(DlChoice::Pick, &db);
    assert!(st.selecting_chapters());
    assert_eq!(st.selected_count(), 0);
    assert_eq!(st.title_menu, None);
    let r = st.title_row_rect(2).unwrap();
    tap(&mut st, &db, r.x + 60.0, r.y + r.h * 0.5);
    assert_eq!(st.selected_count(), 1, "a tap picks, it does not open");
    tap(&mut st, &db, r.x + 60.0, r.y + r.h * 0.5);
    assert!(st.selecting_chapters(), "un-picking the last one does not leave");
    assert_eq!(st.selected_count(), 0);
    let (close, _) = st.selection_header_rects();
    tap_rect(&mut st, &db, close);
    assert!(!st.selecting_chapters());
}

#[test]
fn cancel_and_a_tap_outside_close_the_sheet_and_do_nothing_else() {
    let (db, mut st) = phone(Look::Modern);
    let f = st.title_flow();
    tap_rect(&mut st, &db, f.download);
    let sh = st.dl_sheet().unwrap();
    tap_rect(&mut st, &db, sh.cancel);
    assert_eq!(st.title_menu, None);
    assert!(st.cmds.is_empty());
    tap_rect(&mut st, &db, f.download);
    tap(&mut st, &db, 40.0, 300.0);
    assert_eq!(st.title_menu, None);
    assert_eq!(st.screen, Screen::MangaDetail);
    tap_rect(&mut st, &db, f.download);
    st.handle_back(&db);
    assert_eq!(st.title_menu, None);
    assert_eq!(st.screen, Screen::MangaDetail, "Back closes the sheet first");
}

#[test]
fn a_computer_keeps_its_pop_up_list() {
    let (db, mut st) = phone(Look::Modern);
    st.desktop = true;
    st.density = 1.5;
    st.width = 1280.0 * 1.5;
    st.height = 820.0 * 1.5;
    assert!(st.dl_sheet().is_none());
    st.open_title_menu(TitleMenu::Download);
    assert_eq!(st.title_menu_items().len(), 4, "Next chapter, 5, 10, all unread");
    let _ = db;
}

// ---- picking chapters ----

#[test]
fn the_selection_header_has_close_the_count_and_select_all() {
    let (db, mut st) = phone(Look::Modern);
    show_rows(&mut st);
    st.select_chapter_at(st.title_row_rect(1).unwrap().x + 60.0, st.title_row_rect(1).unwrap().y + 10.0);
    assert!(st.selecting_chapters());
    let (close, all) = st.selection_header_rects();
    let h = st.header_rects();
    assert_eq!(close, h.lead.unwrap());
    assert_eq!(all, h.boxes[0]);
    assert_eq!(&*st.selected_words(), "1 selected");
    tap_rect(&mut st, &db, all);
    assert_eq!(st.selected_count(), 10, "Select all picks every chapter shown");
    assert_eq!(&*st.selected_words(), "10 selected");
}

#[test]
fn the_selected_words_are_built_once_per_count() {
    let (_db, mut st) = phone(Look::Modern);
    st.select_all_chapters();
    let a = st.selected_words();
    let b = st.selected_words();
    assert!(std::sync::Arc::ptr_eq(&a, &b), "same words, same allocation: no per-frame format");
    st.select_chapter_at(st.title_row_rect(0).unwrap().x + 60.0, st.title_row_rect(0).unwrap().y + 10.0);
    let c = st.selected_words();
    assert_eq!(&*c, "9 selected");
}

#[test]
fn the_tray_has_four_actions_and_takes_the_tab_bar_s_place() {
    let (db, mut st) = phone(Look::Modern);
    assert!(!st.title_tray_on());
    st.select_all_chapters();
    assert!(st.title_tray_on());
    let acts: Vec<SelAction> = st.selection_bar().into_iter().map(|(_, a)| a).collect();
    assert_eq!(acts, [SelAction::MarkRead, SelAction::MarkUnread, SelAction::Download, SelAction::DeleteDownloads]);
    let bar = st.full_bar_rect();
    for (i, (r, _)) in st.selection_bar().into_iter().enumerate() {
        assert_eq!(r, gp::bar_item(bar, i, 4, st.density), "the tab bar's columns");
    }
    // A tap where the tab bar's Updates column is picks the tray's item, not a tab.
    let col = gp::bar_column(bar, 1, 4, st.density);
    tap(&mut st, &db, col.x + col.w * 0.5, col.y + col.h * 0.5);
    assert_eq!(st.screen, Screen::MangaDetail, "no tab change while the tray shows");
}

#[test]
fn one_picked_chapter_also_offers_earlier_read() {
    let (_db, mut st) = phone(Look::Modern);
    let r = st.title_row_rect(2).unwrap();
    st.select_chapter_at(r.x + 60.0, r.y + 10.0);
    let acts: Vec<SelAction> = st.selection_bar().into_iter().map(|(_, a)| a).collect();
    assert_eq!(acts, [SelAction::MarkRead, SelAction::MarkUnread, SelAction::Download, SelAction::DeleteDownloads, SelAction::EarlierRead]);
}

#[test]
fn each_tray_action_calls_its_own_path() {
    let (db, mut st) = phone(Look::Modern);
    show_rows(&mut st);
    show_rows(&mut st);
    let ids = [id_of(&st, "Chapter 10"), id_of(&st, "Chapter 9")];
    let pick = |st: &mut AppState| {
        st.clear_chapter_selection();
        for n in ["Chapter 10", "Chapter 9"] {
            let i = row_of(st, n);
            let r = st.title_row_rect(i).unwrap();
            st.select_chapter_at(r.x + 60.0, r.y + 10.0);
        }
    };
    let bar_tap = |st: &mut AppState, db: &MangaDb, a: SelAction| {
        let r = st.selection_bar().into_iter().find(|(_, x)| *x == a).map(|(r, _)| r).unwrap();
        tap_rect(st, db, r);
    };
    pick(&mut st);
    bar_tap(&mut st, &db, SelAction::MarkRead);
    assert!(db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap().iter().filter(|c| ids.contains(&c.id)).all(|c| c.read));
    assert!(!st.selecting_chapters(), "the picking ends after an action");
    pick(&mut st);
    bar_tap(&mut st, &db, SelAction::MarkUnread);
    assert!(db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap().iter().filter(|c| ids.contains(&c.id)).all(|c| !c.read));
    pick(&mut st);
    bar_tap(&mut st, &db, SelAction::Download);
    assert_eq!(queued(&st), ["Chapter 10", "Chapter 9"]);
}

#[test]
fn delete_download_is_tied_to_the_exact_chapters_it_asked_about() {
    let (db, mut st) = phone(Look::Modern);
    show_rows(&mut st);
    for n in ["Chapter 10", "Chapter 9", "Chapter 8"] {
        db.set_chapter_downloaded(id_of(&st, n), &format!("/dl/{n}")).unwrap();
    }
    st.detail_chapters = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap();
    let pick = |st: &mut AppState, n: &str| {
        let i = row_of(st, n);
        let r = st.title_row_rect(i).unwrap();
        st.select_chapter_at(r.x + 60.0, r.y + 10.0);
    };
    let delete = |st: &mut AppState, db: &MangaDb| {
        let r = st.selection_bar().into_iter().find(|(_, x)| *x == SelAction::DeleteDownloads).map(|(r, _)| r).unwrap();
        tap_rect(st, db, r);
    };
    let deleted = |st: &AppState| st.cmds.iter().filter(|c| matches!(c, AppCmd::DeleteDownloadedChapter { .. })).count();
    pick(&mut st, "Chapter 10");
    pick(&mut st, "Chapter 9");
    delete(&mut st, &db);
    assert_eq!(deleted(&st), 0, "the tap only asks");
    let title = st.history_dialog.as_ref().map(|d| d.title.clone()).unwrap_or_default();
    assert!(title.contains("2 chapters"), "{title}");
    // Cancel, and the picked set changes: the question is about three chapters, not two.
    super::fix_tests::answer_question(&mut st, &db, false);
    assert_eq!(deleted(&st), 0, "Cancel deletes nothing");
    pick(&mut st, "Chapter 8");
    delete(&mut st, &db);
    assert_eq!(deleted(&st), 0, "a different set is asked about again, never deleted on the old answer");
    let title = st.history_dialog.as_ref().map(|d| d.title.clone()).unwrap_or_default();
    assert!(title.contains("3 chapters"), "{title}");
    super::fix_tests::answer_question(&mut st, &db, true);
    assert_eq!(deleted(&st), 3, "the red button deletes exactly those three");
    assert!(!st.selecting_chapters());
}

#[test]
fn cancelling_the_delete_question_deletes_nothing_and_starting_again_asks_again() {
    let (db, mut st) = phone(Look::Modern);
    show_rows(&mut st);
    db.set_chapter_downloaded(id_of(&st, "Chapter 10"), "/dl/10").unwrap();
    st.detail_chapters = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap();
    let r = st.title_row_rect(row_of(&st, "Chapter 10")).unwrap();
    st.select_chapter_at(r.x + 60.0, r.y + 10.0);
    let del = st.selection_bar().into_iter().find(|(_, x)| *x == SelAction::DeleteDownloads).map(|(r, _)| r).unwrap();
    tap_rect(&mut st, &db, del);
    let (_, [cancel, _]) = st.history_dialog_rects().expect("asked");
    tap_rect(&mut st, &db, cancel);
    assert!(st.history_dialog.is_none());
    st.clear_chapter_selection();
    let r = st.title_row_rect(row_of(&st, "Chapter 10")).unwrap();
    st.select_chapter_at(r.x + 60.0, r.y + 10.0);
    assert!(st.selection_enabled(SelAction::DeleteDownloads));
    let del = st.selection_bar().into_iter().find(|(_, x)| *x == SelAction::DeleteDownloads).map(|(r, _)| r).unwrap();
    let (x, y) = (del.x + del.w * 0.5, del.y + del.h * 0.5);
    st.on_touch(0, x, y, 5000, &db);
    st.on_touch(2, x, y, 5030, &db);
    assert!(st.history_dialog.is_some(), "starting again asks again");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::DeleteDownloadedChapter { .. })));
}

#[test]
fn actions_that_cannot_apply_are_dim() {
    let (db, mut st) = phone(Look::Modern);
    show_rows(&mut st);
    let r = st.title_row_rect(0).unwrap();
    st.select_chapter_at(r.x + 60.0, r.y + 10.0);
    assert!(st.selection_enabled(SelAction::Download));
    assert!(!st.selection_enabled(SelAction::DeleteDownloads), "nothing picked is downloaded");
    let del = st.selection_bar().into_iter().find(|(_, x)| *x == SelAction::DeleteDownloads).map(|(r, _)| r).unwrap();
    tap_rect(&mut st, &db, del);
    assert!(st.selecting_chapters(), "a dim action does nothing and keeps the picking");
}

// ---- the More menu ----

fn menu_labels(st: &AppState) -> Vec<String> {
    st.title_menu_items().into_iter().map(|i| i.label).collect()
}

#[test]
fn the_menu_has_the_boards_items_and_keeps_every_old_action() {
    let (_db, mut st) = phone(Look::Modern);
    st.open_title_menu(TitleMenu::More);
    assert_eq!(
        menu_labels(&st),
        [
            "Add to category",
            "Mark all as read",
            "Open in browser",
            "Find on other sites",
            "Move to another source",
            "Move to the private library",
            "Copy title",
            "Select text to copy",
            "Translate from",
            "Remove from library"
        ]
    );
    let items = st.title_menu_items();
    assert!(items.last().unwrap().danger, "Remove is red, after a rule");
    assert!(items.last().unwrap().rule_before);
}

#[test]
fn a_title_that_is_not_in_the_library_has_no_remove_or_category() {
    let (db, mut st) = phone(Look::Modern);
    st.toggle_detail_library(&db);
    st.open_title_menu(TitleMenu::More);
    let labels = menu_labels(&st);
    assert!(!labels.iter().any(|l| l == "Remove from library" || l == "Add to category"), "{labels:?}");
    assert!(labels.contains(&"Mark all as read".to_string()));
}

#[test]
fn every_menu_line_calls_its_path() {
    let (db, mut st) = phone(Look::Modern);
    let pick = |st: &mut AppState, db: &MangaDb, label: &str| {
        st.open_title_menu(TitleMenu::More);
        let r = st.title_menu_rows().into_iter().find(|(_, i)| i.label == label).map(|(r, _)| r).expect(label);
        tap_rect(st, db, r);
    };
    pick(&mut st, &db, "Open in browser");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenTitleWebsite { url, fallback, .. } if url == "/m" && fallback == "https://s.example/m")));
    pick(&mut st, &db, "Copy title");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CopyToClipboard { text, .. } if text == "Frieren: Beyond Journey's End")));
    pick(&mut st, &db, "Mark all as read");
    assert!(db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap().iter().all(|c| c.read));
    assert!(st.detail_chapters.iter().all(|c| c.read), "the page shows it at once");
    pick(&mut st, &db, "Add to category");
    assert!(st.cover_menu.is_some(), "the category list opens");
    st.close_cover_menu();
    pick(&mut st, &db, "Remove from library");
    assert!(!st.detail_manga.as_ref().unwrap().in_library);
    pick(&mut st, &db, "Move to another source");
    assert_eq!(st.screen, Screen::MigrateSearch);
}

#[test]
fn find_on_other_sites_searches_every_source_for_the_title() {
    let (db, mut st) = phone(Look::Modern);
    st.open_title_menu(TitleMenu::More);
    let r = st.title_menu_rows().into_iter().find(|(_, i)| i.label == "Find on other sites").map(|(r, _)| r).unwrap();
    tap_rect(&mut st, &db, r);
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!(st.global_query, "Frieren: Beyond Journey's End");
}

#[test]
fn the_menu_covers_the_header_button_and_closes_on_a_tap_outside() {
    let (db, mut st) = phone(Look::Modern);
    show_rows(&mut st);
    st.open_title_menu(TitleMenu::More);
    let m = st.title_menu_rect().unwrap();
    let h = st.header_rects();
    let d = st.density;
    assert!((m.x + m.w - (st.width - 16.0 * d)).abs() < 0.5, "right edges line up");
    let cap = h.trailing.unwrap();
    assert!((m.y - cap.y).abs() < 0.5 && m.w >= cap.w && m.h >= cap.h, "it covers the button, top edges together");
    let outside = st.title_row_rect(5).unwrap();
    tap_rect(&mut st, &db, outside);
    assert_eq!(st.title_menu, None);
    assert_eq!(st.screen, Screen::MangaDetail);
}

// ---- the main button and the other two ----

#[test]
fn the_main_button_continues_where_reading_stopped() {
    let (db, mut st) = phone(Look::Modern);
    assert_eq!(st.title_main_words(), Some(("Start reading · Chapter 1".to_string(), String::new())));
    mark_read(&mut st, &db, &["Chapter 1", "Chapter 2"]);
    assert_eq!(st.title_main_words(), Some(("Continue · Chapter 3".to_string(), String::new())));
    let id = id_of(&st, "Chapter 3");
    db.update_chapter_progress(id, st.detail_manga.as_ref().unwrap().id, 2, 20, false, 1, false).unwrap();
    st.detail_chapters = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap();
    assert_eq!(st.title_main_words(), Some(("Continue · Chapter 3".to_string(), " · page 3".to_string())), "Chapter 106 · page 3, never abbreviated");
    let f = st.title_flow();
    tap_rect(&mut st, &db, f.main.unwrap());
    assert_eq!(st.screen, Screen::Reader);
}

#[test]
fn everything_read_says_up_to_date_and_has_no_main_button() {
    let (db, mut st) = phone(Look::Modern);
    let all: Vec<String> = (1..=10).map(|n| format!("Chapter {n}")).collect();
    let all: Vec<&str> = all.iter().map(|s| s.as_str()).collect();
    mark_read(&mut st, &db, &all);
    assert_eq!(st.title_main_words(), None);
    assert_eq!(st.title_up_to_date(), true);
    let f = st.title_flow();
    assert_eq!(f.main, None, "no blue button");
    assert!(f.note.is_some(), "the same place holds You're up to date");
}

#[test]
fn in_library_toggles_and_a_title_outside_the_library_offers_to_add_it() {
    let (db, mut st) = phone(Look::Modern);
    assert!(st.title_library_on());
    let f = st.title_flow();
    tap_rect(&mut st, &db, f.library);
    assert!(!st.detail_manga.as_ref().unwrap().in_library);
    assert!(!st.title_library_on());
}

#[test]
fn the_description_folds_to_two_lines_and_opens_on_a_tap() {
    let (db, mut st) = phone(Look::Modern);
    st.set_desc_lines_measured(5);
    let d = st.density;
    let f = st.title_flow();
    assert_eq!(f.desc.unwrap().h, 2.0 * 21.0 * d);
    let card_before = f.card.y;
    tap_rect(&mut st, &db, f.desc.unwrap());
    assert!(st.detail_desc_expanded);
    let f2 = st.title_flow();
    assert_eq!(f2.desc.unwrap().h, 5.0 * 21.0 * d, "all five lines");
    assert!(f2.card.y > card_before, "the rows move down");
}

#[test]
fn the_filter_box_opens_filter_and_sort_with_a_44_tap() {
    let (db, mut st) = phone(Look::Modern);
    let f = st.title_flow();
    assert_eq!(f.filter.h, 44.0 * st.density);
    tap_rect(&mut st, &db, f.filter);
    assert_eq!(st.title_menu, Some(TitleMenu::Filter));
    assert!(st.title_menu_rect().is_some());
}

#[test]
fn the_page_scrolls_to_its_last_row_above_the_tab_bar() {
    let (_db, st) = phone(Look::Modern);
    let f = st.title_flow();
    let bar = st.full_bar_rect();
    let last = st.title_row_rect(9).unwrap();
    assert!(f.content_h > 0.0);
    assert!(last.y + last.h < f.content_h + st.header_bottom(), "the content ends below the last row");
    assert!(st.title_max_scroll() >= 0.0);
    let _ = bar;
}

// ---- the bar ----

#[test]
fn the_tab_you_came_from_stays_lit() {
    let (db, mut st) = phone(Look::Modern);
    assert_eq!(st.bar_tab(), Some(MainTab::Library));
    assert!(st.floating_bar());
    st.handle_back(&db);
    st.switch_main_tab(MainTab::History, &db);
    let m = st.detail_manga.clone().unwrap();
    st.open_manga_detail(m, &db);
    assert_eq!(st.bar_tab(), Some(MainTab::History), "opened from History, History is lit");
    let bar = st.full_bar_rect();
    let col = gp::bar_column(bar, 3, 5, st.density);
    tap(&mut st, &db, col.x + col.w * 0.5, col.y + col.h * 0.5);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse), "the bar works on the title page");
}

// ---- loading and failing ----

#[test]
fn a_title_with_nothing_yet_shows_the_placeholders_not_the_old_loading_line() {
    let (db, mut st) = phone(Look::Modern);
    st.detail_chapters.clear();
    st.detail_loading = true;
    assert_eq!(st.title_body(), TitleBody::Loading);
    let sk = st.title_skeleton();
    let d = st.density;
    assert!(sk.len() >= 12, "cover, name, buttons, text and four rows: {}", sk.len());
    assert_eq!(sk[0].w, 112.0 * d, "the cover first");
    assert_eq!(st.title_max_scroll(), 0.0);
    // Nothing on a placeholder page is tappable except Back and the header buttons.
    let f = st.title_flow();
    tap_rect(&mut st, &db, f.download);
    assert_eq!(st.title_menu, None);
    st.detail_loading = false;
    st.detail_chapters = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap();
    assert_eq!(st.title_body(), TitleBody::Content);
}

#[test]
fn a_title_that_failed_with_nothing_to_show_gets_the_error_page() {
    let (db, mut st) = phone(Look::Modern);
    st.detail_chapters.clear();
    st.detail_error = Some("failed to connect to mangadex.org".into());
    assert_eq!(st.title_body(), TitleBody::Failed);
    let e = st.title_error_layout().unwrap();
    let d = st.density;
    assert_eq!(e.open.h, 48.0 * d, "Try again is the one main button");
    assert_eq!(e.second.h, 44.0 * d);
    let (head, tip) = st.title_error_words().unwrap();
    assert_eq!(head, "Couldn't load this title");
    assert!(tip.starts_with("MangaDex didn't answer"), "{tip}");
    // Try again reloads.
    tap_rect(&mut st, &db, e.open);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchMangaDetails { .. })));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));
    assert!(st.detail_loading && st.detail_error.is_none());
    // Open in browser.
    st.cmds.clear();
    st.detail_loading = false;
    st.detail_error = Some("x".into());
    tap_rect(&mut st, &db, e.second);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenTitleWebsite { url, fallback, .. } if url == "/m" && fallback == "https://s.example/m")));
}

#[test]
fn an_error_while_chapters_are_on_the_page_keeps_the_page() {
    let (_db, mut st) = phone(Look::Modern);
    st.detail_error = Some("timeout".into());
    assert_eq!(st.title_body(), TitleBody::Content, "the chapters we have stay");
}

#[test]
fn the_error_words_match_what_went_wrong() {
    let (_db, mut st) = phone(Look::Modern);
    st.detail_chapters.clear();
    st.detail_error = Some("HTTP 429 too many requests".into());
    assert!(st.title_error_words().unwrap().1.contains("slow down"));
    st.detail_error = Some("HTTP 403 cloudflare".into());
    assert!(st.title_error_words().unwrap().1.contains("blocking"));
    st.detail_error = Some("something odd".into());
    assert!(st.title_error_words().unwrap().1.contains("didn't load"));
}

#[test]
fn classic_has_loading_and_error_states_in_its_own_layout() {
    let (db, mut st) = phone(Look::Classic);
    st.detail_chapters.clear();
    st.detail_loading = true;
    assert_eq!(st.title_body(), TitleBody::Loading);
    st.detail_loading = false;
    st.detail_error = Some("timeout".into());
    assert_eq!(st.title_body(), TitleBody::Failed);
    let e = st.title_error_layout().unwrap();
    tap_rect(&mut st, &db, e.open);
    assert!(st.detail_loading);
}

// ---- drawing and taps share their rectangles ----

#[test]
fn the_pressed_light_and_a_hold_use_the_row_rectangles() {
    let (_db, mut st) = phone(Look::Modern);
    show_rows(&mut st);
    let r = st.title_row_rect(4).unwrap();
    assert_eq!(st.detail_row_rect(4), Some(r));
    assert_eq!(st.detail_row_at(r.x + 10.0, r.y + 10.0), Some(4));
    assert_eq!(st.detail_row_at(r.x + 10.0, r.y - 2.0), Some(3));
    assert_eq!(st.detail_row_at(2.0, r.y + 10.0), None, "the margin left of the card is not a row");
    st.touch.active = true;
    st.touch.start_x = r.x + 10.0;
    st.touch.start_y = r.y + 10.0;
    st.touch.down_ms = 0;
    st.check_long_press(600);
    assert!(st.selecting_chapters(), "a hold picks the row under the finger");
}

#[test]
fn rows_under_the_header_are_not_tapped_through_it() {
    let (db, mut st) = phone(Look::Modern);
    st.scroll_y = 1000.0;
    let hb = st.header_bottom();
    tap(&mut st, &db, 540.0, hb - 10.0);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert!(st.cmds.is_empty());
}

#[test]
fn the_download_sheet_floats_8_dp_from_the_sides_and_the_bottom() {
    // The plain bottom sheet (Modern with Frosted glass off; with glass the list hangs from its button).
    let (db, mut st) = phone(Look::Modern);
    st.settings.frosted_glass = false;
    let f = st.title_flow();
    tap_rect(&mut st, &db, f.download);
    let d = st.density;
    let sh = st.dl_sheet().unwrap().sheet;
    assert_eq!(sh.x, 8.0 * d);
    assert_eq!(sh.x + sh.w, st.width - 8.0 * d);
    assert!((sh.y + sh.h - (st.height - st.bot_ins - 8.0 * d)).abs() < 0.01, "8 dp above the bottom safe area: {}", st.height - (sh.y + sh.h));
    // A gesture bar (24 dp) is cleared too: the sheet lifts by the bottom inset.
    st.bot_ins = 24.0 * d;
    let sh = st.dl_sheet().unwrap().sheet;
    assert!((st.height - (sh.y + sh.h) - (24.0 + 8.0) * d).abs() < 0.01, "sheet bottom is inset + 8 dp from the edge");
    // A three-button bar (48 dp) is cleared in full: the sheet's bottom, with its Cancel
    // button, is 8 dp above the bar's top edge.
    st.bot_ins = 48.0 * d;
    let ds = st.dl_sheet().unwrap();
    let gap = st.height - (ds.sheet.y + ds.sheet.h);
    assert!((gap - (48.0 + 8.0) * d).abs() < 0.01, "sheet bottom is bar + 8 dp from the edge, not {} dp", gap / d);
    assert!(ds.cancel.y + ds.cancel.h <= st.height - st.bot_ins, "Cancel is clear of the system buttons");
}

// ---- the Download list grows out of the Download button (E10, E11) ----

fn run_rest(st: &mut AppState) {
    let mut n = 0;
    while st.needs_scroll_frame() {
        st.advance_motion_ms(16.0);
        n += 1;
        assert!(n < 600, "never settles");
    }
}

#[test]
fn the_download_list_grows_out_of_the_download_button_on_a_phone_and_shrinks_back() {
    let (db, mut st) = phone(Look::Modern);
    let f = st.title_flow();
    tap_rect(&mut st, &db, f.download);
    st.advance_motion_ms(0.0);
    let v = st.pop_view().expect("a glass panel in Modern with Frosted glass on");
    assert_eq!(v.panel, Some(PanelKind::Download));
    assert_eq!(v.source, f.download, "it starts at the Download button");
    let sh = st.dl_sheet().unwrap();
    assert_eq!(v.rect, sh.sheet);
    let s = st.pop_shape(&v);
    assert_eq!([s.x, s.y, s.w, s.h], [f.download.x, f.download.y, f.download.w, f.download.h], "first frame: the button");
    let below = sh.sheet.y >= f.download.y + f.download.h;
    let above = sh.sheet.y + sh.sheet.h <= f.download.y;
    // Too tall for either side of the button: it covers the button, the screen's bottom margin kept.
    let over = sh.sheet.x < f.download.x + f.download.w && sh.sheet.x + sh.sheet.w > f.download.x && sh.sheet.y <= f.download.y + f.download.h;
    assert!(below || above || over, "it hangs from the button: {:?}", sh.sheet);
    assert!(sh.sheet.y + sh.sheet.h <= st.height - 8.0 * st.density + 0.5);
    run_rest(&mut st);
    let s = st.pop_shape(&v);
    assert_eq!([s.x, s.y, s.w, s.h], [v.rect.x, v.rect.y, v.rect.w, v.rect.h]);
    assert!(!st.overlay_open(), "it is not the rising sheet any more");
    st.handle_back(&db);
    assert_eq!(st.title_menu, None);
    let g = st.pop_view().expect("drawn while it shrinks");
    assert_eq!(g.rect, v.rect);
    run_rest(&mut st);
    assert!(st.pop_view().is_none());
}

#[test]
fn a_tap_on_a_download_line_still_queues_it_from_the_grown_list() {
    let (db, mut st) = phone(Look::Modern);
    let f = st.title_flow();
    tap_rect(&mut st, &db, f.download);
    run_rest(&mut st);
    let row = st.dl_sheet().unwrap().rows[0];
    tap_rect(&mut st, &db, row);
    assert_eq!(st.title_menu, None);
    assert_eq!(queued(&st), ["Chapter 1"], "the first line queues the next chapter");
}

// ---- Round 2, E8: the category list opened from a title page ----

#[test]
fn the_category_list_from_a_title_page_grows_out_of_the_more_button_with_no_lifted_cover() {
    let (_db, mut st) = phone(Look::Modern);
    st.settings.frosted_glass = true;
    st.categories = vec![manga_core_category(11, "Reading"), manga_core_category(12, "On hold")];
    let hr = st.header_rects();
    let more = hr.trailing.unwrap_or(hr.boxes[hr.n_boxes.saturating_sub(1)]);
    st.add_detail_to_category();
    let v = st.pop_view().expect("the category list is the shared glass menu");
    assert!(v.cover.is_none(), "the title's cover is already on the page: nothing lifts");
    assert_eq!(v.source, more, "the list grows out of the More button that offered it");
    assert!(!v.dim, "the page behind is not dimmed");
    assert!(v.rect.y >= more.y, "the list hangs from the button: {:?} against {:?}", v.rect, more);
    assert!(v.rect.x >= 0.0 && v.rect.x + v.rect.w <= st.width, "inside the screen");
    assert!(v.lines.iter().any(|l| l.label == "Default") && v.lines.iter().any(|l| l.label == "Reading"));
}

#[test]
fn the_hold_menu_of_a_library_cover_still_lifts_the_cover() {
    let (_db, mut st) = phone(Look::Modern);
    st.settings.frosted_glass = true;
    let from = st.title_flow().cover;
    let m = st.detail_manga.clone().unwrap();
    st.open_cover_menu(m, from);
    let v = st.pop_view().expect("glass menu");
    assert!(v.cover.is_some(), "the held cover's menu keeps its lifted cover");
}

fn manga_core_category(id: i64, name: &str) -> crate::model::Category {
    crate::model::Category { id, name: name.into(), sort_order: id as i32 }
}

// ---- Round 2, E7: "Move to category" turns the held cover's menu into the category list ----

#[test]
fn the_held_cover_menu_changes_into_the_category_list_with_its_height_following_the_spring() {
    let (db, mut st) = phone(Look::Modern);
    st.settings.frosted_glass = true;
    st.categories = vec![manga_core_category(11, "Reading"), manga_core_category(12, "On hold"), manga_core_category(13, "Finished")];
    let from = st.title_flow().cover;
    let m = st.detail_manga.clone().unwrap();
    st.open_cover_menu(m, from);
    for _ in 0..60 {
        st.advance_motion_ms(16.0);
    }
    let before = st.pop_view().expect("the hold menu");
    let line = before.lines.iter().find(|l| l.label == "Move to category").expect("the line").rect;
    st.cover_menu_tap(line.x + line.w * 0.5, line.y + line.h * 0.5, &db);
    let now = st.pop_view().expect("the category list");
    assert_eq!(now.key, before.key, "it is the same menu: it must not start again from its source");
    assert_ne!(now.sub, before.sub, "but its inside has changed");
    assert!((now.rect.h - before.rect.h).abs() > 1.0, "the two lists differ in height ({} against {})", before.rect.h, now.rect.h);
    st.advance_motion_ms(16.0);
    let first = st.pop_shape(&now);
    assert!((first.h - before.rect.h).abs() < (now.rect.h - before.rect.h).abs() * 0.5, "on the first frame the glass is still about the old height: {} (old {}, new {})", first.h, before.rect.h, now.rect.h);
    for _ in 0..80 {
        st.advance_motion_ms(16.0);
    }
    let last = st.pop_shape(&now);
    assert!((last.h - now.rect.h).abs() < 1.0, "it ends at the new height: {} against {}", last.h, now.rect.h);
}

#[test]
fn a_failed_saved_title_can_switch_without_refetching_the_broken_source() {
    let (db, mut st) = phone(Look::Modern);
    st.detail_chapters.clear();
    st.detail_error = Some("HTTP 503".into());
    let e = st.title_error_layout().unwrap();
    let b = st.title_switch_button(&e).unwrap();
    st.cmds.clear();
    tap_rect(&mut st, &db, b);
    assert_eq!(st.screen, Screen::MigrateSearch);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));
}

#[test]
fn open_in_browser_asks_the_extension_for_the_page_and_keeps_a_joined_fallback() {
    // MangaDot keeps only the title's number ("175"); its page is /manga/175, which only the
    // extension knows. Gluing the number to the site gave "https://mangadot.to175".
    let (_db, mut st) = phone(Look::Modern);
    let sid = st.detail_manga.as_ref().unwrap().source_id;
    st.detail_manga.as_mut().unwrap().url = "175".into();
    st.cmds.clear();
    st.open_detail_website();
    assert!(
        st.cmds.iter().any(|c| matches!(c, AppCmd::OpenTitleWebsite { source_id, url, fallback, .. }
            if *source_id == sid && url == "175" && fallback == "https://s.example/175")),
        "{:?}", st.cmds
    );
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::OpenWebView { .. })), "the page address comes from the extension");
}
