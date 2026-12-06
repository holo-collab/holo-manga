//! Modern with Frosted glass off has the same shapes and places as with it on, made of plain
//! colour: pop-ups, sheets, chips and buttons, the text box. Each test draws the real screen
//! both ways and compares. `FROSTLESS_SHOTS=/path/prefix` saves pictures as raw RGBA.

use manga_core::model::Look;
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::kitb_screen_tests::{px_at, W};

pub(crate) fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

/// Draws until nothing moves; returns the picture and its size.
pub(crate) fn shoot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<u8>, (u32, u32)) {
    let mut batch = Batch::new();
    let size = (st.window_w() as u32, st.height as u32);
    let mut px = Vec::new();
    for _ in 0..40 {
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
        if !r.wants_redraw() {
            break;
        }
    }
    (px, size)
}

pub(crate) fn settle(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<u8>, (u32, u32)) {
    shoot(gl, r, pages, st);
    for _ in 0..12 {
        st.advance_motion_ms(100.0);
    }
    shoot(gl, r, pages, st)
}

pub(crate) fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("FROSTLESS_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

pub(crate) fn at(px: &[u8], size: (u32, u32), x: f32, y: f32) -> [u8; 3] {
    let (x, y) = ((x as usize).min(size.0 as usize - 1), (y as usize).min(size.1 as usize - 1));
    let i = (y * size.0 as usize + x) * 4;
    [px[i], px[i + 1], px[i + 2]]
}

fn lum(c: [u8; 3]) -> i32 {
    c.iter().map(|v| *v as i32).sum::<i32>() / 3
}

fn lib(dark: bool, frosted: bool, desktop: bool) -> (manga_core::db::MangaDb, AppState) {
    let (db, mut st) = crate::library_screen_tests::state(12, dark, Look::Modern);
    st.settings.frosted_glass = frosted;
    if desktop {
        st.desktop = true;
        st.height = 800.0 * st.density;
        st.top_ins = 0.0;
        st.bot_ins = 0.0;
        st.set_window_width(1280.0 * st.density);
    }
    (db, st)
}

#[test]
fn the_library_sheet_on_a_phone_has_the_same_header_and_places_with_frosted_glass_off() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let mut panels = Vec::new();
        for frosted in [true, false] {
            let (_db, mut st) = lib(dark, frosted, false);
            crate::library_screen_tests::paint_covers(&gl, &mut r, &st);
            let before = shoot(&gl, &mut r, &mut pages, &mut st).0;
            st.lib_sheet_open = true;
            let (px, _) = settle(&gl, &mut r, &mut pages, &mut st);
            save(&format!("libsheet-phone-{}-{}", if dark { "dark" } else { "light" }, if frosted { "on" } else { "off" }), &px);
            let p = st.lib_panel().expect("a panel in Modern, frosted or not");
            let bar = p.bar.expect("the kit's header on a phone");
            let d = st.density;
            assert_eq!(p.panel.x, 8.0 * d);
            assert_eq!((bar.close.w, bar.close.h), (44.0 * d, 44.0 * d), "the round X");
            assert_eq!(p.tabs.n, 3, "the three-part control");
            // The X sits on a disc lighter than the sheet; the page above the sheet is not dimmed.
            let sheet = lum(px_at(&px, p.panel.x + 40.0 * d, p.panel.y + p.panel.h * 0.5));
            let disc = lum(px_at(&px, bar.close.x + bar.close.w * 0.5, bar.close.y + bar.close.h * 0.2));
            assert!((disc - sheet).abs() >= 6, "dark={dark} frosted={frosted}: the X sits on its own disc: {disc} against {sheet}");
            let (cx, cy) = (W as f32 * 0.5, 40.0 * d);
            assert_eq!(px_at(&px, cx, cy), px_at(&before, cx, cy), "no dim over the page");
            panels.push((p.panel, bar.close, p.tabs.track, p.rows.clone()));
        }
        assert_eq!(panels[0].0, panels[1].0, "the same panel");
        assert_eq!(panels[0].1, panels[1].1, "the same X");
        assert_eq!(panels[0].2, panels[1].2, "the same tabs");
        assert_eq!(panels[0].3, panels[1].3, "the same lines");
    }
}

#[test]
fn the_library_sheet_on_a_computer_hangs_under_the_filter_button_frosted_or_not() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let mut panels = Vec::new();
        for frosted in [true, false] {
            let (_db, mut st) = lib(dark, frosted, true);
            crate::library_screen_tests::paint_covers(&gl, &mut r, &st);
            let (before, size) = shoot(&gl, &mut r, &mut pages, &mut st);
            st.lib_sheet_open = true;
            let (px, _) = settle(&gl, &mut r, &mut pages, &mut st);
            save(&format!("libsheet-desk-{}-{}", if dark { "dark" } else { "light" }, if frosted { "on" } else { "off" }), &px);
            let p = st.lib_panel().expect("a panel");
            assert!(p.bar.is_none(), "no phone header on a computer");
            let a = st.lib_anchor();
            let d = st.density;
            assert!(p.panel.y >= a.y + a.h, "under the button");
            assert!(p.panel.y - (a.y + a.h) < 16.0 * d, "close to it");
            assert!((p.panel.x + p.panel.w - (a.x + a.w)).abs() < 1.0, "right edge in line with the button");
            assert!(p.panel.w < 400.0 * d, "a panel, not a sheet");
            // Opaque inside, no dim outside.
            // The page is drawn beside the sidebar: its places are shifted by the sidebar's width.
            let sx = st.side_frame();
            let inside = at(&px, size, sx + p.panel.x + p.panel.w * 0.5, p.panel.y + p.panel.h - 6.0 * d);
            let pg_inside = at(&before, size, sx + p.panel.x + p.panel.w * 0.5, p.panel.y + p.panel.h - 6.0 * d);
            assert_ne!(inside, pg_inside, "the panel is drawn there");
            let corner = (size.0 as f32 - 30.0 * d, size.1 as f32 - 30.0 * d);
            assert_eq!(at(&px, size, corner.0, corner.1), at(&before, size, corner.0, corner.1), "no dim over the page");
            panels.push(Rect::new(p.panel.x, p.panel.y, p.panel.w, p.panel.h));
        }
        assert_eq!(panels[0], panels[1], "the same place with Frosted glass off");
    }
}
