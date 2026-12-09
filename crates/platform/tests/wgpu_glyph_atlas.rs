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

/// At the tallest size the least recently drawn letters make room, not all of them: a line drawn in
/// the last frame is still there (with no time to make letters) after the atlas has been repacked,
/// and every frame's own letters all arrive.
#[test]
fn at_the_tallest_size_the_oldest_letters_go_and_the_recent_ones_stay() {
    let Some((gl, mut r)) = renderer((256, 256)) else { return };
    r.set_glyph_atlas_max_h(512);
    let pinned = [("Library Updates History", 24.0)];
    let want_pinned = letters(&pinned);
    let mut made_ever = 0;
    for (i, sizes) in [[40.0, 30.0], [42.0, 32.0], [44.0, 34.0], [36.0, 46.0], [38.0, 28.0], [41.0, 33.0]].iter().enumerate() {
        let mut lines: Vec<(&str, f32)> = pinned.to_vec();
        lines.extend(sizes.iter().map(|em| (ALPHABET, *em)));
        let want = letters(&lines);
        made_ever += letters(&lines[1..]);
        let mut got = 0;
        for _ in 0..30 {
            got = glyphs_in(&frame(&gl, &mut r, &lines));
            if !r.wants_redraw() {
                break;
            }
        }
        assert_eq!(got, want, "set {i}: every letter arrives");
        // The line drawn in the last frame needs no new letter, however the atlas was repacked.
        let old = r.set_glyph_budget(Duration::ZERO);
        assert_eq!(glyphs_in(&frame(&gl, &mut r, &pinned)), want_pinned, "set {i}: the recent line stays");
        r.set_glyph_budget(old);
    }
    let stats = r.glyph_atlas_stats();
    assert_eq!(stats.size.1, 512, "grown to its limit");
    assert!(stats.letters < made_ever, "the oldest letters were let go ({} held of {made_ever} made)", stats.letters);
}

/// Growing the atlas changes no picture: a line looks the same before and after.
#[test]
fn growing_the_atlas_does_not_change_how_a_line_looks() {
    let Some((gl, mut r)) = renderer((256, 256)) else { return };
    let line = [("Hello atlas 123", 40.0)];
    let draw = |gl: &Gl, r: &mut Renderer, lines: &[(&str, f32)]| {
        let mut b = Batch::new();
        r.begin_frame();
        let mut y = 10.0;
        for (s, em) in lines {
            y += em * 1.2;
            r.text(gl, &mut b, s, 10.0, y, *em, 1.0e6, Rgba::hex(0xFFFFFF), Weight::Regular);
        }
        r.draw(gl, &b, (400, 200));
        gl.capture((400, 200))
    };
    let before = draw(&gl, &mut r, &line);
    assert!(before.iter().any(|&p| p > 200), "the line is drawn");
    let h0 = r.glyph_atlas_stats().size.1;
    let filler: Vec<(&str, f32)> = line.iter().copied().chain([90.0, 110.0, 130.0].iter().map(|em| (ALPHABET, *em))).collect();
    draw(&gl, &mut r, &filler);
    assert!(r.glyph_atlas_stats().size.1 > h0, "the atlas grew");
    let after = draw(&gl, &mut r, &line);
    assert_eq!(before, after, "the same pixels after the atlas grew");
}

/// A page kept from before the atlas grew (the one sliding away, a panel closing) is drawn later
/// from the same letters: it must look the same after the growth.
#[test]
fn a_batch_kept_from_before_the_atlas_grew_still_draws_right() {
    let Some((gl, mut r)) = renderer((256, 256)) else { return };
    let mut kept = Batch::new();
    r.begin_frame();
    r.text(&gl, &mut kept, "Hello atlas 123", 10.0, 50.0, 40.0, 1.0e6, Rgba::hex(0xFFFFFF), Weight::Regular);
    r.draw(&gl, &kept, (400, 200));
    let before = gl.capture((400, 200));
    assert!(before.iter().any(|&p| p > 200));
    let h0 = r.glyph_atlas_stats().size.1;
    frame(&gl, &mut r, &[(ALPHABET, 90.0), (ALPHABET, 110.0), (ALPHABET, 130.0)]);
    assert!(r.glyph_atlas_stats().size.1 > h0, "the atlas grew");
    r.begin_frame();
    r.draw(&gl, &kept, (400, 200));
    assert_eq!(before, gl.capture((400, 200)), "the kept page looks the same");
}

static GROW_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A chip that cannot make the atlas taller (the phone's copy through a framebuffer failing): the
/// renderer tries once, then stays at its size for good and repacks in place, so letters are still
/// all drawn and the line drawn last frame stays on screen.
#[test]
fn when_growing_fails_the_atlas_keeps_its_size_and_repacks_in_place() {
    let Some((gl, mut r)) = renderer((256, 256)) else { return };
    r.set_atlas_grower(|_, _, _, _, _, _| {
        GROW_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err("framebuffer status 0x8cdd".to_string())
    });
    let pinned = [("Library Updates History", 24.0)];
    let want_pinned = letters(&pinned);
    for (i, sizes) in [[24.0, 18.0], [26.0, 20.0], [25.0, 19.0], [23.0, 21.0], [22.0, 18.0]].iter().enumerate() {
        let mut lines: Vec<(&str, f32)> = pinned.to_vec();
        lines.extend(sizes.iter().map(|em| (ALPHABET, *em)));
        let want = letters(&lines);
        let mut got = 0;
        for _ in 0..30 {
            got = glyphs_in(&frame(&gl, &mut r, &lines));
            if !r.wants_redraw() {
                break;
            }
        }
        assert_eq!(got, want, "set {i}: every letter still arrives");
        let old = r.set_glyph_budget(Duration::ZERO);
        assert_eq!(glyphs_in(&frame(&gl, &mut r, &pinned)), want_pinned, "set {i}: the recent line stays");
        r.set_glyph_budget(old);
    }
    assert_eq!(r.glyph_atlas_stats().size, (256, 256), "it never got taller");
    assert_eq!(GROW_CALLS.load(std::sync::atomic::Ordering::SeqCst), 1, "growing was tried once and never again");
}
