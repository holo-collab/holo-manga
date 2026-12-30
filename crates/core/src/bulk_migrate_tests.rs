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
fn ticked_manga_are_searched_in_bounded_parallel_batches() {
    let (_db, st, _) = started();
    assert_eq!(st.screen, Screen::BulkMigrate);
    let b = st.bulk.as_ref().unwrap();
    assert_eq!(b.items.len(), 2);
    let asked = searched(&st);
    assert_eq!(asked.len(), 4, "both manga searched concurrently across 2 other sources: {asked:?}");
    assert!(asked.iter().all(|(sid, _)| *sid != 5));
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
fn a_japanese_manga_is_searched_on_japanese_and_generic_sources() {
    let (_db, st) = one_manga(5, vec![lsrc(5, "ja"), lsrc(6, "ja"), lsrc(7, "en"), lsrc(8, "all"), lsrc(9, "none"), lsrc(10, "es")], &["en"]);
    assert_eq!(asked(&st), vec![6, 8, 9], "same language and generic sources included; en/es excluded");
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

#[test]
fn target_source_selection_and_priority_restricts_and_orders_both_bulk_and_manual_search() {
    let (db, mut st, olds) = state();
    st.sources.push(src(8, "Eight"));
    st.sources.push(src(9, "Nine"));

    // Configure targets via Screen::MigrateTargets: pick 8 then 6, move 6 up to #1 -> [6, 8].
    st.open_migrate_targets(MigrateTargetsNext::Configure);
    assert_eq!(st.screen, Screen::MigrateTargets);
    st.migrate_targets_toggle(8);
    st.migrate_targets_toggle(6);
    st.migrate_targets_move(1, true);
    assert_eq!(st.migrate_targets.as_ref().unwrap().selected, vec![6, 8]);
    st.confirm_migrate_targets(&db);
    assert_eq!(st.screen, Screen::MigrateSource);
    assert_eq!(st.settings.migrate_sources, vec![6, 8]);
    assert_eq!(db.load_settings().migrate_sources, vec![6, 8], "persisted to db");

    // Manual MigrateSearch only asks 6 and 8 (never 7 or 9), and keeps #1 (6) above #2 (8).
    st.cmds.clear();
    st.start_migrate_for_manga(olds[0].clone());
    let ids: Vec<i64> = st.migrate_results.iter().map(|g| g.source_id).collect();
    assert_eq!(ids, vec![6, 8], "only selected target sources in priority order");
    // Even if source 8 answers first, source 6 (#1) sorts above source 8 (#2) once both have items.
    let q = st.migrate_query.clone();
    st.on_global_search_loaded(8, &q, vec![hit(8, &q)], None);
    st.on_global_search_loaded(6, &q, vec![hit(6, &q)], None);
    let ordered: Vec<i64> = st.migrate_results.iter().map(|g| g.source_id).collect();
    assert_eq!(ordered, vec![6, 8], "priority #1 stays above #2 regardless of name or arrival");
    st.handle_back(&db);

    // Bulk migration respects priority: if #2 (8) returns an exact match first while #1 (6)
    // is still waiting, it waits for #1 so #1 wins when both match exactly.
    st.select_all_for_migrate();
    st.cmds.clear();
    st.start_bulk_migrate();
    let asked_ids: HashSet<i64> = searched(&st).into_iter().map(|(s, _)| s).collect();
    assert_eq!(asked_ids, HashSet::from([6, 8]), "bulk search never asks unselected sources 7/9");
    let first = st.bulk.as_ref().unwrap().items[0].old.title.clone();
    st.on_global_search_loaded(8, &first, vec![hit(8, &first)], None);
    assert_eq!(st.bulk.as_ref().unwrap().items[0].state, BulkState::Searching, "waits for higher-priority source #1");
    st.on_global_search_loaded(6, &first, vec![hit(6, &first)], None);
    assert!(
        matches!(&st.bulk.as_ref().unwrap().items[0].state, BulkState::Found { new, .. } if new.source_id == 6),
        "priority #1 wins over #2 even when #2 answered first"
    );
}

#[test]
fn bulk_migration_bounds_parallel_searches_and_chapter_moves() {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 1..=6 {
        let m = db.upsert_manga(&hit(5, &format!("Series {i}"))).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.sources = vec![src(5, "Old"), src(6, "Six")];
    st.migrate_source_id = 5;
    st.push_screen(Screen::MigrateSource);
    st.select_all_for_migrate();
    st.cmds.clear();
    st.start_bulk_migrate();

    // Only BULK_SEARCH_CONCURRENCY (4) items start searching; items 4 and 5 remain Waiting.
    let b = st.bulk.as_ref().unwrap();
    assert_eq!(b.active_searches.len(), BULK_SEARCH_CONCURRENCY);
    assert_eq!(searched(&st).len(), BULK_SEARCH_CONCURRENCY);
    assert_eq!(b.items[4].state, BulkState::Waiting);
    assert_eq!(b.items[5].state, BulkState::Waiting);

    // Finish all 6 searches (each completion immediately refills a waiting slot).
    for i in 0..6 {
        let q = st.bulk.as_ref().unwrap().items[i].old.title.clone();
        st.on_global_search_loaded(6, &q, vec![hit(6, &q)], None);
    }
    assert!(st.bulk.as_ref().unwrap().items.iter().all(|it| matches!(it.state, BulkState::Found { .. })));

    // Starting bulk migrate dispatches at most BULK_MIGRATE_CONCURRENCY (4) FetchChapters at once.
    st.cmds.clear();
    st.run_bulk_migrate(true, 1000, &db);
    let initial_fetches = st.cmds.iter().filter(|c| matches!(c, AppCmd::FetchChapters { .. })).count();
    assert_eq!(initial_fetches, BULK_MIGRATE_CONCURRENCY);
    assert_eq!(st.bulk.as_ref().unwrap().active_migrates(), BULK_MIGRATE_CONCURRENCY);
    assert_eq!(st.bulk.as_ref().unwrap().items[4].state, BulkState::Queued);
    assert_eq!(st.bulk.as_ref().unwrap().items[5].state, BulkState::Queued);

    // Completing one moving item immediately promotes a Queued item to Migrating.
    let first_url = st.bulk.as_ref().unwrap().items[0].target.as_ref().unwrap().url.clone();
    st.cmds.clear();
    st.on_chapters_loaded(6, &first_url, destination_chapters(), None, 2000, &db);
    assert_eq!(st.bulk.as_ref().unwrap().items[0].state, BulkState::Done);
    assert_eq!(st.bulk.as_ref().unwrap().items[4].state, BulkState::Migrating);
    assert_eq!(st.cmds.iter().filter(|c| matches!(c, AppCmd::FetchChapters { .. })).count(), 1);
}

#[test]
fn hold_click_and_right_click_preview_replacement_manga_detail_and_return_cleanly() {
    let (db, mut st, _) = started();
    st.bulk_pick(1);
    assert_eq!(st.screen, Screen::MigrateSearch);
    let q = st.migrate_query.clone();
    let cand = hit(6, "Frieren: Beyond Journey's End");
    st.on_global_search_loaded(6, &q, vec![cand.clone()], None);

    let y = st.header_bottom()
        + st.search_page_layout(true)
            .into_iter()
            .find(|r| matches!(r.2, SearchRow::Carousel(_)))
            .map(|r| r.0 + r.1 * 0.5)
            .unwrap();
    let x = st.search_card_x(0) + 20.0;

    // Hold-click (touch down -> wait >= LONG_PRESS_MS -> release) opens MangaDetail preview,
    // fetches fresh details & chapters, and does NOT trigger migration selection on release.
    st.cmds.clear();
    st.on_touch(0, x, y, 1_000, &db);
    assert!(st.long_press_pending());
    st.on_touch(2, x, y, 1_000 + LONG_PRESS_MS + 50, &db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().url, cand.url);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchMangaDetails { source_id: 6, .. })));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { source_id: 6, .. })));

    // Fresh chapters arriving populate the detail preview so the user can check update dates.
    let expected = destination_chapters().len();
    st.on_chapters_loaded(6, &cand.url, destination_chapters(), None, 2_000, &db);
    assert_eq!(st.detail_chapters.len(), expected);

    // Back returns directly to MigrateSearch with results and bulk.pick still intact!
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MigrateSearch);
    assert_eq!(st.bulk.as_ref().unwrap().pick, Some(1));
    assert!(!st.migrate_results.is_empty());

    // Desktop right-click also previews MangaDetail cleanly.
    assert!(st.on_secondary_click(x + st.side_frame(), y, &db));
    assert_eq!(st.screen, Screen::MangaDetail);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MigrateSearch);

    // Short tap still picks the replacement and returns to BulkMigrate!
    st.on_touch(0, x, y, 3_000, &db);
    st.on_touch(2, x, y, 3_050, &db);
    assert_eq!(st.screen, Screen::BulkMigrate);
    assert!(matches!(&st.bulk.as_ref().unwrap().items[1].state, BulkState::Found { new, .. } if new.url == cand.url));

    // Right-clicking the matched row on BulkMigrate also previews that replacement's MangaDetail.
    let row_y = st.header_bottom() + 1.5 * BULK_ROW_H * st.density;
    assert!(st.on_secondary_click(st.width * 0.7 + st.side_frame(), row_y, &db));
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().unwrap().url, cand.url);
}

#[test]
fn manual_pick_and_back_preserve_bulk_migrate_scroll_position() {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 1..=25 {
        let m = db.upsert_manga(&hit(5, &format!("Series {i:02}"))).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.sources = vec![src(5, "Old"), src(6, "Six")];
    st.migrate_source_id = 5;
    st.push_screen(Screen::MigrateSource);
    st.select_all_for_migrate();
    st.start_bulk_migrate();
    assert_eq!(st.screen, Screen::BulkMigrate);

    // Scroll far down the bulk list, then open item 14 for manual matching.
    st.scroll_y = 1420.0;
    st.max_scroll = 3600.0;
    st.bulk_pick(14);
    assert_eq!(st.screen, Screen::MigrateSearch);
    assert_eq!(st.scroll_y, 0.0);

    // Backing out without picking restores BulkMigrate at the exact scroll offset.
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::BulkMigrate);
    assert_eq!(st.scroll_y, 1420.0);
    assert!(st.max_scroll >= 1420.0);
    assert!(st.bulk.as_ref().unwrap().pick.is_none());

    // Open item 14 again, pick a replacement cover, and verify BulkMigrate stays at 1420.0.
    st.bulk_pick(14);
    assert_eq!(st.screen, Screen::MigrateSearch);
    let q = st.migrate_query.clone();
    st.on_global_search_loaded(6, &q, vec![hit(6, "Series 15 Alternate")], None);
    let y = st.header_bottom()
        + st.search_page_layout(true)
            .into_iter()
            .find(|r| matches!(r.2, SearchRow::Carousel(_)))
            .map(|r| r.0 + r.1 * 0.5)
            .unwrap();
    st.cmds.clear();
    st.handle_tap(st.search_card_x(0) + 20.0, y, 0, &db);
    assert_eq!(st.screen, Screen::BulkMigrate);
    assert_eq!(st.scroll_y, 1420.0, "manual pick must return to the same scroll position");
    assert!(st.max_scroll >= 1420.0);
    assert_eq!(st.bar_scroll, 1420.0);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CancelGlobalSearch)));
    assert!(matches!(
        &st.bulk.as_ref().unwrap().items[14].state,
        BulkState::Found { new, .. } if new.title == "Series 15 Alternate"
    ));
}

#[test]
fn accidental_back_asks_before_leaving_active_bulk_migration() {
    let (db, mut st, _) = state();
    st.back_stack = vec![(Screen::Main(MainTab::More), 0.0)];
    st.scroll_y = 320.0;
    st.select_all_for_migrate();
    st.start_bulk_migrate();
    assert_eq!(st.screen, Screen::BulkMigrate);
    st.scroll_y = 480.0;
    st.max_scroll = 1000.0;

    // Resolve one match so the session has concrete user progress.
    let q0 = st.bulk.as_ref().unwrap().items[0].old.title.clone();
    st.on_global_search_loaded(6, &q0, vec![hit(6, &q0)], None);

    // First accidental Back / edge-swipe opens the confirmation dialog and keeps everything intact.
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::BulkMigrate);
    assert!(st.bulk.is_some());
    assert_eq!(st.scroll_y, 480.0);
    assert!(!st.page_back_hint, "blocked Back must not leave page_back_hint armed");
    let dlg = st.history_dialog.as_ref().expect("confirmation dialog opened");
    assert_eq!(dlg.title, "Leave migration?");
    assert_eq!(dlg.confirm, Some(Confirm::LeaveBulkMigrate));

    // A second accidental Back only dismisses the dialog — never destroys the migration.
    st.handle_back(&db);
    assert!(st.history_dialog.is_none());
    assert_eq!(st.screen, Screen::BulkMigrate);
    assert!(st.bulk.is_some());
    assert_eq!(st.scroll_y, 480.0);

    // Re-tapping the owning More tab also opens the guard instead of wiping back_stack.
    st.switch_main_tab(MainTab::More, &db);
    assert_eq!(st.screen, Screen::BulkMigrate);
    assert!(st.history_dialog.as_ref().is_some_and(|d| d.confirm == Some(Confirm::LeaveBulkMigrate)));

    // Tapping Cancel dismisses the dialog and preserves the session.
    let (_, [cancel, _]) = st.history_dialog_rects().unwrap();
    st.handle_tap(cancel.x + cancel.w * 0.5, cancel.y + cancel.h * 0.5, 100, &db);
    assert!(st.history_dialog.is_none());
    assert_eq!(st.screen, Screen::BulkMigrate);
    assert!(st.bulk.is_some());
    assert_eq!(st.scroll_y, 480.0);

    // Explicitly confirming "Leave" clears self.bulk and returns to MigrateSource at its saved scroll.
    st.handle_back(&db);
    let (_, [_, leave]) = st.history_dialog_rects().unwrap();
    st.handle_tap(leave.x + leave.w * 0.5, leave.y + leave.h * 0.5, 200, &db);
    assert!(st.history_dialog.is_none());
    assert!(st.bulk.is_none());
    assert_eq!(st.screen, Screen::MigrateSource);
    assert_eq!(st.scroll_y, 320.0);
}

#[test]
fn finished_bulk_migration_leaves_without_confirmation_and_active_move_blocks_back() {
    let (db, mut st, _) = started();
    let titles: Vec<String> = st.bulk.as_ref().unwrap().items.iter().map(|i| i.old.title.clone()).collect();
    for t in &titles {
        st.on_global_search_loaded(6, t, vec![hit(6, t)], None);
        st.on_global_search_loaded(7, t, vec![], None);
    }

    // While actively migrating, Back is blocked with a toast (no leave dialog).
    st.run_bulk_migrate(true, 1000, &db);
    assert!(st.tab_switch_blocked());
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::BulkMigrate);
    assert!(st.history_dialog.is_none());
    assert!(st.toast_msg.contains("Wait until migration finishes"));

    // Finish moving every item -> all Done.
    for t in &titles {
        st.on_chapters_loaded(6, &format!("/6/{t}"), destination_chapters(), None, 2000, &db);
    }
    assert!(!st.bulk.as_ref().unwrap().needs_leave_confirm());

    // Now Back exits cleanly with a single press and no confirmation dialog.
    st.handle_back(&db);
    assert!(st.history_dialog.is_none());
    assert!(st.bulk.is_none());
    assert_eq!(st.screen, Screen::MigrateSource);
}

#[test]
fn title_match_handles_editions_articles_diacritics_without_matching_sequels() {
    assert!(title_match("Solo Leveling (Official)", "Solo Leveling") >= 0.98);
    assert!(title_match("Please Leave Me Alone - Web Novel", "Please Leave Me Alone") >= 0.98);
    assert!(title_match("[Colored] The Beginning After the End (Tapas)", "The Beginning After the End") >= 0.98);
    assert!(title_match("The Eminence in Shadow", "Eminence in Shadow") >= 0.95);
    assert_eq!(title_match("Omniscient Reader's Viewpoint", "Omniscient Readers Viewpoint"), 1.0);
    assert_eq!(title_match("Tōkyō Ghoul", "Tokyo Ghoul"), 1.0);
    assert_eq!(title_match("Spice & Wolf", "Spice and Wolf"), 1.0);
    assert!(title_match("Please Leave Me Alone", "Please Leave Me Alone Novel") >= 0.85);
    // Sequels and spin-offs must still stay below auto-match threshold.
    assert!(title_match("Solo Leveling", "Solo Leveling: Ragnarok") < 0.8);
    assert!(title_match("Solo Leveling", "Solo Leveling: Side Story") < 0.8);
    assert!(title_match("Overlord", "Overlord Season 2") < 0.8);
}

#[test]
fn stuck_bulk_search_resolves_via_grace_window_and_hard_timeout() {
    let db = MangaDb::open_in_memory().unwrap();
    for title in ["The Eminence in Shadow", "Unfindable Mystery Series"] {
        let m = db.upsert_manga(&hit(5, title)).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.clock_ms = 1_000_000;
    st.load_from_db(&db);
    st.sources = vec![src(5, "Old"), src(6, "Fast"), src(7, "Hung")];
    st.migrate_source_id = 5;
    st.select_all_for_migrate();
    st.start_bulk_migrate();

    // Item 0 gets a 0.95 match from source 6, while source 7 hangs and never replies.
    let q0 = st.bulk.as_ref().unwrap().items[0].old.title.clone();
    st.on_global_search_loaded(6, &q0, vec![hit(6, "Eminence in Shadow")], None);
    assert_eq!(st.bulk.as_ref().unwrap().items[0].state, BulkState::Searching);
    let wake = st.indicator_wake_ms().expect("grace wake scheduled");
    assert_eq!(wake, 1_000_000 + ui_bulk_migrate::BULK_MATCH_GRACE_MS);

    // Advancing past BULK_MATCH_GRACE_MS promotes item 0 immediately without waiting for hung source 7.
    assert!(st.tick_indicator(1_000_000 + ui_bulk_migrate::BULK_MATCH_GRACE_MS));
    assert!(matches!(
        &st.bulk.as_ref().unwrap().items[0].state,
        BulkState::Found { new, .. } if new.source_id == 6 && new.title == "Eminence in Shadow"
    ));

    // Item 1 never receives ANY reply from sources 6 or 7 -> hard timeout cleanly resolves it to NotFound.
    assert_eq!(st.bulk.as_ref().unwrap().items[1].state, BulkState::Searching);
    assert!(st.tick_indicator(1_000_000 + ui_bulk_migrate::BULK_SEARCH_TIMEOUT_MS));
    assert_eq!(st.bulk.as_ref().unwrap().items[1].state, BulkState::NotFound);
    assert!(st.bulk.as_ref().unwrap().active_searches.is_empty());
    assert!(st.bulk_search_wake_ms().is_none(), "no idle wakeups once searches finish");
}

#[test]
fn cached_third_party_meta_and_description_aliases_feed_migration_queries_offline() {
    let db = MangaDb::open_in_memory().unwrap();
    let m1 = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/5/frieren".into(),
            title: "Sousou no Frieren (Official)".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    db.put_third_party_meta(
        m1.id,
        &holo_track::TitleMetadata {
            anilist_id: 118586,
            title: "Frieren: Beyond Journey's End".into(),
            alt_titles: vec!["Frieren at the Funeral".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let m2 = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/5/slime".into(),
            title: "TenSura".into(),
            description: "Slime story.\nAlternative: That Time I Got Reincarnated as a Slime / Tensei shitara Slime Datta Ken".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    let mut st = AppState::new(3.0);
    assert!(!st.settings.third_party_metadata, "works offline even with opt-in off");
    st.load_from_db(&db);

    let q1 = st.migration_queries_for(&m1);
    assert_eq!(q1[0], "Sousou no Frieren (Official)");
    assert_eq!(q1[1], "Sousou no Frieren", "edition-stripped base queued next");
    assert!(q1.iter().any(|q| q == "Frieren: Beyond Journey's End"), "loaded from persisted third_party_meta: {q1:?}");

    let q2 = st.migration_queries_for(&m2);
    assert!(q2.iter().any(|q| q == "That Time I Got Reincarnated as a Slime"), "extracted from description: {q2:?}");
}

#[test]
fn opt_in_metadata_enriches_bulk_migration_both_via_raw_rescore_and_synonym_retry() {
    let db = MangaDb::open_in_memory().unwrap();
    let m_rescore = db.upsert_manga(&hit(5, "Sousou no Frieren")).unwrap();
    db.set_in_library(m_rescore.id, true, 0).unwrap();
    let m_retry = db.upsert_manga(&hit(5, "Tensei shitara Slime Datta Ken")).unwrap();
    db.set_in_library(m_retry.id, true, 0).unwrap();

    let mut st = AppState::new(3.0);
    st.settings.third_party_metadata = true;
    st.load_from_db(&db);
    st.settings.third_party_metadata = true;
    st.sources = vec![src(5, "Old"), src(6, "Six")];
    st.migrate_source_id = 5;
    st.select_all_for_migrate();
    st.cmds.clear();
    st.start_bulk_migrate();

    // Item 0 ("Sousou no Frieren"): source 6 returns the English title which didn't match raw string.
    st.cmds.clear();
    st.on_global_search_loaded(6, "Sousou no Frieren", vec![hit(6, "Frieren: Beyond Journey's End")], None);
    assert_eq!(st.bulk.as_ref().unwrap().items[0].state, BulkState::Searching, "waits for metadata enrichment");
    assert!(st.cmds.iter().any(|c| matches!(
        c,
        AppCmd::Tracking(holo_track::Job::FetchMigrateMeta { manga_id, .. }) if *manga_id == m_rescore.id
    )));

    // When metadata returns the official English title, item 0 immediately matches from raw_results with 0 extra searches!
    st.cmds.clear();
    st.on_tracking_event(
        holo_track::Event::MigrateMeta {
            manga_id: m_rescore.id,
            result: Ok(Some(holo_track::TitleMetadata {
                anilist_id: 118586,
                title: "Frieren: Beyond Journey's End".into(),
                alt_titles: vec!["Sousou no Frieren".into()],
                ..Default::default()
            })),
        },
        &db,
    );
    assert!(
        matches!(&st.bulk.as_ref().unwrap().items[0].state, BulkState::Found { new, .. } if new.title == "Frieren: Beyond Journey's End"),
        "raw candidate promoted instantly from metadata"
    );
    assert!(searched(&st).is_empty(), "zero extra source searches needed when raw candidate matched");

    // Item 1 ("Tensei shitara Slime Datta Ken"): source 6 returns empty -> triggers FetchMigrateMeta -> retries with English title!
    st.cmds.clear();
    st.on_global_search_loaded(6, "Tensei shitara Slime Datta Ken", vec![], None);
    assert!(st.cmds.iter().any(|c| matches!(
        c,
        AppCmd::Tracking(holo_track::Job::FetchMigrateMeta { manga_id, .. }) if *manga_id == m_retry.id
    )));
    st.cmds.clear();
    st.on_tracking_event(
        holo_track::Event::MigrateMeta {
            manga_id: m_retry.id,
            result: Ok(Some(holo_track::TitleMetadata {
                anilist_id: 86399,
                title: "That Time I Got Reincarnated as a Slime".into(),
                alt_titles: vec!["TenSura".into()],
                ..Default::default()
            })),
        },
        &db,
    );
    assert!(
        searched(&st).iter().any(|(sid, q)| *sid == 6 && q == "That Time I Got Reincarnated as a Slime"),
        "retries source 6 with metadata title: {:?}",
        searched(&st)
    );
    st.on_global_search_loaded(6, "That Time I Got Reincarnated as a Slime", vec![hit(6, "That Time I Got Reincarnated as a Slime")], None);
    assert!(matches!(
        &st.bulk.as_ref().unwrap().items[1].state,
        BulkState::Found { new, .. } if new.title == "That Time I Got Reincarnated as a Slime"
    ));
}

#[test]
fn private_or_opt_out_titles_never_emit_migrate_meta_requests() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut priv_m = hit(5, "Secret Title");
    priv_m.is_private = true;
    let priv_m = db.upsert_manga(&priv_m).unwrap();
    db.set_in_library(priv_m.id, true, 0).unwrap();

    let mut st = AppState::new(3.0);
    st.settings.third_party_metadata = true;
    st.sources = vec![src(5, "Old"), src(6, "Six")];
    st.cmds.clear();
    st.start_migrate_for_manga(priv_m);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::Tracking(holo_track::Job::FetchMigrateMeta { .. }))));
}

#[test]
fn migrate_targets_filters_by_language_nsfw_and_search_query_and_scoped_select_all() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.show_nsfw_sources = true;
    st.sources = vec![
        SourceInfo { id: 10, name: "MangaDex".into(), lang: "en".into(), base_url: "https://mangadex.org".into(), is_nsfw: false, ..Default::default() },
        SourceInfo { id: 11, name: "Bato".into(), lang: "en".into(), base_url: "https://bato.to".into(), is_nsfw: false, ..Default::default() },
        SourceInfo { id: 12, name: "AdultEN".into(), lang: "en".into(), base_url: "https://adult-en.example".into(), is_nsfw: true, ..Default::default() },
        SourceInfo { id: 13, name: "RawJP".into(), lang: "ja".into(), base_url: "https://rawjp.example".into(), is_nsfw: false, ..Default::default() },
        SourceInfo { id: 14, name: "AdultJP".into(), lang: "ja".into(), base_url: "https://adult-jp.example".into(), is_nsfw: true, ..Default::default() },
    ];
    st.open_migrate_targets(MigrateTargetsNext::Configure);
    assert_eq!(st.screen, Screen::MigrateTargets);
    assert!(st.migrate_targets_show_nsfw_chips());

    let visible_ids = |st: &AppState| -> Vec<i64> {
        st.migrate_targets_layout()
            .into_iter()
            .filter_map(|(_, _, r)| match r {
                MigrateTargetRow::Selected { source_id, .. } | MigrateTargetRow::Unselected { source_id } => Some(source_id),
                _ => None,
            })
            .collect()
    };

    // Initially all 5 sources are shown.
    assert_eq!(visible_ids(&st).len(), 5);
    assert_eq!(st.migrate_targets_lang_chip_label(), "Lang: All");

    // Tap Language chip -> opens Choice::MigrateTargetLang with All + English + Japanese.
    let chips = st.migrate_targets_filter_chips();
    assert_eq!(chips.len(), 4, "Language + All + SFW + NSFW");
    st.handle_tap(chips[0].0.x + chips[0].0.w * 0.5, chips[0].0.y + chips[0].0.h * 0.5, 100, &db);
    assert!(matches!(st.choice_menu, Some((Choice::MigrateTargetLang, _))));
    let (labels, cur) = st.choice_options(Choice::MigrateTargetLang);
    assert_eq!(cur, 0);
    let en_idx = labels.iter().position(|l| l.contains("English (EN)")).expect("English option present");
    st.apply_choice(Choice::MigrateTargetLang, en_idx, &db);
    st.choice_menu = None;
    assert_eq!(st.migrate_targets_lang_chip_label(), "Lang: EN");
    assert_eq!(visible_ids(&st), vec![12, 11, 10].into_iter().filter(|_| true).collect::<Vec<_>>().into_iter().filter(|id| visible_ids(&st).contains(id)).collect::<Vec<_>>());
    assert_eq!(visible_ids(&st).len(), 3);
    assert!(visible_ids(&st).iter().all(|id| [10, 11, 12].contains(id)));

    // Tap SFW chip -> hides AdultEN (12), leaving only MangaDex (10) & Bato (11).
    let chips = st.migrate_targets_filter_chips();
    st.handle_tap(chips[2].0.x + chips[2].0.w * 0.5, chips[2].0.y + chips[2].0.h * 0.5, 200, &db);
    let sfw_en = visible_ids(&st);
    assert_eq!(sfw_en.len(), 2);
    assert!(sfw_en.contains(&10) && sfw_en.contains(&11) && !sfw_en.contains(&12));

    // Tap "Select all" while filtered -> selects ONLY the 2 matching EN SFW sources!
    let quick = st.migrate_targets_quick_chips();
    st.handle_tap(quick[1].x + quick[1].w * 0.5, quick[1].y + quick[1].h * 0.5, 300, &db);
    let sel = st.migrate_targets.as_ref().unwrap().selected.clone();
    assert_eq!(sel.len(), 2);
    assert!(sel.contains(&10) && sel.contains(&11));

    // Tap NSFW chip -> shows only AdultEN (12) while preserving the 2 selected SFW sources!
    let chips = st.migrate_targets_filter_chips();
    st.handle_tap(chips[3].0.x + chips[3].0.w * 0.5, chips[3].0.y + chips[3].0.h * 0.5, 400, &db);
    assert_eq!(visible_ids(&st), vec![12]);
    assert_eq!(st.migrate_targets.as_ref().unwrap().selected.len(), 2);

    // Switch back to All languages + All content, then use SearchBar to filter by name/domain.
    st.set_migrate_targets_lang_filter(None);
    st.set_migrate_targets_nsfw_filter(MigrateNsfwFilter::All);
    let srect = st.migrate_targets_search_rect();
    st.handle_tap(srect.x + srect.w * 0.5, srect.y + srect.h * 0.5, 500, &db);
    assert!(st.search_active);
    st.on_inline_search_changed("rawjp".into());
    assert_eq!(visible_ids(&st), vec![13]);

    // Non-matching query yields Empty row cleanly.
    st.on_inline_search_changed("doesnotexist".into());
    assert!(st.migrate_targets_layout().iter().any(|(_, _, r)| matches!(r, MigrateTargetRow::Empty)));

    // Closing inline search keeps the SearchBar row visible with clear x button -> tap x restores all 5 sources.
    st.close_inline_search();
    let clr = st.migrate_targets_search_clear_rect().expect("clear button visible");
    st.handle_tap(clr.x + clr.w * 0.5, clr.y + clr.h * 0.5, 600, &db);
    assert_eq!(st.migrate_targets_query(), "");
    assert_eq!(visible_ids(&st).len(), 5);

    // Confirm saves the 2 EN SFW selected sources cleanly.
    st.confirm_migrate_targets(&db);
    assert_eq!(st.settings.migrate_sources.len(), 2);
    assert!(st.settings.migrate_sources.contains(&10) && st.settings.migrate_sources.contains(&11));
}

#[test]
fn cloudflare_detection_persists_with_ttl_tags_extensions_and_no_cf_filters_migration_targets() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2340.0;
    st.sources = vec![
        SourceInfo { id: 10, name: "CleanSite".into(), lang: "en".into(), base_url: "https://clean.example".into(), pkg_name: "p.clean".into(), ..Default::default() },
        SourceInfo { id: 11, name: "RepoTaggedCF".into(), lang: "en".into(), base_url: "https://tagged.example".into(), pkg_name: "p.tagged".into(), ..Default::default() },
        SourceInfo { id: 12, name: "RuntimeCF".into(), lang: "en".into(), base_url: "https://www.asuracomic.net".into(), pkg_name: "p.runtime".into(), ..Default::default() },
    ];
    st.repo_extensions = vec![
        RepoExtension { name: "CleanSite".into(), pkg: "p.clean".into(), lang: "en".into(), code: 1, installed_code: 1, source_ids: vec![10], ..Default::default() },
        RepoExtension { name: "RepoTaggedCF".into(), pkg: "p.tagged".into(), lang: "en".into(), code: 1, installed_code: 1, cloudflare: true, source_ids: vec![11], ..Default::default() },
        RepoExtension { name: "RuntimeCF".into(), pkg: "p.runtime".into(), lang: "en".into(), code: 1, installed_code: 1, source_ids: vec![12], ..Default::default() },
        RepoExtension { name: "UninstalledCF".into(), pkg: "p.uninst".into(), lang: "en".into(), code: 1, cloudflare: true, ..Default::default() },
    ];

    // Pre-install repo tag works immediately for both installed and uninstalled entries.
    assert!(!st.source_is_cloudflare(&st.sources[0]));
    assert!(st.source_is_cloudflare(&st.sources[1]));
    assert!(!st.source_is_cloudflare(&st.sources[2]));
    assert!(st.ext_is_cloudflare(&st.repo_extensions[1]));
    assert!(st.ext_is_cloudflare(&st.repo_extensions[3]));
    assert!(!st.ext_is_cloudflare(&st.repo_extensions[2]));

    // Runtime Cloudflare error marks host + pkg and persists across SQLite save/load.
    assert!(AppState::is_cloudflare_error("Cloudflare check needed"));
    assert!(AppState::is_cloudflare_error("HOLO_BROWSER_CHALLENGE \"https://www.asuracomic.net/\""));
    assert!(!AppState::is_cloudflare_error("No connection to the internet"));
    let t0 = 1_750_000_000i64;
    st.note_cloudflare_for_source_at(12, Some("https://www.asuracomic.net/manga/1"), t0);
    assert!(st.source_is_cloudflare_at(&st.sources[2], t0 + 10));
    assert!(st.ext_is_cloudflare_at(&st.repo_extensions[2], t0 + 10));
    // Persists through Settings DB round-trip.
    st.save_settings_if_changed(&db);
    let reloaded = db.load_settings();
    assert_eq!(reloaded.cloudflare_hosts.get("asuracomic.net").copied(), Some(t0));
    assert_eq!(reloaded.cloudflare_hosts.get("pkg:p.runtime").copied(), Some(t0));
    // Expires automatically after 30 days TTL.
    assert!(st.source_is_cloudflare_at(&st.sources[2], t0 + AppState::CLOUDFLARE_TTL_SECS - 1));
    assert!(!st.source_is_cloudflare_at(&st.sources[2], t0 + AppState::CLOUDFLARE_TTL_SECS + 1));

    // Use real wall-clock timestamp so live filter uses it too.
    st.note_cloudflare_error(12, "Cloudflare check needed");
    assert!(st.source_is_cloudflare(&st.sources[2]));

    // Open Migration Sources and verify "No CF" quick chip hides both CF sources (11 & 12).
    st.open_migrate_targets(MigrateTargetsNext::Configure);
    let visible_ids = |s: &AppState| -> Vec<i64> {
        s.migrate_targets_layout()
            .into_iter()
            .filter_map(|(_, _, r)| match r {
                MigrateTargetRow::Selected { source_id, .. } | MigrateTargetRow::Unselected { source_id } => Some(source_id),
                _ => None,
            })
            .collect()
    };
    assert_eq!(visible_ids(&st).len(), 3);
    let quick = st.migrate_targets_quick_chips();
    // Ensure all 4 quick chips stay within 360dp phone width cleanly!
    assert!(quick[3].x + quick[3].w <= 1080.0 - 12.0 * 3.0, "No CF chip must fit inside 360dp width: {:?}", quick[3]);
    // Tap "No CF" (index 3) -> only CleanSite (10) remains visible.
    st.handle_tap(quick[3].x + quick[3].w * 0.5, quick[3].y + quick[3].h * 0.5, 100, &db);
    assert!(st.migrate_targets.as_ref().unwrap().exclude_cloudflare);
    assert_eq!(visible_ids(&st), vec![10]);

    // Confirming with no individual selections while "No CF" is active saves only non-CF targets!
    st.confirm_migrate_targets(&db);
    assert_eq!(st.settings.migrate_sources, vec![10]);
}

#[test]
fn migrate_source_detects_duplicates_and_bulk_removes_without_touching_other_sources() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2160.0;
    st.load_from_db(&db);
    st.sources = vec![src(5, "Weeb Central"), src(6, "MangaDex")];

    let wc1 = db.upsert_manga(&hit(5, "Solo Leveling (Official)")).unwrap();
    let wc2 = db.upsert_manga(&hit(5, "Frieren")).unwrap();
    let wc3 = db.upsert_manga(&hit(5, "Not Migrated Yet")).unwrap();
    let md1 = db.upsert_manga(&hit(6, "Solo Leveling")).unwrap();
    let md2 = db.upsert_manga(&hit(6, "Frieren")).unwrap();
    for id in [wc1.id, wc2.id, wc3.id, md1.id, md2.id] {
        db.set_in_library(id, true, 0).unwrap();
    }
    st.reload_library(&db);
    st.push_screen(Screen::MigrateList);
    st.migrate_source_id = 5;
    st.migrate_source_name = "Weeb Central".into();
    st.push_screen(Screen::MigrateSource);

    // Detects exact + edition-tag-stripped duplicates on another source, ignoring unmigrated wc3.
    let dups = st.migrate_source_duplicate_ids();
    assert_eq!(dups, HashSet::from([wc1.id, wc2.id]));
    assert!(st.migrate_source_header_h() > MIGRATE_ALL_ROW_H * st.density);

    // Tapping the "Select duplicates" band ticks ONLY wc1 and wc2.
    let dup_y = st.header_bottom() + MIGRATE_ALL_ROW_H * st.density + 20.0 * st.density;
    st.handle_tap(120.0, dup_y, 100, &db);
    assert_eq!(st.migrate_selected, HashSet::from([wc1.id, wc2.id]));

    // Tapping Remove (left half of bottom bar) opens confirmation dialog.
    let bar_y = st.bulk_bar_top() + 30.0 * st.density;
    st.handle_tap(st.width * 0.25, bar_y, 200, &db);
    let dlg = st.history_dialog.clone().expect("confirmation dialog opened");
    assert!(dlg.title.contains("2 titles"), "title: {}", dlg.title);
    assert!(dlg.text.contains("Weeb Central"), "text: {}", dlg.text);
    let confirm = dlg.confirm.expect("Confirm::RemoveTitles");

    // Confirming removes ONLY wc1 & wc2, keeps md1, md2, and unmigrated wc3 intact!
    st.history_dialog = None;
    st.run_confirmed(confirm, &db);
    assert_eq!(st.screen, Screen::MigrateSource, "stays on MigrateSource while wc3 remains");
    assert!(st.migrate_selected.is_empty());
    let rem_ids: HashSet<i64> = db.list_library(None, "", 0).unwrap().into_iter().map(|m| m.id).collect();
    assert_eq!(rem_ids, HashSet::from([wc3.id, md1.id, md2.id]));
    assert!(st.migrate_source_duplicate_ids().is_empty());

    // Removing the last remaining Weeb Central title pops back cleanly to MigrateList!
    st.select_all_for_migrate();
    st.handle_tap(st.width * 0.25, bar_y, 300, &db);
    let confirm2 = st.history_dialog.take().unwrap().confirm.unwrap();
    st.run_confirmed(confirm2, &db);
    assert_eq!(st.screen, Screen::MigrateList);
    assert_eq!(db.list_library(None, "", 0).unwrap().len(), 2);
}

#[test]
fn migrate_targets_no_cf_respects_filters_drop_hidden_and_cancel_migrate_search() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.settings.show_nsfw_sources = true;
    st.sources = vec![
        SourceInfo { id: 10, name: "CleanEN".into(), lang: "en".into(), base_url: "https://clean-en.example".into(), is_nsfw: false, ..Default::default() },
        SourceInfo { id: 11, name: "CfEN".into(), lang: "en".into(), base_url: "https://cf-en.example".into(), is_nsfw: false, ..Default::default() },
        SourceInfo { id: 12, name: "CleanNsfwEN".into(), lang: "en".into(), base_url: "https://nsfw-en.example".into(), is_nsfw: true, ..Default::default() },
        SourceInfo { id: 13, name: "CleanJP".into(), lang: "ja".into(), base_url: "https://clean-jp.example".into(), is_nsfw: false, ..Default::default() },
        SourceInfo { id: 14, name: "CleanEN2".into(), lang: "en".into(), base_url: "https://clean-en2.example".into(), is_nsfw: false, ..Default::default() },
    ];
    st.repo_extensions = vec![
        RepoExtension { name: "CfEN".into(), pkg: "p.cf".into(), lang: "en".into(), code: 1, installed_code: 1, cloudflare: true, source_ids: vec![11], ..Default::default() },
    ];

    // 1. No CF + Lang: EN + SFW with empty selection must save ONLY EN SFW non-CF sources (10, 14) — never JP (13) or NSFW (12)!
    st.open_migrate_targets(MigrateTargetsNext::Configure);
    st.set_migrate_targets_lang_filter(Some("en".into()));
    st.set_migrate_targets_nsfw_filter(MigrateNsfwFilter::Sfw);
    st.toggle_migrate_targets_exclude_cloudflare();
    st.confirm_migrate_targets(&db);
    assert_eq!(st.settings.migrate_sources, vec![10, 14]);

    // 2. HiddenSelected banner appears when non-matching sources (12, 13) are selected alongside visible (10, 14),
    // visible Up/Down arrows swap visible items cleanly, and Drop hidden keeps only (10, 14).
    st.settings.migrate_sources = vec![13, 12, 10, 14];
    st.open_migrate_targets(MigrateTargetsNext::Configure);
    st.set_migrate_targets_lang_filter(Some("en".into()));
    st.set_migrate_targets_nsfw_filter(MigrateNsfwFilter::Sfw);
    let layout = st.migrate_targets_layout();
    assert!(layout.iter().any(|(_, _, r)| matches!(r, MigrateTargetRow::HiddenSelected(2))));

    // Moving rank 3 (CleanEN2) UP swaps with rank 2 (CleanEN), NOT hidden rank 1!
    st.migrate_targets_move(3, true);
    assert_eq!(st.migrate_targets.as_ref().unwrap().selected, vec![13, 12, 14, 10]);

    // Tap HiddenSelected row -> drops 13 & 12, keeps [14, 10]!
    let (hy, hh, _) = layout.iter().find(|(_, _, r)| matches!(r, MigrateTargetRow::HiddenSelected(_))).unwrap();
    st.handle_tap(st.width * 0.5, st.header_bottom() + hy + hh * 0.5, 100, &db);
    assert_eq!(st.migrate_targets.as_ref().unwrap().selected, vec![14, 10]);

    // Select all toggles off when all visible matching sources are already selected.
    st.toggle_migrate_targets_exclude_cloudflare(); // now visible matching = [10, 14], both selected!
    let quick = st.migrate_targets_quick_chips();
    st.handle_tap(quick[1].x + quick[1].w * 0.5, quick[1].y + quick[1].h * 0.5, 200, &db);
    assert!(st.migrate_targets.as_ref().unwrap().selected.is_empty());

    // 3. Leaving BulkMigrate emits CancelMigrateSearch immediately to kill queued bulk jobs!
    st.confirm_migrate_targets(&db);
    let m = db.upsert_manga(&hit(5, "Damedol")).unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
    st.reload_library(&db);
    st.migrate_source_id = 5;
    st.migrate_selected.insert(m.id);
    st.start_bulk_migrate();
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CancelMigrateSearch)));
    st.cmds.clear();
    st.run_confirmed(Confirm::LeaveBulkMigrate, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CancelMigrateSearch)));
}
