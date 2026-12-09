//! Loading pages and turning pictures into model input.

use anyhow::{Context, Result};
use image::RgbImage;
use std::path::Path;

/// Read a page, whatever its name claims: chapters come with WebP pages named
/// `.png` and the other way about, so the bytes decide.
/// Pages narrower than this are read (and lettered) at a larger size: the detector finds almost
/// nothing on a small page (an 800-pixel strip gave 2 boxes where the same page at twice the size
/// gave 13), because its text is too few pixels tall.
pub const SMALL_PAGE_WIDTH: u32 = 1200;

/// What a page is enlarged by before it is read: 1 (not at all) for a page at least `SMALL_PAGE_WIDTH`
/// wide, else the whole number that brings it to about 1600 pixels across, at least 2 and at most 3.
pub fn small_page_factor(width: u32, height: u32) -> u32 {
    if width == 0 || height == 0 || width >= SMALL_PAGE_WIDTH {
        return 1;
    }
    1600u32.div_ceil(width).clamp(2, 3)
}

/// The page `k` times as large (smooth), for reading and lettering.
pub fn enlarged(im: &RgbImage, k: u32) -> RgbImage {
    if k <= 1 {
        return im.clone();
    }
    image::imageops::resize(im, im.width() * k, im.height() * k, image::imageops::FilterType::Lanczos3)
}

/// A lettered page brought back to the size the page came in.
pub fn shrunk_to(im: &RgbImage, width: u32, height: u32) -> RgbImage {
    if im.dimensions() == (width, height) {
        return im.clone();
    }
    image::imageops::resize(im, width, height, image::imageops::FilterType::Lanczos3)
}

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

/// Shrink by averaging, the way OpenCV's INTER_AREA does.
///
/// The weighting has to be fractional. Averaging whole source pixels is close
/// but not the same, and the difference was enough to push a balloon at 0.40
/// confidence below the 0.35 threshold and lose it.
pub fn area_resize(img: &RgbImage, nw: u32, nh: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    if nw >= w || nh >= h {
        return resize_linear(img, nw, nh);
    }
    let sx = w as f64 / nw as f64;
    let sy = h as f64 / nh as f64;
    let mut out = RgbImage::new(nw, nh);
    for oy in 0..nh {
        let fy0 = oy as f64 * sy;
        let fy1 = fy0 + sy;
        let y0 = fy0.floor() as u32;
        let y1 = (fy1.ceil() as u32).min(h);
        for ox in 0..nw {
            let fx0 = ox as f64 * sx;
            let fx1 = fx0 + sx;
            let x0 = fx0.floor() as u32;
            let x1 = (fx1.ceil() as u32).min(w);
            let (mut r, mut g, mut b, mut tot) = (0f64, 0f64, 0f64, 0f64);
            for y in y0..y1 {
                // how much of this row falls inside the destination pixel
                let wy = (fy1.min((y + 1) as f64) - fy0.max(y as f64)).max(0.0);
                if wy <= 0.0 {
                    continue;
                }
                for x in x0..x1 {
                    let wx = (fx1.min((x + 1) as f64) - fx0.max(x as f64)).max(0.0);
                    if wx <= 0.0 {
                        continue;
                    }
                    let a = wx * wy;
                    let p = img.get_pixel(x, y);
                    r += p[0] as f64 * a;
                    g += p[1] as f64 * a;
                    b += p[2] as f64 * a;
                    tot += a;
                }
            }
            let f = |v: f64| (v / tot).round().clamp(0.0, 255.0) as u8;
            out.put_pixel(ox, oy, image::Rgb([f(r), f(g), f(b)]));
        }
    }
    out
}

/// One brightness value per pixel, weighted the way OpenCV weighs red, green
/// and blue, so thresholds match the measurements.
pub fn gray(img: &RgbImage) -> Vec<u8> {
    img.pixels()
        .map(|p| ((p[0] as u32 * 4899 + p[1] as u32 * 9617 + p[2] as u32 * 1868 + (1 << 13)) >> 14) as u8)
        .collect()
}

#[cfg(test)]
mod small_page_tests {
    use super::*;

    #[test]
    fn only_pages_under_twelve_hundred_pixels_wide_are_enlarged() {
        assert_eq!(small_page_factor(800, 1127), 2, "a web strip: 1600 across");
        assert_eq!(small_page_factor(1000, 1400), 2);
        assert_eq!(small_page_factor(1199, 1700), 2);
        assert_eq!(small_page_factor(540, 760), 3, "very small: three times, not more");
        assert_eq!(small_page_factor(300, 400), 3);
        assert_eq!(small_page_factor(1200, 1700), 1, "a phone-sized page at its edge is left as it is");
        assert_eq!(small_page_factor(2894, 4093), 1, "a scanned page");
        assert_eq!(small_page_factor(0, 0), 1);
    }

    #[test]
    fn enlarged_and_back_is_the_same_size() {
        let im = RgbImage::from_pixel(80, 120, image::Rgb([200, 100, 50]));
        let big = enlarged(&im, 2);
        assert_eq!(big.dimensions(), (160, 240));
        assert_eq!(shrunk_to(&big, 80, 120).dimensions(), (80, 120));
        assert_eq!(enlarged(&im, 1).dimensions(), (80, 120));
    }
}
