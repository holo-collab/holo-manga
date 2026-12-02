//! Enlarges a picture twice with RTX Video Super Resolution, 8-bit RGBA on the card:
//! `vsr_png <nvvfx libs dir> <in.png|jpg> <out.png> [quality 0-4]`
use holo_rtx_player::{cuda::Cuda, vfx::*};

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let cuda = Cuda::new()?;
    let vfx = std::sync::Arc::new(Vfx::open(std::path::Path::new(&a[1]))?);
    let img = image::open(&a[2]).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = img.dimensions();
    let (ow, oh) = (w * 2, h * 2);
    let sr = Effect::new(&vfx, "VideoSuperRes")?;
    sr.set_u32("QualityLevel", a.get(4).map_or(3, |q| q.parse().unwrap()))?;
    let inp = cuda.alloc((w * h * 4) as usize)?;
    cuda.upload(inp, img.as_raw())?;
    let out = cuda.alloc((ow * oh * 4) as usize)?;
    let mut src = vfx.image(w, h, (w * 4) as i32, inp, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?;
    let mut dst = vfx.image(ow, oh, (ow * 4) as i32, out, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?;
    sr.set_image("SrcImage0", &mut src)?;
    sr.set_image("DstImage0", &mut dst)?;
    sr.load()?;
    sr.run()?;
    cuda.synchronize()?;
    let t = std::time::Instant::now();
    for _ in 0..30 {
        sr.run()?;
    }
    cuda.synchronize()?;
    eprintln!("{w}x{h} -> {ow}x{oh}: {:.2} ms a frame", t.elapsed().as_secs_f64() * 1e3 / 30.0);
    let mut px = vec![0u8; (ow * oh * 4) as usize];
    cuda.download(&mut px, out)?;
    image::RgbaImage::from_raw(ow, oh, px).unwrap().save(&a[3]).map_err(|e| e.to_string())?;
    Ok(())
}
