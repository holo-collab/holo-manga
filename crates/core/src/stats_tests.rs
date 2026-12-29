//! Unit tests for Statistics storage, active time tracking, streaks, privacy exclusion,
//! DIY Holo Sync CRDT merge + reset watermark, Mihon `.tachibk` round-trip, and UI flows.

use std::collections::HashMap;

use crate::backup::{create_tachibk_file, restore_tachibk_file};
use crate::db::MangaDb;
use crate::model::{ChapterItem, MangaItem, SourceInfo, TrackLink};
use crate::stats::{
    DailyMetric, StatsFilter, StatsListKind, StatsMedia, StatsRange, StatsSort, compute_streaks,
    format_duration_s, local_time_parts, pack_habit_slot, unpack_habit_slot,
};
use crate::ui::{
    AppState, MainTab, Screen, READER_IDLE_CUTOFF_MS, UsageTracker,
};

fn add_title(db: &MangaDb, source_id: i64, url: &str, title: &str, kind: i32, genre: &str, is_private: bool) -> (MangaItem, Vec<ChapterItem>) {
    let m = MangaItem {
        source_id,
        url: url.into(),
        title: title.into(),
        genre: genre.into(),
        in_library: true,
        is_private,
        kind,
        ..Default::default()
    };
    let saved = db.upsert_manga(&m).unwrap();
    let id = saved.id;
    if is_private {
        db.conn().execute("UPDATE manga SET is_private = 1, in_library = 1 WHERE id = ?1", [id]).unwrap();
    } else {
        db.conn().execute("UPDATE manga SET in_library = 1 WHERE id = ?1", [id]).unwrap();
    }
    let chs = vec![
        ChapterItem {
            manga_id: id,
            url: format!("{url}/c1"),
            name: "Ch 1".into(),
            chapter_number: 1.0,
            total_pages: 20,
            ..Default::default()
        },
        ChapterItem {
            manga_id: id,
            url: format!("{url}/c2"),
            name: "Ch 2".into(),
            chapter_number: 2.0,
            total_pages: 22,
            ..Default::default()
        },
    ];
    db.sync_chapters(id, &chs, 0).unwrap();
    let saved_m = db.get_manga_by_id(id).unwrap().unwrap();
    let saved_c = db.list_chapters(id).unwrap();
    (saved_m, saved_c)
}

#[test]
fn habit_slot_and_duration_formatting_roundtrip() {
    for kind in [0, 1, 2] {
        for dow in 0..7u8 {
            for hour in 0..24u8 {
                let s = pack_habit_slot(kind, dow, hour);
                assert_eq!(unpack_habit_slot(s), (kind, dow as usize, hour as usize));
            }
        }
    }
    assert_eq!(format_duration_s(0), "0m");
    assert_eq!(format_duration_s(45), "45s");
    assert_eq!(format_duration_s(120), "2m");
    assert_eq!(format_duration_s(3600), "1h");
    assert_eq!(format_duration_s(3600 + 7 * 60), "1h 07m");
}

#[test]
fn streaks_handle_today_yesterday_gaps_and_broken_runs() {
    assert_eq!(compute_streaks(&[], 20_000), (0, 0));
    // Active today (3-day run) with an earlier 5-day run.
    let days = [19_990, 19_991, 19_992, 19_993, 19_994, 19_998, 19_999, 20_000];
    assert_eq!(compute_streaks(&days, 20_000), (3, 5));
    // Active yesterday still counts as current streak!
    assert_eq!(compute_streaks(&days, 20_001), (3, 5));
    // Missed both yesterday and today -> current resets to 0, longest stays 5.
    assert_eq!(compute_streaks(&days, 20_002), (0, 5));
}

#[test]
fn reader_idle_cutoff_player_active_time_and_privacy_exclusion() {
    let db = MangaDb::open_in_memory().unwrap();
    let (pub_m, pub_c) = add_title(&db, 10, "/m/1", "Frieren Manga", 0, "Fantasy, Adventure", false);
    let (priv_m, priv_c) = add_title(&db, 10, "/m/priv", "Secret Manga", 0, "SecretGenre", true);
    let (ani_m, ani_c) = add_title(&db, 20, "/a/1", "Frieren Anime", 1, "Fantasy, Drama", false);

    let mut tr = UsageTracker::default();
    let base_ms = 20_800i64 * 86_400_000 + 21 * 3_600_000; // 21:00 UTC

    // 1. Manga reading: 25s read + 45m AFK gap (must cap at READER_IDLE_CUTOFF_MS = 60s!) + page turn.
    tr.start_reader_session(base_ms, pub_m.id, pub_c[0].id, 0, false, false);
    tr.note_reader_activity(base_ms + 25_000, 0, pub_m.id, pub_c[0].id, 1, false, false, &db);
    // 45 minutes idle before turning page 2 -> capped to 60s!
    tr.note_reader_activity(base_ms + 25_000 + 45 * 60_000, 0, pub_m.id, pub_c[0].id, 2, false, false, &db);
    tr.pause_reader(base_ms + 25_000 + 45 * 60_000, 0, &db, true);

    // 2. Incognito & Private Vault must record ZERO.
    tr.start_reader_session(base_ms, pub_m.id, pub_c[0].id, 0, false, true);
    tr.note_reader_activity(base_ms + 40_000, 0, pub_m.id, pub_c[0].id, 1, false, true, &db);
    tr.pause_reader(base_ms + 40_000, 0, &db, true);

    tr.start_reader_session(base_ms, priv_m.id, priv_c[0].id, 0, true, false);
    tr.note_reader_activity(base_ms + 40_000, 0, priv_m.id, priv_c[0].id, 1, true, false, &db);
    tr.pause_reader(base_ms + 40_000, 0, &db, true);

    // 3. Anime player: 5s active, then paused for 10 min, then buffering 10s, then 5s active -> total 10s!
    let p0 = base_ms + 100_000;
    tr.note_player_state(p0, 0, true, false, ani_m.id, ani_c[0].id, false, false, &db);
    tr.note_player_state(p0 + 5_000, 0, true, false, ani_m.id, ani_c[0].id, false, false, &db);
    // Paused -> flushes 5s and clears tick
    tr.note_player_state(p0 + 5_000, 0, false, false, ani_m.id, ani_c[0].id, false, false, &db);
    // Still paused 10 min later
    tr.note_player_state(p0 + 605_000, 0, false, false, ani_m.id, ani_c[0].id, false, false, &db);
    // Buffering does not count
    tr.note_player_state(p0 + 610_000, 0, true, true, ani_m.id, ani_c[0].id, false, false, &db);
    // Resumes active for 5s
    tr.note_player_state(p0 + 615_000, 0, true, false, ani_m.id, ani_c[0].id, false, false, &db);
    tr.note_player_state(p0 + 620_000, 0, true, false, ani_m.id, ani_c[0].id, false, false, &db);
    tr.pause_player(p0 + 620_000, 0, &db, true);

    let (today_id, _, _) = local_time_parts(base_ms, 0);
    let mut srcs = HashMap::new();
    srcs.insert(10, "MangaDex".into());
    srcs.insert(20, "AniSite".into());

    let snap = db.compute_statistics(StatsFilter::default(), today_id, &srcs).unwrap();
    assert_eq!(snap.read_time_s, 25 + READER_IDLE_CUTOFF_MS / 1000, "idle gap capped to 60s");
    assert_eq!(snap.pages_read, 2);
    assert_eq!(snap.watch_time_s, 10, "only active non-paused non-buffering playback counted");
    assert_eq!(snap.total_time_s, 95);
    // Private vault title & genre must NEVER appear anywhere.
    assert!(snap.top_titles.iter().all(|t| t.manga_id != priv_m.id));
    assert!(snap.top_genres.iter().all(|g| g.name != "SecretGenre"));
    assert_eq!(snap.library.in_library, 2, "private title excluded from library snapshot");
    // Habit hour 21 has our recorded duration.
    assert!(snap.hourly_s[21] >= 85);
}

#[test]
fn day_one_library_tracker_score_and_sync_crdt_merge_and_reset() {
    let db_a = MangaDb::open_in_memory().unwrap();
    let db_b = MangaDb::open_in_memory().unwrap();
    db_a.set_sync_active(true);
    db_b.set_sync_active(true);

    let (m_a, ch_a) = add_title(&db_a, 10, "/m/1", "Dungeon Meshi", 0, "Fantasy, Cooking", false);
    db_a.set_chapter_read(ch_a[0].id, true).unwrap();
    db_a.set_tracks(
        m_a.id,
        &[
            TrackLink { tracker_id: 1, remote_id: 100, score: 9.0, ..Default::default() }, // MAL 1..10
            TrackLink { tracker_id: 2, remote_id: 200, score: 80.0, ..Default::default() }, // AniList 0..100 -> 8.0
        ],
    )
    .unwrap();

    // Day-1 snapshot before any reading time: has_any_time == false, mean_score == 8.5, AllTime chapters == 1.
    let today = 20_803;
    let snap0 = db_a
        .compute_statistics(
            StatsFilter { media: StatsMedia::All, range: StatsRange::AllTime, sort: StatsSort::Count, dev_id: None },
            today,
            &HashMap::new(),
        )
        .unwrap();
    assert!(!snap0.has_any_time);
    assert_eq!(snap0.chapters_read, 1);
    assert_eq!(snap0.library.tracked_titles, 1);
    assert!((snap0.library.mean_score.unwrap() - 8.5).abs() < 0.01);

    // Device A records 120s + 1 unit across two flushes -> outbox must coalesce to 1 UsageDaily op!
    db_a.record_usage(today, m_a.id, 0, 2, 20, 60, 0, 5, Some(ch_a[0].id), true).unwrap();
    db_a.record_usage(today, m_a.id, 0, 2, 20, 60, 1, 7, Some(ch_a[0].id), true).unwrap();
    let outbox_usage_ops = holo_sync_client::load_outbox(db_a.conn(), 100)
        .unwrap()
        .into_iter()
        .filter(|r| matches!(r.op, holo_sync_client::SyncOp::UsageDaily { .. }))
        .count();
    assert_eq!(outbox_usage_ops, 1, "multiple flushes for same title/day coalesce to 1 outbox op");

    // Snapshot A -> apply to B -> B also records 180s on its own device_id -> snapshot B -> apply back to A!
    let snap_a = db_a.export_sync_snapshot(false, vec![]).unwrap();
    assert_eq!(snap_a.usage_devices.len(), 1);
    db_b.apply_sync_result(Some(&snap_a), &[], false, &[], 1, false).unwrap();

    let m_b = db_b.get_manga_by_source_url(10, "/m/1").unwrap().unwrap();
    db_b.record_usage(today, m_b.id, 0, 2, 21, 180, 2, 10, None, true).unwrap();

    // Apply B's snapshot TWICE to A -> CRDT MAX per device means total is 120 + 180 = 300s (zero double-counting!).
    let snap_b = db_b.export_sync_snapshot(false, vec![]).unwrap();
    db_a.apply_sync_result(Some(&snap_b), &[], false, &[], 2, false).unwrap();
    db_a.apply_sync_result(Some(&snap_b), &[], false, &[], 3, false).unwrap();

    let merged = db_a.compute_statistics(StatsFilter::default(), today, &HashMap::new()).unwrap();
    assert_eq!(merged.read_time_s, 300, "device A (120s) + device B (180s) merged without double-counting");
    assert_eq!(merged.pages_read, 22);

    // Synced Reset Statistics propagates to B and rejects stale pre-reset snapshot!
    let reset_ts = 1_800_000_000_000i64;
    db_a.reset_statistics(reset_ts, true).unwrap();
    let reset_ops: Vec<_> = holo_sync_client::load_outbox(db_a.conn(), 100)
        .unwrap()
        .into_iter()
        .map(|r| r.op)
        .collect();
    db_b.apply_sync_result(None, &reset_ops, false, &[], 4, false).unwrap();
    // Re-applying stale pre-reset snapshot must NOT resurrect cleared stats!
    db_b.apply_sync_result(Some(&snap_a), &[], false, &[], 5, false).unwrap();
    let after_reset = db_b.compute_statistics(StatsFilter::default(), today, &HashMap::new()).unwrap();
    assert_eq!(after_reset.total_time_s, 0);
    assert!(!after_reset.has_any_time);
}

#[test]
fn tachibk_backup_preserves_usage_and_history_read_duration() {
    let db1 = MangaDb::open_in_memory().unwrap();
    let (m, chs) = add_title(&db1, 10, "/m/bak", "Witch Hat Atelier", 0, "Fantasy", false);
    let now_ms = 20_800i64 * 86_400_000 + 3_600_000;
    db1.update_chapter_progress(chs[0].id, m.id, 19, 20, true, now_ms, true).unwrap();
    db1.record_usage(20_800, m.id, 0, 0, 14, 420, 1, 20, Some(chs[0].id), false).unwrap();

    let tmp = std::env::temp_dir().join(format!("holo_stats_bak_{}.tachibk", std::process::id()));
    create_tachibk_file(&db1, &tmp).unwrap();

    let mut db2 = MangaDb::open_in_memory().unwrap();
    restore_tachibk_file(&mut db2, &tmp).unwrap();
    let _ = std::fs::remove_file(&tmp);

    let snap = db2.compute_statistics(StatsFilter::default(), 20_800, &HashMap::new()).unwrap();
    assert_eq!(snap.read_time_s, 420);
    assert_eq!(snap.pages_read, 20);
    assert_eq!(snap.hourly_s[14], 420);
    let m2 = db2.get_manga_by_source_url(10, "/m/bak").unwrap().unwrap();
    let h = db2.history_with_duration_of_manga(m2.id).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].2, 420_000);
}

#[test]
fn statistics_screen_taps_filters_drilldown_and_reset_flow() {
    let db = MangaDb::open_in_memory().unwrap();
    let (m, _) = add_title(&db, 10, "/m/ui", "Yotsuba", 0, "Comedy, Slice of Life", false);
    let today = local_time_parts(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64,
        0,
    )
    .0;
    db.record_usage(today, m.id, 0, 2, 18, 900, 3, 45, None, false).unwrap();

    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    st.width = 1080.0;
    st.height = 1920.0;
    st.window_width = 1080.0;
    st.density = 3.0;
    st.sources.push(SourceInfo { id: 10, name: "MangaDex".into(), ..Default::default() });
    st.screen = Screen::Main(MainTab::More);

    st.open_statistics(&db);
    assert_eq!(st.screen, Screen::Statistics);
    assert_eq!(st.stats_ui.snapshot.read_time_s, 900);

    // Tap Anime filter pill -> manga time filtered out.
    let lay = st.statistics_layout();
    let anime_r = lay.media_pills[2].1;
    st.handle_statistics_tap(anime_r.x + anime_r.w * 0.5, anime_r.y + anime_r.h * 0.5, &db);
    assert_eq!(st.stats_ui.filter.media, StatsMedia::Anime);
    assert_eq!(st.stats_ui.snapshot.read_time_s, 0);

    // Switch back to All, toggle DailyMetric to Units, tap a bar, and test Reset dialog confirmation.
    let all_r = lay.media_pills[0].1;
    st.handle_statistics_tap(all_r.x + all_r.w * 0.5, all_r.y + all_r.h * 0.5, &db);
    let units_r = lay.daily_metric_pills[1].1;
    st.handle_statistics_tap(units_r.x + units_r.w * 0.5, units_r.y + units_r.h * 0.5, &db);
    assert_eq!(st.stats_ui.daily_metric, DailyMetric::Units);

    let last_bar = *lay.daily_bars.last().unwrap();
    st.handle_statistics_tap(last_bar.x + last_bar.w * 0.5, last_bar.y + last_bar.h * 0.5, &db);
    assert!(st.stats_ui.selected_bar.is_some());

    // Open drill-down list manually and tap back.
    st.push_screen(Screen::StatisticsList(StatsListKind::Titles));
    assert_eq!(st.screen, Screen::StatisticsList(StatsListKind::Titles));
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Statistics);

    // Reset via confirmation dialog clears recorded stats.
    st.ask_reset_statistics();
    let confirm = st.history_dialog.take().unwrap().confirm.unwrap();
    st.run_confirmed(confirm, &db);
    assert_eq!(st.stats_ui.snapshot.total_time_s, 0);
}

#[test]
fn multi_device_sync_names_filter_and_ui_split() {
    let db_pc = MangaDb::open_in_memory().unwrap();
    let db_ios = MangaDb::open_in_memory().unwrap();
    let db_and = MangaDb::open_in_memory().unwrap();
    db_pc.set_sync_active(true);
    db_ios.set_sync_active(true);
    db_and.set_sync_active(true);

    db_pc.set_local_device_name("Linux Desktop");
    db_ios.set_local_device_name("iPhone 13 Pro");
    db_and.set_local_device_name("SH-04H");

    let (m_pc, _) = add_title(&db_pc, 10, "/m/dandadan", "Dandadan", 0, "Action, Comedy", false);
    let (a_ios, _) = add_title(&db_ios, 20, "/a/frieren", "Frieren", 1, "Fantasy", false);
    let (m_and, _) = add_title(&db_and, 10, "/m/dandadan", "Dandadan", 0, "Action, Comedy", false);

    let today = local_time_parts(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64,
        0,
    )
    .0;

    // 3 distinct devices record reading/watching time
    db_pc.record_usage(today, m_pc.id, 0, 1, 20, 1800, 3, 60, None, true).unwrap();
    db_ios.record_usage(today, a_ios.id, 1, 1, 21, 3600, 2, 0, None, true).unwrap();
    db_and.record_usage(today - 1, m_and.id, 0, 0, 19, 900, 2, 30, None, true).unwrap();

    // Sync iPhone via snapshot and Android via incremental SyncOp::UsageDaily into Linux Desktop!
    let snap_ios = db_ios.export_sync_snapshot(false, vec![]).unwrap();
    let ops_and: Vec<_> = holo_sync_client::load_outbox(db_and.conn(), 100)
        .unwrap()
        .into_iter()
        .map(|r| r.op)
        .collect();
    // Make sure Android's manga exists on PC (same source+url) and apply both sync payloads.
    db_pc.apply_sync_result(Some(&snap_ios), &ops_and, false, &[], 10, false).unwrap();

    // Combined totals by default
    let combined = db_pc.compute_statistics(StatsFilter::default(), today, &HashMap::new()).unwrap();
    assert_eq!(combined.read_time_s, 2700, "PC 1800s + Android 900s");
    assert_eq!(combined.watch_time_s, 3600, "iPhone 3600s");
    assert_eq!(combined.total_time_s, 6300);
    assert_eq!(combined.devices.len(), 3, "all 3 devices present in breakdown");
    // Sorted descending by dur_s: iPhone (3600) -> Linux Desktop (1800) -> SH-04H (900)
    assert_eq!(combined.devices[0].name, "iPhone 13 Pro");
    assert!(!combined.devices[0].is_this_device);
    assert_eq!(combined.devices[0].anime_s, 3600);
    assert_eq!(combined.devices[1].name, "Linux Desktop");
    assert!(combined.devices[1].is_this_device);
    assert_eq!(combined.devices[1].manga_s, 1800);
    assert_eq!(combined.devices[2].name, "SH-04H");
    assert_eq!(combined.devices[2].manga_s, 900);

    // Filter to iPhone only -> only watch time remains, while devices list still shows all 3 devices
    let ios_id = combined.devices[0].dev_id;
    let only_ios = db_pc
        .compute_statistics(StatsFilter { dev_id: Some(ios_id), ..Default::default() }, today, &HashMap::new())
        .unwrap();
    assert_eq!(only_ios.read_time_s, 0);
    assert_eq!(only_ios.watch_time_s, 3600);
    assert_eq!(only_ios.devices.len(), 3);

    // Verify UI renders device filter pills + By-device card and tapping filters & unfilters cleanly
    let mut st = AppState::new(1.0);
    st.load_from_db(&db_pc);
    st.width = 1280.0;
    st.height = 800.0;
    st.window_width = 1280.0;
    st.density = 1.0;
    st.open_statistics(&db_pc);
    let lay = st.statistics_layout();
    assert_eq!(lay.device_pills.len(), 4, "All devices + 3 device pills");
    assert!(lay.devices_card.is_some());
    assert_eq!(lay.device_rows.len(), 3);

    // Tap iPhone pill (index 1)
    let ios_pill = lay.device_pills[1].1;
    st.handle_statistics_tap(ios_pill.x + ios_pill.w * 0.5, ios_pill.y + ios_pill.h * 0.5, &db_pc);
    assert_eq!(st.stats_ui.filter.dev_id, Some(ios_id));
    assert_eq!(st.stats_ui.snapshot.read_time_s, 0);
    assert_eq!(st.stats_ui.snapshot.watch_time_s, 3600);

    // Tap iPhone row in By-device card -> toggles back to All devices
    let lay2 = st.statistics_layout();
    let ios_row = lay2.device_rows[0].1;
    st.handle_statistics_tap(ios_row.x + ios_row.w * 0.5, ios_row.y + ios_row.h * 0.5, &db_pc);
    assert_eq!(st.stats_ui.filter.dev_id, None);
    assert_eq!(st.stats_ui.snapshot.total_time_s, 6300);

    // Verify .tachibk backup preserves all 3 device names!
    let tmp = std::env::temp_dir().join(format!("holo_stats_devs_{}.tachibk", std::process::id()));
    create_tachibk_file(&db_pc, &tmp).unwrap();
    let mut db_restored = MangaDb::open_in_memory().unwrap();
    restore_tachibk_file(&mut db_restored, &tmp).unwrap();
    let _ = std::fs::remove_file(&tmp);
    let restored_snap = db_restored
        .compute_statistics(StatsFilter::default(), today, &HashMap::new())
        .unwrap();
    assert_eq!(restored_snap.total_time_s, 6300);
    let names: Vec<String> = restored_snap.devices.iter().map(|d| d.name.clone()).collect();
    assert!(names.contains(&"iPhone 13 Pro".to_string()), "got {names:?}");
    assert!(names.contains(&"Linux Desktop".to_string()), "got {names:?}");
    assert!(names.contains(&"SH-04H".to_string()), "got {names:?}");
}

#[test]
fn novel_statistics_parity_reader_sync_backup_and_media_copy() {
    use crate::model::{LOCAL_NOVEL_SOURCE_ID, MediaKind};

    let db = MangaDb::open_in_memory().unwrap();
    db.set_sync_active(true);
    let (m, m_chs) = add_title(&db, 10, "/m/1", "Dungeon Meshi", 0, "Fantasy", false);
    let (a, _a_chs) = add_title(&db, 20, "/a/1", "Frieren", 1, "Adventure", false);
    let (n, n_chs) = add_title(&db, LOCAL_NOVEL_SOURCE_ID, "/ln/1", "Bookworm", 2, "Fantasy, Isekai", false);
    let (priv_n, priv_n_chs) = add_title(&db, 30, "/ln/priv", "Secret Novel", 2, "SecretLN", true);

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let (today, dow, hour) = local_time_parts(now_ms, 0);
    let base_ms = (today as i64) * 86_400_000 + 20 * 3_600_000;

    // 1. Live Novel Reader usage tracking (kind = 2):
    //    30s active reading + 30m AFK gap (capped to 60s) -> 90s novel time, 0 manga pages_read!
    let mut tr = UsageTracker::default();
    tr.start_reader_session_kind(base_ms, n.id, n_chs[0].id, 2, 0, false, false);
    tr.note_reader_activity_kind(base_ms + 30_000, 0, n.id, n_chs[0].id, 2, 420, false, false, &db);
    tr.note_reader_activity_kind(base_ms + 30_000 + 30 * 60_000, 0, n.id, n_chs[0].id, 2, 950, false, false, &db);
    tr.pause_reader(base_ms + 30_000 + 30 * 60_000, 0, &db, true);

    // Private vault & incognito novels must record ZERO!
    tr.start_reader_session_kind(base_ms, priv_n.id, priv_n_chs[0].id, 2, 0, true, false);
    tr.note_reader_activity_kind(base_ms + 45_000, 0, priv_n.id, priv_n_chs[0].id, 2, 500, true, false, &db);
    tr.pause_reader(base_ms + 45_000, 0, &db, true);
    tr.start_reader_session_kind(base_ms, n.id, n_chs[0].id, 2, 0, false, true);
    tr.note_reader_activity_kind(base_ms + 45_000, 0, n.id, n_chs[0].id, 2, 600, false, true, &db);
    tr.pause_reader(base_ms + 45_000, 0, &db, true);

    // Complete 1 novel chapter, plus record manga + anime activity on the same day.
    db.record_usage(today, n.id, 2, dow, hour, 0, 1, 0, Some(n_chs[0].id), true).unwrap();
    db.record_usage(today, m.id, 0, 2, 19, 120, 1, 18, Some(m_chs[0].id), true).unwrap();
    db.record_usage(today, a.id, 1, 2, 21, 240, 1, 0, None, true).unwrap();

    let mut srcs = HashMap::new();
    srcs.insert(10, "MangaDex".into());
    srcs.insert(20, "AniSite".into());

    // Combined snapshot: novels must be separated from anime watch_time_s AND manga read_time_s!
    let all = db.compute_statistics(StatsFilter::default(), today, &srcs).unwrap();
    assert_eq!(all.read_time_s, 120);
    assert_eq!(all.watch_time_s, 240);
    assert_eq!(all.novel_time_s, 90, "30s + 60s idle cap");
    assert_eq!(all.total_time_s, 450);
    assert_eq!(all.pages_read, 18, "novel permille scroll must never inflate manga pages_read");
    assert_eq!(all.chapters_read, 1);
    assert_eq!(all.episodes_watched, 1);
    assert_eq!(all.novel_chapters_read, 1);
    assert_eq!(all.devices.len(), 1);
    assert_eq!(all.devices[0].manga_s, 120);
    assert_eq!(all.devices[0].anime_s, 240);
    assert_eq!(all.devices[0].novel_s, 90);
    let last_bar = all.daily_bars.last().unwrap();
    assert_eq!((last_bar.manga_s, last_bar.anime_s, last_bar.novel_s), (120, 240, 90));
    assert_eq!(last_bar.novel_units, 1);
    assert!(all.top_titles.iter().all(|t| t.manga_id != priv_n.id));
    assert!(all.top_genres.iter().all(|g| g.name != "SecretLN"));

    // Novel-only filter: shows only Bookworm + Local novels source!
    let novel_only = db
        .compute_statistics(StatsFilter { media: StatsMedia::Novel, ..Default::default() }, today, &srcs)
        .unwrap();
    assert_eq!(novel_only.novel_time_s, 90);
    assert_eq!(novel_only.read_time_s, 0);
    assert_eq!(novel_only.watch_time_s, 0);
    assert_eq!(novel_only.total_time_s, 90);
    assert_eq!(novel_only.novel_chapters_read, 1);
    assert_eq!(novel_only.top_titles.len(), 1);
    assert_eq!(novel_only.top_titles[0].title, "Bookworm");
    assert_eq!(novel_only.top_titles[0].kind, 2);
    assert_eq!(novel_only.top_sources.len(), 1);
    assert_eq!(novel_only.top_sources[0].name, "Local novels");
    assert_eq!(novel_only.hourly_s[20], 90);

    // Sync snapshot + .tachibk backup round-trip preserves novel stats!
    let sync_snap = db.export_sync_snapshot(false, vec![]).unwrap();
    let db_sync = MangaDb::open_in_memory().unwrap();
    db_sync.apply_sync_result(Some(&sync_snap), &[], false, &[], 1, false).unwrap();
    let synced_novel = db_sync
        .compute_statistics(StatsFilter { media: StatsMedia::Novel, ..Default::default() }, today, &srcs)
        .unwrap();
    assert_eq!(synced_novel.novel_time_s, 90);
    assert_eq!(synced_novel.novel_chapters_read, 1);

    let tmp = std::env::temp_dir().join(format!("holo_novel_stats_{}.tachibk", std::process::id()));
    create_tachibk_file(&db, &tmp).unwrap();
    let mut db_bak = MangaDb::open_in_memory().unwrap();
    restore_tachibk_file(&mut db_bak, &tmp).unwrap();
    let _ = std::fs::remove_file(&tmp);
    let bak_novel = db_bak
        .compute_statistics(StatsFilter { media: StatsMedia::Novel, ..Default::default() }, today, &srcs)
        .unwrap();
    assert_eq!(bak_novel.novel_time_s, 90);
    assert_eq!(bak_novel.novel_chapters_read, 1);

    // UI Statistics 4-pill switcher: tap Novels pill (index 3) + check media-aware copy!
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    st.width = 1080.0;
    st.height = 1920.0;
    st.window_width = 1080.0;
    st.open_statistics(&db);
    let lay = st.statistics_layout();
    assert_eq!(lay.media_pills.len(), 4);
    assert_eq!(lay.media_pills[3].0, StatsMedia::Novel);
    let nr = lay.media_pills[3].1;
    st.handle_statistics_tap(nr.x + nr.w * 0.5, nr.y + nr.h * 0.5, &db);
    assert_eq!(st.stats_ui.filter.media, StatsMedia::Novel);
    assert_eq!(st.stats_ui.snapshot.novel_time_s, 90);

    // Media-aware copy checks for Anime & Novels (no stray "manga" wording!).
    st.settings.media_kind = MediaKind::Novel;
    st.reload_library(&db);
    st.library_query = "zzz-no-match".into();
    let empty_ln = st.library_filtered_empty_page().expect("filtered empty page for novels");
    assert_eq!(empty_ln.title, "No matching novels in Library");
    assert!(empty_ln.text.contains("novels hidden"), "got: {}", empty_ln.text);
    assert!(st.library_sync_message(2).contains("novels"), "got: {}", st.library_sync_message(2));

    st.settings.media_kind = MediaKind::Anime;
    st.reload_library(&db);
    st.library_query = "zzz-no-match".into();
    let empty_ani = st.library_filtered_empty_page().expect("filtered empty page for anime");
    assert_eq!(empty_ani.title, "No matching anime in Library");
    assert!(empty_ani.text.contains("anime hidden"), "got: {}", empty_ani.text);

    // Light Novel permille progress (`344` -> `34%`, NEVER `page 344` / `Page 345`) across Title CTA, chapter row, history, and continue!
    let mut ln_ch = n_chs[0].clone();
    ln_ch.read = false;
    ln_ch.last_page_read = 344;
    st.settings.media_kind = MediaKind::Novel;
    st.detail_manga = Some(n.clone());
    st.detail_chapters = vec![ln_ch.clone()];
    let (main, tail) = st.title_main_words().expect("novel continue words");
    assert!(main.starts_with("Continue"), "got {main}");
    assert_eq!(tail, " · 34%", "novel permille must format as percentage, not page 345");
    assert_eq!(st.chapter_status(&ln_ch), crate::ui::RowStatus::Percent(34));
    assert_eq!(crate::ui::RowStatus::Percent(34).words(), "34%");
    st.history = vec![crate::model::HistoryEntry {
        manga_id: n.id,
        source_id: n.source_id,
        manga_url: n.url.clone(),
        manga_title: n.title.clone(),
        chapter_id: ln_ch.id,
        chapter_url: ln_ch.url.clone(),
        chapter_name: ln_ch.name.clone(),
        last_page_read: 344,
        last_read_ms: base_ms,
        ..Default::default()
    }];
    assert_eq!(st.history_line(0), "Ch 1 · 34% · 20:00");
}
