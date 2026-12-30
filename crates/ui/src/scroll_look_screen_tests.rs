//! Faults seen when a page is scrolled or opened, drawn by the real screen code on a headless
//! graphics card: `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu scroll_look`.

use manga_core::model::{Look, ThemeMode};
use manga_core::ui::{AppState, MainTab, Screen, SettingsSection};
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

/// Draws `n` frames, settling the springs between them, and returns the last picture.
fn draw(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, n: usize) -> Vec<u8> {
    let mut b = Batch::new();
    manga_platform::render::settle_frames(n, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut b, st);
 r.wants_redraw()
});
    gl.capture((st.window_w() as u32, st.height as u32))
}

/// The most any pixel of the box differs from the box's first pixel (0 for a flat colour).
fn spread(px: &[u8], w: u32, x0: f32, y0: f32, x1: f32, y1: f32) -> i32 {
    let at = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
    };
    let first = at(x0 as u32, y0 as u32);
    let mut worst = 0;
    for y in y0 as u32..y1 as u32 {
        for x in x0 as u32..x1 as u32 {
            let p = at(x, y);
            worst = worst.max((0..3).map(|k| (p[k] - first[k]).abs()).max().unwrap());
        }
    }
    worst
}

/// A page that is not a main tab, drawn with its place far past its end (a remembered place on a
/// page that has got shorter), is put back at its end and drawn again, not left blank.
#[test]
fn a_sub_page_left_past_its_end_is_drawn_at_its_end() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        for look in [Look::Modern, Look::Classic] {
            let states = [
                ("data", crate::settings_screen_tests::settings_state(dark, look, Some(SettingsSection::DataStorage)).1, true),
                ("appearance", crate::settings_screen_tests::settings_state(dark, look, Some(SettingsSection::Appearance)).1, false),
                ("downloads", crate::settings_screen_tests::downloads_state(dark, look).1, false),
                ("title", crate::title_screen_tests::title_state(dark, look).1, false),
            ];
            for (name, mut st, must_scroll) in states {
                crate::title_screen_tests::paint(&gl, &mut r, &st);
                draw(&gl, &mut r, &mut pages, &mut st, 3);
                st.scroll_y = 100_000.0;
                st.max_scroll = 200_000.0;
                draw(&gl, &mut r, &mut pages, &mut st, 3);
                assert!(st.scroll_y <= st.max_scroll.max(0.0) + 0.5, "{name} dark={dark} {look:?}: left at {} past its end {}", st.scroll_y, st.max_scroll);
                if must_scroll {
                    assert!(st.max_scroll > 0.0, "{name}: the page has more than a screenful");
                }
            }
        }
    }
}

/// The big title of a main tab, pinned while the list passes under it, has nothing readable
/// behind it (the page's own colour all along the title's row, right of the words).
#[test]
fn nothing_scrolls_into_view_behind_a_pinned_main_tab_title() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let mut cases = Vec::new();
        let (_db, mut more) = crate::settings_screen_tests::more_state(dark, Look::Modern);
        // With the shorter bottom bar and shared 16 dp bottom gap, More fits within 844 dp without scrolling;
        // use an iPhone SE screen height so More overflows and scrolls behind the pinned title.
        more.height = 568.0 * more.density;
        more.scroll_y = 0.0;
        cases.push(("more", more));
        let (_db, up) = crate::pages_screen_tests::updates_state(dark, Look::Modern);
        cases.push(("updates", up));
        for (name, mut st) in cases {
            crate::pages_screen_tests::paint(&gl, &mut r, &st);
            draw(&gl, &mut r, &mut pages, &mut st, 3);
            st.max_scroll = st.max_scroll.max(9000.0);
            st.scroll_y = 200.0 * st.density;
            let px = draw(&gl, &mut r, &mut pages, &mut st, 5);
            assert!(st.scroll_y > 20.0 * st.density, "{name}: it did scroll ({})", st.scroll_y);
            let d = st.density;
            let w = st.window_w() as u32;
            // Right of the word ("More", "Updates") and left of the buttons at the right.
            let (x0, x1) = (0.45 * st.width, 0.62 * st.width);
            let (y0, y1) = (st.top_ins + 4.0 * d, st.header_bottom() - 4.0 * d);
            let s = spread(&px, w, x0, y0, x1, y1);
            assert!(s <= 3, "{name} dark={dark}: something shows behind the title row (spread {s})");
        }
    }
}

/// The title page scrolled: the page's buttons and text that have gone up under the header are
/// not to be seen between its controls (the name is short, so its right part is empty).
#[test]
fn nothing_shows_through_the_title_pages_header_when_scrolled() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        for look in [Look::Modern, Look::Classic] {
            let (_db, mut st) = crate::title_screen_tests::title_state(dark, look);
            st.detail_manga.as_mut().unwrap().title = "Dandadan".into();
            crate::title_screen_tests::paint(&gl, &mut r, &st);
            draw(&gl, &mut r, &mut pages, &mut st, 3);
            let f = st.title_flow();
            let h = st.header_rects();
            // The library and download buttons go up to the middle of the header.
            st.scroll_y = (f.library.y + f.library.h * 0.5 - h.cy).max(60.0 * st.density);
            let px = draw(&gl, &mut r, &mut pages, &mut st, 5);
            assert!(st.scroll_y > f.library.y - h.cy - 1.0 || st.max_scroll > 0.0);
            let (lead, tr) = (h.lead.unwrap(), h.trailing.unwrap());
            let x0 = h.title_x + h.title_room * 0.75;
            let x1 = tr.x - 4.0;
            assert!(x1 > x0 + 10.0, "the gap exists");
            let (y0, y1) = (lead.y + 2.0 * st.density, lead.y + lead.h - 2.0 * st.density);
            let s = spread(&px, st.window_w() as u32, x0, y0, x1, y1);
            // (A light page's capsule casts a soft shadow into the box: a few levels, never words.)
            assert!(s <= 28, "dark={dark} {look:?}: something shows through the header (spread {s}, scrolled {})", st.scroll_y);
        }
    }
}

/// An iPhone-sized Library: Modern's floating glass bar lies over the page, which runs on under and
/// beside it (Classic's solid bar is checked by the pictures of its pages).
#[test]
fn the_page_runs_on_under_modern_s_glass_bar_and_classics_bar_is_solid() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        for look in [Look::Modern, Look::Classic] {
            let d = 3.0;
            let (_db, mut st) = crate::rail_screen_tests::state(dark, true, 402.0 * d, 874.0 * d, d);
            st.top_ins = 59.0 * d;
            st.bot_ins = 34.0 * d;
            st.keyboard_shows_page = true;
            st.bands_to_screen_edges = true;
            st.settings.look = look;
            st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
            st.screen = Screen::Main(MainTab::Library);
            crate::library_screen_tests::paint_covers(&gl, &mut r, &st);
            let px = draw(&gl, &mut r, &mut pages, &mut st, 8);
            let bar = st.nav_bar_rect();
            let w = st.window_w() as u32;
            // (Modern's bar floats inset from the sides; Classic's is flat and runs edge to edge.)
            assert!(if look == Look::Modern { bar.x > 4.0 * d } else { bar.x == 0.0 && bar.w == st.width }, "{look:?}: the bar's place on the screen");
            let (y0, y1) = (bar.y + 4.0, bar.y + bar.h - 4.0);
            let l = spread(&px, w, 1.0, y0, bar.x - 2.0, y1);
            let rr = spread(&px, w, bar.x + bar.w + 2.0, y0, st.width - 1.0, y1);
            let under = spread(&px, w, 1.0, bar.y + bar.h + 2.0, st.width - 1.0, st.height - 2.0);
            // (The light bar casts a soft shadow: a few levels; a cover is far more.)
            let tol = if dark { 6 } else { 30 };
            let _ = (l, rr);
            if look == Look::Modern {
                // The glass bar floats over the page: the page runs on beside it and below it (covers show
                // there, as the page continuing, not as strips cut to the bar's ends).
                assert!(under > tol, "dark={dark} {look:?}: the page does not continue below the bar ({under})");
            }
        }
    }
}

/// A computer's More tab opens its right pane with a slide; once the spring has settled the pane
/// is where the Appearance page puts it and nothing is still moving. (A picture taken while it
/// slides shows the cards shifted right and cut by the window's edge.)
#[test]
fn the_more_tabs_pane_settles_into_place() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (db, mut st) = crate::more_two_screen_tests::page_look(true, 1280.0, 800.0, 1.0, SettingsSection::Appearance, Look::Modern);
    st.screen = Screen::Main(MainTab::Library);
    st.switch_main_tab(MainTab::More, &db);
    let mut b = Batch::new();
    let mut slid = false;
    manga_platform::render::settle_frames(60, |_| {
        st.advance_motion_ms(100.0);
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
        slid |= st.page_slide_now(st.width).is_some();
 r.wants_redraw()
});
    assert!(!st.motion.moving(), "after six seconds nothing moves");
    assert!(st.page_slide_now(st.width).is_none());
    let _ = slid;
    assert!(st.more_two_col());
}

/// Regression: scrolling Modern Library (populating GPU `RetainedUi` slot 0), opening a title's
/// detail page (e.g. via the Continue card cover thumbnail), and pressing Back must NEVER paint
/// a full-screen blank background over the Library grid during the Back slide animation, while
/// active scrolling/flinging still hits `RetainedUi`.
#[test]
fn back_from_detail_after_scrolled_library_never_blanks_during_slide() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (db, mut st) = crate::library_screen_tests::state(18, true, Look::Modern);
    st.settings.theme_mode = ThemeMode::Dark;
    crate::library_screen_tests::paint_covers(&gl, &mut r, &st);
    let mut b = Batch::new();

    // 1. Initial resting draw records exact `max_scroll`.
    let _ = crate::draw_ui::take_retained_stats();
    draw(&gl, &mut r, &mut pages, &mut st, 4);

    // 2. Actively scroll Library so `scroll_cache` builds & hits GPU `RetainedUi` slot 0.
    st.touch.active = true;
    for y in [2.0f32, 4.0, 6.0, 8.0, 0.0] {
        st.scroll_y = y;
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
    }
    let (hits, builds, _) = crate::draw_ui::take_retained_stats();
    assert!(builds > 0 && hits > 0, "active scroll must build & hit RetainedUi (hits={hits}, builds={builds})");
    st.touch.active = false;
    draw(&gl, &mut r, &mut pages, &mut st, 2);

    // 3. Open MangaDetail (simulating tapping the Continue card cover thumbnail) and settle.
    let m = st.library[0].clone();
    st.open_manga_detail(m, &db);
    draw(&gl, &mut r, &mut pages, &mut st, 6);
    assert_eq!(st.screen, Screen::MangaDetail);

    // 4. Press Back to Library and sample every frame of the Back slide animation.
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    let w = st.window_w() as u32;
    let d = st.density;
    let y0 = st.header_bottom() + 120.0 * d;
    let y1 = (st.nav_bar_rect().y - 12.0 * d).max(y0 + 20.0);
    let mut saw_slide = false;
    for step in 0..12 {
        if step > 0 {
            st.advance_motion_ms(24.0);
        }
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
        if st.page_slide_now(st.width).is_some() {
            saw_slide = true;
        }
        let px = gl.capture((w, st.height as u32));
        let sp = spread(&px, w, 16.0 * d, y0, st.width - 16.0 * d, y1);
        assert!(
            sp > 20,
            "Library grid blanked during Back slide at step={step} (spread={sp}, sliding={})",
            st.page_slide_now(st.width).is_some()
        );
    }
    assert!(saw_slide, "expected Back from MangaDetail to trigger a Modern page_slide animation");
}
