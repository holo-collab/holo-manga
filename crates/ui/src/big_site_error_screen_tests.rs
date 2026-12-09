//! The failed site page in big-screen mode, drawn: one headline, one reason line, one lit
//! Try again button, in both looks at three window shapes, and the options list and the
//! technical details over it. `BIG_SHOTS=/dir` saves each picture as raw RGBA.

use manga_core::db::MangaDb;
use manga_core::model::Look;
use manga_core::ui::big_parts::*;
use manga_core::ui::big_samples::{big_sample, big_setup, BigKind};
use manga_core::ui::{AppState, Dir, PadButton};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::big_parts_draw::{BigLogItem, BIG_LOG};
use crate::draw_ui::draw_app;

const SIZES: [(f32, f32); 3] = [(1280.0, 720.0), (1920.0, 1080.0), (1280.0, 800.0)];

fn frame(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, name: &str) -> Vec<BigLogItem> {
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(8, |_| {
        BIG_LOG.with(|l| l.borrow_mut().clear());
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
    if let Ok(dir) = std::env::var("BIG_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/{name}.rgba"), gl.capture((st.window_w() as u32, st.height as u32))).unwrap();
    }
    BIG_LOG.with(|l| l.borrow().clone())
}

fn build(w: f32, h: f32, look: Look, empty: bool) -> (MangaDb, AppState) {
    let (db, mut st) = big_sample(BigKind::SiteFailed, big_setup(w, h)).unwrap();
    st.settings.look = look;
    if empty {
        st.browse_error = Some(manga_core::ui::EMPTY_ANSWER.into());
    }
    if let Some(s) = st.active_source.as_mut() {
        s.base_url = "https://site.example".into();
    }
    st.big_focus_target();
    (db, st)
}

#[test]
fn the_failed_site_page_draws_one_headline_one_reason_and_a_lit_try_again() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (w, h) in SIZES {
        for look in [Look::Classic, Look::Modern] {
            for (empty, label) in [(false, "failed"), (true, "empty")] {
                let (db, mut st) = build(w, h, look, empty);
                let name = format!("site_{label}_{}x{}_{look:?}", w as u32, h as u32);
                let log = frame(&gl, &mut r, &mut pages, &mut st, &name);
                let lines = log.iter().filter(|i| matches!(i, BigLogItem::Text { role: BsText::StateLine, .. })).count();
                let subs = log.iter().filter(|i| matches!(i, BigLogItem::Text { role: BsText::RowSub, .. })).count();
                assert_eq!((lines, subs), (1, 1), "{name}: one headline and one reason line");
                let frames = log.iter().filter(|i| matches!(i, BigLogItem::Part { name: "focus_frame", .. })).count();
                assert_eq!(frames, 1, "{name}: Try again is lit");
                if label == "failed" {
                    st.big_press(PadButton::Y, 1_000, &db);
                    st.big_focus_target();
                    frame(&gl, &mut r, &mut pages, &mut st, &format!("{name}_options"));
                    st.big_press(PadButton::Pad(Dir::Down), 1_000, &db);
                    st.big_press(PadButton::A, 1_000, &db);
                    st.big_focus_target();
                    frame(&gl, &mut r, &mut pages, &mut st, &format!("{name}_details"));
                }
            }
        }
    }
}
