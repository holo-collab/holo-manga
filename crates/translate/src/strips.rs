//! Cutting tall webtoon strips into pieces the sorter can see well.

/// Pieces `[x0, y0, x1, y1]` covering a `w` by `h` page. A page up to 1.5x as
/// tall as wide is one piece. Taller strips are cut into pieces 1.5x as tall
/// as wide, each overlapping the next by a quarter of the width, the last one
/// ending at the bottom. The sorter was trained on strips split this way.
pub fn pieces(w: usize, h: usize) -> Vec<[usize; 4]> {
    let tall = (1.5 * w as f64) as usize;
    if h <= tall || w == 0 {
        return vec![[0, 0, w, h]];
    }
    let step = tall - w / 4;
    let mut out = Vec::new();
    let mut y = 0;
    loop {
        if y + tall >= h {
            out.push([0, h - tall, w, h]);
            return out;
        }
        out.push([0, y, w, y + tall]);
        y += step;
    }
}
