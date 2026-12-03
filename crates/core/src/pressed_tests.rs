//! On a phone, whatever is under the finger lights up until it lifts or starts scrolling.

use super::*;

fn title_page() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.select_tip_seen = true;
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> =
        (1..=6).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.open_manga_detail(m, &db);
    (db, st)
}

#[test]
fn a_chapter_row_lights_up_under_the_finger_until_it_lifts() {
    let (db, mut st) = title_page();
    let row = st.detail_row_rect(1).unwrap();
    let (x, y) = (row.x + 100.0, row.y + row.h * 0.5);
    st.on_touch(0, x, y, 1000, &db);
    assert_eq!(st.pressed, Some(row));
    st.on_touch(2, x, y, 1060, &db);
    assert_eq!(st.pressed, None);
}

#[test]
fn scrolling_takes_the_light_off() {
    let (db, mut st) = title_page();
    let row = st.detail_row_rect(1).unwrap();
    let (x, y) = (row.x + 100.0, row.y + row.h * 0.5);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(1, x, y - 80.0, 1030, &db);
    assert_eq!(st.pressed, None);
}

#[test]
fn buttons_light_up_too() {
    let (db, mut st) = title_page();
    let (b, _) = st.title_action_buttons()[2];
    st.on_touch(0, b.x + 10.0, b.y + 10.0, 1000, &db);
    assert!(st.pressed.is_some_and(|p| p.contains(b.x + 10.0, b.y + 10.0)));
}

#[test]
fn a_computer_uses_its_hover_light_instead() {
    let (db, mut st) = title_page();
    st.desktop = true;
    let row = st.detail_row_rect(1).unwrap();
    st.on_touch(0, row.x + 100.0, row.y + 10.0, 1000, &db);
    assert_eq!(st.pressed, None);
}
