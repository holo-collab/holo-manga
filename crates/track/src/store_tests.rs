use super::*;
use crate::error::TrackError;
use crate::queue::{LOG_KEEP, STUCK_AFTER_MS};
use crate::trackers::{ANILIST, MYANIMELIST, Media};

const T0: i64 = 1_700_000_000_000;

fn db() -> Connection {
    test_support::open(None)
}

fn link(tracker: i32, remote: i64, last: f32) -> TrackLink {
    TrackLink { tracker_id: tracker, remote_id: remote, title: format!("t{remote}"), last_chapter_read: last, ..Default::default() }
}

fn wish(manga: i64, tracker: i32, field: Field, value: f64) -> Wish {
    Wish {
        manga_id: manga,
        tracker,
        media: Media::Manga,
        field,
        value,
        by_hand: false,
        title: "Frieren".into(),
        not_before_ms: 0,
        first_read_ms: 0,
        tz_offset_ms: 0,
    }
}

#[test]
fn one_link_per_title_per_tracker() {
    let c = db();
    save_link(&c, 1, &link(ANILIST, 1, 0.0)).unwrap();
    save_link(&c, 1, &link(ANILIST, 2, 0.0)).unwrap();
    let l = list_links(&c, 1).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].remote_id, 2);
    assert_eq!(get_link(&c, 1, ANILIST).unwrap().unwrap().remote_id, 2);
    assert!(get_link(&c, 1, MYANIMELIST).unwrap().is_none());
}

#[test]
fn the_new_columns_are_kept() {
    let c = db();
    let mut l = link(ANILIST, 5, 3.5);
    l.episode_offset = 12;
    l.synced_at = T0;
    l.private = true;
    save_link(&c, 1, &l).unwrap();
    assert_eq!(list_links(&c, 1).unwrap(), vec![l.clone()]);
    remove_link(&c, 1, ANILIST).unwrap();
    assert!(list_links(&c, 1).unwrap().is_empty());
    remove_link(&c, 1, ANILIST).unwrap();
}

#[test]
fn old_rows_with_two_links_for_one_tracker_are_tidied_on_save() {
    let c = db();
    c.execute("INSERT INTO manga_tracks (manga_id, tracker_id, remote_id) VALUES (1, 2, 10), (1, 2, 11)", []).unwrap();
    save_link(&c, 1, &link(ANILIST, 12, 0.0)).unwrap();
    let l = list_links(&c, 1).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].remote_id, 12);
}

#[test]
fn links_go_with_their_title() {
    let c = db();
    save_link(&c, 1, &link(ANILIST, 1, 0.0)).unwrap();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 3.0), T0).unwrap();
    c.execute("DELETE FROM manga WHERE id = 1", []).unwrap();
    assert!(list_links(&c, 1).unwrap().is_empty());
    assert!(queue_items(&c).unwrap().is_empty());
}

#[test]
fn restore_adds_new_links_and_only_raises_progress() {
    let c = db();
    let mut mine = link(ANILIST, 1, 40.0);
    mine.episode_offset = 12;
    mine.synced_at = T0;
    save_link(&c, 1, &mine).unwrap();
    merge_links(&c, 1, &[link(ANILIST, 1, 30.0), link(MYANIMELIST, 7, 5.0)]).unwrap();
    let a = get_link(&c, 1, ANILIST).unwrap().unwrap();
    assert_eq!((a.last_chapter_read, a.episode_offset, a.synced_at), (40.0, 12, T0));
    assert_eq!(get_link(&c, 1, MYANIMELIST).unwrap().unwrap().last_chapter_read, 5.0);
    merge_links(&c, 1, &[link(ANILIST, 1, 45.0)]).unwrap();
    let a = get_link(&c, 1, ANILIST).unwrap().unwrap();
    assert_eq!((a.last_chapter_read, a.episode_offset), (45.0, 12));
}

#[test]
fn replacing_links_swaps_the_whole_set() {
    let c = db();
    save_link(&c, 1, &link(ANILIST, 1, 0.0)).unwrap();
    replace_links(&c, 1, &[link(MYANIMELIST, 9, 2.0), link(MYANIMELIST, 10, 3.0)]).unwrap();
    let l = list_links(&c, 1).unwrap();
    assert_eq!(l.iter().map(|x| x.remote_id).collect::<Vec<_>>(), vec![9, 10]);
}

#[test]
fn migration_copies_every_link() {
    let c = db();
    save_link(&c, 1, &link(ANILIST, 11, 1.0)).unwrap();
    save_link(&c, 1, &link(MYANIMELIST, 22, 2.0)).unwrap();
    save_link(&c, 2, &link(ANILIST, 99, 0.0)).unwrap();
    assert_eq!(copy_links(&c, 1, 2).unwrap(), 2);
    let l = list_links(&c, 2).unwrap();
    assert_eq!(l.len(), 2);
    assert!(l.iter().any(|x| x.tracker_id == ANILIST && x.remote_id == 11));
    assert!(l.iter().any(|x| x.tracker_id == MYANIMELIST && x.remote_id == 22));
}

#[test]
fn the_same_field_twice_is_one_wish() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 10.0), T0).unwrap();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 12.0), T0 + 5).unwrap();
    let q = queue_items(&c).unwrap();
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].wish.value, 12.0);
    assert_eq!(q[0].made_ms, T0, "the first time it was made is kept");
    put_wish(&c, &wish(1, ANILIST, Field::Score, 80.0), T0).unwrap();
    put_wish(&c, &wish(1, MYANIMELIST, Field::Progress, 12.0), T0).unwrap();
    assert_eq!(queue_items(&c).unwrap().len(), 3);
}

#[test]
fn add_and_remove_replace_each_other() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Add, 0.0), T0).unwrap();
    put_wish(&c, &wish(1, ANILIST, Field::Remove, 0.0), T0 + 1).unwrap();
    let q = queue_items(&c).unwrap();
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].wish.field, Field::Remove);
}

#[test]
fn progress_keeps_the_higher_number_unless_typed() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 12.0), T0).unwrap();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 10.0), T0).unwrap();
    assert_eq!(queue_items(&c).unwrap()[0].wish.value, 12.0);
    let mut typed = wish(1, ANILIST, Field::Progress, 8.0);
    typed.by_hand = true;
    put_wish(&c, &typed, T0).unwrap();
    let q = queue_items(&c).unwrap();
    assert_eq!((q[0].wish.value, q[0].wish.by_hand), (8.0, true));
}

#[test]
fn a_new_wish_gives_a_stuck_item_a_fresh_start() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 12.0), T0).unwrap();
    let id = queue_items(&c).unwrap()[0].id;
    failed(&c, id, &TrackError::Temporary("x".into()), T0 + STUCK_AFTER_MS).unwrap();
    assert!(queue_items(&c).unwrap()[0].stuck);
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 13.0), T0 + STUCK_AFTER_MS + 1).unwrap();
    let q = queue_items(&c).unwrap();
    assert_eq!((q[0].stuck, q[0].tries), (false, 0));
}

#[test]
fn a_held_wish_waits_until_its_time() {
    let c = db();
    let mut w = wish(1, ANILIST, Field::Progress, 12.0);
    w.not_before_ms = T0 + 8000;
    put_wish(&c, &w, T0).unwrap();
    assert!(due(&c, T0).unwrap().is_empty());
    assert_eq!(due(&c, T0 + 8000).unwrap().len(), 1);
    assert_eq!(next_wake_ms(&c).unwrap(), Some(T0 + 8000));
}

#[test]
fn due_comes_oldest_first() {
    let c = db();
    put_wish(&c, &wish(2, ANILIST, Field::Progress, 1.0), T0 + 10).unwrap();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 1.0), T0).unwrap();
    let d = due(&c, T0 + 100).unwrap();
    assert_eq!(d.iter().map(|i| i.wish.manga_id).collect::<Vec<_>>(), vec![1, 2]);
}

#[test]
fn failures_back_off_one_five_thirty_minutes_two_and_six_hours() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 12.0), T0).unwrap();
    let id = queue_items(&c).unwrap()[0].id;
    let mut got = vec![];
    for i in 0..6 {
        let now = T0 + i * 1000;
        failed(&c, id, &TrackError::Temporary("x".into()), now).unwrap();
        let it = &queue_items(&c).unwrap()[0];
        got.push(it.next_ms - now);
        assert_eq!(it.tries, i as u32 + 1);
        assert!(due(&c, now).unwrap().is_empty());
        assert_eq!(it.last_error, "no connection or the site had a problem");
    }
    assert_eq!(got, vec![60_000, 300_000, 1_800_000, 7_200_000, 21_600_000, 21_600_000]);
}

#[test]
fn too_many_requests_waits_what_the_site_said() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 12.0), T0).unwrap();
    let id = queue_items(&c).unwrap()[0].id;
    failed(&c, id, &TrackError::TooMany { wait_s: 42 }, T0).unwrap();
    assert_eq!(queue_items(&c).unwrap()[0].next_ms, T0 + 42_000);
}

#[test]
fn signed_out_pauses_that_tracker_only() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 12.0), T0).unwrap();
    put_wish(&c, &wish(2, ANILIST, Field::Progress, 3.0), T0).unwrap();
    put_wish(&c, &wish(1, MYANIMELIST, Field::Progress, 12.0), T0).unwrap();
    let a = queue_items(&c).unwrap().into_iter().find(|i| i.wish.tracker == ANILIST).unwrap();
    failed(&c, a.id, &TrackError::SignedOut, T0).unwrap();
    let far = T0 + 10 * 24 * 3_600_000;
    let d = due(&c, far).unwrap();
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].wish.tracker, MYANIMELIST);
    assert_eq!(waiting(&c).unwrap(), 3, "nothing is dropped");
    resume_tracker(&c, ANILIST, far).unwrap();
    assert_eq!(due(&c, far).unwrap().len(), 3);
}

#[test]
fn an_item_failing_for_fourteen_days_is_stuck_but_kept() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 12.0), T0).unwrap();
    let id = queue_items(&c).unwrap()[0].id;
    failed(&c, id, &TrackError::Temporary("x".into()), T0 + STUCK_AFTER_MS - 1).unwrap();
    assert!(!queue_items(&c).unwrap()[0].stuck);
    failed(&c, id, &TrackError::Temporary("x".into()), T0 + STUCK_AFTER_MS).unwrap();
    let it = &queue_items(&c).unwrap()[0];
    assert!(it.stuck);
    assert!(due(&c, T0 + 100 * STUCK_AFTER_MS).unwrap().is_empty());
    assert_eq!(waiting(&c).unwrap(), 1);
    assert_eq!(next_wake_ms(&c).unwrap(), None, "a stuck item never wakes the worker by itself");
    retry_now(&c, T0 + STUCK_AFTER_MS + 5).unwrap();
    assert_eq!(due(&c, T0 + STUCK_AFTER_MS + 5).unwrap().len(), 1);
}

#[test]
fn retry_now_leaves_a_signed_out_tracker_paused() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 12.0), T0).unwrap();
    let id = queue_items(&c).unwrap()[0].id;
    failed(&c, id, &TrackError::SignedOut, T0).unwrap();
    retry_now(&c, T0 + 1).unwrap();
    assert!(due(&c, T0 + 1000).unwrap().is_empty());
}

#[test]
fn signing_out_drops_that_trackers_items_and_says_how_many() {
    let c = db();
    for m in 1..=3 {
        put_wish(&c, &wish(m, ANILIST, Field::Progress, 1.0), T0).unwrap();
    }
    put_wish(&c, &wish(1, MYANIMELIST, Field::Progress, 1.0), T0).unwrap();
    assert_eq!(drop_tracker(&c, ANILIST).unwrap(), 3);
    assert_eq!(waiting(&c).unwrap(), 1);
}

#[test]
fn undo_drops_held_mark_read_wishes() {
    let c = db();
    let mut held = wish(1, ANILIST, Field::Progress, 12.0);
    held.not_before_ms = T0 + 8000;
    put_wish(&c, &held, T0).unwrap();
    put_wish(&c, &wish(2, ANILIST, Field::Progress, 5.0), T0).unwrap();
    assert_eq!(drop_held(&c, &[1, 2]).unwrap(), 1, "only the held one goes");
    assert_eq!(waiting(&c).unwrap(), 1);
}

#[test]
fn one_item_can_be_dropped_by_hand() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 12.0), T0).unwrap();
    drop_item(&c, queue_items(&c).unwrap()[0].id).unwrap();
    assert_eq!(waiting(&c).unwrap(), 0);
}

#[test]
fn the_log_keeps_the_newest_thousand() {
    let c = db();
    for i in 0..(LOG_KEEP as i64 + 5) {
        log(
            &c,
            &LogRow { at_ms: T0 + i, tracker: ANILIST, title: format!("t{i}"), what: "progress 1".into(), result: LogResult::Sent, why: String::new() },
        )
        .unwrap();
    }
    let rows = log_rows(&c, 2000).unwrap();
    assert_eq!(rows.len(), LOG_KEEP);
    assert_eq!(rows[0].at_ms, T0 + LOG_KEEP as i64 + 4);
    assert_eq!(rows[0].result, LogResult::Sent);
    assert_eq!(log_rows(&c, 3).unwrap().len(), 3);
}

#[test]
fn every_log_result_round_trips() {
    let c = db();
    for (i, r) in [LogResult::Sent, LogResult::Waiting, LogResult::Skipped, LogResult::Failed, LogResult::Stuck].into_iter().enumerate() {
        log(&c, &LogRow { at_ms: T0 + i as i64, tracker: MYANIMELIST, title: "x".into(), what: "w".into(), result: r, why: "y".into() }).unwrap();
    }
    let got: Vec<LogResult> = log_rows(&c, 10).unwrap().into_iter().rev().map(|r| r.result).collect();
    assert_eq!(got, vec![LogResult::Sent, LogResult::Waiting, LogResult::Skipped, LogResult::Failed, LogResult::Stuck]);
}

#[test]
fn undoing_a_held_mark_brings_back_the_read_that_was_waiting_before_it() {
    let c = db();
    // Chapter 5 was read and is waiting; then "Mark all read" holds 12 on the same title.
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 5.0), T0).unwrap();
    let mut held = wish(1, ANILIST, Field::Progress, 12.0);
    held.not_before_ms = T0 + 8000;
    put_wish(&c, &held, T0 + 1).unwrap();
    assert_eq!(due(&c, T0 + 2).unwrap().len(), 0, "the mark is held");
    drop_held(&c, &[1]).unwrap();
    let items = queue_items(&c).unwrap();
    assert_eq!(items.len(), 1, "the earlier read stays");
    assert_eq!((items[0].wish.value, items[0].wish.not_before_ms, items[0].wish.by_hand), (5.0, 0, false));
    assert_eq!(due(&c, T0 + 2).unwrap().len(), 1, "and it can be sent at once");
    // A second undo finds nothing held and changes nothing.
    assert_eq!(drop_held(&c, &[1]).unwrap(), 0);
    assert_eq!(queue_items(&c).unwrap()[0].wish.value, 5.0);
}

#[test]
fn undoing_two_marks_in_a_row_still_brings_back_the_first_read() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 5.0), T0).unwrap();
    for (v, at) in [(12.0, 1), (20.0, 2)] {
        let mut held = wish(1, ANILIST, Field::Progress, v);
        held.not_before_ms = T0 + 8000;
        put_wish(&c, &held, T0 + at).unwrap();
    }
    drop_held(&c, &[1]).unwrap();
    let items = queue_items(&c).unwrap();
    assert_eq!((items.len(), items[0].wish.value), (1, 5.0));
}

#[test]
fn a_read_after_a_held_mark_makes_the_mark_final() {
    let c = db();
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 5.0), T0).unwrap();
    let mut held = wish(1, ANILIST, Field::Progress, 12.0);
    held.not_before_ms = T0 + 8000;
    put_wish(&c, &held, T0 + 1).unwrap();
    // The person keeps reading: chapter 13 is a plain wish and is not held.
    put_wish(&c, &wish(1, ANILIST, Field::Progress, 13.0), T0 + 2).unwrap();
    assert_eq!(drop_held(&c, &[1]).unwrap(), 0, "nothing is held any more");
    assert_eq!(queue_items(&c).unwrap()[0].wish.value, 13.0);
}

#[test]
fn a_titles_source_and_address_are_read() {
    let c = db();
    c.execute("UPDATE manga SET source_id = 42, url = 'http://k.test/api/v1/series/0A1' WHERE id = 3", []).unwrap();
    assert_eq!(title_source(&c, 3).unwrap(), Some((42, "http://k.test/api/v1/series/0A1".to_string())));
    assert_eq!(title_source(&c, 99).unwrap(), None, "a title that is not there");
}

#[test]
fn a_move_to_another_source_keeps_a_self_hosted_link_only_where_told_and_rewrites_its_address() {
    use crate::trackers::{KAVITA, KOMGA, SUWAYOMI};
    let c = db();
    for (t, url) in [(KOMGA, "http://old.test/api/v1/series/A"), (KAVITA, "http://old.test/api/Series/4"), (SUWAYOMI, "http://old.test/manga/9")] {
        save_link(&c, 1, &TrackLink { tracker_id: t, remote_id: 9, title: "T".into(), last_chapter_read: 7.0, tracking_url: url.into(), ..Default::default() }).unwrap();
    }
    save_link(&c, 1, &link(ANILIST, 5, 3.0)).unwrap();
    let n = fix_self_hosted_links(&c, 1, &[(SUWAYOMI, "http://new.test/manga/12".to_string())]).unwrap();
    assert_eq!(n, 3, "two dropped and one rewritten");
    assert!(get_link(&c, 1, KOMGA).unwrap().is_none());
    assert!(get_link(&c, 1, KAVITA).unwrap().is_none());
    let s = get_link(&c, 1, SUWAYOMI).unwrap().unwrap();
    assert_eq!((s.tracking_url.as_str(), s.last_chapter_read), ("http://new.test/manga/12", 7.0), "address rewritten, progress kept");
    assert_eq!(get_link(&c, 1, ANILIST).unwrap().unwrap().remote_id, 5, "other sites are left alone");
    // Nothing to do is nothing changed.
    assert_eq!(fix_self_hosted_links(&c, 1, &[(SUWAYOMI, "http://new.test/manga/12".to_string())]).unwrap(), 0);
}

// ---- two connections on one file ----

/// Another thread, with its own connection to the file, holds the write lock for `hold_ms`.
fn other_writes_for(path: &std::path::Path, hold_ms: u64) -> std::thread::JoinHandle<()> {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let path = path.to_path_buf();
    let h = std::thread::spawn(move || {
        let other = open_connection(&path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        other.execute("UPDATE manga SET title = title WHERE id = -1", []).unwrap();
        ready_tx.send(()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(hold_ms));
        other.execute_batch("COMMIT").unwrap();
    });
    ready_rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the other thread took the write lock");
    h
}

/// Runs `op` while another connection holds the write lock; it must wait for it and succeed.
fn must_wait_and_succeed(path: &std::path::Path, what: &str, op: impl FnOnce() -> R<()>) {
    let holder = other_writes_for(path, 300);
    let t = std::time::Instant::now();
    let r = op();
    let waited = t.elapsed();
    holder.join().unwrap();
    if let Err(e) = r {
        panic!("{what}: failed after {waited:?} instead of waiting: {e}");
    }
    assert!(waited >= std::time::Duration::from_millis(150), "{what}: did not wait for the other write ({waited:?})");
}

fn file_db(name: &str) -> (std::path::PathBuf, std::path::PathBuf, Connection) {
    let dir = std::env::temp_dir().join(format!("holo-track-lock-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("manga.db");
    drop(test_support::open(Some(&path)));
    let c = open_connection(&path).unwrap();
    (dir, path, c)
}

#[test]
fn the_workers_link_and_wish_saves_wait_for_another_connections_write() {
    let (dir, path, c) = file_db("worker");
    save_link(&c, 1, &link(ANILIST, 1, 0.0)).unwrap();
    // A link already there is read first, then changed.
    must_wait_and_succeed(&path, "save_link", || save_link(&c, 1, &link(ANILIST, 2, 3.0)));
    assert_eq!(get_link(&c, 1, ANILIST).unwrap().unwrap().remote_id, 2);
    must_wait_and_succeed(&path, "put_wish", || put_wish(&c, &wish(1, ANILIST, Field::Progress, 4.0), T0));
    assert_eq!(queue_items(&c).unwrap().len(), 1);
    // The same wish again: the old row is read, then replaced.
    must_wait_and_succeed(&path, "put_wish again", || put_wish(&c, &wish(1, ANILIST, Field::Progress, 5.0), T0 + 1));
    assert_eq!(queue_items(&c).unwrap()[0].wish.value, 5.0);
    must_wait_and_succeed(&path, "log", || log(&c, &LogRow { at_ms: T0, tracker: ANILIST, title: "t".into(), what: "w".into(), result: LogResult::Sent, why: String::new() }));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_save_inside_an_open_transaction_joins_it() {
    // The migration moves links inside its own transaction.
    let (dir, _path, c) = file_db("nested");
    save_link(&c, 1, &link(ANILIST, 1, 2.0)).unwrap();
    c.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(copy_links(&c, 1, 2).unwrap(), 1);
    c.execute_batch("ROLLBACK").unwrap();
    assert!(get_link(&c, 2, ANILIST).unwrap().is_none(), "rolled back with the outer transaction");
    let _ = std::fs::remove_dir_all(dir);
}
