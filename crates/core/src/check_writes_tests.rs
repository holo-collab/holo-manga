//! A library check's answers are saved, and the library read again, off the drawing thread:
//! measured on phones, those two cost 2-37 ms per title and 60-117 ms every 1.5 s on the
//! drawing thread, which stopped a gliding list for up to 14 refreshes during a check.

use super::*;

/// A library of `n` titles of `chs` chapters each, in a file database, with a second
/// connection standing in for the host's writing thread.
fn big_library(name: &str, n: usize, chs: usize) -> (MangaDb, MangaDb, AppState, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("holo-check-writes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("manga.db");
    let ui_db = MangaDb::open(&path).unwrap();
    ui_db.conn().execute_batch("BEGIN").unwrap();
    for i in 0..n {
        let m = ui_db
            .upsert_manga(&MangaItem { source_id: 5 + (i % 3) as i64, url: format!("/m/{i}"), title: format!("Manga {i}"), in_library: true, ..Default::default() })
            .unwrap();
        ui_db.refresh_chapters(m.id, &chapters(i, chs), 1).unwrap();
        if i == 0 {
            // Something read lately, for the Continue row.
            let first = ui_db.list_chapters(m.id).unwrap().last().unwrap().id;
            ui_db.restore_history(first, m.id, 5).unwrap();
        }
    }
    ui_db.conn().execute_batch("COMMIT").unwrap();
    let writer = MangaDb::open(&path).unwrap();
    let ui_db = MangaDb::open(&path).unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&ui_db);
    st.sources = (5..8).map(|id| SourceInfo { id, name: format!("S{id}"), lang: "en".into(), ..Default::default() }).collect();
    (ui_db, writer, st, dir)
}

fn chapters(i: usize, n: usize) -> Vec<ChapterItem> {
    (0..n).map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Chapter {c}"), chapter_number: c as f32, ..Default::default() }).collect()
}

/// Writes made through this connection since it was opened.
fn writes(db: &MangaDb) -> i64 {
    db.conn().query_row("SELECT total_changes()", [], |r| r.get(0)).unwrap()
}

/// Runs what the host's writing thread would: every save and read asked for, in order.
fn host_thread(st: &mut AppState, ui_db: &MangaDb, writer: &MangaDb, reads: &mut usize) {
    loop {
        let cmds: Vec<AppCmd> = std::mem::take(&mut st.cmds);
        let mut any = false;
        for c in cmds {
            match c {
                AppCmd::SaveCheckAnswer(a) => {
                    any = true;
                    let saved = save_check_answer(writer, a);
                    st.on_check_saved(saved, ui_db);
                }
                AppCmd::ReadLibrary(ask) => {
                    any = true;
                    *reads += 1;
                    let r = read_library(writer, &ask);
                    st.on_library_read(r);
                }
                other => st.cmds.push(other),
            }
        }
        if !any {
            break;
        }
    }
}

#[test]
fn a_big_checks_answers_are_saved_and_the_library_read_off_the_drawing_thread() {
    let n = 300;
    let (ui_db, writer, mut st, dir) = big_library("big", n, 20);
    st.check_writes_elsewhere = true;
    st.clock_ms = 10_000;
    assert_eq!(st.queue_library_sync(), n);
    st.cmds.clear();
    let gen0 = st.list_generation();
    let mut reads = 0;
    // Answers come in at a big check's pace: one every 50 ms, each with one new chapter.
    for i in 0..n {
        st.clock_ms += 50;
        st.on_chapters_loaded(5 + (i % 3) as i64, &format!("/m/{i}"), chapters(i, 21), None, 2, &ui_db);
        assert_eq!(writes(&ui_db), 0, "answer {i}: the drawing side wrote to the database");
        let before = st.list_generation();
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SaveCheckAnswer(_))), "answer {i} is handed to the host's thread");
        assert_eq!(st.list_generation(), before);
        host_thread(&mut st, &ui_db, &writer, &mut reads);
        if i + 1 < n {
            assert_eq!(writes(&ui_db), 0, "answer {i}: the drawing side wrote to the database");
        }
    }
    // At the end only the settings (when the side was last checked) are saved here.
    let settings_rows: i64 = ui_db.conn().query_row("SELECT COUNT(*) FROM settings", [], |r| r.get(0)).unwrap();
    assert!(writes(&ui_db) <= settings_rows, "only the settings are written here at the end");
    assert!(st.lib_sync.is_none(), "the check is over");
    let secs = (n as u64 * 50) / 1000;
    assert!(reads >= 2 && reads as u64 <= secs * 1000 / 1500 + 3, "{reads} library reads for {secs} s of answers: at most one per 1.5 s and one at the end");
    assert!(st.list_generation() > gen0, "the read lists were put in place");
    assert!(st.library.len() == n && st.library.iter().all(|m| m.total_chapters == 21 && m.unread_count == 21), "the Library shows the new chapters");
    assert!(!st.updates.is_empty(), "the Updates list is read at the end");
    let shown: Vec<(i64, String)> = st.continue_items.iter().map(|c| (c.chapter_id, c.line.clone())).collect();
    st.reload_continue_items(&ui_db);
    let here: Vec<(i64, String)> = st.continue_items.iter().map(|c| (c.chapter_id, c.line.clone())).collect();
    assert!(!here.is_empty() && shown == here, "the Continue row came with the read: {shown:?} / {here:?}");
    let done = st.cmds.iter().find_map(|c| match c {
        AppCmd::LibraryUpdateDone { new_chapters, updated_manga, .. } => Some((*new_chapters, *updated_manga)),
        _ => None,
    });
    assert_eq!(done, Some((n, n)));
    assert_eq!(writer.list_chapters(st.library[0].id).unwrap().len(), 21, "saved by the writing thread");
    drop((ui_db, writer));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_library_read_asked_before_the_list_changed_here_does_not_replace_it() {
    let (ui_db, writer, mut st, dir) = big_library("stale", 3, 2);
    st.check_writes_elsewhere = true;
    st.clock_ms = 10_000;
    st.queue_library_sync();
    st.cmds.clear();
    st.on_chapters_loaded(5, "/m/0", chapters(0, 3), None, 2, &ui_db);
    let Some(AppCmd::SaveCheckAnswer(a)) = st.cmds.pop() else { panic!("handed to the host's thread") };
    st.on_check_saved(save_check_answer(&writer, a), &ui_db);
    let ask = st.cmds.iter().find_map(|c| if let AppCmd::ReadLibrary(a) = c { Some(a.clone()) } else { None }).expect("a library read is asked for");
    let stale = read_library(&writer, &ask);
    // Meanwhile the drawing side changes the list itself (a title taken out).
    let gone = st.library[2].id;
    ui_db.set_in_library(gone, false, 0).unwrap();
    st.reload_library(&ui_db);
    assert_eq!(st.library.len(), 2);
    st.on_library_read(stale);
    assert_eq!(st.library.len(), 2, "the older read does not bring the removed title back");
    drop((ui_db, writer));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_answer_for_the_open_title_page_is_still_saved_here_and_shown_at_once() {
    let (ui_db, _writer, mut st, dir) = big_library("detail", 2, 2);
    st.check_writes_elsewhere = true;
    st.queue_library_sync();
    st.cmds.clear();
    st.detail_manga = ui_db.get_manga_by_source_url(5, "/m/0").unwrap();
    st.on_chapters_loaded(5, "/m/0", chapters(0, 3), None, 2, &ui_db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SaveCheckAnswer(_))));
    assert_eq!(st.detail_chapters.len(), 3, "the open page shows the new chapter");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn with_the_switch_off_answers_are_saved_here_as_before() {
    let (ui_db, _writer, mut st, dir) = big_library("off", 2, 2);
    st.queue_library_sync();
    st.cmds.clear();
    st.on_chapters_loaded(5, "/m/0", chapters(0, 3), None, 2, &ui_db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SaveCheckAnswer(_) | AppCmd::ReadLibrary(_))));
    assert!(writes(&ui_db) > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn answers_still_on_their_way_after_stop_are_saved_off_the_drawing_thread_too() {
    let (ui_db, writer, mut st, dir) = big_library("stop", 6, 2);
    st.check_writes_elsewhere = true;
    st.clock_ms = 10_000;
    st.queue_library_sync();
    st.stop_library_check(&ui_db);
    let mut reads = 0;
    host_thread(&mut st, &ui_db, &writer, &mut reads);
    let before = writes(&ui_db);
    st.cmds.clear();
    // The sites already asked answer after Stop.
    for i in 0..3 {
        st.on_chapters_loaded(5 + (i % 3) as i64, &format!("/m/{i}"), chapters(i, 3), None, 2, &ui_db);
    }
    assert_eq!(st.cmds.iter().filter(|c| matches!(c, AppCmd::SaveCheckAnswer(_))).count(), 3, "handed to the host's thread");
    host_thread(&mut st, &ui_db, &writer, &mut reads);
    assert_eq!(writes(&ui_db), before, "nothing written on the drawing side");
    assert!(st.library.iter().filter(|m| m.total_chapters == 3).count() == 3, "the Library shows what they saved");
    drop((ui_db, writer));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_updates_list_read_before_mark_all_read_does_not_bring_the_unread_rows_back() {
    let (ui_db, writer, mut st, dir) = big_library("updates", 3, 2);
    st.check_writes_elsewhere = true;
    st.clock_ms = 10_000;
    st.queue_library_sync();
    st.cmds.clear();
    let mut reads = 0;
    for i in 0..3 {
        st.clock_ms += 2000;
        st.on_chapters_loaded(5 + (i % 3) as i64, &format!("/m/{i}"), chapters(i, 3), None, 2, &ui_db);
        host_thread(&mut st, &ui_db, &writer, &mut reads);
    }
    assert!(!st.updates.is_empty() && st.updates.iter().all(|u| !u.read), "the check found new chapters");
    // A read is asked for and made, and before it is put in place the person taps Mark all read.
    st.ask_library_read(true);
    let Some(AppCmd::ReadLibrary(ask)) = st.cmds.pop() else { panic!("a read is asked for") };
    let stale = read_library(&writer, &ask);
    st.mark_updates_read(&ui_db);
    assert!(st.updates.iter().all(|u| u.read));
    st.cmds.clear();
    st.on_library_read(stale);
    assert!(st.updates.iter().all(|u| u.read), "the older read does not put the rows back as unread");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ReadLibrary(a) if a.updates)), "the Updates list is read again");
    drop((ui_db, writer));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn titles_a_stopped_check_still_waited_for_are_forgotten_when_the_next_check_starts() {
    let (ui_db, _writer, mut st, dir) = big_library("forget", 4, 2);
    st.check_writes_elsewhere = true;
    st.clock_ms = 10_000;
    st.queue_library_sync();
    st.stop_library_check(&ui_db);
    assert!(!st.stopped_pending.is_empty());
    st.queue_library_sync();
    assert!(st.stopped_pending.is_empty(), "a title the stopped check never heard from is not waited for any more");
    let _ = std::fs::remove_dir_all(&dir);
}

/// How long the other connection (the drawing thread's) waits for the write lock while `work`
/// runs on this one: asks for it over and over and keeps the longest wait.
fn longest_wait_for_the_write_lock(path: &std::path::Path, work: impl FnOnce()) -> std::time::Duration {
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (flag, p) = (stop.clone(), path.to_path_buf());
    let drawing = std::thread::spawn(move || {
        let db = MangaDb::open(&p).unwrap();
        let mut longest = std::time::Duration::ZERO;
        while !flag.load(std::sync::atomic::Ordering::Relaxed) {
            let t = std::time::Instant::now();
            db.conn().execute_batch("BEGIN IMMEDIATE").unwrap();
            let waited = t.elapsed();
            db.conn().execute_batch("COMMIT").unwrap();
            longest = longest.max(waited);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        longest
    });
    std::thread::sleep(std::time::Duration::from_millis(20));
    work();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    drawing.join().unwrap()
}

#[test]
fn a_check_holds_the_write_lock_for_one_title_at_a_time_and_briefly() {
    // 300 titles of 20 chapters, and one of 1500 (the biggest a library has).
    let (ui_db, writer, _st, dir) = big_library("hold", 300, 20);
    let path = dir.join("manga.db");
    let big = ui_db.upsert_manga(&MangaItem { source_id: 5, url: "/m/big".into(), title: "Big".into(), in_library: true, ..Default::default() }).unwrap();
    ui_db.refresh_chapters(big.id, &chapters(9999, 1500), 1).unwrap();
    let mut slowest_save = std::time::Duration::ZERO;
    let wait = longest_wait_for_the_write_lock(&path, || {
        for i in (0..300).chain([9999]) {
            let url = if i == 9999 { "/m/big".to_string() } else { format!("/m/{i}") };
            let n = if i == 9999 { 1501 } else { 21 };
            let t = std::time::Instant::now();
            let saved = save_check_answer(&writer, CheckAnswer { source_id: if i == 9999 { 5 } else { 5 + (i % 3) as i64 }, manga_url: url, chapters: chapters(i, n), error: None, now_ms: 2 });
            slowest_save = slowest_save.max(t.elapsed());
            assert_eq!(saved.result, Ok(1), "title {i}");
        }
    });
    // The lock is held only while one title is saved, so no wait is longer than the slowest save.
    assert!(slowest_save < std::time::Duration::from_millis(400), "one title's save took {slowest_save:?}");
    assert!(wait < slowest_save + std::time::Duration::from_millis(100), "the drawing side waited {wait:?} for the lock, longer than one title's save ({slowest_save:?})");
    drop((ui_db, writer));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reading_the_whole_library_again_never_holds_the_write_lock() {
    let (ui_db, writer, _st, dir) = big_library("readlock", 300, 20);
    let path = dir.join("manga.db");
    let ask = LibraryReadAsk { generation: 0, updates_generation: 0, kind: 0, dedup: true, private: true, updates: true };
    let wait = longest_wait_for_the_write_lock(&path, || {
        for _ in 0..5 {
            let r = read_library(&writer, &ask);
            assert_eq!(r.library.len(), 300);
        }
    });
    assert!(wait < std::time::Duration::from_millis(30), "the drawing side waited {wait:?} for the write lock while the library was read");
    drop((ui_db, writer));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_check_of_a_title_that_has_not_changed_rewrites_no_chapter_rows() {
    let (ui_db, writer, _st, dir) = big_library("same", 2, 1200);
    let before = writes(&writer);
    let saved = save_check_answer(&writer, CheckAnswer { source_id: 5, manga_url: "/m/0".into(), chapters: chapters(0, 1200), error: None, now_ms: 2 });
    assert_eq!(saved.result, Ok(0));
    assert!(writes(&writer) - before <= 2, "{} writes for 1200 chapters that did not change", writes(&writer) - before);
    drop((ui_db, writer));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Opens title `i` of a big library on its page with its first `picked` chapters picked.
fn open_with_picks(st: &mut AppState, db: &MangaDb, i: usize, picked: usize) {
    let m = db.get_manga_by_source_url(5 + (i % 3) as i64, &format!("/m/{i}")).unwrap().unwrap();
    st.detail_chapters = db.list_chapters(m.id).unwrap();
    st.detail_manga = Some(m);
    st.screen = Screen::MangaDetail;
    let ids = st.detail_chapters.iter().take(picked).map(|c| c.id).collect();
    st.chapter_selection = Some(ChapterSelection { ids, anchor: None, keep: true });
}

fn median_ms(mut f: impl FnMut()) -> f64 {
    let mut t: Vec<f64> = (0..5)
        .map(|_| {
            let at = std::time::Instant::now();
            f();
            at.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    t.sort_by(|a, b| a.partial_cmp(b).unwrap());
    t[2]
}

/// Measured on a phone: marking a chapter read during a check cost one frame of 75-80 ms on the
/// drawing thread, which is the cost of reading the whole library again (every title's unread
/// count) right after the write. The write and the title's own chapter list are all the page
/// needs at once; the library lists are read by the host's thread like during a check.
#[test]
fn marking_chapters_read_does_not_read_the_whole_library_on_the_drawing_thread() {
    let (ui_db, writer, mut st, dir) = big_library("markread", 389, 60);
    st.check_writes_elsewhere = true;
    // What reading the whole library on this thread costs, with this many titles.
    let full = median_ms(|| st.reload_library(&ui_db));
    // Time the action alone.
    let mut acts = Vec::new();
    st.cmds.clear();
    for _ in 0..5 {
        open_with_picks(&mut st, &ui_db, 1, 1);
        let id = *st.chapter_selection.as_ref().unwrap().ids.iter().next().unwrap();
        let _ = ui_db.set_chapter_read(id, false);
        st.chapter_selection = Some(ChapterSelection { ids: [id].into(), anchor: None, keep: true });
        let at = std::time::Instant::now();
        st.run_selection_action(SelAction::MarkRead, &ui_db);
        acts.push(at.elapsed().as_secs_f64() * 1000.0);
        assert!(st.detail_chapters.iter().any(|c| c.id == id && c.read), "the title page shows the chapter read at once");
    }
    acts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let act = acts[2];
    eprintln!("whole-library read {full:.1} ms; Mark read action {act:.1} ms");
    assert!(act < full * 0.4, "Mark read took {act:.1} ms on the drawing thread; reading the whole library alone is {full:.1} ms");
    // The library lists still follow: the host's thread reads them.
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ReadLibrary(_))), "the library is read by the host's thread");
    let mut reads = 0;
    host_thread(&mut st, &ui_db, &writer, &mut reads);
    assert!(reads >= 1);
    let m = ui_db.get_manga_by_source_url(6, "/m/1").unwrap().unwrap();
    let shown = st.library.iter().find(|l| l.id == m.id).unwrap();
    assert_eq!(shown.unread_count, 59, "the Library's badge counts the chapter as read once the read is back");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn detail_chapters_refresh_reloads_library_off_the_drawing_thread() {
    let (ui_db, writer, mut st, dir) = big_library("detail_reload", 50, 200);
    st.check_writes_elsewhere = true;
    let m = st.library[0].clone();
    st.open_manga_detail(m.clone(), &ui_db);
    st.cmds.clear();
    let before_reads = st.list_generation();
    st.on_chapters_loaded(m.source_id, &m.url, chapters(0, 220), None, 5_000, &ui_db);
    assert!(!st.detail_loading);
    assert_eq!(st.detail_chapters.len(), 220, "open page shows the new chapters at once");
    assert_eq!(st.list_generation(), before_reads, "opening detail did not rebuild library synchronously");
    assert!(
        st.cmds.iter().any(|c| matches!(c, AppCmd::ReadLibrary(_))),
        "whole-library reload handed to check_writer thread"
    );
    let mut reads = 0;
    host_thread(&mut st, &ui_db, &writer, &mut reads);
    assert!(reads >= 1, "library refreshed asynchronously after detail chapters saved");
    drop((ui_db, writer));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn entering_library_or_updates_tab_reads_off_the_drawing_thread() {
    let (ui_db, writer, mut st, dir) = big_library("tab_switch", 50, 200);
    st.check_writes_elsewhere = true;
    st.enter_main_tab(MainTab::Updates, &ui_db, ui_tabs::TabEntry::Press, None);
    assert!(
        st.cmds.iter().any(|c| matches!(c, AppCmd::ReadLibrary(a) if a.updates)),
        "entering Updates queues background read with updates=true"
    );
    let mut reads = 0;
    host_thread(&mut st, &ui_db, &writer, &mut reads);
    st.cmds.clear();
    let before_lib = st.list_generation();
    st.enter_main_tab(MainTab::Library, &ui_db, ui_tabs::TabEntry::Press, None);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert_eq!(st.list_generation(), before_lib, "entering Library does not rebuild synchronously");
    assert!(
        st.cmds.iter().any(|c| matches!(c, AppCmd::ReadLibrary(_))),
        "entering Library queues background ReadLibrary instead of blocking TouchUp"
    );
    host_thread(&mut st, &ui_db, &writer, &mut reads);
    assert!(reads >= 2, "background ReadLibrary completes and updates Library");
    drop((ui_db, writer));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn updates_appear_during_a_running_check_before_all_titles_finish() {
    let (ui_db, writer, mut st, dir) = big_library("live_updates", 10, 5);
    st.check_writes_elsewhere = true;
    st.clock_ms = 10_000;
    assert_eq!(st.queue_library_sync(), 10);
    st.cmds.clear();
    let mut reads = 0;

    // First 3 titles have no new chapters: should not waste library reads or touch lib_reload_ms.
    for i in 0..3 {
        st.clock_ms += 100;
        st.on_chapters_loaded(5 + (i % 3) as i64, &format!("/m/{i}"), chapters(i, 5), None, 2, &ui_db);
        host_thread(&mut st, &ui_db, &writer, &mut reads);
    }
    assert_eq!(reads, 0, "no wasted reads when no new chapters arrived yet");
    assert!(st.updates.is_empty());

    // Title 3 finds 2 new chapters while 6 titles are still pending: Updates refreshes right away!
    st.clock_ms += 100;
    st.on_chapters_loaded(5 + (3 % 3) as i64, "/m/3", chapters(3, 7), None, 2000, &ui_db);
    host_thread(&mut st, &ui_db, &writer, &mut reads);
    assert!(st.lib_sync.is_some(), "check is still running with 6 titles pending");
    assert_eq!(st.updates.len(), 2, "newly found chapters appear immediately on Updates page");

    // Title 4 finds 1 more new chapter 200 ms later (throttled within 1.5 s): even if NO other
    // titles arrive for 2 seconds, tick_indicator flushes the dirty update automatically!
    st.clock_ms += 200;
    st.on_chapters_loaded(5 + (4 % 3) as i64, "/m/4", chapters(4, 6), None, 2500, &ui_db);
    host_thread(&mut st, &ui_db, &writer, &mut reads);
    assert_eq!(st.updates.len(), 2, "still throttled at +200 ms");
    st.tick_indicator(st.clock_ms + 1600);
    host_thread(&mut st, &ui_db, &writer, &mut reads);
    assert_eq!(st.updates.len(), 3, "tick_indicator flushed dirty updates without waiting for next title");

    drop((ui_db, writer));
    let _ = std::fs::remove_dir_all(&dir);
}
