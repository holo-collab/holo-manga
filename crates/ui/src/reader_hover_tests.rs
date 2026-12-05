//! The reader's Back button lights under the mouse, like every other button, in both looks.

use manga_core::model::Look;
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::media_screen_tests::reader_state;

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut manga_core::ui::AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..40 {
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture((st.window_w() as u32, st.height as u32));
        if !r.wants_redraw() && !st.spinner_drawn {
            break;
        }
    }
    px
}

#[test]
fn the_readers_back_button_lights_under_the_mouse() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        let mut st = reader_state(look, false, true, &gl, &mut pages);
        st.desktop = true;
        st.reader.as_mut().unwrap().hud_visible = true;
        let size = (st.window_w() as u32, st.height as u32);
        let plain = shot(&gl, &mut r, &mut pages, &mut st);
        let back = st.reader_back_button();
        st.on_pointer_hover(back.x + back.w * 0.5, back.y + back.h * 0.5, 0);
        shot(&gl, &mut r, &mut pages, &mut st);
        st.advance_motion_ms(500.0);
        let lit = shot(&gl, &mut r, &mut pages, &mut st);
        // A pixel in the button, off its icon: it changes when the light is on.
        let (x, y) = ((back.x + back.w * 0.5 + back.w * 0.3) as u32, (back.y + back.h * 0.5 + back.h * 0.3) as u32);
        let at = |img: &[u8]| {
            let i = ((y * size.0 + x) * 4) as usize;
            [img[i], img[i + 1], img[i + 2]]
        };
        assert_ne!(at(&plain), at(&lit), "{look:?}: the reader's Back button has no light");
    }
}

#[test]
fn the_list_a_tag_opens_is_drawn_in_modern_on_a_computer() {
    use crate::title_screen_tests::{paint, title_state};
    use manga_draw::Rect;
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (_db, mut st) = title_state(true, Look::Modern);
    st.desktop = true;
    st.height = 800.0 * 2.0;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.set_window_width(1280.0 * 2.0);
    paint(&gl, &mut r, &st);
    let closed = shot(&gl, &mut r, &mut pages, &mut st);
    let d = st.density;
    st.open_title_search("Action".into(), false, Rect::new(500.0 * d, 200.0 * d, 90.0 * d, 30.0 * d));
    shot(&gl, &mut r, &mut pages, &mut st);
    st.advance_motion_ms(600.0);
    let open = shot(&gl, &mut r, &mut pages, &mut st);
    let b = st.title_menu_rect().expect("the list has a place");
    let size = (st.window_w() as u32, st.height as u32);
    let shift = st.frame_shift();
    let mut changed = 0;
    for y in (b.y as u32)..((b.y + b.h) as u32).min(size.1) {
        for x in ((b.x + shift) as u32)..((b.x + b.w + shift) as u32).min(size.0) {
            let i = ((y * size.0 + x) * 4) as usize;
            if closed[i..i + 3] != open[i..i + 3] {
                changed += 1;
            }
        }
    }
    assert!(changed as f32 > b.w * b.h * 0.3, "the tag's list is not on the screen: {changed} of {} pixels changed", b.w * b.h);
}
