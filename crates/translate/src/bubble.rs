//! Balloon shapes, filled by rule from the paper inside each balloon box.

use crate::mask::{self, Mask};

/// A balloon's shape, cut to its box: `mask` is `box_` wide and tall.
#[derive(Clone)]
pub struct Shape {
    pub box_: [usize; 4],
    pub mask: Mask,
}

impl Shape {
    /// Whether page pixel (x, y) is inside the balloon.
    pub fn contains(&self, x: usize, y: usize) -> bool {
        let [x0, y0, x1, y1] = self.box_;
        x >= x0 && x < x1 && y >= y0 && y < y1 && self.mask.get(x - x0, y - y0)
    }
}

/// The paper inside `bubble`, as a mask the size of `bubble`: light pixels (over 200), with the words counted
/// as paper, cleaned of specks, and the piece under the most text (else the
/// biggest) with its holes filled. `None` when there is too little of it to be
/// a balloon, which happens on grey or patterned balloons; the caller then
/// falls back to the text box.
pub fn shape(gray: &[u8], w: usize, _h: usize, bubble: [usize; 4], texts: &[[usize; 4]], ink: &Mask) -> Option<Mask> {
    let [x0, y0, x1, y1] = bubble;
    let (bw, bh) = (x1.checked_sub(x0)?, y1.checked_sub(y0)?);
    if bw == 0 || bh == 0 {
        return None;
    }
    let mut paper = Mask::new(bw, bh);
    for y in 0..bh {
        for x in 0..bw {
            let (px, py) = (x0 + x, y0 + y);
            paper.set(x, y, ink.get(px, py) || gray[py * w + px] > 200);
        }
    }
    let paper = open3(&paper);
    let (lab, n) = mask::label4(&paper);
    if n == 0 {
        return None;
    }
    let mut score = vec![0usize; n + 1];
    for t in texts {
        let (ax0, ay0, ax1, ay1) = (t[0].max(x0), t[1].max(y0), t[2].min(x1), t[3].min(y1));
        for y in ay0..ay1.max(ay0) {
            for x in ax0..ax1.max(ax0) {
                score[lab[(y - y0) * bw + (x - x0)] as usize] += 1;
            }
        }
    }
    score[0] = 0;
    let k = match (1..=n).max_by_key(|&i| (score[i], std::cmp::Reverse(i))) {
        Some(i) if score[i] > 0 => i,
        _ => {
            let mut area = vec![0usize; n + 1];
            for &l in &lab {
                area[l as usize] += 1;
            }
            (1..=n).max_by_key(|&i| (area[i], std::cmp::Reverse(i)))?
        }
    };
    let mut piece = Mask::new(bw, bh);
    for (i, &l) in lab.iter().enumerate() {
        piece.bits[i] = l as usize == k;
    }
    let filled = fill_holes(&piece);
    if filled.bits.iter().filter(|&&b| b).count() < 200 {
        return None;
    }
    Some(filled)
}

/// Shrink then grow with a 3x3 square, as OpenCV's opening does: pixels past
/// the edge never shrink anything and never grow anything.
fn open3(m: &Mask) -> Mask {
    let pass = |m: &Mask, keep: bool| {
        let mut out = Mask::new(m.w, m.h);
        for y in 0..m.h {
            for x in 0..m.w {
                let mut v = keep;
                'n: for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                        if nx < 0 || ny < 0 || nx >= m.w as i64 || ny >= m.h as i64 {
                            continue;
                        }
                        if m.get(nx as usize, ny as usize) != keep {
                            v = !keep;
                            break 'n;
                        }
                    }
                }
                out.set(x, y, v);
            }
        }
        out
    };
    pass(&pass(m, true), false)
}

/// Fill everything the outside cannot reach.
fn fill_holes(m: &Mask) -> Mask {
    let (w, h) = (m.w, m.h);
    let mut outside = vec![false; w * h];
    let mut stack: Vec<usize> = Vec::new();
    for x in 0..w {
        stack.push(x);
        stack.push((h - 1) * w + x);
    }
    for y in 0..h {
        stack.push(y * w);
        stack.push(y * w + w - 1);
    }
    while let Some(i) = stack.pop() {
        if outside[i] || m.bits[i] {
            continue;
        }
        outside[i] = true;
        let (x, y) = (i % w, i / w);
        if x > 0 {
            stack.push(i - 1);
        }
        if x + 1 < w {
            stack.push(i + 1);
        }
        if y > 0 {
            stack.push(i - w);
        }
        if y + 1 < h {
            stack.push(i + w);
        }
    }
    let mut out = Mask::new(w, h);
    for i in 0..w * h {
        out.bits[i] = !outside[i];
    }
    out
}
