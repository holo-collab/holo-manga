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
