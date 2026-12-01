//! Loading pages and turning pictures into model input.

use anyhow::{Context, Result};
use image::RgbImage;
use std::path::Path;

/// Read a page, whatever its name claims: chapters come with WebP pages named
/// `.png` and the other way about, so the bytes decide.
pub fn load(path: &Path) -> Result<RgbImage> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let img = image::load_from_memory(&bytes).with_context(|| format!("cannot read {}", path.display()))?;
    Ok(img.to_rgb8())
}

/// Split a picture into three planes of 0-to-1 numbers, the shape every one of
/// these models wants.
pub fn to_chw(img: &RgbImage) -> Vec<f32> {
    let (w, h) = (img.width(), img.height());
    let n = (w * h) as usize;
    let mut buf = vec![0f32; 3 * n];
    for (x, y, p) in img.enumerate_pixels() {
        let i = (y * w + x) as usize;
        buf[i] = p[0] as f32 / 255.0;
        buf[n + i] = p[1] as f32 / 255.0;
        buf[2 * n + i] = p[2] as f32 / 255.0;
    }
    buf
}

/// Resize the way OpenCV's `INTER_LINEAR` does: each output pixel samples the
/// four nearest source pixels, even when shrinking. The models were measured
/// with input prepared this way, so the app prepares it the same way.
pub fn resize_linear(img: &RgbImage, nw: u32, nh: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    let (sx, sy) = (w as f32 / nw as f32, h as f32 / nh as f32);
    let src = img.as_raw();
    let mut out = RgbImage::new(nw, nh);
    let dst: &mut [u8] = &mut out;
    let at = |x: u32, y: u32, c: usize| src[((y * w + x) * 3) as usize + c] as f32;
    for oy in 0..nh {
        let fy = ((oy as f32 + 0.5) * sy - 0.5).max(0.0);
        let y0 = (fy.floor() as u32).min(h - 1);
        let y1 = (y0 + 1).min(h - 1);
        let ty = fy - y0 as f32;
        for ox in 0..nw {
            let fx = ((ox as f32 + 0.5) * sx - 0.5).max(0.0);
            let x0 = (fx.floor() as u32).min(w - 1);
            let x1 = (x0 + 1).min(w - 1);
            let tx = fx - x0 as f32;
            for c in 0..3 {
                let top = at(x0, y0, c) * (1.0 - tx) + at(x1, y0, c) * tx;
                let bot = at(x0, y1, c) * (1.0 - tx) + at(x1, y1, c) * tx;
                dst[((oy * nw + ox) * 3) as usize + c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}
