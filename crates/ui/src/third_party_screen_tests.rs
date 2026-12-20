//! Headless GPU rendering smoke & layout tests for optional third-party screens & widgets:
//! - Browse -> Discover banner & `Screen::Discover` (Trending / This Season / Top Rated)
//! - Anime Updates -> Airing banner & `Screen::AiringSchedule`
//! - Title Detail -> Banner, extra metadata line, Related & Recommendations carousels
//! - Settings -> Tracking -> `Screen::TrackingImport`

use holo_track::extras::{
    AiringEntry, DiscoverItem, DiscoverKind, RecommendedTitle, RelatedTitle, RemoteListItem,
    TitleMetadata,
};
use holo_track::{Event, Media, ANILIST};
use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem, MediaKind, ThemeMode};
use manga_core::ui::{AppState, BrowseSubTab, MainTab, Screen, TrackerAccount};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

fn render_once(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) {
    let mut batch = Batch::new();
    st.fit_frame();
    draw_app(gl, r, pages, &mut batch, st);
    assert!(batch.len() > 0, "screen {:?} drew instances", st.screen);
}

#[test]
fn all_third_party_screens_render_cleanly_in_modern_and_classic() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);

    for (look, dark, desktop, w, h, d) in [
        (Look::Modern, true, false, 1080.0, 2400.0, 3.0),
        (Look::Modern, false, true, 1280.0, 800.0, 1.0),
        (Look::Classic, true, false, 1080.0, 2400.0, 3.0),
    ] {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(d);
        st.desktop = desktop;
        st.width = w;
        st.height = h;
        st.settings.look = look;
        st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
        st.settings.third_party_metadata = true;
        st.settings.third_party_airing = true;
        st.settings.third_party_discovery = true;
        st.clock_ms = 1_750_000_000_000;
        st.tracking.usable.push(ANILIST);
        st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo".into(), expired: false });

        // 1. Browse with Discover banner (even with 0 extensions)
        st.screen = Screen::Main(MainTab::Browse);
        st.browse_subtab = BrowseSubTab::Sources;
        render_once(&gl, &mut r, &mut pages, &mut st);

        // 2. Screen::Discover with populated chart
        st.open_discover();
        let ticket = st.discover.ticket;
        st.on_tracking_event(
            Event::Discover {
                ticket,
                kind: DiscoverKind::Trending,
                media: Media::Manga,
                page: 1,
                result: Ok((
                    (1..=12)
                        .map(|i| DiscoverItem {
                            anilist_id: 1000 + i,
                            title: format!("Trending Manga #{i}"),
                            media: 0,
                            score: Some(80 + (i % 15) as i32),
                            ..Default::default()
                        })
                        .collect(),
                    true,
                )),
            },
            &db,
        );
        render_once(&gl, &mut r, &mut pages, &mut st);

        // 3. Anime Updates with AiringBanner
        st.set_media_kind(MediaKind::Anime, &db);
        st.screen = Screen::Main(MainTab::Updates);
        render_once(&gl, &mut r, &mut pages, &mut st);

        // 4. Screen::AiringSchedule
        st.open_airing_schedule();
        let at = st.airing_ticket;
        let now_s = (st.clock_ms / 1000) as i64;
        st.on_tracking_event(
            Event::AiringSchedule {
                ticket: at,
                result: Ok(vec![
                    AiringEntry { anilist_id: 1, title: "Frieren S2".into(), episode: 4, airing_at: now_s + 7200, score: Some(91), ..Default::default() },
                    AiringEntry { anilist_id: 2, title: "Dandadan S2".into(), episode: 7, airing_at: now_s + 95_000, score: Some(85), ..Default::default() },
                ]),
            },
            &db,
        );
        render_once(&gl, &mut r, &mut pages, &mut st);

        // 5. Title Detail with Info button + on-demand Title Info Modal (multi-site ratings, details, characters, related, recommendations)
        let m = db
            .upsert_manga(&MangaItem { source_id: 10, url: "/a/frieren".into(), title: "Frieren".into(), in_library: true, kind: 1, ..Default::default() })
            .unwrap();
        let chs = vec![ChapterItem { manga_id: m.id, url: "/a/frieren/1".into(), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() }];
        db.refresh_chapters(m.id, &chs, 1_750_000_000_000).unwrap();
        st.open_manga_detail(m.clone(), &db);
        render_once(&gl, &mut r, &mut pages, &mut st);
        st.open_title_info_modal(&db);
        render_once(&gl, &mut r, &mut pages, &mut st); // Loading state
        let mt = st.detail_meta_ticket;
        st.on_tracking_event(
            Event::TitleMeta {
                ticket: mt,
                manga_id: m.id,
                result: Ok(Some(TitleMetadata {
                    anilist_id: 154587,
                    mal_id: Some(52991),
                    title: "Sousou no Frieren".into(),
                    native_title: "葬送のフリーレン".into(),
                    average_score: Some(90),
                    format: "TV".into(),
                    season: "Fall 2023".into(),
                    start_year: Some(2023),
                    total: 28,
                    duration_mins: 24,
                    status: "Finished".into(),
                    popularity: Some(509_141),
                    favourites: Some(58_444),
                    studios: vec!["MADHOUSE".into()],
                    genres: vec!["Adventure".into(), "Drama".into(), "Fantasy".into()],
                    description: "An elf mage reflects on mortality and companionship after defeating the Demon King.".into(),
                    next_airing_ep: Some(29),
                    next_airing_at: Some(now_s + 100_000),
                    scores: vec![
                        holo_track::extras::SiteScore { site: "MyAnimeList".into(), score_x100: 924, votes: Some(961_923), rank: Some(1), url: "https://myanimelist.net/anime/52991".into() },
                        holo_track::extras::SiteScore { site: "AniList".into(), score_x100: 900, votes: None, rank: None, url: "https://anilist.co/anime/154587".into() },
                        holo_track::extras::SiteScore { site: "Kitsu".into(), score_x100: 889, votes: None, rank: None, url: "https://kitsu.app/anime/46474".into() },
                        holo_track::extras::SiteScore { site: "Shikimori".into(), score_x100: 924, votes: None, rank: None, url: "https://shikimori.one/animes/52991".into() },
                    ],
                    scores_complete: true,
                    characters: vec![holo_track::extras::CharacterInfo {
                        anilist_id: 176754,
                        name: "Frieren".into(),
                        role: "Main".into(),
                        voice_actor: "Atsumi Tanezaki".into(),
                        ..Default::default()
                    }],
                    relations: vec![RelatedTitle { anilist_id: 118586, title: "Frieren Manga".into(), media: 0, relation: "Source".into(), ..Default::default() }],
                    recommendations: vec![RecommendedTitle { anilist_id: 1, title: "Dungeon Meshi".into(), media: 1, score: Some(86), ..Default::default() }],
                    fetched_at: st.clock_ms as i64,
                    ..Default::default()
                })),
            },
            &db,
        );
        render_once(&gl, &mut r, &mut pages, &mut st); // Loaded modal state
        assert!(st.title_info_modal.as_ref().unwrap().char_rect.is_some());
        assert!(st.title_info_modal.as_ref().unwrap().rel_rect.is_some());
        assert!(st.title_info_modal.as_ref().unwrap().rec_rect.is_some());
        st.close_title_info_modal();

        // 6. Screen::TrackingImport with cover thumbs
        st.open_tracking_import(&db);
        let it = st.tracking.import.as_ref().unwrap().ticket;
        let im = st.tracking.import.as_ref().unwrap().media;
        st.on_tracking_event(
            Event::UserList {
                ticket: it,
                tracker: ANILIST,
                media: im,
                results: Ok(vec![RemoteListItem {
                    tracker_id: ANILIST,
                    media: if im == Media::Anime { 1 } else { 0 },
                    remote_id: 99,
                    title: "Vinland Saga".into(),
                    cover_url: "https://img/vs.jpg".into(),
                    status: 1,
                    progress: 14,
                    total: 24,
                    ..Default::default()
                }]),
            },
            &db,
        );
        render_once(&gl, &mut r, &mut pages, &mut st);
    }
}

#[test]
fn title_info_modal_clips_strictly_within_body_at_all_scroll_offsets() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();

    for (look, dark, desktop, w, h, d) in [
        (Look::Modern, true, true, 1152.0, 768.0, 1.0),
        (Look::Modern, false, true, 1280.0, 800.0, 1.0),
        (Look::Modern, true, false, 1080.0, 2340.0, 3.0),
        (Look::Classic, true, true, 1152.0, 768.0, 1.0),
    ] {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(d);
        st.desktop = desktop;
        st.width = w;
        st.height = h;
        st.settings.look = look;
        st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
        st.settings.third_party_metadata = true;
        st.clock_ms = 1_750_000_000_000;
        let m = db
            .upsert_manga(&MangaItem { source_id: 10, url: "/a/frieren".into(), title: "Sousou no Frieren".into(), in_library: true, kind: 1, ..Default::default() })
            .unwrap();
        st.open_manga_detail(m.clone(), &db);
        st.open_title_info_modal(&db);
        let mt = st.detail_meta_ticket;
        let now_s = (st.clock_ms / 1000) as i64;
        st.on_tracking_event(
            Event::TitleMeta {
                ticket: mt,
                manga_id: m.id,
                result: Ok(Some(TitleMetadata {
                    anilist_id: 154587,
                    mal_id: Some(52991),
                    title: "Sousou no Frieren".into(),
                    native_title: "葬送のフリーレン".into(),
                    average_score: Some(90),
                    format: "TV".into(),
                    season: "Fall 2023".into(),
                    start_year: Some(2023),
                    total: 28,
                    duration_mins: 24,
                    status: "Finished".into(),
                    popularity: Some(509_141),
                    favourites: Some(58_444),
                    studios: vec!["MADHOUSE".into()],
                    genres: vec!["Adventure".into(), "Drama".into(), "Fantasy".into(), "Slice of Life".into()],
                    description: "An elf mage reflects on mortality and companionship after defeating the Demon King. ".repeat(8),
                    next_airing_ep: Some(29),
                    next_airing_at: Some(now_s + 100_000),
                    scores: (1..=8)
                        .map(|i| holo_track::extras::SiteScore { site: format!("Site {i}"), score_x100: 850 + i * 5, votes: Some(12_000), rank: Some(i), url: String::new() })
                        .collect(),
                    scores_complete: true,
                    characters: (1..=6)
                        .map(|i| holo_track::extras::CharacterInfo {
                            anilist_id: 100 + i,
                            name: format!("Character {i}"),
                            role: if i <= 2 { "Main".into() } else { "Supporting".into() },
                            voice_actor: format!("Actor {i}"),
                            ..Default::default()
                        })
                        .collect(),
                    relations: (1..=5)
                        .map(|i| RelatedTitle { anilist_id: 200 + i, title: format!("Related {i}"), media: 1, relation: "Sequel".into(), ..Default::default() })
                        .collect(),
                    recommendations: (1..=5)
                        .map(|i| RecommendedTitle { anilist_id: 300 + i, title: format!("Rec {i}"), media: 1, score: Some(88), ..Default::default() })
                        .collect(),
                    fetched_at: st.clock_ms as i64,
                    ..Default::default()
                })),
            },
            &db,
        );
        let f = st.title_info_frame().unwrap();
        // Prime max_scroll
        let mut prime = Batch::new();
        crate::third_party_draw::draw_title_info_modal(&gl, &mut r, &mut prime, &mut st);
        let max_s = st.title_info_modal.as_ref().unwrap().max_scroll;
        assert!(max_s > 50.0, "modal should be scrollable for rich metadata");

        for frac in [0.0_f32, 0.12, 0.35, 0.68, 1.0] {
            let tm = st.title_info_modal.as_mut().unwrap();
            tm.scroll_y = max_s * frac;
            tm.score_scroll = 48.0 * d;
            tm.char_scroll = 64.0 * d;
            tm.rel_scroll = 52.0 * d;
            tm.rec_scroll = 78.0 * d;
            let mut batch = Batch::new();
            crate::third_party_draw::draw_title_info_modal(&gl, &mut r, &mut batch, &mut st);
            let side_pad = if f.hung { 24.0 } else { manga_core::ui::glass_parts::SIDE_DP } * d;
            let box_x0 = f.body.x + side_pad;
            let box_x1 = f.body.x + f.body.w - side_pad;
            let car_rects: Vec<manga_draw::Rect> = {
                let m = st.title_info_modal.as_ref().unwrap();
                [m.score_rect, m.char_rect, m.rel_rect, m.rec_rect].into_iter().flatten().collect()
            };
            for inst in batch.instances() {
                if inst.color[3] <= 0.0001 || inst.rect[2] <= 0.0 || inst.rect[3] <= 0.0 {
                    continue; // hidden / collapsed
                }
                // Skip full-width dim scrim and panel drop shadow (params[2] > 0 is glow spread).
                if inst.rect[2] >= w - 1.0 && inst.rect[1] <= 0.5 {
                    continue;
                }
                if inst.params[2] > 0.0 {
                    continue;
                }
                let left = inst.rect[0];
                let right = inst.rect[0] + inst.rect[2];
                let top = inst.rect[1];
                let bot = inst.rect[1] + inst.rect[3];
                assert!(
                    top >= f.panel.y - 1.0 && bot <= f.panel.y + f.panel.h + 1.0,
                    "instance leaked outside modal panel at scroll frac={frac} ({look:?} desktop={desktop}): rect={:?} panel={:?}",
                    inst.rect,
                    f.panel
                );
                // Panel chrome slices (full sheet width or 1 dp left/right sheet rim) span panel height.
                let is_panel_chrome = ((left - f.panel.x).abs() <= d + 1.0 && (right - (f.panel.x + f.panel.w)).abs() <= d + 1.0)
                    || (inst.rect[2] <= d + 0.5 && ((left - f.panel.x).abs() <= 0.5 || (right - (f.panel.x + f.panel.w)).abs() <= 0.5));
                if !is_panel_chrome && top >= f.head.y + f.head.h - 0.5 {
                    assert!(
                        bot <= f.body.y + f.body.h + 0.5,
                        "body content leaked below body.y+body.h at scroll frac={frac} ({look:?} desktop={desktop}): rect={:?} body={:?}",
                        inst.rect,
                        f.body
                    );
                    // Any carousel item intersecting a carousel strip must stay strictly inside [box_x0, box_x1].
                    let in_carousel = car_rects.iter().any(|cr| top >= cr.y - 1.0 && bot <= cr.y + cr.h + 1.0);
                    if in_carousel {
                        assert!(
                            left >= box_x0 - 0.5 && right <= box_x1 + 0.5,
                            "carousel item leaked outside horizontal box [{box_x0}, {box_x1}] at scroll frac={frac} ({look:?} desktop={desktop}): rect={:?}",
                            inst.rect
                        );
                    }
                }
            }
        }
        // Verify Modern Editorial Sheet uses borderless elevated tonal cards (zero hollow wireframe borders)
        // and records a valid horizontal score_rect for the Ratings circular-ring strip.
        if look == Look::Modern {
            st.title_info_modal.as_mut().unwrap().scroll_y = 0.0;
            let mut batch = Batch::new();
            crate::third_party_draw::draw_title_info_modal(&gl, &mut r, &mut batch, &mut st);
            assert!(
                st.title_info_modal.as_ref().unwrap().score_rect.is_some(),
                "expected Modern horizontal ratings ring card score_rect ({desktop})"
            );
            let pal = crate::palette::palette(&st);
            let dark_m = crate::glass::is_dark(pal);
            let over = if dark_m { 0xFFFFFFu32 } else { 0x000000u32 };
            let alpha = if dark_m { 0.058_f32 } else { 0.045_f32 };
            let mix = |sh: u32| {
                let b = ((pal.glass >> sh) & 0xFF) as f32 / 255.0;
                let o = ((over >> sh) & 0xFF) as f32 / 255.0;
                b * (1.0 - alpha) + o * alpha
            };
            let tonal = [mix(16), mix(8), mix(0)];
            let has_tonal_card = batch.instances().iter().any(|i| {
                (i.color[0] - tonal[0]).abs() < 0.02
                    && (i.color[1] - tonal[1]).abs() < 0.02
                    && (i.color[2] - tonal[2]).abs() < 0.02
                    && i.rect[2] >= 100.0 * d
                    && i.rect[3] >= 20.0 * d
            });
            assert!(has_tonal_card, "expected borderless elevated tonal cards in Modern Editorial modal ({desktop})");
        }
        // Verify circular rating rings + mid-swipe-down drag render cleanly with faded scrim.
        if !desktop {
            st.title_info_modal.as_mut().unwrap().scroll_y = 0.0;
            st.sheet_drag.kind = Some(manga_core::ui::ModalKind::TitleInfo);
            st.sheet_drag.panel_h = f.panel.h;
            st.sheet_drag.y = 140.0 * d;
            let mut batch = Batch::new();
            crate::third_party_draw::draw_title_info_modal(&gl, &mut r, &mut batch, &mut st);
            assert!(!batch.is_empty(), "mid-swipe modal rendered cleanly");
            st.sheet_drag = Default::default();
        }
    }
}

#[test]
fn discover_covers_and_badges_clip_together_without_orphans() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();

    // iPhone 18 Pro portrait (`1206x2622` @ 3x) where row 3 sits partially behind the bottom tab bar,
    // plus desktop scrolled so row 1 is partially above grid_top.
    for (desktop, w, h, d, scroll_y) in [
        (false, 1206.0, 2622.0, 3.0, 0.0),
        (true, 1280.0, 800.0, 1.0, 160.0),
    ] {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(d);
        st.desktop = desktop;
        st.width = w;
        st.height = h;
        st.settings.look = Look::Modern;
        st.settings.theme_mode = ThemeMode::Light;
        st.settings.third_party_discovery = true;
        st.set_media_kind(MediaKind::Anime, &db);
        st.open_discover();
        let ticket = st.discover.ticket;
        st.on_tracking_event(
            Event::Discover {
                ticket,
                kind: DiscoverKind::Trending,
                media: Media::Anime,
                page: 1,
                result: Ok((
                    (1..=15)
                        .map(|i| DiscoverItem {
                            anilist_id: 2000 + i,
                            title: format!("Anime Title #{i}"),
                            media: 1,
                            score: Some(85),
                            ..Default::default()
                        })
                        .collect(),
                    true,
                )),
            },
            &db,
        );
        st.scroll_y = scroll_y;
        let mut batch = Batch::new();
        crate::third_party_draw::draw_discover(&gl, &mut r, &mut batch, &mut st);
        let grid_top = st.discover_grid_top();
        let draw_bot = if !desktop { st.height } else { st.page_bottom() };
        // Every dark translucent score pill (alpha ~0.72, h ~18*d) must sit strictly inside a visible
        // cover rectangle drawn at the same (x, y) range, never floating orphaned over empty space.
        let visible_covers: Vec<[f32; 4]> = batch
            .instances()
            .iter()
            .filter(|i| i.color[3] > 0.9 && i.rect[2] >= 70.0 * d && i.rect[3] >= 5.0 * d && i.rect[1] >= grid_top - 0.5 && i.rect[1] + i.rect[3] <= draw_bot + 0.5)
            .map(|i| i.rect)
            .collect();
        let score_pills: Vec<[f32; 4]> = batch
            .instances()
            .iter()
            .filter(|i| (i.color[3] - 0.72).abs() < 0.05 && i.rect[3] <= 20.0 * d && i.rect[2] <= 80.0 * d)
            .map(|i| i.rect)
            .collect();
        assert!(!score_pills.is_empty(), "expected score pills on discover grid");
        for pill in &score_pills {
            let covered = visible_covers.iter().any(|c| {
                pill[0] >= c[0] - 1.0
                    && pill[0] + pill[2] <= c[0] + c[2] + 1.0
                    && pill[1] >= c[1] - 1.0
                    && pill[1] + pill[3] <= c[1] + c[3] + 1.0
            });
            assert!(covered, "orphaned score pill {pill:?} with no backing visible cover (desktop={desktop}, scroll_y={scroll_y})");
        }
    }
}

#[test]
fn discover_sticky_bar_never_flickers_on_scroll_or_media_switch() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut page_pass = manga_platform::page_pass::PagePass::new(&gl);

    for (desktop, w, h, d) in [(false, 1206.0, 2622.0, 3.0), (true, 1280.0, 800.0, 1.0)] {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(d);
        st.desktop = desktop;
        st.width = w;
        st.height = h;
        st.settings.look = Look::Modern;
        st.settings.frosted_glass = true;
        st.settings.third_party_discovery = true;
        st.set_media_kind(MediaKind::Anime, &db);
        st.open_discover();
        let load_items = |st: &mut AppState, media: Media| {
            let ticket = st.discover.ticket;
            let kind = st.discover.kind;
            st.on_tracking_event(
                Event::Discover {
                    ticket,
                    kind,
                    media,
                    page: 1,
                    result: Ok((
                        (1..=24)
                            .map(|i| DiscoverItem {
                                anilist_id: 5000 + i,
                                title: format!("Discover Item #{i} With Long Title"),
                                media: if media == Media::Anime { 1 } else { 0 },
                                score: Some(88),
                                ..Default::default()
                            })
                            .collect(),
                        true,
                    )),
                },
                &db,
            );
        };
        load_items(&mut st, Media::Anime);
        // Switch Anime chart to index 2 ("Top Rated") and settle all springs.
        st.discover_switch_kind(DiscoverKind::TopRated);
        load_items(&mut st, Media::Anime);
        let mut batch = Batch::new();
        crate::draw_ui::draw_app(&gl, &mut r, &mut page_pass, &mut batch, &mut st);
        st.advance_motion_ms(1500.0);
        crate::draw_ui::draw_app(&gl, &mut r, &mut page_pass, &mut batch, &mut st);
        assert!(!st.needs_scroll_frame(), "settled discover page must be idle (desktop={desktop})");
        assert!(!manga_core::motion::knobs_moving(), "knobs must be settled (desktop={desktop})");

        // Scrolling back and forth across arbitrary offsets must NEVER trigger sticky segmented knobs/lifts.
        for scroll_y in [0.0f32, 120.0, 360.0, 540.0, 210.0, 48.0, 0.0] {
            st.scroll_y = scroll_y;
            crate::draw_ui::draw_app(&gl, &mut r, &mut page_pass, &mut batch, &mut st);
            assert!(
                !manga_core::motion::knobs_moving(),
                "sticky Discover controls woke up on scroll_y={scroll_y} (desktop={desktop})"
            );
        }

        // Switching Anime (3 tabs, index 2) -> Manga (2 tabs, index 1) must keep every thumb inside seg_rect.
        st.discover_switch_media(Media::Manga);
        load_items(&mut st, Media::Manga);
        let (seg_rect, media_rect) = st.discover_controls_rect();
        crate::draw_ui::draw_app(&gl, &mut r, &mut page_pass, &mut batch, &mut st);
        let shift = st.frame_shift();
        let seg_x0 = seg_rect.x + shift;
        let seg_x1 = seg_x0 + seg_rect.w;
        let med_x0 = media_rect.x + shift;
        let med_x1 = med_x0 + media_rect.w;
        for inst in batch.instances() {
            let cy = inst.rect[1] + inst.rect[3] * 0.5;
            if inst.rect[2] > 0.0
                && cy >= seg_rect.y
                && cy <= seg_rect.y + seg_rect.h
                && inst.rect[3] <= seg_rect.h + 2.0
                && inst.rect[0] >= shift - 1.0
            {
                let in_seg = inst.rect[0] >= seg_x0 - 4.0 * d && inst.rect[0] + inst.rect[2] <= seg_x1 + 4.0 * d;
                let in_med = inst.rect[0] >= med_x0 - 4.0 * d && inst.rect[0] + inst.rect[2] <= med_x1 + 4.0 * d;
                assert!(
                    in_seg || in_med,
                    "Discover segment overshot track on 3->2 tab switch (desktop={desktop}): inst={:?} seg=({seg_x0}..{seg_x1}) med=({med_x0}..{med_x1})",
                    inst.rect
                );
            }
        }
        for _ in 0..90 {
            st.advance_motion_ms(16.7);
            crate::draw_ui::draw_app(&gl, &mut r, &mut page_pass, &mut batch, &mut st);
        }
        assert!(
            !st.needs_scroll_frame() && !st.indicator_drawn && !st.spinner_drawn,
            "Discover must rest at 0 FPS after settling (desktop={desktop}, needs={}, ind={}, spin={})",
            st.needs_scroll_frame(),
            st.indicator_drawn,
            st.spinner_drawn
        );
    }
}

#[test]
fn character_supporting_scrim_is_uniform_across_clipped_and_unclipped_cards_and_scores_are_clickable() {
    use holo_track::Job;
    use manga_core::ui::AppCmd;

    let db = MangaDb::open_in_memory().unwrap();
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();

    for (look, label) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
        let mut st = AppState::new(2.0);
        st.width = 780.0;
        st.height = 1688.0;
        st.desktop = false;
        st.settings.third_party_metadata = true;
        st.settings.look = look;
        st.settings.theme_mode = ThemeMode::Dark;

        let m = db
            .upsert_manga(&MangaItem {
                id: 0,
                source_id: 1,
                url: "/witch".into(),
                title: "The World's Strongest Witch".into(),
                in_library: true,
                kind: 1,
                ..Default::default()
            })
            .unwrap();
        st.open_manga_detail(m.clone(), &db);
        st.open_title_info_modal(&db);
        let ticket = st
            .take_cmds()
            .into_iter()
            .find_map(|c| match c {
                AppCmd::Tracking(Job::FetchTitleMeta { ticket, .. }) => Some(ticket),
                _ => None,
            })
            .unwrap();
        st.on_tracking_event(
            Event::TitleMeta {
                ticket,
                manga_id: m.id,
                result: Ok(Some(TitleMetadata {
                    anilist_id: 154587,
                    mal_id: Some(52991),
                    title: "The World's Strongest Witch".into(),
                    average_score: Some(84),
                    format: "TV".into(),
                    status: "Finished".into(),
                    scores: vec![
                        holo_track::extras::SiteScore { site: "MyAnimeList".into(), score_x100: 857, votes: Some(20_000), rank: Some(131), url: "https://myanimelist.net/anime/52991".into() },
                        holo_track::extras::SiteScore { site: "AniList".into(), score_x100: 840, votes: None, rank: None, url: "https://anilist.co/anime/154587".into() },
                        holo_track::extras::SiteScore { site: "Kitsu".into(), score_x100: 801, votes: None, rank: None, url: "https://kitsu.app/anime/overgeared".into() },
                    ],
                    scores_complete: true,
                    characters: (1..=6)
                        .map(|i| holo_track::extras::CharacterInfo {
                            anilist_id: 100 + i,
                            name: format!("Char {i}"),
                            role: "Supporting".into(),
                            voice_actor: format!("VA {i}"),
                            ..Default::default()
                        })
                        .collect(),
                    fetched_at: 1000,
                    ..Default::default()
                })),
            },
            &db,
        );

        let mut batch = Batch::new();
        crate::third_party_draw::draw_title_info_modal(&gl, &mut r, &mut batch, &mut st);
        let hits = st.title_info_modal.as_ref().unwrap().score_hits.clone();
        assert_eq!(hits.len(), 3, "{label}: all 3 visible ratings must record hit rects");
        let tx = hits[0].0.x + hits[0].0.w * 0.5;
        let ty = hits[0].0.y + hits[0].0.h * 0.5;
        st.on_touch(0, tx, ty, 1000, &db);
        st.on_touch(2, tx, ty, 1020, &db);
        let cmds = st.take_cmds();
        assert!(
            cmds.iter().any(|c| matches!(c, AppCmd::OpenInBrowser { url } if url.0 == "https://myanimelist.net/anime/52991")),
            "{label}: tapping rating 0 must open MyAnimeList URL, got {cmds:?}"
        );

        if look == Look::Modern {
            // Scroll Characters horizontally so card 0 is left-clipped, cards 1..2 are unclipped, card 3 is right-clipped.
            st.title_info_modal.as_mut().unwrap().char_scroll = 36.0 * 2.0;
            let mut batch2 = Batch::new();
            crate::third_party_draw::draw_title_info_modal(&gl, &mut r, &mut batch2, &mut st);
            let char_rect = st.title_info_modal.as_ref().unwrap().char_rect.unwrap();
            let scrim_y_min = char_rect.y + 88.0 * 2.0;
            let scrim_y_max = char_rect.y + 132.0 * 2.0;
            // Every visible character card (clipped AND unclipped) must emit the exact same two-part scrim:
            // top fade_y band + solid 0.72 bottom band, identically aligned vertically across all 4 visible cards.
            let bands: Vec<[f32; 4]> = batch2
                .instances()
                .iter()
                .filter(|i| {
                    i.params[3] == manga_draw::batch::KIND_SHAPE
                        && i.color[0] == 0.0
                        && i.color[1] == 0.0
                        && i.color[2] == 0.0
                        && (i.color[3] - 0.72).abs() < 0.02
                        && i.rect[1] >= scrim_y_min
                        && i.rect[1] + i.rect[3] <= scrim_y_max
                        && i.rect[2] > 2.0
                        && i.rect[3] >= 10.0
                })
                .map(|i| i.rect)
                .collect();
            assert_eq!(
                bands.len(),
                8,
                "4 visible cards (left-clipped, 2 middle, right-clipped) x 2 scrim bands = 8 quads (got {:?})",
                bands
            );
            let (fade_y0, fade_h0) = (bands[0][1], bands[0][3]);
            let (solid_y0, solid_h0) = (bands[1][1], bands[1][3]);
            for pair in bands.chunks_exact(2) {
                assert!((pair[0][1] - fade_y0).abs() < 0.5 && (pair[0][3] - fade_h0).abs() < 0.5, "fade bands misaligned: {bands:?}");
                assert!((pair[1][1] - solid_y0).abs() < 0.5 && (pair[1][3] - solid_h0).abs() < 0.5, "solid bands misaligned: {bands:?}");
            }
        }
    }
}
