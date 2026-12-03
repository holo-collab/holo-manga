//! Enlarges a picture with RTX Video Super Resolution, as pages are:
//! `vsr_png <nvvfx libs dir> <in.png|jpg> <out.png> [width height]`
use holo_rtx_player::page::{PageUpscaler, page_size};

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let mut up = PageUpscaler::open(std::path::Path::new(&a[1]))?;
    let img = image::open(&a[2]).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = img.dimensions();
    let (ow, oh) = match (a.get(4), a.get(5)) {
        (Some(x), Some(y)) => (x.parse().unwrap(), y.parse().unwrap()),
        _ => page_size(w, h),
    };
    let t = std::time::Instant::now();
    let px = up.upscale(w, h, img.as_raw(), ow, oh)?;
    eprintln!("{w}x{h} -> {ow}x{oh}: first page {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    let t = std::time::Instant::now();
    for _ in 0..5 {
        up.upscale(w, h, img.as_raw(), ow, oh)?;
    }
    eprintln!("then {:.1} ms a page, to and from the card included", t.elapsed().as_secs_f64() * 1e3 / 5.0);
    image::RgbaImage::from_raw(ow, oh, px).unwrap().save(&a[3]).map_err(|e| e.to_string())?;
    // NVIDIA's libraries can hang while shutting down on Windows: leave straight away.
    std::process::exit(0)
}
