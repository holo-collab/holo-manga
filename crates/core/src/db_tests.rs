fn memo_title(db: &MangaDb) -> i64 {
    db.upsert_manga(&MangaItem { source_id: 9, url: "/title/a/".into(), title: "A".into(), in_library: true, ..Default::default() }).unwrap().id
}

fn chapter(url: &str, n: f32) -> ChapterItem {
    ChapterItem { url: url.into(), name: format!("Chapter {n}"), chapter_number: n, ..Default::default() }
}

/// An extension that starts keeping details on its chapters (or changes them) gives the same chapters new
/// addresses: they are the saved chapters, with their read marks, not new ones.
#[test]
fn a_chapter_whose_carried_details_change_is_the_same_chapter() {
    let db = MangaDb::open_in_memory().unwrap();
    let id = memo_title(&db);
    assert_eq!(db.sync_chapters(id, &[chapter("chapter-2", 2.0), chapter("chapter-1", 1.0)], 1).unwrap(), 2);
    let first = db.list_chapters(id).unwrap().into_iter().find(|c| c.url == "chapter-1").unwrap();
    db.set_chapter_read(first.id, true).unwrap();

    let with_memo = [chapter("chapter-2#holo_memo=eyJhIjoxfQ", 2.0), chapter("chapter-1#holo_memo=eyJhIjoxfQ", 1.0)];
    assert_eq!(db.sync_chapters(id, &with_memo, 2).unwrap(), 0, "no new chapters");
    let again = [chapter("chapter-2#holo_memo=eyJhIjoyfQ", 2.0), chapter("chapter-1#holo_memo=eyJhIjoyfQ", 1.0), chapter("chapter-3", 3.0)];
    assert_eq!(db.sync_chapters(id, &again, 3).unwrap(), 1, "only the really new chapter");

    let list = db.list_chapters(id).unwrap();
    assert_eq!(list.len(), 3);
    let one = list.iter().find(|c| c.id == first.id).unwrap();
    assert_eq!(one.url, "chapter-1#holo_memo=eyJhIjoyfQ", "the newest address is kept, for the extension");
    assert!(one.read, "the read mark stays");
}

/// Every "seen once" or "chosen" flag must survive a restart, or its note comes back every launch.
#[test]
fn every_seen_once_flag_is_saved_and_loaded() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = crate::model::AppSettings::default();
    s.new_look_note_seen = true;
    s.reader_hint_seen = true;
    s.select_tip_seen = true;
    s.torrentio_notice_seen = true;
    s.glass_chosen = true;
    s.big_screen_chosen = true;
    s.reduce_chosen = true;
    s.setup_done = true;
    s.setup_langs_seeded = true;
    db.save_settings(&s).unwrap();
    let l = db.load_settings();
    assert!(l.new_look_note_seen && l.reader_hint_seen && l.select_tip_seen && l.torrentio_notice_seen, "a note comes back");
    assert!(l.glass_chosen && l.big_screen_chosen && l.reduce_chosen && l.setup_done && l.setup_langs_seeded);
    // The other way round: switched off stays off.
    let mut off = crate::model::AppSettings::default();
    off.reader_hint_seen = false;
    off.setup_done = false;
    db.save_settings(&off).unwrap();
    let l = db.load_settings();
    assert!(!l.reader_hint_seen && !l.setup_done);
}

use super::*;
use crate::model::{AppSettings, LibraryDisplay, LibrarySort, Look, MediaKind, ThemeMode};

#[test]
fn library_chapters_history_and_settings_round_trip() {
    let db = MangaDb::open_in_memory().unwrap();
    let m = db
        .upsert_manga(&MangaItem {
            source_id: 12345,
            url: "/manga/one-piece".into(),
            title: "One Piece".into(),
            author: "Eiichiro Oda".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    assert!(m.id > 0);
    assert!(m.in_library);

    let chapters = vec![
        ChapterItem { url: "/ch/2".into(), name: "Ch 2".into(), chapter_number: 2.0, ..Default::default() },
        ChapterItem { url: "/ch/1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() },
    ];
    assert_eq!(db.sync_chapters(m.id, &chapters, 1000).unwrap(), 2);
    let list = db.list_chapters(m.id).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].name, "Ch 2");

    db.update_chapter_progress(list[1].id, m.id, 14, 18, true, 2000, true).unwrap();
    let lib = db.list_library(None, "", 0).unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].unread_count, 1);

    let hist = db.list_history(10, 0).unwrap();
    assert_eq!(hist.len(), 1);
    assert_eq!(hist[0].chapter_name, "Ch 1");
    assert_eq!(hist[0].last_page_read, 14);

    let mut st = AppSettings::default();
    st.default_reader_mode = ReaderMode::Webtoon;
    st.library_columns = 4;
    db.save_settings(&st).unwrap();
    let loaded = db.load_settings();
    assert_eq!(loaded.default_reader_mode, ReaderMode::Webtoon);
    assert_eq!(loaded.library_columns, 4);
}

#[test]
fn private_manga_isolated_from_library_updates_and_history() {
    let db = MangaDb::open_in_memory().unwrap();
    let norm = db
        .upsert_manga(&MangaItem {
            source_id: 1,
            url: "/norm".into(),
            title: "Normal".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    let priv_m = db
        .upsert_manga(&MangaItem {
            source_id: 2,
            url: "/secret".into(),
            title: "Secret".into(),
            in_library: true,
            is_private: true,
            ..Default::default()
        })
        .unwrap();
    db.sync_chapters(priv_m.id, &[ChapterItem { url: "/c1".into(), name: "Ch 1".into(), ..Default::default() }], 500).unwrap();
    let chs = db.list_chapters(priv_m.id).unwrap();
    db.update_chapter_progress(chs[0].id, priv_m.id, 5, 10, true, 900, true).unwrap();

    assert_eq!(db.list_library(None, "", 0).unwrap().len(), 1);
    assert_eq!(db.list_private_library("", 0).unwrap().len(), 1);
    assert_eq!(db.count_private_library(0), 1);
    assert!(db.list_updates(20, 0).unwrap().is_empty());
    assert!(db.list_history(20, 0).unwrap().is_empty());
    let saved_chs = db.list_chapters(priv_m.id).unwrap();
    assert!(saved_chs[0].read);
    assert_eq!(saved_chs[0].last_page_read, 5);

    // Moving normal manga to private wipes prior history
    db.sync_chapters(norm.id, &[ChapterItem { url: "/nc1".into(), name: "Ch 1".into(), ..Default::default() }], 600).unwrap();
    let nchs = db.list_chapters(norm.id).unwrap();
    db.update_chapter_progress(nchs[0].id, norm.id, 3, 10, false, 1000, true).unwrap();
    assert_eq!(db.list_history(20, 0).unwrap().len(), 1);
    db.set_manga_private(norm.id, true, true).unwrap();
    assert!(db.list_history(20, 0).unwrap().is_empty());
    assert_eq!(db.count_private_library(0), 2);

    // Moving one back to normal and clearing private leaves normal intact
    db.set_manga_private(norm.id, true, false).unwrap();
    assert_eq!(db.clear_private_library().unwrap(), 1);
    assert_eq!(db.count_private_library(0), 0);
    assert_eq!(db.list_library(None, "", 0).unwrap().len(), 1);
}

#[test]
fn a_title_saved_without_its_kind_becomes_an_anime_when_the_source_says_so() {
    let db = MangaDb::open_in_memory().unwrap();
    let old = db.upsert_manga(&MangaItem { source_id: 92, url: "/a/1".into(), title: "Test Anime".into(), ..Default::default() }).unwrap();
    assert_eq!(old.kind, 0);
    let now = db.upsert_manga(&MangaItem { source_id: 92, url: "/a/1".into(), title: "Test Anime".into(), kind: 1, ..Default::default() }).unwrap();
    assert_eq!(now.kind, 1, "the source's word on the kind wins over an old row");
    let again = db.upsert_manga(&MangaItem { source_id: 92, url: "/a/1".into(), title: "Test Anime".into(), ..Default::default() }).unwrap();
    assert_eq!(again.kind, 1, "an item that does not say keeps what is known");
}

fn show_with_two_episodes(db: &MangaDb) -> (i64, Vec<ChapterItem>) {
    let m = db
        .upsert_manga(&MangaItem { source_id: 7, url: "/anime/1".into(), title: "Show".into(), in_library: true, kind: 1, ..Default::default() })
        .unwrap();
    let eps = |a: &str| {
        vec![
            ChapterItem { url: format!("/play/{a}/2"), name: "Episode 2".into(), chapter_number: 2.0, ..Default::default() },
            ChapterItem { url: format!("/play/{a}/1"), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() },
        ]
    };
    db.sync_chapters(m.id, &eps("old"), 1000).unwrap();
    (m.id, eps("new"))
}

#[test]
fn when_the_site_renames_its_episodes_the_old_ones_go_and_their_progress_moves() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mid, fresh) = show_with_two_episodes(&db);
    let old = db.list_chapters(mid).unwrap();
    let ep1 = old.iter().find(|c| c.name == "Episode 1").unwrap().id;
    db.update_chapter_progress(ep1, mid, 0, 0, true, 5000, true).unwrap();
    db.set_episode_position(ep1, 45_000, 1_420_000).unwrap();

    assert_eq!(db.refresh_chapters(mid, &fresh, 2000).unwrap(), 0, "nothing new to the person");
    let list = db.list_chapters(mid).unwrap();
    assert_eq!(list.len(), 2, "no doubles: {:?}", list.iter().map(|c| &c.url).collect::<Vec<_>>());
    assert!(list.iter().all(|c| c.url.starts_with("/play/new/")));
    let new1 = list.iter().find(|c| c.name == "Episode 1").unwrap();
    assert!(new1.read);
    assert_eq!((new1.position_ms, new1.duration_ms), (45_000, 1_420_000));
    let h = db.list_history(10, 1).unwrap();
    assert_eq!(h.iter().map(|e| e.chapter_id).collect::<Vec<_>>(), vec![new1.id], "history follows the episode");
}

#[test]
fn episodes_the_site_dropped_go_unless_downloaded_and_an_empty_answer_changes_nothing() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mid, _) = show_with_two_episodes(&db);
    let old = db.list_chapters(mid).unwrap();
    let ep2 = old.iter().find(|c| c.name == "Episode 2").unwrap().id;
    db.set_chapter_downloaded(ep2, "/downloads/ep2").unwrap();

    assert_eq!(db.refresh_chapters(mid, &[], 2000).unwrap(), 0);
    assert_eq!(db.list_chapters(mid).unwrap().len(), 2, "an empty answer is a failed fetch, not an empty show");

    let only3 = [ChapterItem { url: "/play/x/3".into(), name: "Episode 3".into(), chapter_number: 3.0, ..Default::default() }];
    assert_eq!(db.refresh_chapters(mid, &only3, 3000).unwrap(), 1);
    let names: Vec<String> = db.list_chapters(mid).unwrap().into_iter().map(|c| c.name).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names.contains(&"Episode 3".to_string()) && names.contains(&"Episode 2".to_string()), "the download stays: {names:?}");
}

#[test]
fn the_tracking_tables_are_made_with_the_database() {
    let db = MangaDb::open_in_memory().unwrap();
    assert_eq!(holo_track::store::waiting(db.conn()).unwrap(), 0);
    assert!(holo_track::store::log_rows(db.conn(), 10).unwrap().is_empty());
    assert!(db.list_tracks(1).unwrap().is_empty());
}

#[test]
fn migration_keeps_skipped_chapters_unread_and_copies_partial_progress() {
    let db = MangaDb::open_in_memory().unwrap();
    let old = linked_title(&db);
    let chapters = |prefix: &str| (1..=3).map(|n| ChapterItem {
        name: format!("{prefix} {n}"), url: format!("/{prefix}/{n}"), chapter_number: n as f32, ..Default::default()
    }).collect::<Vec<_>>();
    db.sync_chapters(old.id, &chapters("Chapter"), 1).unwrap();
    for ch in db.list_chapters(old.id).unwrap() {
        if ch.chapter_number == 3.0 {
            db.set_chapter_read(ch.id, true).unwrap();
        } else if ch.chapter_number == 2.0 {
            db.update_chapter_progress(ch.id, old.id, 7, 12, false, 1, false).unwrap();
        }
    }
    let dest = MangaItem { source_id: 6, url: "/new".into(), title: old.title, ..Default::default() };
    let saved = db.migrate_manga(old.id, &dest, &chapters("Part"), true, true, false, 2).unwrap();
    let rows = db.list_chapters(saved.id).unwrap();
    assert_eq!(rows.len(), 3);
    for ch in rows {
        assert_eq!(ch.read, ch.chapter_number == 3.0);
        assert_eq!(ch.last_page_read, if ch.chapter_number == 2.0 { 7 } else { 0 });
    }
}

fn linked_title(db: &MangaDb) -> MangaItem {
    let old = db.upsert_manga(&MangaItem { source_id: 5, url: "/old".into(), title: "Frieren".into(), in_library: true, ..Default::default() }).unwrap();
    db.set_in_library(old.id, true, 0).unwrap();
    for (tracker, remote) in [(2, 1234), (1, 99)] {
        let l = crate::model::TrackLink { tracker_id: tracker, remote_id: remote, title: "Frieren".into(), last_chapter_read: 7.0, episode_offset: 12, ..Default::default() };
        holo_track::store::save_link(db.conn(), old.id, &l).unwrap();
    }
    old
}

fn moved(db: &MangaDb, old: &MangaItem, delete_old: bool) -> MangaItem {
    let new = MangaItem { source_id: 6, url: "/new".into(), title: "Frieren".into(), ..Default::default() };
    db.migrate_manga(old.id, &new, &[], true, true, delete_old, 1000).unwrap()
}

#[test]
fn migration_copies_every_link_to_the_new_entry() {
    let db = MangaDb::open_in_memory().unwrap();
    let old = linked_title(&db);
    let new = moved(&db, &old, true);
    let links = db.list_tracks(new.id).unwrap();
    assert_eq!(links.len(), 2, "{links:?}");
    assert_eq!(links.iter().map(|l| (l.tracker_id, l.remote_id, l.episode_offset)).collect::<Vec<_>>(), vec![(2, 1234, 12), (1, 99, 12)]);
    assert!(!db.get_manga_by_id(old.id).unwrap().is_some_and(|m| m.in_library), "the old title is out of the library");
}

#[test]
fn migration_copy_keeps_the_old_links_too() {
    let db = MangaDb::open_in_memory().unwrap();
    let old = linked_title(&db);
    let new = moved(&db, &old, false);
    assert_eq!(db.list_tracks(new.id).unwrap().len(), 2);
    assert_eq!(db.list_tracks(old.id).unwrap().len(), 2);
}

#[test]
fn migration_keeps_a_link_the_new_entry_already_had_when_it_is_further_along() {
    let db = MangaDb::open_in_memory().unwrap();
    let old = linked_title(&db);
    let existing = db.upsert_manga(&MangaItem { source_id: 6, url: "/new".into(), title: "Frieren".into(), ..Default::default() }).unwrap();
    let l = crate::model::TrackLink { tracker_id: 2, remote_id: 1234, last_chapter_read: 30.0, ..Default::default() };
    holo_track::store::save_link(db.conn(), existing.id, &l).unwrap();
    let new = moved(&db, &old, true);
    assert_eq!(new.id, existing.id);
    let ani = db.list_tracks(new.id).unwrap().into_iter().find(|l| l.tracker_id == 2).unwrap();
    assert_eq!(ani.last_chapter_read, 30.0, "progress never goes down by a move");
}

#[test]
fn migration_preserves_existing_updates_and_does_not_flood_with_old_chapters() {
    let db = MangaDb::open_in_memory().unwrap();
    // Other library manga with recent real updates.
    let other = db.upsert_manga(&MangaItem { source_id: 5, url: "/other".into(), title: "Other".into(), in_library: true, ..Default::default() }).unwrap();
    db.set_in_library(other.id, true, 0).unwrap();
    db.sync_chapters(other.id, &[ChapterItem { url: "/other/10".into(), name: "Ch. 10".into(), chapter_number: 10.0, ..Default::default() }], 5_000).unwrap();

    // Migrated manga: chapters 1..=199 fetched earlier (date_fetch = 0), chapter 200 fetched at 6_000.
    let old = db.upsert_manga(&MangaItem { source_id: 5, url: "/old-big".into(), title: "Big Manga".into(), in_library: true, ..Default::default() }).unwrap();
    db.set_in_library(old.id, true, 0).unwrap();
    let old_chs: Vec<ChapterItem> = (1..=200)
        .map(|n| ChapterItem { url: format!("/old/{n}"), name: format!("Ch. {n}"), chapter_number: n as f32, ..Default::default() })
        .collect();
    db.sync_chapters_with_fetch(old.id, &old_chs[..199], 1_000, 0).unwrap();
    db.sync_chapters(old.id, &old_chs, 6_000).unwrap();

    let dest = MangaItem { source_id: 6, url: "/new-big".into(), title: "Big Manga".into(), ..Default::default() };
    let new_chs: Vec<ChapterItem> = (1..=200)
        .map(|n| ChapterItem { url: format!("/new/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
        .collect();
    let migrated = db.migrate_manga(old.id, &dest, &new_chs, true, true, true, 9_999).unwrap();

    let updates = db.list_updates(120, 0).unwrap();
    assert!(updates.iter().any(|u| u.manga_id == other.id && u.chapter_url == "/other/10"), "existing updates stay visible: {updates:?}");
    assert!(
        updates.iter().any(|u| u.manga_id == migrated.id && u.chapter_url == "/new/200" && u.date_fetch_ms == 6_000),
        "genuine recent update on migrated manga keeps its original date_fetch: {updates:?}"
    );
    assert_eq!(updates.len(), 2, "old 199 chapters must not flood list_updates: {}", updates.len());
}

#[test]
fn refresh_chapters_preserves_date_fetch_when_site_changes_chapter_urls() {
    let db = MangaDb::open_in_memory().unwrap();
    let other = db.upsert_manga(&MangaItem { source_id: 5, url: "/other".into(), title: "Other".into(), in_library: true, ..Default::default() }).unwrap();
    db.sync_chapters(other.id, &[ChapterItem { url: "/other/10".into(), name: "Ch. 10".into(), chapter_number: 10.0, ..Default::default() }], 5_000).unwrap();

    let big = db.upsert_manga(&MangaItem { source_id: 5, url: "/secret-class".into(), title: "Secret Class".into(), in_library: true, ..Default::default() }).unwrap();
    let old_chs: Vec<ChapterItem> = (1..=200)
        .rev()
        .map(|n| ChapterItem { url: format!("/old-slug/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
        .collect();
    // Chapters 1..=199 had date_fetch = 0 (back-catalog), chapter 200 was fetched at 6_000.
    db.sync_chapters_with_fetch(big.id, &old_chs[1..], 1_000, 0).unwrap();
    db.sync_chapters(big.id, &old_chs, 6_000).unwrap();
    for ch in db.list_chapters(big.id).unwrap() {
        db.set_chapter_read(ch.id, true).unwrap();
    }

    // Site re-addresses all 200 chapters and adds 1 genuinely new chapter 201.
    let new_chs: Vec<ChapterItem> = (1..=201)
        .rev()
        .map(|n| ChapterItem { url: format!("/new-slug/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
        .collect();
    let added = db.refresh_chapters(big.id, &new_chs, 9_999).unwrap();
    assert_eq!(added, 1, "only chapter 201 is genuinely new");

    let updates = db.list_updates(120, 0).unwrap();
    assert_eq!(updates.len(), 3, "re-addressed chapters must not flood Updates: {updates:?}");
    assert_eq!(updates[0].chapter_url, "/new-slug/201");
    assert_eq!(updates[0].date_fetch_ms, 9_999);
    assert!(!updates[0].read);
    assert_eq!(updates[1].chapter_url, "/new-slug/200");
    assert_eq!(updates[1].date_fetch_ms, 6_000);
    assert!(updates[1].read);
    assert_eq!(updates[2].chapter_url, "/other/10");
}

#[test]
fn refresh_chapters_initial_backcatalog_does_not_flood_updates() {
    let db = MangaDb::open_in_memory().unwrap();
    // Browsing a title outside the library loads its back-catalog, then the user adds it.
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/fresh".into(), title: "Fresh".into(), in_library: false, ..Default::default() }).unwrap();
    let back: Vec<ChapterItem> = (1..=200)
        .rev()
        .map(|n| ChapterItem { url: format!("/fresh/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
        .collect();
    assert_eq!(db.refresh_chapters(m.id, &back, 5_000).unwrap(), 0, "browsed back-catalog is not a new update");
    db.set_in_library(m.id, true, 0).unwrap();
    assert!(db.list_updates(120, 0).unwrap().is_empty(), "adding a browsed title must not flood Updates");

    // Next refresh adds chapter 201: this genuine update appears in Updates.
    let next: Vec<ChapterItem> = (1..=201)
        .rev()
        .map(|n| ChapterItem { url: format!("/fresh/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
        .collect();
    assert_eq!(db.refresh_chapters(m.id, &next, 6_000).unwrap(), 1);
    let updates = db.list_updates(120, 0).unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].chapter_url, "/fresh/201");
    assert_eq!(updates[0].date_fetch_ms, 6_000);
}

#[test]
fn refresh_chapters_plain_url_readdress_keeps_chapter_and_date_fetch() {
    let db = MangaDb::open_in_memory().unwrap();
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/memo".into(), title: "Memo".into(), in_library: true, ..Default::default() }).unwrap();
    let old = [ChapterItem { url: "/ch/1#holo_memo=old".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }];
    db.sync_chapters(m.id, &old, 4_000).unwrap();
    let id = db.list_chapters(m.id).unwrap()[0].id;
    db.set_chapter_read(id, true).unwrap();

    let fresh = [ChapterItem { url: "/ch/1#holo_memo=new".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }];
    assert_eq!(db.refresh_chapters(m.id, &fresh, 9_000).unwrap(), 0);
    let rows = db.list_chapters(m.id).unwrap();
    assert_eq!(rows.len(), 1, "in-place readdress must not delete the chapter");
    assert_eq!(rows[0].id, id);
    assert_eq!(rows[0].url, "/ch/1#holo_memo=new");
    assert!(rows[0].read);
    let updates = db.list_updates(120, 0).unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].date_fetch_ms, 4_000);
}

#[test]
fn list_updates_limits_by_series_day_so_bulk_release_never_hides_older_history() {
    let db = MangaDb::open_in_memory().unwrap();
    let day = 86_400_000i64;
    let today = 1_796_328_000_000i64;

    let older = db.upsert_manga(&MangaItem { source_id: 5, url: "/older".into(), title: "Older".into(), in_library: true, ..Default::default() }).unwrap();
    db.sync_chapters(older.id, &[ChapterItem { url: "/older/1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }], today - day).unwrap();

    let single = db.upsert_manga(&MangaItem { source_id: 5, url: "/single".into(), title: "Single".into(), in_library: true, ..Default::default() }).unwrap();
    db.sync_chapters(single.id, &[ChapterItem { url: "/single/41".into(), name: "Ch 41.5".into(), chapter_number: 41.5, ..Default::default() }], today).unwrap();

    let bulk = db.upsert_manga(&MangaItem { source_id: 5, url: "/bulk".into(), title: "Secret Class".into(), in_library: true, ..Default::default() }).unwrap();
    let bulk_chs: Vec<ChapterItem> = (1..=250)
        .rev()
        .map(|n| ChapterItem { url: format!("/bulk/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() })
        .collect();
    db.sync_chapters(bulk.id, &bulk_chs, today - 1_000).unwrap();

    let updates = db.list_updates(120, 0).unwrap();
    assert_eq!(updates.len(), 252, "1 single + 250 bulk + 1 older");
    assert!(updates.iter().any(|u| u.manga_id == older.id), "older history stays visible despite 250-chapter bulk entry");
    assert!(updates.iter().any(|u| u.manga_id == single.id));
    assert_eq!(updates.iter().filter(|u| u.manga_id == bulk.id).count(), 250);
}

#[test]
fn refresh_chapters_after_sync_does_not_mark_missing_unwatched_episodes_as_new() {
    let db = MangaDb::open_in_memory().unwrap();
    let now = 1_796_328_000_000i64;
    let year_ago = now - 400 * 86_400_000;
    let anime = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/anime/natsume-s7".into(),
            title: "Natsume's Book of Friends Season 7".into(),
            in_library: true,
            kind: 1,
            ..Default::default()
        })
        .unwrap();
    // Simulate DIY Sync restoring only the 9 watched/started episodes (leaving 5, 6, 11 absent
    // and `manga.last_updated = 0`).
    for n in [1, 2, 3, 4, 7, 8, 9, 10, 12] {
        db.conn
            .execute(
                "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, read, source_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, 0, 1, ?6)",
                params![anime.id, format!("/ep/{n}"), format!("Episode {n}"), n as f64, year_ago, n],
            )
            .unwrap();
    }
    let all_twelve: Vec<ChapterItem> = (1..=12)
        .rev()
        .map(|n| ChapterItem {
            url: format!("/ep/{n}"),
            name: format!("Episode {n}"),
            chapter_number: n as f32,
            date_upload: year_ago,
            ..Default::default()
        })
        .collect();
    // First library update fills in Episodes 5, 6, 11 silently (not "3 new episodes Today").
    assert_eq!(db.refresh_chapters(anime.id, &all_twelve, now).unwrap(), 0);
    assert_eq!(db.list_chapters(anime.id).unwrap().len(), 12);
    assert!(db.list_updates(120, 1).unwrap().is_empty(), "synced unwatched episodes must not flood Updates");

    // A genuinely new Episode 13 released today still appears in Updates.
    let mut with_ep13 = all_twelve;
    with_ep13.insert(
        0,
        ChapterItem {
            url: "/ep/13".into(),
            name: "Episode 13".into(),
            chapter_number: 13.0,
            date_upload: now - 3_600_000,
            ..Default::default()
        },
    );
    assert_eq!(db.refresh_chapters(anime.id, &with_ep13, now + 60_000).unwrap(), 1);
    let updates = db.list_updates(120, 1).unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].chapter_name, "Episode 13");
}

#[test]
fn refresh_chapters_ignores_historical_back_catalog_even_after_prior_check() {
    let db = MangaDb::open_in_memory().unwrap();
    let now = 1_796_328_000_000i64;
    let year_ago = now - 400 * 86_400_000;
    let anime = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/anime/old".into(),
            title: "Old Completed Anime".into(),
            in_library: true,
            kind: 1,
            ..Default::default()
        })
        .unwrap();
    // Prior check saw Episode 12 (setting last_updated = now - 1 day).
    let ep12 = [ChapterItem {
        url: "/old/12".into(),
        name: "Episode 12".into(),
        chapter_number: 12.0,
        date_upload: year_ago,
        ..Default::default()
    }];
    assert_eq!(db.refresh_chapters(anime.id, &ep12, now - 86_400_000).unwrap(), 0);

    // Next check brings back missing Episode 5 (uploaded over a year ago) plus a brand-new OVA today.
    let next = [
        ChapterItem { url: "/old/ova".into(), name: "OVA".into(), chapter_number: 13.0, date_upload: now - 1_000, ..Default::default() },
        ep12[0].clone(),
        ChapterItem { url: "/old/5".into(), name: "Episode 5".into(), chapter_number: 5.0, date_upload: year_ago, ..Default::default() },
    ];
    assert_eq!(db.refresh_chapters(anime.id, &next, now).unwrap(), 1);
    let updates = db.list_updates(120, 1).unwrap();
    assert_eq!(updates.len(), 1, "only the genuinely new OVA appears in Updates: {updates:?}");
    assert_eq!(updates[0].chapter_name, "OVA");
}

#[test]
fn reopen_cleans_polluted_back_catalog_updates_and_preserves_fresh_db() {
    let fresh = MangaDb::open_in_memory().unwrap();
    assert!(fresh.is_fresh(), "cleanup migration must not break is_fresh() on empty DB");

    let path = std::env::temp_dir().join(format!("holo-backcatalog-clean-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let now = 1_796_328_000_000i64;
    let year_ago = now - 400 * 86_400_000;
    {
        let db = MangaDb::open(&path).unwrap();
        let anime = db
            .upsert_manga(&MangaItem {
                source_id: 5,
                url: "/anime/polluted".into(),
                title: "Polluted".into(),
                in_library: true,
                kind: 1,
                ..Default::default()
            })
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, source_order)
                 VALUES (?1, '/p/5', 'Episode 5', 5.0, ?2, ?3, 1),
                        (?1, '/p/13', 'Episode 13', 13.0, ?4, ?3, 0)",
                params![anime.id, year_ago, now, now - 3_600_000],
            )
            .unwrap();
        // Manga 1: bulk initial dump with date_upload = 0 (all 12 chapters share one date_fetch).
        let undated = db
            .upsert_manga(&MangaItem {
                source_id: 5,
                url: "/manga/undated".into(),
                title: "Undated Dump".into(),
                in_library: true,
                kind: 0,
                ..Default::default()
            })
            .unwrap();
        for n in 1..=12 {
            db.conn
                .execute(
                    "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, source_order)
                     VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
                    params![undated.id, format!("/u/{n}"), format!("Ch {n}"), n as f64, now, 12 - n],
                )
                .unwrap();
        }
        // Manga 2: partial backfill of 25 chapters (20 old + 5 recent) alongside 10 older read chapters.
        let partial = db
            .upsert_manga(&MangaItem {
                source_id: 5,
                url: "/manga/partial".into(),
                title: "Secret Class Dump".into(),
                in_library: true,
                kind: 0,
                ..Default::default()
            })
            .unwrap();
        for n in 1..=25 {
            let up = if n <= 20 { year_ago } else { now - 5 * 86_400_000 };
            db.conn
                .execute(
                    "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, source_order)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![partial.id, format!("/sc/{n}"), format!("Ch {n}"), n as f64, up, now, 35 - n],
                )
                .unwrap();
        }
        for n in 26..=35 {
            db.conn
                .execute(
                    "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, read, source_order)
                     VALUES (?1, ?2, ?3, ?4, ?5, 0, 1, ?6)",
                    params![partial.id, format!("/sc/{n}"), format!("Ch {n}"), n as f64, now - 86_400_000, 35 - n],
                )
                .unwrap();
        }
        // Manga 3: genuine single new chapter alongside older chapters.
        let fresh_manga = db
            .upsert_manga(&MangaItem {
                source_id: 5,
                url: "/manga/genuine".into(),
                title: "Genuine Manga".into(),
                in_library: true,
                kind: 0,
                ..Default::default()
            })
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO chapters (manga_id, url, name, chapter_number, date_upload, date_fetch, source_order)
                 VALUES (?1, '/g/40', 'Ch 40', 40.0, ?2, 0, 1),
                        (?1, '/g/41.5', 'Ch 41.5', 41.5, ?3, ?4, 0)",
                params![fresh_manga.id, year_ago, now - 3_600_000, now],
            )
            .unwrap();
        // Ensure migration hasn't run yet (DB had no chapters on first open).
        assert_eq!(db.list_updates(120, 1).unwrap().len(), 2);
        assert!(db.list_updates(120, 0).unwrap().len() >= 38);
    }
    // Re-opening cleans polluted anime & manga bulk dumps while keeping genuine updates.
    let db2 = MangaDb::open(&path).unwrap();
    let anime_updates = db2.list_updates(120, 1).unwrap();
    assert_eq!(anime_updates.len(), 1, "polluted anime row cleaned on reopen: {anime_updates:?}");
    assert_eq!(anime_updates[0].chapter_name, "Episode 13");
    let manga_updates = db2.list_updates(120, 0).unwrap();
    assert_eq!(manga_updates.len(), 1, "polluted manga dumps cleaned on reopen: {manga_updates:?}");
    assert_eq!(manga_updates[0].chapter_name, "Ch 41.5");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn fresh_db_stays_fresh_after_auto_seeded_device_identity() {
    let db = MangaDb::open_in_memory().unwrap();
    assert!(db.is_fresh());
    // Startup seeds local device identity before the user clicks "Get started".
    db.set_local_device_name("Test Desktop");
    let _ = db.sync_device_id();
    assert!(db.is_fresh(), "auto-seeded sync identity keys must not mark a fresh DB as old");
    let s = db.load_settings();
    assert_eq!(s.look, Look::Modern);
    assert!(!s.setup_done);
    // Saving a real user setting marks the DB non-fresh.
    db.set_setting("look", "classic").unwrap();
    assert!(!db.is_fresh());
}
