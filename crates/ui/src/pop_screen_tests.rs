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
fn the_list_is_glass_over_an_undimmed_page_in_modern_and_a_dimmed_panel_in_classic() {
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
        let (x, y) = (6.0, size.1 as f32 * 0.5);
        let dimmed = at(&closed, size, x, y) != at(&open, size, x, y);
        if look == Look::Modern && frosted {
            assert!(!dimmed, "{name}: the page is not dimmed black behind the glass list");
            let v = st.pop_view().expect("glass list");
            let mut changed = 0;
            for yy in (v.rect.y as u32..(v.rect.y + v.rect.h) as u32).step_by(2) {
                for xx in (v.rect.x as u32..(v.rect.x + v.rect.w) as u32).step_by(2) {
                    changed += usize::from(at(&closed, size, xx as f32, yy as f32) != at(&open, size, xx as f32, yy as f32));
                }
            }
            assert!(changed > 300, "{name}: glass and words are drawn where the list is ({changed})");
        } else {
            assert!(dimmed, "{name}: the plain list keeps its dim");
        }
    }
}
