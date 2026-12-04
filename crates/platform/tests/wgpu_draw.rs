//! The wgpu drawing (desktop) draws what the OpenGL one does. Each test draws into a
//! picture off screen and checks its pixels: `cargo test -p manga-platform --features wgpu`.
//! Needs a graphics card (or a software one); without one the tests say so and pass.
#![cfg(feature = "wgpu")]

use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::gpu::{self, Format, Gl, PageDraw, UiPass};

const S: (i32, i32) = (32, 32);

fn gl() -> Option<Gl> {
    let gl = Gl::headless();
    if gl.is_none() {
        eprintln!("no graphics card: skipped");
    }
    gl
}

fn at(px: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * S.0 as usize + x) * 4;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

fn atlases(gl: &Gl) -> (gpu::Texture, gpu::Texture) {
    (gpu::texture(gl, Format::Rgba8, (64, 64)), gpu::texture(gl, Format::R8, (64, 64)))
}

#[test]
fn a_rectangle_is_drawn_in_its_color_where_it_is() {
    let Some(gl) = gl() else { return };
    let (icons, glyphs) = atlases(&gl);
    let mut b = Batch::new();
    b.rect(Rect::new(4.0, 4.0, 8.0, 8.0), Rgba::hex(0xFF0000), 0.0);
    gl.begin_frame();
    UiPass::new(&gl).draw(&gl, &icons, &glyphs, b.instances(), S, false);
    let px = gl.capture((S.0 as u32, S.1 as u32));
    assert_eq!(at(&px, 8, 8), [255, 0, 0, 255]);
    assert_eq!(at(&px, 20, 20), [0, 0, 0, 255], "the rest stays black");
}

#[test]
fn clearing_wipes_what_was_drawn_before() {
    let Some(gl) = gl() else { return };
    let (icons, glyphs) = atlases(&gl);
    let mut b = Batch::new();
    b.rect(Rect::new(0.0, 0.0, 32.0, 32.0), Rgba::hex(0xFF0000), 0.0);
    let mut ui = UiPass::new(&gl);
    gl.begin_frame();
    ui.draw(&gl, &icons, &glyphs, b.instances(), S, false);
    gpu::clear(&gl, S);
    let px = gl.capture((32, 32));
    assert_eq!(at(&px, 16, 16), [0, 0, 0, 255]);
}

#[test]
fn an_icon_shows_its_pixels() {
    let Some(gl) = gl() else { return };
    let (icons, glyphs) = atlases(&gl);
    gpu::write(&gl, &icons, Format::Rgba8, 0, 0, 4, 4, &[0, 255, 0, 255].repeat(16));
    let mut b = Batch::new();
    b.image(Rect::new(0.0, 0.0, 16.0, 16.0), [0.0, 0.0, 4.0 / 64.0, 4.0 / 64.0], 0.0, 1.0);
    gl.begin_frame();
    UiPass::new(&gl).draw(&gl, &icons, &glyphs, b.instances(), S, false);
    let px = gl.capture((32, 32));
    assert_eq!(at(&px, 8, 8), [0, 255, 0, 255]);
}

#[test]
fn a_grown_atlas_keeps_its_pixels() {
    let Some(gl) = gl() else { return };
    let (mut icons, glyphs) = atlases(&gl);
    gpu::write(&gl, &icons, Format::Rgba8, 0, 0, 4, 4, &[0, 0, 255, 255].repeat(16));
    gpu::grow(&gl, &mut icons, Format::Rgba8, 64, 64, 128);
    let mut b = Batch::new();
    b.image(Rect::new(0.0, 0.0, 16.0, 16.0), [0.0, 0.0, 4.0 / 64.0, 4.0 / 128.0], 0.0, 1.0);
    gl.begin_frame();
    UiPass::new(&gl).draw(&gl, &icons, &glyphs, b.instances(), S, false);
    let px = gl.capture((32, 32));
    assert_eq!(at(&px, 8, 8), [0, 0, 255, 255]);
}

#[test]
fn a_page_is_drawn_shrunk_into_its_rectangle_and_things_drawn_later_go_on_top() {
    let Some(gl) = gl() else { return };
    let (icons, glyphs) = atlases(&gl);
    let page = gpu::page_tile(&gl, 64, 64, &[0, 0, 255, 255].repeat(64 * 64));
    let mut pages = PageDraw::new(&gl);
    let mut b = Batch::new();
    b.rect(Rect::new(0.0, 0.0, 4.0, 4.0), Rgba::hex(0xFFFFFF), 0.0);
    gl.begin_frame();
    pages.draw(&gl, (32, 32), &[(&page, Rect::new(0.0, 0.0, 16.0, 16.0))], 1.0);
    UiPass::new(&gl).draw(&gl, &icons, &glyphs, b.instances(), S, false);
    let px = gl.capture((32, 32));
    assert_eq!(at(&px, 8, 8), [0, 0, 255, 255], "the page, shrunk to a quarter");
    assert_eq!(at(&px, 24, 24), [0, 0, 0, 255], "outside the page's rectangle");
    assert_eq!(at(&px, 1, 1), [255, 255, 255, 255], "drawn after the page, so on top");
}

#[test]
fn a_video_frame_is_drawn_and_each_new_frame_replaces_it() {
    let Some(gl) = gl() else { return };
    let frame = gpu::frame_tile(&gl, 16, 16);
    let mut pages = PageDraw::new(&gl);
    for (rgba, name) in [([255, 0, 0, 255], "the first frame"), ([0, 255, 0, 255], "the next frame, written over it")] {
        gpu::write_frame(&gl, &frame, 16, 16, &rgba.repeat(16 * 16));
        gl.begin_frame();
        pages.draw(&gl, (32, 32), &[(&frame, Rect::new(0.0, 0.0, 32.0, 32.0))], 1.0);
        let px = gl.capture((32, 32));
        assert_eq!(at(&px, 16, 16), rgba, "{name}");
    }
}

/// Left half red, right half blue, then a frosted square over the middle.
fn draw_split_with_frost(gl: &Gl, with_frost: bool) -> Vec<u8> {
    let (icons, glyphs) = atlases(gl);
    let frost = Rect::new(8.0, 8.0, 16.0, 16.0);
    let mut ui = UiPass::new(gl);
    let mut b = Batch::new();
    b.rect(Rect::new(0.0, 0.0, 16.0, 32.0), Rgba::hex(0xFF0000), 0.0);
    b.rect(Rect::new(16.0, 0.0, 16.0, 32.0), Rgba::hex(0x0000FF), 0.0);
    gl.begin_frame();
    ui.draw(gl, &icons, &glyphs, b.instances(), S, false);
    if with_frost {
        ui.capture_backdrop(gl, S, &[frost], 8.0);
        let mut f = Batch::new();
        f.frost(frost, 0.0, Rgba::hex(0x000000).with_alpha(0.0));
        ui.draw(gl, &icons, &glyphs, f.instances(), S, false);
    }
    gl.capture((S.0 as u32, S.1 as u32))
}

#[test]
fn frost_blurs_what_was_drawn_under_it() {
    let Some(gl) = gl() else { return };
    let px = draw_split_with_frost(&gl, true);
    let c = at(&px, 16, 16);
    assert!(c[0] > 40 && c[2] > 40, "the red and the blue run together at the seam: {c:?}");
    assert_eq!(at(&px, 2, 2), [255, 0, 0, 255], "far from the frost stays pure red");
    assert_eq!(at(&px, 29, 29), [0, 0, 255, 255], "far from the frost stays pure blue");
}

#[test]
fn frost_outside_its_rect_changes_nothing() {
    let Some(gl) = gl() else { return };
    let plain = draw_split_with_frost(&gl, false);
    let frosted = draw_split_with_frost(&gl, true);
    let mut changed_inside = false;
    for y in 0..S.1 as usize {
        for x in 0..S.0 as usize {
            let inside = (8..24).contains(&x) && (8..24).contains(&y);
            if inside {
                changed_inside |= at(&plain, x, y) != at(&frosted, x, y);
            } else {
                assert_eq!(at(&plain, x, y), at(&frosted, x, y), "pixel {x},{y} is outside the frost");
            }
        }
    }
    assert!(changed_inside, "the frost does change what is inside it");
}

/// A frost that fades out downward (a header's edge over a scrolling page): blurred at the top,
/// the page as it is at the bottom.
#[test]
fn a_fading_frost_is_blurred_at_the_top_and_gone_at_the_bottom() {
    let Some(gl) = gl() else { return };
    let (icons, glyphs) = atlases(&gl);
    let region = Rect::new(0.0, 0.0, 32.0, 32.0);
    let mut ui = UiPass::new(&gl);
    let mut b = Batch::new();
    b.rect(Rect::new(0.0, 0.0, 16.0, 32.0), Rgba::hex(0xFF0000), 0.0);
    b.rect(Rect::new(16.0, 0.0, 16.0, 32.0), Rgba::hex(0x0000FF), 0.0);
    gl.begin_frame();
    ui.draw(&gl, &icons, &glyphs, b.instances(), S, false);
    ui.capture_backdrop(&gl, S, &[region], 8.0);
    let mut f = Batch::new();
    f.frost_fade(region, Rgba::hex(0x000000).with_alpha(0.0), 0.3);
    ui.draw(&gl, &icons, &glyphs, f.instances(), S, false);
    let px = gl.capture((S.0 as u32, S.1 as u32));
    let top = at(&px, 15, 1);
    assert!(top[0] > 40 && top[2] > 40, "blurred at the top: {top:?}");
    let bottom = at(&px, 15, 31);
    assert!(bottom[0] > 230 && bottom[2] < 25, "the page itself at the bottom: {bottom:?}");
}
