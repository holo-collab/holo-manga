//! The window's icon: the phone app's launcher picture, drawn from its rectangles.

/// The rectangles of the 108-unit launcher picture, back to front: (x, y, w, h, colour).
const SHAPES: &[(u32, u32, u32, u32, u32)] = &[
    (0, 0, 108, 108, 0x141414),
    (24, 22, 60, 64, 0x33B5E5),
    (29, 27, 23, 54, 0x161616),
    (56, 27, 23, 54, 0x161616),
    (33, 34, 15, 4, 0x33B5E5),
    (33, 43, 15, 4, 0x33B5E5),
    (33, 52, 10, 4, 0x33B5E5),
    (60, 34, 15, 22, 0x33B5E5),
    (60, 61, 15, 4, 0x33B5E5),
];

/// The icon as RGBA pixels, `size` by `size`.
pub fn rgba(size: u32) -> Vec<u8> {
    let mut px = vec![255; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            // The middle of this pixel, in the picture's 108 units.
            let (ux, uy) = ((x as f32 + 0.5) * 108.0 / size as f32, (y as f32 + 0.5) * 108.0 / size as f32);
            let colour = SHAPES
                .iter()
                .rev()
                .find(|&&(sx, sy, w, h, _)| ux >= sx as f32 && ux < (sx + w) as f32 && uy >= sy as f32 && uy < (sy + h) as f32)
                .map_or(0x141414, |s| s.4);
            let i = ((y * size + x) * 4) as usize;
            px[i..i + 3].copy_from_slice(&[(colour >> 16) as u8, (colour >> 8) as u8, colour as u8]);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    fn at(px: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    }

    #[test]
    fn the_icon_is_the_blue_book_on_dark_grey() {
        let px = super::rgba(108);
        assert_eq!(px.len(), 108 * 108 * 4);
        assert_eq!(at(&px, 108, 2, 2), [0x14, 0x14, 0x14, 255], "the background");
        assert_eq!(at(&px, 108, 25, 50), [0x33, 0xB5, 0xE5, 255], "the cover's edge");
        assert_eq!(at(&px, 108, 40, 70), [0x16, 0x16, 0x16, 255], "the left page");
        assert_eq!(at(&px, 108, 67, 45), [0x33, 0xB5, 0xE5, 255], "the picture on the right page");
    }

    #[test]
    fn a_smaller_icon_keeps_the_same_picture() {
        let px = super::rgba(54);
        assert_eq!(at(&px, 54, 1, 1), [0x14, 0x14, 0x14, 255]);
        assert_eq!(at(&px, 54, 33, 22), [0x33, 0xB5, 0xE5, 255]);
    }
}
