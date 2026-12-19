//! Linking a title by searching the list site from its sheet.

use super::*;
use crate::model::{TrackLink, TRACKER_COVERS_SOURCE_ID};
use holo_track::store::{self, Field, Wish};
use holo_track::trackers::{ANILIST, MYANIMELIST};
use holo_track::{Event, Found, Job, ListEntry, Media, Status};

fn page(kind: i32, desktop: bool) -> (MangaDb, AppState, MangaItem) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.desktop = desktop;
    st.width = if desktop { 1920.0 } else { 1080.0 };
    st.height = 2400.0;
    if desktop {
        st.set_window_width(st.width);
    }
    st.settings.select_tip_seen = true;
    let m = db
        .upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "Sousou no Frieren".into(), kind, in_library: true, ..Default::default() })
        .unwrap();
    let chs: Vec<ChapterItem> = (1..=8).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    st.open_manga_detail(m.clone(), &db);
    st.detail_loading = false;
    st.tracking.accounts.push(TrackerAccount { tracker: MYANIMELIST, name: "Holo Tester".into(), expired: false });
    st.cmds.clear();
    (db, st, m)
}

fn found(i: i64, on_list: bool) -> Found {
    Found { remote_id: 1000 + i, title: format!("Sousou no Frieren {i}"), cover_url: format!("https://img.example/{i}.jpg"), kind_word: "Manga".into(), year: Some(2020), total: 120, url: format!("https://myanimelist.net/manga/{}", 1000 + i), on_list, ..Default::default() }
}

/// Opens the sheet and taps Link: the search is open and has asked the worker.
fn searching(kind: i32, desktop: bool) -> (MangaDb, AppState, MangaItem) {
    let (db, mut st, m) = page(kind, desktop);
    let r = st.title_tracking_button().expect("the Tracking button");
    let x = r.x + 5.0 + st.side_frame();
    st.on_touch(0, x, r.y + r.h * 0.5, 100, &db);
    st.on_touch(2, x, r.y + r.h * 0.5, 130, &db);
    tap_row(&mut st, &db, "MyAnimeList");
    (db, st, m)
}

fn tap_row(st: &mut AppState, db: &MangaDb, name: &str) {
    let i = st.tracking_panel().unwrap().rows.iter().position(|r| r.name == name).unwrap_or_else(|| panic!("row {name}: {:?}", st.tracking_panel().unwrap().rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>()));
    let r = st.tracking_row_rect(i).unwrap();
    assert!(st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, db));
}

fn tap_at(st: &mut AppState, db: &MangaDb, i: usize) {
    let r = st.tracking_row_rect(i).unwrap();
    assert!(st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, db));
}

fn jobs(st: &mut AppState) -> Vec<Job> {
    st.take_cmds().into_iter().filter_map(|c| if let AppCmd::Tracking(j) = c { Some(j) } else { None }).collect()
}

fn wishes(db: &MangaDb) -> Vec<Wish> {
    store::queue_items(db.conn()).unwrap().into_iter().map(|i| i.wish).collect()
}

fn results(st: &mut AppState, db: &MangaDb, ticket: u64, list: Vec<Found>) {
    st.on_tracking_event(Event::Found { ticket, tracker: MYANIMELIST, results: Ok(list) }, db);
}

#[test]
fn search_starts_with_the_title() {
    let (_db, mut st, _) = searching(0, false);
    assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSearch);
    let search = jobs(&mut st).into_iter().find_map(|j| if let Job::Search { tracker, media, query, ticket } = j { Some((tracker, media, query, ticket)) } else { None }).expect("a search was asked for");
    assert_eq!(search, (MYANIMELIST, Media::Manga, "Sousou no Frieren".to_string(), 1));
    let p = st.tracking_panel().unwrap();
    assert_eq!(p.title, "Find on MyAnimeList");
    assert_eq!(p.rows[0].name, "Sousou no Frieren");
    assert!(p.rows[1].waiting && p.rows[1].name == "Searching\u{2026}");
}

#[test]
fn an_old_answer_is_ignored() {
    let (db, mut st, _) = searching(0, false);
    jobs(&mut st);
    tap_at(&mut st, &db, 0);
    let c = st.take_cmds();
    assert!(c.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRACK_SEARCH, title, hint, initial } if title == "Search MyAnimeList" && hint == "Name, or id:123" && initial == "Sousou no Frieren")), "{c:?}");
    st.on_prompt_result(PROMPT_TRACK_SEARCH, "frieren 2".into(), &db);
    let j = jobs(&mut st);
    assert!(j.iter().any(|j| matches!(j, Job::Search { ticket: 2, query, .. } if query == "frieren 2")), "{j:?}");
    results(&mut st, &db, 1, vec![found(1, false)]);
    assert!(st.tracking.search.as_ref().unwrap().results.is_none());
    results(&mut st, &db, 2, vec![found(1, false)]);
    assert!(st.tracking.search.as_ref().unwrap().results.is_some());
}

#[test]
fn result_rows_say_type_year_length_and_list() {
    let (db, mut st, _) = searching(0, false);
    results(&mut st, &db, 1, vec![found(1, true), Found { year: None, total: 0, on_list: false, ..found(2, false) }]);
    let p = st.tracking_panel().unwrap();
    assert_eq!(p.rows[1].sub, "Manga \u{b7} 2020 \u{b7} 120 chapters \u{b7} On your list");
    assert_eq!(p.rows[2].sub, "Manga");
    assert_eq!(p.rows[1].cover.as_deref(), Some("trk:1:1001"));
}

#[test]
fn anime_results_count_episodes() {
    let (db, mut st, _) = searching(1, false);
    results(&mut st, &db, 1, vec![Found { kind_word: "TV".into(), ..found(1, false) }]);
    assert_eq!(st.tracking_panel().unwrap().rows[1].sub, "TV \u{b7} 2020 \u{b7} 120 episodes");
}

#[test]
fn result_covers_come_through_the_cover_path_once() {
    let (db, mut st, _) = searching(0, false);
    results(&mut st, &db, 1, vec![found(1, false), found(2, false)]);
    st.cmds.clear();
    for (k, u) in st.tracking_cover_wants() {
        st.request_cover_if_needed(TRACKER_COVERS_SOURCE_ID, &k, &u);
    }
    for (k, u) in st.tracking_cover_wants() {
        st.request_cover_if_needed(TRACKER_COVERS_SOURCE_ID, &k, &u);
    }
    let asks: Vec<(i64, String)> = st.cmds.iter().filter_map(|c| if let AppCmd::FetchCoverImage { source_id, cover_key, .. } = c { Some((*source_id, cover_key.clone())) } else { None }).collect();
    assert_eq!(asks, vec![(TRACKER_COVERS_SOURCE_ID, "trk:1:1001".to_string()), (TRACKER_COVERS_SOURCE_ID, "trk:1:1002".to_string())]);
}

#[test]
fn nothing_is_fetched_while_signed_out() {
    let (db, mut st, _) = page(0, false);
    st.tracking.accounts.clear();
    assert!(st.tracking_cover_wants().is_empty());
    assert!(st.take_cmds().iter().all(|c| !matches!(c, AppCmd::FetchCoverImage { .. } | AppCmd::Tracking(_))));
    let _ = db;
}

fn look(st: &mut AppState, db: &MangaDb, i: usize) {
    tap_at(st, db, i);
}

#[test]
fn linking_an_entry_not_on_the_list_adds_it() {
    let (db, mut st, m) = searching(0, false);
    results(&mut st, &db, 1, vec![found(1, false)]);
    jobs(&mut st);
    look(&mut st, &db, 1);
    let j = jobs(&mut st);
    assert!(j.iter().any(|j| matches!(j, Job::Look { tracker: 1, manga_id, .. } if *manga_id == m.id)), "{j:?}");
    st.on_tracking_event(Event::Looked { manga_id: m.id, tracker: MYANIMELIST, found: found(1, false), entry: None }, &db);
    let l = store::get_link(db.conn(), m.id, MYANIMELIST).unwrap().unwrap();
    assert_eq!((l.remote_id, l.title.as_str(), l.total_chapters), (1001, "Sousou no Frieren 1", 120));
    let w = wishes(&db);
    assert_eq!((w[0].field, w[0].value, w[0].by_hand), (Field::Add, 0.0, false));
    assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackDetail, "the search closed, the new link's page opens");
    // With chapters 1..=5 read here the entry starts as Reading with that progress.
    let (db, mut st, m) = searching(0, false);
    let ids: Vec<i64> = db.list_chapters(m.id).unwrap().into_iter().filter(|c| c.chapter_number <= 5.0).map(|c| c.id).collect();
    db.set_chapters_read(&ids, true).unwrap();
    results(&mut st, &db, 1, vec![found(1, false)]);
    st.on_tracking_event(Event::Looked { manga_id: m.id, tracker: MYANIMELIST, found: found(1, false), entry: None }, &db);
    let w = wishes(&db);
    assert_eq!((w[0].field, w[0].value), (Field::Add, 5.0));
    let l = store::get_link(db.conn(), m.id, MYANIMELIST).unwrap().unwrap();
    assert_eq!(l.last_chapter_read, 5.0);
}

#[test]
fn linking_takes_the_lists_fields_and_pushes_higher_local_progress() {
    let (db, mut st, m) = searching(0, false);
    let ids: Vec<i64> = db.list_chapters(m.id).unwrap().into_iter().filter(|c| c.chapter_number <= 5.0).map(|c| c.id).collect();
    db.set_chapters_read(&ids, true).unwrap();
    results(&mut st, &db, 1, vec![found(1, true)]);
    let entry = ListEntry { entry_id: 77, progress: 3, total: 120, status: Some(Status::Reading), score: 8.0, start_ms: 1_700_000_000_000, finish_ms: 0, private: false, repeats: 0 };
    st.on_tracking_event(Event::Looked { manga_id: m.id, tracker: MYANIMELIST, found: found(1, true), entry: Some(entry) }, &db);
    let l = store::get_link(db.conn(), m.id, MYANIMELIST).unwrap().unwrap();
    assert_eq!((l.score, l.status, l.library_id, l.start_date), (8.0, 1, 77, 1_700_000_000_000));
    let w = wishes(&db);
    assert_eq!(w.len(), 1);
    assert_eq!((w[0].field, w[0].value, w[0].by_hand), (Field::Progress, 5.0, false));
}

#[test]
fn a_list_ahead_offers_marking_here_and_sends_nothing() {
    let (db, mut st, m) = searching(0, false);
    results(&mut st, &db, 1, vec![found(1, true)]);
    let entry = ListEntry { entry_id: 77, progress: 42, total: 120, status: Some(Status::Reading), ..Default::default() };
    st.on_tracking_event(Event::Looked { manga_id: m.id, tracker: MYANIMELIST, found: found(1, true), entry: Some(entry) }, &db);
    assert!(wishes(&db).is_empty());
    let names: Vec<String> = st.tracking_panel().unwrap().rows.iter().map(|r| r.name.clone()).collect();
    assert!(names.contains(&"Mark 1-42 read here too".to_string()), "{names:?}");
}

#[test]
fn nothing_found_says_so_in_three_words_and_a_failure_offers_try_again() {
    let (db, mut st, _) = searching(0, false);
    results(&mut st, &db, 1, vec![]);
    let p = st.tracking_panel().unwrap();
    assert_eq!(p.rows[1].name, "Nothing found");
    assert!(p.rows.iter().all(|r| r.act != Some(TrackingAct::Cancel)));
    st.on_tracking_event(Event::Found { ticket: 1, tracker: MYANIMELIST, results: Err("the site did not answer".into()) }, &db);
    let p = st.tracking_panel().unwrap();
    assert_eq!(p.rows[1].name, "Could not search: the site did not answer");
    assert!(p.rows[1].error);
    assert_eq!(p.rows[2].name, "Try again");
    jobs(&mut st);
    tap_at(&mut st, &db, 2);
    let j = jobs(&mut st);
    assert!(j.iter().any(|j| matches!(j, Job::Search { ticket: 2, .. })), "{j:?}");
}

#[test]
fn back_closes_the_search_and_leaves_the_sheet() {
    let (db, mut st, _) = searching(0, false);
    st.handle_back(&db);
    assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSheet);
    st.handle_back(&db);
    assert!(st.modal_shape().is_none());
}

#[test]
fn a_failed_look_says_why_and_stays_in_the_search() {
    let (db, mut st, m) = searching(0, false);
    results(&mut st, &db, 1, vec![found(1, false)]);
    look(&mut st, &db, 1);
    st.on_tracking_event(Event::LookFailed { manga_id: m.id, tracker: MYANIMELIST, why: "the site did not answer".into() }, &db);
    assert_eq!(st.modal_shape().unwrap().0, ModalKind::TrackSearch);
    assert!(st.tracking_panel().unwrap().rows[1].error);
    assert!(store::get_link(db.conn(), m.id, MYANIMELIST).unwrap().is_none());
}

#[test]
fn a_torrentio_title_links_with_no_addon_words() {
    // The add-on's titles are tracked like any other anime: no row of the sheet or search says add-on.
    let (db, mut st, _) = searching(1, false);
    results(&mut st, &db, 1, vec![found(1, false)]);
    for r in st.tracking_panel().unwrap().rows.iter() {
        let words = format!("{} {}", r.name, r.sub).to_lowercase();
        assert!(!words.contains("torrent") && !words.contains("add-on") && !words.contains("addon"), "{r:?}");
    }
    let _ = (db, TrackLink::default(), ANILIST);
}

// ---- linking a title that was read here: the site is brought up to what was read ----

/// A title whose chapters 1..=n carry no number from the source (only the name has it), all read.
fn volume_named_title(n: i32, kind: i32) -> (MangaDb, AppState, MangaItem) {
    let (db, st, m) = page(kind, false);
    let chs: Vec<ChapterItem> =
        (1..=n).rev().map(|k| ChapterItem { url: format!("/v{k}"), name: format!("Vol.{} Ch.{k}", 1 + k / 10), chapter_number: -1.0, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 200).unwrap();
    let ids: Vec<i64> = db.list_chapters(m.id).unwrap().into_iter().map(|c| c.id).collect();
    db.set_chapters_read(&ids, true).unwrap();
    (db, st, m)
}

fn looked(st: &mut AppState, db: &MangaDb, m: &MangaItem, entry: Option<ListEntry>, total: i32) {
    let mut f = found(1, entry.is_some());
    f.total = total;
    st.on_tracking_event(Event::Looked { manga_id: m.id, tracker: MYANIMELIST, found: f, entry }, db);
}

#[test]
fn chapters_numbered_only_in_their_names_count_when_linking_to_an_entry_behind() {
    let (db, mut st, m) = volume_named_title(106, 0);
    let entry = ListEntry { entry_id: 77, progress: 36, total: 106, status: Some(Status::Reading), start_ms: 1_700_000_000_000, ..Default::default() };
    looked(&mut st, &db, &m, Some(entry), 106);
    let w = wishes(&db);
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!((w[0].field, w[0].value), (Field::Progress, 106.0));
}

#[test]
fn chapters_numbered_only_in_their_names_count_when_linking_to_an_entry_not_on_the_list() {
    let (db, mut st, m) = volume_named_title(106, 0);
    looked(&mut st, &db, &m, None, 107);
    let w = wishes(&db);
    assert_eq!((w[0].field, w[0].value), (Field::Add, 106.0), "{w:?}");
    let l = store::get_link(db.conn(), m.id, MYANIMELIST).unwrap().unwrap();
    assert_eq!((l.last_chapter_read, l.status), (106.0, holo_track::status_code(MYANIMELIST, Status::Reading).unwrap()));
    assert_ne!(l.start_date, 0, "the start date waits too");
}

#[test]
fn an_anime_linked_with_episodes_watched_is_brought_up_too() {
    let (db, mut st, m) = volume_named_title(12, 1);
    st.on_tracking_event(Event::Looked { manga_id: m.id, tracker: ANILIST, found: found(1, true), entry: Some(ListEntry { entry_id: 9, progress: 3, total: 24, status: Some(Status::Planned), ..Default::default() }) }, &db);
    let w = wishes(&db);
    assert_eq!((w[0].field, w[0].value, w[0].media), (Field::Progress, 12.0, Media::Anime), "{w:?}");
}

#[test]
fn a_list_ahead_changes_nothing_here_and_sends_nothing_for_name_numbered_chapters() {
    let (db, mut st, m) = volume_named_title(36, 0);
    looked(&mut st, &db, &m, Some(ListEntry { entry_id: 7, progress: 50, total: 120, status: Some(Status::Reading), ..Default::default() }), 120);
    assert!(wishes(&db).is_empty());
    assert_eq!(db.list_chapters(m.id).unwrap().iter().filter(|c| c.read).count(), 36 + 8);
}

#[test]
fn a_local_number_above_the_sites_total_is_capped_and_the_sheet_shows_it_waiting() {
    let (db, mut st, m) = volume_named_title(109, 0);
    let entry = ListEntry { entry_id: 77, progress: 0, total: 107, status: Some(Status::Planned), ..Default::default() };
    looked(&mut st, &db, &m, Some(entry), 107);
    let w = wishes(&db);
    assert_eq!((w[0].field, w[0].value), (Field::Progress, 107.0), "{w:?}");
    let l = store::get_link(db.conn(), m.id, MYANIMELIST).unwrap().unwrap();
    assert_eq!(l.last_chapter_read, 107.0, "the sheet shows what waits");
}

#[test]
fn reading_a_volume_named_chapter_raises_the_site() {
    let (db, mut st, m) = volume_named_title(10, 0);
    let l = TrackLink { tracker_id: MYANIMELIST, remote_id: 1001, total_chapters: 120, last_chapter_read: 3.0, status: 1, ..Default::default() };
    store::save_link(db.conn(), m.id, &l).unwrap();
    let ch = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.name.ends_with("Ch.9")).unwrap();
    st.tracking_read(&m, AppState::tracking_number(&ch), &db);
    let w = wishes(&db);
    assert_eq!((w[0].field, w[0].value), (Field::Progress, 9.0), "{w:?}");
}
