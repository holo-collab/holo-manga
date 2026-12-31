//! Checking the whole library for new chapters and episodes on a schedule.
use super::*;
use crate::db::MangaDb;

const DAY: i64 = 24 * 3600;

/// One manga (source 5) and one anime (source 9) in the library, showing the Manga side.
fn state() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for (sid, url, kind) in [(5, "/m", 0), (9, "/a", 1)] {
        db.upsert_manga(&MangaItem { source_id: sid, url: url.into(), title: url.into(), in_library: true, kind, ..Default::default() })
            .unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.sources = vec![
        SourceInfo { id: 5, name: "M".into(), ..Default::default() },
        SourceInfo { id: 9, name: "A".into(), kind: 1, ..Default::default() },
    ];
    (db, st)
}

fn queued(st: &AppState) -> Vec<String> {
    st.cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::FetchChapters { manga_url, .. } => Some(manga_url.clone()),
            _ => None,
        })
        .collect()
}

fn finished(st: &AppState) -> bool {
    st.cmds.iter().any(|c| matches!(c, AppCmd::AutoUpdateFinished { .. }))
}

#[test]
fn automatic_update_settings_are_saved() {
    let db = MangaDb::open_in_memory().unwrap();
    let s = db.load_settings();
    assert_eq!((s.auto_update_hours, s.auto_update_wifi_only, s.auto_update_charging), (0, true, false), "off, Wi-Fi only");
    let mut s = s;
    s.auto_update_hours = 24;
    s.auto_update_wifi_only = false;
    s.auto_update_charging = true;
    s.last_auto_update = 1234;
    db.save_settings(&s).unwrap();
    let b = db.load_settings();
    assert_eq!((b.auto_update_hours, b.auto_update_wifi_only, b.auto_update_charging, b.last_auto_update), (24, false, true, 1234));
}

#[test]
fn an_update_is_due_once_the_interval_has_passed() {
    let (_db, mut st) = state();
    assert!(!st.auto_update_due(10 * DAY), "off never comes due");
    st.settings.auto_update_hours = 12;
    assert!(st.auto_update_due(10 * DAY), "never checked before");
    st.settings.last_auto_update = 10 * DAY;
    assert!(!st.auto_update_due(10 * DAY + 12 * 3600 - 1));
    assert!(st.auto_update_due(10 * DAY + 12 * 3600));
}

#[test]
fn an_automatic_update_checks_manga_then_anime_whichever_side_shows() {
    let (db, mut st) = state();
    st.set_media_kind(MediaKind::Anime, &db);
    st.cmds.clear();
    assert_eq!(st.start_auto_update(5 * DAY, &db), 1);
    assert_eq!(queued(&st), vec!["/m"], "manga first");
    assert_eq!(db.load_settings().last_auto_update, 5 * DAY);
    st.cmds.clear();
    st.on_chapters_loaded(5, "/m", vec![], None, 1, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::LibraryUpdateDone { anime: false, .. })));
    assert_eq!(queued(&st), vec!["/a"], "then anime");
    assert!(!finished(&st));
    st.cmds.clear();
    st.on_chapters_loaded(9, "/a", vec![], None, 1, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::LibraryUpdateDone { anime: true, .. })));
    assert!(finished(&st), "the phone can let go once both sides are checked");
    assert_eq!(st.media_kind(), MediaKind::Anime, "the side showing is left alone");
}

#[test]
fn an_automatic_update_ignores_the_library_search() {
    let (db, mut st) = state();
    st.library_query = "nothing matches".into();
    st.start_auto_update(DAY, &db);
    assert_eq!(queued(&st), vec!["/m"]);
}

#[test]
fn an_automatic_update_follows_the_skip_settings() {
    let (db, mut st) = state();
    let m = db.get_manga_by_source_url(5, "/m").unwrap().unwrap();
    db.upsert_manga(&MangaItem { status: 2, in_library: true, ..m }).unwrap();
    st.settings.update_skip_completed = true;
    st.load_from_db(&db);
    st.settings.update_skip_completed = true;
    assert_eq!(st.start_auto_update(DAY, &db), 1);
    assert_eq!(queued(&st), vec!["/a"], "nothing manga to check, so straight to anime");
}

#[test]
fn an_empty_library_finishes_at_once() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    assert_eq!(st.start_auto_update(DAY, &db), 0);
    assert!(finished(&st));
    assert_eq!(db.load_settings().last_auto_update, DAY, "not retried every minute");
}

#[test]
fn a_running_update_is_not_interrupted() {
    let (db, mut st) = state();
    st.queue_library_sync();
    st.cmds.clear();
    assert_eq!(st.start_auto_update(DAY, &db), 0);
    assert!(queued(&st).is_empty());
    assert!(finished(&st), "the phone is told there is nothing more to wait for");
    assert_eq!(db.load_settings().last_auto_update, 0, "tried again on the next tick");
}

#[test]
fn the_desktop_clock_starts_an_update_only_when_due() {
    let (db, mut st) = state();
    st.desktop = true;
    st.settings.auto_update_hours = 24;
    st.settings.last_auto_update = DAY;
    st.tick_auto_update(DAY + 60, &db);
    assert!(queued(&st).is_empty());
    st.tick_auto_update(2 * DAY, &db);
    assert_eq!(queued(&st), vec!["/m"]);
}

#[test]
fn the_phone_leaves_the_timing_to_android() {
    let (db, mut st) = state();
    st.settings.auto_update_hours = 24;
    st.tick_auto_update(10 * DAY, &db);
    assert!(queued(&st).is_empty());
}

#[test]
fn the_interval_names_read_naturally() {
    let names: Vec<&str> = AUTO_UPDATE_HOURS.iter().map(|&h| auto_update_label(h)).collect();
    assert_eq!(names, vec!["Off", "Every 12 hours", "Daily", "Every 2 days", "Every 3 days", "Weekly"]);
}

fn tap_library_row(st: &mut AppState, db: &MangaDb, row: usize, t: u64) {
    let r = st.settings_row_rect(SettingsSection::Library, row);
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, t, db);
    st.on_touch(2, x, y, t + 40, db);
}

fn schedules(st: &AppState) -> Vec<(u32, bool, bool)> {
    st.cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::ScheduleAutoUpdate { hours, wifi_only, charging } => Some((*hours, *wifi_only, *charging)),
            _ => None,
        })
        .collect()
}

#[test]
fn library_settings_rows_set_the_schedule() {
    let (db, mut st) = state();
    st.screen = Screen::SettingsSub(SettingsSection::Library);
    st.cmds.clear();
    let pick = |st: &mut AppState, label: &str, t: u64| {
        let r = st.choice_rows().into_iter().find(|(_, l, _)| l == label).unwrap_or_else(|| panic!("no option {label:?}")).0;
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        st.on_touch(0, x, y, t, &db);
        st.on_touch(2, x, y, t + 40, &db);
    };
    tap_library_row(&mut st, &db, 7, 10_000);
    assert!(st.choice_menu.is_some(), "Auto-update opens an options picker");
    pick(&mut st, "Every 12 hours", 10_200);
    assert_eq!(db.load_settings().auto_update_hours, 12);
    assert_eq!(schedules(&st), vec![(12, true, false)]);
    tap_library_row(&mut st, &db, 8, 11_000);
    tap_library_row(&mut st, &db, 9, 12_000);
    let s = db.load_settings();
    assert_eq!((s.auto_update_wifi_only, s.auto_update_charging), (false, true));
    assert_eq!(schedules(&st).last(), Some(&(12, false, true)), "every change reaches Android");
    tap_library_row(&mut st, &db, 7, 13_000);
    pick(&mut st, "Off", 13_200);
    assert_eq!(db.load_settings().auto_update_hours, 0, "picked Off directly");
}

#[test]
fn the_engine_can_repeat_the_schedule_at_start() {
    let (_db, mut st) = state();
    st.settings.auto_update_hours = 48;
    st.announce_auto_update();
    assert_eq!(schedules(&st), vec![(48, true, false)]);
}

#[test]
fn the_desktop_has_no_wifi_or_charging_rows() {
    let (db, mut st) = state();
    st.desktop = true;
    st.screen = Screen::SettingsSub(SettingsSection::Library);
    let _ = &db;
    let titles: Vec<String> = st.settings_rows(SettingsSection::Library).into_iter().map(|(t, _, _)| t).collect();
    assert!(!titles.iter().any(|t| t.contains("Wi-Fi") || t.contains("charging")), "{titles:?}");
}

#[test]
fn without_a_window_only_the_update_work_goes_out() {
    let keep = [
        AppCmd::FetchChapters { source_id: 5, manga_url: "/m".into(), manga_title: String::new(), background: true },
        AppCmd::LibraryUpdateProgress { done: 0, total: 1, title: String::new(), anime: false },
        AppCmd::LibraryUpdateDone { new_chapters: 0, updated_manga: 0, failed: 0, titles: vec![], anime: false, no_connection: false, unreached: 0, total: 0, stopped: false, checked: 0 },
        AppCmd::AutoUpdateFinished { retry: false },
        AppCmd::ScheduleAutoUpdate { hours: 24, wifi_only: true, charging: false },
    ];
    assert!(keep.iter().all(|c| c.needed_in_background()));
    let drop = [AppCmd::ReloadExtensions, AppCmd::FetchRepoIndex { repo_url: "x".into() }, AppCmd::ClearCoverCache];
    assert!(drop.iter().all(|c| !c.needed_in_background()), "nothing on screen to answer them");
}

#[test]
fn the_titles_checked_longest_ago_go_first() {
    // Android stops background work after about ten minutes. Starting with the oldest
    // checks means a run that is cut short still moves the whole library along.
    let (db, mut st) = state();
    for url in ["/a", "/b", "/c"] {
        db.upsert_manga(&MangaItem { source_id: 5, url: url.into(), title: url.into(), in_library: true, ..Default::default() }).unwrap();
    }
    let id = |u: &str| db.get_manga_by_source_url(5, u).unwrap().unwrap().id;
    let one = |u: &str| vec![ChapterItem { url: format!("{u}/1"), name: "Ch 1".into(), ..Default::default() }];
    db.refresh_chapters(id("/a"), &one("/a"), 3_000).unwrap();
    db.refresh_chapters(id("/m"), &one("/m"), 2_000).unwrap();
    db.refresh_chapters(id("/c"), &one("/c"), 1_000).unwrap();
    st.cmds.clear();
    st.start_auto_update(DAY, &db);
    assert_eq!(queued(&st), vec!["/b", "/c", "/m", "/a"], "never checked, then oldest first");
}

#[test]
fn stopping_an_automatic_update_ends_the_whole_run() {
    // The notification's Stop button ends the run: no anime side afterwards, and Android is told it is over.
    let (db, mut st) = state();
    assert_eq!(st.start_auto_update(1000, &db), 1);
    st.cmds.clear();
    st.stop_library_check(&db);
    assert!(st.lib_sync.is_none());
    assert!(finished(&st), "Android is told the run is over");
    assert!(queued(&st).is_empty(), "the anime side is not started after a Stop");
    assert!(st.auto_update.is_none());
}

#[test]
fn cold_start_defers_auto_update_until_sources_load_without_burning_schedule() {
    let db = MangaDb::open_in_memory().unwrap();
    db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "One Piece".into(), in_library: true, kind: 0, ..Default::default() }).unwrap();
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    st.settings.auto_update_hours = 24;
    st.settings.last_auto_update = 0;
    db.save_settings(&st.settings).unwrap();
    st.cmds.clear();

    // Before extensions finish loading (`sources_loaded == false`, `sources` empty),
    // start_auto_update must defer instead of queuing 0 titles and stamping `last_auto_update`.
    assert_eq!(st.start_auto_update(5 * DAY, &db), 0);
    assert!(st.pending_auto_update);
    assert!(queued(&st).is_empty());
    assert!(!finished(&st), "must not signal finished before sources even load");
    assert_eq!(db.load_settings().last_auto_update, 0, "must not burn the 24h schedule");

    // Once extensions finish loading, flush_pending_auto_update queues the real titles and stamps last_auto_update.
    st.on_sources_loaded(vec![SourceInfo { id: 5, name: "M".into(), ..Default::default() }]);
    let n = st.flush_pending_auto_update(5 * DAY + 2, &db);
    assert_eq!(n, 1);
    assert!(!st.pending_auto_update);
    assert_eq!(queued(&st), vec!["/m"]);
    assert_eq!(db.load_settings().last_auto_update, 5 * DAY + 2);
}

#[test]
fn interrupted_auto_update_resumes_only_unchecked_titles_and_updates_checked_time() {
    let (db, mut st) = state();
    for url in ["/m2", "/m3"] {
        db.upsert_manga(&MangaItem { source_id: 5, url: url.into(), title: url.into(), in_library: true, ..Default::default() }).unwrap();
    }
    st.load_from_db(&db);
    st.settings.auto_update_hours = 24;
    db.save_settings(&st.settings).unwrap();
    st.sources = vec![
        SourceInfo { id: 5, name: "M".into(), ..Default::default() },
        SourceInfo { id: 9, name: "A".into(), kind: 1, ..Default::default() },
    ];
    st.sources_loaded = true;
    st.cmds.clear();

    // Wake #1 starts the cycle and checks only 1 of 3 manga before OS background expires.
    assert_eq!(st.start_auto_update(10 * DAY, &db), 3);
    assert!(db.load_settings().auto_update_cycle_ms > 0);
    st.on_chapters_loaded(5, "/m", vec![ChapterItem { url: "/m/1".into(), name: "Ch 1".into(), ..Default::default() }], None, 10 * DAY * 1000 + 50, &db);
    assert_eq!(st.pause_library_sync_for_background(10 * DAY * 1000 + 100, &db), 2);
    assert!(st.lib_sync.is_none());
    // Because the cycle did not finish, auto_update_due stays true for the next wake (15 min later).
    assert!(st.auto_update_due(10 * DAY + 900));
    assert!(st.has_pending_update_resume(10 * DAY + 900));

    // Wake #2 resumes ONLY the 2 unchecked manga (/m is NOT re-queued).
    st.cmds.clear();
    assert_eq!(st.start_auto_update(10 * DAY + 900, &db), 2);
    let q = queued(&st);
    assert!(!q.contains(&"/m".to_string()), "already-checked /m must be skipped: {q:?}");
    assert_eq!(q.len(), 2);
    for u in q {
        st.on_chapters_loaded(5, &u, vec![], None, (10 * DAY + 901) * 1000, &db);
    }
    // Manga side is now 100% done -> last_checked_manga updated, anime side queued.
    assert!(st.settings.last_checked_manga > 0);
    st.on_chapters_loaded(9, "/a", vec![], None, (10 * DAY + 902) * 1000, &db);
    assert!(st.settings.last_checked_anime > 0);
    assert_eq!(db.load_settings().auto_update_cycle_ms, 0, "cycle cleared once all sides complete");
    assert!(!st.auto_update_due(10 * DAY + 905), "now waits full 24h interval");
}

#[test]
fn interrupted_manual_update_resumes_unchecked_and_stall_watchdog_unwedges() {
    let (db, mut st) = state();
    for url in ["/m2", "/m3"] {
        db.upsert_manga(&MangaItem { source_id: 5, url: url.into(), title: url.into(), in_library: true, ..Default::default() }).unwrap();
    }
    st.load_from_db(&db);
    st.sources = vec![SourceInfo { id: 5, name: "M".into(), ..Default::default() }];
    st.sources_loaded = true;
    st.clock_ms = 10_000;
    assert_eq!(st.queue_library_sync(), 3);
    let started_ms = st.lib_sync.as_ref().unwrap().started_ms;
    st.on_chapters_loaded(5, "/m", vec![ChapterItem { url: "/m/1".into(), name: "Ch 1".into(), ..Default::default() }], None, started_ms + 50, &db);
    assert_eq!(st.pause_library_sync_for_background(started_ms + 100, &db), 2);
    assert!(db.load_settings().manual_sync_resume_ms > 0);

    // Resuming queues only the 2 unchecked titles.
    st.cmds.clear();
    let now_s = (started_ms / 1000) + 60;
    assert_eq!(st.resume_interrupted_manual_sync(now_s, &db), 2);
    let q = queued(&st);
    assert_eq!(q.len(), 2);
    assert!(!q.contains(&"/m".to_string()));

    // Stall watchdog finishes cleanly if 90s elapse with zero answers.
    st.clock_ms = 10_000;
    st.touch_sync_progress(10_000);
    assert!(!st.check_sync_stall(99_999, &db));
    assert!(st.check_sync_stall(100_000, &db));
    assert!(st.lib_sync.is_none());
    assert_eq!(st.update_errors.len(), 2);
}

#[test]
fn deleted_title_mid_sync_does_not_wedge_check_saved() {
    let (db, mut st) = state();
    st.check_writes_elsewhere = true;
    assert_eq!(st.queue_library_sync(), 1);
    st.on_check_saved(
        CheckSaved { source_id: 5, manga_url: "/m".into(), found: false, manga_id: 0, title: String::new(), result: Ok(0) },
        &db,
    );
    assert!(st.lib_sync.is_none(), "missing DB title must still drain pending");
}

#[test]
fn anime_update_errors_do_not_overwrite_manga_update_errors() {
    let (db, mut st) = state();
    st.settings.auto_update_hours = 24;
    st.sources_loaded = true;
    st.cmds.clear();

    // Auto-update checks Manga first (fails with 403), then Anime (fails with 503).
    assert_eq!(st.start_auto_update(10 * DAY, &db), 1);
    st.on_chapters_loaded(5, "/m", vec![], Some("HTTP error 403".into()), 10 * DAY * 1000, &db);
    // Anime side is now queued; finish Anime with a different error.
    assert_eq!(queued(&st), vec!["/m", "/a"]);
    st.on_chapters_loaded(9, "/a", vec![], Some("HTTP error 503".into()), 10 * DAY * 1000 + 1, &db);

    // On Manga side, Manga's error MUST still be visible and untouched by Anime!
    st.set_media_kind(MediaKind::Manga, &db);
    assert!(st.shows_update_errors_strip());
    assert_eq!(st.update_errors_line(), "1 failed to update");
    let mg = st.update_error_groups();
    assert_eq!(mg.len(), 1);
    assert_eq!(mg[0].items[0].source_id, 5);

    // On Anime side, only Anime's error is shown!
    st.set_media_kind(MediaKind::Anime, &db);
    assert!(st.shows_update_errors_strip());
    assert_eq!(st.update_errors_line(), "1 failed to update");
    let ag = st.update_error_groups();
    assert_eq!(ag.len(), 1);
    assert_eq!(ag[0].items[0].source_id, 9);

    // Re-running a clean Anime check must NOT erase Manga's errors!
    st.queue_library_sync();
    st.on_chapters_loaded(9, "/a", vec![], None, 10 * DAY * 1000 + 50, &db);
    assert!(!st.shows_update_errors_strip(), "anime side is now clean");
    st.set_media_kind(MediaKind::Manga, &db);
    assert!(st.shows_update_errors_strip(), "manga errors must survive anime check");
    assert_eq!(st.update_errors_line(), "1 failed to update");
}

#[test]
fn live_updates_row_hidden_by_default_and_opens_settings_when_supported() {
    let (db, mut st) = state();
    st.screen = Screen::SettingsSub(SettingsSection::Library);
    assert!(st.settings_rows(SettingsSection::Library).iter().all(|r| r.0 != "Live updates"));

    st.live_updates_supported = true;
    st.live_updates_enabled = false;
    let rows = st.settings_rows(SettingsSection::Library);
    let idx = rows.iter().position(|r| r.0 == "Live updates").expect("Live updates row present");
    assert_eq!(rows[idx].2, SetRowKind::Value("Off".into()));

    st.live_updates_enabled = true;
    let rows_on = st.settings_rows(SettingsSection::Library);
    assert_eq!(rows_on[idx].2, SetRowKind::Value("On".into()));

    st.cmds.clear();
    st.settings_row_tap(SettingsSection::Library, idx, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::OpenLiveUpdateSettings)));
}

#[test]
fn failing_source_or_interrupted_update_never_loops_on_foreground_open() {
    let (db, mut st) = state();
    st.settings.auto_update_hours = 24;
    st.sources = vec![
        SourceInfo { id: 5, name: "DeadSite".into(), ..Default::default() },
        SourceInfo { id: 9, name: "AnimeSite".into(), kind: 1, ..Default::default() },
    ];
    st.sources_loaded = true;
    db.save_settings(&st.settings).unwrap();

    // Auto-update starts and dead source fails with a connection error (`no_conn > 0` -> retry=true).
    assert_eq!(st.start_auto_update(10 * DAY, &db), 1);
    st.on_chapters_loaded(5, "/m", vec![], Some("Could not connect to host".into()), 10 * DAY * 1000, &db);
    st.on_chapters_loaded(9, "/a", vec![], Some("Could not connect to host".into()), 10 * DAY * 1000 + 1, &db);

    // Cycle MUST clear to 0 once all titles answer (even when retry=true), so opening the app
    // 10 seconds later NEVER restarts the library update!
    assert_eq!(db.load_settings().auto_update_cycle_ms, 0);
    assert!(!st.auto_update_due(10 * DAY + 10));
    assert!(!st.foreground_auto_update_due(10 * DAY + 10));

    // Even if OS killed/force-quit mid-update leaving `auto_update_cycle_ms > 0`, foreground open
    // (`foreground_auto_update_due`) MUST still respect the 24h interval instead of updating on every launch.
    st.settings.auto_update_cycle_ms = 10 * DAY * 1000;
    assert!(!st.foreground_auto_update_due(10 * DAY + 60));
    assert!(st.foreground_auto_update_due(11 * DAY));
}

#[test]
fn lacks_auto_update_disables_scheduled_updates_and_manual_check_advances_clock() {
    let (db, mut st) = state();
    st.sources_loaded = true;
    st.settings.auto_update_hours = 12;
    st.settings.last_auto_update = 0;
    st.platform_lacks.push(Lacks::AutoUpdate);
    assert!(!st.auto_update_due(10 * DAY));
    assert!(!st.foreground_auto_update_due(10 * DAY));
    assert!(!st.has_pending_update_resume(10 * DAY));
    assert_eq!(st.start_auto_update(10 * DAY, &db), 0);

    // On platforms that DO support auto-update (Android / Desktop), enabling auto-update seeds
    // `last_auto_update` so it waits for the chosen interval, and a clean manual check advances it.
    st.platform_lacks.clear();
    st.settings.auto_update_hours = 0;
    st.settings.last_auto_update = 0;
    st.set_auto_update_hours(12, &db);
    assert!(db.load_settings().last_auto_update > 0, "enabling auto-update seeds last_auto_update");

    // Failed previously-checked titles advance last_updated on non-connection errors so they
    // don't wedge resumable cycles, while never-fetched titles stay at 0 for silent initial_fetch.
    let m_id = db.get_manga_by_source_url(5, "/m").unwrap().unwrap().id;
    db.refresh_chapters(m_id, &[ChapterItem { url: "/m/1".into(), name: "Ch 1".into(), ..Default::default() }], 1_000).unwrap();
    db.upsert_manga(&MangaItem { source_id: 5, url: "/never".into(), title: "Never".into(), in_library: true, ..Default::default() }).unwrap();
    let never_id = db.get_manga_by_source_url(5, "/never").unwrap().unwrap().id;

    st.check_writes_elsewhere = true;
    let saved_checked = save_check_answer(&db, CheckAnswer {
        source_id: 5,
        manga_url: "/m".into(),
        chapters: vec![],
        error: Some("HTTP error 403".into()),
        now_ms: 9_000,
    });
    assert!(saved_checked.result.is_err());
    assert_eq!(db.last_checked().get(&m_id).copied(), Some(9_000), "previously checked title advances on HTTP error");

    let saved_never = save_check_answer(&db, CheckAnswer {
        source_id: 5,
        manga_url: "/never".into(),
        chapters: vec![],
        error: Some("HTTP error 403".into()),
        now_ms: 9_000,
    });
    assert!(saved_never.result.is_err());
    assert_eq!(db.last_checked().get(&never_id).copied(), Some(0), "never-fetched title stays 0 so first success is silent");
}
