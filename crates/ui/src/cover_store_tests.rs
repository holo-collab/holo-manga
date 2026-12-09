//! The graphics store for covers: a wide Library of 60 titles is shown whole, and a store that
//! cannot hold them all does not ask for the same covers over and over (that kept a processor
//! core busy on a computer while nothing moved).

use manga_core::db::MangaDb;
use manga_core::model::{Look, MangaItem, ThemeMode};
use manga_core::ui::{AppCmd, AppState, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::covers::deliver_cover;
use crate::draw_ui::draw_app;

const D: f32 = 2.0;
const COVER: u32 = 320;

fn library(n: usize) -> AppState {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..n {
        db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), thumbnail_url: format!("https://x/{i}.jpg"), in_library: true, ..Default::default() }).unwrap();
    }
    let mut st = AppState::new(D);
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.theme_mode = ThemeMode::Dark;
    st.settings.frosted_glass = true;
    st.sources = vec![manga_core::model::SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Library);
    st.desktop = true;
    // Tall enough that, with the bigger covers of a wide window, the page still shows more
    // covers than the small store holds.
    st.height = 1500.0 * D;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.set_window_width(1920.0 * D);
    st.cmds.clear();
    st
}

fn cover_pixels(i: usize) -> Vec<u8> {
    let c = [(i * 37 % 200) as u8 + 30, (i * 91 % 200) as u8 + 30, (i * 53 % 200) as u8 + 30, 255];
    c.repeat((COVER * COVER) as usize)
}

/// What the program does each frame: draw, answer every cover the page asked for, and say how
/// many it asked for.
fn frame(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, may_grow: bool) -> usize {
    let mut batch = Batch::new();
    draw_app(gl, r, pages, &mut batch, st);
    let asked: Vec<String> = st.cmds.drain(..).filter_map(|c| if let AppCmd::FetchCoverImage { cover_key, .. } = c { Some(cover_key) } else { None }).collect();
    for key in &asked {
        let i: usize = key.rsplit('/').next().unwrap().parse().unwrap_or(0);
        deliver_cover(gl, r, st, key, COVER, COVER, &cover_pixels(i), may_grow);
    }
    asked.len()
}

fn setup(max_h: u32) -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig { image_atlas: (3200, 1280), image_atlas_max_h: max_h, glyph_atlas: (2048, 1024) });
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

/// Covers the page asks for: (in the store, not in it), after one more drawing.
fn shown(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (u32, u32) {
    let mut batch = Batch::new();
    draw_app(gl, r, pages, &mut batch, st);
    let counts = r.icons_this_frame();
    for c in st.cmds.drain(..).collect::<Vec<_>>() {
        if let AppCmd::FetchCoverImage { cover_key, .. } = c {
            let i: usize = cover_key.rsplit('/').next().unwrap().parse().unwrap_or(0);
            deliver_cover(gl, r, st, &cover_key, COVER, COVER, &cover_pixels(i), true);
        }
    }
    counts
}

#[test]
fn a_page_with_more_covers_than_the_store_holds_settles() {
    let Some((gl, mut r, mut pages)) = setup(1280) else { return eprintln!("no graphics card: skipped") };
    let mut st = library(60);
    manga_platform::render::settle_frames(30, |_| {
        frame(&gl, &mut r, &mut pages, &mut st, true);
        r.wants_redraw()
    });
    let later: usize = (0..10).map(|_| frame(&gl, &mut r, &mut pages, &mut st, true)).sum();
    assert_eq!(later, 0, "the page kept asking for covers while nothing moved");
}

#[test]
fn the_store_grows_to_hold_a_wide_page_of_sixty_titles() {
    let Some((gl, mut r, mut pages)) = setup(6400) else { return eprintln!("no graphics card: skipped") };
    let mut st = library(60);
    manga_platform::render::settle_frames(30, |_| {
        frame(&gl, &mut r, &mut pages, &mut st, true);
        r.wants_redraw()
    });
    let (n, missing) = shown(&gl, &mut r, &mut pages, &mut st);
    assert!(n + missing > 27, "the test page must show more covers than the small store holds, shows {}", n + missing);
    assert_eq!(missing, 0, "{missing} of {} covers on the page are still placeholders", n + missing);
    let later: usize = (0..10).map(|_| frame(&gl, &mut r, &mut pages, &mut st, true)).sum();
    assert_eq!(later, 0);
}

#[test]
fn a_store_that_cannot_grow_shows_what_fits_and_does_not_ask_again() {
    let Some((gl, mut r, mut pages)) = setup(1280) else { return eprintln!("no graphics card: skipped") };
    let mut st = library(60);
    manga_platform::render::settle_frames(30, |_| {
        frame(&gl, &mut r, &mut pages, &mut st, true);
        r.wants_redraw()
    });
    let (n, missing) = shown(&gl, &mut r, &mut pages, &mut st);
    assert!(n > 0 && missing > 0, "{n} show, {missing} are placeholders: some covers show, the rest are placeholders");
    assert!(n as usize + 6 >= r.icon_capacity().min((n + missing) as usize), "covers that fit are shown: {n} of room for {}", r.icon_capacity());
    let later: usize = (0..10).map(|_| frame(&gl, &mut r, &mut pages, &mut st, true)).sum();
    assert_eq!(later, 0, "asked again for covers there is no room for");
}
