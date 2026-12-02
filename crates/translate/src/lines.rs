//! Cutting a block of text into single lines for the line readers.

use crate::mask::Mask;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Japanese,
    Chinese,
    Korean,
    /// English, Indonesian and the other languages written in Latin letters.
    Latin,
}

impl Script {
    /// The script of a source's language code (`ja`, `ko`, `zh`, `zh-Hant`, `zh-hk`, …).
    pub fn from_lang(lang: &str) -> Option<Script> {
        let l = lang.to_ascii_lowercase();
        let base = l.split(['-', '_']).next().unwrap_or("");
        match base {
            "ja" => Some(Script::Japanese),
            "ko" => Some(Script::Korean),
            "zh" => Some(Script::Chinese),
            "en" | "id" | "ms" | "tl" | "fil" | "es" | "pt" | "fr" | "de" | "it" | "nl" | "pl" | "tr" | "vi" | "ca" | "ro" | "cs"
            | "sv" | "da" | "no" | "nb" | "fi" | "hu" => Some(Script::Latin),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lines {
    pub vertical: bool,
    /// Page coordinates `[x0, y0, x1, y1]`, in reading order.
    pub boxes: Vec<[usize; 4]>,
}

/// The tracer's outline is generous, which is right for wiping but joins
/// neighbouring lines. Keep only the dark pixels inside it within `box_`:
/// the letters themselves. The rest of the page is copied unchanged.
pub fn letters_only(mask: &Mask, gray: &[u8], w: usize, box_: [usize; 4]) -> Mask {
    let [x0, y0, x1, y1] = box_;
    let mut hist = [0u32; 256];
    let mut n = 0u32;
    for y in y0..y1 {
        for x in x0..x1 {
            if mask.get(x, y) {
                hist[gray[y * w + x] as usize] += 1;
                n += 1;
            }
        }
    }
    let mut out = mask.clone();
    if n <= 20 {
        return out;
    }
    let t = otsu(&hist, n);
    for y in y0..y1 {
        for x in x0..x1 {
            if mask.get(x, y) && gray[y * w + x] >= t {
                out.set(x, y, false);
            }
        }
    }
    out
}

/// The split point between dark and light that keeps the two groups as far
/// apart as possible (Otsu's method, as OpenCV does it).
fn otsu(hist: &[u32; 256], n: u32) -> u8 {
    let scale = 1.0 / n as f64;
    let mu: f64 = hist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64).sum::<f64>() * scale;
    let eps = f32::EPSILON as f64;
    let (mut q1, mut mu1, mut best, mut at) = (0f64, 0f64, 0f64, 0u8);
    for (i, &c) in hist.iter().enumerate() {
        let p = c as f64 * scale;
        mu1 *= q1;
        q1 += p;
        let q2 = 1.0 - q1;
        if q1.min(q2) < eps || q1.max(q2) > 1.0 - eps {
            continue;
        }
        mu1 = (mu1 + i as f64 * p) / q1;
        let mu2 = (mu - q1 * mu1) / q2;
        let s = q1 * q2 * (mu1 - mu2) * (mu1 - mu2);
        if s > best {
            best = s;
            at = i as u8;
        }
    }
    at
}

/// Stretches along one direction that hold a line. The block is first split
/// wherever there is no ink at all; inside each piece, rows with under a
/// fifth of that piece's busiest row count as space, which splits two close
/// columns joined by a thin bridge of ink. Judging each piece on its own
/// keeps a short line next to long ones; a piece whose busiest row is under a
/// fifth of the whole block's is a faint scrap, not a line. Stretches closer
/// than `min_gap` are joined.
fn runs(profile: &[u32], min_gap: usize) -> Vec<(usize, usize)> {
    let bar = 0.2 * profile.iter().copied().max().unwrap_or(0) as f64;
    let mut out = Vec::new();
    for (a, z) in stretches(profile, |v| v > 0, min_gap) {
        let piece = &profile[a..z];
        let peak = piece.iter().copied().max().unwrap_or(0) as f64;
        if peak <= bar {
            continue;
        }
        out.extend(stretches(piece, |v| v as f64 > 0.2 * peak, min_gap).into_iter().map(|(i, j)| (a + i, a + j)));
    }
    out
}

fn stretches(profile: &[u32], on: impl Fn(u32) -> bool, min_gap: usize) -> Vec<(usize, usize)> {
    let mut r: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < profile.len() {
        if !on(profile[i]) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < profile.len() && on(profile[j]) {
            j += 1;
        }
        match r.last_mut() {
            Some(last) if i - last.1 < min_gap => last.1 = j,
            _ => r.push((i, j)),
        }
        i = j;
    }
    r
}

/// Korean letters have small gaps inside them, which cut one line into thin
/// slices. Join slices whose gap is under a quarter of the tallest one; real
/// gaps between lines are far wider. Only used across: down the page the
/// narrow gap beside a column is ruby, which must stay apart to be dropped.
fn join_close(rr: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    let top = rr.iter().map(|r| r.1 - r.0).max().unwrap_or(0) as f64;
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, z) in rr {
        match out.last_mut() {
            Some(last) if ((a - last.1) as f64) < 0.25 * top => last.1 = z,
            _ => out.push((a, z)),
        }
    }
    out
}

/// A line found while cutting: (across start, across end, along start, along end).
type Seg = (usize, usize, usize, usize);

/// Split `box_` into lines from the letters inside it. Korean is lettered
/// across; Chinese and Japanese mostly down, so across must win clearly.
pub fn cut(letters: &Mask, box_: [usize; 4], script: Script) -> Lines {
    cut_with(letters, box_, script, true)
}

/// As `cut`, but always in rows, and rows split by a small gap are left
/// apart. Rows of letters set close together (captions on artwork often are)
/// look the same to `cut` as one Korean line cut by the gaps inside its
/// letters; reading the block both ways tells them apart. Only rows: columns
/// set in a neat grid also cut into rows, and those read every letter right
/// in the wrong order.
pub fn cut_apart(letters: &Mask, box_: [usize; 4], script: Script) -> Lines {
    cut_with(letters, box_, script, false)
}

fn cut_with(letters: &Mask, box_: [usize; 4], script: Script, join: bool) -> Lines {
    let [x0, y0, x1, y1] = box_;
    let (bw, bh) = (x1 - x0, y1 - y0);
    let on = |x: usize, y: usize| letters.get(x0 + x, y0 + y);
    let across_only = matches!(script, Script::Korean | Script::Latin) || !join;
    let choices: &[bool] = if across_only { &[false] } else { &[true, false] };
    // (score, vertical, segments as (across start, across end, along start, along end))
    let mut best: Option<(f64, bool, Vec<Seg>)> = None;
    for &vertical in choices {
        let (across, along) = if vertical { (bw, bh) } else { (bh, bw) };
        let at = |a: usize, l: usize| if vertical { on(a, l) } else { on(l, a) };
        let profile: Vec<u32> = (0..across).map(|a| (0..along).filter(|&l| at(a, l)).count() as u32).collect();
        let mut rr = runs(&profile, 2);
        if !vertical && join {
            rr = join_close(rr);
        }
        let mut segs = Vec::new();
        for (a, z) in rr {
            let hits: Vec<usize> = (0..along).filter(|&l| (a..z).any(|k| at(k, l))).collect();
            if let (Some(&s), Some(&e)) = (hits.first(), hits.last()) {
                segs.push((a, z, s, e + 1));
            }
        }
        if segs.is_empty() {
            continue;
        }
        // Thin slivers between rows of a vertical block look long and thin,
        // so only runs at least half as thick as the thickest count.
        let top = segs.iter().map(|q| q.1 - q.0).max().unwrap();
        let keep: Vec<_> = segs.iter().filter(|q| (q.1 - q.0) as f64 >= 0.5 * top as f64).collect();
        let length: usize = keep.iter().map(|q| q.3 - q.2).sum();
        let thick: usize = keep.iter().map(|q| q.1 - q.0).sum();
        let mut score = length as f64 / thick.max(1) as f64;
        if !vertical {
            score /= 1.5;
        }
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, vertical, segs));
        }
    }
    let Some((_, vertical, segs)) = best else { return Lines { vertical: false, boxes: vec![] } };
    let mut th: Vec<usize> = segs.iter().map(|q| q.1 - q.0).collect();
    th.sort_unstable();
    let median = if th.len() % 2 == 1 {
        th[th.len() / 2] as f64
    } else {
        (th[th.len() / 2 - 1] + th[th.len() / 2]) as f64 / 2.0
    };
    let mut boxes: Vec<[usize; 4]> = segs
        .iter()
        // ruby (furigana) beside a column is much thinner than the column
        .filter(|q| segs.len() == 1 || (q.1 - q.0) as f64 >= 0.45 * median)
        .map(|&(a, z, s, e)| if vertical { [x0 + a, y0 + s, x0 + z, y0 + e] } else { [x0 + s, y0 + a, x0 + e, y0 + z] })
        .collect();
    if vertical {
        boxes.sort_by_key(|b| std::cmp::Reverse(b[0]));
    } else {
        boxes.sort_by_key(|b| b[1]);
    }
    Lines { vertical, boxes }
}

/// One of two columns pulled apart by `split_column`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// Page coordinates of this column's letters.
    pub box_: [usize; 4],
    /// Page pixels of the other column's letters, to blank before reading.
    pub hide: Vec<(usize, usize)>,
}

/// Two columns set so close that their letters interlock have no blank line
/// between them, so `cut` sees one wide column. Sort the column's pieces of
/// ink into a left and a right group by where each piece sits across; whole
/// pieces, so the columns can overlap. Returns the right column first, or
/// None when the ink does not fall into two clear groups. A letter made of a
/// left and a right half (以, 林) can still look like two groups, so the
/// caller keeps the split only when it reads clearly better.
pub fn split_column(letters: &Mask, col: [usize; 4]) -> Option<[Part; 2]> {
    let [x0, y0, x1, y1] = col;
    let (cw, ch) = (x1.checked_sub(x0)?, y1.checked_sub(y0)?);
    if cw < 8 || ch < 8 {
        return None;
    }
    let mut local = Mask::new(cw, ch);
    for y in 0..ch {
        for x in 0..cw {
            if letters.get(x0 + x, y0 + y) {
                local.set(x, y, true);
            }
        }
    }
    let (lab, n) = crate::mask::label8(&local);
    if n < 2 {
        return None;
    }
    let pieces = crate::mask::boxes(&lab, n, cw);
    let total: usize = pieces.iter().map(|p| p.4).sum();
    // Pieces by their middle across, then the cut that keeps the two groups'
    // middles furthest apart for their weight (Otsu's method on the pieces).
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| pieces[i].0 + pieces[i].2);
    let mid = |i: usize| (pieces[i].0 + pieces[i].2) as f64 / 2.0;
    let mut best: Option<(f64, usize)> = None;
    for k in 1..n {
        let (l, r) = order.split_at(k);
        let wl: usize = l.iter().map(|&i| pieces[i].4).sum();
        let wr = total - wl;
        if (wl.min(wr) as f64) < 0.25 * total as f64 {
            continue;
        }
        let ml = l.iter().map(|&i| mid(i) * pieces[i].4 as f64).sum::<f64>() / wl as f64;
        let mr = r.iter().map(|&i| mid(i) * pieces[i].4 as f64).sum::<f64>() / wr as f64;
        if mr - ml < 0.4 * cw as f64 {
            continue;
        }
        let score = wl as f64 * wr as f64 * (mr - ml) * (mr - ml);
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, k));
        }
    }
    let (_, k) = best?;
    let mut right_side = vec![false; n + 1];
    for &i in &order[k..] {
        right_side[i + 1] = true;
    }
    let mut boxes = [[usize::MAX, usize::MAX, 0, 0]; 2];
    let mut ink: [Vec<(usize, usize)>; 2] = [Vec::new(), Vec::new()];
    for (i, &l) in lab.iter().enumerate() {
        if l == 0 {
            continue;
        }
        let g = if right_side[l as usize] { 0 } else { 1 };
        let (x, y) = (x0 + i % cw, y0 + i / cw);
        let b = &mut boxes[g];
        b[0] = b[0].min(x);
        b[1] = b[1].min(y);
        b[2] = b[2].max(x + 1);
        b[3] = b[3].max(y + 1);
        ink[g].push((x, y));
    }
    // Each group must be a column of its own: clearly narrower than both.
    if boxes.iter().any(|b| (b[2] - b[0]) as f64 > 0.8 * cw as f64) {
        return None;
    }
    let [right, left] = ink;
    Some([Part { box_: boxes[0], hide: left }, Part { box_: boxes[1], hide: right }])
}
