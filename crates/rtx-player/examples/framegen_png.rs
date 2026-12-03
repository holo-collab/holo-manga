//! Makes the picture halfway between two frames with RTX Video Frame Generation:
//! `framegen_png <nvvfx libs dir> <a.png> <b.png> <out.png> [mode 0-2]`
use holo_rtx_player::{cuda::Cuda, vfx::*};

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let cuda = Cuda::new()?;
    let vfx = std::sync::Arc::new(Vfx::open(std::path::Path::new(&a[1]))?);
    let one = image::open(&a[2]).map_err(|e| e.to_string())?.to_rgba8();
    let two = image::open(&a[3]).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = one.dimensions();
    let bytes = (w * h * 4) as usize;
    let (p0, p1, out) = (cuda.alloc(bytes)?, cuda.alloc(bytes)?, cuda.alloc(bytes)?);
    cuda.upload(p0, one.as_raw())?;
    cuda.upload(p1, two.as_raw())?;
    let fg = Effect::new(&vfx, "VideoFrameGeneration")?;
    fg.set_u32("InputWidth", w)?;
    fg.set_u32("InputHeight", h)?;
    fg.set_u32("Mode", a.get(5).map_or(1, |m| m.parse().unwrap()))?;
    fg.set_u32("AutomaticShotChangeDetectionEnabled", 1)?;
    let mut i0 = vfx.image(w, h, (w * 4) as i32, p0, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?;
    let mut i1 = vfx.image(w, h, (w * 4) as i32, p1, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?;
    let mut o = vfx.image(w, h, (w * 4) as i32, out, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?;
    fg.set_image("SrcImage0", &mut i0)?;
    fg.set_image("SrcImage1", &mut i1)?;
    fg.set_image("DstImage0", &mut o)?;
    fg.load()?;
    fg.set_u32("FrameMultiplier", 0)?;
    fg.set_u32("ShotChange", 0)?;
    fg.set_f32("Timestep", 0.5)?;
    fg.run()?;
    cuda.synchronize()?;
    let t = std::time::Instant::now();
    for _ in 0..30 {
        fg.run()?;
    }
    cuda.synchronize()?;
    eprintln!("{w}x{h}: {:.2} ms a frame", t.elapsed().as_secs_f64() * 1e3 / 30.0);
    let mut px = vec![0u8; bytes];
    cuda.download(&mut px, out)?;
    image::RgbaImage::from_raw(w, h, px).unwrap().save(&a[4]).map_err(|e| e.to_string())?;
    // NVIDIA's libraries can hang while shutting down on Windows: leave straight away.
    std::process::exit(0)
}
