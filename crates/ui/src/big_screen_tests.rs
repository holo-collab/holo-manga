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
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
 r.wants_redraw()
});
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

/// The home grid, drawn by the real screen code from the grid samples.
mod grid {
    use manga_core::ui::big_parts::*;
    use manga_core::ui::big_samples::{big_sample, big_setup, BigKind};
    use manga_core::ui::{AppState, PadButton};
    use manga_draw::batch::{Batch, Instance, KIND_GLYPH, KIND_SHAPE};
    use manga_draw::Rect;
    use manga_platform::gpu::Gl;
    use manga_platform::page_pass::PagePass;
    use manga_platform::render::{Renderer, RendererConfig};

    use crate::big_parts_draw::{BigLogItem, BIG_LOG};
    use crate::draw_ui::draw_app;

    struct Rig {
        gl: Gl,
        r: Renderer,
        pages: PagePass,
    }

    fn rig() -> Option<Rig> {
        let gl = Gl::headless()?;
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        r.load_fonts();
        let pages = PagePass::new(&gl);
        Some(Rig { gl, r, pages })
    }

    /// Draws the state `n` times (letters reach the atlas a few at a time) and returns the last
    /// frame's instances and what the parts logged in it.
    fn frame(rig: &mut Rig, st: &mut AppState, n: usize) -> (Vec<Instance>, Vec<BigLogItem>) {
        let mut batch = Batch::new();
        manga_platform::render::settle_frames(n, |_| {
            BIG_LOG.with(|l| l.borrow_mut().clear());
            draw_app(&rig.gl, &mut rig.r, &mut rig.pages, &mut batch, st);
 rig.r.wants_redraw()
});
        (batch.instances().to_vec(), BIG_LOG.with(|l| l.borrow().clone()))
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() <= 0.6
    }

    /// The long-title sample with its highlight on a long English name (the test machine has
    /// no Japanese font to measure), and no slide done yet.
    fn long_english(w: f32, h: f32) -> (manga_core::db::MangaDb, AppState) {
        let (db, mut st) = big_sample(BigKind::GridLongTitle, big_setup(w, h)).unwrap();
        st.settings.library_sort_asc = true;
        st.big.focus = None;
        st.big.grid = Default::default();
        let t = st.big_focus_target().unwrap();
        assert!(st.visible_library_shared()[0].title.starts_with("A Very Long"), "{t:?}");
        (db, st)
    }

    fn colour(i: &Instance, rgb: u32) -> bool {
        let c = |sh: u32| ((rgb >> sh) & 0xFF) as f32 / 255.0;
        i.color[3] > 0.99 && (i.color[0] - c(16)).abs() < 0.01 && (i.color[1] - c(8)).abs() < 0.01 && (i.color[2] - c(0)).abs() < 0.01
    }

    fn parts(log: &[BigLogItem], name: &str) -> Vec<Rect> {
        log.iter().filter_map(|i| if let BigLogItem::Part { name: n, rect } = i { (*n == name).then_some(*rect) } else { None }).collect()
    }

    fn texts(log: &[BigLogItem], role: BsText) -> Vec<(Rect, Rect)> {
        log.iter().filter_map(|i| if let BigLogItem::Text { role: r, rect, part, .. } = i { (*r == role).then_some((*rect, *part)) } else { None }).collect()
    }

    fn inside(r: Rect, o: Rect) -> bool {
        r.x >= o.x - 1.0 && r.y >= o.y - 1.0 && r.x + r.w <= o.x + o.w + 1.0 && r.y + r.h <= o.y + o.h + 1.0
    }

    #[test]
    fn badges_and_progress_are_drawn_on_the_cover() {
        let Some(mut rig) = rig() else { return eprintln!("no graphics card: skipped") };
        let (_db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
        let (instances, log) = frame(&mut rig, &mut st, 8);
        let g = grid_geom(1280.0, 800.0);
        let lib = st.visible_library_shared();
        let tiles = parts(&log, "cover_tile");
        let badges = parts(&log, "badge");
        // The first two rows are whole on screen: look at those twelve tiles.
        let mut shown = 0;
        for (i, item) in lib.iter().enumerate().take(12) {
            let t = g.tile_rect(i, 0.0);
            assert!(tiles.iter().any(|r| near(r.x, t.x) && near(r.y, t.y)), "tile {i} is drawn");
            let cover = Rect::new(t.x + 1.0, t.y + 1.0, t.w - 2.0, t.h - 2.0 - g.bar_h);
            // The badge: at the cover's top right, only when there is something unread.
            let badge = badges.iter().find(|b| near(b.y, cover.y) && near(b.x + b.w, cover.x + cover.w));
            assert_eq!(badge.is_some(), item.unread_count > 0, "{}: badge for {} unread", item.title, item.unread_count);
            if let Some(b) = badge {
                assert!(texts(&log, BsText::Badge).iter().any(|(ink, part)| near(part.x, b.x) && near(part.y, b.y) && inside(*ink, *b)), "the number sits in the badge");
                shown += 1;
            }
            // The progress line: along the cover's foot, as long as the share read, only once started.
            let line = instances.iter().find(|n| {
                n.params[3] == KIND_SHAPE && colour(n, ACCENT) && near(n.rect[3], g.progress_h) && near(n.rect[1], cover.y + cover.h - g.progress_h) && near(n.rect[0], cover.x) && n.params[1] == 0.0
            });
            let started = item.total_chapters > 0 && item.has_started;
            assert_eq!(line.is_some(), started, "{}: progress line", item.title);
            if let Some(l) = line {
                let done = (item.total_chapters - item.unread_count) as f32 / item.total_chapters as f32;
                assert!(near(l.rect[2], cover.w * done), "{}: line is {} wide, want {}", item.title, l.rect[2], cover.w * done);
            }
        }
        assert!(shown >= 4, "the sample has badges to look at");
        // Turned off in the settings, no badge is drawn.
        st.settings.show_unread_badges = false;
        let (_i, log) = frame(&mut rig, &mut st, 2);
        assert!(parts(&log, "badge").is_empty());
    }

    #[test]
    fn reduce_motion_shows_the_long_title_on_two_lines() {
        let Some(mut rig) = rig() else { return eprintln!("no graphics card: skipped") };
        let (_db, mut st) = long_english(1280.0, 800.0);
        st.settings.reduce_chosen = true;
        st.settings.reduce_motion = false;
        let id = st.big_focus_target().unwrap().id;
        st.big.grid.done = Some(id);
        let (_i, log) = frame(&mut rig, &mut st, 8);
        let tile = st.big_focus_target().unwrap().rect;
        let lines = |log: &[BigLogItem]| texts(log, BsText::CoverTitle).into_iter().filter(|(ink, _)| inside(*ink, tile)).count();
        assert_eq!(lines(&log), 1, "one line while motion is on");
        st.settings.reduce_motion = true;
        let (_i, log) = frame(&mut rig, &mut st, 8);
        assert_eq!(lines(&log), 2, "two lines under Reduce motion");
        assert!(!st.needs_scroll_frame(), "and nothing moves");
        let ys: Vec<f32> = texts(&log, BsText::CoverTitle).into_iter().filter(|(ink, _)| inside(*ink, tile)).map(|(i, _)| i.y).collect();
        assert!(ys[1] > ys[0] + 10.0, "the second line is under the first");
        for (ink, part) in texts(&log, BsText::CoverTitle) {
            if inside(ink, tile) {
                assert!(inside(ink, part) && inside(part, tile));
            }
        }
    }

    #[test]
    fn a_long_title_slides_over_the_bar_once_and_the_picture_comes_back() {
        let Some(mut rig) = rig() else { return eprintln!("no graphics card: skipped") };
        let (_db, mut st) = long_english(1280.0, 800.0);
        st.settings.reduce_chosen = true;
        st.settings.reduce_motion = false;
        let tile = st.big_focus_target().unwrap().rect;
        let id = st.big_focus_target().unwrap().id;
        st.big.grid.done = Some(id);
        let words = |rig: &mut Rig, st: &mut AppState| -> Vec<(i32, i32)> {
            let (inst, _) = frame(rig, st, 3);
            let bar = Rect::new(tile.x, tile.y + tile.h - 40.0, tile.w, 40.0);
            inst.iter().filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0 && inside(Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]), bar)).map(|i| ((i.uv[0] * 1e5) as i32, (i.rect[0] * 10.0) as i32)).collect()
        };
        let before = words(&mut rig, &mut st);
        assert!(!st.needs_scroll_frame(), "the sample is at rest");
        // A fresh run: the first frame starts it and asks for more frames.
        st.big.grid = Default::default();
        let at_start = words(&mut rig, &mut st);
        assert!(st.needs_scroll_frame());
        assert_eq!(at_start, before, "it waits before it moves");
        for _ in 0..40 {
            st.step_scroll_by(0.05);
        }
        let mid = words(&mut rig, &mut st);
        assert_ne!(mid, before, "the letters have slid");
        // The longest title takes about twenty seconds in all.
        for _ in 0..600 {
            st.step_scroll_by(0.05);
        }
        let end = words(&mut rig, &mut st);
        assert!(!st.needs_scroll_frame(), "it is over");
        assert_eq!(end, before, "and the title is back at its start");
    }

    #[test]
    fn the_empty_library_frame_is_on_its_button() {
        let Some(mut rig) = rig() else { return eprintln!("no graphics card: skipped") };
        for h in [800.0f32, 1080.0] {
            let (_db, mut st) = big_sample(BigKind::GridEmpty, big_setup(h * 1.6, h)).unwrap();
            let (inst, log) = frame(&mut rig, &mut st, 8);
            let button = parts(&log, "big_button");
            assert_eq!(button.len(), 1);
            let target = st.big_focus_target().unwrap().rect;
            assert!(near(button[0].x, target.x) && near(button[0].y, target.y) && near(button[0].w, target.w) && near(button[0].h, target.h), "{:?} vs {:?}", button[0], target);
            let f = 6.0 * h / 800.0;
            let frames = inst.iter().filter(|i| i.params[3] == KIND_SHAPE && (i.params[1] - f).abs() < 0.01 && colour(i, ACCENT)).count();
            assert_eq!(frames, 1);
        }
    }

    #[test]
    fn columns_rows_and_the_frame_sit_where_the_mockup_has_them() {
        let Some(mut rig) = rig() else { return eprintln!("no graphics card: skipped") };
        let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
        st.big_press(PadButton::Pad(manga_core::ui::Dir::Right), 0, &db);
        let (inst, log) = frame(&mut rig, &mut st, 8);
        let tiles = parts(&log, "cover_tile");
        let xs: Vec<f32> = tiles.iter().take(6).map(|t| t.x).collect();
        for (x, want) in xs.iter().zip([48.0, 248.7, 449.3, 650.0, 850.7, 1051.3]) {
            assert!((x - want).abs() < 1.0, "column at {x}, want {want}");
        }
        assert!((tiles[0].w - 180.67).abs() < 0.1);
        assert!(near(tiles[0].h, 258.0));
        assert!(near(tiles[6].y - tiles[0].y, 280.0), "rows are 280 apart");
        assert!(near(tiles[0].y, 108.0));
        // The frame is the 6-thick blue square round the second tile, 6 outside it.
        let f = inst.iter().find(|i| i.params[3] == KIND_SHAPE && (i.params[1] - 6.0).abs() < 0.01 && colour(i, ACCENT)).expect("a frame");
        let t = tiles[1];
        assert!((f.rect[0] - (t.x - 6.0)).abs() <= 1.0 && (f.rect[1] - (t.y - 6.0)).abs() <= 1.0 && (f.rect[2] - (t.w + 12.0)).abs() <= 1.0 && (f.rect[3] - (t.h + 12.0)).abs() <= 1.0);
        // The third row is cut at the hints strip, nothing hangs out of the window.
        for i in &inst {
            if i.color[3] > 0.0 {
                assert!(i.rect[1] + i.rect[3] <= 800.5, "{:?} hangs out of the window", i.rect);
            }
        }
        assert_eq!(tiles.len(), 18, "all three rows reach the content area at the top");
        // A long library: tiles wholly above or below the content area are not drawn.
        let more: Vec<_> = st.library.iter().cloned().map(|mut m| { m.id += 1000; m }).collect();
        st.library.extend(more);
        assert_eq!(st.visible_library_shared().len(), 36);
        st.big.scroll = 560.0;
        st.big.scroll_to = 560.0;
        let (inst, log) = frame(&mut rig, &mut st, 2);
        let drawn = parts(&log, "cover_tile");
        assert!(drawn.len() <= 18 && drawn.len() >= 12, "{} tiles drawn of 36", drawn.len());
        let area = st.big_content_rect();
        assert!(drawn.iter().all(|t| t.y + t.h > area.y && t.y < area.y + area.h));
        // Cut at the top bar: no tile picture or word starts above it.
        for i in inst.iter().skip(1) {
            if i.color[3] > 0.0 && i.rect[1] < area.y - 0.5 {
                assert!(i.rect[1] + i.rect[3] <= area.y + 0.5 || i.rect[3] > 60.0 && i.rect[0] < 1.0, "{:?} reaches over the top bar", i.rect);
            }
        }
    }

    /// The blue frame meets the tile's own blue border without a seam: every pixel from just
    /// inside the frame's outer edge to the tile's border is the one blue, on all four sides,
    /// for a tile in each column, at 1.0 and 1.35 scale.
    #[test]
    fn the_frame_meets_the_tile_border_without_a_seam() {
        let Some(mut rig) = rig() else { return eprintln!("no graphics card: skipped") };
        for (w, h) in [(1280.0f32, 800.0f32), (1920.0, 1080.0), (1920.0, 1200.0)] {
            let (db, mut st) = big_sample(BigKind::GridManga, big_setup(w, h)).unwrap();
            for step in 0..7 {
                let (_inst, log) = frame(&mut rig, &mut st, 6);
                let px = rig.gl.capture((w as u32, h as u32));
                let at = |x: i32, y: i32| -> [u8; 3] {
                    let k = ((y as u32 * w as u32 + x as u32) * 4) as usize;
                    [px[k], px[k + 1], px[k + 2]]
                };
                let blue = [0x33, 0xB5, 0xE5];
                let tile = parts(&log, "cover_tile").into_iter().find(|t| {
                    let f = st.big_focus_target().unwrap().rect;
                    near(t.x, f.x) && near(t.y, f.y)
                }).unwrap();
                let (x0, y0) = (tile.x.round() as i32, tile.y.round() as i32);
                let (x1, y1) = ((tile.x + tile.w).round() as i32, (tile.y + tile.h).round() as i32);
                let f = (6.0 * h / 800.0).floor() as i32;
                let hl = (h / 800.0).round().max(1.0) as i32;
                let mut bad = Vec::new();
                for y in (y0 + 3)..(y1 - 3) {
                    for x in (x0 - f)..(x0 + hl) { if at(x, y) != blue { bad.push((x, y)); } }
                    for x in (x1 - hl)..(x1 + f) { if at(x, y) != blue { bad.push((x, y)); } }
                }
                for x in (x0 + 3)..(x1 - 3) {
                    for y in (y0 - f)..(y0 + hl) { if at(x, y) != blue { bad.push((x, y)); } }
                    for y in (y1 - hl)..(y1 + f) { if at(x, y) != blue { bad.push((x, y)); } }
                }
                assert!(bad.is_empty(), "{w}x{h} tile {step}: {} pixels not blue, e.g. {:?}", bad.len(), &bad[..bad.len().min(5)]);
                st.big_press(PadButton::Pad(manga_core::ui::Dir::Right), 0, &db);
            }
        }
    }
}
