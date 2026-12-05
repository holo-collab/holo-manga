//! The reader's bars on a computer: moving the mouse shows them, they hide after it rests.

use super::*;

fn reader(desktop: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = desktop;
    st.settings.look = Look::Modern;
    st.settings.reader_hint_seen = true;
    st.width = 1200.0;
    st.height = 800.0;
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "Frieren".into(), ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/c1".into(), name: "Chapter 1".into(), chapter_number: 1.0, ..Default::default() }], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.open_reader(m, chs, 0);
    let list = (0..20).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c1", list, None, 0, &db);
    st.cmds.clear();
    (db, st)
}

fn shown(st: &AppState) -> bool {
    st.reader.as_ref().unwrap().hud_visible
}

#[test]
fn the_bars_start_hidden_and_a_mouse_move_shows_them() {
    let (_db, mut st) = reader(true);
    assert!(!shown(&st));
    assert!(st.reader_pointer_moved(600.0, 400.0, 1000), "the bars appeared");
    assert!(shown(&st));
    assert!(!st.reader_pointer_moved(610.0, 405.0, 1100), "already showing: nothing new to draw");
}

#[test]
fn they_hide_two_and_a_half_seconds_after_the_mouse_stops() {
    let (_db, mut st) = reader(true);
    st.reader_pointer_moved(600.0, 400.0, 1000);
    assert_eq!(st.reader_hud_wake(), Some(3500));
    // A later move pushes the time out.
    st.reader_pointer_moved(620.0, 400.0, 2000);
    assert_eq!(st.reader_hud_wake(), Some(4500));
    assert!(!st.reader_hud_tick(4499));
    assert!(shown(&st));
    assert!(st.reader_hud_tick(4500));
    assert!(!shown(&st));
    assert_eq!(st.reader_hud_wake(), None, "nothing left to wake for");
    assert!(!st.reader_hud_tick(9999));
}

#[test]
fn they_stay_while_the_mouse_rests_on_a_bar() {
    let (_db, mut st) = reader(true);
    let bar = st.reader_top_bar();
    st.reader_pointer_moved(bar.x + 10.0, bar.y + 10.0, 1000);
    assert!(shown(&st));
    assert_eq!(st.reader_hud_wake(), None, "no hide is waiting");
    assert!(!st.reader_hud_tick(60_000));
    assert!(shown(&st));
    // Moving off the bar starts the wait.
    st.reader_pointer_moved(600.0, 400.0, 61_000);
    assert_eq!(st.reader_hud_wake(), Some(63_500));
    let bottom = st.reader_bottom_bar();
    st.reader_pointer_moved(bottom.x + 5.0, bottom.y + 5.0, 62_000);
    assert_eq!(st.reader_hud_wake(), None);
}

#[test]
fn they_stay_while_a_sheet_is_open() {
    let (_db, mut st) = reader(true);
    st.reader_pointer_moved(600.0, 400.0, 1000);
    st.reader_sheet_open = true;
    assert_eq!(st.reader_hud_wake(), None);
    assert!(!st.reader_hud_tick(60_000));
    assert!(shown(&st));
    // A move with the sheet open keeps them for good.
    st.reader_pointer_moved(600.0, 400.0, 61_000);
    assert_eq!(st.reader_hud_wake(), None);
}

#[test]
fn a_click_in_the_middle_still_toggles_them_and_they_then_stay() {
    let (db, mut st) = reader(true);
    st.reader_pointer_moved(600.0, 400.0, 1000);
    assert!(st.reader_hud_wake().is_some());
    // The click that hides them.
    st.on_touch(0, 600.0, 400.0, 2000, &db);
    st.on_touch(2, 600.0, 400.0, 2030, &db);
    st.tick_taps(3000);
    assert!(!shown(&st));
    assert_eq!(st.reader_hud_wake(), None);
    // The click that shows them again: they stay until the next click.
    st.on_touch(0, 600.0, 400.0, 4000, &db);
    st.on_touch(2, 600.0, 400.0, 4030, &db);
    st.tick_taps(5000);
    assert!(shown(&st));
    assert_eq!(st.reader_hud_wake(), None);
}

#[test]
fn keys_and_a_phone_do_not_show_them() {
    let (db, mut st) = reader(true);
    st.reader_key(ReaderKey::Right, 1000, &db);
    assert!(!shown(&st), "a page turned by key shows no bars");
    let (_db, mut phone) = reader(false);
    assert!(!phone.reader_pointer_moved(600.0, 400.0, 1000));
    assert!(!shown(&phone));
}

#[test]
fn leaving_the_reader_leaves_nothing_to_wake_for() {
    let (db, mut st) = reader(true);
    st.reader_pointer_moved(600.0, 400.0, 1000);
    st.handle_back(&db);
    assert_eq!(st.reader_hud_wake(), None);
}
