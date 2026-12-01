//! Marking the letters inside each text box.
//!
//! TareHimself's comic-text-mask (MIT) looks at one text box at a time and
//! marks every pixel that belongs to the lettering, outlines included. The
//! mark is generous, which is what wiping needs; cutting lines uses only the
//! dark pixels inside it (see `lines::letters_only`).

use crate::img;
use crate::mask::Mask;
use crate::model::{Model, Tensor};
use anyhow::Result;
use image::RgbImage;

const SIDE: usize = 384;

pub fn ink(m: &mut dyn Model, page: &RgbImage, boxes: &[[usize; 4]]) -> Result<Mask> {
    let (w, h) = (page.width() as usize, page.height() as usize);
    let mut out = Mask::new(w, h);
    for b in boxes {
        let pad = ((b[2] - b[0]).min(b[3] - b[1]) as f32 * 0.1) as usize + 2;
        let (x0, y0) = (b[0].saturating_sub(pad), b[1].saturating_sub(pad));
        let (x1, y1) = ((b[2] + pad).min(w), (b[3] + pad).min(h));
        let (cw, ch) = (x1 - x0, y1 - y0);
        if cw == 0 || ch == 0 {
            continue;
        }
        let crop = image::imageops::crop_imm(page, x0 as u32, y0 as u32, cw as u32, ch as u32).to_image();
        // Fit into the square keeping the shape, top-left, black around it.
        let s = SIDE as f32 / cw.max(ch) as f32;
        let (nw, nh) = (((cw as f32 * s).round() as usize).max(1), ((ch as f32 * s).round() as usize).max(1));
        let fitted = img::area_resize(&crop, nw as u32, nh as u32);
        let mut square = RgbImage::new(SIDE as u32, SIDE as u32);
        image::imageops::replace(&mut square, &fitted, 0, 0);
        let out_t = m.run(&[("x", Tensor::f32s(vec![1, 3, SIDE, SIDE], img::to_chw(&square)))])?;
        let prob = out_t[0].f32s()?;
        // Back to the crop's own size (bilinear over the fitted corner), then
        // onto the page.
        for cy in 0..ch {
            let fy = (((cy as f32 + 0.5) * nh as f32 / ch as f32) - 0.5).clamp(0.0, (nh - 1) as f32);
            let (py0, ty) = (fy.floor() as usize, fy.fract());
            let py1 = (py0 + 1).min(nh - 1);
            for cx in 0..cw {
                let fx = (((cx as f32 + 0.5) * nw as f32 / cw as f32) - 0.5).clamp(0.0, (nw - 1) as f32);
                let (px0, tx) = (fx.floor() as usize, fx.fract());
                let px1 = (px0 + 1).min(nw - 1);
                let p = |x: usize, y: usize| prob[y * SIDE + x];
                let v = (p(px0, py0) * (1.0 - tx) + p(px1, py0) * tx) * (1.0 - ty) + (p(px0, py1) * (1.0 - tx) + p(px1, py1) * tx) * ty;
                if v > 0.5 {
                    out.set(x0 + cx, y0 + cy, true);
                }
            }
        }
    }
    Ok(out)
}
