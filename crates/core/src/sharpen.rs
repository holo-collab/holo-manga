//! Sharpening a downloaded chapter once, after it downloads: each page goes through the
//! 4x upscaler, is shrunk to 2x and saved as JPEG in place of the original, so reading it
//! later needs no upscaling at all.

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use std::path::Path;

/// Written into a chapter's folder once all its pages are sharpened.
pub const MARKER: &str = ".sharpened";
/// Pages this large on either side are left as they are: already sharp on a phone screen.
pub const LARGE_SIDE: u32 = 2600;
const JPEG_QUALITY: u8 = 90;

/// The chapter in `dir` was sharpened when it downloaded, so the reader need not upscale it.
pub fn is_sharpened(dir: &Path) -> bool {
    dir.join(MARKER).is_file()
}

/// Sharpens every page in `dir` with `upscale` (a 4x upscaler), saving each at 2x the
/// original size as `<name>.jpg` in place of the original. Returns the pages changed.
/// On a failure the pages done so far stay sharpened, the rest stay as they were, and the
/// chapter is not marked, so it reads normally either way.
pub fn sharpen_folder(
    dir: &Path,
    upscale: &mut dyn FnMut(u32, u32, &[u8]) -> Option<(u32, u32, Vec<u8>)>,
) -> Result<usize, String> {
    if is_sharpened(dir) {
        return Ok(0);
    }
    let mut done = 0;
    for page in crate::local::list_local_pages(dir) {
        let path = Path::new(&page.url);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let img = image::open(path).map_err(|e| format!("{name}: {e}"))?.to_rgba8();
        let (w, h) = img.dimensions();
        if w.max(h) >= LARGE_SIDE {
            continue;
        }
        let (bw, bh, big) = upscale(w, h, img.as_raw()).ok_or_else(|| format!("{name}: the upscaler gave no picture"))?;
        let big = image::RgbaImage::from_raw(bw, bh, big).ok_or_else(|| format!("{name}: the upscaler gave a wrong size"))?;
        let out = image::imageops::resize(&big, w * 2, h * 2, FilterType::Triangle);
        write_jpeg(&out, &path.with_extension("jpg.part")).map_err(|e| format!("{name}: {e}"))?;
        let dst = path.with_extension("jpg");
        std::fs::rename(path.with_extension("jpg.part"), &dst).map_err(|e| format!("{name}: {e}"))?;
        if dst != path {
            let _ = std::fs::remove_file(path);
        }
        done += 1;
    }
    std::fs::write(dir.join(MARKER), b"2x\n").map_err(|e| e.to_string())?;
    Ok(done)
}

/// Black-and-white pages are saved as grey JPEGs, a third of the size of colour ones.
fn write_jpeg(img: &image::RgbaImage, path: &Path) -> Result<(), String> {
    let gray = img.pixels().all(|p| p[0].abs_diff(p[1]) <= 3 && p[1].abs_diff(p[2]) <= 3);
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = JpegEncoder::new_with_quality(std::io::BufWriter::new(file), JPEG_QUALITY);
    let r = if gray {
        let l = image::GrayImage::from_fn(img.width(), img.height(), |x, y| image::Luma([img.get_pixel(x, y)[1]]));
        enc.encode_image(&l)
    } else {
        enc.encode_image(&image::DynamicImage::ImageRgba8(img.clone()).to_rgb8())
    };
    r.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("sharpen-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_page(dir: &Path, name: &str, w: u32, h: u32) {
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            let v = if (x / 4 + y / 4) % 2 == 0 { 20 } else { 230 };
            image::Rgb([v, v, v])
        });
        img.save(dir.join(name)).unwrap();
    }

    /// Stands in for the model: a plain 4x enlarge.
    fn fake_4x(w: u32, h: u32, rgba: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
        let src = image::RgbaImage::from_raw(w, h, rgba.to_vec())?;
        let big = image::imageops::resize(&src, w * 4, h * 4, image::imageops::FilterType::Nearest);
        Some((w * 4, h * 4, big.into_raw()))
    }

    #[test]
    fn each_page_is_replaced_by_a_2x_jpeg_and_the_chapter_is_marked() {
        let dir = temp_dir("replace");
        write_page(&dir, "001.png", 40, 60);
        write_page(&dir, "002.webp", 30, 50);
        std::fs::write(dir.join("ComicInfo.xml"), "<x/>").unwrap();

        let done = sharpen_folder(&dir, &mut fake_4x).unwrap();

        assert_eq!(done, 2);
        assert!(!dir.join("001.png").exists() && !dir.join("002.webp").exists());
        assert_eq!(image::image_dimensions(dir.join("001.jpg")).unwrap(), (80, 120));
        assert_eq!(image::image_dimensions(dir.join("002.jpg")).unwrap(), (60, 100));
        assert!(dir.join("ComicInfo.xml").exists(), "other files are left alone");
        assert!(is_sharpened(&dir));
        let names: Vec<String> = crate::local::list_local_pages(&dir).iter().map(|p| p.url.clone()).collect();
        assert_eq!(names.len(), 2, "the marker is not taken for a page: {names:?}");
    }

    #[test]
    fn pages_that_are_already_large_are_kept_as_they_are() {
        let dir = temp_dir("large");
        write_page(&dir, "001.png", 1800, 2700);
        let mut calls = 0;
        let done = sharpen_folder(&dir, &mut |w, h, rgba: &[u8]| {
            calls += 1;
            fake_4x(w, h, rgba)
        })
        .unwrap();
        assert_eq!((done, calls), (0, 0));
        assert!(dir.join("001.png").exists());
        assert!(is_sharpened(&dir));
    }

    #[test]
    fn a_failed_upscale_stops_and_leaves_the_rest_readable() {
        let dir = temp_dir("fail");
        write_page(&dir, "001.png", 40, 60);
        write_page(&dir, "002.png", 40, 60);
        let mut n = 0;
        let err = sharpen_folder(&dir, &mut |w, h, rgba: &[u8]| {
            n += 1;
            if n == 2 { None } else { fake_4x(w, h, rgba) }
        })
        .unwrap_err();
        assert!(err.contains("002"), "{err}");
        assert!(dir.join("001.jpg").exists() && dir.join("002.png").exists());
        assert!(!is_sharpened(&dir));
        assert_eq!(crate::local::list_local_pages(&dir).len(), 2);
    }

    #[test]
    fn sharpening_again_skips_a_marked_chapter() {
        let dir = temp_dir("again");
        write_page(&dir, "001.png", 40, 60);
        sharpen_folder(&dir, &mut fake_4x).unwrap();
        let mut calls = 0;
        let done = sharpen_folder(&dir, &mut |w, h, rgba: &[u8]| {
            calls += 1;
            fake_4x(w, h, rgba)
        })
        .unwrap();
        assert_eq!((done, calls), (0, 0));
        assert_eq!(image::image_dimensions(dir.join("001.jpg")).unwrap(), (80, 120));
    }
}
