//! A question over a computer's window dims all of it: the side panel, the page and the strip
//! right of the page that a wide window leaves. Drawn by the real screen code at 3840 by 2160.

use manga_core::model::{Category, Look, ThemeMode};

use manga_core::ui::{AppState, HistoryDialog, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const W: u32 = 3840;
const H: u32 = 2160;

fn wide(look: Look) -> AppState {
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.width = W as f32;
    st.height = H as f32;
    st.set_window_width(W as f32);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.theme_mode = ThemeMode::Light;
    st.categories = vec![Category { id: 11, name: "Favourites".into(), sort_order: 0 }];
    st.screen = Screen::Main(MainTab::More);
    st.push_screen(Screen::Categories);
    st.cmds.clear();
    st
}

fn frame(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for i in 0..40 {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture((W, H));
        if i >= 8 && !r.wants_redraw() {
            break;
        }
    }
    px
}

fn luma(px: &[u8], x: usize, y: usize) -> u32 {
    let i = (y * W as usize + x) * 4;
    px[i] as u32 + px[i + 1] as u32 + px[i + 2] as u32
}

#[test]
fn a_question_dims_the_whole_window_including_the_side_panel_and_the_strip_right_of_the_page() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    // Classic is dark only and its page is black, so there is nothing to measure there.
    for look in [Look::Modern] {
        let mut st = wide(look);
        let plain = frame(&gl, &mut r, &mut pages, &mut st);
        st.history_dialog = Some(HistoryDialog { count: 0, title: "Delete \"Favourites\"?".into(), text: String::new(), go: "Delete".into(), ext_pkg: None, library_id: None, category_id: Some(11), confirm: None });
        let asked = frame(&gl, &mut r, &mut pages, &mut st);
        // Clear of the box (it stands in the middle): the side panel's foot, the page's empty
        // part, and the strip at the right edge.
        for (x, y) in [(60usize, 1900usize), (1500, 1900), (3700, 1000), (3830, 20), (3700, 2100)] {
            let (a, b) = (luma(&plain, x, y), luma(&asked, x, y));
            assert!(b * 10 < a * 8, "{look:?}: ({x}, {y}) is dimmed ({a} -> {b})");
        }
    }
}
