//! Enlarges a picture as the player shows a video frame with FSR, NIS or MetalFX: the app's own
//! upscaler, then drawn into a screen of the asked size, and saved:
//! `cargo run -p manga-platform --features wgpu --example upscale_png -- <fsr|nis|metalfx|plain> <in.png> <out.png> <W> <H>`
use manga_draw::Rect;
use manga_platform::gpu::{Gl, Upscaler};
use manga_platform::page_pass::PagePass;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let how = match a[1].as_str() {
        "fsr" => Some(Upscaler::Fsr),
        "nis" => Some(Upscaler::Nis),
        "metalfx" => Some(Upscaler::MetalFx),
        "apple_ai" => Some(Upscaler::AppleAi),
        _ => None,
    };
    let img = image::open(&a[2]).expect("a picture").to_rgba8();
    let (w, h) = img.dimensions();
    let to: (u32, u32) = (a[4].parse().unwrap(), a[5].parse().unwrap());
    let gl = Gl::headless().expect("a graphics card");
    let mut pass = PagePass::new(&gl);
    pass.set_video_upscaler(how);
    pass.video_frame(&gl, "video", w, h, img.as_raw());
    gl.begin_frame();
    pass.draw(&gl, to, "video", Rect::new(0.0, 0.0, to.0 as f32, to.1 as f32), 1.0);
    let px = gl.capture(to);
    image::RgbaImage::from_raw(to.0, to.1, px).unwrap().save(&a[3]).expect("saved");
}
