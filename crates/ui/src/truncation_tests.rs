//! Step 2 truncation guard tests across all iPhone shapes (plus android-small and phone)
//! in Modern dark, Modern light, and Classic dark, for English screens and German-length probes.

use std::collections::{BTreeMap, BTreeSet};

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, ExtensionRepo, HistoryEntry, Look, MangaItem, RepoExtension, SourceInfo, ThemeMode, TranslateRun, UpdateEntry};
use manga_core::ui::modal_samples::{file_tracks_player, modal_sample, SampleSetup};
use manga_core::ui::ui_parts::ButtonKind;
use manga_core::ui::{
    glass_parts as gp, parse_ext_rows, AppState, BrowseFeed, BrowseSubTab, BulkItem, BulkMigrate, BulkState, DlState, DownloadJob, ExtSettings, Lacks, MainTab, ModalKind, Screen, SearchGroup,
    SettingsSection, SetupPage, SetupRestored, SourceFilter, UpdateError,
};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{text_log_start, text_log_stop, text_log_take, DrawnText, Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::palette::{palette, Role};

#[derive(Clone, Copy)]
struct Shape {
    name: &'static str,
    w: f32,
    h: f32,
    d: f32,
    top: f32,
    bot: f32,
    left: f32,
    right: f32,
    iphone: bool,
    landscape: bool,
}

const SHAPES: &[Shape] = &[
    Shape { name: "iphone-se", w: 375.0, h: 667.0, d: 2.0, top: 20.0, bot: 0.0, left: 0.0, right: 0.0, iphone: true, landscape: false },
    Shape { name: "iphone-13-mini", w: 375.0, h: 812.0, d: 3.0, top: 50.0, bot: 34.0, left: 0.0, right: 0.0, iphone: true, landscape: false },
    Shape { name: "iphone-13-pro", w: 390.0, h: 844.0, d: 3.0, top: 47.0, bot: 34.0, left: 0.0, right: 0.0, iphone: true, landscape: false },
    Shape { name: "iphone-15", w: 393.0, h: 852.0, d: 3.0, top: 59.0, bot: 34.0, left: 0.0, right: 0.0, iphone: true, landscape: false },
    Shape { name: "iphone-16-pro", w: 402.0, h: 874.0, d: 3.0, top: 62.0, bot: 34.0, left: 0.0, right: 0.0, iphone: true, landscape: false },
    Shape { name: "iphone-11", w: 414.0, h: 896.0, d: 2.0, top: 48.0, bot: 34.0, left: 0.0, right: 0.0, iphone: true, landscape: false },
    Shape { name: "iphone-14-plus", w: 428.0, h: 926.0, d: 3.0, top: 47.0, bot: 34.0, left: 0.0, right: 0.0, iphone: true, landscape: false },
    Shape { name: "iphone-15-pro-max", w: 430.0, h: 932.0, d: 3.0, top: 59.0, bot: 34.0, left: 0.0, right: 0.0, iphone: true, landscape: false },
    Shape { name: "iphone-16-pro-max", w: 440.0, h: 956.0, d: 3.0, top: 62.0, bot: 34.0, left: 0.0, right: 0.0, iphone: true, landscape: false },
    Shape { name: "iphone-se-land", w: 667.0, h: 375.0, d: 2.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, iphone: true, landscape: true },
    Shape { name: "iphone-13-pro-land", w: 844.0, h: 390.0, d: 3.0, top: 0.0, bot: 21.0, left: 47.0, right: 47.0, iphone: true, landscape: true },
    Shape { name: "iphone-16-pro-max-land", w: 956.0, h: 440.0, d: 3.0, top: 0.0, bot: 21.0, left: 62.0, right: 62.0, iphone: true, landscape: true },
    Shape { name: "android-small", w: 320.0, h: 568.0, d: 2.0, top: 24.0, bot: 48.0, left: 0.0, right: 0.0, iphone: false, landscape: false },
    Shape { name: "phone", w: 360.0, h: 720.0, d: 3.0, top: 28.0, bot: 16.0, left: 0.0, right: 0.0, iphone: false, landscape: false },
];

fn configure(st: &mut AppState, s: &Shape, look: Look, dark: bool) {
    st.set_base_density(s.d);
    st.width = s.w * s.d;
    st.height = s.h * s.d;
    st.top_ins = s.top * s.d;
    st.bot_ins = s.bot * s.d;
    st.left_ins = s.left * s.d;
    st.right_ins = s.right * s.d;
    st.desktop = false;
    st.settings.look = look;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.frosted_glass = true;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.select_tip_seen = true;
    if s.iphone {
        st.keyboard_shows_page = true;
        st.bands_to_screen_edges = true;
        if !st.platform_lacks.contains(&Lacks::BackgroundBackup) {
            st.platform_lacks.push(Lacks::BackgroundBackup);
        }
    }
    st.set_window_width(s.w * s.d);
}

fn collect_text(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<DrawnText> {
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(20, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        r.wants_redraw()
    });
    text_log_start();
    draw_app(gl, r, pages, &mut batch, st);
    let log = text_log_take();
    text_log_stop();
    log
}

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

fn theme_tag(look: Look, dark: bool) -> &'static str {
    match (look, dark) {
        (Look::Modern, true) => "modern-dark",
        (Look::Modern, false) => "modern-light",
        (Look::Classic, _) => "classic-dark",
    }
}

#[derive(Default)]
struct Entry {
    shapes: BTreeSet<String>,
    looks: BTreeSet<String>,
    em_dp: f32,
    max_w_dp: f32,
    full_w_dp: f32,
}

fn is_sample_content(screen: &str, text: &str) -> bool {
    let t = text.trim();
    t.contains("Fully Trained")
        || t.contains("Sousou no Frieren")
        || t.contains("Dungeon Meshi")
        || t.contains("Big Buck B")
        || t.contains("flying squirrel")
        || t.contains("bullies, led by")
        || t.contains("Weeb Central")
        || t.contains("A Rather Long Extension Name")
        || t == "Current Site"
        || t == "Update Site"
        || t.contains(".mkv")
        || t.contains(".mp4")
        || (t.contains("1080p") && t.contains("sharers"))
        || t.contains("new chapters \u{b7}")
        || (screen == "Screen:TrackingLog" && t.starts_with("the list is alr"))
        || (screen == "Screen:MigrateSearch" && t.starts_with("Migrate (0):"))
}

fn is_non_iphone_narrow_only(s: &Shape, text: &str) -> bool {
    !s.iphone
        && matches!(
            text.trim(),
            "Move to the private library" | "Multiple languages" | "Tick manga to migrate many at once" | "On this phone \u{b7} 48 GB free"
        )
}

fn record_truncations(
    map: &mut BTreeMap<(String, String), Entry>,
    r: &mut Renderer,
    screen: &str,
    s: &Shape,
    look: Look,
    dark: bool,
    texts: &[DrawnText],
) {
    let tag = theme_tag(look, dark);
    for dt in texts {
        if dt.text.trim().is_empty() || is_sample_content(screen, &dt.text) || is_non_iphone_narrow_only(s, &dt.text) {
            continue;
        }
        if dt.truncated {
            let full = r.measure(&dt.text, dt.em_px, f32::MAX, Weight::Bold).max(r.measure(&dt.text, dt.em_px, f32::MAX, Weight::Regular));
            let key = (screen.to_string(), dt.text.clone());
            let e = map.entry(key).or_default();
            e.shapes.insert(s.name.to_string());
            e.looks.insert(tag.to_string());
            e.em_dp = dt.em_px / s.d;
            if e.max_w_dp == 0.0 || (dt.max_w / s.d) < e.max_w_dp {
                e.max_w_dp = dt.max_w / s.d;
            }
            e.full_w_dp = e.full_w_dp.max(full / s.d);
        }
    }
}

fn base_state(s: &Shape, look: Look, dark: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(s.d);
    configure(&mut st, s, look, dark);
    st.clock_ms = 1_720_000_000_000;
    st.sources = vec![
        SourceInfo { id: 1, name: "MangaDex".into(), lang: "en".into(), base_url: "https://mangadex.org".into(), pkg_name: "p.1".into(), supports_latest: true, ..Default::default() },
        SourceInfo { id: 2, name: "Weeb Central".into(), lang: "en".into(), base_url: "https://weebcentral.com".into(), pkg_name: "p.2".into(), ..Default::default() },
    ];
    st.settings.pinned_sources = vec![1];
    (db, st)
}

fn sample_manga_and_chapters(db: &MangaDb, st: &mut AppState) -> Vec<MangaItem> {
    let titles = [
        "Sousou no Frieren",
        "My Girlfriend Was Already Fully Trained",
        "Witch Hat Atelier",
        "Dungeon Meshi",
    ];
    for (i, t) in titles.iter().enumerate() {
        let m = db
            .upsert_manga(&MangaItem {
                source_id: 1,
                url: format!("/m/{i}"),
                title: (*t).into(),
                author: "Kanehito Yamada".into(),
                artist: "Tsukasa Abe".into(),
                description: "An adventure continues.".into(),
                genre: "Fantasy, Adventure, Drama, Slice of Life, Action".into(),
                in_library: true,
                unread_count: 5,
                ..Default::default()
            })
            .unwrap();
        let chs: Vec<ChapterItem> = (1..=8)
            .rev()
            .map(|c| ChapterItem {
                url: format!("/c/{i}/{c}"),
                name: format!("Chapter {c}"),
                chapter_number: c as f32,
                scanlator: "Team".into(),
                date_upload: 1_700_000_000_000 + c * 86_400_000,
                read: c < 5,
                ..Default::default()
            })
            .collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    for name in ["Reading", "Plan to read", "Favorites", "Completed", "On hold"] {
        let _ = db.add_category(name);
    }
    st.load_from_db(db);
    st.library.clone()
}

fn run_english_sweep(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, map: &mut BTreeMap<(String, String), Entry>) {
    for s in SHAPES {
        for (look, dark) in [(Look::Modern, true), (Look::Modern, false), (Look::Classic, true)] {
            let setup = SampleSetup { look, frosted: true, width: s.w * s.d, height: s.h * s.d, density: s.d, desktop: false };

            if !s.landscape {
                // Main tabs
                {
                    let (db, mut st) = base_state(s, look, dark);
                    let ms = sample_manga_and_chapters(&db, &mut st);
                    st.screen = Screen::Main(MainTab::Library);
                    st.library_filter.unread_only = true;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Main:Library(filtered)", s, look, dark, &t);

                    // Library selection tray
                    st.lib_selection = Some(ms.iter().take(2).map(|m| m.id).collect());
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Main:Library(selection)", s, look, dark, &t);
                    st.lib_selection = None;

                    // Library inline search
                    st.open_inline_search("frieren".into(), "Search");
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Main:Library(inline-search)", s, look, dark, &t);
                }

                // Updates (with error note + multi-chapter card)
                {
                    let (db, mut st) = base_state(s, look, dark);
                    let ms = sample_manga_and_chapters(&db, &mut st);
                    st.screen = Screen::Main(MainTab::Updates);
                    let now = 1_720_000_000_000i64;
                    st.updates = vec![
                        UpdateEntry { manga_id: ms[0].id, source_id: ms[0].source_id, manga_url: ms[0].url.clone(), manga_title: ms[0].title.clone(), thumbnail_url: String::new(), chapter_id: 1, chapter_url: "/c/1".into(), chapter_name: "Chapter 8".into(), date_fetch_ms: now - 3600_000, read: false, downloaded: false },
                        UpdateEntry { manga_id: ms[0].id, source_id: ms[0].source_id, manga_url: ms[0].url.clone(), manga_title: ms[0].title.clone(), thumbnail_url: String::new(), chapter_id: 2, chapter_url: "/c/2".into(), chapter_name: "Chapter 7".into(), date_fetch_ms: now - 3600_000, read: false, downloaded: false },
                        UpdateEntry { manga_id: ms[1].id, source_id: ms[1].source_id, manga_url: ms[1].url.clone(), manga_title: ms[1].title.clone(), thumbnail_url: String::new(), chapter_id: 3, chapter_url: "/c/3".into(), chapter_name: "Chapter 12".into(), date_fetch_ms: now - 86_400_000 * 2, read: false, downloaded: false },
                    ];
                    st.update_errors = vec![UpdateError { manga_id: ms[2].id, source_id: 1, title: ms[2].title.clone(), source: "MangaDex (EN)".into(), reason: "Timeout".into(), anime: false }];
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Main:Updates", s, look, dark, &t);
                    let _ = db;
                }

                // History
                {
                    let (db, mut st) = base_state(s, look, dark);
                    let ms = sample_manga_and_chapters(&db, &mut st);
                    st.screen = Screen::Main(MainTab::History);
                    let now = 1_720_000_000_000i64;
                    st.history = vec![
                        HistoryEntry { manga_id: ms[0].id, source_id: ms[0].source_id, manga_url: ms[0].url.clone(), manga_title: ms[0].title.clone(), thumbnail_url: String::new(), chapter_id: 1, chapter_url: "/c/1".into(), chapter_name: "Chapter 8".into(), last_page_read: 12, last_read_ms: now - 1800_000 },
                        HistoryEntry { manga_id: ms[1].id, source_id: ms[1].source_id, manga_url: ms[1].url.clone(), manga_title: ms[1].title.clone(), thumbnail_url: String::new(), chapter_id: 2, chapter_url: "/c/2".into(), chapter_name: "Chapter 12".into(), last_page_read: 4, last_read_ms: now - 86_400_000 },
                    ];
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Main:History", s, look, dark, &t);
                    let _ = db;
                }

                // Browse subtabs: Sources, Extensions, Migrate
                {
                    let (db, mut st) = base_state(s, look, dark);
                    st.screen = Screen::Main(MainTab::Browse);
                    st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Repo".into() }];
                    st.repo_extensions = vec![
                        RepoExtension { name: "MangaDex".into(), pkg: "p.1".into(), lang: "en".into(), code: 12, version: "1.4.12".into(), installed_code: 10, repo_base_url: "https://repo.example".into(), ..Default::default() },
                        RepoExtension { name: "Weeb Central".into(), pkg: "p.2".into(), lang: "en".into(), code: 8, version: "1.2.0".into(), installed_code: 8, repo_base_url: "https://repo.example".into(), ..Default::default() },
                        RepoExtension { name: "Asura Scans".into(), pkg: "p.3".into(), lang: "en".into(), code: 5, version: "1.0.5".into(), installed_code: 0, repo_base_url: "https://repo.example".into(), ..Default::default() },
                    ];
                    st.ext_lang_filter = "ALL".into();
                    for (sub, tag) in [
                        (BrowseSubTab::Sources, "Main:Browse(Sources)"),
                        (BrowseSubTab::Extensions, "Main:Browse(Extensions)"),
                        (BrowseSubTab::Migrate, "Main:Browse(Migrate)"),
                    ] {
                        st.browse_subtab = sub;
                        st.fit_frame();
                        let t = collect_text(gl, r, pages, &mut st);
                        record_truncations(map, r, tag, s, look, dark, &t);
                    }
                    let _ = db;
                }

                // More tab + new look note
                {
                    let (db, mut st) = base_state(s, look, dark);
                    let _ = sample_manga_and_chapters(&db, &mut st);
                    st.screen = Screen::Main(MainTab::More);
                    st.settings.new_look_note_seen = false;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Main:More", s, look, dark, &t);
                }

                // MangaDetail (top, scrolled)
                {
                    let (db, mut st) = base_state(s, look, dark);
                    let ms = sample_manga_and_chapters(&db, &mut st);
                    st.open_manga_detail(ms[1].clone(), &db);
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:MangaDetail(top)", s, look, dark, &t);
                    st.scroll_y = 600.0 * s.d;
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:MangaDetail(scrolled)", s, look, dark, &t);
                }

                // Subpages
                {
                    let (db, mut st) = base_state(s, look, dark);
                    let ms = sample_manga_and_chapters(&db, &mut st);

                    // PrivateLibrary
                    st.screen = Screen::PrivateLibrary;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:PrivateLibrary", s, look, dark, &t);

                    // SourceBrowse
                    st.open_source_with_feed(st.sources[0].clone(), BrowseFeed::Popular);
                    st.browse_items = ms.clone();
                    st.browse_loading = false;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:SourceBrowse", s, look, dark, &t);

                    // GlobalSearch
                    st.screen = Screen::GlobalSearch;
                    st.global_query = "frieren".into();
                    st.global_results = vec![SearchGroup { source_id: 1, name: "MangaDex".into(), loading: false, items: ms.clone(), error: None }];
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:GlobalSearch", s, look, dark, &t);

                    // Extensions standalone
                    st.screen = Screen::Extensions;
                    st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Repo".into() }];
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:Extensions", s, look, dark, &t);

                    // Categories
                    st.screen = Screen::Categories;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:Categories", s, look, dark, &t);

                    // MigrateSource, MigrateSearch, MigrateList, BulkMigrate
                    st.screen = Screen::MigrateSource;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:MigrateSource", s, look, dark, &t);

                    st.screen = Screen::MigrateSearch;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:MigrateSearch", s, look, dark, &t);

                    st.screen = Screen::MigrateList;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:MigrateList", s, look, dark, &t);

                    st.screen = Screen::BulkMigrate;
                    st.bulk = Some(BulkMigrate {
                        items: vec![BulkItem {
                            old: ms[0].clone(),
                            state: BulkState::Found { new: ms[1].clone(), source: "Weeb Central".into() },
                            include: true,
                            target: Some(ms[1].clone()),
                            targets: vec![(2, "Weeb Central".into())],
                        }],
                        ..Default::default()
                    });
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:BulkMigrate", s, look, dark, &t);

                    // UpdateErrors
                    st.screen = Screen::UpdateErrors;
                    st.update_errors = vec![UpdateError { manga_id: ms[0].id, source_id: 1, title: ms[0].title.clone(), source: "MangaDex (EN)".into(), reason: "403 Forbidden".into(), anime: false }];
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:UpdateErrors", s, look, dark, &t);

                    // SourceFilters
                    st.screen = Screen::SourceFilters;
                    st.browse_filters = vec![
                        SourceFilter::Header { name: "Status".into() },
                        SourceFilter::Checkbox { name: "Ongoing".into(), state: true },
                        SourceFilter::Tristate { name: "Completed".into(), state: 2 },
                        SourceFilter::Text { name: "Author".into(), state: String::new() },
                        SourceFilter::Select { name: "Order".into(), values: vec!["Popular".into(), "Latest".into()], state: 0 },
                    ];
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:SourceFilters", s, look, dark, &t);

                    // Languages
                    st.screen = Screen::Languages;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:Languages", s, look, dark, &t);

                    // Downloads
                    st.screen = Screen::Downloads;
                    st.download_jobs = vec![
                        DownloadJob { manga: ms[0].clone(), chapter: ChapterItem { id: 1, manga_id: ms[0].id, name: "Chapter 8".into(), ..Default::default() }, state: DlState::Running },
                        DownloadJob { manga: ms[1].clone(), chapter: ChapterItem { id: 2, manga_id: ms[1].id, name: "Chapter 12".into(), ..Default::default() }, state: DlState::Failed("Timed out".into()) },
                    ];
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:Downloads", s, look, dark, &t);

                    // Addons
                    st.screen = Screen::Main(MainTab::More);
                    st.open_addons();
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:Addons", s, look, dark, &t);

                    // Translations, TranslationLog, TranslateModels, TranslateLanguages
                    let run = TranslateRun {
                        id: 1,
                        chapter_id: 1,
                        manga_id: ms[0].id,
                        manga_title: ms[0].title.clone(),
                        chapter_name: "Chapter 8".into(),
                        status: "done".into(),
                        error: String::new(),
                        lettered: 18,
                        created_ms: 1_720_000_000_000,
                        finished_ms: 1_720_000_045_000,
                        log: "12:00:01  Started\n12:00:45  Finished 18 pages".into(),
                    };
                    st.translate_runs = vec![run.clone()];
                    st.screen = Screen::Translations;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:Translations", s, look, dark, &t);

                    st.translate_log_run = Some(run);
                    st.screen = Screen::TranslationLog;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:TranslationLog", s, look, dark, &t);

                    st.translate_models = Some(Ok(vec!["gpt-4o-mini".into(), "claude-3-5-sonnet".into()]));
                    st.screen = Screen::TranslateModels;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:TranslateModels", s, look, dark, &t);

                    st.screen = Screen::TranslateLanguages;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:TranslateLanguages", s, look, dark, &t);

                    // Settings hub + all 12 SettingsSections (top & scrolled bottom)
                    st.screen = Screen::Settings;
                    st.scroll_y = 0.0;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, "Screen:Settings", s, look, dark, &t);

                    let ext_rows = parse_ext_rows(
                        r#"[
                            {"kind":"group","title":"Display"},
                            {"kind":"switch","key":"hq","title":"Data saver","summary":"Use compressed pages","value":false},
                            {"kind":"list","key":"cdn","title":"Image server","summary":"Default","value":"0","entries":["Default"],"values":["0"]}
                        ]"#,
                    );
                    st.ext_settings = Some(ExtSettings {
                        source_id: 1,
                        title: "MangaDex".into(),
                        rows: ext_rows,
                        multi: None,
                        typing: None,
                    });

                    for sec in [
                        SettingsSection::Appearance,
                        SettingsSection::Library,
                        SettingsSection::Reader,
                        SettingsSection::Player,
                        SettingsSection::Browse,
                        SettingsSection::DataStorage,
                        SettingsSection::DiySync,
                        SettingsSection::LanTransfer,
                        SettingsSection::LanCache,
                        SettingsSection::Translation,
                        SettingsSection::Tracking,
                        SettingsSection::AiService,
                        SettingsSection::Torrentio,
                        SettingsSection::Extension,
                        SettingsSection::About,
                    ] {
                        st.screen = Screen::SettingsSub(sec);
                        st.scroll_y = 0.0;
                        st.fit_frame();
                        let t = collect_text(gl, r, pages, &mut st);
                        record_truncations(map, r, &format!("Settings:{sec:?}(top)"), s, look, dark, &t);

                        st.scroll_y = 9999.0;
                        st.fit_frame();
                        let t = collect_text(gl, r, pages, &mut st);
                        record_truncations(map, r, &format!("Settings:{sec:?}(bottom)"), s, look, dark, &t);
                    }
                    let _ = db;
                }

                // Tracking pages
                for (sc, label) in [(Screen::TrackingLog, "Screen:TrackingLog"), (Screen::TrackingLinkLibrary, "Screen:TrackingLinkLibrary")] {
                    let (_db, mut st) = manga_core::ui::modal_samples::tracking_page_scene(setup, sc.clone(), 0);
                    configure(&mut st, s, look, dark);
                    st.screen = sc;
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, label, s, look, dark, &t);
                }

                // Setup pages
                for page in [SetupPage::Welcome, SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done, SetupPage::Restored] {
                    let (db, mut st) = base_state(s, look, dark);
                    st.settings.setup_done = false;
                    st.settings.setup_langs_seeded = true;
                    st.settings.source_langs = vec!["en".into(), "ja".into()];
                    st.setup_free_bytes = Some(48_000_000_000);
                    if page == SetupPage::Restored {
                        st.setup_restored = Some(SetupRestored { manga: 12, anime: 2, categories: 3, sites: 1, ..Default::default() });
                    }
                    st.screen = Screen::Setup(page);
                    st.fit_frame();
                    let t = collect_text(gl, r, pages, &mut st);
                    record_truncations(map, r, &format!("Setup:{page:?}"), s, look, dark, &t);
                    let _ = db;
                }
            }

            // Reader + Player + Modals (both portrait and landscape)
            {
                let (_db, mut st) = modal_sample(ModalKind::ReaderSheet, setup);
                configure(&mut st, s, look, dark);
                st.reader_sheet_open = false;
                let t = collect_text(gl, r, pages, &mut st);
                record_truncations(map, r, "Reader:HUD", s, look, dark, &t);
            }
            {
                let (_db, mut st) = modal_sample(ModalKind::Versions, setup);
                configure(&mut st, s, look, dark);
                st.jump_open = false;
                let t = collect_text(gl, r, pages, &mut st);
                record_truncations(map, r, "Player:HUD", s, look, dark, &t);

                if let Some(p) = st.player.as_mut() {
                    p.loading = false;
                    p.buffering = false;
                    p.playing = false;
                    p.error = Some("This video player can't show this video's format.".into());
                }
                let t = collect_text(gl, r, pages, &mut st);
                record_truncations(map, r, "Player:ErrorCard", s, look, dark, &t);

                if let Some(p) = st.player.as_mut() {
                    p.error = Some("The site stopped answering this video".into());
                }
                let t = collect_text(gl, r, pages, &mut st);
                record_truncations(map, r, "Player:SlowCard", s, look, dark, &t);
            }
            // All 20 modals
            for kind in ModalKind::ALL {
                if s.landscape && !matches!(kind, ModalKind::Jump | ModalKind::Versions | ModalKind::Subtitles | ModalKind::PlayerPanel | ModalKind::ReaderSheet) {
                    continue;
                }
                let (_db, mut st) = modal_sample(kind, setup);
                configure(&mut st, s, look, dark);
                let t = collect_text(gl, r, pages, &mut st);
                record_truncations(map, r, &format!("Modal:{kind:?}"), s, look, dark, &t);
            }
        }
    }
}

fn measure_probe(
    map: &mut BTreeMap<(String, String), Entry>,
    r: &mut Renderer,
    cat: &str,
    s: &Shape,
    look: Look,
    dark: bool,
    texts: Vec<DrawnText>,
) {
    record_truncations(map, r, cat, s, look, dark, &texts);
}

fn run_german_probes(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, map: &mut BTreeMap<(String, String), Entry>) {
    let probe_shapes = [SHAPES[0], SHAPES[2], SHAPES[8]]; // iphone-se (375 dp), iphone-13-pro (390 dp), iphone-16-pro-max (440 dp)
    for s in probe_shapes {
        for (look, dark) in [(Look::Modern, true), (Look::Modern, false), (Look::Classic, true)] {
            let setup = SampleSetup { look, frosted: true, width: s.w * s.d, height: s.h * s.d, density: s.d, desktop: false };

            // 1. Subtitles & sound sheet header + count in German via list_part directly
            {
                let (_db, st) = file_tracks_player(setup);
                let pal = palette(&st);
                let d = st.density;
                let sheet = gp::bottom_sheet(st.width, st.height - st.bot_ins, 380.0 * d, 440.0, d);
                let frame = gp::list_frame(sheet, true, d);
                let spec = crate::list_part::ListSpec {
                    title: "Untertitel und Tonspuren",
                    count: "3 Untertitel · 2 Sprachen",
                    frame,
                    row_h: 56.0 * d,
                    scroll: 0.0,
                    rows: 1,
                    line: &|_| crate::list_part::ListLine {
                        name: "Aus",
                        sub: "",
                        current: true,
                        read: false,
                        downloaded: false,
                        heading: false,
                        wrap: false,
                        lang: "",
                        error: false,
                        big: false,
                        reserve: 0.0,
                        cover: None,
                        end: crate::list_part::ListEnd::None,
                        quiet: false,
                    },
                    bar_fill: crate::glass::Fill::Solid,
                    bar_under: pal.bar,
                    ends: crate::sheet_bar::BarEnds::default(),
                };
                let mut batch = Batch::new();
                text_log_start();
                crate::list_part::draw_list(gl, r, &mut batch, &st, pal, Rgba::hex(pal.text), Rgba::hex(pal.sub), &spec);
                let t = text_log_take();
                text_log_stop();
                measure_probe(map, r, "German:SubtitlesSheetHeader", &s, look, dark, t);
            }

            // 2. Real modal alerts with German titles/buttons
            {
                let (_db, mut st) = modal_sample(ModalKind::History, setup);
                configure(&mut st, &s, look, dark);
                if let Some(d) = st.history_dialog.as_mut() {
                    d.title = "Verlauf vollständig löschen".into();
                    d.text = "Alle Einträge werden entfernt.".into();
                    d.go = "Herunterladen".into();
                }
                let t = collect_text(gl, r, pages, &mut st);
                measure_probe(map, r, "German:HistoryDialog", &s, look, dark, t);
            }

            // 3. Real Extension settings with German row titles + values
            {
                let (db, mut st) = base_state(&s, look, dark);
                st.screen = Screen::SettingsSub(SettingsSection::Extension);
                let rows = parse_ext_rows(
                    r#"[
                        {"kind":"group","title":"Darstellungseinstellungen"},
                        {"kind":"switch","key":"a","title":"Heruntergeladene Kapitel löschen","summary":"Automatisch nach dem Lesen entfernen","value":true},
                        {"kind":"list","key":"b","title":"Sichere Adressabfrage","summary":"Standardserver","value":"0","entries":["Standardserver"],"values":["0"]}
                    ]"#,
                );
                st.ext_settings = Some(ExtSettings {
                    source_id: 1,
                    title: "Erweiterungseinstellungen".into(),
                    rows,
                    multi: None,
                    typing: None,
                });
                st.fit_frame();
                let t = collect_text(gl, r, pages, &mut st);
                measure_probe(map, r, "German:ExtSettings", &s, look, dark, t);
                let _ = db;
            }

            // 4. Direct shared-part German probes (buttons, chips, segmented, sheet bar, header title, bar item)
            {
                let (_db, st) = base_state(&s, look, dark);
                let pal = palette(&st);
                let d = st.density;
                let mut batch = Batch::new();

                // Sheet bar with back+dots + German title
                let bar = gp::sheet_bar(Rect::new(0.0, 100.0 * d, s.w * d, 400.0 * d), d);
                let dots = Rect::new(s.w * d - gp::SHEET_CONTENT_DP * d - gp::CONTROL_DP * d, bar.close.y, gp::CONTROL_DP * d, gp::CONTROL_DP * d);
                text_log_start();
                crate::sheet_bar::draw_sheet_bar_with(
                    gl,
                    r,
                    &mut batch,
                    &st,
                    pal,
                    &gp::SheetBar { title_w: (dots.x - 12.0 * d - bar.title_x).max(1.0), ..bar },
                    "Sichere Adressabfrage",
                    crate::glass::Fill::Solid,
                    pal.bg,
                    crate::sheet_bar::BarEnds { back: true, dots: Some(dots) },
                );
                let t = text_log_take();
                text_log_stop();
                measure_probe(map, r, "German:SheetBarBackDots", &s, look, dark, t);

                // Subpage header title
                let h = gp::header(gp::HeaderKind::Opened, st.content_left(), st.content_width(), gp::header_cy(st.top_ins, d), d, gp::Trailing::Icons(1));
                text_log_start();
                crate::glass::draw_header_title(gl, r, &mut batch, pal, d, &h, "Übersetzungsprotokoll", Role::SubTitle, pal.px(Role::SubTitle, d), Rgba::hex(pal.text));
                let t = text_log_take();
                text_log_stop();
                measure_probe(map, r, "German:SubpageHeader", &s, look, dark, t);

                // Extension row action buttons sized via ext_row_buttons_for_w
                text_log_start();
                for (row_idx, lbl) in ["Aktualisieren", "Installieren"].into_iter().enumerate() {
                    let y = 200.0 * d + row_idx as f32 * 56.0 * d;
                    let lw = r.measure(lbl, pal.px(Role::Button, d), 180.0 * d, pal.weight(Role::Button));
                    let min_w_dp = ((lw / d) + 12.0).ceil();
                    let (btn, _) = st.ext_row_buttons_for_w(16.0 * d, (s.w - 32.0) * d, y, row_idx == 0, min_w_dp);
                    crate::parts::draw_nested_button(gl, r, &mut batch, pal, d, btn, lbl, ButtonKind::Quiet, false);
                }
                // Title primary action pair + Settings row button in German
                let pair_w = ((s.w - 32.0 - 12.0) * 0.5) * d;
                for (idx, lbl) in ["In Bibliothek", "Herunterladen"].into_iter().enumerate() {
                    let x = 16.0 * d + idx as f32 * (pair_w + 12.0 * d);
                    crate::parts::draw_button(gl, r, &mut batch, pal, d, Rect::new(x, 320.0 * d, pair_w, 44.0 * d), lbl, ButtonKind::Tinted, false);
                }
                let set_w = r.measure("Speicherordner wählen", pal.px(Role::Button, d), 180.0 * d, pal.weight(Role::Button)) + 32.0 * d;
                crate::parts::draw_nested_button(gl, r, &mut batch, pal, d, Rect::new(16.0 * d, 380.0 * d, set_w, 36.0 * d), "Speicherordner wählen", ButtonKind::Quiet, false);
                let t = text_log_take();
                text_log_stop();
                measure_probe(map, r, "German:Buttons", &s, look, dark, t);
            }
        }
    }
}

fn format_hits(map: &BTreeMap<(String, String), Entry>) -> Vec<String> {
    map.iter()
        .map(|((screen, text), e)| {
            format!(
                "[{screen}] `{text}` (em={:.1}dp max_w={:.1}dp full_w={:.1}dp shapes={:?} looks={:?})",
                e.em_dp, e.max_w_dp, e.full_w_dp, e.shapes, e.looks
            )
        })
        .collect()
}

#[test]
fn no_heading_or_button_label_is_truncated_on_any_phone_shape() {
    let Some((gl, mut r, mut pages)) = gpu() else {
        return eprintln!("no graphics card: skipped");
    };
    let mut eng_map: BTreeMap<(String, String), Entry> = BTreeMap::new();
    run_english_sweep(&gl, &mut r, &mut pages, &mut eng_map);
    let hits = format_hits(&eng_map);
    assert!(hits.is_empty(), "truncated UI text on phone shapes:\n{}", hits.join("\n"));
}

#[test]
fn german_length_headings_and_buttons_are_not_truncated_on_iphones() {
    let Some((gl, mut r, mut pages)) = gpu() else {
        return eprintln!("no graphics card: skipped");
    };
    let mut ger_map: BTreeMap<(String, String), Entry> = BTreeMap::new();
    run_german_probes(&gl, &mut r, &mut pages, &mut ger_map);
    let hits = format_hits(&ger_map);
    assert!(hits.is_empty(), "truncated German-length UI text on iPhones:\n{}", hits.join("\n"));
}
