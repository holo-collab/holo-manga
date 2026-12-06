//! A computer's window with the Library, Updates, History and Browse filled with made-up content,
//! at 2560 x 1300 and 1280 x 800 dp (one pixel to the dp), dark and light.
//! `DESK2_SHOTS=/path/prefix` saves each as raw RGBA (`prefix-<name>.rgba`).

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem, SourceInfo, UpdateEntry};
use manga_core::ui::{AppState, BrowseSubTab, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

pub(crate) const NAMES: [&str; 21] = [
    "Kaiju No. 8", "Blue Lock", "Spy x Family", "Sakamoto Days", "Frieren: Beyond Journey's End", "Dandadan", "Oshi no Ko", "Haikyu!!", "Witch Hat Atelier", "Chainsaw Man", "One Piece",
    "Blue Period", "Mashle: Magic and Muscles", "Vinland Saga", "Mob Psycho 100", "Dorohedoro", "Monster", "Pluto", "Hirayasumi", "Look Back", "Dungeon Meshi",
];
const COLS: [(u32, u32, u32); 6] =
    [(0x2F5F6F, 0x24495A, 0x6FA8B8), (0x7A5A4A, 0x5E4538, 0xC9A48C), (0x4A5A8A, 0x3A476E, 0x9AA8D8), (0x6A3A3A, 0x522D2D, 0xC98A7A), (0x3F6A4A, 0x30523A, 0x94C4A0), (0x6B5A2E, 0x524523, 0xD2B872)];
const DAY: i64 = 86_400_000;
const NOW: i64 = 20_000 * DAY + 13 * 3_600_000;

fn cover_pixels(i: usize) -> Vec<u8> {
    let (w, h) = (256usize, 256usize);
    let (base, band, block) = COLS[i % COLS.len()];
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let in_block = x >= w * 9 / 100 && x < w * 91 / 100 && y >= h * 9 / 100 && y < h * 43 / 100;
            let c = if in_block { block } else if y >= h * 65 / 100 { band } else { base };
            px[(y * w + x) * 4..][..4].copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
        }
    }
    px
}

pub(crate) fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

/// A computer's window in the Modern look, one pixel to the dp, on `tab`, with plenty of content.
pub(crate) fn window(tab: MainTab, dark: bool, w_dp: f32, h_dp: f32, n: usize) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..n {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: NAMES[i % NAMES.len()].into(), in_library: true, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (0..3).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Chapter {}", 100 + c), chapter_number: c as f32, read: i % 3 == 0, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        let c = db.list_chapters(m.id).unwrap().into_iter().next().unwrap();
        db.update_chapter_progress(c.id, m.id, (i % 17) as i32 + 1, 20, false, NOW - (i as i64) * 5 * 3_600_000, true).unwrap();
    }
    let mut st = AppState::new(1.0);
    st.load_from_db(&db);
    st.desktop = true;
    st.density = 1.0;
    st.height = h_dp;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.clock_ms = NOW as u64;
    st.tz_offset_ms = 0;
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = true;
    st.settings.theme_mode = if dark { manga_core::model::ThemeMode::Dark } else { manga_core::model::ThemeMode::Light };
    st.settings.show_category_tabs = true;
    for c in ["Reading", "Plan to read", "Finished", "On hold"] {
        db.add_category(c).unwrap();
    }
    st.categories = db.list_categories().unwrap();
    st.sources = (1..=14).map(|i| SourceInfo { id: i, name: format!("Source {i}"), lang: "en".into(), base_url: format!("https://s{i}.example"), ..Default::default() }).collect();
    st.sources[0].id = 5;
    st.updates = (0..n)
        .map(|i| UpdateEntry {
            manga_id: i as i64 + 1,
            source_id: 5,
            manga_url: format!("/m/{i}"),
            manga_title: NAMES[i % NAMES.len()].into(),
            chapter_id: 100 + i as i64,
            chapter_name: format!("Chapter {}", 100 + i),
            date_fetch_ms: NOW - (i as i64 + 1) * 3_600_000 * 2,
            read: i % 5 == 4,
            downloaded: i % 7 == 3,
            ..Default::default()
        })
        .collect();
    st.updates_checked_ms = NOW - 2 * 3_600_000;
    st.history = db.list_history(120, 0).unwrap();
    st.settings.pinned_sources = vec![5, 2];
    st.browse_subtab = BrowseSubTab::Sources;
    st.set_window_width(w_dp);
    st.refresh_history_pickups_if_needed(&db);
    st.screen = Screen::Main(tab);
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

pub(crate) fn paint_all(gl: &Gl, r: &mut Renderer, st: &AppState) {
    for (i, m) in st.library.iter().enumerate() {
        let name = NAMES.iter().position(|n| *n == m.title).unwrap_or(i);
        r.icon(gl, &m.cover_key(), &cover_pixels(name), 256, 256);
    }
    for u in &st.updates {
        let i = NAMES.iter().position(|n| *n == u.manga_title).unwrap_or(0);
        r.icon(gl, &format!("cov:{}:{}", u.source_id, u.manga_url), &cover_pixels(i), 256, 256);
    }
    for h in &st.history {
        let i = NAMES.iter().position(|n| *n == h.manga_title).unwrap_or(0);
        r.icon(gl, &format!("cov:{}:{}", h.source_id, h.manga_url), &cover_pixels(i), 256, 256);
    }
}

pub(crate) fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    let size = (st.window_w() as u32, st.height as u32);
    for _ in 0..30 {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
        if !r.wants_redraw() && !st.spinner_drawn {
            break;
        }
    }
    px
}

#[test]
fn the_four_tab_pages_in_a_wide_and_a_normal_window() {
    let Ok(prefix) = std::env::var("DESK2_SHOTS") else { return };
    let Some((gl, mut r, mut pages)) = gpu() else { return };
    for dark in [true, false] {
        for (w, h) in [(2560.0f32, 1300.0f32), (1280.0, 800.0)] {
            for (tab, name) in [(MainTab::Library, "library"), (MainTab::Updates, "updates"), (MainTab::History, "history"), (MainTab::Browse, "browse")] {
                let (_db, mut st) = window(tab, dark, w, h, 42);
                paint_all(&gl, &mut r, &st);
                let px = shot(&gl, &mut r, &mut pages, &mut st);
                std::fs::write(format!("{prefix}-{name}-{}-{}.rgba", w as u32, if dark { "dark" } else { "light" }), px).unwrap();
            }
        }
    }
}

/// The empty room is gone: the content of every tab page reaches the window's right margin, in a
/// very wide window, dark and light; and the top row's buttons are at that margin too.
#[test]
fn the_content_and_the_buttons_reach_the_right_margin_of_a_very_wide_window() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        for tab in [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse] {
            let (_db, mut st) = window(tab, dark, 2560.0, 1300.0, 42);
            paint_all(&gl, &mut r, &st);
            let px = shot(&gl, &mut r, &mut pages, &mut st);
            let w = st.window_w() as usize;
            let at = |x: usize, y: usize| [px[(y * w + x) * 4], px[(y * w + x) * 4 + 1], px[(y * w + x) * 4 + 2]];
            let page = at(w - 4, 1296);
            let differs = |x0: usize, x1: usize, y0: usize, y1: usize| (y0..y1).any(|y| (x0..x1).any(|x| at(x, y) != page));
            let hb = st.header_bottom() as usize;
            let tag = format!("{tab:?} dark={dark}");
            assert!(differs(w - 60, w - 34, hb + 10, 1200), "{tag}: nothing reaches the right margin");
            // The header's buttons end at the margin: something is drawn right up to it.
            let h = st.header_rects();
            let t = h.trailing.unwrap();
            let right = (st.frame_shift() + t.x + t.w) as usize;
            assert_eq!(right, w - 32, "{tag}");
            assert!(differs(right - 40, right - 4, (t.y + 4.0) as usize, (t.y + t.h - 4.0) as usize), "{tag}: the buttons are drawn at the margin");
            // And the room beyond the margin is empty.
            assert!(!differs(w - 30, w, hb + 10, 1200), "{tag}: the margin is empty");
        }
    }
}
