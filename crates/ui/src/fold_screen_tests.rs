//! The Fold open (690 x 830 dp at 2.5x) drawn by the real screen code: every tab page and the
//! pages opened from it, dark and light. `FOLD_SHOTS=/path/prefix` saves each as raw RGBA
//! (`prefix-<name>.rgba`, 1725 x 2075) for a look. `VK_DRIVER_FILES=... cargo test -p manga-ui
//! --features wgpu fold_screen`.

use manga_core::db::MangaDb;
use manga_core::model::{Category, ChapterItem, Look, MangaItem, SourceInfo, ThemeMode};
use manga_core::ui::{AppState, MainTab, Screen, SettingsSection};
use manga_draw::batch::{Batch, KIND_GLASS};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const D: f32 = 2.5;
const W: u32 = 1725;
const H: u32 = 2075;

fn fold(dark: bool, look: Look, titles: usize, cats: usize) -> (MangaDb, AppState) {
    fold_at(dark, look, titles, cats, D, W as f32, H as f32)
}

/// The same at any density and size (the Xperia at the Fold's shape is 1.5625 and 1080 x 1296).
fn fold_at(dark: bool, look: Look, titles: usize, cats: usize, d: f32, w: f32, h: f32) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..titles {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("A long title number {i} that wraps"), in_library: true, unread_count: (i % 4) as i32, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (1..=8).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Chapter {c}"), chapter_number: c as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    let mut st = AppState::new(d);
    st.width = w;
    st.height = h;
    st.top_ins = 24.0 * d;
    st.bot_ins = 16.0 * d;
    st.clock_ms = 1_796_328_000_000;
    st.load_from_db(&db);
    if titles > 0 {
        // The first title was being read, so the Library shows its Continue card.
        let m = st.library[0].clone();
        let c = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.name == "Chapter 3").unwrap();
        db.update_chapter_progress(c.id, m.id, 4, 20, false, 10, true).unwrap();
        st.load_from_db(&db);
    }
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.sources = vec![SourceInfo { id: 5, name: "Source".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    st.categories = (1..=cats as i64).map(|i| Category { id: i, name: format!("Category {i}"), sort_order: i as i32 }).collect();
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    // The host tells the whole screen's width; the page beside the rail is laid out in what it leaves.
    st.set_window_width(w);
    st.fit_frame();
    (db, st)
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, name: &str) -> Batch {
    let mut batch = Batch::new();
    // Long enough for every slide and spring to have settled.
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
    if let Ok(prefix) = std::env::var("FOLD_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), gl.capture((W, H))).unwrap();
    }
    batch
}

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

#[test]
fn the_fold_pages_draw_and_no_glass_lies_over_the_rail_except_the_rail() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = fold(dark, Look::Modern, 12, 0);
        for tab in MainTab::ALL {
            st.switch_main_tab(tab, &db);
            let b = shot(&gl, &mut r, &mut pages, &mut st, &format!("{tag}-{tab:?}"));
            // Drawn beside the rail: the batch is in window positions.
            let left = st.side_frame();
            assert!(left > 0.0);
            // The rail's panel is the one glass piece that may lie in the strip at the left.
            let strays: Vec<[f32; 4]> = b.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[0] < left - 2.0 && i.rect[2] < left * 1.5 && i.rect[0] + i.rect[2] > left + 2.0).map(|i| i.rect).collect();
            assert!(strays.is_empty(), "{tag} {tab:?}: glass crosses the rail's edge: {strays:?}");
            let wide: Vec<[f32; 4]> = b.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] > 0.0 && i.rect[0] < left - 2.0 && i.rect[0] + i.rect[2] > left + 2.0).map(|i| i.rect).collect();
            assert!(wide.is_empty(), "{tag} {tab:?}: glass starts over the rail and runs into the page: {wide:?}");
        }
        st.switch_main_tab(MainTab::More, &db);
        st.push_screen(Screen::Settings);
        let _ = shot(&gl, &mut r, &mut pages, &mut st, &format!("{tag}-Settings"));
        st.push_screen(Screen::SettingsSub(SettingsSection::Appearance));
        let _ = shot(&gl, &mut r, &mut pages, &mut st, &format!("{tag}-SettingsAppearance"));
    }
}

/// Classic and Modern with Frosted glass off on the same shape, for a look (no assertions).
#[test]
fn the_fold_in_classic_and_flat_modern_draws() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (look, frosted, tag) in [(Look::Classic, true, "classic"), (Look::Modern, false, "flat")] {
        for cats in [0usize, 5] {
            let (db, mut st) = fold(true, look, 12, cats);
            st.settings.frosted_glass = frosted;
            st.settings.show_category_tabs = true;
            for tab in [MainTab::Library, MainTab::More] {
                st.switch_main_tab(tab, &db);
                let _ = shot(&gl, &mut r, &mut pages, &mut st, &format!("{tag}-c{cats}-{tab:?}"));
            }
        }
    }
}

/// Layout A (the phone's pages and floating bar on the open Fold) for a look: set by flipping
/// `unfolded_rail`, the one choice `UNFOLDED_RAIL` starts.
#[test]
fn the_fold_with_the_floating_bar_instead_of_the_rail_draws() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = fold(dark, Look::Modern, 12, 0);
        st.unfolded_rail = false;
        for tab in [MainTab::Library, MainTab::Updates, MainTab::More] {
            st.switch_main_tab(tab, &db);
            let b = shot(&gl, &mut r, &mut pages, &mut st, &format!("A-{tag}-{tab:?}"));
            assert_eq!(st.content_left(), 0.0);
            // (The light bar is the glass colour over the page, so the pale gaps between covers do not blur into stripes.)
            if dark {
                assert!(b.instances().iter().any(|i| i.params[3] == KIND_GLASS), "the floating bar is glass");
            }
        }
        st.push_screen(Screen::Settings);
        let _ = shot(&gl, &mut r, &mut pages, &mut st, &format!("A-{tag}-Settings"));
        st.back_stack.clear();
        st.screen = Screen::Main(MainTab::Library);
        let m = st.library[0].clone();
        st.open_manga_detail(m, &db);
        let _ = shot(&gl, &mut r, &mut pages, &mut st, &format!("A-{tag}-Title"));
    }
}

/// The same title page and Settings beside the rail (layout B), for a look.
#[test]
fn the_fold_title_page_with_the_rail_choice_draws() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = fold(dark, Look::Modern, 12, 0);
        let m = st.library[0].clone();
        st.open_manga_detail(m, &db);
        let _ = shot(&gl, &mut r, &mut pages, &mut st, &format!("B-{tag}-Title"));
    }
}

/// Opening a page, going Back and changing tab: the rail's glass panel is drawn at the same
/// place in every frame while the page beside it moves.
#[test]
fn the_rail_stays_still_while_the_page_beside_it_moves() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (db, mut st) = fold(true, Look::Modern, 12, 0);
    st.motion.slow = 1.0;
    st.switch_main_tab(MainTab::More, &db);
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        let mut b = Batch::new();
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
    let panel = st.rail_panel_rect();
    let panel_seen = |b: &Batch| b.instances().iter().any(|i| i.params[3] == KIND_GLASS && (i.rect[0] - panel.x).abs() < 0.5 && (i.rect[1] - panel.y).abs() < 0.5 && (i.rect[2] - panel.w).abs() < 0.5 && (i.rect[3] - panel.h).abs() < 0.5);
    let mut moving_frames = 0;
    for step in 0..3 {
        match step {
            0 => st.push_screen(Screen::Settings),
            1 => st.handle_back(&db),
            _ => st.switch_main_tab(MainTab::Browse, &db),
        }
        manga_platform::render::settle_frames(14, |_| {
            st.advance_motion_ms(16.0);
            let mut b = Batch::new();
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
            assert!(panel_seen(&b), "step {step}: the rail's panel is where it always is");
            if st.motion.moving() {
                moving_frames += 1;
            }
 r.wants_redraw()
});
    }
    assert!(moving_frames > 5, "the pages really were moving: {moving_frames}");
}

/// The phone's own shape (1080 x 1296 at 1.5625): the rail is 143.75 px wide, which is not a
/// whole pixel. Nothing may be darker than both the rail's strip and the page at that edge (a
/// hairline of the screen's clear colour showed there), and no divider is drawn.
#[test]
fn no_hairline_runs_down_the_rails_edge_on_the_phones_own_shape() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (dd, w, h) = (1.5625_f32, 1080u32, 1296u32);
    for (dark, tag) in [(false, "light"), (true, "dark")] {
        let (db, mut st) = fold_at(dark, Look::Modern, 12, 0, dd, w as f32, h as f32);
        st.switch_main_tab(MainTab::More, &db);
        let mut b = Batch::new();
        manga_platform::render::settle_frames(30, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
        let img = gl.capture((w, h));
        let px = |x: u32, y: u32| -> i32 { let i = ((y * w + x) * 4) as usize; img[i] as i32 + img[i + 1] as i32 + img[i + 2] as i32 };
        let edge = st.side_frame();
        assert!(edge.fract() > 0.1, "the test needs a rail edge inside a pixel: {edge}");
        let x = edge.floor() as u32;
        // Rows far from the panel and its shadow: the top strip under the status bar, and the foot.
        for y in [4, h - 4, h / 2 + 300] {
            let (a, here, c) = (px(x - 3, y), px(x, y), px(x + 3, y));
            assert!(here + 6 >= a.min(c), "{tag} y {y}: the edge pixel {here} is darker than both sides ({a} and {c})");
        }
    }
}

/// The rail's shadow is sized by its narrow side, like a small control's: in light, the strip
/// right beside the panel is a few steps darker than the page, not a heavy grey band.
#[test]
fn the_rails_shadow_in_light_is_faint_but_there() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [false, true] {
        let (db, mut st) = fold_at(dark, Look::Modern, 12, 0, D, W as f32, H as f32);
        st.switch_main_tab(MainTab::More, &db);
        let mut b = Batch::new();
        manga_platform::render::settle_frames(30, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
        let img = gl.capture((W, H));
        let lum = |x: u32, y: u32| -> f32 { let i = ((y * W + x) * 4) as usize; (img[i] as f32 + img[i + 1] as f32 + img[i + 2] as f32) / 3.0 };
        let p = st.rail_panel_rect();
        let (x, y) = ((p.x + p.w + 3.0 * D) as u32, (p.y + p.h * 0.5) as u32);
        let (near, page) = (lum(x, y), lum(x, 4));
        let step = if dark { page - near } else { page - near };
        if dark {
            assert!(step.abs() < 40.0, "dark: {near} against the page {page}");
        } else {
            assert!(step > 0.5, "light: a shadow is there: {near} against the page {page}");
            assert!(step <= 8.0, "light: the shadow is faint: {near} against the page {page}, {step} steps darker");
        }
    }
}

/// On a light page the rail is the same flat white glass as the bottom bar: nothing scrolls under
/// it, so it has nothing to bend, and it must not come out grey or shaded like a tube.
#[test]
fn the_rail_on_a_light_page_is_flat_white_glass() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for tab in [MainTab::Library, MainTab::More] {
        let (db, mut st) = fold_at(false, Look::Modern, 12, 0, D, W as f32, H as f32);
        st.switch_main_tab(tab, &db);
        let mut b = Batch::new();
        manga_platform::render::settle_frames(30, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
        let img = gl.capture((W, H));
        let lum = |x: f32, y: f32| -> f32 { let i = ((y as u32 * W + x as u32) * 4) as usize; (img[i] as f32 + img[i + 1] as f32 + img[i + 2] as f32) / 3.0 };
        let p = st.rail_panel_rect();
        // Between two tabs that are not chosen (History and Browse), clear of the icons.
        let (a, c) = (st.rail_tab_rect(2), st.rail_tab_rect(3));
        let y = (a.y + a.h + c.y) * 0.5;
        let across: Vec<f32> = [0.2, 0.35, 0.5, 0.65, 0.8].iter().map(|f| lum(p.x + p.w * f, y)).collect();
        assert!(across.iter().all(|v| *v >= 240.0), "{tab:?}: the rail is white glass: {across:?}");
        let (lo, hi) = (across.iter().cloned().fold(f32::MAX, f32::min), across.iter().cloned().fold(f32::MIN, f32::max));
        assert!(hi - lo <= 4.0, "{tab:?}: and flat from side to side: {across:?}");
    }
}

/// Above and below the rail's short panel the strip is the page's own colour: no leftover
/// strip, tint or line (a little way off the panel, where its shadow has gone).
#[test]
fn above_and_below_the_rails_panel_is_only_the_page() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [false, true] {
        let (db, mut st) = fold_at(dark, Look::Modern, 12, 0, D, W as f32, H as f32);
        st.switch_main_tab(MainTab::More, &db);
        let mut b = Batch::new();
        manga_platform::render::settle_frames(30, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
        let img = gl.capture((W, H));
        let px = |x: u32, y: u32| -> [u8; 3] { let i = ((y * W + x) * 4) as usize; [img[i], img[i + 1], img[i + 2]] };
        let p = st.rail_panel_rect();
        let page = px(2, 4);
        assert!(p.y > 150.0 * D, "the panel is short: starts at {}", p.y);
        let mut ys = vec![];
        let mut y = (st.top_ins + 6.0) as u32;
        while (y as f32) < p.y - 40.0 * D {
            ys.push(y);
            y += 40;
        }
        let mut y = (p.y + p.h + 40.0 * D) as u32;
        while y < H - 4 {
            ys.push(y);
            y += 40;
        }
        for y in ys {
            for x in [2, (p.x + p.w * 0.5) as u32, (st.side_frame() - 3.0) as u32] {
                assert_eq!(px(x, y), page, "dark {dark}: ({x}, {y}) is not the page colour");
            }
        }
    }
}

/// The title page in two panes at the Fold's shape: the strip between the panes stays the page's
/// own colour in every row (nothing from one pane runs into the other), the chapter card is drawn
/// in the right pane and the cover placeholder in the left. `FOLD_SHOTS` saves the pictures.
#[test]
fn the_fold_title_page_draws_in_two_panes_with_nothing_across_the_gap() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = fold(dark, Look::Modern, 12, 0);
        let m = st.library[0].clone();
        st.open_manga_detail(m, &db);
        if let Some(m) = st.detail_manga.as_mut() {
            m.description = "A quiet town hides a long story. ".repeat(12);
            m.genre = "Action, Drama, Fantasy, Romance, Slice of Life, Mystery".into();
            m.author = "An Author".into();
        }
        st.detail_loading = false;
        st.toast_msg.clear();
        let _ = shot(&gl, &mut r, &mut pages, &mut st, &format!("w1-{tag}-title"));
        let img = gl.capture((W, H));
        let px = |x: u32, y: u32| -> [u8; 3] { let i = ((y * W + x) * 4) as usize; [img[i], img[i + 1], img[i + 2]] };
        let f = st.title_flow();
        let shift = st.frame_shift();
        let gap_x = (shift + f.card.x - 8.0 * D) as u32;
        let page = px(gap_x, H - 6);
        // (The floating bar's soft shadow reaches a little above it: stop short of that.)
        let limit = if st.floating_bar() { ((st.nav_bar_rect().y - 30.0 * D) as u32).min(H - 40) } else { H - 40 };
        for y in ((st.header_bottom() as u32 + 4)..limit).step_by(7) {
            // (The faint shadow of the glass buttons beside the gap may lift or lower a channel by a few steps.)
            let (a, b) = (px(gap_x, y), page);
            assert!((0..3).all(|c| a[c].abs_diff(b[c]) <= 6), "{tag}: the gap between the panes is the page at y {y}: {a:?} against {b:?}");
        }
        // The chapter card is a different colour from the page, in the right pane.
        let card = px((shift + f.card.x + 6.0 * D) as u32, (f.card.y + f.row_h * 0.5) as u32);
        assert_ne!(card, page, "{tag}: the card is drawn");
        // The two panes both have content: the cover's place is not the page colour.
        let cover = px((shift + f.cover.x + f.cover.w * 0.5) as u32, (f.cover.y + f.cover.h * 0.5) as u32);
        assert_ne!(cover, page, "{tag}: the cover's place is drawn");
    }
}

/// Two extremes at the Fold's shape, for a look and for no stray drawing: a very long name and
/// a thousand chapters.
#[test]
fn the_fold_title_page_extremes_draw() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (db, mut st) = fold(false, Look::Modern, 12, 0);
    let m = st.library[0].clone();
    st.open_manga_detail(m, &db);
    if let Some(m) = st.detail_manga.as_mut() {
        m.title = "A very long title that keeps on going for many many words so that it needs a lot of lines to fit in the left pane of the page".into();
        m.description = String::new();
        m.genre = String::new();
    }
    let _ = shot(&gl, &mut r, &mut pages, &mut st, "w1-light-title-longname");
    st.detail_chapters = (1..=1000).rev().map(|n| ChapterItem { id: n, url: format!("/x/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    st.scroll_y = 20_000.0;
    let _ = shot(&gl, &mut r, &mut pages, &mut st, "w1-light-title-thousand");
    assert!(st.scroll_y > 1000.0 && st.scroll_y <= st.max_scroll, "the right pane scrolled to {} of {}", st.scroll_y, st.max_scroll);
}
