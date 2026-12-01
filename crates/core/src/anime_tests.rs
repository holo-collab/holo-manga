//! Anime support: titles, lists and the Manga / Anime switch.

use super::*;
use crate::model::MediaKind;

fn add_title(db: &MangaDb, source: i64, url: &str, kind: i32) -> MangaItem {
    let m = db
        .upsert_manga(&MangaItem { source_id: source, url: url.into(), title: url.into(), kind, ..Default::default() })
        .unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: format!("{url}/1"), name: "1".into(), chapter_number: 1.0, ..Default::default() }], 1)
        .unwrap();
    db.get_manga_by_id(m.id).unwrap().unwrap()
}

#[test]
fn old_database_rows_are_manga() {
    let path = std::env::temp_dir().join(format!("holo-kind-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE manga (id INTEGER PRIMARY KEY AUTOINCREMENT, source_id INTEGER NOT NULL, url TEXT NOT NULL,
             title TEXT NOT NULL, author TEXT NOT NULL DEFAULT '', artist TEXT NOT NULL DEFAULT '',
             description TEXT NOT NULL DEFAULT '', genre TEXT NOT NULL DEFAULT '', status INTEGER NOT NULL DEFAULT 0,
             thumbnail_url TEXT NOT NULL DEFAULT '', in_library INTEGER NOT NULL DEFAULT 0,
             category_id INTEGER NOT NULL DEFAULT 0, reader_mode TEXT, last_updated INTEGER NOT NULL DEFAULT 0,
             UNIQUE(source_id, url));
             INSERT INTO manga (source_id, url, title, in_library) VALUES (5, '/old', 'Old', 1);",
        )
        .unwrap();
    }
    let db = MangaDb::open(&path).unwrap();
    let lib = db.list_library(None, "", 0).unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].kind, 0, "rows from before anime support are manga");
    assert!(db.list_library(None, "", 1).unwrap().is_empty());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn library_lists_only_the_current_kind() {
    let db = MangaDb::open_in_memory().unwrap();
    add_title(&db, 5, "/manga", 0);
    add_title(&db, 9, "/anime", 1);
    let manga = db.list_library(None, "", 0).unwrap();
    let anime = db.list_library(None, "", 1).unwrap();
    assert_eq!(manga.iter().map(|m| m.url.as_str()).collect::<Vec<_>>(), vec!["/manga"]);
    assert_eq!(anime.iter().map(|m| m.url.as_str()).collect::<Vec<_>>(), vec!["/anime"]);
    assert_eq!(anime[0].kind, 1);
}

#[test]
fn updates_and_history_follow_kind() {
    let db = MangaDb::open_in_memory().unwrap();
    let m = add_title(&db, 5, "/manga", 0);
    let a = add_title(&db, 9, "/anime", 1);
    for t in [&m, &a] {
        let ch = db.list_chapters(t.id).unwrap().remove(0);
        db.update_chapter_progress(ch.id, t.id, 1, 2, false, 100, true).unwrap();
    }
    assert_eq!(db.list_updates(50, 0).unwrap().iter().map(|u| u.manga_id).collect::<Vec<_>>(), vec![m.id]);
    assert_eq!(db.list_updates(50, 1).unwrap().iter().map(|u| u.manga_id).collect::<Vec<_>>(), vec![a.id]);
    assert_eq!(db.list_history(50, 0).unwrap().iter().map(|h| h.manga_id).collect::<Vec<_>>(), vec![m.id]);
    assert_eq!(db.list_history(50, 1).unwrap().iter().map(|h| h.manga_id).collect::<Vec<_>>(), vec![a.id]);
}

#[test]
fn media_kind_setting_round_trips() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = db.load_settings();
    assert_eq!(s.media_kind, MediaKind::Manga);
    s.media_kind = MediaKind::Anime;
    db.save_settings(&s).unwrap();
    assert_eq!(db.load_settings().media_kind, MediaKind::Anime);
}
