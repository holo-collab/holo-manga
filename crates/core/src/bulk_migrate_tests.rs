//! Migrating many manga at once: tick them, each is searched on the other
//! sources in turn, the closest title is picked, then Copy or Migrate.

use super::*;

fn src(id: i64, name: &str) -> SourceInfo {
    SourceInfo { id, name: name.into(), lang: "en".into(), ..Default::default() }
}

fn hit(source: i64, title: &str) -> MangaItem {
    MangaItem { source_id: source, url: format!("/{source}/{title}"), title: title.into(), ..Default::default() }
}

/// Two library manga on old source 5; sources 6 and 7 to move to.
fn state() -> (MangaDb, AppState, Vec<MangaItem>) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut olds = Vec::new();
    for t in ["Solo Leveling", "Frieren"] {
        let m = db.upsert_manga(&hit(5, t)).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
        olds.push(db.get_manga_by_id(m.id).unwrap().unwrap());
    }
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.sources = vec![src(5, "Old"), src(6, "Six"), src(7, "Seven")];
    st.migrate_source_id = 5;
    st.migrate_source_name = "Old".into();
    st.push_screen(Screen::MigrateSource);
    st.cmds.clear();
    (db, st, olds)
}

fn searched(st: &AppState) -> Vec<(i64, String)> {
    st.cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::FetchMigrateMatch { source_id, query } => Some((*source_id, query.clone())),
            _ => None,
        })
        .collect()
}

fn started() -> (MangaDb, AppState, Vec<MangaItem>) {
    let (db, mut st, olds) = state();
    st.select_all_for_migrate();
    st.start_bulk_migrate();
    (db, st, olds)
}

#[test]
fn titles_that_differ_only_in_case_and_marks_match_fully() {
    assert_eq!(title_match("Solo Leveling", "solo leveling!"), 1.0);
    assert!(title_match("Solo Leveling", "Solo Leveling: Ragnarok") < 1.0);
    assert!(title_match("Solo Leveling", "Frieren") < 0.3);
}

#[test]
fn ticked_manga_are_searched_one_at_a_time_on_the_other_sources() {
    let (_db, st, _) = started();
    assert_eq!(st.screen, Screen::BulkMigrate);
    let b = st.bulk.as_ref().unwrap();
    assert_eq!(b.items.len(), 2);
    let first = b.items[0].old.title.clone();
    let asked = searched(&st);
    assert_eq!(asked.len(), 2, "one search per other source: {asked:?}");
    assert!(asked.iter().all(|(sid, q)| *sid != 5 && *q == first));
}

#[test]
fn the_closest_title_wins_and_the_next_manga_starts() {
    let (_db, mut st, _) = started();
    let q = st.bulk.as_ref().unwrap().items[0].old.title.clone();
    st.cmds.clear();
    st.on_global_search_loaded(6, &q, vec![hit(6, &format!("{q}: Side Story")), hit(6, "Other")], None);
    st.on_global_search_loaded(7, &q, vec![hit(7, &q)], None);
    let b = st.bulk.as_ref().unwrap();
    assert!(matches!(&b.items[0].state, BulkState::Found { new, .. } if new.source_id == 7 && new.title == q));
    let next = &b.items[1].old.title;
    assert!(searched(&st).iter().all(|(_, query)| query == next), "second manga searched next");
}

#[test]
fn nothing_close_is_marked_not_found() {
    let (_db, mut st, _) = started();
    let q = st.bulk.as_ref().unwrap().items[0].old.title.clone();
    st.on_global_search_loaded(6, &q, vec![hit(6, "Something Else Entirely")], None);
    st.on_global_search_loaded(7, &q, vec![], Some("Timed out after 20 s".into()));
    let b = st.bulk.as_ref().unwrap();
    assert_eq!(b.items[0].state, BulkState::NotFound);
    assert!(!b.items[0].include, "nothing to move");
}

#[test]
fn a_row_can_be_matched_by_hand() {
    let (db, mut st, _) = started();
    st.bulk_pick(1);
    assert_eq!(st.screen, Screen::MigrateSearch);
    let q = st.migrate_query.clone();
    st.on_global_search_loaded(6, &q, vec![hit(6, "Frieren: Beyond Journey's End")], None);
    let y = st.header_bottom()
        + st.search_page_layout(true).into_iter().find(|r| matches!(r.2, SearchRow::Carousel(_))).map(|r| r.0 + r.1 * 0.5).unwrap();
    st.handle_tap(st.search_card_x(0) + 20.0, y, 0, &db);
    assert_eq!(st.screen, Screen::BulkMigrate, "back to the list, no single-migrate sheet");
    assert!(st.migrate_confirm.is_none());
    let b = st.bulk.as_ref().unwrap();
    assert!(matches!(&b.items[1].state, BulkState::Found { new, .. } if new.title == "Frieren: Beyond Journey's End"));
    assert!(b.items[1].include);
}

#[test]
fn migrate_moves_the_ticked_ones_and_leaves_the_rest() {
    let (db, mut st, _) = started();
    let titles: Vec<String> = st.bulk.as_ref().unwrap().items.iter().map(|i| i.old.title.clone()).collect();
    let q0 = titles[0].clone();
    st.on_global_search_loaded(6, &q0, vec![hit(6, &q0)], None);
    st.on_global_search_loaded(7, &q0, vec![], None);
    let q1 = titles[1].clone();
    st.on_global_search_loaded(6, &q1, vec![hit(6, &q1)], None);
    st.on_global_search_loaded(7, &q1, vec![], None);
    st.toggle_bulk_include(1); // keep Frieren where it is
    st.cmds.clear();
    st.run_bulk_migrate(true, 1000, &db);
    let asked: Vec<String> = st
        .cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::FetchChapters { manga_url, .. } => Some(manga_url.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(asked, vec![format!("/6/{q0}")]);
    st.on_chapters_loaded(6, &format!("/6/{q0}"), destination_chapters(), None, 2000, &db);
    let b = st.bulk.as_ref().unwrap();
    assert_eq!(b.items[0].state, BulkState::Done);
    let lib: Vec<(i64, String)> = db.list_library(None, "", 0).unwrap().into_iter().map(|m| (m.source_id, m.title)).collect();
    assert!(lib.contains(&(6, q0.clone())), "{lib:?}");
    assert!(!lib.contains(&(5, q0.clone())), "old copy removed by Migrate");
    assert!(lib.contains(&(5, q1)), "unticked one stays");
}

#[test]
fn copy_keeps_the_old_one() {
    let (db, mut st, _) = started();
    let titles: Vec<String> = st.bulk.as_ref().unwrap().items.iter().map(|i| i.old.title.clone()).collect();
    let q0 = titles[0].clone();
    st.on_global_search_loaded(6, &q0, vec![hit(6, &q0)], None);
    st.on_global_search_loaded(7, &q0, vec![], None);
    st.toggle_bulk_include(1);
    st.run_bulk_migrate(false, 1000, &db);
    st.on_chapters_loaded(6, &format!("/6/{q0}"), destination_chapters(), None, 2000, &db);
    let lib: Vec<(i64, String)> = db.list_library(None, "", 0).unwrap().into_iter().map(|m| (m.source_id, m.title)).collect();
    assert!(lib.contains(&(6, q0.clone())) && lib.contains(&(5, q0)));
}

#[test]
fn an_exact_title_ends_the_search_for_that_manga_at_once() {
    let (_db, mut st, _) = started();
    let q = st.bulk.as_ref().unwrap().items[0].old.title.clone();
    st.on_global_search_loaded(7, &q, vec![hit(7, &q)], None);
    let b = st.bulk.as_ref().unwrap();
    assert!(matches!(&b.items[0].state, BulkState::Found { new, .. } if new.source_id == 7), "source 6 not waited for");
    assert_eq!(b.items[1].state, BulkState::Searching);
    st.on_global_search_loaded(6, &q, vec![hit(6, &q)], None);
    assert!(matches!(&st.bulk.as_ref().unwrap().items[0].state, BulkState::Found { new, .. } if new.source_id == 7), "a late answer changes nothing");
}

// ---- Language of the old source, and whole sources at once ----

fn lsrc(id: i64, lang: &str) -> SourceInfo {
    SourceInfo { id, name: format!("S{id}"), lang: lang.into(), ..Default::default() }
}

/// One manga on source `old`, with the given sources installed.
fn one_manga(old: i64, sources: Vec<SourceInfo>, langs: &[&str]) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let m = db.upsert_manga(&hit(old, "Kaiju")).unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.sources = sources;
    st.settings.source_langs = langs.iter().map(|l| l.to_string()).collect();
    st.migrate_source_id = old;
    st.select_all_for_migrate();
    st.cmds.clear();
    st.start_bulk_migrate();
    (db, st)
}

fn asked(st: &AppState) -> Vec<i64> {
    let mut v: Vec<i64> = searched(st).into_iter().map(|(s, _)| s).collect();
    v.sort();
    v
}

#[test]
fn a_japanese_manga_is_searched_on_japanese_sources_only() {
    let (_db, st) = one_manga(5, vec![lsrc(5, "ja"), lsrc(6, "ja"), lsrc(7, "en"), lsrc(8, "all")], &["en"]);
    assert_eq!(asked(&st), vec![6], "same language, whatever is ticked");
    let (_db, st) = one_manga(5, vec![lsrc(5, "ja"), lsrc(6, "ja"), lsrc(7, "en"), lsrc(8, "all")], &["en", "all"]);
    assert_eq!(asked(&st), vec![6, 8], "multi-language sources when ticked");
}

#[test]
fn a_multi_language_old_source_uses_the_ticked_languages() {
    let (_db, st) = one_manga(5, vec![lsrc(5, "all"), lsrc(6, "ja"), lsrc(7, "en"), lsrc(9, "ko")], &["en", "ko"]);
    assert_eq!(asked(&st), vec![7, 9]);
}

#[test]
fn an_uninstalled_source_takes_its_language_from_its_extension() {
    let db = MangaDb::open_in_memory().unwrap();
    let m = db.upsert_manga(&hit(42, "Kaiju")).unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    st.sources = vec![lsrc(6, "ja"), lsrc(7, "en")];
    st.repo_extensions =
        vec![RepoExtension { name: "Gone".into(), pkg: "x.gone".into(), lang: "ja".into(), source_ids: vec![42], ..Default::default() }];
    st.migrate_source_id = 42;
    st.select_all_for_migrate();
    st.start_bulk_migrate();
    assert_eq!(asked(&st), vec![6]);
}

#[test]
fn no_source_in_that_language_says_so() {
    let (_db, st) = one_manga(5, vec![lsrc(5, "ja"), lsrc(7, "en")], &["en"]);
    assert!(asked(&st).is_empty());
    let b = st.bulk.as_ref().unwrap();
    assert_eq!(b.items[0].state, BulkState::NoSources("ja".into()));
    assert!(!b.items[0].include);
}

#[test]
fn ticked_sources_move_all_their_manga() {
    let db = MangaDb::open_in_memory().unwrap();
    for (sid, t) in [(5, "A"), (5, "B"), (9, "C"), (11, "D")] {
        let m = db.upsert_manga(&hit(sid, t)).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.sources = vec![lsrc(5, "en"), lsrc(9, "en"), lsrc(11, "en"), lsrc(6, "en")];
    st.toggle_migrate_source_select(5);
    st.toggle_migrate_source_select(9);
    st.start_bulk_migrate_sources();
    assert_eq!(st.screen, Screen::BulkMigrate);
    let mut titles: Vec<String> = st.bulk.as_ref().unwrap().items.iter().map(|i| i.old.title.clone()).collect();
    titles.sort();
    assert_eq!(titles, vec!["A", "B", "C"]);
    assert!(st.migrate_sources_selected.is_empty());
}

#[test]
fn migration_takes_the_links_along_and_sends_nothing() {
    let (db, mut st, olds) = state();
    st.tracking.accounts.push(TrackerAccount { tracker: 2, name: "Holo Tester".into(), expired: false });
    for old in &olds {
        let l = crate::model::TrackLink { tracker_id: 2, remote_id: 1234, title: old.title.clone(), last_chapter_read: 7.0, ..Default::default() };
        holo_track::store::save_link(db.conn(), old.id, &l).unwrap();
    }
    st.select_all_for_migrate();
    st.start_bulk_migrate();
    let titles: Vec<String> = st.bulk.as_ref().unwrap().items.iter().map(|i| i.old.title.clone()).collect();
    for t in &titles {
        st.on_global_search_loaded(6, t, vec![hit(6, t)], None);
        st.on_global_search_loaded(7, t, vec![], None);
    }
    st.cmds.clear();
    st.run_bulk_migrate(true, 1000, &db);
    for t in &titles {
        st.on_chapters_loaded(6, &format!("/6/{t}"), destination_chapters(), None, 2000, &db);
    }
    let moved: Vec<MangaItem> = db.list_library(None, "", 0).unwrap().into_iter().filter(|m| m.source_id == 6).collect();
    assert_eq!(moved.len(), 2);
    for m in &moved {
        assert_eq!(db.list_tracks(m.id).unwrap().len(), 1, "{}", m.title);
    }
    assert!(!st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(_) | AppCmd::OpenInBrowser { .. } | AppCmd::ScheduleTrackingJob { .. })));
    assert_eq!(holo_track::store::waiting(db.conn()).unwrap(), 0);
}

// ---- self-hosted links follow a title only to the same extension ----

const KOMGA_PKG: &str = "eu.kanade.tachiyomi.extension.all.komga";

fn komga_source(id: i64, base: &str) -> SourceInfo {
    SourceInfo { id, name: format!("Komga {id}"), lang: "all".into(), pkg_name: KOMGA_PKG.into(), base_url: base.into(), ..Default::default() }
}

/// Migrates the first title from source 5 to source 6 with links: Komga, and AniList.
fn migrated_with_links(sources: Vec<SourceInfo>) -> (MangaDb, i64) {
    use holo_track::trackers::{ANILIST, KOMGA};
    let (db, mut st, olds) = started();
    st.sources = sources;
    let _ = olds;
    let old = st.bulk.as_ref().unwrap().items[0].old.clone();
    let l = |tracker, url: &str| crate::model::TrackLink { tracker_id: tracker, remote_id: 3, title: old.title.clone(), last_chapter_read: 12.0, tracking_url: url.into(), ..Default::default() };
    holo_track::store::save_link(db.conn(), old.id, &l(KOMGA, "http://old.test/api/v1/series/AA")).unwrap();
    holo_track::store::save_link(db.conn(), old.id, &l(ANILIST, "https://anilist.co/manga/3")).unwrap();
    let q = old.title.clone();
    st.on_global_search_loaded(6, &q, vec![hit(6, &q)], None);
    st.on_global_search_loaded(7, &q, vec![], None);
    st.toggle_bulk_include(1);
    st.run_bulk_migrate(true, 1000, &db);
    st.on_chapters_loaded(6, &format!("/6/{q}"), destination_chapters(), None, 2000, &db);
    let new = db.list_library(None, "", 0).unwrap().into_iter().find(|m| m.source_id == 6).unwrap();
    (db, new.id)
}

#[test]
fn migrating_to_another_komga_source_rewrites_the_link() {
    use holo_track::trackers::{ANILIST, KOMGA};
    let (db, new_id) = migrated_with_links(vec![src(5, "Old"), komga_source(6, "http://new.test"), src(7, "Seven")]);
    // The old source is not Komga here, so only the new one's ownership matters.
    let k = holo_track::store::get_link(db.conn(), new_id, KOMGA).unwrap().expect("the Komga link went along");
    assert!(k.tracking_url.starts_with("http://new.test/6/"), "the address is the new title's, on the new source: {}", k.tracking_url);
    assert_eq!(k.last_chapter_read, 12.0);
    assert!(holo_track::store::get_link(db.conn(), new_id, ANILIST).unwrap().is_some());
}

#[test]
fn migrating_away_from_komga_drops_only_that_link() {
    use holo_track::trackers::{ANILIST, KOMGA};
    let (db, new_id) = migrated_with_links(vec![komga_source(5, "http://old.test"), src(6, "Six"), src(7, "Seven")]);
    assert!(holo_track::store::get_link(db.conn(), new_id, KOMGA).unwrap().is_none(), "the new source is not Komga");
    assert!(holo_track::store::get_link(db.conn(), new_id, ANILIST).unwrap().is_some(), "the AniList link is kept");
}

fn destination_chapters() -> Vec<ChapterItem> {
    vec![ChapterItem { name: "Chapter 1".into(), url: "/read/1".into(), chapter_number: 1.0, ..Default::default() }]
}

#[test]
fn a_blank_destination_keeps_the_original_in_bulk_and_single_migration() {
    let (db, mut st, _) = started();
    let old = st.bulk.as_ref().unwrap().items[0].old.clone();
    let dest = hit(6, &old.title);
    st.on_global_search_loaded(6, &old.title, vec![dest.clone()], None);
    st.on_global_search_loaded(7, &old.title, vec![], None);
    st.toggle_bulk_include(1);
    st.run_bulk_migrate(true, 1000, &db);
    st.on_chapters_loaded(6, &dest.url, vec![], None, 2000, &db);
    assert!(matches!(st.bulk.as_ref().unwrap().items[0].state, BulkState::Failed(_)));
    assert!(db.get_manga_by_id(old.id).unwrap().unwrap().in_library);
    st.bulk = None;
    st.migrate_confirm = Some(MigrateConfirmState {
        old_manga: old.clone(), new_manga: dest.clone(), delete_old: true, ..Default::default()
    });
    st.on_chapters_loaded(6, &dest.url, vec![], None, 3000, &db);
    assert!(st.migrate_confirm.is_none());
    assert!(db.get_manga_by_id(old.id).unwrap().unwrap().in_library);
    assert_eq!(db.list_library(None, "", 0).unwrap().len(), 2);
}

#[test]
fn preview_checks_saved_progress_without_writing_and_cancel_keeps_the_original() {
    let (db, mut st, olds) = state();
    let old = olds[0].clone();
    let chapter = |n: i32, name: &str| ChapterItem {
        url: format!("/{name}/{n}"), name: name.into(), chapter_number: n as f32, ..Default::default()
    };
    db.sync_chapters(old.id, &[chapter(1, "One"), chapter(2, "Two"), chapter(3, "Three"), chapter(4, "Four")], 1).unwrap();
    for ch in db.list_chapters(old.id).unwrap() {
        db.set_chapter_read(ch.id, true).unwrap();
    }
    st.start_migrate_for_manga(old.clone());
    let dest = hit(6, &old.title);
    st.on_global_search_loaded(6, &old.title, vec![dest.clone()], None);
    let y = st.header_bottom() + st.search_page_layout(true).into_iter()
        .find(|r| matches!(r.2, SearchRow::Carousel(_))).map(|r| r.0 + r.1 * 0.5).unwrap();
    st.handle_tap(st.search_card_x(0) + 20.0, y, 0, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { source_id: 6, .. })));
    assert!(!st.migrate_confirm.as_ref().unwrap().delete_old);
    let chapters = vec![chapter(1, "First"), chapter(12, "Two"), chapter(3, "A"), chapter(3, "B")];
    st.on_chapters_loaded(6, &dest.url, chapters.clone(), None, 100, &db);
    let p = st.migrate_confirm.as_ref().unwrap().preview.as_ref().unwrap();
    assert_eq!((p.matched, p.uncertain, p.missing), (1, 2, 1));
    assert!(db.get_manga_by_source_url(6, &dest.url).unwrap().is_none());
    st.handle_back(&db);
    assert!(st.migrate_confirm.is_none());
    st.on_chapters_loaded(6, &dest.url, chapters, None, 110, &db);
    assert!(db.get_manga_by_source_url(6, &dest.url).unwrap().is_none());
    assert!(db.get_manga_by_id(old.id).unwrap().unwrap().in_library);
}

#[test]
fn adding_a_source_returns_to_the_prefilled_migration_search() {
    let (db, mut st, olds) = state();
    st.sources.truncate(1);
    st.start_migrate_for_manga(olds[0].clone());
    assert_eq!(st.search_text, olds[0].title);
    let b = st.migrate_add_source_button().unwrap();
    st.handle_tap(b.x + 5.0, b.y + 5.0, 100, &db);
    assert!(st.ext_page_open());
    st.sources.push(src(6, "New"));
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MigrateSearch);
    assert_eq!(st.search_text, olds[0].title);
    assert_eq!(st.migrate_results[0].source_id, 6);
    assert!(st.migrate_add_source_button().is_none());
}
