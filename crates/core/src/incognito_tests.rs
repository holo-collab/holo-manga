//! Incognito writes nothing of reading: no page reached, no read mark, no history row, no
//! "last read", for manga and for anime, on every way a chapter or episode is left. With
//! Incognito off the same steps are recorded (so the tests would notice a path that wrote).

use super::*;

const D: f32 = 3.0;

fn chapters(n: i64) -> Vec<ChapterItem> {
    (1..=n).rev().map(|i| ChapterItem { url: format!("/c{i}"), name: format!("Chapter {i}"), chapter_number: i as f32, ..Default::default() }).collect()
}

fn state_with(kind: i32, n: i64) -> (MangaDb, AppState, MangaItem) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.sources = vec![SourceInfo { id: 9, name: "S".into(), kind, ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "T".into(), kind, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &chapters(n), 1).unwrap();
    st.load_from_db(&db);
    st.settings.setup_done = true;
    (db, st, m)
}

fn untouched(db: &MangaDb, m: &MangaItem) {
    for c in db.list_chapters(m.id).unwrap() {
        assert!(!c.read, "{} was marked read", c.name);
        assert_eq!((c.last_page_read, c.total_pages, c.position_ms), (0, 0, 0), "{} keeps no place", c.name);
    }
    assert_eq!(db.count_history(None).unwrap(), 0, "no history row");
    assert!(db.history_of_manga(m.id).unwrap().is_empty());
}

fn load_pages(st: &mut AppState, db: &MangaDb, url: &str) {
    let pages = (0..4).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, url, pages, None, 7, db);
    let r = st.reader.as_mut().unwrap();
    r.mode = ReaderMode::Ltr;
}

/// Reads the open chapter to the end card, goes on into the next chapter and reads to its end,
/// then leaves with Back.
fn read_two_chapters(st: &mut AppState, db: &MangaDb) {
    for _ in 0..6 {
        st.reader_step_page(1, 10, db);
    }
    let next = st.reader.as_ref().unwrap().chapters[st.reader.as_ref().unwrap().chapter_idx].url.clone();
    load_pages(st, db, &next);
    for _ in 0..6 {
        st.reader_step_page(1, 20, db);
    }
    st.handle_back(db);
}

fn open_manga_chapter(st: &mut AppState, db: &MangaDb, m: &MangaItem, at: usize) {
    st.open_manga_detail(m.clone(), db);
    let chs = db.list_chapters(m.id).unwrap();
    // Newest first: the next chapter to read is the one before in the list.
    let url = chs[at].url.clone();
    st.open_reader(st.detail_manga.clone().unwrap(), chs, at);
    load_pages(st, db, &url);
}

#[test]
fn reading_manga_to_the_end_in_incognito_leaves_no_trace() {
    let (db, mut st, m) = state_with(0, 8);
    st.settings.incognito_mode = true;
    open_manga_chapter(&mut st, &db, &m, 3);
    read_two_chapters(&mut st, &db);
    assert_ne!(st.screen, Screen::Reader);
    untouched(&db, &m);
    // The title page and its button show the same.
    assert!(st.detail_chapters.iter().all(|c| !c.read && c.last_page_read == 0));
}

#[test]
fn the_same_steps_are_recorded_with_incognito_off() {
    let (db, mut st, m) = state_with(0, 8);
    open_manga_chapter(&mut st, &db, &m, 3);
    read_two_chapters(&mut st, &db);
    assert!(db.list_chapters(m.id).unwrap().iter().any(|c| c.read));
    assert!(db.count_history(None).unwrap() > 0);
}

#[test]
fn the_first_open_after_switching_incognito_on_and_a_library_add_and_remove_between_reads_write_nothing() {
    let (db, mut st, m) = state_with(0, 8);
    // Switched on from More, as a person does.
    st.more_row_act(MoreRow::Incognito, &db);
    assert!(st.settings.incognito_mode);
    open_manga_chapter(&mut st, &db, &m, 0);
    for _ in 0..6 {
        st.reader_step_page(1, 10, &db);
    }
    st.handle_back(&db);
    // Added to the library, removed again, read another chapter.
    st.toggle_detail_library(&db);
    assert!(st.detail_manga.as_ref().unwrap().in_library);
    st.toggle_detail_library(&db);
    assert!(!st.detail_manga.as_ref().unwrap().in_library);
    let chs = db.list_chapters(m.id).unwrap();
    let url = chs[3].url.clone();
    st.open_reader(st.detail_manga.clone().unwrap(), chs, 3);
    load_pages(&mut st, &db, &url);
    for _ in 0..6 {
        st.reader_step_page(1, 30, &db);
    }
    st.handle_back(&db);
    untouched(&db, &m);
    // The window closing while the reader is open saves nothing either.
    st.open_reader(st.detail_manga.clone().unwrap(), db.list_chapters(m.id).unwrap(), 5);
    let url = db.list_chapters(m.id).unwrap()[5].url.clone();
    load_pages(&mut st, &db, &url);
    for _ in 0..3 {
        st.reader_step_page(1, 40, &db);
    }
    st.on_closing(&db);
    untouched(&db, &m);
}

#[test]
fn incognito_switched_on_with_the_reader_open_stops_the_writing_from_then_on() {
    let (db, mut st, m) = state_with(0, 8);
    open_manga_chapter(&mut st, &db, &m, 2);
    st.reader_step_page(1, 10, &db);
    let before = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.url == "/c6").unwrap();
    assert_eq!(before.last_page_read, 1, "recorded while Incognito was off");
    st.settings.incognito_mode = true;
    for _ in 0..8 {
        st.reader_step_page(1, 20, &db);
    }
    st.handle_back(&db);
    let after = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.url == "/c6").unwrap();
    assert_eq!((after.read, after.last_page_read), (false, 1), "nothing after the switch");
}

#[test]
fn watching_anime_in_incognito_leaves_no_trace() {
    let (db, mut st, m) = state_with(1, 6);
    st.settings.incognito_mode = true;
    st.open_manga_detail(m.clone(), &db);
    let eps = db.list_chapters(m.id).unwrap();
    st.open_reader(st.detail_manga.clone().unwrap(), eps, 2);
    {
        let p = st.player.as_mut().unwrap();
        p.loading = false;
        p.playing = true;
        p.started = true;
        p.position_ms = 1_400_000;
        p.duration_ms = 1_440_000;
    }
    st.player_progress(&db, false);
    st.player_progress(&db, true);
    st.on_playback_completed(&db);
    // On into the next episode, watched to its end too, then the player closes.
    {
        let p = st.player.as_mut().unwrap();
        p.loading = false;
        p.started = true;
        p.position_ms = 1_430_000;
        p.duration_ms = 1_440_000;
    }
    st.player_next_episode(&db);
    st.on_closing(&db);
    st.close_player(&db);
    untouched(&db, &m);
}

#[test]
fn the_same_watching_is_recorded_with_incognito_off() {
    let (db, mut st, m) = state_with(1, 6);
    st.open_manga_detail(m.clone(), &db);
    let eps = db.list_chapters(m.id).unwrap();
    st.open_reader(st.detail_manga.clone().unwrap(), eps, 2);
    {
        let p = st.player.as_mut().unwrap();
        p.loading = false;
        p.playing = true;
        p.started = true;
        p.position_ms = 1_400_000;
        p.duration_ms = 1_440_000;
    }
    st.close_player(&db);
    assert!(db.list_chapters(m.id).unwrap().iter().any(|c| c.read));
    assert!(db.count_history(None).unwrap() > 0);
}
