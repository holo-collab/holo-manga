//! The reader and the video player in Classic: Modern's bars and panels in the same rectangles,
//! drawn square and flat in Classic's own colours. `CLASSIC_MEDIA_SHOTS=/path/prefix` saves each
//! state of both looks as raw RGBA (`prefix-<look>-<name>.rgba`, reader 780 x 1688, player 1688 x 780).

use manga_core::model::Look;
use manga_core::player::PlayerPanel;
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::media_screen_tests::{player_state, reader_state};

fn save(name: &str, px: &[u8]) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("CLASSIC_MEDIA_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

/// Draws the state to rest (Modern's bars take a few hundred ms to form) and returns the picture and
/// the shapes of the last frame.
pub(crate) fn rest(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, player: bool) -> (Vec<u8>, Vec<manga_draw::batch::Instance>) {
    let size = (st.width as u32, st.height as u32);
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..30 {
        st.advance_motion_ms(100.0);
        if player {
            let mut scene = Batch::new();
            let (w, h) = (st.width, st.height);
            scene.rect(Rect::new(0.0, 0.0, w, h), Rgba::hex(0x1B2330), 0.0);
            scene.rect(Rect::new(0.0, h - 300.0, w, 300.0), Rgba::hex(0x243041), 0.0);
            r.begin_frame();
            r.draw_layer(gl, &mut scene, (size.0 as i32, size.1 as i32), true);
        }
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
    }
    (px, batch.instances().to_vec())
}

/// Every reader and player state the bars have: (name, state).
pub(crate) fn media_states(gl: &Gl, pages: &mut PagePass, look: Look) -> Vec<(&'static str, AppState, bool)> {
    let mut out = Vec::new();
    out.push(("reader", reader_state(look, true, true, gl, pages), false));
    let mut s = reader_state(look, true, true, gl, pages);
    s.reader.as_mut().unwrap().hud_visible = false;
    out.push(("reader-hidden", s, false));
    let mut s = reader_state(look, true, true, gl, pages);
    s.open_reader_settings();
    out.push(("reader-sheet", s, false));
    let mut s = reader_state(look, true, true, gl, pages);
    s.open_jump_list();
    out.push(("reader-chapters", s, false));
    let mut s = player_state(look, false, None, false);
    s.open_jump_list();
    out.push(("player-episodes", s, true));
    out.push(("player", player_state(look, true, None, false), true));
    out.push(("player-nointro", player_state(look, false, None, false), true));
    out.push(("player-drawer", player_state(look, false, Some(PlayerPanel::Menu), false), true));
    out.push(("player-drawer-quality", player_state(look, false, Some(PlayerPanel::Quality), false), true));
    out.push(("player-drawer-episodes", player_state(look, false, Some(PlayerPanel::Episodes), false), true));
    out.push(("player-error", player_state(look, false, None, true), true));
    out
}

#[test]
fn pictures_of_the_reader_and_player_in_both_looks() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        let tag = if look == Look::Classic { "classic" } else { "modern" };
        for (name, mut st, player) in media_states(&gl, &mut pages, look) {
            let (px, _) = rest(&gl, &mut r, &mut pages, &mut st, player);
            save(&format!("{tag}-{name}"), &px);
        }
    }
}

#[test]
fn classics_reader_and_player_have_no_rounded_glass_or_shadowed_part() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (name, mut st, player) in media_states(&gl, &mut pages, Look::Classic) {
        let (_, shapes) = rest(&gl, &mut r, &mut pages, &mut st, player);
        let bad = crate::classic_layout_screen_tests::bad_shapes(&shapes, st.density);
        assert!(bad.is_empty(), "{name}: {} parts Classic must not draw: {:?}", bad.len(), &bad[..bad.len().min(6)]);
        assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "{name}: Classic asks for a backdrop pass");
    }
    // The same check finds Modern's rounded and glass parts, so it cannot pass by looking at nothing.
    let mut m = reader_state(Look::Modern, true, true, &gl, &mut pages);
    let (_, shapes) = rest(&gl, &mut r, &mut pages, &mut m, false);
    assert!(!crate::classic_layout_screen_tests::bad_shapes(&shapes, m.density).is_empty(), "Modern's reader bars have rounded or glass parts");
}
