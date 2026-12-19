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

        // 5. Title Detail with enriched metadata + Related + Recommendations carousels
        let m = db
            .upsert_manga(&MangaItem { source_id: 10, url: "/a/frieren".into(), title: "Frieren".into(), in_library: true, kind: 1, ..Default::default() })
            .unwrap();
        let chs = vec![ChapterItem { manga_id: m.id, url: "/a/frieren/1".into(), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() }];
        db.refresh_chapters(m.id, &chs, 1_750_000_000_000).unwrap();
        st.open_manga_detail(m.clone(), &db);
        let mt = st.detail_meta_ticket;
        st.on_tracking_event(
            Event::TitleMeta {
                ticket: mt,
                manga_id: m.id,
                result: Ok(Some(TitleMetadata {
                    anilist_id: 154587,
                    title: "Frieren".into(),
                    average_score: Some(91),
                    total: 28,
                    status: "Finished".into(),
                    next_airing_ep: Some(29),
                    next_airing_at: Some(now_s + 100_000),
                    relations: vec![RelatedTitle { anilist_id: 118586, title: "Frieren Manga".into(), media: 0, relation: "Source".into(), ..Default::default() }],
                    recommendations: vec![RecommendedTitle { anilist_id: 1, title: "Dungeon Meshi".into(), media: 1, score: Some(86), ..Default::default() }],
                    fetched_at: st.clock_ms as i64,
                    ..Default::default()
                })),
            },
            &db,
        );
        render_once(&gl, &mut r, &mut pages, &mut st);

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
