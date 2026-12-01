//! Finding the bubbles and the text on a page.
//!
//! ogkalu's RT-DETR (the small v4-s model, Apache-2.0) gives labelled boxes:
//! a speech bubble, the text inside a bubble, or text drawn on the artwork.

use crate::img;
use crate::model::{Model, Tensor};
use anyhow::Result;
use image::RgbImage;

/// Boxes the model is less sure of than this are left out.
pub const CONF: f32 = 0.5;
const SIDE: u32 = 640;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Bubble,
    TextInBubble,
    TextOnArt,
}

#[derive(Clone, Debug)]
pub struct Found {
    pub kind: Kind,
    /// x0, y0, x1, y1 on the page.
    pub box_: [usize; 4],
    pub conf: f32,
}

pub fn find(m: &mut dyn Model, page: &RgbImage) -> Result<Vec<Found>> {
    let (w, h) = page.dimensions();
    let small = img::resize_linear(page, SIDE, SIDE);
    let input = Tensor::f32s(vec![1, 3, SIDE as usize, SIDE as usize], img::to_chw(&small));
    let sizes = Tensor::i64s(vec![1, 2], vec![w as i64, h as i64]);
    let out = m.run(&[("images", input), ("orig_target_sizes", sizes)])?;
    let labels = out[0].i64s()?;
    let boxes = out[1].f32s()?;
    let scores = out[2].f32s()?;
    let mut found = Vec::new();
    for i in 0..scores.len() {
        if scores[i] < CONF {
            continue;
        }
        let kind = match labels[i] {
            0 => Kind::Bubble,
            1 => Kind::TextInBubble,
            2 => Kind::TextOnArt,
            _ => continue,
        };
        let b = &boxes[i * 4..i * 4 + 4];
        let x0 = b[0].max(0.0).round() as usize;
        let y0 = b[1].max(0.0).round() as usize;
        let x1 = (b[2].min(w as f32).round() as usize).min(w as usize);
        let y1 = (b[3].min(h as f32).round() as usize).min(h as usize);
        if x1 < x0 + 4 || y1 < y0 + 4 {
            continue;
        }
        found.push(Found { kind, box_: [x0, y0, x1, y1], conf: scores[i] });
    }
    Ok(found)
}
