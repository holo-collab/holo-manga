//! The pages big-screen mode keeps from the normal interface, drawn by the real screen code at
//! 1280 by 800 with the mode on and the saved look set to Modern: they must come out in
//! Classic's material at big size. `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu
//! big_screen`. Pictures are saved as raw RGBA (`<name>.rgba`) in the folder named by `BIG_SHOTS` when it is set.

use manga_core::db::MangaDb;
use manga_core::model::{Look, ThemeMode};
use manga_core::ui::{AppState, MainTab, Screen, SettingsSection};
use manga_draw::batch::{Batch, Instance, KIND_GLYPH};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::palette::{palette, CLASSIC_DESK};

fn kept_state(page: &str) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.height = 800.0;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.set_window_width(1280.0);
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.look = Look::Modern;
    st.settings.theme_mode = ThemeMode::Light;
    st.settings.frosted_glass = true;
    st.screen = Screen::Main(MainTab::More);
    st.set_big_screen(true, true, &db);
    match page {
        "appearance" => st.push_screen(Screen::SettingsSub(SettingsSection::Appearance)),
        _ => st.open_addons(),
    }
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<u8>, Vec<Instance>) {
    let size = (st.window_w() as u32, st.height as u32);
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..30 {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
    }
    (px, batch.instances().to_vec())
}

fn save_rgba(name: &str, px: &[u8], _w: u32, _h: u32) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(dir) = std::env::var("BIG_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/{name}.rgba"), px).unwrap();
    }
}

/// The tallest glyph on each text line: a line's letters share a height, so the smallest of
/// these is the smallest text on the page. A capital or tall letter is about 0.7 of the text
/// size, so text of 18 px has a tallest glyph of at least 12.6 px.
fn smallest_line_height(shapes: &[Instance]) -> f32 {
    let mut g: Vec<&Instance> = shapes.iter().filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0 && i.rect[2] > 0.5).collect();
    g.sort_by(|a, b| (a.rect[1] + a.rect[3] / 2.0).total_cmp(&(b.rect[1] + b.rect[3] / 2.0)));
    let mut lines: Vec<f32> = Vec::new();
    let mut last = f32::MIN;
    for i in g {
        let c = i.rect[1] + i.rect[3] / 2.0;
        if c - last > 6.0 || lines.is_empty() {
            lines.push(i.rect[3]);
        } else if let Some(l) = lines.last_mut() {
            *l = l.max(i.rect[3]);
        }
        last = c;
    }
    lines.into_iter().fold(f32::MAX, f32::min)
}

#[test]
fn a_kept_page_in_big_screen_uses_the_classic_palette_and_no_glass() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for page in ["appearance", "addons"] {
        let (_db, mut st) = kept_state(page);
        let pal = palette(&st);
        assert!(pal.bg == CLASSIC_DESK.bg && pal.bg_desktop == CLASSIC_DESK.bg_desktop && pal.card == CLASSIC_DESK.card && pal.square && pal.on_alpha == CLASSIC_DESK.on_alpha, "{page}: the Classic desk palette");
        let (px, shapes) = shot(&gl, &mut r, &mut pages, &mut st);
        save_rgba(&format!("kept_{page}"), &px, st.window_w() as u32, st.height as u32);
        let bad = crate::classic_layout_screen_tests::bad_shapes(&shapes, st.density);
        assert!(bad.is_empty(), "{page}: {} parts Classic must not draw: {:?}", bad.len(), &bad[..bad.len().min(6)]);
        assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "{page}: asks for a backdrop pass");
        assert_eq!(st.settings.look, Look::Modern, "{page}: the saved look is untouched");
        assert_eq!(st.settings.theme_mode, ThemeMode::Light, "{page}: the saved theme is untouched");
        let small = smallest_line_height(&shapes);
        assert!(small >= 0.7 * 18.0, "{page}: the smallest text line has a tallest glyph of only {small} px (text under 18 px)");
        assert!(!st.needs_scroll_frame(), "{page}: at rest");
    }
}

/// The preview tiles inside the two look cards (their colours are used nowhere else).
fn look_card_tiles(shapes: &[Instance]) -> usize {
    let tile = manga_draw::Rgba::hex(0x2F5F6F).0;
    shapes.iter().filter(|i| (0..3).all(|k| (i.color[k] - tile[k]).abs() < 0.01) && i.color[3] > 0.5).count()
}

/// Appearance on a computer, at 1280 by 800, with the mode off (the saved look as given) or on.
fn appearance_state(on: bool, look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = kept_state("appearance");
    if !on {
        st.set_big_screen(false, true, &db);
        st.settings.look = look;
        st.screen = Screen::SettingsSub(SettingsSection::Appearance);
        st.fit_frame();
        st.cmds.clear();
    }
    (db, st)
}

#[test]
fn big_screen_appearance_draws_no_look_cards() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = appearance_state(false, look);
        let (px, shapes) = shot(&gl, &mut r, &mut pages, &mut st);
        save_rgba(&format!("appearance_{look:?}"), &px, st.window_w() as u32, st.height as u32);
        assert!(look_card_tiles(&shapes) >= 2, "{look:?}: with the mode off both look cards show their previews");
        // The end of the page: the new row, last, after Size.
        st.scroll_y = st.max_scroll;
        let (px, _) = shot(&gl, &mut r, &mut pages, &mut st);
        save_rgba(&format!("appearance_{look:?}_end"), &px, st.window_w() as u32, st.height as u32);
    }
    let (_db, mut st) = appearance_state(true, Look::Modern);
    let (px, shapes) = shot(&gl, &mut r, &mut pages, &mut st);
    save_rgba("appearance_big", &px, st.window_w() as u32, st.height as u32);
    assert_eq!(look_card_tiles(&shapes), 0, "no look card is drawn in big-screen mode");
    assert_eq!(st.settings.look, Look::Modern);
}
