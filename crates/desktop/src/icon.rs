//! The app's icon: the brushed ホロ (Holo) mark inside a thin concentric circle, in Light
//! (black on white) and Dark (white on black) variants following the system theme.

const MARK_SIDE: usize = 256;
const MARK_RLE: &[u8] = include_bytes!("../assets/holo-mark.rle");

fn decode_mark() -> Vec<u8> {
    let total = MARK_SIDE * MARK_SIDE;
    let mut out = Vec::with_capacity(total);
    for pair in MARK_RLE.chunks_exact(2) {
        let count = pair[0] as usize;
        let val = pair[1];
        let take = count.min(total - out.len());
        out.resize(out.len() + take, val);
        if out.len() == total {
            break;
        }
    }
    out.resize(total, 0);
    out
}

fn sample_bilinear(mask: &[u8], u: f32, v: f32) -> f32 {
    let max = (MARK_SIDE - 1) as f32;
    let fx = (u * MARK_SIDE as f32 - 0.5).clamp(0.0, max);
    let fy = (v * MARK_SIDE as f32 - 0.5).clamp(0.0, max);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(MARK_SIDE - 1);
    let y1 = (y0 + 1).min(MARK_SIDE - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let g = |x: usize, y: usize| mask[y * MARK_SIDE + x] as f32 / 255.0;
    let top = g(x0, y0) * (1.0 - tx) + g(x1, y0) * tx;
    let bot = g(x0, y1) * (1.0 - tx) + g(x1, y1) * tx;
    top * (1.0 - ty) + bot * ty
}

fn render(dark: bool, size: u32, rounded: bool) -> Vec<u8> {
    if size == 0 {
        return Vec::new();
    }
    let mask = decode_mark();
    let mut px = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let half = s * 0.5;
    let r_mid = 0.449 * s;
    let half_stroke = (0.0048 * s).max(0.6);
    let corner_r = s * 0.225;
    let bg = if dark { 0.0f32 } else { 255.0f32 };
    let fg = if dark { 255.0f32 } else { 0.0f32 };

    for y in 0..size {
        let py = y as f32 + 0.5;
        let v = py / s;
        for x in 0..size {
            let px_x = x as f32 + 0.5;
            let bg_alpha = if rounded {
                let cx = px_x.clamp(corner_r, s - corner_r);
                let cy = py.clamp(corner_r, s - corner_r);
                let d = ((px_x - cx).powi(2) + (py - cy).powi(2)).sqrt();
                (corner_r - d + 0.5).clamp(0.0, 1.0)
            } else {
                1.0
            };
            if bg_alpha <= 0.0 {
                continue;
            }
            let dist = ((px_x - half).powi(2) + (py - half).powi(2)).sqrt();
            let ring = ((half_stroke + 0.6) - (dist - r_mid).abs()).clamp(0.0, 1.0);
            let glyph = sample_bilinear(&mask, px_x / s, v);
            let fg_mix = glyph.max(ring);
            let ch = (bg + (fg - bg) * fg_mix).round() as u8;
            let a = (bg_alpha * 255.0).round() as u8;
            let i = ((y * size + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[ch, ch, ch, a]);
        }
    }
    px
}

/// The rounded-squircle icon as RGBA pixels, `size` by `size`, for Light (`dark = false`)
/// or Dark (`dark = true`) system themes.
pub fn rgba_themed(dark: bool, size: u32) -> Vec<u8> {
    render(dark, size, true)
}

/// The full-bleed square icon (no rounded corners), `size` by `size`, for Light or Dark.
pub fn rgba_square(dark: bool, size: u32) -> Vec<u8> {
    render(dark, size, false)
}

/// The default static icon (Dark theme squircle) as RGBA pixels, `size` by `size`.
pub fn rgba(size: u32) -> Vec<u8> {
    rgba_themed(true, size)
}

#[cfg(test)]
mod tests {
    fn at(px: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    }

    #[test]
    fn dark_and_light_icons_have_expected_theme_colours() {
        let dark = super::rgba_themed(true, 108);
        let light = super::rgba_themed(false, 108);
        assert_eq!(dark.len(), 108 * 108 * 4);
        assert_eq!(light.len(), 108 * 108 * 4);

        // Transparent squircle corner.
        assert_eq!(at(&dark, 108, 0, 0)[3], 0);
        assert_eq!(at(&light, 108, 0, 0)[3], 0);

        // Background inside the circle/squircle near the top edge inside ring.
        assert_eq!(at(&dark, 108, 54, 14), [0, 0, 0, 255], "dark background");
        assert_eq!(at(&light, 108, 54, 14), [255, 255, 255, 255], "light background");

        // Top of concentric circle (r ~= 0.449 * 108 ~= 48.5 from 54 -> y ~= 5..6).
        let dark_ring = at(&dark, 108, 54, 5);
        let light_ring = at(&light, 108, 54, 5);
        assert!(dark_ring[0] > 180 && dark_ring[3] == 255, "dark ring: {dark_ring:?}");
        assert!(light_ring[0] < 75 && light_ring[3] == 255, "light ring: {light_ring:?}");

        // Stroke pixels exist inside the glyph band for both themes.
        let has_dark_glyph = (25..85).any(|x| at(&dark, 108, x, 54)[0] > 200);
        let has_light_glyph = (25..85).any(|x| at(&light, 108, x, 54)[0] < 55);
        assert!(has_dark_glyph);
        assert!(has_light_glyph);
    }

    #[test]
    fn a_smaller_icon_keeps_the_same_picture() {
        let px = super::rgba(54);
        assert_eq!(at(&px, 54, 0, 0)[3], 0);
        assert_eq!(at(&px, 54, 27, 7), [0, 0, 0, 255]);
        assert!((12..42).any(|x| at(&px, 54, x, 27)[0] > 200));
    }
}
