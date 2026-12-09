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
            for (tab, name) in [(MainTab::Library, "library"), (MainTab::Updates, "updates"), (MainTab::History, "history"), (MainTab::Browse, "browse"), (MainTab::More, "more")] {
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

// ---- D: the side panel as Apple's sidebar ----

use crate::palette::palette;
use crate::settings_draw::{side_capsule, side_hairline, side_tone};

fn dist(a: [u8; 3], c: u32) -> i32 {
    let b = [(c >> 16) as i32, (c >> 8 & 0xFF) as i32, (c & 0xFF) as i32];
    (0..3).map(|i| (a[i] as i32 - b[i]).abs()).max().unwrap()
}

#[test]
fn the_side_panel_is_a_flat_column_with_neutral_capsule_rows_and_accent_icons() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        for tab in [MainTab::Updates, MainTab::Library] {
            let (_db, mut st) = window(tab, dark, 1280.0, 800.0, 21);
            paint_all(&gl, &mut r, &st);
            let px = shot(&gl, &mut r, &mut pages, &mut st);
            let w = st.window_w() as usize;
            let at = |x: f32, y: f32| [px[(y as usize * w + x as usize) * 4], px[(y as usize * w + x as usize) * 4 + 1], px[(y as usize * w + x as usize) * 4 + 2]];
            let pal = palette(&st);
            let page = crate::draw_ui::bg(&st);
            let (tone, cap, line) = (side_tone(pal, page), side_capsule(pal, side_tone(pal, page)), side_hairline(pal, side_tone(pal, page)));
            let tag = format!("{tab:?} dark={dark}");
            let (h, side) = (st.height, st.side_frame());
            // A flat column from the top to the bottom: no card, no rounded corners, no strip round it.
            for (x, y) in [(1.0, 1.0), (1.0, h - 2.0), (side - 6.0, 1.0), (side - 6.0, h - 2.0), (130.0, h - 100.0), (240.0, 520.0)] {
                assert!(dist(at(x, y), tone) <= 1, "{tag}: ({x}, {y}) is {:?}, the panel's tone is {tone:06x}", at(x, y));
            }
            assert_ne!(tone, page, "{tag}: its own tone");
            // The hairline is the column's last pixel; the page starts right after it.
            assert!(dist(at(side - 1.0, 500.0), line) <= 1, "{tag}: hairline {:?} vs {line:06x}", at(side - 1.0, 500.0));
            assert!(dist(at(side + 4.0, 20.0), page) <= 1 || tab == MainTab::Library, "{tag}: the page follows");
            // The chosen row (the current tab) is a neutral capsule with round ends, inset.
            let i = if tab == MainTab::Updates { 1 } else { 0 };
            let row = st.side_row(i);
            let mid = row.y + row.h * 0.5;
            assert!(dist(at(row.x + row.w - 10.0, mid), cap) <= 1, "{tag}: chosen capsule {:?} vs {cap:06x}", at(row.x + row.w - 10.0, mid));
            assert!(dist(at(row.x + 1.5, row.y + 1.5), tone) <= 1, "{tag}: round ends (the corner is the panel's tone)");
            assert!(dist(at(row.x + row.h * 0.5 + 1.0, row.y + 1.5), cap) <= 6, "{tag}: the capsule's top edge is straight");
            // Not an accent tint: the capsule has no more blue in it than grey.
            let c = at(row.x + row.w - 10.0, mid);
            assert!((c[2] as i32 - c[0] as i32).abs() <= (tone >> 16 & 0xFF) as i32 / 8 + 14, "{tag}: neutral, not tinted: {c:?}");
            // Every row's icon is the accent colour, the chosen one's too; names are the text colour.
            for j in 0..5 {
                let rr = st.side_row(j);
                let icon = (rr.x + 12.0, rr.y + 8.0, 28.0, 28.0);
                let mut accent_px = 0;
                for yy in 0..icon.3 as usize {
                    for xx in 0..icon.2 as usize {
                        let p = at(icon.0 + xx as f32, icon.1 + yy as f32);
                        if dist(p, pal.accent) < dist(p, pal.text) && dist(p, pal.accent) < 40 {
                            accent_px += 1;
                        }
                    }
                }
                assert!(accent_px >= 12, "{tag}: row {j}'s icon is accent ({accent_px} pixels)");
                // The words: the strongest pixel of the name is the text colour, not the accent.
                let (mut best, mut bd) = ([0u8; 3], i32::MAX);
                for yy in (rr.y as usize + 10)..(rr.y as usize + 34) {
                    for xx in (rr.x as usize + 44)..(rr.x as usize + 120) {
                        let p = at(xx as f32, yy as f32);
                        let d0 = dist(p, pal.text);
                        if d0 < bd {
                            bd = d0;
                            best = p;
                        }
                    }
                }
                assert!(bd < 40 && dist(best, pal.text) < dist(best, pal.accent), "{tag}: row {j}'s name is the text colour (closest {best:?})");
            }
        }
    }
}

#[test]
fn the_more_list_is_the_middle_column_in_the_pages_own_colour() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = window(MainTab::More, dark, 1280.0, 800.0, 21);
        st.fit_frame();
        assert!(st.more_two_col());
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        let w = st.window_w() as usize;
        let at = |x: f32, y: f32| [px[(y as usize * w + x as usize) * 4], px[(y as usize * w + x as usize) * 4 + 1], px[(y as usize * w + x as usize) * 4 + 2]];
        let pal = palette(&st);
        let page = crate::draw_ui::bg(&st);
        let side = st.side_frame();
        let tag = format!("dark={dark}");
        // The list's empty margin (left of its rows) is the page's colour, not the panel's tone.
        assert!(dist(at(side + 6.0, 300.0), page) <= 1, "{tag}: list margin {:?} vs page {page:06x}", at(side + 6.0, 300.0));
        // A hairline on its right, where the section begins, in the same line colour as the panel's.
        let right = side + manga_core::ui::MORE_PANE_W_DP * st.density;
        assert!(dist(at(right - 1.0, 300.0), side_hairline(pal, page)) <= 1, "{tag}: right hairline {:?}", at(right - 1.0, 300.0));
        // The chosen section's capsule is the same neutral capsule as the panel's (on this tone).
        let rows = st.more_list_rows();
        let sec = rows.iter().find(|r| r.item == manga_core::ui::MoreItem::Section(st.settings_pane)).unwrap();
        let rc = sec.rect;
        let p = at(side + rc.x + rc.w - 10.0 + st.density * 344.0, rc.y + rc.h * 0.5);
        assert!(dist(p, side_capsule(pal, page)) <= 1, "{tag}: capsule {p:?} vs {:06x}", side_capsule(pal, page));
    }
}

/// Coming back to the Library from the More page leaves the category chips on the page's margin
/// (the first chip starts where the title does).
#[test]
fn the_chips_start_on_the_margin_after_a_visit_to_the_more_page() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (db, mut st) = window(MainTab::Library, dark, 1280.0, 733.0, 21);
        let mut b = Batch::new();
        manga_platform::render::settle_frames(4, |_| {
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
        let chips = |b: &Batch| b.instances().iter().filter(|i| i.params[3] == manga_draw::batch::KIND_GLASS && (i.rect[3] - 36.0).abs() < 0.6).map(|i| i.rect[0]).fold(f32::MAX, f32::min);
        let first = chips(&b);
        st.switch_main_tab(MainTab::More, &db);
        st.fit_frame();
        manga_platform::render::settle_frames(30, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
        st.switch_main_tab(MainTab::Library, &db);
        st.fit_frame();
        manga_platform::render::settle_frames(30, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
        assert_eq!(chips(&b), first, "dark={dark}: the first chip is where it was (scroll {})", st.cat_scroll);
    }
}
