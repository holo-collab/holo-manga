//! The HDR window: the app is drawn as usual with a hole where the video goes, then copied
//! into an HDR10 picture with the HDR video in the hole: `cargo test -p manga-platform
//! --features wgpu --test wgpu_hdr -- --test-threads=1`.
//! Needs a graphics card (or a software one); without one the tests say so and pass.
#![cfg(feature = "wgpu")]

use manga_draw::Rect;
use manga_platform::gpu::{self, Gl, HdrOut, PageDraw};

fn gl() -> Option<Gl> {
    let gl = Gl::headless();
    if gl.is_none() {
        eprintln!("no graphics card: skipped");
    }
    gl
}

// The PQ curve, as HDR10 screens read it.
const M1: f64 = 2610.0 / 16384.0;
const M2: f64 = 2523.0 / 4096.0 * 128.0;
const C1: f64 = 3424.0 / 4096.0;
const C2: f64 = 2413.0 / 4096.0 * 32.0;
const C3: f64 = 2392.0 / 4096.0 * 32.0;

/// Brightness in nits to a 10-bit PQ code.
fn pq(nits: f64) -> u32 {
    let y = (nits / 10000.0).powf(M1);
    (((C1 + C2 * y) / (1.0 + C3 * y)).powf(M2) * 1023.0).round() as u32
}

/// A 10-bit PQ code to nits.
fn nits(code: u32) -> f64 {
    let p = (code as f64 / 1023.0).powf(1.0 / M2);
    10000.0 * ((p - C1).max(0.0) / (C2 - C3 * p)).powf(1.0 / M1)
}

/// One packed HDR10 word: red, green, blue codes from the lowest bits up, alpha on top.
fn word(r: u32, g: u32, b: u32) -> [u8; 4] {
    (r | g << 10 | b << 20 | 3 << 30).to_le_bytes()
}

fn rgb(w: u32) -> [u32; 3] {
    [w & 1023, (w >> 10) & 1023, (w >> 20) & 1023]
}

/// A flat RGBA picture.
fn flat(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
    px.repeat((w * h) as usize)
}

/// An HDR video frame of one colour, as the player hands it over.
fn hdr_frame(gl: &Gl, w: u32, h: u32, code: [u32; 3]) -> gpu::HdrFrame {
    let f = gpu::HdrFrame::new(gl, w, h);
    f.write(gl, &word(code[0], code[1], code[2]).repeat((w * h) as usize));
    f
}

/// What was recorded this frame, copied into an HDR10 picture `size` big and read back.
fn present(gl: &Gl, size: (u32, u32), video: Option<(&gpu::HdrFrame, Rect)>, white: f32) -> Vec<u32> {
    let out = gl.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgb10a2Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut hdr = HdrOut::new(gl, wgpu::TextureFormat::Rgb10a2Unorm);
    let canvas = hdr.canvas(gl, size);
    gl.finish(&canvas, size);
    hdr.present(gl, &out.create_view(&Default::default()), size, video, white);
    let row = (size.0 * 4).div_ceil(256) * 256;
    let buf = gl.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * size.1) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gl.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        out.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(size.1) } },
        wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
    );
    gl.queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = gl.device.poll(wgpu::PollType::wait_indefinitely());
    let data = buf.slice(..).get_mapped_range().map(|v| v.to_vec()).unwrap();
    let mut words = Vec::new();
    for y in 0..size.1 as usize {
        for x in 0..size.0 as usize {
            let i = y * row as usize + x * 4;
            words.push(u32::from_le_bytes(data[i..i + 4].try_into().unwrap()));
        }
    }
    words
}

/// Draws a flat RGBA picture over `r`, with `alpha` (1 for solid).
fn paint(gl: &Gl, size: (u32, u32), r: Rect, px: [u8; 4], alpha: f32) {
    let tile = gpu::page_tile(gl, 4, 4, &flat(4, 4, px));
    PageDraw::new(gl).draw(gl, size, &[(&tile, r)], alpha);
}

#[test]
fn the_apps_white_shows_at_the_screens_white_and_black_stays_black() {
    let Some(gl) = gl() else { return };
    let size = (32, 16);
    gl.begin_frame();
    paint(&gl, size, Rect::new(0.0, 0.0, 16.0, 16.0), [255, 255, 255, 255], 1.0);
    paint(&gl, size, Rect::new(16.0, 0.0, 16.0, 16.0), [0, 0, 0, 255], 1.0);
    let out = present(&gl, size, None, 203.0);
    let white = pq(203.0);
    for c in rgb(out[8 * 32 + 4]) {
        assert!(c.abs_diff(white) <= 2, "white at 203 nits is code {white}, got {c}");
    }
    assert_eq!(rgb(out[8 * 32 + 24]), [0, 0, 0], "black");
}

#[test]
fn the_screens_white_level_moves_the_apps_white() {
    let Some(gl) = gl() else { return };
    let size = (8, 8);
    gl.begin_frame();
    paint(&gl, size, Rect::new(0.0, 0.0, 8.0, 8.0), [255, 255, 255, 255], 1.0);
    let out = present(&gl, size, None, 400.0);
    assert!(rgb(out[0])[1].abs_diff(pq(400.0)) <= 2, "Windows' brighter SDR white: {:?}", rgb(out[0]));
}

#[test]
fn the_apps_colours_keep_their_look_in_the_wider_hdr_colours() {
    let Some(gl) = gl() else { return };
    let size = (8, 8);
    gl.begin_frame();
    paint(&gl, size, Rect::new(0.0, 0.0, 8.0, 8.0), [255, 0, 0, 255], 1.0);
    let [r, g, b] = rgb(present(&gl, size, None, 203.0)[0]);
    // sRGB's red is inside BT.2020's: mostly red with a little green and blue.
    let (rn, gn, bn) = (nits(r), nits(g), nits(b));
    assert!((rn - 0.6274 * 203.0).abs() < 4.0, "red {rn}");
    assert!((gn - 0.0691 * 203.0).abs() < 1.0, "green {gn}");
    assert!((bn - 0.0164 * 203.0).abs() < 0.5, "blue {bn}");
}

#[test]
fn the_video_shows_through_the_hole_untouched() {
    let Some(gl) = gl() else { return };
    let size = (32, 16);
    let video = hdr_frame(&gl, 8, 8, [800, 700, 600]);
    gl.begin_frame();
    paint(&gl, size, Rect::new(0.0, 0.0, 32.0, 16.0), [255, 255, 255, 255], 1.0);
    gl.hole(Rect::new(8.0, 4.0, 16.0, 8.0));
    let out = present(&gl, size, Some((&video, Rect::new(8.0, 4.0, 16.0, 8.0))), 203.0);
    let inside = rgb(out[8 * 32 + 16]);
    for (c, want) in inside.into_iter().zip([800, 700, 600]) {
        assert!(c.abs_diff(want) <= 1, "the video's own HDR codes: {inside:?}");
    }
    assert!(rgb(out[32 + 1])[0].abs_diff(pq(203.0)) <= 2, "the app around it: {:?}", rgb(out[33]));
}

#[test]
fn controls_over_the_video_mix_in_with_it() {
    let Some(gl) = gl() else { return };
    let size = (16, 16);
    let video = hdr_frame(&gl, 4, 4, [800, 800, 800]);
    let all = Rect::new(0.0, 0.0, 16.0, 16.0);
    gl.begin_frame();
    gl.hole(all);
    // Half-see-through black, like the shade behind the player's controls.
    paint(&gl, size, all, [0, 0, 0, 255], 0.5);
    let [r, _, _] = rgb(present(&gl, size, Some((&video, all)), 203.0)[8 * 16 + 8]);
    let want = nits(800) * 0.5;
    assert!((nits(r) - want).abs() / want < 0.03, "half the video's light: {} nits, wanted {want}", nits(r));
}

#[test]
fn the_player_screen_leaves_the_hole_where_an_hdr_frame_goes() {
    use manga_platform::page_pass::PagePass;
    let Some(gl) = gl() else { return };
    let size = (32, 16);
    let mut pass = PagePass::new(&gl);
    pass.hdr_frame(&gl, "video", 8, 4, &word(900, 500, 100).repeat(32));
    assert_eq!(pass.size("video"), Some((8, 4)), "the screen lays the video out by its size");
    gl.begin_frame();
    paint(&gl, size, Rect::new(0.0, 0.0, 32.0, 16.0), [255, 255, 255, 255], 1.0);
    let at = Rect::new(8.0, 4.0, 16.0, 8.0);
    assert!(pass.draw(&gl, size, "video", at, 1.0));
    let shown = pass.hdr_shown();
    assert_eq!(shown.map(|(_, r)| r), Some(at), "where it went this frame");
    let out = present(&gl, size, shown, 203.0);
    let inside = rgb(out[8 * 32 + 16]);
    assert!(inside[0].abs_diff(900) <= 1 && inside[2].abs_diff(100) <= 1, "{inside:?}");
    assert!(pass.hdr_shown().is_none(), "asked again: nothing new was drawn");
}

#[test]
fn an_ordinary_frame_after_an_hdr_one_draws_plainly_again() {
    use manga_platform::page_pass::PagePass;
    let Some(gl) = gl() else { return };
    let size = (16, 16);
    let mut pass = PagePass::new(&gl);
    pass.hdr_frame(&gl, "video", 4, 4, &word(900, 900, 900).repeat(16));
    pass.video_frame(&gl, "video", 4, 4, &flat(4, 4, [255, 0, 0, 255]));
    gl.begin_frame();
    assert!(pass.draw(&gl, size, "video", Rect::new(0.0, 0.0, 16.0, 16.0), 1.0));
    assert!(pass.hdr_shown().is_none());
    let px = gl.capture(size);
    assert_eq!(&px[(8 * 16 + 8) * 4..][..3], &[255, 0, 0], "the plain frame, red");
    pass.remove(&gl, "video");
    pass.hdr_frame(&gl, "video", 4, 4, &word(900, 900, 900).repeat(16));
    pass.remove(&gl, "video");
    assert_eq!(pass.size("video"), None, "gone when the video stops");
}
