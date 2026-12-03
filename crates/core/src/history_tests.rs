//! History by day: "Today", "Yesterday", then dates; the time each chapter was read; and an
//! X that removes one entry (with Undo) without touching the library, progress or downloads.

use super::*;

const DAY: i64 = 86_400_000;
/// 2026-12-03 20:00 UTC.
const NOW: i64 = 1_796_328_000_000;

/// History for three chapters of one series: read now, 2 hours ago, and yesterday.
fn history() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.clock_ms = NOW as u64;
    st.tz_offset_ms = 0;
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "Clover".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> =
        (1..=3).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    let list = db.list_chapters(m.id).unwrap();
    let id = |name: &str| list.iter().find(|c| c.name == name).unwrap().id;
    db.update_chapter_progress(id("Ch 3"), m.id, 4, 20, false, NOW - 60_000, true).unwrap();
    db.update_chapter_progress(id("Ch 2"), m.id, 19, 20, true, NOW - 2 * 3_600_000, true).unwrap();
    db.update_chapter_progress(id("Ch 1"), m.id, 19, 20, true, NOW - DAY, true).unwrap();
    st.history = db.list_history(120, 0).unwrap();
    st.screen = Screen::Main(MainTab::History);
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect, now: u64) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

#[test]
fn entries_sit_under_their_day_with_the_time_read() {
    let (_db, st) = history();
    let rows: Vec<String> = st
        .history_layout()
        .into_iter()
        .map(|(_, _, r)| match r {
            HistoryRow::Header(h) => h,
            HistoryRow::Item(i) => st.history[i].chapter_name.clone(),
        })
        .collect();
    assert_eq!(rows, ["Today", "Ch 3", "Ch 2", "Yesterday", "Ch 1"]);
    assert_eq!(st.history_time(0), "19:59");
    assert_eq!(st.history_time(1), "18:00");
}

#[test]
fn the_cross_removes_one_entry_and_nothing_else() {
    let (db, mut st) = history();
    let x = st.history_remove_rect(1).expect("a cross on the row");
    tap(&mut st, &db, x, 1000);
    let names: Vec<&str> = st.history.iter().map(|h| h.chapter_name.as_str()).collect();
    assert_eq!(names, ["Ch 3", "Ch 1"]);
    assert_eq!(db.count_history(Some(0)).unwrap(), 2);
    assert_eq!(st.screen, Screen::Main(MainTab::History), "did not open the chapter");
    assert_eq!(st.toast_msg, "Removed Ch 2 from history");
    assert_eq!(st.toast_action(), Some(ToastAction::UndoHistory));
    let ch = db.list_chapters(st.history[0].manga_id).unwrap().into_iter().find(|c| c.name == "Ch 2").unwrap();
    assert!(ch.read, "progress kept");
}

#[test]
fn undo_puts_it_back_where_it_was() {
    let (db, mut st) = history();
    let x = st.history_remove_rect(1).unwrap();
    tap(&mut st, &db, x, 1000);
    let (_, undo) = st.toast_action_rects().unwrap();
    tap(&mut st, &db, undo, 2000);
    let names: Vec<&str> = st.history.iter().map(|h| h.chapter_name.as_str()).collect();
    assert_eq!(names, ["Ch 3", "Ch 2", "Ch 1"]);
    assert_eq!(st.history[1].last_read_ms, NOW - 2 * 3_600_000);
}

#[test]
fn a_row_still_carries_on_reading() {
    let (db, mut st) = history();
    let (y, h, _) = st.history_layout().into_iter().find(|(_, _, r)| *r == HistoryRow::Item(0)).unwrap();
    let r = Rect::new(st.width * 0.5, y, 10.0, h);
    tap(&mut st, &db, r, 1000);
    assert_eq!(st.screen, Screen::Reader);
    assert_eq!(st.reader.as_ref().unwrap().chapter().unwrap().name, "Ch 3");
}

#[test]
fn the_message_button_says_what_it_does() {
    assert_eq!(ToastAction::UndoHistory.label(), "Undo");
    assert_eq!(ToastAction::TranslateSettings.label(), "Settings");
}

#[test]
fn a_message_with_a_button_stays_long_enough_to_press_it() {
    let (db, mut st) = history();
    let x = st.history_remove_rect(1).unwrap();
    tap(&mut st, &db, x, 1000);
    let left = st.toast_until.unwrap().saturating_duration_since(std::time::Instant::now());
    assert!(left.as_secs_f32() > 7.5, "only {left:?}");
}
