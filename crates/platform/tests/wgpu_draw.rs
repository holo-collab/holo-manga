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
