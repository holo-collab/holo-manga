//! Big-screen mode: the pure rules for where the highlight moves.
use super::*;

fn centre(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

/// Whether `c`'s centre lies beyond `from`'s centre in direction `d` by more than a pixel.
pub fn qualifies(from: Rect, d: Dir, c: Rect) -> bool {
    let (fx, fy) = centre(from);
    let (cx, cy) = centre(c);
    match d {
        Dir::Up => fy - cy > 1.0,
        Dir::Down => cy - fy > 1.0,
        Dir::Left => fx - cx > 1.0,
        Dir::Right => cx - fx > 1.0,
    }
}

/// The gap between two spans (0 when they overlap).
fn span_gap(a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    (b0 - a1).max(a0 - b1).max(0.0)
}

/// Which of `cands` the highlight goes to from `from` when `d` is pressed: among those that
/// qualify, the lowest `main + 2 * cross` wins (`main` is the gap along `d`, `cross` the gap
/// across it); ties go to the nearer centre across, then the lower index.
pub fn step(from: Rect, d: Dir, cands: &[Rect]) -> Option<usize> {
    let (fx, fy) = centre(from);
    let mut best: Option<(f32, f32, usize)> = None;
    for (i, c) in cands.iter().enumerate() {
        if !qualifies(from, d, *c) {
            continue;
        }
        let (cx, cy) = centre(*c);
        let (main, cross, off) = match d {
            Dir::Right => (c.x - (from.x + from.w), span_gap(from.y, from.y + from.h, c.y, c.y + c.h), (cy - fy).abs()),
            Dir::Left => (from.x - (c.x + c.w), span_gap(from.y, from.y + from.h, c.y, c.y + c.h), (cy - fy).abs()),
            Dir::Down => (c.y - (from.y + from.h), span_gap(from.x, from.x + from.w, c.x, c.x + c.w), (cx - fx).abs()),
            Dir::Up => (from.y - (c.y + c.h), span_gap(from.x, from.x + from.w, c.x, c.x + c.w), (cx - fx).abs()),
        };
        let score = main.max(0.0) + 2.0 * cross;
        let better = match best {
            None => true,
            Some((bs, bo, _)) => score < bs || (score == bs && off < bo),
        };
        if better {
            best = Some((score, off, i));
        }
    }
    best.map(|b| b.2)
}

/// Which rects can be reached from `start` by pressing directions, one step at a time.
pub fn reachable(start: usize, rects: &[Rect]) -> Vec<bool> {
    let mut seen = vec![false; rects.len()];
    if start >= rects.len() {
        return seen;
    }
    seen[start] = true;
    let mut todo = vec![start];
    while let Some(i) = todo.pop() {
        for d in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            if let Some(j) = step(rects[i], d, rects) {
                if !seen[j] {
                    seen[j] = true;
                    todo.push(j);
                }
            }
        }
    }
    seen
}
