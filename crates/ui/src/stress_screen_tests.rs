//! End-to-end GPU visual-invariant, animation, and cache torture suite.
//!
//! Catches cross-system regressions (e.g., `scroll_cache::RetainedUi` vs `page_slide`, mid-slide
//! interrupted tab switches, stuck springs causing 120 Hz idle drain, and Reader GPU cache leaks)
//! on a headless Vulkan renderer (`cargo test -p manga-ui --features wgpu stress_screen`).

use manga_core::model::{ChapterItem, Look, PageInfo, ReaderMode, ThemeMode};
use manga_core::ui::{AppState, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

fn settle(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, max_steps: usize) {
    let mut b = Batch::new();
    for _ in 0..max_steps {
        st.advance_motion_ms(32.0);
        draw_app(gl, r, pages, &mut b, st);
        if !st.motion.moving() && !st.needs_scroll_frame() && !r.wants_redraw() {
            break;
        }
    }
}

/// Max per-channel pixel spread inside `[x0..x1, y0..y1]`. A flat solid background (blank screen)
/// has spread == 0.
fn content_spread(px: &[u8], w: u32, h: u32, x0: f32, y0: f32, x1: f32, y1: f32) -> i32 {
    let x0 = (x0.max(0.0) as u32).min(w.saturating_sub(1));
    let x1 = (x1.max(0.0) as u32).min(w);
    let y0 = (y0.max(0.0) as u32).min(h.saturating_sub(1));
    let y1 = (y1.max(0.0) as u32).min(h);
    if x1 <= x0 || y1 <= y0 {
        return 0;
    }
    let at = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
    };
    let first = at(x0, y0);
    let mut worst = 0;
    // Stride by 2 px for fast torture scanning without missing any card/text band.
    for y in (y0..y1).step_by(2) {
        for x in (x0..x1).step_by(2) {
            let p = at(x, y);
            worst = worst.max((0..3).map(|k| (p[k] - first[k]).abs()).max().unwrap());
            if worst > 40 {
                return worst;
            }
        }
    }
    worst
}

/// Torture 1: Scroll Library (building & hitting GPU `RetainedUi`), then rapidly hammer:
/// - Continue/Title Detail -> scroll chapters -> Back (verifying EVERY slide frame is non-blank)
/// - Rapid mid-slide interrupted tab switching (`Library -> Updates -> History -> Browse -> More -> Library`)
/// - Library filter sheet open/close while scrolled
/// - Final settle check: ZERO stuck springs and ZERO infinite redraw loops (`!needs_scroll_frame()`).
#[test]
fn torture_retained_scroll_navigation_tabs_and_overlays_never_blank_or_stick() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let mut b = Batch::new();

    for (dark, look) in [(true, Look::Modern), (false, Look::Modern), (true, Look::Classic)] {
        let (db, mut st) = crate::library_screen_tests::state(24, dark, look);
        st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
        crate::library_screen_tests::paint_covers(&gl, &mut r, &st);

        // Seed a chapter + reading progress on manga[0] so the Continue card is active on Library.
        let m0 = st.library[0].clone();
        let chs = vec![
            ChapterItem { id: 0, manga_id: m0.id, url: "/c/1".into(), name: "Chapter 1".into(), chapter_number: 1.0, ..Default::default() },
            ChapterItem { id: 0, manga_id: m0.id, url: "/c/2".into(), name: "Chapter 2".into(), chapter_number: 2.0, ..Default::default() },
        ];
        db.sync_chapters(m0.id, &chs, 1_700_000_000_000).unwrap();
        let saved_chs = db.list_chapters(m0.id).unwrap();
        db.update_chapter_progress(saved_chs[0].id, m0.id, 3, 12, false, 1_700_000_000_000, true).unwrap();
        crate::library_screen_tests::reload(&mut st, &db, dark);
        st.settings.look = look;
        settle(&gl, &mut r, &mut pages, &mut st, 12);

        let w = st.window_w() as u32;
        let h = st.height as u32;
        let d = st.density;
        let body_y0 = st.header_bottom() + 90.0 * d;
        let body_y1 = (st.nav_bar_rect().y - 12.0 * d).max(body_y0 + 30.0);

        // 1. Active scroll torture: populate and hit GPU `RetainedUi` slot 0.
        let _ = crate::draw_ui::take_retained_stats();
        st.touch.active = true;
        for y in [2.0f32, 6.0, 12.0, 20.0, 32.0, 18.0, 4.0, 0.0] {
            st.scroll_y = y;
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
        }
        let (hits, builds, _) = crate::draw_ui::take_retained_stats();
        assert!(
            builds > 0 && hits > 0,
            "dark={dark} {look:?}: active scroll must build & hit RetainedUi (hits={hits}, builds={builds})"
        );
        st.touch.active = false;
        settle(&gl, &mut r, &mut pages, &mut st, 10);

        // 2. 4x rapid Detail -> scroll -> Back cycles, checking EVERY frame of the Back slide.
        for cycle in 0..4 {
            let target = st.library[cycle % st.library.len()].clone();
            st.open_manga_detail(target, &db);
            for _ in 0..4 {
                st.advance_motion_ms(24.0);
                draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
            }
            st.scroll_y = 80.0 * d;
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
            st.handle_back(&db);
            assert_eq!(st.screen, Screen::Main(MainTab::Library));
            for step in 0..10 {
                if step > 0 {
                    st.advance_motion_ms(24.0);
                }
                draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
                let px = gl.capture((w, h));
                let sp = content_spread(&px, w, h, 16.0 * d, body_y0, st.width - 16.0 * d, body_y1);
                assert!(
                    sp > 18,
                    "dark={dark} {look:?} cycle={cycle} step={step}: Library blanked during Back slide (spread={sp})"
                );
            }
        }

        // 3. Rapid mid-slide interrupted tab switching (`Library -> Updates -> History -> Browse -> More -> Library`).
        for tab in [MainTab::Updates, MainTab::History, MainTab::Browse, MainTab::More, MainTab::Library] {
            st.switch_main_tab(tab, &db);
            for step in 0..4 {
                st.advance_motion_ms(24.0);
                draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
                let px = gl.capture((w, h));
                let sp = content_spread(&px, w, h, 12.0 * d, st.header_bottom(), st.width - 12.0 * d, body_y1);
                assert!(
                    sp > 10,
                    "dark={dark} {look:?} tab={tab:?} step={step}: content blanked during tab transition (spread={sp})"
                );
            }
        }

        // 4. Open & close Library filter sheet over scrolled Library.
        st.scroll_y = 40.0 * d;
        st.lib_sheet_open = true;
        for _ in 0..4 {
            st.advance_motion_ms(24.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
        }
        st.handle_back(&db);
        assert!(!st.lib_sheet_open);
        for step in 0..6 {
            st.advance_motion_ms(24.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
            let px = gl.capture((w, h));
            let sp = content_spread(&px, w, h, 16.0 * d, body_y0, st.width - 16.0 * d, body_y1);
            assert!(sp > 18, "dark={dark} {look:?} step={step}: Library blanked after sheet close (spread={sp})");
        }

        // 5. Settle cleanly — ZERO stuck springs or infinite 120 Hz redraws!
        settle(&gl, &mut r, &mut pages, &mut st, 40);
        assert!(!st.motion.moving(), "dark={dark} {look:?}: motion stuck moving after stress");
        assert!(!st.needs_scroll_frame(), "dark={dark} {look:?}: needs_scroll_frame stuck true after stress");
    }
}

/// Torture 2: Reader rapid page flips + Webtoon scroll + background `retain_pages` + foreground
/// lookahead re-warm + exit `clear_all` VRAM leak check.
#[test]
fn torture_reader_paging_background_retain_and_exit_vram_cleanup() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (db, mut st) = crate::library_screen_tests::state(6, true, Look::Modern);
    let m = st.library[0].clone();
    let ch = ChapterItem { id: 101, manga_id: m.id, url: "/c/stress".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() };

    let mut b = Batch::new();
    let dummy_rgba = vec![0x88u8; 64 * 96 * 4];

    for mode in [ReaderMode::Ltr, ReaderMode::Webtoon] {
        st.settings.default_reader_mode = mode;
        st.open_reader(m.clone(), vec![ch.clone()], 0);
        let page_list: Vec<PageInfo> = (0..20)
            .map(|i| PageInfo { index: i, url: format!("/p/{i}"), image_url: format!("https://cdn.test/{i}.jpg") })
            .collect();
        st.on_page_list_loaded(m.source_id, &ch.url, page_list, None, 1_700_000_000_000, &db);

        // Upload pages 0..8 and flip through pages 0..6 rapidly.
        let mut uploaded_keys = Vec::new();
        for idx in 0..8 {
            let key = st.reader.as_ref().unwrap().page_key(idx);
            pages.set_reader_pages(st.protected_page_keys());
            pages.set_reader_priority_pages(st.priority_page_keys());
            pages.upload_rgba(&gl, key.clone(), 64, 96, &dummy_rgba);
            st.on_page_arrived(&key, idx as i32);
            st.on_page_size(&key, idx as i32, 64, 96, &db);
            uploaded_keys.push(key);
        }
        for step in 0..5 {
            if let Some(rd) = st.reader.as_mut() {
                rd.current_page = step;
            }
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
        }

        // Simulate 3x background -> foreground app switches while reading.
        for _ in 0..3 {
            let keep = st.protected_page_keys();
            assert!(!keep.is_empty(), "{mode:?}: protected_page_keys must be non-empty");
            pages.retain_pages(&gl, &keep);
            for k in &keep {
                assert!(pages.has(k), "{mode:?}: visible page {k} must stay resident across backgrounding");
            }
            for k in &uploaded_keys {
                if !keep.contains(k) {
                    assert!(!pages.has(k), "{mode:?}: off-screen page {k} must be evicted on background");
                }
            }
            st.cmds.clear();
            st.warm_reader_next_pages(|k| pages.has(k));
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
        }

        // Exit Reader and verify 100% GPU texture cleanup (no VRAM leak).
        st.handle_back(&db);
        assert!(st.reader.is_none());
        pages.clear_all(&gl);
        assert!(pages.is_empty(), "{mode:?}: Reader exit must release all GPU page textures");
        settle(&gl, &mut r, &mut pages, &mut st, 30);
        assert!(!st.needs_scroll_frame(), "{mode:?}: stationary screen after Reader exit must settle");
    }
}

/// Torture 3: Safe-area bleed guard (MigrateList, MigrateSource, Repos on iPhone with 34dp bot_ins),
/// narrow-phone (360dp) chip overflow guard (MigrateTargets, GlobalSearch), and exact MigrateSearch
/// chip hit-testing guard.
#[test]
fn torture_safe_area_clip_narrow_chips_and_migrate_search_hit_test() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let mut b = Batch::new();

    // --- 1. iPhone 15/18 safe-area bleed guard (393x852@3x, top=59dp, bot=34dp) ---
    let db = manga_core::db::MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.set_base_density(3.0);
    st.width = 393.0 * 3.0;
    st.height = 852.0 * 3.0;
    st.top_ins = 59.0 * 3.0;
    st.bot_ins = 34.0 * 3.0;
    st.set_window_width(st.width);
    st.settings.look = Look::Modern;
    st.settings.theme_mode = ThemeMode::Dark;
    st.settings.setup_done = true;
    st.settings.frosted_glass = true;
    st.keyboard_shows_page = true;
    st.bands_to_screen_edges = true;

    for sid in 1..=18i64 {
        let m = db
            .upsert_manga(&manga_core::model::MangaItem {
                source_id: sid,
                url: format!("/m/{sid}"),
                title: format!("Source {sid} Title"),
                in_library: true,
                total_chapters: 24,
                unread_count: 5,
                ..Default::default()
            })
            .unwrap();
        let _ = db.set_in_library(m.id, true, 0);
        st.sources.push(manga_core::model::SourceInfo {
            id: sid,
            name: format!("Site {sid}"),
            lang: "en".into(),
            ..Default::default()
        });
    }
    for i in 0..8 {
        let _ = db.add_repo(&format!("https://repo{i}.example/index.min.json"), &format!("Repo {i}"));
    }
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.theme_mode = ThemeMode::Dark;

    let (w, h) = (st.width as u32, st.height as u32);
    let safe_y0 = st.height - st.bot_ins + 4.0;
    let safe_y1 = st.height - 2.0;

    // 1a. MigrateList with 0 selected, scrolled so a row straddles `st.height - st.bot_ins`.
    st.screen = Screen::MigrateList;
    st.migrate_sources_selected.clear();
    st.scroll_y = 37.0 * 3.0;
    draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
    let px = gl.capture((w, h));
    let bleed = content_spread(&px, w, h, 8.0, safe_y0, st.width - 8.0, safe_y1);
    assert_eq!(bleed, 0, "MigrateList (0 selected) leaked pixels into bottom safe area (spread={bleed})");

    // 1b. MigrateList with 1 selected (bottom action bar visible), scrolled mid-list.
    st.migrate_sources_selected.insert(4);
    st.scroll_y = 120.0 * 3.0;
    draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
    let bar_top = st.migrate_sources_bar_top();
    let px = gl.capture((w, h));
    let under_btn = content_spread(&px, w, h, 8.0, bar_top + 60.0 * 3.0, st.width - 8.0, safe_y1);
    assert_eq!(under_btn, 0, "MigrateList (1 selected) leaked list row beneath bottom action button (spread={under_btn})");

    // 1c. MigrateSource with 20 titles and 0 selected, scrolled mid-list.
    for j in 0..20 {
        let m = db
            .upsert_manga(&manga_core::model::MangaItem {
                source_id: 1,
                url: format!("/s1/{j}"),
                title: format!("Series One Item {j}"),
                in_library: true,
                total_chapters: 10,
                ..Default::default()
            })
            .unwrap();
        let _ = db.set_in_library(m.id, true, 0);
    }
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.theme_mode = ThemeMode::Dark;
    st.migrate_source_id = 1;
    st.screen = Screen::MigrateSource;
    st.migrate_selected.clear();
    st.scroll_y = 43.0 * 3.0;
    draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
    let px = gl.capture((w, h));
    let bleed_src = content_spread(&px, w, h, 8.0, safe_y0, st.width - 8.0, safe_y1);
    assert_eq!(bleed_src, 0, "MigrateSource (0 selected) leaked pixels into bottom safe area (spread={bleed_src})");

    // 1d. Extension Repositories with 8 repos, scrolled mid-list + armed remove button doesn't spin 120 Hz.
    st.screen = Screen::Extensions;
    st.scroll_y = 51.0 * 3.0;
    if let Some(first_repo) = st.repos.first() {
        st.repo_remove_armed = Some((first_repo.id, st.clock_ms + 4_000));
    }
    draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
    assert!(!st.spinner_drawn, "Repos armed Remove must use one-shot deadline wake, not spinner_drawn 120Hz spin");
    let px = gl.capture((w, h));
    let bleed_repos = content_spread(&px, w, h, 8.0, safe_y0, st.width - 8.0, safe_y1);
    assert_eq!(bleed_repos, 0, "Repos leaked card/buttons into bottom safe area (spread={bleed_repos})");
    st.repo_remove_armed = None;

    // --- 2. Narrow phone (360dp) chip overflow & MigrateSearch hit-test ---
    st.width = 360.0 * 3.0;
    st.height = 720.0 * 3.0;
    st.set_window_width(st.width);
    st.settings.show_nsfw_sources = true;
    st.sources.push(manga_core::model::SourceInfo {
        id: 99,
        name: "Long Lang Source".into(),
        lang: "zh-hans".into(),
        is_nsfw: true,
        ..Default::default()
    });
    st.open_migrate_targets(manga_core::ui::MigrateTargetsNext::Configure);
    if let Some(mt) = st.migrate_targets.as_mut() {
        mt.lang_filter = Some("zh-hans".into());
        mt.selected = vec![1, 2];
    }
    let right_edge = st.width - 15.5 * 3.0;
    for (r_chip, lbl, _) in st.migrate_targets_filter_chips() {
        assert!(
            r_chip.x + r_chip.w <= right_edge,
            "MigrateTargets filter chip '{lbl}' overflows 360dp phone: right={} > {right_edge}",
            r_chip.x + r_chip.w
        );
    }
    for (idx, r_chip) in st.migrate_targets_quick_chips().into_iter().enumerate() {
        assert!(
            r_chip.x + r_chip.w <= right_edge,
            "MigrateTargets quick chip #{idx} overflows 360dp phone: right={} > {right_edge}",
            r_chip.x + r_chip.w
        );
    }
    st.settings.source_langs = vec!["zh-hans".into(), "en".into(), "ja".into()];
    for (idx, r_chip) in st.search_scope_chips().into_iter().enumerate() {
        assert!(
            r_chip.x + r_chip.w <= right_edge,
            "GlobalSearch scope chip #{idx} overflows 360dp phone: right={} > {right_edge}",
            r_chip.x + r_chip.w
        );
    }

    // 2b. MigrateSearch: tapping the drawn "Sources (N)" chip MUST open MigrateTargets, NOT Languages.
    st.screen = Screen::MigrateSearch;
    st.scroll_y = 0.0;
    st.migrate_query = "Damedol".into();
    draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
    let (_, src_chip) = st.migrate_search_chips.expect("MigrateSearch must cache exact chip rects");
    let sc = src_chip.expect("MigrateSearch must draw Sources chip");
    // Tap the LEFT QUARTER of the visible Sources chip (previously mis-routed to Languages!).
    let (tx, ty) = (sc.x + sc.w * 0.25, sc.y + sc.h * 0.5);
    st.on_touch(0, tx, ty, 10, &db);
    st.on_touch(2, tx, ty, 20, &db);
    assert_eq!(
        st.screen,
        Screen::MigrateTargets,
        "Tapping left quarter of MigrateSearch 'Sources (3)' chip must open MigrateTargets, not Languages"
    );
}
