//! The desktop window drawn by the real screen code: a computer window of 1280 by 800 dp at 2x
//! (2560 by 1600, the size of the desktop boards) and a wide one of 1920 by 1080 dp.
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu desktop_screen`. With
//! `DESK_SHOTS=/path/prefix` each state is saved as raw RGBA (`prefix-<name>.rgba`, 2560 by
//! 1600 or 3840 by 2160) for a side-by-side look against its board.

use manga_core::model::{Look, ThemeMode};
use manga_core::ui::{AppState, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::library_screen_tests::{paint_covers, reload, state};
use crate::media_screen_tests::reader_state;
use crate::pages_screen_tests as pg;
use crate::setup_screen_tests::guide;
use manga_core::ui::SetupPage;
use crate::settings_screen_tests::base;
use crate::title_screen_tests::{paint, title_state};

const D: f32 = 2.0;

fn desk(st: &mut AppState, w_dp: f32, h_dp: f32) {
    st.desktop = true;
    st.height = h_dp * D;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.set_window_width(w_dp * D);
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    let size = (st.window_w() as u32, st.height as u32);
    for _ in 0..40 {
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
        if !r.wants_redraw() && !st.spinner_drawn {
            break;
        }
    }
    px
}

fn save(name: &str, px: &[u8]) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("DESK_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

#[test]
fn the_desktop_in_each_of_the_boards_states() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (wname, w, h) in [("1280", 1280.0, 800.0), ("1920", 1920.0, 1080.0)] {
        for (dark, look) in [(true, Look::Modern), (false, Look::Modern), (true, Look::Classic)] {
            let sfx = format!("{wname}-{}{}", if dark { "dark" } else { "light" }, if look == Look::Classic { "-classic" } else { "" });
            if wname == "1920" && (!dark || look == Look::Classic) {
                continue;
            }
            // Library.
            let (db, mut st) = state(21, dark, look);
            paint_covers(&gl, &mut r, &st);
            let m = db.get_manga_by_source_url(5, "/m/4").unwrap().unwrap();
            let c = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.name == "Chapter 106").unwrap();
            db.update_chapter_progress(c.id, m.id, 2, 20, false, 10, true).unwrap();
            for name in ["Reading", "Plan to read", "Finished", "On hold"] {
                db.add_category(name).unwrap();
            }
            reload(&mut st, &db, dark);
            st.settings.look = look;
            desk(&mut st, w, h);
            save(&format!("library-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut st));
            // Title page.
            let (_db, mut t) = title_state(dark, look);
            paint(&gl, &mut r, &t);
            desk(&mut t, w, h);
            save(&format!("title-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut t));
            // Settings.
            let (_db, mut s) = base(dark, look);
            s.screen = Screen::Settings;
            s.back_stack.push((Screen::Main(MainTab::More), 0.0));
            desk(&mut s, w, h);
            save(&format!("settings-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut s));
        }
    }
    // The pages that keep the whole window: the reader (always dark bars) and the first-start
    // guide, in a computer's window.
    for (wname, w, h) in [("1280", 1280.0, 800.0), ("1920", 1920.0, 1080.0)] {
        let mut st = reader_state(Look::Modern, false, true, &gl, &mut pages);
        desk(&mut st, w, h);
        assert_eq!((st.side_frame(), st.top_ins), (0.0, 0.0), "the reader has the whole window");
        save(&format!("reader-{wname}"), &shot(&gl, &mut r, &mut pages, &mut st));
        for (name, look, dark) in [("dark", Look::Modern, true), ("light", Look::Modern, false), ("classic", Look::Classic, true)] {
            let (_db, mut g) = guide(dark, look, SetupPage::Welcome);
            desk(&mut g, w, h);
            assert_eq!((g.side_frame(), g.top_ins), (0.0, 0.0), "the guide has the whole window");
            save(&format!("setup-{wname}-{name}"), &shot(&gl, &mut r, &mut pages, &mut g));
        }
    }
    let _ = ThemeMode::Dark;
}

/// What scrolls up under a computer's header is faded the mockup's way (blurred and mixed toward
/// the page colour, easing out by 118 dp), so no row's edge shows as a hard line there.
#[test]
fn a_scrolled_title_page_leaves_the_header_clear_across_a_wide_window() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let (db, mut st) = title_state(dark, Look::Modern);
        paint(&gl, &mut r, &st);
        desk(&mut st, 1920.0, 1080.0);
        // More chapters, so the page scrolls.
        let m = st.detail_manga.clone().unwrap();
        let chs: Vec<manga_core::model::ChapterItem> = (1..=60).rev().map(|n| manga_core::model::ChapterItem { url: format!("/x{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        st.open_manga_detail(m, &db);
        st.detail_loading = false;
        // (Not 640 or 600: after the labels' room grew, a line of words sat on the header's edge at 640, and with the 17 dp row names a line of words sat right on the header's edge there, and
        // the average step counts glyph edges as a hard cut; the fade itself is unchanged.)
        st.scroll_y = 650.0 * D;
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        let w = st.window_w() as usize;
        let at = |x: usize, y: usize| [px[(y * w + x) * 4], px[(y * w + x) * 4 + 1], px[(y * w + x) * 4 + 2]];
        let diff = |a: [u8; 3], b: [u8; 3]| (0..3).map(|i| (a[i] as i32 - b[i] as i32).abs()).max().unwrap();
        let page = at(w - 4, 4);
        let hb = st.header_bottom() as usize;
        let fx = st.frame_shift();
        // The header's own controls and title (in window pixels, with a margin) are not the page.
        let h = st.header_rects();
        let mut own: Vec<(f32, f32, f32, f32)> = vec![(h.title_x, h.cy - 26.0 * D, h.title_room, 52.0 * D)];
        own.extend(h.lead.iter().chain(h.trailing.iter()).chain(h.boxes[..h.n_boxes].iter()).map(|r| (r.x, r.y, r.w, r.h)));
        let free = |x: usize, y: usize| !own.iter().any(|(rx, ry, rw, rh)| (x as f32) >= fx + rx - 12.0 && (x as f32) <= fx + rx + rw + 12.0 && (y as f32) >= ry - 12.0 && (y as f32) <= ry + rh + 12.0);
        let (x0, x1) = ((st.side_frame() + st.frame_shift()) as usize / 2 + 200 * D as usize, w - 200 * D as usize);
        let mean_off = |y0: usize, y1: usize| -> f32 {
            let (mut sum, mut n) = (0.0f32, 0.0f32);
            for y in (y0..y1).step_by(3) {
                for x in (x0..x1).step_by(7) {
                    if free(x, y) {
                        sum += diff(at(x, y), page) as f32;
                        n += 1.0;
                    }
                }
            }
            sum / n.max(1.0)
        };
        let (top, low) = (mean_off(4, (36.0 * D) as usize), mean_off(hb, hb + 60));
        assert!(top < low, "dark={dark}: the fade is strongest at the top of the header (top {top}, lower {low})");
        // No hard cut down the header, across its bottom edge too: the page's own card edge
        // just below it jumps by about 100 where nothing fades it; here no two rows 3 px apart
        // differ by more than 60.
        let mut worst = 0;
        for x in (x0..x1).step_by(5) {
            for y in (4..hb + 3).step_by(3) {
                if free(x, y) && free(x, y + 3) {
                    worst = worst.max(diff(at(x, y), at(x, y + 3)));
                }
            }
        }
        assert!(worst <= 60, "dark={dark}: a hard edge across the header (a step of {worst})");
        // Beside the column the gutters are the page colour right down the header, in step with it.
        for y in (4..hb).step_by(5) {
            let left = (st.side_frame() + (fx - st.side_frame()) * 0.6) as usize;
            let xs: &[usize] = if fx - st.side_frame() > 12.0 { &[left, w - 8] } else { &[w - 8] };
            for &x in xs {
                assert!(diff(at(x, y), page) <= 3, "dark={dark}: a stray band in the gutter at ({x}, {y}): {:?}", at(x, y));
            }
        }
        // On average the step across the header's bottom edge is a small part of the page's own
        // contrast (the card against the page colour): a hard cut there is about a fifteenth of it,
        // the soft fade a hundredth. The step must stay under a fortieth.
        let contrast = (hb + 10..hb + 200).step_by(3).map(|y| diff(at(x0 + 300, y), page)).max().unwrap();
        let at_edge = |x: usize| !own[1..].iter().any(|(rx, _, rw, _)| (x as f32) >= fx + rx - 12.0 && (x as f32) <= fx + rx + rw + 12.0);
        let steps: Vec<f32> = (x0..x1).step_by(5).filter(|&x| at_edge(x)).map(|x| diff(at(x, hb - 3), at(x, hb + 3)) as f32).collect();
        let edge = steps.iter().sum::<f32>() / steps.len() as f32;
        assert!(edge * 40.0 < contrast as f32, "dark={dark}: a hard cut across the header's bottom edge (on average {edge} against the page's contrast {contrast})");
        // Below the header the rows are really there.
        let rows: Vec<[u8; 3]> = (hb + 10..hb + 200).step_by(5).map(|y| at(x0 + 300, y)).collect();
        assert!(rows.iter().any(|p| *p != at(w - 4, 4)), "the chapter card is drawn under the header");
    }
}

/// The tab and list pages in a computer's window: the phone's glass layouts in the 720 column
/// beside the side panel. `DESK_SHOTS=/path/prefix` saves each as `prefix-page-<name>.rgba`.
#[test]
fn the_list_pages_in_a_computers_window() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (wname, w, h) in [("1280", 1280.0, 800.0), ("1920", 1920.0, 1080.0)] {
        for dark in [true, false] {
            if wname == "1920" && !dark {
                continue;
            }
            let sfx = format!("{wname}-{}", if dark { "dark" } else { "light" });
            let (_db, mut st) = pg::updates_state(dark, Look::Modern);
            pg::paint(&gl, &mut r, &st);
            desk(&mut st, w, h);
            save(&format!("page-updates-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut st));
            let (_db, mut st) = pg::history_state(dark, Look::Modern);
            pg::paint(&gl, &mut r, &st);
            desk(&mut st, w, h);
            save(&format!("page-history-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut st));
            let (_db, mut st) = pg::browse_state(dark, Look::Modern, false);
            st.sources[0].supports_latest = true;
            let s0 = st.sources[0].clone();
            st.open_source_with_feed(s0, manga_core::ui::BrowseFeed::Popular);
            st.browse_items = pg::items(0, 30);
            st.browse_loading = false;
            pg::paint_items(&gl, &mut r, &st.browse_items.clone(), 0);
            desk(&mut st, w, h);
            save(&format!("page-source-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut st));
            let (_db, mut se) = pg::browse_state(dark, Look::Modern, false);
            se.screen = Screen::GlobalSearch;
            se.global_query = "frieren".into();
            let (g1, g2) = (pg::items(4, 8), pg::items(8, 3));
            pg::paint_items(&gl, &mut r, &g1, 4);
            pg::paint_items(&gl, &mut r, &g2, 8);
            se.global_results = vec![
                manga_core::ui::SearchGroup { source_id: 1, name: "MangaDex".into(), loading: false, items: g1, error: None },
                manga_core::ui::SearchGroup { source_id: 2, name: "Weeb Central".into(), loading: false, items: g2, error: None },
            ];
            desk(&mut se, w, h);
            save(&format!("page-search-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut se));
            let (_db, mut pv) = pg::browse_state(dark, Look::Modern, false);
            pv.screen = Screen::PrivateLibrary;
            pv.private_unlocked = true;
            pv.private_library = pg::items(16, 9);
            pv.categories = vec![manga_core::model::Category { id: 11, name: "Reading".into(), sort_order: 1 }, manga_core::model::Category { id: 12, name: "Finished".into(), sort_order: 2 }];
            for (i, m) in pv.private_library.iter_mut().enumerate() {
                m.category_id = if i % 3 == 0 { 12 } else { 11 };
            }
            pg::paint_items(&gl, &mut r, &pv.private_library.clone(), 16);
            desk(&mut pv, w, h);
            save(&format!("page-private-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut pv));
            let (_db, mut dl) = crate::settings_screen_tests::downloads_state(dark, Look::Modern);
            crate::settings_screen_tests::paint_jobs(&gl, &mut r, &dl);
            dl.back_stack.push((Screen::Main(MainTab::More), 0.0));
            desk(&mut dl, w, h);
            save(&format!("page-downloads-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut dl));
            for (name, ext) in [("browse", false), ("browse-ext", true)] {
                let (_db, mut st) = pg::browse_state(dark, Look::Modern, ext);
                desk(&mut st, w, h);
                save(&format!("page-{name}-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut st));
            }
        }
    }
}

/// A computer's window narrower than 900 dp: the phone's glass pages with its header and its
/// floating tab bar. `DESK_SHOTS=/path/prefix` saves each as `prefix-narrow-<name>.rgba`.
#[test]
fn the_pages_in_a_narrow_computer_window() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (w, h) = (800.0, 800.0);
    let (_db, mut st) = pg::updates_state(true, Look::Modern);
    pg::paint(&gl, &mut r, &st);
    desk(&mut st, w, h);
    assert!(st.glass_page() && st.floating_bar(), "the phone's page and bar");
    save("narrow-updates", &shot(&gl, &mut r, &mut pages, &mut st));
    let (_db, mut st) = pg::history_state(true, Look::Modern);
    pg::paint(&gl, &mut r, &st);
    desk(&mut st, w, h);
    save("narrow-history", &shot(&gl, &mut r, &mut pages, &mut st));
    let (_db, mut st) = pg::browse_state(true, Look::Modern, false);
    desk(&mut st, w, h);
    save("narrow-browse", &shot(&gl, &mut r, &mut pages, &mut st));
    let (db, mut st) = state(21, true, Look::Modern);
    paint_covers(&gl, &mut r, &st);
    reload(&mut st, &db, true);
    st.settings.look = Look::Modern;
    desk(&mut st, w, h);
    save("narrow-library", &shot(&gl, &mut r, &mut pages, &mut st));
}

/// The Settings repositories page in Modern, on a phone and in a computer's window, dark and
/// light. `DESK_SHOTS=/path/prefix` saves each as `prefix-repos-<name>.rgba`.
#[test]
fn the_repositories_page_in_modern() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let sfx = if dark { "dark" } else { "light" };
        for (name, wide) in [("phone", None), ("desk", Some(1280.0f32))] {
            let (db, mut st) = base(dark, Look::Modern);
            db.add_repo("https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.json", "Keiyoushi").unwrap();
            db.add_repo("https://repo.example.org/anime/index.min.json", "Anime list").unwrap();
            st.repos = db.list_repos().unwrap();
            st.screen = Screen::Extensions;
            st.back_stack.push((Screen::Settings, 0.0));
            if let Some(w) = wide {
                desk(&mut st, w, 800.0);
            } else {
                st.fit_frame();
            }
            save(&format!("repos-{name}-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut st));
        }
    }
}

#[test]
fn a_title_with_no_name_does_not_ask_for_another_frame() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for title in ["", "   "] {
        let (_db, mut st) = title_state(true, Look::Modern);
        st.detail_manga.as_mut().unwrap().title = title.into();
        desk(&mut st, 1280.0, 800.0);
        assert!(st.desk_title(), "the computer's title page");
        let mut batch = Batch::new();
        // Settle: the first frames may measure the name and ask for one more.
        manga_platform::render::settle_frames(5, |_| {
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
 r.wants_redraw()
});
        draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
        assert!(!st.spinner_drawn, "a nameless title ({title:?}) keeps redrawing with nothing changing");
    }
}

/// With something open over the page (a menu, the download sheet), the page behind it stays
/// where it was: outside the thing itself every pixel is the closed page under the scrim, and
/// the side panel is untouched. Frosted glass captures the page for the menu's blur; that
/// capture once took the page before it was moved beside the side panel, so the page showed
/// about a panel's width too far left under the menu.
#[test]
fn a_menu_over_the_title_page_leaves_the_page_and_the_side_panel_where_they_were() {
    use manga_core::ui::TitleMenu;
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (name, w_dp, look, frosted) in [
        ("wide Modern, glass", 1280.0, Look::Modern, true),
        ("wide Modern, no glass", 1280.0, Look::Modern, false),
        ("narrow Modern, glass", 700.0, Look::Modern, true),
        ("Classic", 1280.0, Look::Classic, true),
    ] {
        for menu in [TitleMenu::More, TitleMenu::Filter, TitleMenu::Download] {
            let (_db, mut st) = title_state(true, look);
            st.settings.frosted_glass = frosted;
            desk(&mut st, w_dp, 800.0);
            paint(&gl, &mut r, &st);
            let size = (st.window_w() as u32, st.height as u32);
            let closed = shot(&gl, &mut r, &mut pages, &mut st);
            st.open_title_menu(menu);
            // Let it come all the way (a sheet rises and its dim fades in over a moment).
            for _ in 0..120 {
                st.advance_motion_ms(16.0);
            }
            let open = shot(&gl, &mut r, &mut pages, &mut st);
            let shift = st.frame_shift();
            let side = st.side_frame();
            // What the thing covers, in the window's positions, with room for its shadow.
            let mut hole = Vec::new();
            if let Some(s) = st.dl_sheet() {
                hole.push(s.sheet);
            }
            if let Some(m) = st.title_menu_rect() {
                hole.push(m);
            }
            if menu == TitleMenu::Filter {
                // The button that opened it lights up.
                hole.push(st.title_flow().filter);
            }
            let pad = 130.0;
            let covered = |x: f32, y: f32| hole.iter().any(|h| x >= h.x + shift - pad && x < h.x + h.w + shift + pad && y >= h.y - pad && y < h.y + h.h + pad);
            // Only the plain bottom sheet dims the page behind it; the menus and the glass Download list float over it.
            let (sr, sa) = (0.0f32, if st.dl_sheet().is_some() && !st.pop_glass() { 0.5f32 } else { 0.0 });
            let (mut bad, mut seen) = (0, 0);
            for y in 0..size.1 {
                for x in 0..size.0 {
                    let i = ((y * size.0 + x) * 4) as usize;
                    if (x as f32) < side {
                        // The side panel: exactly as it was.
                        if closed[i..i + 3] != open[i..i + 3] {
                            bad += 1;
                        }
                        continue;
                    }
                    let (px, py) = (x as f32 - shift, y as f32);
                    if px < 0.0 || px >= st.width || covered(x as f32, y as f32) {
                        continue;
                    }
                    seen += 1;
                    for c in 0..3 {
                        let want = closed[i + c] as f32 * (1.0 - sa) + sr * 255.0 * sa;
                        if (open[i + c] as f32 - want).abs() > 4.0 {
                            bad += 1;
                            if bad < 4 {
                                eprintln!("{name} {menu:?}: pixel ({x}, {y}) page ({px}, {py}) was {:?} now {:?}", &closed[i..i + 3], &open[i..i + 3]);
                            }
                            break;
                        }
                    }
                }
            }
            assert!(seen > 1000, "{name} {menu:?}: nothing to compare");
            assert_eq!(bad, 0, "{name}, {menu:?}: {bad} pixels of the page or the side panel moved when the menu opened");
        }
    }
}

/// The light on a row in the middle of a Modern card is square; the first row's top corners
/// and the last row's bottom corners follow the card's. (It used to round every row.)
#[test]
fn a_lit_row_is_square_in_the_middle_of_a_card_and_round_at_its_ends() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (_db, mut st) = pg::base(true, Look::Modern);
    // The More tab is the two-column page now: its Library section is one card of many rows.
    st.screen = Screen::Main(MainTab::More);
    desk(&mut st, 1280.0, 800.0);
    st.fit_frame();
    st.screen = Screen::SettingsSub(manga_core::ui::SettingsSection::Library);
    st.fit_frame();
    let size = (st.window_w() as u32, st.height as u32);
    let plain = shot(&gl, &mut r, &mut pages, &mut st);
    // The page's rows, found by asking what is lit at each height.
    let x = st.side_frame() + (st.window_w() - st.side_frame()) * 0.5;
    let mut rows: Vec<manga_draw::Rect> = Vec::new();
    let mut y = 0.0;
    while y < st.height {
        if let Some(s) = st.hover_spot_at(x, y) {
            if s.rect.w > 200.0 && rows.last().is_none_or(|l| *l != s.rect) {
                rows.push(s.rect);
            }
        }
        y += 3.0;
    }
    let px = |img: &[u8], x: f32, y: f32| {
        let i = ((y as u32 * size.0 + x as u32) * 4) as usize;
        [img[i], img[i + 1], img[i + 2]]
    };
    let (mut middle, mut first) = (false, false);
    for (i, row) in rows.iter().enumerate() {
        let (top, bottom) = st.hover_wash_corners(*row);
        st.on_pointer_hover(row.x + row.w * 0.5, row.y + row.h * 0.5, 0);
        // The light eases in (and the last row's out): draw once to start it, let it come in.
        shot(&gl, &mut r, &mut pages, &mut st);
        st.advance_motion_ms(500.0);
        let lit = shot(&gl, &mut r, &mut pages, &mut st);
        let washed = |cx: f32, cy: f32| px(&lit, cx, cy) != px(&plain, cx, cy);
        let d = st.density;
        // The pixels one step in from each corner of the row.
        let (l, rt, t, b) = (row.x + 1.0 * d, row.x + row.w - 1.5 * d, row.y + 1.0 * d, row.y + row.h - 1.5 * d);
        assert!(washed(row.x + row.w * 0.5, row.y + row.h * 0.5), "row {i} {row:?}: not lit at all");
        for (cx, name) in [(l, "left"), (rt, "right")] {
            assert_eq!(washed(cx, t), !top, "row {i} {row:?}: the {name} top corner is {} but should be {}", if washed(cx, t) { "lit" } else { "bare" }, if top { "round" } else { "square" });
            assert_eq!(washed(cx, b), !bottom, "row {i} {row:?}: the {name} bottom corner is {} but should be {}", if washed(cx, b) { "lit" } else { "bare" }, if bottom { "round" } else { "square" });
        }
        middle |= !top && !bottom;
        first |= top && !bottom;
    }
    assert!(middle && first, "no middle row and no first row of a card were checked ({} rows)", rows.len());
}

/// On a wide Modern window the header block stays at the top (as on the phone) and the covers go
/// under it: the capsule's pixels do not change with what passes behind it, with Frosted glass on or off.
#[test]
fn covers_scrolled_under_the_pinned_header_do_not_show_through_the_capsule() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for frosted in [true, false] {
        let (db, mut st) = state(40, true, Look::Modern);
        paint_covers(&gl, &mut r, &st);
        reload(&mut st, &db, true);
        st.settings.frosted_glass = frosted;
        desk(&mut st, 1700.0, 900.0);
        let cap = st.header_rects().trailing.unwrap();
        let w = st.window_w() as usize;
        let fx = st.frame_shift();
        let region = |px: &[u8]| -> Vec<u8> {
            let (x0, y0) = (((fx + cap.x) as usize), cap.y as usize);
            let mut v = Vec::new();
            for y in (y0..y0 + cap.h as usize).step_by(2) {
                for x in (x0..x0 + cap.w as usize).step_by(2) {
                    v.extend_from_slice(&px[(y * w + x) * 4..(y * w + x) * 4 + 3]);
                }
            }
            v
        };
        st.scroll_y = 0.0;
        let rest = region(&shot(&gl, &mut r, &mut pages, &mut st));
        // Scrolled so the first covers sit behind the capsule.
        st.scroll_y = st.library_grid_top() - cap.y - cap.h * 0.5 + 40.0 * D;
        let under = region(&shot(&gl, &mut r, &mut pages, &mut st));
        let diff = rest.iter().zip(&under).filter(|(a, b)| a != b).count();
        let big = rest.iter().zip(&under).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        assert_eq!(diff, 0, "frosted={frosted}: the pinned header must hide the covers behind the capsule ({diff} of {}, largest step {big})", rest.len());
    }
}

/// The mean of one colour channel inside the capsule's middle.
fn inside_capsule(px: &[u8], w: usize, fx: f32, cap: manga_draw::Rect) -> [f32; 3] {
    let (x0, y0) = ((fx + cap.x + cap.w * 0.2) as usize, (cap.y + cap.h * 0.2) as usize);
    let (x1, y1) = ((fx + cap.x + cap.w * 0.8) as usize, (cap.y + cap.h * 0.8) as usize);
    let (mut sum, mut n) = ([0.0f32; 3], 0.0);
    for y in y0..y1 {
        for x in x0..x1 {
            for c in 0..3 {
                sum[c] += px[(y * w + x) * 4 + c] as f32;
            }
            n += 1.0;
        }
    }
    sum.map(|v| v / n)
}

/// The pinned header's wash is the page's own colour: a red cover and a blue one passing under the
/// capsule give the same pixels inside it, so the buttons stay clear of what scrolls behind them.
#[test]
fn a_red_cover_and_a_blue_cover_under_the_pinned_header_look_the_same_inside_the_capsule() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut means = Vec::new();
    for (red, green, blue) in [(230u8, 20u8, 20u8), (20, 20, 230)] {
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        r.load_fonts();
        let mut pages = PagePass::new(&gl);
        let (db, mut st) = state(40, true, Look::Modern);
        reload(&mut st, &db, true);
        let solid: Vec<u8> = (0..256 * 256).flat_map(|_| [red, green, blue, 255]).collect();
        for m in st.library.clone() {
            r.icon(&gl, &m.cover_key(), &solid, 256, 256);
        }
        desk(&mut st, 1700.0, 420.0);
        let cap = st.header_rects().trailing.unwrap();
        // Scrolled so a row of covers is behind the capsule.
        st.scroll_y = st.library_grid_top() - cap.y - cap.h * 0.5 + 60.0 * D;
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        means.push(inside_capsule(&px, st.window_w() as usize, st.frame_shift(), cap));
    }
    let (a, b) = (means[0], means[1]);
    for c in 0..3 {
        assert!((a[c] - b[c]).abs() < 3.0, "channel {c}: the cover shows through the pinned header: {a:?} against {b:?}");
    }
}

/// Picking covers in a wide window: the glass tray is drawn in the middle of the page, clear of
/// the side panel.
#[test]
fn picking_covers_in_a_wide_window_draws_the_tray_in_the_middle_of_the_page() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let (db, mut st) = state(40, dark, Look::Modern);
        paint_covers(&gl, &mut r, &st);
        reload(&mut st, &db, dark);
        desk(&mut st, 1700.0, 900.0);
        let w = st.window_w() as usize;
        let fx = st.frame_shift();
        let region = |px: &[u8], x0: f32, y0: f32, rw: f32, rh: f32| -> Vec<u8> {
            let mut v = Vec::new();
            for y in (y0 as usize..(y0 + rh) as usize).step_by(2) {
                for x in ((fx + x0) as usize..(fx + x0 + rw) as usize).step_by(2) {
                    v.extend_from_slice(&px[(y * w + x) * 4..(y * w + x) * 4 + 3]);
                }
            }
            v
        };
        let rest = shot(&gl, &mut r, &mut pages, &mut st);
        let id = st.visible_library_shared()[0].id;
        st.lib_selection = Some([id].into_iter().collect());
        assert!(st.library_tray_drawn() && !st.floating_bar());
        let picking = shot(&gl, &mut r, &mut pages, &mut st);
        let bar = st.full_bar_rect();
        let (a, b) = (region(&rest, bar.x, bar.y, bar.w, bar.h), region(&picking, bar.x, bar.y, bar.w, bar.h));
        let changed = a.iter().zip(&b).filter(|(p, q)| p != q).count();
        assert!(changed > a.len() / 10, "dark={dark}: the tray is drawn where its buttons are ({changed} of {})", a.len());
    }
}

/// With Frosted glass off the page's header is a plain band. The big title is page content: it
/// goes up with the page past the band, not gone at the first pixel of scroll.
#[test]
fn with_frosted_glass_off_the_big_title_goes_up_with_the_page() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        for frosted in [false, true] {
            let (db, mut st) = state(40, dark, Look::Modern);
            paint_covers(&gl, &mut r, &st);
            reload(&mut st, &db, dark);
            st.settings.frosted_glass = frosted;
            desk(&mut st, 1700.0, 900.0);
            let h = st.header_rects();
            let w = st.window_w() as usize;
            let fx = st.frame_shift();
            let page = |px: &[u8]| [px[4 * (w - 6)], px[4 * (w - 6) + 1], px[4 * (w - 6) + 2]];
            // How much of the title's row (the part past the first 8 dp of scroll) is not page colour.
            let ink = |px: &[u8], dy: f32| -> usize {
                let bg = page(px);
                let (x0, x1) = ((fx + h.title_x) as usize, (fx + h.title_x) as usize + 110 * D as usize);
                let (y0, y1) = (((h.cy + dy - 9.0 * D).max(2.0)) as usize, ((h.cy + dy + 9.0 * D).max(4.0)) as usize);
                let mut n = 0;
                for y in y0..y1 {
                    for x in x0..x1 {
                        let p = &px[(y * w + x) * 4..(y * w + x) * 4 + 3];
                        if (0..3).any(|i| (p[i] as i32 - bg[i] as i32).abs() > 60) {
                            n += 1;
                        }
                    }
                }
                n
            };
            st.scroll_y = 0.0;
            let rest = ink(&shot(&gl, &mut r, &mut pages, &mut st), 0.0);
            assert!(rest > 50, "dark={dark}: the title is drawn at rest ({rest})");
            st.scroll_y = 12.0 * D;
            let moved = ink(&shot(&gl, &mut r, &mut pages, &mut st), -12.0 * D);
            assert!(moved > 50, "dark={dark} frosted={frosted}: the title is still there 12 dp up ({moved} of {rest})");
        }
    }
}

/// One opened source, scrolled, drawn for real: the number of rows above and below the feed bar's
/// track in which something other than the page colour shows (a strip of a cover), with the first few
/// described. `None` where the look is meant to show the page blurred behind the bar instead.
#[allow(clippy::too_many_arguments)]
fn feed_bar_leaks(
    gl: &Gl,
    r: &mut Renderer,
    pages: &mut PagePass,
    look: Look,
    frosted: bool,
    scale: f32,
    (w_dp, h_dp): (f32, f32),
    desktop: bool,
    search: bool,
) -> Option<Vec<String>> {
    let (_db, mut st) = pg::browse_state(true, look, false);
    st.settings.frosted_glass = frosted;
    st.sources[0].supports_latest = true;
    let s0 = st.sources[0].clone();
    st.open_source_with_feed(s0, manga_core::ui::BrowseFeed::Popular);
    st.browse_items = pg::items(0, 60);
    st.browse_loading = false;
    pg::paint_items(gl, r, &st.browse_items.clone(), 0);
    st.desktop = desktop;
    st.density = scale;
    st.height = h_dp * scale;
    st.top_ins = if desktop { 0.0 } else { 28.0 * scale };
    st.bot_ins = 0.0;
    st.set_window_width(w_dp * scale);
    if search {
        st.search_active = true;
        st.browse_feed = manga_core::ui::BrowseFeed::Search;
        st.browse_query = "tales".into();
        for _ in 0..12 {
            st.advance_motion_ms(100.0);
        }
    }
    let _ = shot(gl, r, pages, &mut st);
    st.scroll_y = 400.0 * scale;
    let px = shot(gl, r, pages, &mut st);
    assert!(!search || st.search_whole(), "{look:?}: the search header did not open");
    if st.scroll_y <= 100.0 || st.browse_bar_backing().is_none() {
        // Modern with Frosted glass: the bar is meant to show the page blurred behind it.
        return if st.scroll_y > 100.0 { None } else { Some(vec!["the list did not scroll".into()]) };
    }
    let page = crate::draw_ui::bg(&st);
    let want = [(page >> 16) as i32, (page >> 8 & 0xFF) as i32, (page & 0xFF) as i32];
    let w = st.window_w() as usize;
    let (_, _, filter) = st.browse_bar_parts();
    let hb = st.header_bottom();
    let (track_top, track_bottom) = (filter.y, filter.y + filter.h);
    let grid_top = hb + st.browse_bar_h();
    // The middle of the page, clear of the header's Back button and buttons.
    let x0 = (st.frame_shift() + st.content_left() + st.content_width() * 0.42) as usize;
    let x1 = (st.frame_shift() + st.content_left() + st.content_width() * 0.58) as usize;
    let mut leaks = Vec::new();
    for (y0, y1, where_) in [(hb.floor(), track_top - 1.0, "above the track"), (track_bottom + 1.0, grid_top - 1.0, "below the track")] {
        for y in (y0.ceil() as usize)..(y1.floor() as usize) {
            for x in x0..x1 {
                let p = &px[(y * w + x) * 4..(y * w + x) * 4 + 3];
                if (0..3).any(|c| (p[c] as i32 - want[c]).abs() > 3) {
                    leaks.push(format!("{where_}: row {y} column {x} is {p:?}, page colour is {want:?}"));
                    break;
                }
            }
        }
    }
    Some(leaks)
}

/// An opened source on a computer's window, scrolled, at the screen scales real laptops use (the
/// Alienware runs at one and a half): above and below the feed bar's track only the page colour
/// shows, never a strip of a cover (Modern with Frosted glass shows the page blurred behind the bar instead).
#[test]
fn no_cover_shows_around_the_feed_bar_of_an_opened_source_at_any_screen_scale() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Classic, Look::Modern] {
        for frosted in [true, false] {
            for scale in [1.0f32, 1.25, 1.5, 2.0] {
                if let Some(leaks) = feed_bar_leaks(&gl, &mut r, &mut pages, look, frosted, scale, (1280.0, 800.0), true, false) {
                    assert!(leaks.is_empty(), "{look:?} frosted={frosted} scale={scale}: {} rows show something: {:?}", leaks.len(), &leaks[..leaks.len().min(3)]);
                }
            }
        }
    }
}

/// The same on a phone, at the screen scales phones use, with the search box closed and open (the
/// search header is a different one, and has its own bottom edge).
#[test]
fn no_cover_shows_around_the_feed_bar_of_an_opened_source_on_a_phone() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Classic, Look::Modern] {
        for frosted in [true, false] {
            for search in [false, true] {
                for (scale, size) in [(2.0f32, (360.0f32, 780.0f32)), (2.625, (412.0, 915.0)), (2.75, (390.0, 844.0)), (3.0, (393.0, 852.0))] {
                    if let Some(leaks) = feed_bar_leaks(&gl, &mut r, &mut pages, look, frosted, scale, size, false, search) {
                        assert!(leaks.is_empty(), "{look:?} frosted={frosted} search={search} scale={scale}: {} rows show something: {:?}", leaks.len(), &leaks[..leaks.len().min(3)]);
                    }
                }
            }
        }
    }
}
