//! The reader's own message (a site that isn't installed, a chapter that wouldn't load) is
//! shown whole, wrapped over as many lines as it needs.
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu reader_message`

use manga_core::model::{ChapterItem, Look, MangaItem};
use manga_core::ui::Screen;
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

#[test]
fn a_long_reader_message_wraps_instead_of_being_cut_off() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = crate::pages_screen_tests::base(true, look);
        let m = MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), ..Default::default() };
        let ch = ChapterItem { url: "/c".into(), name: "Chapter 1".into(), ..Default::default() };
        st.open_reader(m, vec![ch], 0);
        st.screen = Screen::Reader;
        if let Some(rd) = st.reader.as_mut() {
            rd.loading_pages = false;
            rd.hud_visible = false;
            rd.error = Some("Weeb Central isn't installed. Install it in Browse > Extensions to read this".into());
        }
        let mut batch = Batch::new();
        let mut px = Vec::new();
        for _ in 0..10 {
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            px = gl.capture((780, 1688));
            if !r.wants_redraw() {
                break;
            }
        }
        // Rows that hold red message pixels, grouped into lines.
        let red_row = |y: usize| (0..780usize).any(|x| {
            let p = &px[(y * 780 + x) * 4..][..4];
            p[0] > 200 && p[1] < 135 && p[2] < 135
        });
        let mut lines = 0;
        let mut inside = false;
        for y in 0..1688 {
            let on = red_row(y);
            if on && !inside {
                lines += 1;
            }
            inside = on;
        }
        assert!(lines >= 2, "{look:?}: the message is on {lines} line(s), cut off");
    }
}

#[test]
fn the_reader_message_is_in_the_looks_own_red_not_classics() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (look, classic_red) in [(Look::Modern, false), (Look::Classic, true)] {
        let (_db, mut st) = crate::pages_screen_tests::base(true, look);
        let m = MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), ..Default::default() };
        let ch = ChapterItem { url: "/c".into(), name: "Chapter 1".into(), ..Default::default() };
        st.open_reader(m, vec![ch], 0);
        st.screen = Screen::Reader;
        if let Some(rd) = st.reader.as_mut() {
            rd.loading_pages = false;
            rd.hud_visible = false;
            rd.error = Some("Weeb Central isn't installed. Install it in Browse > Extensions to read this".into());
        }
        let mut batch = Batch::new();
        let mut px = Vec::new();
        for _ in 0..10 {
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            px = gl.capture((780, 1688));
            if !r.wants_redraw() {
                break;
            }
        }
        // Classic's message is 0xFF4444 (255, 68, 68); count its solid pixels. (Modern's red is Apple's
        // 0xFF4245, a hair different: 66 in green and blue.)
        let n = px.chunks(4).filter(|p| p[0] >= 250 && (67..=69).contains(&p[1]) && (67..=69).contains(&p[2])).count();
        assert_eq!(n > 20, classic_red, "{look:?}: {n} pixels of Classic's red");
    }
}

#[test]
fn a_chapter_that_will_not_load_is_centred_and_offers_retry() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = crate::pages_screen_tests::base(true, look);
        st.sources = vec![manga_core::model::SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
        let m = MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), ..Default::default() };
        let ch = ChapterItem { url: "/c".into(), name: "Chapter 1".into(), ..Default::default() };
        st.open_reader(m, vec![ch], 0);
        st.screen = Screen::Reader;
        if let Some(rd) = st.reader.as_mut() {
            rd.loading_pages = false;
            rd.hud_visible = false;
            rd.error = Some("Failed to connect to api.mangadex.org/139.255.196.196:443".into());
        }
        let mut batch = Batch::new();
        let mut px = Vec::new();
        for _ in 0..10 {
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            px = gl.capture((780, 1688));
            if !r.wants_redraw() {
                break;
            }
        }
        if let Ok(prefix) = std::env::var("PAGES_SHOTS") {
            std::fs::write(format!("{prefix}-reader-chapter-error-{look:?}.rgba"), &px).unwrap();
        }
        let at = |x: usize, y: usize| -> [u8; 4] { px[(y * 780 + x) * 4..][..4].try_into().unwrap() };
        // The red line of plain words sits in the middle of the screen, not against the left edge.
        let red = |p: [u8; 4]| p[0] > 200 && p[1] < 135 && p[2] < 135;
        let (mut lo, mut hi) = (780usize, 0usize);
        for y in 0..1688 {
            for x in 0..780 {
                if red(at(x, y)) {
                    lo = lo.min(x);
                    hi = hi.max(x);
                }
            }
        }
        assert!(hi > lo, "{look:?}: no message drawn");
        let mid = (lo + hi) as f32 * 0.5;
        assert!((mid - 390.0).abs() < 8.0, "{look:?}: the message runs {lo}..{hi}, not centred");
        // And a Retry button is drawn where a tap asks again.
        let b = st.reader_retry_rect();
        let back = at(4, 4);
        let mut marks = 0;
        for y in b.y as usize..(b.y + b.h) as usize {
            for x in b.x as usize..(b.x + b.w) as usize {
                let p = at(x, y);
                if (0..3).any(|i| (p[i] as i32 - back[i] as i32).abs() > 24) {
                    marks += 1;
                }
            }
        }
        assert!(marks > 400, "{look:?}: no Retry button ({marks} marked pixels)");
    }
}

#[test]
fn the_reader_fetches_a_picture_again_after_the_texture_cache_evicts_it() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut renderer = Renderer::new(&gl, RendererConfig::LAUNCHER);
    renderer.load_fonts();
    let mut pictures = PagePass::new(&gl);
    let (db, mut st) = crate::pages_screen_tests::base(true, Look::Modern);
    st.open_reader(
        MangaItem { source_id: 5, url: "/m".into(), ..Default::default() },
        vec![ChapterItem { url: "/c".into(), ..Default::default() }],
        0,
    );
    st.on_page_list_loaded(5, "/c", (0..24).map(|index| manga_core::model::PageInfo {
        index, url: format!("/page/{index}"), image_url: String::new(),
    }).collect(), None, 0, &db);
    for index in 0..24 {
        st.reader.as_mut().unwrap().current_page = index;
        st.queue_reader_preloads();
        let key = st.reader.as_ref().unwrap().page_key(index);
        st.on_page_arrived(&key, index as i32);
        pictures.upload_rgba(&gl, key, 1, 1, &[255; 4]);
    }
    let key = st.reader.as_ref().unwrap().page_key(0);
    assert!(!pictures.has(&key));
    st.reader.as_mut().unwrap().current_page = 0;
    st.cmds.clear();
    draw_app(&gl, &mut renderer, &mut pictures, &mut Batch::new(), &mut st);
    assert!(st.cmds.iter().any(|cmd| matches!(cmd,
        manga_core::ui::AppCmd::FetchPageImage { page_index: 0, .. }
    )));
}

#[test]
fn constrained_picture_caches_keep_the_current_page_without_fetch_ping_pong() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    for (count, bytes) in [(1, 16), (16, 4), (16, 12), (16, 64)] {
        let mut pictures = PagePass::with_budget(&gl, count, bytes);
        let (db, mut st) = crate::pages_screen_tests::base(true, Look::Modern);
        st.open_reader(
            MangaItem { source_id: 5, url: "/m".into(), ..Default::default() },
            vec![ChapterItem { url: "/c".into(), ..Default::default() }], 0,
        );
        st.on_page_list_loaded(5, "/c", (0..2).map(|index| manga_core::model::PageInfo {
            index, url: format!("/page/{index}"), image_url: String::new(),
        }).collect(), None, 0, &db);
        let current = st.reader.as_ref().unwrap().page_key(0);
        pictures.set_reader_page(Some(current.clone()));
        let mut fetched = Vec::new();
        for _ in 0..100 {
            for cmd in std::mem::take(&mut st.cmds) {
                if let manga_core::ui::AppCmd::FetchPageImage { page_key, page_index, .. } = cmd {
                    fetched.push(page_index);
                    st.on_page_arrived(&page_key, page_index);
                    pictures.upload_rgba(&gl, page_key, 1, 2, &[255; 8]);
                }
            }
            st.reconcile_reader_pictures(|key| pictures.has(key));
            st.clock_ms += 1000;
        }
        assert_eq!(fetched, vec![0, 1], "neighbours are fetched once even when they cannot fit");
        assert!(pictures.has(&current), "the visible page survives every neighbour upload");
        let next = st.reader.as_ref().unwrap().page_key(1);
        assert_eq!(pictures.has(&next), count > 1 && bytes >= 16);
        st.reader.as_mut().unwrap().current_page = 1;
        pictures.set_reader_page(Some(next.clone()));
        st.reconcile_reader_pictures(|key| pictures.has(key));
        for cmd in std::mem::take(&mut st.cmds) {
            if let manga_core::ui::AppCmd::FetchPageImage { page_key, page_index, .. } = cmd {
                st.on_page_arrived(&page_key, page_index);
                pictures.upload_rgba(&gl, page_key, 1, 2, &[255; 8]);
            }
        }
        assert!(pictures.has(&next), "navigation admits an oversized current page");
    }
}

#[test]
fn priority_order_protects_next_page_under_tight_page_pass_budget() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    // Fits 3 pages of 2x2 RGBA (16 bytes each = 48 bytes total).
    let mut pictures = PagePass::with_budget(&gl, 10, 48);
    let (db, mut st) = crate::pages_screen_tests::base(true, Look::Modern);
    st.open_reader(
        MangaItem { source_id: 5, url: "/m".into(), ..Default::default() },
        vec![ChapterItem { url: "/c".into(), ..Default::default() }],
        0,
    );
    st.on_page_list_loaded(
        5,
        "/c",
        (0..6)
            .map(|index| manga_core::model::PageInfo { index, url: format!("/page/{index}"), image_url: String::new() })
            .collect(),
        None,
        0,
        &db,
    );
    let keys: Vec<String> = (0..6).map(|i| st.reader.as_ref().unwrap().page_key(i)).collect();
    pictures.set_reader_pages(st.protected_page_keys());
    pictures.set_reader_priority_pages(st.priority_page_keys());
    for k in &keys[0..5] {
        pictures.upload_rgba(&gl, k.clone(), 2, 2, &[255; 16]);
    }
    assert!(pictures.has(&keys[0]) && pictures.has(&keys[1]) && pictures.has(&keys[2]));
    assert!(!pictures.has(&keys[3]) && !pictures.has(&keys[4]));

    // Advance to page 1: page 3 should now evict page 0, keeping 1, 2, 3 hot.
    st.reader.as_mut().unwrap().current_page = 1;
    pictures.set_reader_pages(st.protected_page_keys());
    pictures.set_reader_priority_pages(st.priority_page_keys());
    pictures.upload_rgba(&gl, keys[3].clone(), 2, 2, &[255; 16]);
    assert!(pictures.has(&keys[1]) && pictures.has(&keys[2]) && pictures.has(&keys[3]));
    assert!(!pictures.has(&keys[0]));
}

#[test]
fn webtoon_strip_draws_transition_footer_and_next_chapter_continuously() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut renderer = Renderer::new(&gl, RendererConfig::LAUNCHER);
    renderer.load_fonts();
    let mut pictures = PagePass::new(&gl);
    let (db, mut st) = crate::pages_screen_tests::base(true, Look::Modern);
    st.width = 780.0;
    st.height = 1688.0;
    st.density = 2.0;
    st.settings.reader_hint_seen = true;
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "W".into(), in_library: true, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[
        ChapterItem { url: "/c2".into(), name: "Ch 2".into(), chapter_number: 2.0, ..Default::default() },
        ChapterItem { url: "/c1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() },
    ], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.open_reader(m, chs, 1);
    st.reader.as_mut().unwrap().mode = manga_core::model::ReaderMode::Webtoon;
    let mk_pages = |p: &str| (0..2).map(|i| manga_core::model::PageInfo { index: i, url: format!("/{p}/{i}"), image_url: String::new() }).collect();
    st.on_page_list_loaded(5, "/c1", mk_pages("c1"), None, 10, &db);
    st.on_page_list_loaded(5, "/c2", mk_pages("c2"), None, 11, &db);

    draw_app(&gl, &mut renderer, &mut pictures, &mut Batch::new(), &mut st);
    let r = st.reader.as_ref().unwrap();
    let end_y = r.strip_chapter_end_y;
    let next_y = r.next_strip_start_y.expect("next chapter is stitched below the transition footer");
    assert!(end_y > 0.0 && next_y > end_y);
    assert!(r.strip_max_scroll >= next_y, "short chapters can still scroll across the chapter boundary");

    // Scroll onto Ch 2 via touch drag and confirm seamless chapter promotion.
    st.reader.as_mut().unwrap().strip_scroll = next_y - 20.0;
    st.on_touch(0, 390.0, 900.0, 100, &db);
    st.on_touch(1, 390.0, 820.0, 116, &db);
    assert_eq!(st.reader.as_ref().unwrap().chapters[st.reader.as_ref().unwrap().chapter_idx].name, "Ch 2");
    assert!((st.reader.as_ref().unwrap().strip_scroll - 60.0).abs() < 0.01);
}
