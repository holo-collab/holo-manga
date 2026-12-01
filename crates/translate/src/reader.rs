//! Reading one line of text with a PP-OCR line reader.

use crate::img;
use crate::model::{Model, Tensor};
use anyhow::{Context, Result, bail};
use image::{RgbImage, imageops};
use std::path::Path;

/// Wider lines are squeezed to this width.
pub const MAX_WIDTH: usize = 640;
const HEIGHT: usize = 48;

pub struct Reader {
    model: Box<dyn Model>,
    /// The model's letters; its answer `i` (from 1) is `chars[i - 1]`, and one
    /// past the end is a space.
    chars: Vec<String>,
}

impl Reader {
    /// `dict` lists one character per line, in the model's order.
    pub fn open(model: Box<dyn Model>, dict: &Path) -> Result<Reader> {
        let text = std::fs::read_to_string(dict).with_context(|| format!("cannot read {}", dict.display()))?;
        let mut chars: Vec<String> = text.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect();
        if chars.last().is_some_and(|c| c.is_empty()) {
            chars.pop();
        }
        if chars.is_empty() {
            bail!("{} lists no characters", dict.display());
        }
        chars.push(" ".into());
        Ok(Reader { model, chars })
    }

    /// Read the line at `line` on `page`. `thickness` is the typical line
    /// thickness in this block; the crop keeps a margin of 15% of it so letters
    /// touching the edge are not clipped.
    pub fn read(&mut self, page: &RgbImage, line: [usize; 4], vertical: bool, thickness: usize) -> Result<String> {
        self.read_scored(page, line, vertical, thickness).map(|(t, _)| t)
    }

    /// As `read`, with how sure the reader was: the average certainty of the
    /// letters it kept, from 0 to 1 (0 when it kept none).
    pub fn read_scored(&mut self, page: &RgbImage, line: [usize; 4], vertical: bool, thickness: usize) -> Result<(String, f32)> {
        let (pw, ph) = (page.width() as usize, page.height() as usize);
        let m = thickness * 15 / 100;
        let x0 = line[0].saturating_sub(m);
        let y0 = line[1].saturating_sub(m);
        let x1 = (line[2] + m).min(pw);
        let y1 = (line[3] + m).min(ph);
        if x1 <= x0 || y1 <= y0 {
            return Ok((String::new(), 0.0));
        }
        let mut crop = imageops::crop_imm(page, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
        if vertical {
            // Down-the-page lines are turned to run left to right, top first.
            crop = imageops::rotate270(&crop);
        }
        self.read_image(&crop)
    }

    /// Read a short column with its letters kept upright: each letter is cut
    /// out and set beside the next. Turned on their side, short columns can
    /// read as other letters (早 sideways looks like 叶), and with only one or
    /// two letters there is nothing around them to show which way up they are.
    pub fn read_upright(&mut self, page: &RgbImage, line: [usize; 4], thickness: usize) -> Result<(String, f32)> {
        let (pw, ph) = (page.width() as usize, page.height() as usize);
        let m = thickness * 15 / 100;
        let (x0, y0) = (line[0].saturating_sub(m), line[1].saturating_sub(m));
        let (x1, y1) = ((line[2] + m).min(pw), (line[3] + m).min(ph));
        if x1 <= x0 || y1 <= y0 {
            return Ok((String::new(), 0.0));
        }
        let col = imageops::crop_imm(page, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
        let cells = letter_cells(&col);
        if cells.is_empty() {
            return Ok((String::new(), 0.0));
        }
        let gap = (col.width() / 6).max(2);
        let width: u32 = cells.iter().map(|&(a, b)| (b - a).min(col.width()) + gap).sum::<u32>().max(1) + gap;
        let tallest = cells.iter().map(|&(a, b)| b - a).max().unwrap_or(1);
        let height = tallest.max(col.width()) + 2 * gap;
        let mut row = RgbImage::from_pixel(width, height, image::Rgb([255, 255, 255]));
        let mut x = gap;
        for &(a, b) in &cells {
            let cell = imageops::crop_imm(&col, 0, a, col.width(), b - a).to_image();
            imageops::overlay(&mut row, &cell, x as i64, ((height - (b - a)) / 2) as i64);
            x += col.width() + gap;
        }
        self.read_image(&row)
    }

    fn read_image(&mut self, crop: &RgbImage) -> Result<(String, f32)> {
        let (w, h) = (crop.width() as usize, crop.height() as usize);
        let cap = self.model.fixed_len("x", 3).unwrap_or(MAX_WIDTH);
        let width = ((HEIGHT * w).div_ceil(h)).clamp(16, cap);
        let padded = self.model.fixed_len("x", 3).unwrap_or_else(|| width.div_ceil(64) * 64).min(cap);
        let small = img::resize_linear(crop, width as u32, HEIGHT as u32);

        // Blue, green, red planes, each scaled to -1..1; the padding is 0.
        let n = HEIGHT * padded;
        let mut x = vec![0f32; 3 * n];
        for (cx, cy, p) in small.enumerate_pixels() {
            let i = cy as usize * padded + cx as usize;
            for (plane, c) in [2usize, 1, 0].into_iter().enumerate() {
                x[plane * n + i] = (p[c] as f32 / 255.0 - 0.5) / 0.5;
            }
        }
        let out = self.model.run(&[("x", Tensor::f32s(vec![1, 3, HEIGHT, padded], x))])?;
        let probs = out[0].f32s()?;
        let classes = *out[0].shape().last().context("reader gave no answer")?;
        if classes != self.chars.len() + 1 {
            bail!("the character list has {} entries but the model knows {}", self.chars.len() - 1, classes - 2);
        }
        // Best guess per step; repeats and "nothing here" (0) are dropped.
        let mut text = String::new();
        let mut prev = usize::MAX;
        let (mut sure, mut kept) = (0f32, 0usize);
        for row in probs.chunks(classes) {
            let (best, p) = row.iter().enumerate().fold((0, f32::MIN), |b, (i, &v)| if v > b.1 { (i, v) } else { b });
            if best != prev && best != 0 {
                text += &self.chars[best - 1];
                sure += p;
                kept += 1;
            }
            prev = best;
        }
        Ok((text.trim().to_string(), if kept == 0 { 0.0 } else { sure / kept as f32 }))
    }
}

/// Where each letter of a column starts and ends, top to bottom. Pieces
/// split by blank rows are joined while the letter stays about as tall as
/// the column is wide, so 二 or 艹 over 田 stays one letter.
fn letter_cells(col: &RgbImage) -> Vec<(u32, u32)> {
    let (w, h) = col.dimensions();
    let inked = |y: u32| (0..w).any(|x| {
        let p = col.get_pixel(x, y);
        (p[0] as u32 + p[1] as u32 + p[2] as u32) < 384
    });
    let mut pieces: Vec<(u32, u32)> = Vec::new();
    let mut start = None;
    for y in 0..h {
        match (inked(y), start) {
            (true, None) => start = Some(y),
            (false, Some(s)) => {
                pieces.push((s, y));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        pieces.push((s, h));
    }
    let letter = w as f32 * 0.85;
    let mut cells: Vec<(u32, u32)> = Vec::new();
    for p in pieces {
        match cells.last_mut() {
            Some(last) if ((p.1 - last.0) as f32) < letter * 1.15 => last.1 = p.1,
            _ => cells.push(p),
        }
    }
    cells
}
