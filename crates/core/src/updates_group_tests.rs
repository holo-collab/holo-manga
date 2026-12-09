//! Updates: new chapters of one series on one day make one card, with how many and which,
//! a Read button for the oldest unread one, and a button to download them all.

use super::*;

const NOW: i64 = 1_796_328_000_000;

/// Updates today: chapters 5-7 of "Clover" (newest first), then chapter 2 of "Other".
fn updates() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.clock_ms = NOW as u64;
    st.settings.reader_hint_seen = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    let mut entries = Vec::new();
    for (title, nums) in [("Clover", vec![7, 6, 5]), ("Other", vec![2])] {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/{title}"), title: title.into(), in_library: true, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = nums
            .iter()
            .map(|n| ChapterItem { url: format!("/{title}/{n}"), name: format!("Ch {n}"), chapter_number: *n as f32, ..Default::default() })
            .collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        for c in db.list_chapters(m.id).unwrap() {
            entries.push(UpdateEntry {
                manga_id: m.id,
                source_id: 5,
                manga_url: m.url.clone(),
                manga_title: m.title.clone(),
                chapter_id: c.id,
                chapter_url: c.url.clone(),
                chapter_name: c.name.clone(),
                date_fetch_ms: NOW - 60_000,
                ..Default::default()
            });
        }
    }
    st.updates = entries;
    st.screen = Screen::Main(MainTab::Updates);
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect, now: u64) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

#[test]
fn one_card_per_series_per_day() {
    let (_db, st) = updates();
    let rows: Vec<UpdatesRow> = st.updates_layout(0.0).into_iter().map(|(_, _, r)| r).collect();
    assert_eq!(rows, [UpdatesRow::Note, UpdatesRow::Header("Today".into()), UpdatesRow::Item(0), UpdatesRow::Item(3)]);
    assert_eq!(st.updates_group(0), [0, 1, 2]);
    assert_eq!(st.updates_summary(0), "3 new chapters · Ch 5 to Ch 7");
    assert_eq!(st.updates_summary(3), "Ch 2 · New");
}

#[test]
fn read_opens_the_oldest_new_chapter() {
    let (db, mut st) = updates();
    let (b, _) = st.updates_buttons(0).into_iter().find(|(_, k)| *k == UpdButton::Read).unwrap();
    tap(&mut st, &db, b, 1000);
    assert_eq!(st.screen, Screen::Reader);
    assert_eq!(st.reader.as_ref().unwrap().chapter().unwrap().name, "Ch 5");
}

#[test]
fn download_gets_them_all() {
    let (db, mut st) = updates();
    let (b, _) = st.updates_buttons(0).into_iter().find(|(_, k)| *k == UpdButton::Download).unwrap();
    tap(&mut st, &db, b, 1000);
    let urls: Vec<String> = st
        .cmds
        .iter()
        .filter_map(|c| if let AppCmd::DownloadChapter { chapter_url, .. } = c { Some(chapter_url.clone()) } else { None })
        .collect();
    assert_eq!(urls, ["/Clover/5", "/Clover/6", "/Clover/7"]);
    assert_eq!(st.download_jobs.len(), 3, "listed on the Downloads page");
    assert_eq!(st.toast_msg, "Downloading 3 chapters of Clover");
}

#[test]
fn the_rest_of_the_card_opens_the_title() {
    let (db, mut st) = updates();
    let p = st.updates_row_parts(0).expect("a row");
    let r = Rect::new(p.text_x + 30.0, p.row.y + p.row.h * 0.3, 1.0, 1.0);
    tap(&mut st, &db, r, 1000);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().title, "Clover");
}

#[test]
fn chapters_with_no_fetch_time_are_not_updates() {
    // A restored backup can bring chapters with no fetch time: they showed under "Jan 1, 1970".
    let db = MangaDb::open_in_memory().unwrap();
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/a".into(), title: "A".into(), in_library: true, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/a/1".into(), name: "Ch 1".into(), ..Default::default() }], 0).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/a/2".into(), name: "Ch 2".into(), ..Default::default() }], NOW).unwrap();
    let names: Vec<String> = db.list_updates(120, 0).unwrap().into_iter().map(|u| u.chapter_name).collect();
    assert_eq!(names, ["Ch 2"]);
}

#[test]
fn the_range_drops_chapter_titles() {
    let (_db, mut st) = updates();
    st.updates[0].chapter_name = "Vol.1 Ch.7 - Exposed".into();
    st.updates[2].chapter_name = "Vol.1 Ch.5 - The Top-Tier Gyaru".into();
    assert_eq!(st.updates_summary(0), "3 new chapters · Vol.1 Ch.5 to Vol.1 Ch.7");
}

#[test]
fn card_buttons_light_up_under_the_pointer() {
    let (_db, st) = updates();
    let spots: Vec<Rect> = st.hover_spots().into_iter().map(|s| s.rect).collect();
    for (b, _) in st.updates_buttons(0) {
        assert!(spots.contains(&b), "{b:?} has no hover spot");
    }
}

#[test]
fn a_card_counts_only_what_is_still_unread_and_greys_when_all_are_read() {
    let (_db, mut st) = updates();
    // Ch 5 (the oldest of the card) is read, as the reader does it.
    let ch5 = st.updates[2].chapter_id;
    st.mark_update_rows_read(ch5);
    assert_eq!(st.updates_summary(0), "2 new chapters · Ch 6 to Ch 7");
    assert!(!st.updates_row_read(0), "two are still new: the name stays");
    // One left: the card reads like a plain row of that chapter.
    let ch6 = st.updates[1].chapter_id;
    st.mark_update_rows_read(ch6);
    assert_eq!(st.updates_summary(0), "Ch 7 · New");
    assert!(!st.updates_row_read(0));
    // All read: no "new" any more, the name is greyed, the range stays.
    let ch7 = st.updates[0].chapter_id;
    st.mark_update_rows_read(ch7);
    assert_eq!(st.updates_summary(0), "3 chapters · Ch 5 to Ch 7");
    assert!(st.updates_row_read(0));
}
