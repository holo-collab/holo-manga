//! The tracking sheet in big-screen mode, drawn: page one (the summary) and page two (one
//! tracker's fields) at three window shapes, each with one lit control inside the panel.
//! `BIG_SHOTS=/dir` saves each picture as raw RGBA.

use manga_core::db::MangaDb;
use manga_core::model::TrackLink;
use manga_core::ui::big_parts::*;
use manga_core::ui::big_samples::{big_sample, big_setup, BigKind};
use manga_core::ui::{AppState, Dir, PadButton, TrackerAccount};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};
const MYANIMELIST: i32 = 1;
const ANILIST: i32 = 2;
const KITSU: i32 = 3;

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
        std::fs::write(format!("{dir}/s-{name}-{}x{}.rgba", st.window_w() as u32, st.height as u32), gl.capture((st.window_w() as u32, st.height as u32))).unwrap();
    }
    BIG_LOG.with(|l| l.borrow().clone())
}

fn open(w: f32, h: f32, signed: &[i32], linked: &[i32]) -> (MangaDb, AppState) {
    let (db, mut st) = big_sample(BigKind::Title, big_setup(w, h)).unwrap();
    st.tracking.usable = signed.to_vec();
    st.tracking.accounts = signed.iter().map(|t| TrackerAccount { tracker: *t, name: "Holo Tester".into(), expired: false }).collect();
    let id = st.detail_manga.as_ref().unwrap().id;
    let mut links = Vec::new();
    for t in linked {
        links.push(TrackLink { tracker_id: *t, remote_id: 1001, title: "Sousou no Frieren".into(), last_chapter_read: 8.0, total_chapters: 12, status: 1, score: 70.0, tracking_url: "https://example.org/1".into(), ..Default::default() });
    }
    db.set_tracks(id, &links).unwrap();
    st.big_focus_target();
    st.big_press(PadButton::Y, 1_000, &db);
    st.big_focus_target();
    let rows: Vec<String> = st.big.options.as_ref().unwrap().rows.iter().map(|r| r.0.clone()).collect();
    let at = rows.iter().position(|r| r.starts_with("Tracking")).unwrap();
    for _ in 0..at {
        st.big_press(PadButton::Pad(Dir::Down), 1_000, &db);
    }
    st.big_press(PadButton::A, 1_000, &db);
    st.big_focus_target();
    (db, st)
}

fn lit_inside_panel(st: &mut AppState, name: &str) {
    let panel = st.tracking_sheet_layout().expect("a sheet").1.panel;
    let frames = st.big_focus_target().expect("a lit control");
    let c = (frames.rect.x + frames.rect.w / 2.0, frames.rect.y + frames.rect.h / 2.0);
    assert!(panel.contains(c.0 - st.frame_shift(), c.1), "{name}: the lit control {:?} is inside the panel {panel:?}", frames.rect);
}

#[test]
fn the_tracking_sheet_draws_both_pages_with_one_lit_control_inside() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (w, h) in SIZES {
        let (db, mut st) = open(w, h, &[ANILIST, MYANIMELIST, KITSU], &[ANILIST, MYANIMELIST]);
        let name = format!("page1_{}x{}", w as u32, h as u32);
        lit_inside_panel(&mut st, &name);
        let log = frame(&gl, &mut r, &mut pages, &mut st, &name);
        let frames = log.iter().filter(|i| matches!(i, BigLogItem::Part { name: "focus_frame", .. })).count();
        assert_eq!(frames, 1, "{name}: one lit control");
        st.big_press(PadButton::A, 1_000, &db);
        let name = format!("page2_{}x{}", w as u32, h as u32);
        lit_inside_panel(&mut st, &name);
        let log = frame(&gl, &mut r, &mut pages, &mut st, &name);
        let frames = log.iter().filter(|i| matches!(i, BigLogItem::Part { name: "focus_frame", .. })).count();
        assert_eq!(frames, 1, "{name}: one lit control");
    }
}
