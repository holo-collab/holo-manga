//! The reader's own message (a site that isn't installed, a chapter that wouldn't load) is
//! shown whole, wrapped over as many lines as it needs.
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu reader_message`

use manga_core::model::{ChapterItem, Look, MangaItem};
use manga_core::ui::Screen;
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

#[test]
fn a_long_reader_message_wraps_instead_of_being_cut_off() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = crate::pages_screen_tests::base(true, look);
        let m = MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), ..Default::default() };
        let ch = ChapterItem { url: "/c".into(), name: "Chapter 1".into(), ..Default::default() };
        st.open_reader(m, vec![ch], 0);
        st.screen = Screen::Reader;
        if let Some(rd) = st.reader.as_mut() {
            rd.loading_pages = false;
            rd.hud_visible = false;
            rd.error = Some("Weeb Central isn't installed. Install it in Browse > Extensions to read this".into());
        }
        let mut batch = Batch::new();
        let mut px = Vec::new();
        for _ in 0..10 {
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            px = gl.capture((780, 1688));
            if !r.wants_redraw() {
                break;
            }
        }
        // Rows that hold red message pixels, grouped into lines.
        let red_row = |y: usize| (0..780usize).any(|x| {
            let p = &px[(y * 780 + x) * 4..][..4];
            p[0] > 200 && p[1] < 135 && p[2] < 135
        });
        let mut lines = 0;
        let mut inside = false;
        for y in 0..1688 {
            let on = red_row(y);
            if on && !inside {
                lines += 1;
            }
            inside = on;
        }
        assert!(lines >= 2, "{look:?}: the message is on {lines} line(s), cut off");
    }
}

#[test]
fn the_reader_message_is_in_the_looks_own_red_not_classics() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (look, classic_red) in [(Look::Modern, false), (Look::Classic, true)] {
        let (_db, mut st) = crate::pages_screen_tests::base(true, look);
        let m = MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), ..Default::default() };
        let ch = ChapterItem { url: "/c".into(), name: "Chapter 1".into(), ..Default::default() };
        st.open_reader(m, vec![ch], 0);
        st.screen = Screen::Reader;
        if let Some(rd) = st.reader.as_mut() {
            rd.loading_pages = false;
            rd.hud_visible = false;
            rd.error = Some("Weeb Central isn't installed. Install it in Browse > Extensions to read this".into());
        }
        let mut batch = Batch::new();
        let mut px = Vec::new();
        for _ in 0..10 {
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            px = gl.capture((780, 1688));
            if !r.wants_redraw() {
                break;
            }
        }
        // Classic's message is 0xFF4444 (255, 68, 68); count its solid pixels.
        let n = px.chunks(4).filter(|p| p[0] >= 250 && (60..=76).contains(&p[1]) && (60..=76).contains(&p[2])).count();
        assert_eq!(n > 20, classic_red, "{look:?}: {n} pixels of Classic's red");
    }
}
