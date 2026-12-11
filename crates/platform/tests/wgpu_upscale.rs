//! The video upscalers the app runs itself on the graphics chip (the Mac's player has no
//! other way to run FSR or NIS): `cargo test -p manga-platform --features wgpu`.
//! Each test enlarges a small known picture and checks the pixels that come out.
//! Needs a graphics card (or a software one); without one the tests say so and pass.
#![cfg(feature = "wgpu")]

use manga_draw::Rect;
use manga_platform::gpu::{self, Gl, PageDraw, Upscaler, VideoUpscale};
use manga_platform::page_pass::PagePass;

fn gl() -> Option<Gl> {
    let gl = Gl::headless();
    if gl.is_none() {
        eprintln!("no graphics card: skipped");
    }
    gl
}

/// A picture `w` x `h` from a function of (x, y) giving RGB.
fn picture(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let [r, g, b] = f(x, y);
            out.extend_from_slice(&[r, g, b, 255]);
        }
    }
    out
}

/// Enlarges `rgba` (w x h) to `to` with `how` (None: plain smoothing) and reads it back.
fn enlarge(gl: &Gl, rgba: &[u8], (w, h): (u32, u32), to: (u32, u32), how: Option<Upscaler>) -> Vec<u8> {
    let src = gpu::frame_tile(gl, w, h);
    gpu::write_frame(gl, &src, w, h, rgba);
    let mut up = VideoUpscale::new(gl);
    let tile = match how {
        Some(how) => up.run(gl, &src, (w, h), to, how),
        None => &src,
    };
    gl.begin_frame();
    PageDraw::new(gl).draw(gl, to, &[(tile, Rect::new(0.0, 0.0, to.0 as f32, to.1 as f32))], 1.0);
    gl.capture(to)
}

fn px(p: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * w + x) * 4) as usize;
    [p[i], p[i + 1], p[i + 2]]
}

/// How grey row `y` is in total: each pixel's distance from black or white, whichever
/// is nearer. A crisp black-and-white edge scores low, a soft one high (FSR only: NIS's
/// six-step filter leaves faint ripples that count too).
fn greyness(p: &[u8], w: u32, y: u32) -> u32 {
    (0..w).map(|x| px(p, w, x, y)[1]).map(|v| v.min(255 - v) as u32).sum()
}

/// FSR, NIS and Apple's MetalFX (the real one on a Mac, FSR elsewhere).
const BOTH: [Upscaler; 3] = [Upscaler::Fsr, Upscaler::Nis, Upscaler::MetalFx];

#[test]
fn a_flat_colour_stays_flat() {
    let Some(gl) = gl() else { return };
    let src = picture(40, 24, |_, _| [100, 150, 200]);
    for how in BOTH {
        let out = enlarge(&gl, &src, (40, 24), (100, 60), Some(how));
        assert_eq!(out.len(), 100 * 60 * 4, "{how:?}: the asked size");
        for y in 0..60 {
            for x in 0..100 {
                let [r, g, b] = px(&out, 100, x, y);
                assert!(r.abs_diff(100) <= 2 && g.abs_diff(150) <= 2 && b.abs_diff(200) <= 2, "{how:?} at {x},{y}: {r},{g},{b}");
            }
        }
    }
}

#[test]
fn a_dot_lands_where_it_was() {
    let Some(gl) = gl() else { return };
    // One white pixel at (10, 6) of 32 x 20, doubled: its middle is at (21, 13).
    let src = picture(32, 20, |x, y| if (x, y) == (10, 6) { [255; 3] } else { [0; 3] });
    for how in BOTH {
        let out = enlarge(&gl, &src, (32, 20), (64, 40), Some(how));
        let (mut best, mut at) = (0u32, (0, 0));
        for y in 0..40 {
            for x in 0..64 {
                let [r, g, b] = px(&out, 64, x, y);
                let v = r as u32 + g as u32 + b as u32;
                if v > best {
                    (best, at) = (v, (x, y));
                }
            }
        }
        assert!(best > 300, "{how:?}: the dot is still there");
        assert!((20..=21).contains(&at.0) && (12..=13).contains(&at.1), "{how:?}: brightest at {at:?}");
    }
}

#[test]
fn an_edge_stays_sharper_than_plain_smoothing() {
    let Some(gl) = gl() else { return };
    // Black left half, white right half, doubled in size: the edge falls between output
    // pixels 23 and 24, which plain smoothing leaves at 64 and 191.
    let src = picture(24, 8, |x, _| if x < 12 { [0; 3] } else { [255; 3] });
    let plain = enlarge(&gl, &src, (24, 8), (48, 16), None);
    let (p23, p24) = (px(&plain, 48, 23, 8)[1], px(&plain, 48, 24, 8)[1]);
    for how in BOTH {
        let out = enlarge(&gl, &src, (24, 8), (48, 16), Some(how));
        let row: Vec<u8> = (0..48).map(|x| px(&out, 48, x, 8)[1]).collect();
        assert!(row[23] < p23 && row[24] > p24, "{how:?}: a steeper edge than plain smoothing's {p23}, {p24}: {:?}", &row[18..30]);
        for (x, &v) in row.iter().enumerate().filter(|(x, _)| !(23..=24).contains(x)) {
            let side = if x < 24 { v } else { 255 - v };
            assert!(side <= 12, "{how:?}: only faint ripples beside the edge, {v} at {x}");
        }
    }
}

#[test]
fn a_gradient_comes_out_in_order() {
    let Some(gl) = gl() else { return };
    // A smooth left-to-right ramp: enlarged, it still rises steadily, close to plain smoothing.
    let src = picture(32, 8, |x, _| [(x * 8) as u8; 3]);
    let plain = enlarge(&gl, &src, (32, 8), (80, 20), None);
    for how in BOTH {
        let out = enlarge(&gl, &src, (32, 8), (80, 20), Some(how));
        for x in 6..74 {
            let (a, b) = (px(&out, 80, x, 10)[1], px(&plain, 80, x, 10)[1]);
            assert!(a.abs_diff(b) <= 12, "{how:?} at {x}: {a}, plain {b}");
        }
    }
}

#[test]
fn the_video_is_drawn_through_the_upscaler_once_one_is_chosen() {
    let Some(gl) = gl() else { return };
    let src = picture(24, 8, |x, _| if x < 12 { [0; 3] } else { [255; 3] });
    let draw = |pass: &mut PagePass| {
        gl.begin_frame();
        assert!(pass.draw(&gl, (48, 16), "video", Rect::new(0.0, 0.0, 48.0, 16.0), 1.0));
        gl.capture((48, 16))
    };
    let mut pass = PagePass::new(&gl);
    pass.video_frame(&gl, "video", 24, 8, &src);
    let soft = greyness(&draw(&mut pass), 48, 8);
    pass.set_video_upscaler(Some(Upscaler::Fsr));
    let sharp = greyness(&draw(&mut pass), 48, 8);
    assert!(sharp < soft * 3 / 4, "greyness with FSR {sharp}, without {soft}");
    assert_eq!(greyness(&draw(&mut pass), 48, 8), sharp, "drawn again, the same picture");
    // A new frame is enlarged again: the picture follows the video.
    pass.video_frame(&gl, "video", 24, 8, &picture(24, 8, |_, _| [200, 10, 10]));
    assert_eq!(px(&draw(&mut pass), 48, 24, 8), [200, 10, 10]);
    pass.set_video_upscaler(None);
    assert_eq!(px(&draw(&mut pass), 48, 24, 8), [200, 10, 10], "drawn plainly again");
}


#[test]
#[cfg(not(target_os = "macos"))]
fn metalfx_and_apple_ai_fall_back_to_fsr_away_from_a_mac() {
    let Some(gl) = gl() else { return };
    let src = picture(24, 8, |x, y| [(x * 10) as u8, (y * 30) as u8, 128]);
    let fsr = enlarge(&gl, &src, (24, 8), (48, 16), Some(Upscaler::Fsr));
    let mfx = enlarge(&gl, &src, (24, 8), (48, 16), Some(Upscaler::MetalFx));
    let ai = enlarge(&gl, &src, (24, 8), (48, 16), Some(Upscaler::AppleAi));
    assert_eq!(fsr, mfx);
    assert_eq!(fsr, ai);
}
