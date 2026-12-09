//! The letter atlas: when one frame needs more letters than it holds, every letter still gets
//! drawn, and text already on screen does not vanish while the atlas makes room.
//! `cargo test -p manga-platform --features wgpu --test wgpu_glyph_atlas`. Needs a graphics card
//! (or a software one); without one the tests say so and pass.
#![cfg(feature = "wgpu")]

use manga_draw::batch::{Batch, KIND_GLYPH};
use manga_draw::Rgba;
use manga_platform::fonts::Weight;
use manga_platform::gpu::Gl;
use manga_platform::render::{Renderer, RendererConfig};
use std::time::Duration;

const ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const SCREEN: (i32, i32) = (3840, 2160);

fn renderer(atlas: (u32, u32)) -> Option<(Gl, Renderer)> {
    let Some(gl) = Gl::headless() else {
        eprintln!("no graphics card: skipped");
        return None;
    };
    let mut r = Renderer::new(&gl, RendererConfig { image_atlas: (256, 256), image_atlas_max_h: 256, glyph_atlas: atlas });
    r.load_fonts();
    r.set_glyph_budget(Duration::from_secs(30));
    Some((gl, r))
}

fn glyphs_in(b: &Batch) -> usize {
    b.instances().iter().filter(|i| i.params[3] == KIND_GLYPH).count()
}

/// One frame: `lines` are (text, em px); each is drawn on its own row. Returns the batch.
fn frame(gl: &Gl, r: &mut Renderer, lines: &[(&str, f32)]) -> Batch {
    let mut b = Batch::new();
    r.begin_frame();
    let mut y = 10.0;
    for (s, em) in lines {
        y += em * 1.2;
        r.text(gl, &mut b, s, 10.0, y, *em, 1.0e6, Rgba::hex(0xFFFFFF), Weight::Regular);
    }
    r.draw(gl, &b, SCREEN);
    b
}

fn letters(lines: &[(&str, f32)]) -> usize {
    lines.iter().map(|(s, _)| s.chars().filter(|c| !c.is_whitespace()).count()).sum()
}

/// More letters in one frame than a 1024 by 1024 atlas holds (the same alphabet at eight sizes of
/// 60 to 160 px, as a 4K screen of big text asks): they all arrive, however many frames the
/// renderer asks for, and stay drawn.
#[test]
fn a_frame_needing_more_than_the_atlas_holds_still_draws_every_letter() {
    let Some((gl, mut r)) = renderer((1024, 1024)) else { return };
    let sizes = [60.0, 80.0, 100.0, 115.0, 130.0, 140.0, 150.0, 160.0];
    let lines: Vec<(&str, f32)> = sizes.iter().map(|em| (ALPHABET, *em)).collect();
    let want = letters(&lines);
    let mut drawn = 0;
    for _ in 0..60 {
        drawn = glyphs_in(&frame(&gl, &mut r, &lines));
        if !r.wants_redraw() {
            break;
        }
    }
    assert_eq!(drawn, want, "letters drawn once the renderer wants no more frames");
    // And the next frames draw them all straight away.
    for _ in 0..3 {
        assert_eq!(glyphs_in(&frame(&gl, &mut r, &lines)), want, "a settled frame draws every letter");
    }
}

/// Text already on screen is drawn in every frame while the atlas fills and makes room: with no
/// time left for new letters (budget nil), a line whose letters are all in the atlas still shows.
#[test]
fn text_on_screen_does_not_vanish_when_the_atlas_fills() {
    let Some((gl, mut r)) = renderer((256, 256)) else { return };
    let shown = [("Library Updates History", 24.0)];
    let want = letters(&shown);
    for _ in 0..3 {
        frame(&gl, &mut r, &shown);
    }
    assert_eq!(glyphs_in(&frame(&gl, &mut r, &shown)), want);
    // A frame of big filler overflows the 256 square atlas (budget unlimited: it is all made).
    let filler: Vec<(&str, f32)> = [90.0, 110.0, 130.0].iter().map(|em| (ALPHABET, *em)).collect();
    let mut both: Vec<(&str, f32)> = shown.to_vec();
    both.extend(filler.iter().copied());
    frame(&gl, &mut r, &both);
    // From here no new letter may be made in a frame, and the line must still be there each time.
    r.set_glyph_budget(Duration::ZERO);
    for n in 0..6 {
        let got = glyphs_in(&frame(&gl, &mut r, &shown));
        assert_eq!(got, want, "frame {n} after the atlas filled: the line on screen lost letters");
    }
}
