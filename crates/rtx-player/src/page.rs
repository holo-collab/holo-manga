//! Enlarges single pictures, such as manga pages, with RTX Video Super Resolution. The
//! effect is set up for one size at a time and kept while pages keep that size.

use crate::cuda::{Cuda, DevPtr};
use crate::vfx::{Effect, NVCV_CHUNKY, NVCV_RGBA, NVCV_U8, NvCVImage, Vfx};
use std::path::Path;
use std::sync::Arc;

struct Loaded {
    size: (u32, u32, u32, u32),
    effect: Effect,
    input: DevPtr,
    output: DevPtr,
    _images: Box<[NvCVImage; 2]>,
}

pub struct PageUpscaler {
    cuda: Cuda,
    vfx: Arc<Vfx>,
    loaded: Option<Loaded>,
}

/// The size a page is enlarged to: its long side made 4096 pixels, between twice and four
/// times its size, keeping its shape.
pub fn page_size(w: u32, h: u32) -> (u32, u32) {
    let s = (4096.0 / w.max(h).max(1) as f64).clamp(2.0, 4.0);
    (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1))
}

impl PageUpscaler {
    /// Opens NVIDIA's libraries from `libs`, on the card's main context made current here.
    pub fn open(libs: &Path) -> Result<PageUpscaler, String> {
        // The files first: a missing folder shouldn't wake the card.
        let vfx = Arc::new(Vfx::open(libs)?);
        let cuda = Cuda::new()?;
        Ok(PageUpscaler { cuda, vfx, loaded: None })
    }

    /// Enlarges a `w` x `h` RGBA picture to `ow` x `oh`.
    pub fn upscale(&mut self, w: u32, h: u32, rgba: &[u8], ow: u32, oh: u32) -> Result<Vec<u8>, String> {
        if rgba.len() < (w * h * 4) as usize {
            return Err("the picture is smaller than its size".into());
        }
        if self.loaded.as_ref().is_none_or(|l| l.size != (w, h, ow, oh)) {
            self.release();
            let input = self.cuda.alloc((w * h * 4) as usize)?;
            let output = self.cuda.alloc((ow * oh * 4) as usize)?;
            let effect = Effect::new(&self.vfx, "VideoSuperRes")?;
            effect.set_u32("QualityLevel", 4)?;
            let mut images = Box::new([
                self.vfx.image(w, h, (w * 4) as i32, input, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
                self.vfx.image(ow, oh, (ow * 4) as i32, output, NVCV_RGBA, NVCV_U8, NVCV_CHUNKY)?,
            ]);
            effect.set_image("SrcImage0", &mut images[0])?;
            effect.set_image("DstImage0", &mut images[1])?;
            // Kept even if loading fails, so its memory is given back.
            self.loaded = Some(Loaded { size: (w, h, ow, oh), effect, input, output, _images: images });
            self.loaded.as_ref().unwrap().effect.load()?;
        }
        let l = self.loaded.as_ref().unwrap();
        self.cuda.upload(l.input, &rgba[..(w * h * 4) as usize])?;
        l.effect.run()?;
        let mut out = vec![0u8; (ow * oh * 4) as usize];
        self.cuda.download(&mut out, l.output)?;
        Ok(out)
    }

    /// Gives back the card memory; NVIDIA's libraries stay open.
    pub fn release(&mut self) {
        if let Some(l) = self.loaded.take() {
            drop(l.effect);
            self.cuda.free(l.input);
            self.cuda.free(l.output);
        }
    }
}

impl Drop for PageUpscaler {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_come_out_with_a_4096_long_side_at_two_to_four_times() {
        assert_eq!(page_size(858, 1208), (2909, 4096));
        assert_eq!(page_size(600, 900), (2400, 3600), "four times at most");
        assert_eq!(page_size(1600, 2400), (3200, 4800), "twice at least");
        assert_eq!(page_size(1024, 1024), (4096, 4096));
    }
}
