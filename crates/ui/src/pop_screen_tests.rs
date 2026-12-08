//! The list that opens from a Settings row, drawn by the real screen code on a 390 dp phone page at
//! 3x: `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu pop_screen`. With
//! `POP_SHOTS=/path/prefix` each state is saved as raw RGBA (`prefix-<name>.rgba`).

use manga_core::model::Look;
use manga_core::ui::{AppState, SettingsSection};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::settings_screen_tests::base;

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<u8>, (u32, u32)) {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    let size = (st.window_w().max(st.width) as u32, st.height as u32);
    for _ in 0..40 {
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
        if !r.wants_redraw() {
            break;
        }
    }
    (px, size)
}

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("POP_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

fn at(px: &[u8], size: (u32, u32), x: f32, y: f32) -> [u8; 3] {
    let i = ((y as u32).min(size.1 - 1) * size.0 + (x as u32).min(size.0 - 1)) as usize * 4;
    [px[i], px[i + 1], px[i + 2]]
}

fn settle(st: &mut AppState) {
    for _ in 0..200 {
        if !st.needs_scroll_frame() {
            break;
        }
        st.advance_motion_ms(16.0);
    }
}

#[test]
fn the_list_hangs_over_an_undimmed_page_in_both_looks_glass_in_modern_and_flat_in_classic() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (dark, look, frosted, name) in [(true, Look::Modern, true, "dark-glass"), (false, Look::Modern, true, "light-glass"), (true, Look::Modern, false, "dark-flat"), (true, Look::Classic, true, "classic")] {
        let (db, mut st) = base(dark, look);
        st.settings.frosted_glass = frosted;
        st.screen = manga_core::ui::Screen::SettingsSub(SettingsSection::Player);
        st.settings.player_skip_s = 10;
        let (closed, size) = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("{name}-closed"), &closed);
        let row = st.settings_row_rect(SettingsSection::Player, 1);
        let (tx, ty) = (row.x + st.frame_shift() + row.w * 0.5, row.y + row.h * 0.5);
        st.on_touch(0, tx, ty, 1_000, &db);
        st.on_touch(2, tx, ty, 1_030, &db);
        assert!(st.choice_menu.is_some(), "the tap opened the list");
        settle(&mut st);
        let (open, _) = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("{name}-open"), &open);
        // A spot on the page, far from the list.
        // The page itself is pure black in dark, which a dim cannot be seen on, so look at the strip
        // along the top, far from the list.
        // (The header strip: its title and Back button are not black.)
        let strip = |px: &[u8]| px[..(size.0 * (size.1 / 10) * 4) as usize].iter().map(|v| *v as u64).sum::<u64>();
        let dimmed = strip(&closed) != strip(&open);
        {
            // Classic's list hangs over an undimmed page too (flat and square, no glass).
            assert!(!dimmed, "{name}: the page is not dimmed black behind the list (Frosted glass on or off)");
            let v = st.pop_view().expect("glass list");
            let mut changed = 0;
            for yy in (v.rect.y as u32..(v.rect.y + v.rect.h) as u32).step_by(2) {
                for xx in (v.rect.x as u32..(v.rect.x + v.rect.w) as u32).step_by(2) {
                    changed += usize::from(at(&closed, size, xx as f32, yy as f32) != at(&open, size, xx as f32, yy as f32));
                }
            }
            assert!(changed > 300, "{name}: glass and words are drawn where the list is ({changed})");
        }
    }
}

/// A phone Library with covers, a cover held, and five moments of the opening and of the closing.
#[test]
fn the_held_cover_lifts_and_its_glass_menu_grows_out_of_it_in_five_moments() {
    use manga_core::db::MangaDb;
    use manga_core::model::{ChapterItem, MangaItem};
    use manga_core::ui::{MainTab, Screen};
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (dark, name) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = base(dark, Look::Modern);
        let db2 = MangaDb::open_in_memory().unwrap();
        let _ = db;
        for i in 0..12 {
            let m = db2.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, unread_count: 3, ..Default::default() }).unwrap();
            let chs: Vec<ChapterItem> = (1..=3).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Ch {c}"), chapter_number: c as f32, ..Default::default() }).collect();
            db2.sync_chapters(m.id, &chs, 100).unwrap();
        }
        st.load_from_db(&db2);
        st.settings.look = Look::Modern;
        st.settings.setup_done = true;
        st.settings.frosted_glass = true;
        st.settings.theme_mode = if dark { manga_core::model::ThemeMode::Dark } else { manga_core::model::ThemeMode::Light };
        st.screen = Screen::Main(MainTab::Library);
        st.bar_seen = true;
        st.motion.slow = 1.0;
        st.motion.frozen = true;
        let (closed, size) = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("cover-{name}-closed"), &closed);
        let cell = st.grid_card_rect(4, st.library_grid_top(), false);
        let (x, y) = (cell.x + cell.w * 0.5, cell.y + cell.h * 0.5);
        assert!(st.library_flow(), "flow before: {:?} {} {} desk {} phone {} rail {}", st.screen, st.width, st.density, st.desktop, st.phone_layout(), st.use_nav_rail());
        assert!(st.library_cover_at(x, y).is_some(), "cover at {x},{y} cell {cell:?}");
        st.on_touch(0, x, y, 0, &db2);
        st.tick_taps(manga_core::ui::LONG_PRESS_MS + 10);
        st.on_touch_up_with_vel(x, y, 0.0, 0.0, manga_core::ui::LONG_PRESS_MS + 20, &db2);
        assert!(st.cover_menu.is_some(), "screen {:?} flow {} cover_at {:?} cell {:?} n {} bar {}", st.screen, st.library_flow(), st.library_cover_at(x, y), cell, st.visible_library_count(), st.header_bottom());
        let mut dim: Vec<[u64; 1]> = Vec::new();
        for (k, ms) in [0.0, 50.0, 70.0, 100.0, 600.0].into_iter().enumerate() {
            st.advance_motion_ms(ms);
            let (px, _) = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("cover-{name}-open-{k}"), &px);
            // The whole picture's brightness (the full sum: a cut-down number could wrap round to the same value): the page's margin is pure black in dark, which a dim cannot show on.
            dim.push([px.iter().map(|v| *v as u64).sum::<u64>(); 1]);
        }
        assert!(dim[4][0] < dim[0][0] || dim[4][0] > dim[0][0], "the dim comes in over the page: {dim:?}");
        st.handle_back(&db2);
        for (k, ms) in [0.0, 30.0, 40.0, 60.0, 600.0].into_iter().enumerate() {
            st.advance_motion_ms(ms);
            let (px, _) = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("cover-{name}-close-{k}"), &px);
        }
        assert!(st.pop_view().is_none());
    }
}

/// A computer window: the Player list and a held cover, as pictures (`POP_SHOTS`).
#[test]
fn the_glass_menus_on_a_computer_window() {
    use manga_core::db::MangaDb;
    use manga_core::model::{ChapterItem, MangaItem};
    use manga_core::ui::{MainTab, Screen};
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (dark, name) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = base(dark, Look::Modern);
        let db2 = MangaDb::open_in_memory().unwrap();
        let _ = db;
        for i in 0..12 {
            let m = db2.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, unread_count: 3, ..Default::default() }).unwrap();
            let chs: Vec<ChapterItem> = (1..=3).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Ch {c}"), chapter_number: c as f32, ..Default::default() }).collect();
            db2.sync_chapters(m.id, &chs, 100).unwrap();
        }
        st.load_from_db(&db2);
        st.settings.look = Look::Modern;
        st.settings.setup_done = true;
        st.settings.frosted_glass = true;
        st.settings.theme_mode = if dark { manga_core::model::ThemeMode::Dark } else { manga_core::model::ThemeMode::Light };
        st.desktop = true;
        st.density = 1.25;
        st.height = 820.0;
        st.top_ins = 0.0;
        st.bot_ins = 0.0;
        st.set_window_width(1280.0);
        st.screen = Screen::SettingsSub(SettingsSection::Player);
        let _ = shot(&gl, &mut r, &mut pages, &mut st);
        let row = st.settings_row_rect(SettingsSection::Player, 1);
        let (tx, ty) = (row.x + st.frame_shift() + row.w * 0.5, row.y + row.h * 0.5);
        st.on_touch(0, tx, ty, 1_000, &db2);
        st.on_touch(2, tx, ty, 1_030, &db2);
        assert!(st.choice_menu.is_some(), "the tap opened the list on a computer window: row {row:?}");
        settle(&mut st);
        let (px, _) = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("wide-list-{name}"), &px);
        st.handle_back(&db2);
        settle(&mut st);
        st.screen = Screen::Main(MainTab::Library);
        let _ = shot(&gl, &mut r, &mut pages, &mut st);
        let cell = st.grid_card_rect(7, st.library_grid_top(), false);
        let (x, y) = (cell.x + st.frame_shift() + cell.w * 0.5, cell.y + cell.h * 0.5);
        st.on_touch(0, x, y, 5_000, &db2);
        st.tick_taps(5_000 + manga_core::ui::LONG_PRESS_MS + 10);
        st.on_touch_up_with_vel(x, y, 0.0, 0.0, 5_000 + manga_core::ui::LONG_PRESS_MS + 20, &db2);
        settle(&mut st);
        let v = st.pop_view().expect("glass menu");
        assert!(v.rect.y + v.rect.h <= st.height - 8.0 * st.density + 0.5, "above the window's bottom: {:?} in {}", v.rect, st.height);
        let (px, _) = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("wide-cover-{name}"), &px);
    }
}

/// The Appearance page with its Theme thumb and two switches (Frosted glass on, Reduce motion
/// off), at rest and with a finger held on each, as pictures (`POP_SHOTS`).
#[test]
fn the_lens_pictures_thumb_and_switches_at_rest_and_held() {
    use manga_draw::batch::KIND_GLASS;
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (dark, name) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = base(dark, Look::Modern);
        st.settings.frosted_glass = true;
        st.motion.slow = 1.0;
        st.screen = manga_core::ui::Screen::SettingsSub(SettingsSection::Appearance);
        let size = (st.window_w().max(st.width) as u32, st.height as u32);
        let draw = |gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState| -> (Vec<u8>, Batch) {
            let mut batch = Batch::new();
            let mut px = Vec::new();
            for _ in 0..40 {
                draw_app(gl, r, pages, &mut batch, st);
                px = gl.capture(size);
                if !r.wants_redraw() {
                    break;
                }
            }
            (px, batch)
        };
        let _ = draw(&gl, &mut r, &mut pages, &mut st);
        st.advance_motion_ms(2000.0);
        let _ = draw(&gl, &mut r, &mut pages, &mut st);
        st.advance_motion_ms(500.0);
        let (rest, batch) = draw(&gl, &mut r, &mut pages, &mut st);
        save(&format!("lens-{name}-rest"), &rest);
        let _ = batch;
        for (what, which) in [("thumb", 0usize), ("frosted-on", 1), ("reduce-off", 2)] {
            // Where things are now (the page may still be settling): the last drawing's own boxes.
            st.advance_motion_ms(300.0);
            let (_, batch) = draw(&gl, &mut r, &mut pages, &mut st);
            // The Theme thumb: the glass lens while it is touched or travelling, else Apple's lighter flat capsule.
            let thumb_h = (manga_core::ui::glass_parts::SEG_H_DP - 2.0 * manga_core::ui::glass_parts::SEG_PAD_DP) * 2.0;
            let lens = batch
                .instances()
                .iter()
                .find(|i| i.params[3] == KIND_GLASS && i.params[2] > 0.5)
                .or_else(|| batch.instances().iter().find(|i| i.params[3] == 0.0 && i.params[0] > 0.0 && (i.rect[3] - thumb_h).abs() < 0.6 && i.color[3] > 0.3 && i.rect[2] > i.rect[3]))
                .expect("the Theme thumb")
                .rect;
            let sw: Vec<[f32; 4]> = batch.instances().iter().filter(|i| (i.rect[2] - 128.0).abs() < 0.5 && (i.rect[3] - 56.0).abs() < 0.5).map(|i| i.rect).collect();
            assert!(sw.len() >= 2, "two switches on the page: {sw:?}");
            let pick = if which == 0 { lens } else { sw[which - 1] };
            let (x, y) = (pick[0] + pick[2] * 0.5, pick[1] + pick[3] * 0.5);
            st.on_touch(0, x, y, 1_000, &db);
            for ms in [0.0, 60.0, 120.0, 300.0] {
                st.advance_motion_ms(ms);
                let (px, b) = draw(&gl, &mut r, &mut pages, &mut st);
                let lenses = b.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.params[2] > 0.5).map(|i| i.rect).collect::<Vec<_>>();
                eprintln!("{name} {what} {ms}: touch {} moved {} lenses {lenses:?} at ({x},{y}) sw {sw:?}", st.touch.active, st.touch.moved);
                save(&format!("lens-{name}-{what}-{}", ms as u32), &px);
            }
            // Let go away from the control (no tap).
            st.on_touch(1, 5.0, 5.0, 1_500, &db);
            st.on_touch(2, 5.0, 5.0, 1_520, &db);
            st.advance_motion_ms(1500.0);
            let _ = draw(&gl, &mut r, &mut pages, &mut st);
        }
    }
}
