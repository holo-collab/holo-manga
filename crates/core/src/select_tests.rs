//! Picking several chapters on a title page (hold on a phone, right-click on a computer)
//! and acting on them together.

use super::*;

/// A title page with six chapters, newest first (Ch 6 at the top, Ch 1 at the bottom).
fn six_chapters(desktop: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.desktop = desktop;
    st.width = 1080.0;
    st.height = 2400.0;
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=6)
        .rev()
        .map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() })
        .collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.detail_manga = Some(m.clone());
    st.detail_chapters = db.list_chapters(m.id).unwrap();
    st.push_screen(Screen::MangaDetail);
    st.cmds.clear();
    (db, st)
}

fn row_center(st: &AppState, row: usize) -> (f32, f32) {
    let r = st.detail_row_rect(row).expect("row on screen");
    (r.x + r.w * 0.4, r.y + r.h * 0.5)
}

fn selected_names(st: &AppState) -> Vec<String> {
    let mut v: Vec<String> = st.detail_chapters.iter().filter(|c| st.chapter_is_selected(c.id)).map(|c| c.name.clone()).collect();
    v.sort();
    v
}

fn tap_row(st: &mut AppState, db: &MangaDb, row: usize, now: u64) {
    let at = row_center(st, row);
    tap(st, db, at, now);
}

fn tap(st: &mut AppState, db: &MangaDb, (x, y): (f32, f32), now: u64) {
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 40, db);
}

#[test]
fn rows_are_found_where_they_are_drawn() {
    let (_db, st) = six_chapters(false);
    for row in 0..6 {
        let (x, y) = row_center(&st, row);
        assert_eq!(st.detail_row_at(x, y), Some(row));
    }
}

#[test]
fn holding_a_chapter_selects_it_with_a_buzz_and_letting_go_opens_nothing() {
    let (db, mut st) = six_chapters(false);
    let (x, y) = row_center(&st, 1);
    st.on_touch(0, x, y, 1_000, &db);
    assert!(st.long_press_pending(), "the phone keeps checking while the finger rests");
    st.tick_taps(1_300);
    assert!(!st.selecting_chapters(), "not yet: 300 ms is a tap");
    st.tick_taps(1_550);
    assert_eq!(selected_names(&st), ["Ch 5"]);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::Haptic)));
    st.on_touch(2, x, y, 1_700, &db);
    assert_eq!(st.screen, Screen::MangaDetail, "letting go doesn't open the chapter");
    assert!(st.reader.is_none());
}

#[test]
fn a_finger_that_moves_is_scrolling_not_holding() {
    let (db, mut st) = six_chapters(false);
    let (x, y) = row_center(&st, 1);
    st.on_touch(0, x, y, 1_000, &db);
    st.on_touch(1, x, y - 80.0, 1_100, &db);
    st.tick_taps(1_700);
    assert!(!st.selecting_chapters());
}

#[test]
fn while_selecting_a_tap_ticks_or_unticks_and_the_last_untick_leaves() {
    let (db, mut st) = six_chapters(false);
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    tap_row(&mut st, &db, 2, 5_000);
    assert_eq!(selected_names(&st), ["Ch 4", "Ch 6"]);
    assert!(st.reader.is_none(), "a tap while selecting never opens the reader");
    tap_row(&mut st, &db, 0, 6_000);
    tap_row(&mut st, &db, 2, 7_000);
    assert!(!st.selecting_chapters());
}

#[test]
fn right_click_selects_on_a_computer_and_shift_click_picks_a_range() {
    let (db, mut st) = six_chapters(true);
    let (x, y) = row_center(&st, 1);
    assert!(st.on_secondary_click(x + st.side_frame(), y, &db));
    assert_eq!(selected_names(&st), ["Ch 5"]);
    st.shift_down = true;
    tap_row(&mut st, &db, 4, 5_000);
    assert_eq!(selected_names(&st), ["Ch 2", "Ch 3", "Ch 4", "Ch 5"]);
}

#[test]
fn back_leaves_selecting_but_stays_on_the_page() {
    let (db, mut st) = six_chapters(false);
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    st.handle_back(&db);
    assert!(!st.selecting_chapters());
    assert_eq!(st.screen, Screen::MangaDetail);
}

#[test]
fn select_all_takes_every_chapter_shown() {
    let (_db, mut st) = six_chapters(false);
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    st.select_all_chapters();
    assert_eq!(selected_names(&st).len(), 6);
}

#[test]
fn the_start_button_hides_while_selecting() {
    let (_db, mut st) = six_chapters(false);
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    assert!(st.detail_fab_rect().is_none());
}

fn bar_tap(st: &mut AppState, db: &MangaDb, what: SelAction, now: u64) {
    let (rect, _) = st.selection_bar().into_iter().find(|(_, a)| *a == what).unwrap_or_else(|| panic!("{what:?} on the bar"));
    tap(st, db, (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5), now);
}

#[test]
fn mark_read_and_unread_change_the_chapters_and_say_how_many() {
    let (db, mut st) = six_chapters(false);
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    tap_row(&mut st, &db, 1, 5_000);
    bar_tap(&mut st, &db, SelAction::MarkRead, 6_000);
    let read: Vec<String> = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap().into_iter().filter(|c| c.read).map(|c| c.name).collect();
    assert_eq!(read.len(), 2, "{read:?}");
    assert!(st.toast_msg.contains("2 chapters"), "{}", st.toast_msg);
    assert!(!st.selecting_chapters(), "done: back to the normal list");
    assert!(st.detail_chapters.iter().filter(|c| c.read).count() == 2, "the list on screen updates too");

    // Unread also forgets the page reached.
    let id = st.detail_chapters[0].id;
    let mid = st.detail_manga.as_ref().unwrap().id;
    db.update_chapter_progress(id, mid, 7, 20, false, 1, false).unwrap();
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    bar_tap(&mut st, &db, SelAction::MarkUnread, 7_000);
    let c = db.list_chapters(mid).unwrap().into_iter().find(|c| c.id == id).unwrap();
    assert!(!c.read);
    assert_eq!(c.last_page_read, 0);
}

#[test]
fn earlier_chapters_read_marks_everything_before_the_one_picked() {
    let (db, mut st) = six_chapters(false);
    st.select_chapter_at(row_center(&st, 2).0, row_center(&st, 2).1); // Ch 4
    bar_tap(&mut st, &db, SelAction::EarlierRead, 5_000);
    let mut read: Vec<String> = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap().into_iter().filter(|c| c.read).map(|c| c.name).collect();
    read.sort();
    assert_eq!(read, ["Ch 1", "Ch 2", "Ch 3"]);
    assert!(st.toast_msg.contains("3 chapters"), "{}", st.toast_msg);
}

#[test]
fn earlier_read_is_offered_only_for_one_chapter() {
    let (db, mut st) = six_chapters(false);
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    assert!(st.selection_bar().iter().any(|(_, a)| *a == SelAction::EarlierRead));
    tap_row(&mut st, &db, 1, 5_000);
    assert!(!st.selection_bar().iter().any(|(_, a)| *a == SelAction::EarlierRead));
}

#[test]
fn download_queues_the_ones_not_downloaded_yet() {
    let (db, mut st) = six_chapters(false);
    let done = st.detail_chapters[1].id;
    db.set_chapter_downloaded(done, "/tmp/x").unwrap();
    st.detail_chapters = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap();
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    tap_row(&mut st, &db, 1, 5_000);
    tap_row(&mut st, &db, 2, 5_500);
    st.cmds.clear();
    bar_tap(&mut st, &db, SelAction::Download, 6_000);
    let queued = st.cmds.iter().filter(|c| matches!(c, AppCmd::DownloadChapter { .. })).count();
    assert_eq!(queued, 2, "the downloaded one is skipped");
}

#[test]
fn delete_downloads_is_dim_until_something_picked_is_downloaded_and_asks_first() {
    let (db, mut st) = six_chapters(false);
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    assert!(st.selection_bar().iter().any(|(_, a)| *a == SelAction::DeleteDownloads), "a phone always shows the four");
    assert!(!st.selection_enabled(SelAction::DeleteDownloads), "but it does nothing for chapters that are not downloaded");
    st.clear_chapter_selection();

    let dir = std::env::temp_dir().join(format!("holo-sel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let id = st.detail_chapters[0].id;
    db.set_chapter_downloaded(id, &dir.display().to_string()).unwrap();
    st.detail_chapters = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap();
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    bar_tap(&mut st, &db, SelAction::DeleteDownloads, 5_000);
    let d = st.history_dialog.clone().expect("asks first, in the shared question");
    assert!(d.title.starts_with("Delete") && d.title.ends_with('?'), "{}", d.title);
    assert!(st.selecting_chapters());
    super::fix_tests::answer_question(&mut st, &db, false);
    assert!(st.selecting_chapters(), "Cancel keeps the picking");
    assert!(!db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap().iter().find(|c| c.id == id).unwrap().downloaded_path.is_empty());
    bar_tap(&mut st, &db, SelAction::DeleteDownloads, 5_500);
    super::fix_tests::answer_question(&mut st, &db, true);
    let c = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap().into_iter().find(|c| c.id == id).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(c.downloaded_path.is_empty());
    assert!(!st.selecting_chapters());
}

#[test]
fn the_header_close_and_select_all_work() {
    let (db, mut st) = six_chapters(false);
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    let (close, all) = st.selection_header_rects();
    tap(&mut st, &db, (all.x + all.w * 0.5, all.y + all.h * 0.5), 5_000);
    assert_eq!(selected_names(&st).len(), 6);
    tap(&mut st, &db, (close.x + close.w * 0.5, close.y + close.h * 0.5), 6_000);
    assert!(!st.selecting_chapters());
    assert_eq!(st.screen, Screen::MangaDetail);
}

#[test]
fn leaving_the_page_forgets_the_selection() {
    let (db, mut st) = six_chapters(false);
    st.select_chapter_at(row_center(&st, 0).0, row_center(&st, 0).1);
    st.handle_back(&db);
    st.handle_back(&db);
    assert!(!st.selecting_chapters());
    assert!(st.chapter_selection.is_none());
}

#[test]
fn a_normal_tap_on_the_same_spot_opens_that_chapter() {
    let (db, mut st) = six_chapters(false);
    st.settings.reader_hint_seen = true;
    tap_row(&mut st, &db, 2, 5_000);
    let r = st.reader.as_ref().expect("reader open");
    assert_eq!(r.chapter().map(|c| c.name.as_str()), Some("Ch 4"));
}

#[test]
fn the_tip_about_selecting_shows_once_on_a_title_page_with_chapters() {
    let (db, mut st) = six_chapters(false);
    st.handle_back(&db);
    let m = st.library.first().cloned().unwrap_or_else(|| db.get_manga_by_source_url(5, "/m").unwrap().unwrap());
    st.open_manga_detail(m.clone(), &db);
    assert_eq!(st.toast_msg, "Tip: hold a chapter to select several");
    assert!(db.load_settings().select_tip_seen, "remembered for next time");
    st.toast_msg.clear();
    st.handle_back(&db);
    st.open_manga_detail(m, &db);
    assert!(st.toast_msg.is_empty(), "only once: {}", st.toast_msg);
}

#[test]
fn on_a_computer_the_tip_says_right_click() {
    let (db, mut st) = six_chapters(true);
    st.handle_back(&db);
    let m = db.get_manga_by_source_url(5, "/m").unwrap().unwrap();
    st.open_manga_detail(m, &db);
    assert_eq!(st.toast_msg, "Tip: right-click a chapter to select several");
}

#[test]
fn no_tip_on_a_title_with_one_chapter_or_none() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/x".into(), title: "X".into(), ..Default::default() }).unwrap();
    st.open_manga_detail(m, &db);
    assert!(st.toast_msg.is_empty(), "{}", st.toast_msg);
    assert!(!db.load_settings().select_tip_seen);
}

#[test]
fn on_a_computer_the_selection_buttons_light_up_under_the_pointer() {
    let (db, mut st) = six_chapters(true);
    st.on_secondary_click(row_center(&st, 0).0, row_center(&st, 0).1, &db);
    let (close, _) = st.selection_header_rects();
    let spot = st.hover_spot_at(close.x + 5.0, close.y + 5.0).expect("cross");
    assert_eq!(spot.tip, "Stop selecting (Esc)");
    let (bar0, _) = st.selection_bar()[0];
    assert!(st.hover_spot_at(bar0.x + bar0.w * 0.5, bar0.y + bar0.h * 0.5).is_some());
}
