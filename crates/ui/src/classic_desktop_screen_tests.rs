//! Classic on a computer's window, drawn by the real screen code: the pages keep the layout they
//! had before the Modern desktop work (one centred column of cards, the cover grid, a title's
//! two panes), so a wide-window change made for Modern cannot reach them unseen.
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu classic_desktop`. With
//! `CLASSIC_DESK_SHOTS=/path/prefix` each page is saved as raw RGBA (`prefix-<name>.rgba`).

use manga_core::model::Look;
use manga_core::ui::{AppState, MainTab, Screen, SettingsSection};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::library_screen_tests::{paint_covers, reload, state};
use crate::pages_screen_tests as pg;
use crate::settings_screen_tests as se;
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
    if let Ok(prefix) = std::env::var("CLASSIC_DESK_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

/// Every pixel of the strip `x0..x1` (window pixels) between the header and the window's foot is
/// the page's plain colour: nothing of the page (no card, no column) reaches into it.
fn strip_is_plain(px: &[u8], w: usize, h: usize, top: usize, x0: usize, x1: usize) -> bool {
    let at = |x: usize, y: usize| [px[(y * w + x) * 4], px[(y * w + x) * 4 + 1], px[(y * w + x) * 4 + 2]];
    let plain = at(x1.saturating_sub(1), h - 6);
    (top..h - 6).step_by(3).all(|y| (x0..x1).step_by(3).all(|x| at(x, y) == plain))
}

#[test]
fn classic_pages_on_a_computer_window_keep_their_old_layout() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let look = Look::Classic;
    for (wname, w, h) in [("1280", 1280.0, 800.0), ("1920", 1920.0, 1080.0)] {
        // The list pages: one column of cards at most 720 dp wide, centred beside the side panel,
        // so the strips either side of it stay empty.
        let lists: Vec<(&str, AppState)> = vec![
            ("updates", {
                let (_d, s) = pg::updates_state(true, look);
                pg::paint(&gl, &mut r, &s);
                s
            }),
            ("history", {
                let (_d, s) = pg::history_state(true, look);
                pg::paint(&gl, &mut r, &s);
                s
            }),
            ("browse", pg::browse_state(true, look, false).1),
            ("more", se::more_state(true, look).1),
            ("settings", se::settings_state(true, look, None).1),
            ("appearance", se::settings_state(true, look, Some(SettingsSection::Appearance)).1),
        ];
        for (name, mut st) in lists {
            desk(&mut st, w, h);
            let px = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("{name}-{wname}"), &px);
            let (ww, hh) = (st.window_w() as usize, st.height as usize);
            let left = (st.frame_shift() - st.side_frame()).round() as usize;
            assert!(left > 0, "{name} at {wname}: the column is centred, not against the panel");
            assert!(st.width <= 720.0 * D + 0.5, "{name} at {wname}: the column is at most 720 dp wide ({})", st.width);
            let top = st.header_bottom() as usize + 12;
            let page_x = (st.side_frame() + 6.0 * D) as usize;
            assert!(strip_is_plain(&px, ww, hh, top, page_x, (st.frame_shift() - 6.0 * D) as usize), "{name} at {wname}: the strip left of the column is empty");
            let right = (st.frame_shift() + st.width + 6.0 * D) as usize;
            assert!(strip_is_plain(&px, ww, hh, top, right, ww - 4), "{name} at {wname}: the strip right of the column is empty");
        }
        // The Library, a title's page and the Browse results keep their pictures too.
        let (db, mut st) = state(21, true, look);
        paint_covers(&gl, &mut r, &st);
        reload(&mut st, &db, true);
        st.settings.look = look;
        desk(&mut st, w, h);
        save(&format!("library-{wname}"), &shot(&gl, &mut r, &mut pages, &mut st));
        let (_d, mut t) = title_state(true, look);
        paint(&gl, &mut r, &t);
        desk(&mut t, w, h);
        assert_eq!(t.title_cols().0, 1, "the chapter list stays one column");
        save(&format!("title-{wname}"), &shot(&gl, &mut r, &mut pages, &mut t));
        let (_d, mut s) = pg::browse_state(true, look, false);
        s.sources[0].supports_latest = true;
        let s0 = s.sources[0].clone();
        s.open_source_with_feed(s0, manga_core::ui::BrowseFeed::Popular);
        s.browse_items = pg::items(0, 30);
        s.browse_loading = false;
        pg::paint_items(&gl, &mut r, &s.browse_items.clone(), 0);
        desk(&mut s, w, h);
        save(&format!("source-{wname}"), &shot(&gl, &mut r, &mut pages, &mut s));
        let (_d, mut st) = se::more_state(true, look);
        st.screen = Screen::Main(MainTab::More);
        desk(&mut st, w, h);
        save(&format!("more-again-{wname}"), &shot(&gl, &mut r, &mut pages, &mut st));
    }
}
