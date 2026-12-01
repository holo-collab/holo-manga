//! Wiping the original words and lettering the translation in their place.
//! Adapted from Holo's Mihon fork (`mangatl-core/src/letter.rs`).

use crate::bubble::Shape;
use crate::font::{Bitmap, Font};
use crate::inpaint;
use crate::mask::{self, Mask};
use crate::page::{PageText, TextBox};
use crate::sorter::Kind;
use image::RgbImage;
use std::collections::BTreeMap;

/// Never letter a sound effect. "SFX: twitch" printed into a balloon reads
/// worse than leaving the drawing as it was.
pub fn is_sfx(t: &str) -> bool {
    let t = t.trim();
    t.to_uppercase().starts_with("SFX") || (t.starts_with('*') && t.ends_with('*') && t.chars().count() < 40)
}

/// Comic Neue has no heart, and this genre uses hearts on every other line.
/// Anything the font cannot draw comes out as a hollow box, so swap or drop it.
pub fn clean_line(text: &str, font: &Font) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\u{2665}' | '\u{2661}' | '\u{2764}' | '\u{2763}' => {}
            '\u{266a}' | '\u{266b}' => {}
            '\u{2605}' | '\u{2606}' => {}
            '\u{301c}' | '\u{ff5e}' | '\u{223c}' => out.push('~'),
            '\u{2026}' => out.push_str("..."),
            '\u{ff01}' => out.push('!'),
            '\u{ff1f}' => out.push('?'),
            '\u{ff0c}' => out.push(','),
            '\u{3002}' => out.push('.'),
            '\u{2019}' | '\u{2018}' => out.push('\''),
            '\u{201c}' | '\u{201d}' => out.push('"'),
            '\u{2014}' | '\u{2013}' => out.push('-'),
            c if c.is_whitespace() || font.has(c) => out.push(c),
            _ => {}
        }
    }
    out
}

fn box_dist(b: &[usize; 4], x: usize, y: usize) -> usize {
    let dx = b[0].saturating_sub(x).max(x.saturating_sub(b[2].saturating_sub(1)));
    let dy = b[1].saturating_sub(y).max(y.saturating_sub(b[3].saturating_sub(1)));
    dx * dx + dy * dy
}

fn row_runs(shape: &Mask, y0: usize, y1: usize) -> Vec<Option<(usize, usize)>> {
    let mut runs = vec![None; y1 - y0];
    for y in y0..y1 {
        let (mut best, mut start, mut cur) = (0usize, 0usize, None::<usize>);
        let mut found: Option<(usize, usize)> = None;
        for x in 0..shape.w {
            if shape.get(x, y) {
                if cur.is_none() {
                    cur = Some(x);
                }
            } else if let Some(s) = cur.take()
                && x - s > best {
                    best = x - s;
                    start = s;
                    found = Some((s, x));
                }
        }
        if let Some(s) = cur
            && shape.w - s > best {
                best = shape.w - s;
                start = s;
                found = Some((s, shape.w));
            }
        let _ = (best, start);
        runs[y - y0] = found;
    }
    runs
}

/// Wrap into lines of the given per-line widths. None if it will not fit.
fn wrap_bands(text: &str, font: &Font, size: f32, widths: &[f32]) -> Option<Vec<String>> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut i = 0usize;
    for word in text.split_whitespace() {
        if i >= widths.len() {
            return None;
        }
        let trial = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if font.width(&trial, size) <= widths[i] {
            cur = trial;
        } else if cur.is_empty() {
            // A single word wider than the line used to be forced through,
            // which made every one-word line "fit" at any size.
            return None;
        } else {
            lines.push(std::mem::take(&mut cur));
            i += 1;
            if i >= widths.len() || font.width(word, size) > widths[i] {
                return None;
            }
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    Some(lines)
}

fn wrap_plain(text: &str, font: &Font, size: f32, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let trial = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if font.width(&trial, size) <= width || line.is_empty() {
            line = trial;
        } else {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

pub struct Fitted {
    pub size: f32,
    pub lh: i64,
    pub lines: Vec<String>,
    pub top: i64,
    pub used: Vec<(f32, f32)>,
}

/// Lay the words out to the shape itself, line by line.
///
/// Taking the biggest rectangle that fits inside a balloon gives about a
/// quarter of its area, and a seven-line speech then comes out at 12 px. Here
/// each line is measured against the balloon's own width at that height, so the
/// middle lines get the full width and only the top and bottom are narrow.
pub fn fit_text_to_shape(
    text: &str,
    font: &Font,
    shape: &Mask,
    max_size: f32,
    min_size: f32,
) -> Option<Fitted> {
    let (mut y0, mut y1) = (usize::MAX, 0usize);
    for y in 0..shape.h {
        if (0..shape.w).any(|x| shape.get(x, y)) {
            y0 = y0.min(y);
            y1 = y.max(y1) + 1;
        }
    }
    if y0 == usize::MAX {
        return None;
    }
    let runs = row_runs(shape, y0, y1);
    let mut size = max_size as i64;
    while size >= min_size as i64 {
        let lh = (size as f64 * 1.18) as i64;
        if lh <= 0 {
            size -= 1;
            continue;
        }
        let span = (y1 - y0) as i64;
        for n in 1..=(span / lh).max(1) {
            let mid_y = ((y0 + y1) / 2) as i64;
            let mut top = mid_y - n * lh / 2;
            if top < y0 as i64 {
                top = y0 as i64;
            }
            if top + n * lh > y1 as i64 {
                continue;
            }
            let at = |y: i64| -> Option<(usize, usize)> {
                if y < y0 as i64 || y >= y1 as i64 {
                    None
                } else {
                    runs[(y - y0 as i64) as usize]
                }
            };
            let mut bands: Vec<(f32, f32)> = Vec::new();
            let mut ok = true;
            for i in 0..n {
                let (a, b) = (top + i * lh, top + (i + 1) * lh);
                // the middle of the line, where the letters actually are
                let mut mid: Vec<(usize, usize)> =
                    (a + lh / 5..b - lh / 5).filter_map(at).collect();
                if mid.is_empty() {
                    mid = (a..b).filter_map(at).collect();
                }
                if mid.is_empty() {
                    ok = false;
                    break;
                }
                // only what is free on every row of the line: where the shape
                // narrows within a line, the letters must not poke out
                let l = mid.iter().map(|r| r.0).max().unwrap_or(0);
                let r = mid.iter().map(|r| r.1).min().unwrap_or(0);
                if r <= l || mid.len() < ((b - a - 2 * (lh / 5)) as usize).max(1) {
                    ok = false;
                    break;
                }
                bands.push(((r - l) as f32 * 0.92 - 4.0, (l + r) as f32 / 2.0));
            }
            if !ok || bands.iter().any(|(w, _)| *w <= 0.0) {
                continue;
            }
            let ws: Vec<f32> = bands.iter().map(|(w, _)| *w).collect();
            if let Some(lines) = wrap_bands(text, font, size as f32, &ws)
                && !lines.is_empty() && lines.len() as i64 <= n {
                    // Lines go exactly where they were measured. When fewer are
                    // needed, try them in the middle bands to keep them centred.
                    let k = (n as usize - lines.len()) / 2;
                    if k > 0
                        && let Some(mid_lines) = wrap_bands(text, font, size as f32, &ws[k..])
                        && !mid_lines.is_empty() {
                            let used = bands[k..k + mid_lines.len()].to_vec();
                            return Some(Fitted { size: size as f32, lh, lines: mid_lines, top: top + k as i64 * lh, used });
                        }
                    let used = bands[..lines.len()].to_vec();
                    return Some(Fitted { size: size as f32, lh, lines, top, used });
                }
        }
        size -= 1;
    }
    None
}

/// A region to letter into: a mask and where its top-left corner sits on the page.
struct Area {
    x: usize,
    y: usize,
    mask: Mask,
}

impl Area {
    fn rect(b: [usize; 4]) -> Area {
        let mut m = Mask::new(b[2] - b[0], b[3] - b[1]);
        m.bits.iter_mut().for_each(|v| *v = true);
        Area { x: b[0], y: b[1], mask: m }
    }
}

/// The text box widened by the margin the tracer looked at, clamped to the page.
fn wipe_region(b: [usize; 4], w: usize, h: usize) -> [usize; 4] {
    let pad = (b[2] - b[0]).min(b[3] - b[1]) / 10 + 4;
    [b[0].saturating_sub(pad), b[1].saturating_sub(pad), (b[2] + pad).min(w), (b[3] + pad).min(h)]
}

/// The middle value of each colour channel over the given pixels.
fn median_colour(px: &[u8], idx: impl Iterator<Item = usize>) -> Option<[u8; 3]> {
    let mut ch: [Vec<u8>; 3] = [vec![], vec![], vec![]];
    for i in idx {
        for (k, c) in ch.iter_mut().enumerate() {
            c.push(px[i * 3 + k]);
        }
    }
    if ch[0].is_empty() {
        return None;
    }
    let mut out = [0u8; 3];
    for (k, c) in ch.iter_mut().enumerate() {
        let mid = c.len() / 2;
        out[k] = *c.select_nth_unstable(mid).1;
    }
    Some(out)
}

fn luma(c: [u8; 3]) -> u32 {
    (c[0] as u32 * 299 + c[1] as u32 * 587 + c[2] as u32 * 114) / 1000
}

/// The tracer's outline inside `region`, grown by two pixels so the soft
/// edges of the letters go too.
fn grown_ink(ink: &Mask, region: [usize; 4]) -> Mask {
    let [x0, y0, x1, y1] = region;
    let mut m = Mask::new(x1 - x0, y1 - y0);
    for y in y0..y1 {
        for x in x0..x1 {
            m.set(x - x0, y - y0, ink.get(x, y));
        }
    }
    mask::dilate_cross(&m, 2)
}

/// Clear the writing in one box. In a balloon its ink is painted with the
/// balloon's paper colour; on artwork it is filled in from the pixels around
/// it, so tone and shading carry on underneath. Returns whether the original
/// writing was darker than what it sat on, so the new line matches it.
/// Writing inside `keep` (boxes left untranslated) is never touched.
fn wipe(px: &mut [u8], w: usize, h: usize, b: &TextBox, shape: Option<&Shape>, ink: &Mask, keep: &[[usize; 4]]) -> bool {
    let region = wipe_region(b.box_, w, h);
    let [rx0, ry0, rx1, ry1] = region;
    let (rw, rh) = (rx1 - rx0, ry1 - ry0);
    let mut m = grown_ink(ink, region);
    for k in keep.iter().filter(|k| overlaps(**k, region)) {
        for y in k[1].max(ry0)..k[3].min(ry1) {
            for x in k[0].max(rx0)..k[2].min(rx1) {
                m.set(x - rx0, y - ry0, false);
            }
        }
    }
    let at = |x: usize, y: usize| y * w + x;
    // The average brightness under the outline, which mixes letters with the
    // paper between them; it is still below the paper for dark letters.
    let (mut sum, mut n) = (0u64, 0u64);
    for y in ry0..ry1 {
        for x in rx0..rx1 {
            if m.get(x - rx0, y - ry0) {
                let i = at(x, y) * 3;
                sum += luma([px[i], px[i + 1], px[i + 2]]) as u64;
                n += 1;
            }
        }
    }
    let darker_than = |ground: [u8; 3]| match sum.checked_div(n) {
        None => luma(ground) >= 128,
        Some(mean) => mean as u32 <= luma(ground),
    };
    if b.kind == Kind::TextOnArt {
        let ground = median_colour(px, (ry0..ry1).flat_map(|y| (rx0..rx1).map(move |x| (x, y))).filter(|&(x, y)| !m.get(x - rx0, y - ry0)).map(|(x, y)| at(x, y)));
        if m.bits.iter().any(|v| *v) {
            let mut sub = vec![0u8; rw * rh * 3];
            for y in 0..rh {
                let s = at(rx0, ry0 + y) * 3;
                sub[y * rw * 3..(y + 1) * rw * 3].copy_from_slice(&px[s..s + rw * 3]);
            }
            inpaint::telea(&mut sub, &m.bits, rw, rh, 5);
            for y in 0..rh {
                let d = at(rx0, ry0 + y) * 3;
                px[d..d + rw * 3].copy_from_slice(&sub[y * rw * 3..(y + 1) * rw * 3]);
            }
        }
        return darker_than(ground.unwrap_or([255, 255, 255]));
    }
    // Paper: the balloon's own pixels when its shape is known, else the text box's.
    let inside = |x: usize, y: usize| match shape {
        Some(s) => s.contains(x, y),
        None => x >= b.box_[0] && x < b.box_[2] && y >= b.box_[1] && y < b.box_[3],
    };
    let paper_px: Vec<usize> = match shape {
        Some(s) => (s.box_[1]..s.box_[3])
            .flat_map(|y| (s.box_[0]..s.box_[2]).map(move |x| (x, y)))
            .filter(|&(x, y)| s.contains(x, y) && !ink.get(x, y))
            .map(|(x, y)| at(x, y))
            .collect(),
        None => (b.box_[1]..b.box_[3])
            .flat_map(|y| (b.box_[0]..b.box_[2]).map(move |x| (x, y)))
            .filter(|&(x, y)| !m.get(x - rx0, y - ry0))
            .map(|(x, y)| at(x, y))
            .collect(),
    };
    let paper = median_colour(px, paper_px.into_iter()).unwrap_or([255, 255, 255]);
    let dark_text = darker_than(paper);
    let mut stray = Mask::new(rw, rh);
    for y in ry0..ry1 {
        for x in rx0..rx1 {
            if !m.get(x - rx0, y - ry0) {
                continue;
            }
            if inside(x, y) || shape.is_none() {
                px[at(x, y) * 3..at(x, y) * 3 + 3].copy_from_slice(&paper);
            } else {
                stray.set(x - rx0, y - ry0, true);
            }
        }
    }
    // Writing that pokes out of its balloon onto the art is filled from around it.
    if stray.bits.iter().any(|v| *v) {
        let mut sub = vec![0u8; rw * rh * 3];
        for y in 0..rh {
            let s = at(rx0, ry0 + y) * 3;
            sub[y * rw * 3..(y + 1) * rw * 3].copy_from_slice(&px[s..s + rw * 3]);
        }
        inpaint::telea(&mut sub, &stray.bits, rw, rh, 5);
        for y in 0..rh {
            let d = at(rx0, ry0 + y) * 3;
            px[d..d + rw * 3].copy_from_slice(&sub[y * rw * 3..(y + 1) * rw * 3]);
        }
    }
    dark_text
}

fn overlaps(a: [usize; 4], b: [usize; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Room for text on artwork. With no paper edge to respect it may spread
/// sideways into space nothing else has claimed: a tall column of the original
/// needs that room for a translation, a wide line already has it. Neighbours
/// split the free space between them, each point going to the nearest box.
/// Balloons are never part of it, not even where the column's own box reaches
/// into one: their space belongs to their own words.
fn art_area(b: [usize; 4], others: &[[usize; 4]], claimed: &[[usize; 4]], balloons: &[&Shape], w: usize, h: usize) -> Area {
    let [x0, y0, x1, y1] = b;
    let (bw, bh) = (x1 - x0, y1 - y0);
    let gx = ((bh as f32 * 0.9) as usize).saturating_sub(bw) / 2;
    let gx = gx.min((bw as f32 * 1.2) as usize + 12);
    let gy = (bh as f32 * 0.15) as usize + 6;
    let (gx0, gx1) = (x0.saturating_sub(gx), (x1 + gx).min(w));
    let (gy0, gy1) = (y0.saturating_sub(gy), (y1 + gy).min(h));
    let near: Vec<[usize; 4]> =
        others.iter().copied().filter(|o| o[0] < gx1 + gx && o[2] + gx > gx0 && o[1] < gy1 + gy && o[3] + gy > gy0).collect();
    let mut m = Mask::new(gx1 - gx0, gy1 - gy0);
    for y in gy0..gy1 {
        for x in gx0..gx1 {
            let own = x >= x0 && x < x1 && y >= y0 && y < y1;
            let p = [x, y, x + 1, y + 1];
            let blocked = balloons.iter().any(|s| s.contains(x, y)) || claimed.iter().any(|c| overlaps(*c, p));
            let nearest = || {
                let d = box_dist(&b, x, y);
                near.iter().all(|o| box_dist(o, x, y) > d)
            };
            m.set(x - gx0, y - gy0, !blocked && (own || nearest()));
        }
    }
    Area { x: gx0, y: gy0, mask: m }
}

/// Where one box's translation goes: its lines, their size, and the centre
/// of each line on the page.
#[derive(Clone, Debug)]
pub struct Placed {
    /// The box's number on the page.
    pub n: usize,
    pub on_art: bool,
    pub size: f32,
    pub lh: i64,
    pub lines: Vec<String>,
    pub top: i64,
    pub centres: Vec<f32>,
}

impl Placed {
    /// The space each line takes on the page, left, top, right, bottom.
    pub fn line_boxes(&self, font: &Font) -> Vec<[i64; 4]> {
        self.lines
            .iter()
            .zip(&self.centres)
            .enumerate()
            .map(|(i, (l, c))| {
                let lw = font.width(l, self.size);
                let y = self.top + i as i64 * self.lh;
                [(c - lw / 2.0) as i64, y, (c + lw / 2.0).ceil() as i64, y + self.lh]
            })
            .collect()
    }
}

/// The boxes that get a line, with the line made drawable. Sound effects and
/// empty answers are left as drawn.
fn to_letter<'a>(text: &'a PageText, lines: &BTreeMap<usize, String>, font: &Font) -> Vec<(&'a TextBox, String)> {
    text.boxes
        .iter()
        .filter_map(|b| {
            let t = lines.get(&b.n)?;
            if t.trim().is_empty() || is_sfx(t) {
                return None;
            }
            let t = clean_line(t, font);
            (!t.trim().is_empty()).then_some((b, t))
        })
        .collect()
}

/// Decide where every line goes on a `w` by `h` page, without drawing.
///
/// Balloons are planned first, then writing on the artwork. Each box's room
/// leaves out the lines already placed, so no two translations end up on top
/// of each other, even where two balloons touch or a caption runs into one.
pub fn plan(text: &PageText, lines: &BTreeMap<usize, String>, font: &Font, w: usize, h: usize) -> Vec<Placed> {
    let shape_of = |b: &TextBox| b.bubble.and_then(|i| text.bubbles.get(i));
    let mut todo = to_letter(text, lines, font);
    todo.sort_by_key(|(b, _)| shape_of(b).is_none());
    let balloons: Vec<&Shape> = text.bubbles.iter().collect();

    // Sizes follow the height of a page, or of one screen of a long strip.
    let tall = (h as f32).min(1.5 * w as f32);
    let floor = ((tall * 0.010) as i64).max(9);
    // Every box's own writing is spoken for, lettered or left as drawn.
    let mut claimed: Vec<[usize; 4]> = text.boxes.iter().map(|b| b.box_).collect();
    // Lines already placed, which nothing else may cover.
    let mut placed_lines: Vec<[usize; 4]> = Vec::new();
    let boxes: Vec<[usize; 4]> = todo.iter().map(|(b, _)| b.box_).collect();
    let mut out = Vec::new();
    for (k, (b, line)) in todo.iter().enumerate() {
        let [x0, y0, x1, y1] = b.box_;
        let (area, cap) = match (shape_of(b), b.kind) {
            (Some(s), _) => {
                // Other writing sharing the balloon, or in a balloon touching
                // this one, keeps its share: each point goes to the nearest box.
                let mates: Vec<[usize; 4]> = text
                    .boxes
                    .iter()
                    .filter(|o| o.n != b.n && (o.bubble == b.bubble || overlaps(o.box_, s.box_)))
                    .map(|o| o.box_)
                    .collect();
                let mut own = s.mask.clone();
                for y in 0..own.h {
                    for x in 0..own.w {
                        if !own.get(x, y) {
                            continue;
                        }
                        let (px_, py_) = (s.box_[0] + x, s.box_[1] + y);
                        let d = box_dist(&b.box_, px_, py_);
                        let p = [px_, py_, px_ + 1, py_ + 1];
                        if mates.iter().any(|m| box_dist(m, px_, py_) < d) || placed_lines.iter().any(|c| overlaps(*c, p)) {
                            own.set(x, y, false);
                        }
                    }
                }
                let s = &Shape { box_: s.box_, mask: own };
                // inside the balloon, a few pixels off its outline
                let e = mask::erode_cross(&s.mask, 3);
                let m = if e.bits.iter().any(|v| *v) { e } else { s.mask.clone() };
                (Area { x: s.box_[0], y: s.box_[1], mask: m }, tall * 0.045)
            }
            (None, Kind::TextOnArt) => {
                let others: Vec<[usize; 4]> = boxes.iter().enumerate().filter(|(i, _)| *i != k).map(|(_, o)| *o).collect();
                let mut busy = claimed.clone();
                busy.retain(|c| *c != b.box_);
                (art_area(b.box_, &others, &busy, &balloons, w, h), tall * 0.030)
            }
            (None, _) => (Area::rect(b.box_), tall * 0.032),
        };
        let fitted = fit_text_to_shape(line, font, &area.mask, cap.max(floor as f32 + 1.0), floor as f32)
            .or_else(|| fit_text_to_shape(line, font, &area.mask, floor as f32, ((floor * 7) / 10).max(7) as f32));
        let p = match fitted {
            Some(f) => Placed {
                n: b.n,
                on_art: b.kind == Kind::TextOnArt,
                size: f.size,
                lh: f.lh,
                top: f.top + area.y as i64,
                centres: f.used.iter().map(|(_, c)| c + area.x as f32).collect(),
                lines: f.lines,
            },
            None => {
                // nothing fits even at the floor: set it at the floor and let it
                // run rather than dropping the line
                let size = floor as f32;
                let rows = wrap_plain(line, font, size, (x1 - x0).max(20) as f32);
                let lh = (size as f64 * 1.18) as i64;
                let top = ((y0 + y1) / 2) as i64 - rows.len() as i64 * lh / 2;
                let centres = vec![(x0 + x1) as f32 / 2.0; rows.len()];
                Placed { n: b.n, on_art: b.kind == Kind::TextOnArt, size, lh, top, centres, lines: rows }
            }
        };
        // Keep a gap around placed lines, so two speeches never read as one.
        let gap = (tall * 0.012) as i64;
        for r in p.line_boxes(font) {
            let r = [
                (r[0] - gap).max(0) as usize,
                (r[1] - gap / 2).max(0) as usize,
                ((r[2] + gap).max(0) as usize).min(w),
                ((r[3] + gap / 2).max(0) as usize).min(h),
            ];
            claimed.push(r);
            placed_lines.push(r);
        }
        out.push(p);
    }
    out
}

/// Wipe and letter the boxes that have a line in `lines` (keyed by box
/// number). Boxes without a line, and sound effects, are left as drawn.
pub fn render(page: &RgbImage, text: &PageText, lines: &BTreeMap<usize, String>, font: &Font) -> RgbImage {
    let (w, h) = (page.width() as usize, page.height() as usize);
    let todo = to_letter(text, lines, font);
    if todo.is_empty() {
        return page.clone();
    }
    let mut px: Vec<u8> = page.as_raw().clone();
    let shape_of = |b: &TextBox| b.bubble.and_then(|i| text.bubbles.get(i));
    let keep: Vec<[usize; 4]> = text.boxes.iter().filter(|b| !todo.iter().any(|(t, _)| t.n == b.n)).map(|b| b.box_).collect();
    let dark_text: BTreeMap<usize, bool> =
        todo.iter().map(|(b, _)| (b.n, wipe(&mut px, w, h, b, shape_of(b), &text.ink, &keep))).collect();
    for p in plan(text, lines, font, w, h) {
        let dark = dark_text.get(&p.n).copied().unwrap_or(true);
        let ink_rgb: [u8; 3] = if dark { [0, 0, 0] } else { [255, 255, 255] };
        let halo = p.on_art.then_some(if dark { [255, 255, 255] } else { [0, 0, 0] });
        for (i, row) in p.lines.iter().enumerate() {
            let Some(bm) = font.render(row, p.size) else { continue };
            let lw = font.width(row, p.size);
            let ox = (p.centres[i] - lw / 2.0).round() as i32;
            let oy = (p.top + i as i64 * p.lh) as i32;
            if let Some(hc) = halo {
                let r = ((p.size as i64 / 8).max(2)) as usize;
                blend(&mut px, w, h, &bm.spread(r), ox, oy, hc);
            }
            blend(&mut px, w, h, &bm, ox, oy, ink_rgb);
        }
    }
    RgbImage::from_raw(w as u32, h as u32, px).expect("page size")
}

fn blend(px: &mut [u8], w: usize, h: usize, bm: &Bitmap, ox: i32, oy: i32, c: [u8; 3]) {
    for y in 0..bm.h {
        let py = oy + bm.oy + y as i32;
        if py < 0 || py >= h as i32 {
            continue;
        }
        for x in 0..bm.w {
            let a = bm.cov[y * bm.w + x];
            if a <= 0.0 {
                continue;
            }
            let pxx = ox + bm.ox + x as i32;
            if pxx < 0 || pxx >= w as i32 {
                continue;
            }
            let d = (py as usize * w + pxx as usize) * 3;
            for k in 0..3 {
                px[d + k] = (px[d + k] as f32 * (1.0 - a) + c[k] as f32 * a).round() as u8;
            }
        }
    }
}
