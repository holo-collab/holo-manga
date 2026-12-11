//! The Mac app's icon file (.icns): the Holo mark as a rounded square with the
//! margin the Mac's own icons have, at the sizes Finder and the Dock ask for.
//! `holo-desktop --write-icns <file>` writes it; tools/bundle-desktop.sh puts it in the app.

/// (type, side in pixels) of each picture in the file.
const SIZES: [(&[u8; 4], u32); 6] = [(b"ic07", 128), (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024), (b"ic11", 32), (b"ic12", 64)];

/// The icon, `size` by `size`: the picture in the middle 80%, corners rounded, clear around it.
pub fn rgba_themed(dark: bool, size: u32) -> Vec<u8> {
    let inner = (size as f32 * 0.8).round() as u32;
    let off = (size - inner) / 2;
    let pic = crate::icon::rgba_square(dark, inner);
    let radius = inner as f32 * 0.225;
    let mut px = vec![0u8; (size * size * 4) as usize];
    for y in 0..inner {
        for x in 0..inner {
            // Distance into a rounded corner, if this pixel is in one.
            let (cx, cy) = ((x as f32 + 0.5).clamp(radius, inner as f32 - radius), (y as f32 + 0.5).clamp(radius, inner as f32 - radius));
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let cover = (radius - d + 0.5).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let s = ((y * inner + x) * 4) as usize;
            let t = (((y + off) * size + x + off) * 4) as usize;
            px[t..t + 3].copy_from_slice(&pic[s..s + 3]);
            px[t + 3] = (cover * 255.0).round() as u8;
        }
    }
    px
}

/// The default static Mac icon (Dark theme).
pub fn rgba(size: u32) -> Vec<u8> {
    rgba_themed(true, size)
}

/// The whole .icns file.
pub fn icns() -> Vec<u8> {
    let mut body = Vec::new();
    for (kind, side) in SIZES {
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&rgba(side), side, side, image::ExtendedColorType::Rgba8)
            .expect("a picture in memory always encodes");
        body.extend_from_slice(kind);
        body.extend_from_slice(&(png.len() as u32 + 8).to_be_bytes());
        body.extend_from_slice(&png);
    }
    let mut out = b"icns".to_vec();
    out.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

use image::ImageEncoder as _;

#[cfg(test)]
mod tests {
    #[test]
    fn the_file_holds_every_size_as_a_picture() {
        let f = super::icns();
        assert_eq!(&f[..4], b"icns");
        assert_eq!(u32::from_be_bytes(f[4..8].try_into().unwrap()) as usize, f.len());
        let mut at = 8;
        let mut kinds = vec![];
        while at < f.len() {
            let len = u32::from_be_bytes(f[at + 4..at + 8].try_into().unwrap()) as usize;
            assert_eq!(&f[at + 8..at + 12], b"\x89PNG", "each entry is a PNG");
            kinds.push(String::from_utf8_lossy(&f[at..at + 4]).into_owned());
            at += len;
        }
        assert_eq!(at, f.len());
        assert_eq!(kinds, ["ic07", "ic08", "ic09", "ic10", "ic11", "ic12"]);
    }

    #[test]
    fn corners_and_margin_are_clear_and_the_middle_is_solid() {
        let px = super::rgba(100);
        let alpha = |x: usize, y: usize| px[(y * 100 + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0, "margin");
        assert_eq!(alpha(11, 11), 0, "rounded corner");
        assert_eq!(alpha(50, 50), 255);
        assert_eq!(alpha(50, 11), 255, "the top edge between the corners");
    }
}
