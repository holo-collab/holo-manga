//! Turns an ordinary picture into HDR10 with NVIDIA RTX Video HDR (TrueHDR), to look at
//! what it does before the player uses it:
//! `truehdr_png <nvvfx libs dir> <in.png> <out.rgb10a2> [peak nits 400-2000]`
//! The output is the effect's own packed words as they come: a line "W H\n", then one
//! little-endian u32 a pixel (10-bit PQ red, green, blue from the lowest bits up, then 2
//! bits of alpha).
use holo_rtx_player::{cuda::Cuda, vfx::*};

/// NvCVImage's packed 10:10:10:2 layout and its 32-bit word type, after YUV444 and F64.
const NVCV_RGB10A2: i32 = 13;
const NVCV_P32: i32 = 11;

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let cuda = Cuda::new()?;
    let vfx = std::sync::Arc::new(Vfx::open(std::path::Path::new(&a[1]))?);
    let img = image::open(&a[2]).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = img.dimensions();
    let bytes = (w * h * 4) as usize;
    let (src, out) = (cuda.alloc(bytes)?, cuda.alloc(bytes)?);
    cuda.upload(src, img.as_raw())?;
    let hdr = Effect::new(&vfx, "TrueHDR")?;
    let mut i = vfx.image(w, h, (w * 4) as i32, src, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?;
    let mut o = vfx.image(w, h, (w * 4) as i32, out, NVCV_RGB10A2, NVCV_P32, NVCV_CHUNKY)?;
    hdr.set_image("SrcImage0", &mut i)?;
    hdr.set_image("DstImage0", &mut o)?;
    hdr.set_u32("Luminance", a.get(4).map_or(650, |n| n.parse().unwrap()))?;
    hdr.load()?;
    hdr.run()?;
    cuda.synchronize()?;
    let t = std::time::Instant::now();
    for _ in 0..10 {
        hdr.run()?;
    }
    cuda.synchronize()?;
    eprintln!("{w}x{h}: {:.2} ms a frame", t.elapsed().as_secs_f64() * 1e3 / 10.0);
    let mut px = vec![0u8; bytes];
    cuda.download(&mut px, out)?;
    let mut file = format!("{w} {h}\n").into_bytes();
    file.extend_from_slice(&px);
    std::fs::write(&a[3], file).map_err(|e| e.to_string())?;
    // NVIDIA's libraries can hang while shutting down on Windows: leave straight away.
    std::process::exit(0)
}
