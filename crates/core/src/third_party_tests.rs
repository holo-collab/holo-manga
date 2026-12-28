//! End-to-end state & layout tests for all 5 third-party / tracker capabilities:
//! 1. Synonym-assisted migration & auto cross-tracker linking
//! 2. Two-way progress pull & Import from tracker
//! 3. Opt-in Anime airing schedule & next-episode countdowns
//! 4. Opt-in Title Detail enrichment (cache, banner, score, relations, recommendations)
//! 5. Opt-in Browse Discovery charts (Trending / Seasonal / Top Rated, pagination)

use super::*;
use crate::model::{ChapterItem, MangaItem, MediaKind, SourceInfo, TrackLink};
use holo_track::extras::{
    AiringEntry, CharacterInfo, DiscoverItem, DiscoverKind, RecommendedTitle, RelatedTitle,
    RemoteListItem, SiteScore, TitleMetadata,
};
use holo_track::{CrossIds, Event, Found, Job, Media, ANILIST, MYANIMELIST};

fn phone() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.clock_ms = 1_750_000_000_000;
    (db, st)
}

fn add_title(db: &MangaDb, source_id: i64, url: &str, title: &str, kind: i32, chapters: usize) -> MangaItem {
    let m = db
        .upsert_manga(&MangaItem {
            source_id,
            url: url.into(),
            title: title.into(),
            in_library: true,
            kind,
            ..Default::default()
        })
        .unwrap();
    let chs: Vec<ChapterItem> = (1..=chapters)
        .map(|n| ChapterItem {
            manga_id: m.id,
            url: format!("{url}/ch-{n}"),
            name: format!("Chapter {n}"),
            chapter_number: n as f32,
            ..Default::default()
        })
        .collect();
    db.refresh_chapters(m.id, &chs, 1_750_000_000_000).unwrap();
    db.get_manga_by_id(m.id).unwrap().unwrap()
}

fn sign_in_cloud(st: &mut AppState, tracker: i32) {
    if !st.tracking.usable.contains(&tracker) {
        st.tracking.usable.push(tracker);
    }
    st.tracking.accounts.push(TrackerAccount {
        tracker,
        name: "Tester".into(),
        expired: false,
    });
}

#[test]
fn opt_in_features_are_off_by_default_and_emit_zero_requests() {
    let (db, mut st) = phone();
    assert!(!st.settings.third_party_metadata);
    assert!(!st.settings.third_party_airing);
    assert!(!st.settings.third_party_discovery);
    assert!(!st.settings.tracking_pull_progress);

    // Browse has no Discover row while off.
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Sources;
    assert!(!st.source_rows().iter().any(|(_, _, r)| matches!(r, SourceRow::Discover)));

    // Anime Updates has no AiringBanner while off.
    st.settings.media_kind = MediaKind::Anime;
    st.screen = Screen::Main(MainTab::Updates);
    assert!(!st.airing_banner_shown());
    assert!(!st.updates_layout(0.0).iter().any(|(_, _, r)| *r == UpdatesRow::AiringBanner));

    // Title Detail emits zero FetchTitleMeta jobs while off and hides the Info button.
    let m = add_title(&db, 10, "/a/1", "Frieren", 1, 5);
    st.cmds.clear();
    st.open_manga_detail(m, &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchTitleMeta { .. }))));
    assert!(!st.info_button_shown());
    let f = st.title_flow();
    assert_eq!(f.info.w, 0.0);
    assert!(st.title_info_modal.is_none());
}

#[test]
fn synonym_assisted_migration_falls_back_when_primary_title_misses() {
    let (db, mut st) = phone();
    st.sources = vec![
        SourceInfo { id: 1, name: "OldSite".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 2, name: "NewSite".into(), lang: "en".into(), ..Default::default() },
    ];
    let m = add_title(&db, 1, "/m/jp", "Sousou no Frieren", 0, 10);
    holo_track::store::save_link(
        db.conn(),
        m.id,
        &TrackLink { tracker_id: ANILIST, remote_id: 118586, title: "Sousou no Frieren".into(), ..Default::default() },
    )
    .unwrap();
    holo_track::store::save_link_meta(
        db.conn(),
        m.id,
        ANILIST,
        &["Frieren: Beyond Journey's End".into(), "葬送のフリーレン".into()],
        &CrossIds { anilist: Some(118586), mal: Some(126287), ..Default::default() },
    )
    .unwrap();
    st.reload_library(&db);
    assert_eq!(st.migration_queries_for(&m)[0], "Sousou no Frieren");
    assert_eq!(st.migration_queries_for(&m)[1], "Frieren: Beyond Journey's End");

    // Start single-title migration: primary search misses on source 2 -> automatically falls back to English synonym!
    st.cmds.clear();
    st.start_migrate_for_manga(m.clone());
    let first_q: Vec<String> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::FetchGlobalSearch { source_id: 2, query } => Some(query),
            _ => None,
        })
        .collect();
    assert_eq!(first_q, vec!["Sousou no Frieren"]);

    // Source 2 returns 0 results for Romaji -> should emit fallback search with English synonym!
    st.on_global_search_loaded(2, "Sousou no Frieren", Vec::new(), None);
    let fallback_q: Vec<String> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::FetchGlobalSearch { source_id: 2, query } => Some(query),
            _ => None,
        })
        .collect();
    assert_eq!(fallback_q, vec!["Frieren: Beyond Journey's End"]);
}

#[test]
fn auto_cross_tracker_linking_fires_when_linking_with_cross_ids() {
    let (db, mut st) = phone();
    sign_in_cloud(&mut st, ANILIST);
    sign_in_cloud(&mut st, MYANIMELIST);
    let m = add_title(&db, 1, "/m/1", "Berserk", 0, 20);
    st.open_manga_detail(m.clone(), &db);
    st.cmds.clear();

    let found = Found {
        remote_id: 30002,
        title: "Berserk".into(),
        total: 375,
        url: "https://anilist.co/manga/30002".into(),
        alt_titles: vec!["ベルセルク".into()],
        cross_ids: CrossIds { anilist: Some(30002), mal: Some(2), ..Default::default() },
        ..Default::default()
    };
    st.on_tracking_looked(m.id, ANILIST, found, None, &db);

    let cross_targets: Vec<(i32, i64)> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::Tracking(Job::CrossLink { targets, .. }) => Some(targets),
            _ => None,
        })
        .flatten()
        .map(|(t, id, _)| (t, id))
        .collect();
    assert_eq!(cross_targets, vec![(MYANIMELIST, 2)]);
}

#[test]
fn two_way_progress_pull_marks_local_chapters_read_when_opted_in() {
    let (db, mut st) = phone();
    sign_in_cloud(&mut st, ANILIST);
    st.settings.tracking_pull_progress = true;
    let m = add_title(&db, 1, "/m/op", "One Piece", 0, 12);
    holo_track::store::save_link(
        db.conn(),
        m.id,
        &TrackLink {
            tracker_id: ANILIST,
            remote_id: 30013,
            title: "One Piece".into(),
            last_chapter_read: 3.0,
            ..Default::default()
        },
    )
    .unwrap();
    st.cmds.clear();
    st.open_manga_detail(m.clone(), &db);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::RefreshLinks { manga_id, .. }) if *manga_id == m.id)));

    // Simulate AniList returning progress = 8 (> local 0): auto-marks Ch. 1..=8 read!
    st.on_tracking_event(
        Event::LinkRefreshed {
            manga_id: m.id,
            tracker: ANILIST,
            progress: 8,
            total: 1000,
        },
        &db,
    );
    let read_n = db.list_chapters(m.id).unwrap().into_iter().filter(|c| c.read).count();
    assert_eq!(read_n, 8);
}

#[test]
fn import_from_tracker_filters_and_auto_links_on_library_add() {
    let (db, mut st) = phone();
    sign_in_cloud(&mut st, ANILIST);
    st.sources = vec![SourceInfo { id: 5, name: "MangaDex".into(), lang: "en".into(), ..Default::default() }];
    let _existing = add_title(&db, 5, "/m/existing", "Dandadan", 0, 5);
    st.reload_library(&db);

    st.open_tracking_import(&db);
    assert_eq!(st.screen, Screen::TrackingImport);
    let ticket = st
        .take_cmds()
        .into_iter()
        .find_map(|c| match c {
            AppCmd::Tracking(Job::FetchUserList { tracker: ANILIST, media: Media::Manga, ticket }) => Some(ticket),
            _ => None,
        })
        .expect("FetchUserList emitted");

    st.on_tracking_event(
        Event::UserList {
            ticket,
            tracker: ANILIST,
            media: Media::Manga,
            results: Ok(vec![
                RemoteListItem {
                    tracker_id: ANILIST,
                    media: 0,
                    remote_id: 101,
                    title: "Dandadan".into(),
                    url: "https://anilist.co/manga/101".into(),
                    status: 1,
                    progress: 5,
                    total: 150,
                    score: 8.5,
                    ..Default::default()
                },
                RemoteListItem {
                    tracker_id: ANILIST,
                    media: 0,
                    remote_id: 202,
                    title: "Sakamoto Days".into(),
                    alt_titles: vec!["SAKAMOTO DAYS".into()],
                    cover_url: "https://img/saka.jpg".into(),
                    url: "https://anilist.co/manga/202".into(),
                    status: 1,
                    progress: 4,
                    total: 200,
                    score: 8.0,
                    cross_ids: CrossIds { anilist: Some(202), mal: Some(131334), ..Default::default() },
                },
            ]),
        },
        &db,
    );

    // Default filter is NotInLibrary -> hides Dandadan, shows Sakamoto Days.
    let imp = st.tracking.import.as_ref().unwrap();
    assert_eq!(imp.shown.len(), 1);
    assert_eq!(imp.items[imp.shown[0].0].title, "Sakamoto Days");

    // Pick Sakamoto Days -> launches global search with pending_import armed.
    st.import_pick_row(0, &db);
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!(st.global_query, "Sakamoto Days");
    assert!(st.tracking.pending_import.is_some());

    // User opens matching extension title and adds to library -> auto-linked & Ch. 1..=4 marked read!
    let saka = add_title(&db, 5, "/m/saka", "Sakamoto Days", 0, 10);
    db.set_in_library(saka.id, false, 0).unwrap();
    let saka = db.get_manga_by_id(saka.id).unwrap().unwrap();
    st.open_manga_detail(saka.clone(), &db);
    st.toggle_detail_library(&db);
    let link = holo_track::store::get_link(db.conn(), saka.id, ANILIST).unwrap().expect("auto-linked");
    assert_eq!(link.remote_id, 202);
    assert_eq!(link.last_chapter_read, 4.0);
    let read_n = db.list_chapters(saka.id).unwrap().into_iter().filter(|c| c.read).count();
    assert_eq!(read_n, 4);
}

#[test]
fn opt_in_airing_schedule_and_title_enrichment_and_discover_work_end_to_end() {
    let (db, mut st) = phone();

    // Enable all 3 opt-in toggles via Settings -> Browse rows 4, 5, 6.
    st.settings_row_tap(SettingsSection::Browse, 4, &db);
    st.settings_row_tap(SettingsSection::Browse, 5, &db);
    st.settings_row_tap(SettingsSection::Browse, 6, &db);
    assert!(st.settings.third_party_metadata);
    assert!(st.settings.third_party_airing);
    assert!(st.settings.third_party_discovery);

    // #5 Browse shows Discover row even with 0 extensions!
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Sources;
    assert!(st.browse_empty_page().is_none());
    assert!(st.source_rows().iter().any(|(_, _, r)| *r == SourceRow::Discover));

    st.open_discover();
    assert_eq!(st.screen, Screen::Discover);
    let d_ticket = st
        .take_cmds()
        .into_iter()
        .find_map(|c| match c {
            AppCmd::Tracking(Job::FetchDiscover { kind: DiscoverKind::Trending, media: Media::Manga, page: 1, ticket, .. }) => Some(ticket),
            _ => None,
        })
        .expect("FetchDiscover page 1 emitted");

    st.on_tracking_event(
        Event::Discover {
            ticket: d_ticket,
            kind: DiscoverKind::Trending,
            media: Media::Manga,
            page: 1,
            result: Ok((
                vec![DiscoverItem {
                    anilist_id: 9001,
                    media: 0,
                    title: "Kagurabachi".into(),
                    cover_url: "https://img/kb.jpg".into(),
                    score: Some(86),
                    format: "MANGA".into(),
                    year: Some(2023),
                    ..Default::default()
                }],
                true,
            )),
        },
        &db,
    );
    assert_eq!(st.discover.items.len(), 1);
    assert!(st.discover.has_more);
    // Infinite scroll near bottom requests page 2.
    st.max_scroll = 1000.0;
    st.scroll_y = 950.0;
    st.discover_maybe_load_more();
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchDiscover { page: 2, .. }))));

    // Discover controls stack cleanly on narrow phones (< 520 dp) and sit side-by-side on wide screens.
    st.set_media_kind(MediaKind::Anime, &db);
    st.discover_switch_media(Media::Anime);
    let (seg_narrow, media_narrow) = st.discover_controls_rect();
    assert!(seg_narrow.y > media_narrow.y + media_narrow.h, "narrow portrait stacks chart tabs below Manga|Anime");
    assert!((seg_narrow.w - media_narrow.w).abs() < 1.0, "full width prevents This Season truncation");
    st.width = 1280.0;
    st.density = 1.0;
    st.desktop = true;
    let (seg_wide, media_wide) = st.discover_controls_rect();
    assert!((seg_wide.y - media_wide.y).abs() < 0.5, "wide layout keeps controls on one row");
    st.width = 1080.0;
    st.density = 3.0;
    st.desktop = false;

    // #3 Anime Updates shows AiringBanner when enabled on Anime side.
    st.set_media_kind(MediaKind::Anime, &db);
    st.screen = Screen::Main(MainTab::Updates);
    assert!(st.airing_banner_shown());
    assert!(st.updates_empty_page().is_none());
    assert!(st.updates_layout(0.0).iter().any(|(_, _, r)| *r == UpdatesRow::AiringBanner));

    st.open_airing_schedule();
    assert_eq!(st.screen, Screen::AiringSchedule);
    let a_ticket = st
        .take_cmds()
        .into_iter()
        .find_map(|c| match c {
            AppCmd::Tracking(Job::FetchAiringSchedule { ticket, .. }) => Some(ticket),
            _ => None,
        })
        .expect("FetchAiringSchedule emitted");
    let now_s = st.tracking_now() / 1000;
    st.on_tracking_event(
        Event::AiringSchedule {
            ticket: a_ticket,
            result: Ok(vec![
                AiringEntry {
                    anilist_id: 5001,
                    title: "Solo Leveling".into(),
                    cover_url: "https://img/sl.jpg".into(),
                    episode: 9,
                    airing_at: now_s + 3600 * 5,
                    ..Default::default()
                },
                AiringEntry {
                    anilist_id: 5002,
                    title: "Frieren".into(),
                    cover_url: "https://img/fr.jpg".into(),
                    episode: 12,
                    airing_at: now_s + 86_400 + 3600 * 5,
                    ..Default::default()
                },
            ]),
        },
        &db,
    );
    let (cells, _) = st.airing_cells();
    assert_eq!(cells.len(), 4); // Today + Item + Tomorrow + Item
    assert!(cells[2].y >= cells[1].y + cells[1].h + 16.0 * st.density, "day sections have generous breathing room");

    // #4 Title Detail does NOT eagerly fetch metadata on open — only when the user clicks Info!
    let m = add_title(&db, 10, "/a/sl", "Solo Leveling", 1, 8);
    st.cmds.clear();
    st.open_manga_detail(m.clone(), &db);
    assert!(st.info_button_shown());
    assert!(st.title_flow().info.w > 0.0, "Info button is laid out on Title Detail");
    assert!(!st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchTitleMeta { .. }))), "no eager fetch on title open");

    // Clicking Info opens the modal and triggers lazy FetchTitleMeta.
    st.open_title_info_modal(&db);
    assert!(st.title_info_modal.is_some());
    assert!(st.modal_open());
    let m_ticket = st
        .take_cmds()
        .into_iter()
        .find_map(|c| match c {
            AppCmd::Tracking(Job::FetchTitleMeta { manga_id, ticket, .. }) if manga_id == m.id => Some(ticket),
            _ => None,
        })
        .expect("FetchTitleMeta emitted on demand");
    st.on_tracking_event(
        Event::TitleMeta {
            ticket: m_ticket,
            manga_id: m.id,
            result: Ok(Some(TitleMetadata {
                anilist_id: 5001,
                mal_id: Some(52299),
                title: "Solo Leveling".into(),
                native_title: "俺だけレベルアップな件".into(),
                alt_titles: vec!["Ore dake Level Up na Ken".into()],
                banner_url: "https://img/banner.jpg".into(),
                cover_url: "https://img/cover.jpg".into(),
                average_score: Some(85),
                format: "TV".into(),
                season: "Winter 2024".into(),
                start_year: Some(2024),
                total: 12,
                duration_mins: 24,
                status: "Releasing".into(),
                studios: vec!["A-1 Pictures".into()],
                genres: vec!["Action".into(), "Fantasy".into()],
                description: "Sung Jinwoo levels up.".into(),
                next_airing_ep: Some(9),
                next_airing_at: Some(now_s + 3600 * 26),
                scores: vec![
                    SiteScore { site: "MyAnimeList".into(), score_x100: 834, votes: Some(420_000), rank: Some(250), url: "https://myanimelist.net/anime/111".into() },
                    SiteScore { site: "AniList".into(), score_x100: 850, votes: None, rank: None, url: "https://anilist.co/anime/222".into() },
                ],
                scores_complete: true,
                characters: vec![CharacterInfo {
                    anilist_id: 129928,
                    name: "Sung Jinwoo".into(),
                    role: "Main".into(),
                    image_url: "https://img/jw.jpg".into(),
                    voice_actor: "Taito Ban".into(),
                }],
                relations: vec![RelatedTitle {
                    anilist_id: 5002,
                    media: 0,
                    relation: "Source".into(),
                    title: "Solo Leveling Manhwa".into(),
                    cover_url: "https://img/rel.jpg".into(),
                    ..Default::default()
                }],
                recommendations: vec![RecommendedTitle {
                    anilist_id: 5003,
                    media: 1,
                    title: "Shangri-La Frontier".into(),
                    cover_url: "https://img/rec.jpg".into(),
                    score: Some(81),
                    ..Default::default()
                }],
                fetched_at: st.tracking_now(),
                ..Default::default()
            })),
        },
        &db,
    );
    assert!(!st.detail_meta_loading);
    assert_eq!(st.detail_meta.as_ref().unwrap().scores.len(), 2);
    assert_eq!(st.detail_meta.as_ref().unwrap().characters.len(), 1);

    // Reopening Info within 24h uses SQLite cache and emits ZERO FetchTitleMeta jobs!
    st.close_title_info_modal();
    assert!(!st.modal_open());
    st.cmds.clear();
    st.open_manga_detail(m, &db);
    st.open_title_info_modal(&db);
    assert!(!st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchTitleMeta { .. }))));
    assert!(st.detail_meta.is_some());

    // Info button also shows up and loads on demand when opening a Browse/Search preview (manga.id == 0)!
    let browse_preview = MangaItem { id: 0, source_id: 99, url: "/b/frieren".into(), title: "Sousou no Frieren".into(), in_library: false, kind: 0, ..Default::default() };
    st.cmds.clear();
    st.open_manga_detail_preview(browse_preview);
    assert!(st.info_button_shown());
    assert!(st.title_flow().info.w > 0.0);
    assert!(!st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchTitleMeta { .. }))));
    st.open_title_info_modal(&db);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchTitleMeta { manga_id: 0, .. }))));
}

#[test]
fn airing_rows_caches_library_matches_and_invalidates_on_change() {
    let (_db, mut st) = phone();
    st.settings.third_party_airing = true;
    st.library.push(MangaItem {
        id: 42,
        source_id: 1,
        url: "/a/frieren".into(),
        title: "Sousou no Frieren".into(),
        in_library: true,
        kind: 1,
        ..Default::default()
    });
    let entries = vec![
        AiringEntry {
            anilist_id: 1001,
            episode: 12,
            airing_at: (st.tracking_now() / 1000) + 3600,
            title: "Frieren: Beyond Journey's End".into(),
            alt_titles: vec!["Sousou no Frieren".into()],
            ..Default::default()
        },
        AiringEntry {
            anilist_id: 1002,
            episode: 3,
            airing_at: (st.tracking_now() / 1000) + 7200,
            title: "Dandadan".into(),
            alt_titles: vec![],
            ..Default::default()
        },
    ];
    st.airing_schedule = Some(Ok(entries));

    let r1 = st.airing_rows();
    assert!(r1.iter().any(|r| matches!(r, AiringRow::Item { idx: 0, in_library: Some(42) })));
    assert!(r1.iter().any(|r| matches!(r, AiringRow::Item { idx: 1, in_library: None })));
    let fp1 = st.airing_matches_cache.borrow().as_ref().map(|(fp, _)| *fp).expect("cache populated");

    // Repeated call reuses the exact cached fingerprint.
    let _ = st.airing_rows();
    let fp2 = st.airing_matches_cache.borrow().as_ref().map(|(fp, _)| *fp).unwrap();
    assert_eq!(fp1, fp2);

    // Adding a matching title to the library invalidates the cache immediately.
    st.library.push(MangaItem {
        id: 77,
        source_id: 1,
        url: "/a/dandadan".into(),
        title: "Dandadan".into(),
        in_library: true,
        kind: 1,
        ..Default::default()
    });
    let r2 = st.airing_rows();
    assert!(r2.iter().any(|r| matches!(r, AiringRow::Item { idx: 1, in_library: Some(77) })));
}

#[test]
fn discover_pagination_error_backs_off_for_ten_seconds() {
    let (db, mut st) = phone();
    st.settings.third_party_discovery = true;
    st.clock_ms = 1_700_000_000_000;
    st.open_discover();
    let t1 = st.discover.ticket;
    st.cmds.clear();
    st.on_tracking_event(
        Event::Discover {
            ticket: t1,
            kind: DiscoverKind::Trending,
            media: Media::Manga,
            page: 1,
            result: Ok((
                vec![DiscoverItem { anilist_id: 1, title: "Berserk".into(), media: 0, ..Default::default() }],
                true,
            )),
        },
        &db,
    );
    st.max_scroll = 1000.0;
    st.scroll_y = 950.0;
    st.discover_maybe_load_more();
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchDiscover { page: 2, .. }))));
    let t2 = st.discover.ticket;

    // Simulate HTTP 429 on page 2.
    st.on_tracking_event(
        Event::Discover {
            ticket: t2,
            kind: DiscoverKind::Trending,
            media: Media::Manga,
            page: 2,
            result: Err("HTTP 429".into()),
        },
        &db,
    );
    assert!(st.discover.retry_after_ms > st.clock_ms);

    // Scrolling repeatedly within 10s emits ZERO retry requests.
    st.clock_ms += 5_000;
    for _ in 0..5 {
        st.discover_maybe_load_more();
    }
    assert!(st.take_cmds().is_empty(), "must not hammer AniList during pagination backoff");

    // Once the 10s cooldown passes, scrolling retries page 2 cleanly.
    st.clock_ms += 6_000;
    st.discover_maybe_load_more();
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchDiscover { page: 2, .. }))));
}

#[test]
fn static_toast_idles_at_zero_fps_and_wakes_only_to_expire() {
    for look in [crate::model::Look::Modern, crate::model::Look::Classic] {
        let (_db, mut st) = phone();
        st.settings.look = look;
        st.clock_ms = 10_000;
        st.toast("Added to library");
        // Entrance spring animates (Modern), then settles completely.
        st.motion.toast.go(1.0);
        st.motion.advance(1000.0);
        assert!(!st.needs_scroll_frame(), "resting toast must not ask for 120Hz frames ({look:?})");
        let wake = st.indicator_wake_ms();
        assert!(wake.is_some_and(|w| w > st.clock_ms), "must schedule one wake at toast expiry ({look:?}): {wake:?}");
        assert!(!st.tick_indicator(st.clock_ms + 100), "no redraw before expiry ({look:?})");

        // Once expired, tick_indicator clears toast_until and returns true; Modern runs fade-out spring.
        st.toast_until = Some(std::time::Instant::now() - std::time::Duration::from_millis(5));
        assert!(st.tick_indicator(st.clock_ms + 4000));
        assert!(st.active_toast().is_none());
        if look == crate::model::Look::Modern {
            assert!(st.needs_scroll_frame(), "Modern fade-out spring takes over cleanly");
        } else {
            assert!(!st.needs_scroll_frame(), "Classic disappears cleanly in one redraw");
        }
    }
}

#[test]
fn title_info_modal_carousels_have_smooth_inertial_free_scroll_and_zero_edge_deadzone() {
    let (db, mut st) = phone();
    st.settings.look = crate::model::Look::Modern;
    st.settings.third_party_metadata = true;
    let m = add_title(&db, 1, "/a/frieren", "Sousou no Frieren", 1, 1);
    st.open_manga_detail(m, &db);
    st.open_title_info_modal(&db);
    let ticket = st.detail_meta_ticket;
    st.on_tracking_event(
        Event::TitleMeta {
            ticket,
            manga_id: st.detail_manga.as_ref().unwrap().id,
            result: Ok(Some(TitleMetadata {
                anilist_id: 154587,
                title: "Sousou no Frieren".into(),
                characters: (1..=12)
                    .map(|i| CharacterInfo { anilist_id: i, name: format!("Char {i}"), role: "Main".into(), ..Default::default() })
                    .collect(),
                relations: vec![RelatedTitle { anilist_id: 9001, media: 0, relation: "Source".into(), title: "Only One".into(), ..Default::default() }],
                recommendations: (1..=10)
                    .map(|i| RecommendedTitle { anilist_id: 8000 + i, media: 1, title: format!("Rec {i}"), score: Some(85), ..Default::default() })
                    .collect(),
                fetched_at: st.tracking_now(),
                ..Default::default()
            })),
        },
        &db,
    );
    let f = st.title_info_frame().unwrap();
    let d = st.density;
    {
        let tm = st.title_info_modal.as_mut().unwrap();
        tm.max_scroll = 1500.0;
        tm.char_rect = Some(Rect::new(f.body.x + 16.0 * d, f.body.y + 40.0 * d, f.body.w - 32.0 * d, 180.0 * d));
        tm.rel_rect = Some(Rect::new(f.body.x + 16.0 * d, f.body.y + 260.0 * d, f.body.w - 32.0 * d, 180.0 * d));
        tm.rec_rect = Some(Rect::new(f.body.x + 16.0 * d, f.body.y + 480.0 * d, f.body.w - 32.0 * d, 180.0 * d));
    }

    // 1. Flicking Characters sideways starts 120Hz inertial free-scroll and glides smoothly past drag end.
    let cy = f.body.y + 120.0 * d;
    st.on_touch(0, 900.0, cy, 0, &db);
    st.on_touch(1, 780.0, cy + 4.0, 16, &db);
    st.on_touch(1, 640.0, cy + 6.0, 32, &db);
    st.on_touch_up_with_vel(640.0, cy + 6.0, -3200.0, 0.0, 40, &db);
    let at_lift = st.title_info_modal.as_ref().unwrap().char_scroll;
    assert!(at_lift > 200.0, "dragged cleanly: {at_lift}");
    assert!(st.title_info_modal.as_ref().unwrap().char_vel.abs() > 1000.0, "inertial velocity launched");
    assert!(st.needs_scroll_frame(), "120Hz host stays awake while carousel glides");
    for _ in 0..240 {
        st.step_scroll_by(1.0 / 120.0);
    }
    let settled = st.title_info_modal.as_ref().unwrap().char_scroll;
    assert!(settled > at_lift + 300.0, "glided freely after lift: {at_lift} -> {settled}");
    assert_eq!(st.title_info_modal.as_ref().unwrap().char_vel, 0.0, "settled cleanly to rest");

    // 2. Reversing right after over-dragging past the right edge moves back immediately (zero dead-zone).
    let max_c = st.title_info_carousel_max(1);
    st.title_info_modal.as_mut().unwrap().char_scroll = max_c;
    st.on_touch(0, 800.0, cy, 500, &db);
    st.on_touch(1, 400.0, cy, 516, &db); // over-drag 400 px past max_c
    assert!((st.title_info_modal.as_ref().unwrap().char_scroll - max_c).abs() < 0.5);
    st.on_touch(1, 520.0, cy, 532, &db); // reverse +120 px immediately
    assert!(
        (st.title_info_modal.as_ref().unwrap().char_scroll - (max_c - 120.0)).abs() < 1.0,
        "must move back immediately with zero edge dead-zone, got {}",
        st.title_info_modal.as_ref().unwrap().char_scroll
    );
    st.on_touch(2, 520.0, cy, 660, &db);

    // 3. A 1-item non-overflowing Related strip never traps vertical modal scrolling.
    let ry = f.body.y + 340.0 * d;
    st.on_touch(0, 500.0, ry, 700, &db);
    st.on_touch(1, 350.0, ry - 90.0, 716, &db);
    st.on_touch(1, 320.0, ry - 180.0, 732, &db);
    assert!(st.title_info_modal.as_ref().unwrap().scroll_y > 0.0, "vertical scroll stays free over 1-item strip");
    st.on_touch(2, 320.0, ry - 180.0, 900, &db);
}

#[test]
fn title_info_sheet_swipes_down_to_dismiss_from_grabber_and_body_top() {
    let db = MangaDb::open_in_memory().unwrap();
    let d = 3.0;
    let mut st = AppState::new(d);
    st.width = 1206.0;
    st.height = 2622.0;
    st.top_ins = 147.0;
    st.bot_ins = 102.0;
    st.desktop = false;
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.third_party_metadata = true;

    let m = add_title(&db, 1, "/a/natsume7", "Natsume Season 7", 1, 1);
    st.open_manga_detail(m, &db);
    st.open_title_info_modal(&db);
    st.title_info_modal.as_mut().unwrap().max_scroll = 900.0;
    let f0 = st.title_info_frame().unwrap();
    assert!(!f0.hung && f0.bar.is_some());

    // 1. Short pull from body top springs cleanly back to rest (0.0) without dismissing.
    let bx = f0.body.x + f0.body.w * 0.5;
    let by = f0.body.y + 120.0 * d;
    st.on_touch(0, bx, by, 0, &db);
    st.on_touch(1, bx, by + 45.0 * d, 40, &db);
    assert!(st.sheet_drag_offset(ModalKind::TitleInfo) > 20.0 * d, "sheet follows finger down");
    assert!(st.title_info_frame().unwrap().panel.y > f0.panel.y, "panel shifts downward");
    st.on_touch(2, bx, by + 45.0 * d, 200, &db); // rested release below threshold
    assert!(st.title_info_modal.is_some(), "short drag must not dismiss");
    assert!(st.needs_scroll_frame(), "spring-back animates");
    for _ in 0..90 {
        st.step_scroll_by(1.0 / 120.0);
    }
    assert_eq!(st.sheet_drag_offset(ModalKind::TitleInfo), 0.0, "sprung cleanly back to 0");
    assert!(!st.needs_scroll_frame(), "settled back to 0 idle wakes");

    // 2. Dragging down inside body while scrolled down scrolls body toward 0 first (does not drag sheet).
    st.title_info_modal.as_mut().unwrap().scroll_y = 400.0;
    st.on_touch(0, bx, by, 500, &db);
    st.on_touch(1, bx, by + 60.0 * d, 530, &db);
    assert_eq!(st.sheet_drag_offset(ModalKind::TitleInfo), 0.0, "body scroll consumes drag while scroll_y > 0");
    assert!(st.title_info_modal.as_ref().unwrap().scroll_y < 400.0);
    st.on_touch(2, bx, by + 60.0 * d, 700, &db);

    // 3. Dragging down on the grabber/header ALWAYS pulls the sheet down even when scrolled down, and dismisses.
    st.title_info_modal.as_mut().unwrap().scroll_y = 400.0;
    let gx = f0.head.x + f0.head.w * 0.5;
    let gy = f0.head.y + 14.0 * d;
    st.on_touch(0, gx, gy, 1000, &db);
    st.on_touch(1, gx, gy + 80.0 * d, 1030, &db);
    st.on_touch(1, gx, gy + 180.0 * d, 1060, &db);
    assert!(st.sheet_drag_offset(ModalKind::TitleInfo) >= 150.0 * d, "grabber drags sheet even when scrolled");
    assert_eq!(st.title_info_modal.as_ref().unwrap().scroll_y, 400.0, "body scroll untouched while dragging header");
    st.on_touch(2, gx, gy + 180.0 * d, 1080, &db);
    for _ in 0..90 {
        st.step_scroll_by(1.0 / 120.0);
    }
    assert!(st.title_info_modal.is_none(), "sheet dismissed cleanly after glide");
    assert!(!st.needs_scroll_frame(), "zero idle wakes after dismiss");
}

#[test]
fn all_phone_grabber_sheets_swipe_down_to_dismiss_and_desktop_panels_do_not() {
    let db = MangaDb::open_in_memory().unwrap();
    let d = 2.0;

    // 1. LibraryPanel on phone
    let mut st = AppState::new(d);
    st.width = 412.0 * d;
    st.height = 915.0 * d;
    st.desktop = false;
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.third_party_metadata = true;
    st.lib_sheet_open = true;
    let p = st.lib_panel().unwrap();
    assert!(p.bar.is_some());
    let gx = p.panel.x + p.panel.w * 0.5;
    let gy = p.panel.y + 14.0 * d;
    st.on_touch(0, gx, gy, 0, &db);
    st.on_touch(1, gx, gy + 160.0 * d, 40, &db);
    assert!(st.sheet_drag_offset(ModalKind::LibraryPanel) > 100.0 * d);
    st.on_touch(2, gx, gy + 160.0 * d, 60, &db);
    for _ in 0..90 {
        st.step_scroll_by(1.0 / 120.0);
    }
    assert!(!st.lib_sheet_open, "LibraryPanel swiped down to dismiss");

    // 2. DownloadSheet on phone
    let m = add_title(&db, 1, "/m/test", "Test Manga", 0, 1);
    st.open_manga_detail(m, &db);
    st.title_menu = Some(TitleMenu::Download);
    let dl = st.dl_sheet().unwrap();
    assert!(dl.bar.is_some());
    let gx = dl.sheet.x + dl.sheet.w * 0.5;
    let gy = dl.sheet.y + 14.0 * d;
    st.on_touch(0, gx, gy, 200, &db);
    st.on_touch(1, gx, gy + 160.0 * d, 240, &db);
    assert!(st.sheet_drag_offset(ModalKind::DownloadSheet) > 100.0 * d);
    st.on_touch(2, gx, gy + 160.0 * d, 260, &db);
    for _ in 0..90 {
        st.step_scroll_by(1.0 / 120.0);
    }
    assert_eq!(st.title_menu, None, "DownloadSheet swiped down to dismiss");

    // 3. ReaderSheet on phone
    st.screen = Screen::Reader;
    st.reader_sheet_open = true;
    let rr = st.reader_sheet_rect();
    let gx = rr.x + rr.w * 0.5;
    let gy = rr.y + 14.0 * d;
    st.on_touch(0, gx, gy, 400, &db);
    st.on_touch(1, gx, gy + 180.0 * d, 440, &db);
    assert!(st.sheet_drag_offset(ModalKind::ReaderSheet) > 100.0 * d);
    st.on_touch(2, gx, gy + 180.0 * d, 460, &db);
    for _ in 0..90 {
        st.step_scroll_by(1.0 / 120.0);
    }
    assert!(!st.reader_sheet_open, "ReaderSheet swiped down to dismiss");

    // 4. Desktop hung TitleInfo dialog does NOT swipe down (no grabber handle).
    let mut desk = AppState::new(1.0);
    desk.width = 1280.0;
    desk.height = 800.0;
    desk.desktop = true;
    desk.settings.look = Look::Modern;
    desk.settings.setup_done = true;
    desk.settings.third_party_metadata = true;
    let m2 = add_title(&db, 1, "/a/desk", "Desk Anime", 1, 1);
    desk.open_manga_detail(m2, &db);
    desk.open_title_info_modal(&db);
    let df = desk.title_info_frame().unwrap();
    assert!(df.hung);
    let gx = df.head.x + df.head.w * 0.5;
    let gy = df.head.y + 14.0;
    desk.on_touch(0, gx, gy, 0, &db);
    desk.on_touch(1, gx, gy + 200.0, 40, &db);
    assert_eq!(desk.sheet_drag_offset(ModalKind::TitleInfo), 0.0, "hung desktop dialog does not drag down");
    desk.on_touch(2, gx, gy + 200.0, 60, &db);
    assert!(desk.title_info_modal.is_some());
}

#[test]
fn title_info_ratings_strip_free_scroll_and_wheel_work_without_triggering_dismiss() {
    let db = MangaDb::open_in_memory().unwrap();
    let d = 3.0;
    let mut st = AppState::new(d);
    st.width = 1170.0; // 390 dp iPhone
    st.height = 2532.0;
    st.desktop = false;
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.third_party_metadata = true;

    let m = add_title(&db, 1, "/a/frieren", "Sousou no Frieren", 1, 1);
    st.open_manga_detail(m.clone(), &db);
    st.open_title_info_modal(&db);
    let ticket = st.detail_meta_ticket;
    st.on_tracking_event(
        Event::TitleMeta {
            ticket,
            manga_id: m.id,
            result: Ok(Some(TitleMetadata {
                anilist_id: 154587,
                title: "Sousou no Frieren".into(),
                scores: (1..=6)
                    .map(|i| holo_track::extras::SiteScore { site: format!("Site {i}"), score_x100: 840 + i * 5, votes: Some(12_000), rank: Some(i), url: String::new() })
                    .collect(),
                scores_complete: true,
                fetched_at: st.tracking_now(),
                ..Default::default()
            })),
        },
        &db,
    );
    let f = st.title_info_frame().unwrap();
    let sy = f.body.y + 190.0 * d;
    {
        let tm = st.title_info_modal.as_mut().unwrap();
        tm.max_scroll = 900.0;
        tm.score_rect = Some(Rect::new(f.body.x + 16.0 * d, sy, f.body.w - 32.0 * d, 112.0 * d));
    }
    let max_s = st.title_info_carousel_max(4);
    assert!(max_s > 100.0, "6 score sites must overflow 390 dp phone card: max_s={max_s}");

    // 1. Horizontal swipe on Ratings strip glides smoothly and never triggers sheet swipe-down-to-dismiss.
    let mid_y = sy + 56.0 * d;
    st.on_touch(0, 900.0, mid_y, 0, &db);
    st.on_touch(1, 780.0, mid_y + 4.0, 16, &db);
    st.on_touch(1, 660.0, mid_y + 8.0, 32, &db);
    assert_eq!(st.sheet_drag_offset(ModalKind::TitleInfo), 0.0, "horizontal ratings drag must not pull sheet down");
    st.on_touch_up_with_vel(660.0, mid_y + 8.0, -2400.0, 0.0, 40, &db);
    let at_lift = st.title_info_modal.as_ref().unwrap().score_scroll;
    assert!(at_lift > 150.0, "ratings strip dragged smoothly: {at_lift}");
    assert!(st.title_info_modal.as_ref().unwrap().score_vel.abs() > 800.0, "inertial fling launched");
    for _ in 0..240 {
        st.step_scroll_by(1.0 / 120.0);
    }
    let settled = st.title_info_modal.as_ref().unwrap().score_scroll;
    assert!(settled > at_lift + 50.0 && settled <= max_s + 0.5, "glided cleanly: {at_lift} -> {settled} (max {max_s})");
    assert_eq!(st.title_info_modal.as_ref().unwrap().score_vel, 0.0);
    assert!(!st.needs_scroll_frame(), "zero idle wakes after settle");

    // 2. Horizontal wheel / trackpad scrolls Ratings strip directly.
    assert!(st.title_info_wheel(f.body.x + 200.0, mid_y, 120.0, 0.0));
    assert!(st.title_info_modal.as_ref().unwrap().score_scroll < settled);
}

#[test]
fn non_library_browse_title_and_charts_reuse_sqlite_cache_without_refetch() {
    let db = MangaDb::open_in_memory().unwrap();
    let now0: u64 = 1_750_000_000_000;

    // 1. Non-library browse title (`id == 0`) fetches once, saves to SQLite `third_party_cache`,
    //    and a fresh AppState (simulating app restart) reopens it instantly with 0 network jobs!
    let mut st = AppState::new(2.0);
    st.clock_ms = now0;
    st.settings.third_party_metadata = true;
    st.settings.third_party_airing = true;
    st.settings.third_party_discovery = true;

    let browsed = MangaItem {
        id: 0,
        source_id: 99,
        url: "/ext/frieren".into(),
        title: "Sousou no Frieren".into(),
        kind: 1,
        in_library: false,
        ..Default::default()
    };
    st.open_manga_detail(browsed.clone(), &db);
    st.open_title_info_modal(&db);
    let ticket = st.detail_meta_ticket;
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchTitleMeta { .. }))));

    st.on_tracking_event(
        Event::TitleMeta {
            ticket,
            manga_id: 0,
            result: Ok(Some(TitleMetadata {
                anilist_id: 154587,
                title: "Sousou no Frieren".into(),
                status: "Finished".into(),
                scores: vec![holo_track::extras::SiteScore { site: "AniList".into(), score_x100: 900, votes: None, rank: None, url: String::new() }],
                scores_complete: true,
                fetched_at: now0 as i64,
                ..Default::default()
            })),
        },
        &db,
    );

    // 3 days later (inside 7-day Finished TTL), a fresh AppState opening the same browsed title makes 0 API calls!
    let mut st2 = AppState::new(2.0);
    st2.clock_ms = now0 + 3 * 86_400_000;
    st2.settings.third_party_metadata = true;
    st2.open_manga_detail(browsed, &db);
    st2.open_title_info_modal(&db);
    assert!(st2.detail_meta.is_some(), "loaded non-library title metadata from SQLite cache");
    assert!(!st2.detail_meta_loading);
    assert!(
        !st2.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchTitleMeta { .. }))),
        "must emit 0 network fetches when Finished title is within 7d SQLite TTL"
    );

    // 2. Discover page 1 & Airing Schedule persist in SQLite and load instantly in a fresh AppState.
    st.open_discover_with_db(Some(&db));
    let dt = st.discover.ticket;
    st.take_cmds();
    st.on_tracking_event(
        Event::Discover {
            ticket: dt,
            kind: DiscoverKind::Trending,
            media: Media::Manga,
            page: 1,
            result: Ok((
                vec![DiscoverItem { anilist_id: 30002, title: "Berserk".into(), media: 0, ..Default::default() }],
                true,
            )),
        },
        &db,
    );
    st.open_airing_schedule_with_db(Some(&db));
    let at = st.airing_ticket;
    st.take_cmds();
    st.on_tracking_event(
        Event::AiringSchedule {
            ticket: at,
            result: Ok(vec![AiringEntry {
                anilist_id: 154587,
                title: "Sousou no Frieren".into(),
                episode: 1,
                airing_at: (now0 / 1000) as i64 + 3600,
                ..Default::default()
            }]),
        },
        &db,
    );

    let mut st3 = AppState::new(2.0);
    st3.clock_ms = now0 + 10 * 60 * 1000; // 10 minutes later (within 2h Discover & 30m Airing TTLs)
    st3.settings.third_party_discovery = true;
    st3.settings.third_party_airing = true;
    st3.open_discover_with_db(Some(&db));
    assert_eq!(st3.discover.items.len(), 1);
    assert_eq!(st3.discover.items[0].title, "Berserk");
    assert!(!st3.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchDiscover { .. }))));

    st3.open_airing_schedule_with_db(Some(&db));
    assert!(st3.airing_schedule.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|v| v.len() == 1)));
    assert!(!st3.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchAiringSchedule { .. }))));
}

#[test]
fn tapping_rating_circle_opens_site_url_and_description_alt_titles_reach_fetch() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.settings.third_party_metadata = true;

    let mut m = MangaItem {
        id: 0,
        source_id: 9,
        url: "/greatest-estate".into(),
        title: "The Greatest Estate Developer (Official)".into(),
        description: "Release: 2025 Alternative Names: - The Greatest Estate Designer - The World's Best Engineer".into(),
        in_library: false,
        kind: 0,
        ..Default::default()
    };
    let m = db.upsert_manga(&m).unwrap();
    st.open_manga_detail(m.clone(), &db);
    st.take_cmds();
    st.open_title_info_modal(&db);

    let cmds = st.take_cmds();
    let (ticket, alts) = cmds
        .iter()
        .find_map(|c| match c {
            AppCmd::Tracking(Job::FetchTitleMeta { ticket, alt_titles, .. }) => Some((*ticket, alt_titles.clone())),
            _ => None,
        })
        .expect("FetchTitleMeta emitted");
    assert!(alts.iter().any(|a| a == "The Greatest Estate Designer"), "{alts:?}");

    st.on_tracking_event(
        Event::TitleMeta {
            ticket,
            manga_id: m.id,
            result: Ok(Some(TitleMetadata {
                anilist_id: 140407,
                mal_id: Some(147272),
                title: "The Greatest Estate Developer".into(),
                scores: vec![
                    SiteScore { site: "MyAnimeList".into(), score_x100: 910, votes: Some(80_000), rank: Some(12), url: "https://myanimelist.net/manga/147272".into() },
                    // Empty URL exercises cached fallback resolution too.
                    SiteScore { site: "AniList".into(), score_x100: 870, votes: None, rank: None, url: String::new() },
                ],
                scores_complete: true,
                fetched_at: 1000,
                ..Default::default()
            })),
        },
        &db,
    );

    let body = st.title_info_frame().unwrap().body;
    let r0 = Rect::new(body.x + 20.0, body.y + 120.0, 140.0, 110.0);
    let r1 = Rect::new(body.x + 180.0, body.y + 120.0, 140.0, 110.0);
    st.title_info_modal.as_mut().unwrap().score_hits = vec![(r0, 0), (r1, 1)];

    st.title_info_tap(r0.x + 70.0, r0.y + 55.0, &db);
    let opened0: Vec<String> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::OpenInBrowser { url } => Some(url.0),
            _ => None,
        })
        .collect();
    assert_eq!(opened0, vec!["https://myanimelist.net/manga/147272"]);

    st.title_info_tap(r1.x + 70.0, r1.y + 55.0, &db);
    let opened1: Vec<String> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::OpenInBrowser { url } => Some(url.0),
            _ => None,
        })
        .collect();
    assert_eq!(opened1, vec!["https://anilist.co/manga/140407"]);
}

#[test]
fn airing_schedule_labels_multi_day_headers_distinctly() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.settings.third_party_airing = true;
    st.tz_offset_ms = 7 * 3_600_000; // UTC+7
    // 2026-12-23 00:42 local (UTC+7) -> 2026-12-22 17:42 UTC
    let day_ms = 86_400_000i64;
    let local_midnight_utc_s = (20_810 * day_ms - st.tz_offset_ms) / 1000;
    st.clock_ms = (local_midnight_utc_s * 1000 + 42 * 60_000) as u64;
    st.open_airing_schedule();
    let ticket = st.airing_ticket;
    st.take_cmds();

    let entry = |id: i64, airing_at: i64| AiringEntry {
        anilist_id: id,
        title: format!("Anime {id}"),
        episode: 1,
        airing_at,
        ..Default::default()
    };
    st.on_tracking_event(
        Event::AiringSchedule {
            ticket,
            result: Ok(vec![
                entry(1, local_midnight_utc_s - 30 * 60),              // 23:30 Yesterday local
                entry(2, local_midnight_utc_s + 2 * 3600),             // 02:00 Today local
                entry(3, local_midnight_utc_s + 86_400 + 3600),        // +1d Tomorrow
                entry(4, local_midnight_utc_s + 2 * 86_400 + 3600),    // +2d Fri, Dec 25
                entry(5, local_midnight_utc_s + 3 * 86_400 + 3600),    // +3d Sat, Dec 26
                entry(6, local_midnight_utc_s + 7 * 86_400 + 3600),    // +7d Wed, Dec 30
                entry(7, local_midnight_utc_s + 10 * 86_400 + 3600),   // +10d Jan 2, 2027
            ]),
        },
        &db,
    );

    let headers = |st: &AppState| -> Vec<String> {
        st.airing_rows()
            .into_iter()
            .filter_map(|r| match r {
                AiringRow::Header(h) => Some(h),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        headers(&st),
        vec![
            "Yesterday",
            "Today",
            "Tomorrow",
            "Fri, Dec 25",
            "Sat, Dec 26",
            "Wed, Dec 30",
            "Jan 2, 2027",
        ]
    );

    st.on_system_look(false, "id-ID");
    assert_eq!(
        headers(&st),
        vec![
            "Kemarin",
            "Hari ini",
            "Besok",
            "Jum, 25 Des",
            "Sab, 26 Des",
            "Rab, 30 Des",
            "2 Jan 2027",
        ]
    );

    st.on_system_look(false, "ja-JP");
    assert_eq!(
        headers(&st),
        vec![
            "昨日",
            "今日",
            "明日",
            "12月25日（金）",
            "12月26日（土）",
            "12月30日（水）",
            "2027年1月2日",
        ]
    );
}

#[test]
fn airing_alert_bell_settings_persistence_and_deduplicated_sync() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.settings.setup_done = true;
    db.save_settings(&st.settings).unwrap();
    let anime = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/a/frieren".into(),
            title: "Frieren: Beyond Journey's End".into(),
            in_library: true,
            kind: 1,
            ..Default::default()
        })
        .unwrap();
    let manga = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/m/berserk".into(),
            title: "Berserk".into(),
            in_library: true,
            kind: 0,
            ..Default::default()
        })
        .unwrap();
    st.load_from_db(&db);
    st.clock_ms = 1_700_000_000_000;
    st.tz_offset_ms = 0;

    // Hidden when third_party_airing is off.
    assert!(st.settings_rows(SettingsSection::Browse).iter().all(|r| r.0 != "Airing alerts"));
    st.detail_manga = Some(anime.clone());
    assert!(!st.detail_airing_bell_shown());

    // Turn on airing schedule: row appears and bell appears only for in-library non-private anime.
    st.settings.third_party_airing = true;
    st.settings.airing_alert_mins = 0;
    assert!(st.settings_rows(SettingsSection::Browse).iter().any(|r| r.0 == "Airing alerts"));
    assert!(st.detail_airing_bell_shown());
    st.detail_manga = Some(manga);
    assert!(!st.detail_airing_bell_shown());
    st.detail_manga = Some(anime.clone());

    let now_s = st.tracking_now() / 1000;
    st.on_airing_schedule_loaded(
        st.airing_ticket,
        Ok(vec![AiringEntry {
            anilist_id: 154587,
            mal_id: Some(52991),
            title: "Frieren: Beyond Journey's End".into(),
            alt_titles: vec![],
            cover_url: String::new(),
            episode: 7,
            airing_at: now_s + 1800,
            total_episodes: 28,
            score: Some(93),
            format: "TV".into(),
        }]),
        &db,
    );

    // Turning bell ON with lead=0 auto-enables default 30 min and emits SyncAiringAlerts.
    st.cmds.clear();
    st.toggle_airing_notify(anime.id, &db);
    assert_eq!(st.settings.airing_alert_mins, 30);
    assert!(db.get_manga_by_id(anime.id).unwrap().unwrap().airing_notify);
    let synced: Vec<Vec<AiringAlert>> = st
        .cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::SyncAiringAlerts(v) => Some(v.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(synced.len(), 1);
    assert_eq!(synced[0].len(), 1);
    assert_eq!(synced[0][0].episode, 7);
    assert_eq!(synced[0][0].lead_mins, 30);

    // Re-running sync with identical state emits nothing (deduplicated).
    st.cmds.clear();
    st.sync_airing_alerts(&db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SyncAiringAlerts(_))));

    // Removing from library clears airing_notify in DB and emits empty alert list.
    db.set_in_library(anime.id, false, 0).unwrap();
    assert!(!db.get_manga_by_id(anime.id).unwrap().unwrap().airing_notify);
    st.settings.third_party_airing = false;
    st.cmds.clear();
    st.sync_airing_alerts(&db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SyncAiringAlerts(v) if v.is_empty())));
}

#[test]
fn novel_title_info_and_discover_use_novel_media_and_separate_cache() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.settings.third_party_metadata = true;
    st.settings.third_party_discovery = true;
    st.clock_ms = 1_700_000_000_000;

    let novel = MangaItem {
        source_id: 9001,
        url: "/series/mushoku-tensei/".into(),
        title: "Mushoku Tensei".into(),
        kind: MediaKind::Novel.as_i32(),
        in_library: false,
        ..Default::default()
    };
    st.open_manga_detail(novel.clone(), &db);
    assert!(st.info_button_shown());
    st.take_cmds();
    st.open_title_info_modal(&db);
    assert_eq!(st.title_info_modal.as_ref().unwrap().media, 2);
    let ticket = st
        .take_cmds()
        .into_iter()
        .find_map(|c| match c {
            AppCmd::Tracking(Job::FetchTitleMeta { media, ticket, .. }) => {
                assert_eq!(media, Media::Novel);
                Some(ticket)
            }
            _ => None,
        })
        .expect("FetchTitleMeta for Novel emitted");

    st.on_tracking_event(
        Event::TitleMeta {
            ticket,
            manga_id: 0,
            result: Ok(Some(TitleMetadata {
                anilist_id: 85470,
                mal_id: Some(70261),
                title: "Mushoku Tensei".into(),
                format: "Novel".into(),
                volumes: 26,
                scores_complete: true,
                fetched_at: 1_700_000_000_000,
                ..Default::default()
            })),
        },
        &db,
    );
    assert!(db.get_third_party_cache("meta:2:mushoku tensei").is_some(), "novel cached under meta:2:");
    assert!(db.get_third_party_cache("meta:0:mushoku tensei").is_none(), "must not collide with manga meta:0:");

    // Opening Discover from the Novels tab defaults to Media::Novel and emits FetchDiscover { media: Novel }.
    st.settings.media_kind = MediaKind::Novel;
    st.take_cmds();
    st.open_discover_with_db(Some(&db));
    assert_eq!(st.discover.media, Media::Novel);
    assert_eq!(st.discover_media_index(), 2);
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::Tracking(Job::FetchDiscover { media: Media::Novel, .. }))));

    // Tapping the Manga / Anime / Novels segmented control selects each media kind cleanly.
    let (_, media_btn) = st.discover_controls_rect();
    st.discover_tap(media_btn.x + media_btn.w * 0.16, media_btn.y + media_btn.h * 0.5, &db);
    assert_eq!(st.discover.media, Media::Manga);
    st.discover_tap(media_btn.x + media_btn.w * 0.50, media_btn.y + media_btn.h * 0.5, &db);
    assert_eq!(st.discover.media, Media::Anime);
    st.discover_tap(media_btn.x + media_btn.w * 0.84, media_btn.y + media_btn.h * 0.5, &db);
    assert_eq!(st.discover.media, Media::Novel);
}
