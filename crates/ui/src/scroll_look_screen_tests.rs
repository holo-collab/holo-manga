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
    for _ in 0..n {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut b, st);
    }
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


/// slides shows the cards shifted right and cut by the window's edge.)
#[test]
fn the_more_tabs_pane_settles_into_place() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (db, mut st) = crate::more_two_screen_tests::page_look(true, 1280.0, 800.0, 1.0, SettingsSection::Appearance, Look::Modern);
    st.screen = Screen::Main(MainTab::Library);
    st.switch_main_tab(MainTab::More, &db);
    let mut b = Batch::new();
    let mut slid = false;
    for _ in 0..60 {
        st.advance_motion_ms(100.0);
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
        slid |= st.page_slide_now(st.width).is_some();
    }
    assert!(!st.motion.moving(), "after six seconds nothing moves");
    assert!(st.page_slide_now(st.width).is_none());
    let _ = slid;
    assert!(st.more_two_col());
}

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
