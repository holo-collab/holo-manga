//! Screen-level guard tests for Check A: every scrolling page on Modern phone and iPhone
//! sizes (light and dark) scrolls its last row/card clear of the 48 dp icon-only bottom bar
//! (and the 62 dp selection tray) with the shared `16 dp` bottom gap.
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu bar_clearance`

use manga_core::db::MangaDb;
use manga_core::model::{
    Category, ChapterItem, ExtensionRepo, HistoryEntry, LibraryDisplay, Look, MangaItem,
    RepoExtension, SourceInfo, ThemeMode, UpdateEntry,
};
use manga_core::ui::{
    glass_parts, AppState, BrowseFeed, BrowseSubTab, ChapterSelection, DlState, DownloadJob,
    Lacks, MainTab, Screen, SearchGroup, SettingsSection, UpdateError, EXT_MANAGE_H, LANG_ROW_H,
    SCROLL_BOTTOM_GAP_DP,
};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

struct Dev {
    name: &'static str,
    w: f32,
    h: f32,
    d: f32,
    top: f32,
    bot: f32,
    iphone: bool,
}

const DEVS: [Dev; 3] = [
    Dev { name: "phone", w: 360.0, h: 720.0, d: 3.0, top: 28.0, bot: 16.0, iphone: false },
    Dev { name: "iphone-se", w: 375.0, h: 667.0, d: 2.0, top: 20.0, bot: 0.0, iphone: true },
    Dev { name: "iphone-15", w: 393.0, h: 852.0, d: 3.0, top: 59.0, bot: 34.0, iphone: true },
];

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

fn blank(dev: &Dev, dark: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(dev.d);
    st.set_base_density(dev.d);
    st.width = dev.w * dev.d;
    st.height = dev.h * dev.d;
    st.top_ins = dev.top * dev.d;
    st.bot_ins = dev.bot * dev.d;
    st.set_window_width(dev.w * dev.d);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.select_tip_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    if dev.iphone {
        st.keyboard_shows_page = true;
        st.bands_to_screen_edges = true;
        st.converted_extensions = true;
        st.platform_lacks.push(Lacks::BackgroundBackup);
    }
    st.cmds.clear();
    (db, st)
}

fn settle(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) {
    let mut batch = Batch::new();
    for _ in 0..8 {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        if !r.wants_redraw() && !st.motion.moving() {
            break;
        }
    }
}

fn scroll_to_end(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) {
    settle(gl, r, pages, st);
    let end = if st.screen == Screen::MangaDetail { st.title_max_scroll() } else { st.max_scroll };
    assert!(end > 0.0, "{:?}: test fixture must scroll", st.screen);
    st.scroll_y = end;
    settle(gl, r, pages, st);
}

fn seed_library(db: &MangaDb, st: &mut AppState, n: usize) {
    for i in 0..n {
        let m = db
            .upsert_manga(&MangaItem {
                source_id: 5,
                url: format!("/m/{i}"),
                title: format!("Title Number {i}"),
                in_library: true,
                unread_count: (i % 5) as i32,
                total_chapters: 10,
                ..Default::default()
            })
            .unwrap();
        db.sync_chapters(
            m.id,
            &[ChapterItem { url: format!("/c/{i}"), name: "Chapter 1".into(), chapter_number: 1.0, ..Default::default() }],
            1,
        )
        .unwrap();
    }
    let saved = st.settings.clone();
    st.load_from_db(db);
    st.settings = saved;
    st.sources = vec![SourceInfo { id: 5, name: "Example Source".into(), lang: "en".into(), ..Default::default() }];
}

#[test]
fn floating_navbar_renders_labeled_pill_in_modern_and_classic() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no GPU: skipped") };
    let dev = &DEVS[2]; // iphone-15: 393x852 @3x
    let (w, h) = ((dev.w * dev.d) as u32, (dev.h * dev.d) as u32);
    let shot_dir = std::env::var("HOLO_NAV_SHOTS").ok();
    for (tag, look, dark) in [
        ("modern-dark", Look::Modern, true),
        ("modern-light", Look::Modern, false),
        ("classic-dark", Look::Classic, true),
    ] {
        let (db, mut st) = blank(dev, dark);
        st.settings.look = look;
        seed_library(&db, &mut st, 15);
        st.switch_main_tab(MainTab::Browse, &db);
        st.fit_frame();
        settle(&gl, &mut r, &mut pages, &mut st);
        let d = st.density;
        let bar = st.nav_bar_rect();
        assert!((bar.h - glass_parts::BAR_H_DP * d).abs() < 0.5, "{tag}: bar h = {}", bar.h / d);
        assert!((bar.x - glass_parts::BAR_SIDE_DP * d).abs() < 0.5, "{tag}: bar x = {}", bar.x / d);
        assert_eq!(st.content_bottom(), st.height, "{tag}: content flows behind floating bar");
        if let Some(dir) = &shot_dir {
            let _ = std::fs::create_dir_all(dir);
            let px = gl.capture((w, h));
            image::save_buffer(format!("{dir}/{tag}.png"), &px, w, h, image::ColorType::Rgba8).unwrap();
        }
    }
}

fn assert_gap(name: &str, dev: &Dev, dark: bool, bar_top: f32, last_bottom: f32, d: f32) {
    let gap_px = bar_top - last_bottom;
    let want_px = SCROLL_BOTTOM_GAP_DP * d;
    assert!(
        last_bottom <= bar_top - want_px + 1.0 && (gap_px - want_px).abs() <= 1.0,
        "{name} ({}, dark={dark}): last_bottom={last_bottom:.2} bar_top={bar_top:.2} gap={:.2}dp (want {SCROLL_BOTTOM_GAP_DP}dp)",
        dev.name,
        gap_px / d
    );
}

#[test]
fn every_scrolling_page_clears_the_shorter_bottom_bar_by_sixteen_dp() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let now: i64 = 20_000 * 86_400_000;
    for dev in DEVS {
        for dark in [true, false] {
            let d = dev.d;

            // 1. Library grid (comfortable & compact)
            for disp in [LibraryDisplay::ComfortableGrid, LibraryDisplay::CompactGrid] {
                let (db, mut st) = blank(&dev, dark);
                seed_library(&db, &mut st, 36);
                st.settings.library_display = disp;
                st.screen = Screen::Main(MainTab::Library);
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let f = st.library_flow_layout().unwrap();
                let comfortable = disp == LibraryDisplay::ComfortableGrid;
                let g = st.grid_metrics(comfortable);
                let last = st.grid_card_rect(st.library.len() - 1, f.grid_top, comfortable);
                assert_gap(&format!("library-{disp:?}"), &dev, dark, st.bottom_bar_top(), last.y + last.h + g.below, d);
            }

            // 2. Library list (normal + selection tray)
            {
                let (db, mut st) = blank(&dev, dark);
                seed_library(&db, &mut st, 30);
                st.settings.library_display = LibraryDisplay::List;
                st.screen = Screen::Main(MainTab::Library);
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let last = st.library_list_row(st.library.len() - 1).unwrap().row;
                assert_gap("library-list", &dev, dark, st.bottom_bar_top(), last.y + last.h, d);

                let id = st.library[0].id;
                st.lib_selection = Some(std::collections::BTreeSet::from([id]));
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let tray = st.full_bar_rect();
                assert!((tray.h - glass_parts::BAR_H_DP * d).abs() < 0.01);
                let last = st.library_list_row(st.library.len() - 1).unwrap().row;
                assert_gap("library-list-tray", &dev, dark, tray.y, last.y + last.h, d);
            }

            // 3. Updates
            {
                let (_db, mut st) = blank(&dev, dark);
                st.clock_ms = now as u64;
                st.updates = (0..28)
                    .map(|i| UpdateEntry {
                        manga_id: i + 1,
                        source_id: 5,
                        manga_url: format!("/m/{i}"),
                        manga_title: format!("Update Title {i}"),
                        chapter_id: 100 + i,
                        chapter_name: format!("Chapter {}", 10 + i),
                        date_fetch_ms: now - i * 3_600_000,
                        ..Default::default()
                    })
                    .collect();
                st.screen = Screen::Main(MainTab::Updates);
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let v = st.updates_view();
                let last = v.cells.last().unwrap();
                let last_bottom = st.page_top() - st.scroll_y + last.y + last.h;
                assert_gap("updates", &dev, dark, st.bottom_bar_top(), last_bottom, d);
            }

            // 4. History
            {
                let (_db, mut st) = blank(&dev, dark);
                st.clock_ms = now as u64;
                st.history = (0..28)
                    .map(|i| HistoryEntry {
                        manga_id: i + 1,
                        source_id: 5,
                        manga_url: format!("/m/{i}"),
                        manga_title: format!("History Title {i}"),
                        chapter_id: 200 + i,
                        chapter_name: format!("Chapter {}", 10 + i),
                        last_page_read: 5,
                        last_read_ms: now - i * 86_400_000,
                        ..Default::default()
                    })
                    .collect();
                st.screen = Screen::Main(MainTab::History);
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let lay = st.history_layout();
                let (ly, lh, _) = lay.last().unwrap();
                assert_gap("history", &dev, dark, st.bottom_bar_top(), ly + lh, d);
            }

            // 5. Browse sources
            {
                let (_db, mut st) = blank(&dev, dark);
                st.sources = (1..=25)
                    .map(|i| SourceInfo {
                        id: i,
                        name: format!("Source {i:02}"),
                        lang: if i % 2 == 0 { "en" } else { "ja" }.into(),
                        base_url: format!("https://s{i}.example"),
                        ..Default::default()
                    })
                    .collect();
                st.screen = Screen::Main(MainTab::Browse);
                st.browse_subtab = BrowseSubTab::Sources;
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let cells = st.source_cells();
                let last = cells.last().unwrap();
                assert_gap("browse-sources", &dev, dark, st.bottom_bar_top(), st.sources_list_top() + last.y + last.h, d);
            }

            // 6. Browse -> Extensions
            {
                let (_db, mut st) = blank(&dev, dark);
                st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Repo".into() }];
                st.repo_extensions = (0..26)
                    .map(|i| RepoExtension {
                        name: format!("Ext {i}"),
                        pkg: format!("p.{i}"),
                        lang: "en".into(),
                        code: 10,
                        version: "1.0".into(),
                        repo_base_url: "https://repo.example".into(),
                        ..Default::default()
                    })
                    .collect();
                st.ext_lang_filter = "ALL".into();
                st.screen = Screen::Main(MainTab::Browse);
                st.browse_subtab = BrowseSubTab::Extensions;
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let n = st.extensions_view().len();
                let manage_bottom = st.page_top() - st.scroll_y + st.ext_manage_row_y(n) + EXT_MANAGE_H * d;
                assert_gap("extensions", &dev, dark, st.bottom_bar_top(), manage_bottom, d);
            }

            // 7. More (on compact devices like iphone-se/phone where More scrolls)
            {
                let (db, mut st) = blank(&dev, dark);
                seed_library(&db, &mut st, 12);
                st.screen = Screen::Main(MainTab::More);
                settle(&gl, &mut r, &mut pages, &mut st);
                if st.max_scroll > 0.0 {
                    st.scroll_y = st.max_scroll;
                    settle(&gl, &mut r, &mut pages, &mut st);
                    let infos = st.more_infos();
                    let last = infos.last().unwrap();
                    let last_bottom = st.header_bottom() - st.scroll_y + last.y + last.h;
                    assert_gap("more", &dev, dark, st.bottom_bar_top(), last_bottom, d);
                }
            }

            // 8. Settings hub & subpages (Library / Reader / DataStorage / About)
            for sec in [None, Some(SettingsSection::Library), Some(SettingsSection::DataStorage), Some(SettingsSection::About)] {
                let (_db, mut st) = blank(&dev, dark);
                st.screen = Screen::Main(MainTab::More);
                st.push_screen(match sec {
                    None => Screen::Settings,
                    Some(s) => Screen::SettingsSub(s),
                });
                settle(&gl, &mut r, &mut pages, &mut st);
                if st.max_scroll > 0.0 {
                    st.scroll_y = st.max_scroll;
                    settle(&gl, &mut r, &mut pages, &mut st);
                    let hb = st.header_bottom();
                    let last_bottom = match sec {
                        None => {
                            let hub = st.hub_info();
                            hb - st.scroll_y + hub.tops[st.hub_sections().len()]
                        }
                        Some(s) => {
                            let rows = st.settings_rows(s);
                            let lay = st.settings_row_layout(&rows, 0.0, st.width);
                            let (t, h, _) = lay.last().unwrap();
                            hb - st.scroll_y + manga_core::ui::glass_parts::PAGE_TOP_DP * d + t + h
                        }
                    };
                    assert_gap(&format!("settings-{sec:?}"), &dev, dark, st.page_bottom(), last_bottom, d);
                }
            }

            // 9. Title chapter list (normal + selection tray)
            {
                let (db, mut st) = blank(&dev, dark);
                let m = db
                    .upsert_manga(&MangaItem { source_id: 5, url: "/title".into(), title: "Long Title".into(), in_library: true, ..Default::default() })
                    .unwrap();
                let chs: Vec<ChapterItem> = (0..30)
                    .map(|i| ChapterItem { url: format!("/c/{i}"), name: format!("Chapter {i}"), chapter_number: i as f32, ..Default::default() })
                    .collect();
                db.sync_chapters(m.id, &chs, 30).unwrap();
                st.sources = vec![SourceInfo { id: 5, name: "Example Source".into(), lang: "en".into(), ..Default::default() }];
                st.screen = Screen::Main(MainTab::Library);
                st.open_manga_detail(m, &db);
                st.detail_loading = false;
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let last = st.title_row_rect(st.title_rows().len() - 1).unwrap();
                assert_gap("title-chapters", &dev, dark, st.page_bottom(), last.y + last.h, d);

                let cid = st.detail_chapters[0].id;
                st.chapter_selection = Some(ChapterSelection { ids: [cid].into_iter().collect(), anchor: Some(cid), ..Default::default() });
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let tray = st.full_bar_rect();
                assert!((tray.h - glass_parts::BAR_H_DP * d).abs() < 0.01);
                let last = st.title_row_rect(st.title_rows().len() - 1).unwrap();
                assert_gap("title-chapters-tray", &dev, dark, tray.y, last.y + last.h, d);
            }

            // 10. SourceBrowse grid
            {
                let (db, mut st) = blank(&dev, dark);
                seed_library(&db, &mut st, 30);
                let items = st.library.clone();
                let src = st.sources[0].clone();
                st.screen = Screen::Main(MainTab::Browse);
                st.open_source_with_feed(src, BrowseFeed::Popular);
                st.browse_items = items;
                st.browse_loading = false;
                st.browse_has_next = false;
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let comfortable = st.browse_comfortable();
                let g = st.grid_metrics(comfortable);
                let grid_top = st.header_bottom() + st.browse_bar_h();
                let last = st.grid_card_rect(st.browse_items.len() - 1, grid_top, comfortable);
                assert_gap("source-browse", &dev, dark, st.page_bottom(), last.y + last.h + g.below, d);
            }

            // 11. GlobalSearch results
            {
                let (db, mut st) = blank(&dev, dark);
                seed_library(&db, &mut st, 12);
                let items = st.library.clone();
                st.screen = Screen::Main(MainTab::Browse);
                st.push_screen(Screen::GlobalSearch);
                st.global_query = "lantern".into();
                st.global_results = (1..=6)
                    .map(|sid| SearchGroup { source_id: sid, name: format!("Source {sid}"), loading: false, items: items.clone(), error: None })
                    .collect();
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let lay = st.search_page_layout(false);
                let (ry, rh, _) = lay.last().unwrap();
                let last_bottom = st.header_bottom() - st.scroll_y + ry + rh;
                assert_gap("global-search", &dev, dark, st.page_bottom(), last_bottom, d);
            }

            // 12. Categories
            {
                let (_db, mut st) = blank(&dev, dark);
                st.categories = (0..32)
                    .map(|i| Category { id: i + 1, name: format!("Category {i}"), sort_order: i as i32 })
                    .collect();
                st.screen = Screen::Main(MainTab::More);
                st.push_screen(Screen::Categories);
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let row_h = glass_parts::ROW_MIN_ONE_DP * d;
                let (_, _, ry) = st.deep_cell(st.categories.len() - 1, row_h);
                let last_bottom = st.subpage_list_top() + ry - st.scroll_y + row_h;
                assert_gap("categories", &dev, dark, st.page_bottom(), last_bottom, d);
            }

            // 13. Languages
            {
                let (_db, mut st) = blank(&dev, dark);
                let langs = ["en", "ja", "ko", "zh", "es", "fr", "de", "it", "pt", "ru", "id", "th", "vi", "tr", "pl", "ar", "nl", "sv", "no", "da", "fi", "cs", "ro", "hu"];
                st.repo_extensions = langs
                    .iter()
                    .enumerate()
                    .map(|(i, l)| RepoExtension {
                        name: format!("Ext {i}"),
                        pkg: format!("p.{i}"),
                        lang: (*l).into(),
                        code: 1,
                        repo_base_url: "https://repo.example".into(),
                        ..Default::default()
                    })
                    .collect();
                st.screen = Screen::Main(MainTab::Browse);
                st.push_screen(Screen::Languages);
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let row_h = LANG_ROW_H * d;
                let rows = st.language_rows();
                let (_, _, ry) = st.deep_cell(rows.len() - 1, row_h);
                let last_bottom = st.subpage_list_top() + ry - st.scroll_y + row_h;
                assert_gap("languages", &dev, dark, st.page_bottom(), last_bottom, d);
            }

            // 14. Repos (Screen::Extensions)
            {
                let (_db, mut st) = blank(&dev, dark);
                st.repos = (1..=14)
                    .map(|i| ExtensionRepo { id: i, url: format!("https://repo{i}.example/index.min.json"), name: format!("Repo {i}") })
                    .collect();
                st.screen = Screen::Main(MainTab::More);
                st.push_screen(Screen::Extensions);
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let list = st.repo_list_rect();
                assert_gap("repos", &dev, dark, st.page_bottom(), list.y + list.h, d);
            }

            // 15. Downloads
            {
                let (_db, mut st) = blank(&dev, dark);
                st.download_jobs = (0..20)
                    .map(|i| DownloadJob {
                        manga: MangaItem { id: i + 1, source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), ..Default::default() },
                        chapter: ChapterItem { id: 100 + i, url: format!("/c/{i}"), name: format!("Chapter {i}"), chapter_number: i as f32, ..Default::default() },
                        state: DlState::Running,
                    })
                    .collect();
                st.screen = Screen::Main(MainTab::More);
                st.push_screen(Screen::Downloads);
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let lay = st.downloads_layout();
                let (y, h, _) = lay.last().unwrap();
                assert_gap("downloads", &dev, dark, st.page_bottom(), y + h, d);
            }

            // 16. UpdateErrors
            {
                let (_db, mut st) = blank(&dev, dark);
                st.update_errors = (0..24)
                    .map(|k| UpdateError {
                        manga_id: k + 1,
                        source_id: (k % 12) + 1,
                        title: format!("Manga {k}"),
                        source: format!("Source {} (EN)", (k % 12) + 1),
                        reason: if k % 2 == 0 { "The request timed out" } else { "HTTP 503" }.into(),
                        anime: false,
                    })
                    .collect();
                st.screen = Screen::Main(MainTab::Updates);
                st.push_screen(Screen::UpdateErrors);
                scroll_to_end(&gl, &mut r, &mut pages, &mut st);
                let cards = st.update_error_cards();
                let last = cards.last().unwrap();
                let last_bottom = st.header_bottom() - st.scroll_y + last.y + last.h;
                assert_gap("update-errors", &dev, dark, st.page_bottom(), last_bottom, d);
            }
        }
    }
}
