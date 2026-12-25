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
