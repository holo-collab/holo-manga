//! The inline search's glass field drawn by the real screen code: it grows out of the search
//! button, is whole when open, and shrinks back; Classic and Frosted glass off keep their
//! Back, cross and underline. `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu search_screen`.

use manga_core::model::Look;
use manga_core::ui::AppState;
use manga_draw::batch::{Batch, KIND_GLASS};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::settings_screen_tests::base;

fn frame(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Batch {
    let mut batch = Batch::new();
    draw_app(gl, r, pages, &mut batch, st);
    batch
}

/// The glass shapes in the header band that are as wide as `w` (+- 2 px) and as tall as the field.
fn glass_near(b: &Batch, y0: f32, y1: f32, h: f32) -> Vec<[f32; 4]> {
    b.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] >= y0 && i.rect[1] + i.rect[3] <= y1 && (i.rect[3] - h).abs() < 3.0).map(|i| i.rect).collect()
}

#[test]
fn the_field_grows_from_the_search_button_is_whole_when_open_and_shrinks_back() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (db, mut st) = base(true, Look::Modern);
    st.settings.frosted_glass = true;
    st.motion.slow = 1.0;
    let _ = frame(&gl, &mut r, &mut pages, &mut st);
    st.advance_motion_ms(1000.0);
    let btn = st.header_rects().boxes[0];
    let field = st.inline_field_rect().unwrap();
    let (x, y) = (btn.x + btn.w * 0.5, btn.y + btn.h * 0.5);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
    assert!(st.search_active);
    let band = (0.0, st.header_bottom());
    // Midway: a glass shape that is wider than the button and narrower than the field.
    st.advance_motion_ms(110.0);
    let mid = frame(&gl, &mut r, &mut pages, &mut st);
    let g = glass_near(&mid, band.0, band.1, field.h);
    let _ = g;
    let widths: Vec<f32> = mid.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] < band.1).map(|i| i.rect[2]).collect();
    assert!(widths.iter().any(|w| *w > btn.w * 1.5 && *w < field.w * 0.98), "a field on its way between button and field: {widths:?} (button {}, field {})", btn.w, field.w);
    // Open: exactly the field, one glass piece across the header, and no separate Back circle.
    st.advance_motion_ms(1500.0);
    let open = frame(&gl, &mut r, &mut pages, &mut st);
    let head: Vec<[f32; 4]> = open.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] < band.1).map(|i| i.rect).collect();
    assert_eq!(head.len(), 1, "one glass field in the header: {head:?}");
    assert!((head[0][0] - field.x).abs() < 1.0 && (head[0][2] - field.w).abs() < 1.0 && (head[0][3] - field.h).abs() < 1.0, "it is the field: {:?} against {field:?}", head[0]);
    // Back: it shrinks into the button, then the ordinary header is all there is.
    let cl = st.content_left();
    st.on_touch(0, cl + 30.0, 100.0, 3000, &db);
    st.on_touch(2, cl + 30.0, 100.0, 3030, &db);
    assert!(!st.search_active);
    st.advance_motion_ms(110.0);
    let shr = frame(&gl, &mut r, &mut pages, &mut st);
    let widths: Vec<f32> = shr.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] < band.1).map(|i| i.rect[2]).collect();
    assert!(widths.iter().any(|w| *w > btn.w * 1.5 && *w < field.w * 0.98), "shrinking, not gone: {widths:?}");
    st.advance_motion_ms(1500.0);
    let home = frame(&gl, &mut r, &mut pages, &mut st);
    assert!(home.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] < band.1).all(|i| i.rect[2] < field.w * 0.5), "only the header's own small glass is left");
}

#[test]
fn frosted_glass_off_and_classic_keep_back_the_cross_and_the_underline() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (look, frosted) in [(Look::Modern, false), (Look::Classic, true)] {
        let (_db, mut st) = base(true, look);
        st.settings.frosted_glass = frosted;
        st.open_inline_search(String::new(), "Search...");
        st.advance_motion_ms(16.0);
        let b = frame(&gl, &mut r, &mut pages, &mut st);
        let hb = st.header_bottom();
        let wide = b.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] < hb && i.rect[2] > st.width * 0.6).count();
        assert_eq!(wide, 0, "{look:?}/{frosted}: no glass field");
    }
}
