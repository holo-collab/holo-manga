//! Two connections write to one database file while a library check runs (the check's own
//! thread and the drawing thread; the tracker's worker is a third). A transaction that reads
//! first and writes after used to fail at once with "database is locked" when the other
//! connection was writing, whatever the busy timeout said. Every write must wait its turn.

use super::*;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn temp_db(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("holo-db-lock-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("manga.db");
    (dir, path)
}

fn chapters(n: usize) -> Vec<ChapterItem> {
    (0..n).map(|c| ChapterItem { url: format!("/c/{c}"), name: format!("Chapter {c}"), chapter_number: c as f32, ..Default::default() }).collect()
}

/// Another thread, with its own connection, holds the write lock for `hold_ms`.
/// Returns once it holds it.
fn other_writes_for(path: &std::path::Path, hold_ms: u64) -> std::thread::JoinHandle<()> {
    let (ready_tx, ready_rx) = mpsc::channel();
    let path = path.to_path_buf();
    let h = std::thread::spawn(move || {
        let other = MangaDb::open(&path).unwrap();
        other.conn().execute_batch("BEGIN IMMEDIATE").unwrap();
        other.conn().execute("UPDATE manga SET title = title WHERE id = -1", []).unwrap();
        ready_tx.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(hold_ms));
        other.conn().execute_batch("COMMIT").unwrap();
    });
    ready_rx.recv_timeout(Duration::from_secs(5)).expect("the other thread took the write lock");
    h
}

/// Runs `op` while another connection holds the write lock; it must wait and then succeed.
fn must_wait_and_succeed<T>(path: &std::path::Path, what: &str, op: impl FnOnce() -> rusqlite::Result<T>) -> T {
    let holder = other_writes_for(path, 300);
    let t = Instant::now();
    let r = op();
    let waited = t.elapsed();
    holder.join().unwrap();
    match r {
        Ok(v) => {
            assert!(waited >= Duration::from_millis(150), "{what}: did not wait for the other write ({waited:?})");
            v
        }
        Err(e) => panic!("{what}: failed after {waited:?} instead of waiting: {e}"),
    }
}

fn library_with_titles(path: &std::path::Path) -> (MangaDb, MangaItem) {
    let db = MangaDb::open(path).unwrap();
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m/1".into(), title: "T".into(), in_library: true, ..Default::default() }).unwrap();
    db.refresh_chapters(m.id, &chapters(5), 1).unwrap();
    (db, m)
}

#[test]
fn saving_a_titles_chapters_waits_for_another_connections_write() {
    let (dir, path) = temp_db("refresh");
    let (db, m) = library_with_titles(&path);
    let added = must_wait_and_succeed(&path, "refresh_chapters", || db.refresh_chapters(m.id, &chapters(7), 2));
    assert_eq!(added, 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn syncing_chapters_waits_for_another_connections_write() {
    let (dir, path) = temp_db("sync");
    let (db, m) = library_with_titles(&path);
    let added = must_wait_and_succeed(&path, "sync_chapters", || db.sync_chapters(m.id, &chapters(6), 2));
    assert_eq!(added, 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn marking_chapters_read_waits_for_another_connections_write() {
    let (dir, path) = temp_db("mark");
    let (db, m) = library_with_titles(&path);
    let ids: Vec<i64> = db.list_chapters(m.id).unwrap().iter().map(|c| c.id).collect();
    must_wait_and_succeed(&path, "set_chapters_read", || db.set_chapters_read(&ids, true));
    assert!(db.list_chapters(m.id).unwrap().iter().all(|c| c.read));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn saving_settings_waits_for_another_connections_write() {
    let (dir, path) = temp_db("settings");
    let (db, _) = library_with_titles(&path);
    let mut s = db.load_settings();
    s.library_columns = 4;
    must_wait_and_succeed(&path, "save_settings", || db.save_settings(&s));
    assert_eq!(db.load_settings().library_columns, 4);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_migration_waits_for_another_connections_write() {
    let (dir, path) = temp_db("migrate");
    let (db, old) = library_with_titles(&path);
    let first = db.list_chapters(old.id).unwrap().last().unwrap().id;
    db.set_chapter_read(first, true).unwrap();
    let new = MangaItem { source_id: 6, url: "/n/1".into(), title: "N".into(), ..Default::default() };
    let moved = must_wait_and_succeed(&path, "migrate_manga", || db.migrate_manga(old.id, &new, &chapters(5), true, true, true, 3));
    assert!(moved.in_library);
    assert!(!db.get_manga_by_id(old.id).unwrap().unwrap().in_library);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_migration_that_fails_part_way_leaves_the_old_title_as_it_was() {
    let (dir, path) = temp_db("migrate-fail");
    let (db, old) = library_with_titles(&path);
    // The new title's chapters cannot be saved.
    db.conn().execute_batch("CREATE TRIGGER no_new_chapters BEFORE INSERT ON chapters WHEN NEW.url LIKE '/n/%' BEGIN SELECT RAISE(ABORT, 'disk said no'); END;").unwrap();
    let new = MangaItem { source_id: 6, url: "/n/1".into(), title: "N".into(), ..Default::default() };
    let new_chapters: Vec<ChapterItem> = (0..3).map(|c| ChapterItem { url: format!("/n/{c}"), name: format!("Chapter {c}"), chapter_number: c as f32, ..Default::default() }).collect();
    let r = db.migrate_manga(old.id, &new, &new_chapters, true, true, true, 3);
    assert!(r.is_err(), "the failed step is reported");
    assert!(db.get_manga_by_id(old.id).unwrap().unwrap().in_library, "the old title stays in the library");
    assert_eq!(db.list_chapters(old.id).unwrap().len(), 5, "its chapters are untouched");
    let in_library: Vec<String> = db.list_library(None, "", 0).unwrap().into_iter().map(|m| m.url).collect();
    assert_eq!(in_library, vec!["/m/1".to_string()], "no half-made copy of the new title next to it");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_migration_whose_read_marks_cannot_move_leaves_the_old_title_as_it_was() {
    let (dir, path) = temp_db("migrate-fail2");
    let (db, old) = library_with_titles(&path);
    let last = db.list_chapters(old.id).unwrap().last().unwrap().id;
    db.set_chapter_read(last, true).unwrap();
    db.conn().execute_batch("CREATE TRIGGER no_read_marks BEFORE UPDATE OF read ON chapters WHEN NEW.read = 1 AND OLD.read = 0 BEGIN SELECT RAISE(ABORT, 'disk said no'); END;").unwrap();
    let new = MangaItem { source_id: 6, url: "/n/1".into(), title: "N".into(), ..Default::default() };
    let r = db.migrate_manga(old.id, &new, &chapters(5), true, true, true, 3);
    assert!(r.is_err(), "the failed step is reported");
    assert!(db.get_manga_by_id(old.id).unwrap().unwrap().in_library);
    assert_eq!(db.list_library(None, "", 0).unwrap().len(), 1, "no half-made copy of the new title");
    let _ = std::fs::remove_dir_all(dir);
}
