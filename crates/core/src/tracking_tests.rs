//! When the app sends updates to a list site: after reading, watching and Mark read, only while
//! a tracker is signed in, never in incognito, never for private titles, never lowering.

use super::media_bars_tests::player;
use super::*;
use holo_track::accounts::{Account, save_account};
use holo_track::store::{self, Field, LogResult};
use holo_track::trackers::{ANILIST, MYANIMELIST};
use crate::model::TrackLink;
use holo_track::{Event, Job, Token};

const T0: i64 = 1_700_000_000_000;

fn signed_in(st: &mut AppState) {
    st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired: false });
}

pub(super) fn link(tracker: i32, last: f32, offset: i32) -> TrackLink {
    TrackLink { tracker_id: tracker, remote_id: 1001, title: "Frieren".into(), last_chapter_read: last, episode_offset: offset, ..Default::default() }
}

/// A manga with chapters 1 to 10 (newest first) and an open reader on the chapter numbered `at`.
pub(super) fn reading(db: &MangaDb, private: bool, at: f32) -> (AppState, MangaItem) {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.clock_ms = T0 as u64;
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "Frieren".into(), is_private: private, in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> =
        (1..=10).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 1).unwrap();
    let mut list = db.list_chapters(m.id).unwrap();
    if at < 0.0 {
        list[0].chapter_number = at;
        list[0].name = "Oneshot".into();
    }
    let idx = if at < 0.0 { 0 } else { list.iter().position(|c| c.chapter_number == at).unwrap() };
    st.settings.reader_hint_seen = true;
    st.open_reader(m.clone(), list.clone(), idx);
    let url = list[idx].url.clone();
    let pages = (0..3).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, &url, pages, None, 1, db);
    st.cmds.clear();
    (st, m)
}

pub(super) fn finish_chapter(st: &mut AppState, db: &MangaDb) {
    st.reader.as_mut().unwrap().current_page = 2;
    st.save_reader_progress(5_000, db);
}

pub(super) fn tracking_cmds(st: &mut AppState) -> Vec<AppCmd> {
    st.take_cmds().into_iter().filter(|c| matches!(c, AppCmd::Tracking(_) | AppCmd::OpenInBrowser { .. } | AppCmd::ScheduleTrackingJob { .. })).collect()
}

fn wishes(db: &MangaDb) -> Vec<store::Wish> {
    store::queue_items(db.conn()).unwrap().into_iter().map(|i| i.wish).collect()
}

fn is_poke(c: &AppCmd) -> bool {
    matches!(c, AppCmd::Tracking(Job::Poke))
}

#[test]
fn signed_out_reading_watching_and_mark_read_emit_nothing() {
    let db = MangaDb::open_in_memory().unwrap();
    // Reader.
    let (mut st, m) = reading(&db, false, 5.0);
    store::save_link(db.conn(), m.id, &link(ANILIST, 1.0, 0)).unwrap();
    finish_chapter(&mut st, &db);
    assert!(tracking_cmds(&mut st).is_empty());
    // Mark all read on Updates, the tray and the selection bar.
    let chs = db.list_chapters(m.id).unwrap();
    st.updates = chs.iter().map(|c| UpdateEntry { manga_id: m.id, chapter_id: c.id, manga_title: "Frieren".into(), ..Default::default() }).collect();
    st.mark_updates_read(&db);
    st.undo_mark_read(&db);
    st.mark_titles_read(&[m.clone()], &db);
    st.detail_manga = Some(m.clone());
    st.detail_chapters = db.list_chapters(m.id).unwrap();
    let ids = st.detail_chapters.iter().map(|c| c.id).collect();
    st.chapter_selection = Some(ChapterSelection { ids, anchor: None, keep: false });
    st.run_selection_action(SelAction::MarkRead, &db);
    assert!(tracking_cmds(&mut st).is_empty());
    // The player.
    let (pdb, mut pst) = player(Look::Modern);
    let pm = pst.player.as_ref().unwrap().manga.clone();
    store::save_link(pdb.conn(), pm.id, &link(ANILIST, 0.0, 0)).unwrap();
    {
        let p = pst.player.as_mut().unwrap();
        p.started = true;
        p.position_ms = 1_440_000;
    }
    pst.player_progress(&pdb, false);
    assert!(tracking_cmds(&mut pst).is_empty());
    assert_eq!(store::waiting(db.conn()).unwrap(), 0);
    assert_eq!(store::waiting(pdb.conn()).unwrap(), 0);
}

#[test]
fn finishing_a_chapter_wishes_its_number() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = reading(&db, false, 9.0);
    signed_in(&mut st);
    store::save_link(db.conn(), m.id, &link(ANILIST, 8.0, 0)).unwrap();
    finish_chapter(&mut st, &db);
    let w = wishes(&db);
    assert_eq!(w.len(), 1);
    assert_eq!((w[0].field, w[0].value, w[0].by_hand, w[0].tracker, w[0].manga_id), (Field::Progress, 9.0, false, ANILIST, m.id));
    assert!(st.take_cmds().iter().any(is_poke));
    // Reading the same chapter again changes nothing more (it was already read).
    finish_chapter(&mut st, &db);
    assert!(!st.take_cmds().iter().any(is_poke));
}

#[test]
fn rereading_an_earlier_chapter_sends_nothing() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = reading(&db, false, 2.0);
    signed_in(&mut st);
    store::save_link(db.conn(), m.id, &link(ANILIST, 5.0, 0)).unwrap();
    finish_chapter(&mut st, &db);
    assert!(wishes(&db).is_empty());
}

#[test]
fn incognito_sends_nothing_automatically() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = reading(&db, false, 9.0);
    signed_in(&mut st);
    st.settings.incognito_mode = true;
    store::save_link(db.conn(), m.id, &link(ANILIST, 8.0, 0)).unwrap();
    finish_chapter(&mut st, &db);
    assert!(wishes(&db).is_empty());
    // Nor does Mark read.
    st.mark_titles_read(&[m.clone()], &db);
    assert!(wishes(&db).is_empty());
    assert!(tracking_cmds(&mut st).is_empty());
}

#[test]
fn private_titles_are_never_tracked() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = reading(&db, true, 9.0);
    signed_in(&mut st);
    store::save_link(db.conn(), m.id, &link(ANILIST, 8.0, 0)).unwrap();
    assert!(!st.tracking_sends_for(&m, &db));
    finish_chapter(&mut st, &db);
    st.mark_titles_read(&[m.clone()], &db);
    assert!(wishes(&db).is_empty());
}

#[test]
fn the_reading_switch_off_sends_nothing() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = reading(&db, false, 9.0);
    signed_in(&mut st);
    st.settings.tracking_after_reading = false;
    store::save_link(db.conn(), m.id, &link(ANILIST, 8.0, 0)).unwrap();
    finish_chapter(&mut st, &db);
    assert!(wishes(&db).is_empty());
}

#[test]
fn a_chapter_without_a_number_is_logged_as_skipped() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = reading(&db, false, -1.0);
    signed_in(&mut st);
    store::save_link(db.conn(), m.id, &link(ANILIST, 8.0, 0)).unwrap();
    finish_chapter(&mut st, &db);
    assert!(wishes(&db).is_empty());
    let rows = store::log_rows(db.conn(), 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].result, LogResult::Skipped);
    assert!(rows[0].what.contains("no number"), "{}", rows[0].what);
}

/// The player on an episode numbered `number`, linked to AniList with `last` and `offset`, and
/// tracking on; playback has reached the watched share.
fn watching(number: f32, last: f32, offset: i32) -> (MangaDb, AppState, MangaItem) {
    let (db, mut st) = player(Look::Modern);
    signed_in(&mut st);
    let m = st.player.as_ref().unwrap().manga.clone();
    store::save_link(db.conn(), m.id, &link(ANILIST, last, offset)).unwrap();
    let p = st.player.as_mut().unwrap();
    p.started = true;
    let idx = p.episode_idx;
    p.episodes[idx].chapter_number = number;
    p.position_ms = 1_440_000;
    p.duration_ms = 1_450_000;
    (db, st, m)
}

#[test]
fn watching_past_the_share_wishes_the_episode() {
    let (db, mut st, _) = watching(5.0, 4.0, 0);
    st.player_progress(&db, false);
    let w = wishes(&db);
    assert_eq!((w.len(), w[0].value, w[0].media), (1, 5.0, holo_track::Media::Anime));
    // It fires once: the next tick adds nothing.
    st.cmds.clear();
    st.player_progress(&db, true);
    assert!(!st.take_cmds().iter().any(is_poke));
}

#[test]
fn the_offset_turns_episode_thirteen_into_one() {
    let (db, mut st, _) = watching(13.0, 0.0, 12);
    st.player_progress(&db, false);
    let w = wishes(&db);
    assert_eq!((w.len(), w[0].value), (1, 1.0));
}

#[test]
fn half_episodes_never_move_progress() {
    let (db, mut st, _) = watching(12.5, 12.0, 0);
    st.player_progress(&db, false);
    assert!(wishes(&db).is_empty());
}

fn marking(db: &MangaDb, last: f32) -> (AppState, MangaItem) {
    let (mut st, m) = reading(db, false, 1.0);
    signed_in(&mut st);
    store::save_link(db.conn(), m.id, &link(ANILIST, last, 0)).unwrap();
    st.cmds.clear();
    (st, m)
}

#[test]
fn mark_all_read_waits_for_its_message_and_undo_drops_it() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = marking(&db, 0.0);
    let chs = db.list_chapters(m.id).unwrap();
    st.updates = chs.iter().map(|c| UpdateEntry { manga_id: m.id, chapter_id: c.id, manga_title: "Frieren".into(), ..Default::default() }).collect();
    st.mark_updates_read(&db);
    let w = wishes(&db);
    assert_eq!((w.len(), w[0].value), (1, 10.0));
    let hold = AppState::toast_secs("Marked 10 chapters as read").max(8) as i64 * 1000;
    assert_eq!(w[0].not_before_ms, T0 + hold);
    st.undo_mark_read(&db);
    assert_eq!(store::waiting(db.conn()).unwrap(), 0);
}

#[test]
fn undoing_mark_all_read_keeps_the_chapter_read_a_moment_before() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = marking(&db, 0.0);
    // Chapter 3 was read first and is waiting.
    st.tracking_read(&m, 3.0, &db);
    let chs = db.list_chapters(m.id).unwrap();
    st.updates = chs.iter().map(|c| UpdateEntry { manga_id: m.id, chapter_id: c.id, manga_title: "Frieren".into(), ..Default::default() }).collect();
    st.mark_updates_read(&db);
    st.undo_mark_read(&db);
    let w = wishes(&db);
    assert_eq!((w.len(), w[0].value, w[0].not_before_ms), (1, 3.0, 0));
}

#[test]
fn mark_read_from_the_tray_sends_the_highest_number_at_once() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = marking(&db, 0.0);
    st.mark_titles_read(&[m.clone()], &db);
    let w = wishes(&db);
    assert_eq!((w.len(), w[0].value), (1, 10.0));
    assert!(w[0].not_before_ms <= T0);
    assert!(st.take_cmds().iter().any(is_poke));
}

#[test]
fn mark_read_from_the_selection_bar_sends_the_highest_picked() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = marking(&db, 0.0);
    st.detail_manga = Some(m.clone());
    st.detail_chapters = db.list_chapters(m.id).unwrap();
    let ids = st.detail_chapters.iter().filter(|c| c.chapter_number <= 4.0).map(|c| c.id).collect();
    st.chapter_selection = Some(ChapterSelection { ids, anchor: None, keep: false });
    st.run_selection_action(SelAction::MarkRead, &db);
    let w = wishes(&db);
    assert_eq!((w.len(), w[0].value), (1, 4.0));
}

#[test]
fn mark_read_rule_never_sends_nothing() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = marking(&db, 0.0);
    st.settings.tracking_after_mark_read = false;
    st.mark_titles_read(&[m.clone()], &db);
    assert!(wishes(&db).is_empty());
    // Reading is its own switch and still goes.
    st.tracking_read(&m, 2.0, &db);
    assert_eq!(wishes(&db).len(), 1);
}

#[test]
fn mark_unread_sends_nothing() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = marking(&db, 0.0);
    st.detail_manga = Some(m.clone());
    st.detail_chapters = db.list_chapters(m.id).unwrap();
    let ids = st.detail_chapters.iter().map(|c| c.id).collect();
    st.chapter_selection = Some(ChapterSelection { ids, anchor: None, keep: false });
    st.run_selection_action(SelAction::MarkUnread, &db);
    assert!(wishes(&db).is_empty());
    assert!(tracking_cmds(&mut st).is_empty());
}

#[test]
fn a_title_linked_only_to_an_expired_tracker_sends_nothing() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = reading(&db, false, 9.0);
    st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "x".into(), expired: true });
    store::save_link(db.conn(), m.id, &link(ANILIST, 8.0, 0)).unwrap();
    assert!(!st.tracking_sends_for(&m, &db));
    finish_chapter(&mut st, &db);
    assert!(wishes(&db).is_empty());
}

#[test]
fn a_title_linked_to_a_site_that_is_not_signed_in_sends_nothing() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = reading(&db, false, 9.0);
    signed_in(&mut st);
    store::save_link(db.conn(), m.id, &link(MYANIMELIST, 8.0, 0)).unwrap();
    finish_chapter(&mut st, &db);
    assert!(wishes(&db).is_empty());
}

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("holo-tracking-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn start_reports_sign_in_without_starting_anything() {
    let dir = temp("start");
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.on_tracking_start(&dir, vec![], &db);
    assert!(!st.tracking_on());
    assert!(st.take_cmds().is_empty());
    // Even with an update waiting, nothing starts while nobody is signed in.
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "Frieren".into(), ..Default::default() }).unwrap();
    let w = store::Wish {
        manga_id: m.id,
        tracker: ANILIST,
        media: holo_track::Media::Manga,
        field: Field::Progress,
        value: 3.0,
        by_hand: false,
        title: "Frieren".into(),
        not_before_ms: 0,
        first_read_ms: 0,
        tz_offset_ms: 0,
    };
    store::put_wish(db.conn(), &w, T0).unwrap();
    st.on_tracking_start(&dir, vec![], &db);
    assert!(st.take_cmds().is_empty());
    // With an account file, it is on and asks for the worker and the phone job.
    save_account(&dir, &Account { tracker: ANILIST, token: Token::new("tok".into()), renew: None, expires_ms: 0, expired: false, user: String::new(), client: None }).unwrap();
    db.set_setting("tracking_name_2", "Holo Tester").unwrap();
    st.on_tracking_start(&dir, vec![ANILIST], &db);
    assert!(st.tracking_on());
    assert_eq!(st.tracking.accounts[0].name, "Holo Tester");
    let cmds = st.take_cmds();
    assert_eq!(cmds.len(), 2, "{cmds:?}");
    assert!(matches!(cmds[0], AppCmd::Tracking(Job::Poke)));
    assert!(matches!(cmds[1], AppCmd::ScheduleTrackingJob { on: true }));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_return_with_no_sign_in_going_is_dropped() {
    let mut st = AppState::new(3.0);
    st.on_tracking_return("holomanga://anilist-auth#access_token=x".into());
    assert!(st.take_cmds().is_empty());
    st.tracking.signing_in = Some(ANILIST);
    st.on_tracking_return("holomanga://anilist-auth#access_token=x".into());
    let cmds = st.take_cmds();
    assert!(matches!(cmds.as_slice(), [AppCmd::Tracking(Job::Returned { .. })]), "{cmds:?}");
    assert!(!format!("{cmds:?}").contains("access_token"), "the address is never printed");
}

#[test]
fn the_workers_news_is_taken_in() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.on_tracking_event(Event::SignedIn { tracker: ANILIST, name: "Holo Tester".into(), score: holo_track::ScoreFormat::Point100 }, &db);
    assert!(st.tracking_on());
    assert_eq!(db.get_setting("tracking_name_2").as_deref(), Some("Holo Tester"));
    assert_eq!(db.get_setting("tracking_score_2").as_deref(), Some("Point100"));
    assert_eq!(st.toast_msg, "Signed in to AniList as Holo Tester");
    st.on_tracking_event(Event::NeedsSignIn { tracker: ANILIST }, &db);
    assert!(st.tracking.accounts[0].expired);
    st.cmds.clear();
    st.on_tracking_event(Event::Waiting { count: 3 }, &db);
    st.on_tracking_event(Event::Waiting { count: 3 }, &db);
    let cmds = st.take_cmds();
    assert!(matches!(cmds.as_slice(), [AppCmd::ScheduleTrackingJob { on: true }]), "{cmds:?}");
    st.on_tracking_event(Event::OpenAddress { tracker: ANILIST, address: Token::new("https://x/?state=s".into()) }, &db);
    let cmds = st.take_cmds();
    assert!(matches!(&cmds[..], [AppCmd::OpenInBrowser { url }] if url.0 == "https://x/?state=s"));
    assert!(!format!("{cmds:?}").contains("state=s"));
    st.on_tracking_event(Event::SignedOut { tracker: ANILIST, dropped: 3 }, &db);
    assert!(!st.tracking_on());
    assert_eq!(st.toast_msg, "Signed out of AniList. 3 waiting updates dropped");
}

#[test]
fn tracking_settings_round_trip() {
    let db = MangaDb::open_in_memory().unwrap();
    let s = db.load_settings();
    assert_eq!((s.tracking_after_reading, s.tracking_after_mark_read, s.tracking_backup_sign_ins), (true, true, false));
    let mut s = s;
    s.tracking_after_reading = false;
    s.tracking_after_mark_read = false;
    s.tracking_backup_sign_ins = true;
    db.save_settings(&s).unwrap();
    let s = db.load_settings();
    assert_eq!((s.tracking_after_reading, s.tracking_after_mark_read, s.tracking_backup_sign_ins), (false, false, true));
}

#[test]
fn restoring_sends_nothing() {
    // A library with a linked title, saved as a backup.
    let src = MangaDb::open_in_memory().unwrap();
    let m = src.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "Frieren".into(), in_library: true, ..Default::default() }).unwrap();
    src.set_in_library(m.id, true, 0).unwrap();
    store::save_link(src.conn(), m.id, &link(ANILIST, 30.0, 0)).unwrap();
    let path = std::env::temp_dir().join(format!("holo-tracking-restore-{}.tachibk", std::process::id()));
    crate::backup::create_tachibk_file(&src, &path).unwrap();
    // Restored on a device that is signed in, onto a title that is further behind.
    let mut db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    signed_in(&mut st);
    st.restore_backup(&mut db, &path, false);
    let _ = std::fs::remove_file(&path);
    let restored = db.list_library(None, "", 0).unwrap();
    assert_eq!(db.list_tracks(restored[0].id).unwrap().len(), 1, "the link came back");
    assert!(tracking_cmds(&mut st).is_empty());
    assert_eq!(store::waiting(db.conn()).unwrap(), 0);
}

#[test]
fn a_link_to_a_tracker_this_app_does_not_know_is_kept_and_never_used() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, m) = reading(&db, false, 9.0);
    signed_in(&mut st);
    store::save_link(db.conn(), m.id, &link(987_654, 1.0, 0)).unwrap();
    assert!(!st.tracking_sends_for(&m, &db));
    finish_chapter(&mut st, &db);
    assert!(wishes(&db).is_empty());
    assert_eq!(db.list_tracks(m.id).unwrap().len(), 1, "it stays as data");
}

#[test]
fn a_run_with_no_window_may_schedule_the_job_but_never_opens_a_browser() {
    assert!(AppCmd::ScheduleTrackingJob { on: true }.needed_in_background());
    assert!(AppCmd::ScheduleTrackingJob { on: false }.needed_in_background());
    assert!(!AppCmd::OpenInBrowser { url: Secret("https://x".into()) }.needed_in_background());
    // The worker is the engine's own business, not a window's.
    assert!(!AppCmd::Tracking(Job::Poke).needed_in_background());
}

// ---- self-hosted: a title joins the library ----

fn komga_world(switch_on: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.sources = vec![
        SourceInfo { id: 42, name: "Komga".into(), lang: "all".into(), pkg_name: "eu.kanade.tachiyomi.extension.all.komga".into(), base_url: "http://k.test".into(), ..Default::default() },
        SourceInfo { id: 9, name: "Other".into(), lang: "en".into(), ..Default::default() },
    ];
    if switch_on {
        st.tracking.accounts.push(TrackerAccount { tracker: holo_track::trackers::KOMGA, name: String::new(), expired: false });
    }
    (db, st)
}

fn matches_asked(st: &mut AppState) -> Vec<(i64, i32)> {
    st.take_cmds().into_iter().filter_map(|c| if let AppCmd::Tracking(Job::MatchExtension { manga_id, tracker }) = c { Some((manga_id, tracker)) } else { None }).collect()
}

#[test]
fn adding_a_komga_title_to_the_library_links_it() {
    use holo_track::trackers::KOMGA;
    let (db, mut st) = komga_world(true);
    let m = db.upsert_manga(&MangaItem { source_id: 42, url: "http://k.test/api/v1/series/0A1".into(), title: "Berserk".into(), ..Default::default() }).unwrap();
    st.open_manga_detail(m.clone(), &db);
    st.detail_loading = false;
    st.cmds.clear();
    st.toggle_detail_library(&db);
    assert_eq!(matches_asked(&mut st), vec![(m.id, KOMGA)], "one match, for the extension it belongs to");
    // Taking it out of the library asks nothing.
    st.toggle_detail_library(&db);
    assert!(matches_asked(&mut st).is_empty());
    // A title already linked is not matched again.
    store::save_link(db.conn(), m.id, &TrackLink { tracker_id: KOMGA, remote_id: 0, title: "Berserk".into(), tracking_url: "http://k.test/api/v1/series/0A1".into(), ..Default::default() }).unwrap();
    st.toggle_detail_library(&db);
    assert!(matches_asked(&mut st).is_empty());
}

#[test]
fn a_title_from_another_source_gets_no_match() {
    let (db, mut st) = komga_world(true);
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/x".into(), title: "Frieren".into(), ..Default::default() }).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.cmds.clear();
    st.toggle_detail_library(&db);
    assert!(matches_asked(&mut st).is_empty());
    // With the switch off a Komga title asks nothing either.
    let (db, mut st) = komga_world(false);
    let m = db.upsert_manga(&MangaItem { source_id: 42, url: "/api/v1/series/1".into(), title: "Berserk".into(), ..Default::default() }).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.cmds.clear();
    st.toggle_detail_library(&db);
    assert!(st.take_cmds().iter().all(|c| !matches!(c, AppCmd::Tracking(_))));
}

#[test]
fn a_looked_title_saves_its_address_and_progress_and_asks_for_no_add() {
    use holo_track::trackers::KOMGA;
    let (db, mut st) = komga_world(true);
    let m = db.upsert_manga(&MangaItem { source_id: 42, url: "/api/v1/series/0A1".into(), title: "Berserk".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=5).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 1).unwrap();
    let first = db.list_chapters(m.id).unwrap().into_iter().filter(|c| c.chapter_number <= 2.0).map(|c| c.id).collect::<Vec<_>>();
    db.set_chapters_read(&first, true).unwrap();
    let found = holo_track::Found { remote_id: 0, title: "Berserk".into(), url: "/api/v1/series/0A1".into(), total: 5, ..Default::default() };
    let entry = holo_track::ListEntry { progress: 1, total: 5, status: Some(holo_track::Status::Reading), ..Default::default() };
    st.on_tracking_event(Event::Looked { manga_id: m.id, tracker: KOMGA, found, entry: Some(entry) }, &db);
    let l = store::get_link(db.conn(), m.id, KOMGA).unwrap().unwrap();
    assert_eq!(l.tracking_url, "http://k.test/api/v1/series/0A1", "a short address is made whole with the source's own");
    assert_eq!((l.total_chapters, l.last_chapter_read), (5, 2.0), "the server is behind: what waits shows");
    let w = wishes(&db);
    assert_eq!(w.len(), 1);
    assert_eq!((w[0].tracker, w[0].field, w[0].value), (KOMGA, Field::Progress, 2.0), "progress only: no add");
}

// ---- sign-ins in backups ----

fn signed_in_with_file(st: &mut AppState, db: &MangaDb, token: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("holo-bk-signins-{}-{}", std::process::id(), token));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    save_account(&dir, &Account { tracker: ANILIST, token: Token::new(token.into()), renew: None, expires_ms: 0, expired: false, user: String::new(), client: None }).unwrap();
    st.on_tracking_start(&dir, vec![ANILIST], db);
    dir
}

fn one_title(db: &MangaDb) {
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "Frieren".into(), in_library: true, ..Default::default() }).unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
}

fn bytes_hold(path: &std::path::Path, needle: &str) -> bool {
    use std::io::Read;
    let raw = std::fs::read(path).unwrap();
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(&raw[..]).read_to_end(&mut out).unwrap();
    out.windows(needle.len()).any(|w| w == needle.as_bytes()) || raw.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn a_backup_with_sign_ins_says_so() {
    let db = MangaDb::open_in_memory().unwrap();
    one_title(&db);
    let mut st = AppState::new(3.0);
    let dir = signed_in_with_file(&mut st, &db, "tok-bk-say");
    let path = dir.join("a.tachibk");
    // Off (the default): no word of it, no token in the file.
    assert!(st.create_backup(&db, &path, false));
    assert_eq!(st.toast_msg, "Backup created (1 manga)");
    assert!(!bytes_hold(&path, "tok-bk-say"));
    // On: the message says so and the file holds the sign-in.
    st.settings.tracking_backup_sign_ins = true;
    assert!(st.create_backup(&db, &path, false));
    assert_eq!(st.toast_msg, "Backup created (1 manga) with your list sign-ins");
    assert!(bytes_hold(&path, "tok-bk-say"));
    // A private backup never does, switch or not.
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/p".into(), title: "Hidden".into(), in_library: true, is_private: true, ..Default::default() }).unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
    assert!(st.create_backup(&db, &path, true));
    assert_eq!(st.toast_msg, "Private backup created (1 manga)");
    assert!(!bytes_hold(&path, "tok-bk-say"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_backup_with_the_switch_on_but_nobody_signed_in_is_plain() {
    let db = MangaDb::open_in_memory().unwrap();
    one_title(&db);
    let mut st = AppState::new(3.0);
    st.settings.tracking_backup_sign_ins = true;
    let path = std::env::temp_dir().join(format!("holo-bk-none-{}.tachibk", std::process::id()));
    assert!(st.create_backup(&db, &path, false));
    assert_eq!(st.toast_msg, "Backup created (1 manga)");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn restoring_sign_ins_signs_in() {
    let src = MangaDb::open_in_memory().unwrap();
    one_title(&src);
    let mut a = AppState::new(3.0);
    let dir_a = signed_in_with_file(&mut a, &src, "tok-bk-restore");
    a.settings.tracking_backup_sign_ins = true;
    let path = dir_a.join("r.tachibk");
    assert!(a.create_backup(&src, &path, false));
    // A fresh device: a new data folder, nobody signed in.
    let dir_b = std::env::temp_dir().join(format!("holo-bk-fresh-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir_b);
    std::fs::create_dir_all(&dir_b).unwrap();
    let mut db = MangaDb::open_in_memory().unwrap();
    let mut b = AppState::new(3.0);
    b.on_tracking_start(&dir_b, vec![ANILIST], &db);
    assert!(!b.tracking_on());
    b.restore_backup(&mut db, &path, false);
    let got = holo_track::accounts::load_accounts(&dir_b);
    assert_eq!((got.len(), got[0].tracker, got[0].token.expose()), (1, ANILIST, "tok-bk-restore"));
    assert!(b.tracking_on());
    assert_eq!(b.toast_msg, "Restored 1 manga and your list sign-ins");
    let _ = (std::fs::remove_dir_all(&dir_a), std::fs::remove_dir_all(&dir_b));
}

#[test]
fn a_backup_without_sign_ins_leaves_existing_ones() {
    let src = MangaDb::open_in_memory().unwrap();
    one_title(&src);
    let path = std::env::temp_dir().join(format!("holo-bk-plain-{}.tachibk", std::process::id()));
    crate::backup::create_tachibk_file(&src, &path).unwrap();
    let mut db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    let dir = signed_in_with_file(&mut st, &db, "tok-bk-stays");
    st.restore_backup(&mut db, &path, false);
    assert_eq!(holo_track::accounts::load_accounts(&dir)[0].token.expose(), "tok-bk-stays");
    assert!(!st.toast_msg.contains("sign-ins"), "{}", st.toast_msg);
    let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_file(&path));
}

#[test]
fn the_computers_saved_backups_follow_the_same_sign_in_rule() {
    let db = MangaDb::open_in_memory().unwrap();
    one_title(&db);
    let mut st = AppState::new(1.0);
    st.desktop = true;
    let dir = signed_in_with_file(&mut st, &db, "tok-bk-auto");
    let out = dir.join("auto");
    std::fs::create_dir_all(&out).unwrap();
    st.settings.auto_backup_hours = 1;
    st.settings.auto_backup_folder = out.display().to_string();
    let file = out.join("holo_manga_auto_2026-12-04_12-00.tachibk");
    st.tick_auto_backup(10 * 3600, (2026, 12, 4, 12, 0), &db);
    assert!(file.exists() && !bytes_hold(&file, "tok-bk-auto"));
    st.settings.tracking_backup_sign_ins = true;
    st.tick_auto_backup(20 * 3600, (2026, 12, 4, 12, 0), &db);
    assert!(bytes_hold(&file, "tok-bk-auto"));
    let _ = std::fs::remove_dir_all(&dir);
}
