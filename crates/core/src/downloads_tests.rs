//! The Downloads page (More > Downloads): what is downloading, what didn't finish and why,
//! and what finished, with Cancel, Retry and Dismiss.

use super::*;

/// A title page with three chapters and its site installed; nothing downloading yet.
fn title() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.select_tip_seen = true;
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "Clover".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> =
        (1..=3).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.open_manga_detail(m, &db);
    st.cmds.clear();
    (db, st)
}

fn id(st: &AppState, name: &str) -> i64 {
    st.detail_chapters.iter().find(|c| c.name == name).unwrap().id
}

fn rows(st: &AppState) -> Vec<String> {
    st.downloads_layout()
        .into_iter()
        .map(|(_, _, r)| match r {
            DlRow::Note => "note".to_string(),
            DlRow::Header(h) => h.to_string(),
            DlRow::Job(i) => format!("{} · {}", st.download_jobs[i].chapter.name, st.download_job_status(i)),
        })
        .collect()
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect, now: u64) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

fn button(st: &AppState, i: usize, which: DlButton) -> Rect {
    st.download_job_buttons(i).into_iter().find(|(_, b)| *b == which).map(|(r, _)| r).expect("button shown")
}

#[test]
fn what_is_downloading_and_how_far() {
    let (db, mut st) = title();
    st.queue_batch_download_unread(2);
    st.on_chapter_download_progress(id(&st, "Ch 1"), 3, 10);
    st.open_downloads();
    assert_eq!(st.screen, Screen::Downloads);
    assert_eq!(rows(&st), ["note", "Now", "Ch 1 · 3 of 10 pages", "Waiting", "Ch 2 · Waiting"]);
    let _ = db;
}

#[test]
fn a_failed_download_stays_with_its_reason_until_retried_or_dismissed() {
    let (db, mut st) = title();
    st.queue_batch_download_unread(2);
    st.on_chapter_download_done(id(&st, "Ch 1"), String::new(), Some("HTTP 503".into()), &db);
    st.on_chapter_download_done(id(&st, "Ch 2"), "/dl/c2".into(), None, &db);
    st.open_downloads();
    assert_eq!(rows(&st), ["note", "Didn't finish", "Ch 1 · HTTP 503"], "a finished download is no longer queued");
    st.cmds.clear();
    let retry = button(&st, 0, DlButton::Retry);
    tap(&mut st, &db, retry, 1000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadChapter { chapter_url, .. } if chapter_url == "/c1")));
    assert_eq!(rows(&st)[1..3], ["Waiting".to_string(), "Ch 1 · Waiting".to_string()]);
    st.on_chapter_download_done(id(&st, "Ch 1"), String::new(), Some("HTTP 503".into()), &db);
    // The shared page has Retry on the row and "Clear unfinished" in the header, not a cross per row.
    let (clear, _) = st.downloads_header_actions().expect("Clear unfinished");
    tap(&mut st, &db, clear, 2000);
    assert!(rows(&st).is_empty());
}

#[test]
fn cancel_stops_a_running_download() {
    let (db, mut st) = title();
    st.queue_batch_download_unread(1);
    st.open_downloads();
    st.cmds.clear();
    let cancel = button(&st, 0, DlButton::Cancel);
    tap(&mut st, &db, cancel, 1000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CancelDownload { .. })));
    assert!(rows(&st).is_empty());
    assert!(st.downloading_chapters.is_empty());
}

#[test]
fn a_row_opens_its_title() {
    let (db, mut st) = title();
    st.queue_batch_download_unread(1);
    st.screen = Screen::Main(MainTab::More);
    st.detail_manga = None;
    st.open_downloads();
    let (y, h, _) = st.downloads_layout().into_iter().find(|(_, _, r)| *r == DlRow::Job(0)).unwrap();
    let r = Rect::new(40.0, y, 200.0, h);
    tap(&mut st, &db, r, 1000);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().title, "Clover");
}

#[test]
fn more_says_what_is_going_on() {
    let (db, mut st) = title();
    assert_eq!(st.downloads_summary(), "Nothing downloading");
    st.queue_batch_download_unread(2);
    st.on_chapter_download_progress(id(&st, "Ch 2"), 1, 10);
    assert_eq!(st.downloads_summary(), "1 downloading · 1 waiting");
    st.on_chapter_download_done(id(&st, "Ch 1"), String::new(), Some("HTTP 503".into()), &db);
    assert_eq!(st.downloads_summary(), "1 downloading · 1 didn't finish");
}
