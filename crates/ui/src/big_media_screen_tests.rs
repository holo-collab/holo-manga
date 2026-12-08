//! The reader's and the player's bars with the controller's highlight on them, drawn by the real
//! screen code at 1280 by 800 and 1920 by 1080: the blue frame must be whole, inside the window,
//! on a button that is drawn. `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu
//! big_media_screen`. Pictures are saved as raw RGBA in the folder named by `BIG_SHOTS`.

use manga_core::db::MangaDb;
use manga_core::ui::big_parts::ACCENT;
use manga_core::ui::big_samples::big_setup;
use manga_core::ui::modal_samples::modal_sample;
use manga_core::ui::{AppState, Dir, ModalKind, PadButton};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const NOW: u64 = 5_000;

fn bars_state(player: bool, w: f32, h: f32, step: usize) -> (MangaDb, AppState) {
    let kind = if player { ModalKind::PlayerPanel } else { ModalKind::ReaderSheet };
    let (db, mut st) = modal_sample(kind, big_setup(w, h));
    st.close_modals_for_sample();
    st.settings.big_screen = true;
    st.big.on = true;
    if player {
        let p = st.player.as_mut().unwrap();
        p.drawer_open = false;
        p.osd_visible = false;
        p.osd_until = 0;
    } else {
        st.reader.as_mut().unwrap().hud_visible = false;
    }
    st.cmds.clear();
    // The bars come up on the first press; each press after moves the highlight one button.
    st.big_press(if player { PadButton::Pad(Dir::Up) } else { PadButton::A }, NOW, &db);
    for _ in 0..step {
        st.big_press(PadButton::Pad(Dir::Right), NOW, &db);
    }
    st.fit_frame();
    (db, st)
}

fn near(c: u8, want: u32) -> bool {
    (c as i32 - want as i32).abs() <= 8
}

fn is_blue(px: &[u8], w: usize, x: i32, y: i32) -> bool {
    if x < 0 || y < 0 || x as usize >= w {
        return false;
    }
    let i = (y as usize * w + x as usize) * 4;
    i + 3 < px.len() && near(px[i], (ACCENT >> 16) & 0xFF) && near(px[i + 1], (ACCENT >> 8) & 0xFF) && near(px[i + 2], ACCENT & 0xFF)
}

#[test]
fn the_bars_of_the_reader_and_the_player_carry_a_whole_blue_frame() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (w, h) in [(1280.0f32, 800.0f32), (1920.0, 1080.0)] {
        for player in [false, true] {
            for step in 0..3 {
                let name = format!("{}_bars_{step}_{}x{}", if player { "player" } else { "reader" }, w as u32, h as u32);
                let (_db, mut st) = bars_state(player, w, h, step);
                let mut batch = Batch::new();
                for _ in 0..30 {
                    st.advance_motion_ms(100.0);
                    draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
                }
                let px = gl.capture((w as u32, h as u32));
                assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
                if let Ok(dir) = std::env::var("BIG_SHOTS") {
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(format!("{dir}/{name}.rgba"), &px).unwrap();
                }
                let rect = st.big_focus_rect().unwrap_or_else(|| panic!("{name}: the bars are up but nothing is highlighted"));
                assert!(rect.x >= 0.0 && rect.y >= 0.0 && rect.x + rect.w <= w && rect.y + rect.h <= h, "{name}: the highlighted button {rect:?} is not inside the window");
                // The bars' frame is a ring just outside the button's box: the middle of each side of it is blue,
                // and the ring stays inside the window.
                let t = (6.0 * h / 800.0).round() as i32;
                let (x0, y0, x1, y1) = (rect.x.round() as i32, rect.y.round() as i32, (rect.x + rect.w).round() as i32, (rect.y + rect.h).round() as i32);
                let (cx, cy) = ((x0 + x1) / 2, (y0 + y1) / 2);
                let wi = w as usize;
                assert!(x0 - t >= 0 && y0 - t >= 0 && x1 + t <= w as i32 && y1 + t <= h as i32, "{name}: the frame around {rect:?} runs off the window");
                for (side, x, y) in [("top", cx, y0 - t / 2), ("bottom", cx, y1 + t / 2), ("left", x0 - t / 2, cy), ("right", x1 + t / 2, cy)] {
                    assert!(is_blue(&px, wi, x, y), "{name}: the {side} of the frame is not blue at ({x}, {y}) for {rect:?}");
                }
            }
        }
    }
}

/// Pictures of the player after a failed load, for looking at: every look, big-screen mode on and off.
/// Saved as raw RGBA in the folder named by `BIG_SHOTS` (nothing is written without it).
#[test]
fn the_failed_player_boards() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let Ok(dir) = std::env::var("BIG_SHOTS") else { return };
    use manga_core::ui::modal_samples::SampleSetup;
    use manga_core::model::Look;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Classic, Look::Modern] {
        for big in [false, true] {
            let (w, h) = (1280.0f32, 800.0f32);
            let setup = SampleSetup { look, frosted: look == Look::Modern, ..big_setup(w, h) };
            let (db, mut st) = modal_sample(ModalKind::PlayerPanel, setup);
            st.close_modals_for_sample();
            let p = st.player.as_mut().unwrap();
            p.drawer_open = false;
            p.osd_visible = true;
            p.osd_until = u64::MAX / 2;
            p.error = Some("loading failed".into());
            p.playing = false;
            if big {
                st.settings.big_screen = true;
                st.big.on = true;
                st.big_press(PadButton::Pad(Dir::Down), NOW, &db);
            }
            st.fit_frame();
            let mut batch = Batch::new();
            for _ in 0..30 {
                st.advance_motion_ms(100.0);
                draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            }
            let px = gl.capture((w as u32, h as u32));
            std::fs::create_dir_all(&dir).unwrap();
            let name = format!("{}_{}", if look == Look::Classic { "classic" } else { "modern" }, if big { "big" } else { "normal" });
            std::fs::write(format!("{dir}/{name}.rgba"), &px).unwrap();
        }
    }
}
