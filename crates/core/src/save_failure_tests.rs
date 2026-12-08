//! A save that fails is said so: a title checked whose chapters could not be saved is a failed
//! title, a typed score that could not be saved is not shown as saved, and a tracker change
//! that could not be queued is reported to the caller.

use super::*;
use crate::model::TrackLink;
use holo_track::store::{self, Field, Wish};
use holo_track::trackers::ANILIST;
use holo_track::Media;

fn chapters(n: usize) -> Vec<ChapterItem> {
    (0..n).map(|c| ChapterItem { url: format!("/c/{c}"), name: format!("Chapter {c}"), chapter_number: c as f32, ..Default::default() }).collect()
}

/// A library of two titles with two chapters each, where no new chapter row can be written.
fn broken_chapter_saves() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..2 {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, ..Default::default() }).unwrap();
        db.refresh_chapters(m.id, &chapters(2), 1).unwrap();
    }
    db.conn().execute_batch("CREATE TRIGGER no_new_chapters BEFORE INSERT ON chapters BEGIN SELECT RAISE(ABORT, 'disk said no'); END;").unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.clock_ms = 10_000;
    st.load_from_db(&db);
    st.sources = vec![SourceInfo { id: 5, name: "S5".into(), lang: "en".into(), ..Default::default() }];
    st.queue_library_sync();
    st.cmds.clear();
    (db, st)
}

#[test]
fn a_check_answer_whose_save_failed_is_an_error_not_nothing_new() {
    let (db, _st) = broken_chapter_saves();
    let saved = save_check_answer(&db, CheckAnswer { source_id: 5, manga_url: "/m/0".into(), chapters: chapters(3), error: None, now_ms: 2 });
    assert!(saved.result.is_err(), "reported as failed, not Ok(0): {:?}", saved.result);
}

#[test]
fn a_title_whose_chapters_could_not_be_saved_counts_as_failed_in_the_check() {
    // On the drawing thread (the switch is off).
    let (db, mut st) = broken_chapter_saves();
    st.on_chapters_loaded(5, "/m/0", chapters(3), None, 2, &db);
    let s = st.lib_sync.as_ref().expect("the check goes on");
    assert_eq!((s.done, s.ok, s.failed), (1, 0, 1), "failed, not checked with nothing new");
    assert_eq!(s.errors.len(), 1);
    // And from the check's own thread.
    let (db, mut st) = broken_chapter_saves();
    let saved = save_check_answer(&db, CheckAnswer { source_id: 5, manga_url: "/m/0".into(), chapters: chapters(3), error: None, now_ms: 2 });
    st.on_check_saved(saved, &db);
    let s = st.lib_sync.as_ref().expect("the check goes on");
    assert_eq!((s.done, s.ok, s.failed), (1, 0, 1));
}

#[test]
fn an_open_title_whose_chapters_could_not_be_saved_says_so() {
    let (db, mut st) = broken_chapter_saves();
    st.detail_manga = db.get_manga_by_source_url(5, "/m/0").unwrap();
    st.detail_loading = true;
    st.on_chapters_loaded(5, "/m/0", chapters(3), None, 2, &db);
    assert!(st.detail_error.is_some(), "the page does not look as if the title has no chapters");
}

fn signed_in_title(db: &MangaDb, st: &mut AppState) -> i64 {
    st.tracking.usable = vec![ANILIST];
    st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired: false });
    st.settings.setup_done = true;
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m/1".into(), title: "Frieren".into(), in_library: true, ..Default::default() }).unwrap();
    db.refresh_chapters(m.id, &chapters(3), 1).unwrap();
    let l = TrackLink { tracker_id: ANILIST, remote_id: 1001, title: "Frieren".into(), total_chapters: 20, ..Default::default() };
    store::save_link(db.conn(), m.id, &l).unwrap();
    st.open_manga_detail(m.clone(), db);
    st.detail_loading = false;
    st.cmds.clear();
    m.id
}

fn score_row(st: &AppState) -> String {
    let p = st.tracking_panel().expect("the sheet is open");
    p.rows.iter().find(|r| r.name == "Score").map(|r| r.sub.clone()).unwrap_or_default()
}

#[test]
fn a_score_that_could_not_be_saved_is_not_shown_as_saved() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    let id = signed_in_title(&db, &mut st);
    st.open_tracking_sheet(&db);
    let before = score_row(&st);
    db.conn().execute_batch("CREATE TRIGGER no_link_changes BEFORE UPDATE ON manga_tracks BEGIN SELECT RAISE(ABORT, 'disk said no'); END;").unwrap();
    st.tracking_choice_pick(Choice::TrackingScore(ANILIST), 3, &db);
    assert_eq!(db.conn().query_row("SELECT score FROM manga_tracks WHERE manga_id = ?1", [id], |r| r.get::<_, f64>(0)).unwrap(), 0.0, "nothing was saved");
    assert_eq!(score_row(&st), before, "the sheet does not show the score as saved");
    assert!(st.toast_msg.to_lowercase().contains("not saved"), "the person is told: {:?}", st.toast_msg);
    assert_eq!(store::waiting(db.conn()).unwrap(), 0, "nothing is queued for a change that was not saved");
    assert!(!st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(holo_track::Job::Poke))));
}

#[test]
fn a_tracker_change_that_cannot_be_queued_is_reported_to_the_caller() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    let id = signed_in_title(&db, &mut st);
    let w = Wish { manga_id: id, tracker: ANILIST, media: Media::Manga, field: Field::Progress, value: 2.0, by_hand: false, title: "Frieren".into(), not_before_ms: 0, first_read_ms: 0, tz_offset_ms: 0 };
    assert!(st.tracking_wish(w.clone(), &db), "queued");
    db.conn().execute_batch("CREATE TRIGGER no_wishes BEFORE INSERT ON track_queue BEGIN SELECT RAISE(ABORT, 'disk said no'); END; DELETE FROM track_queue;").unwrap();
    st.cmds.clear();
    assert!(!st.tracking_wish(w, &db), "not queued");
    assert!(st.take_cmds().is_empty(), "the worker is not woken for nothing");
}

#[test]
fn a_tracker_change_saved_but_not_queued_says_to_try_again() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    signed_in_title(&db, &mut st);
    st.open_tracking_sheet(&db);
    db.conn().execute_batch("CREATE TRIGGER no_wishes BEFORE INSERT ON track_queue BEGIN SELECT RAISE(ABORT, 'disk said no'); END;").unwrap();
    st.tracking_choice_pick(Choice::TrackingScore(ANILIST), 3, &db);
    assert_eq!(st.toast_msg, "Change saved here but not queued to send. Try again.");
}
