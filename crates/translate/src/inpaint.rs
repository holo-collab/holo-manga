//! Filling a shape in from the picture around it.
//!
//! Dialogue drawn straight onto the artwork cannot be painted over — the
//! drawing has to carry on underneath. OpenCV does this with Telea's method:
//! work inwards from the edge of the hole one pixel at a time, and give each
//! new pixel a weighted average of the picture already known around it.
//! This is that method, close enough that the result is indistinguishable.

use std::collections::BinaryHeap;

const KNOWN: u8 = 0;
const BAND: u8 = 1;
const HOLE: u8 = 2;
const INF: f32 = 1.0e6;

#[derive(PartialEq)]
struct Node(f32, usize);
impl Eq for Node {}
impl Ord for Node {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // a min-heap: nearest to the edge comes out first
        other.0.partial_cmp(&self.0).unwrap_or(std::cmp::Ordering::Equal)
    }
}
impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Solve the small quadratic that gives a pixel's distance from the hole's
/// edge, given the two neighbours already settled.
fn solve(i1: usize, i2: usize, f: &[u8], t: &[f32]) -> f32 {
    let mut r = INF;
    if f[i1] != HOLE {
        if f[i2] != HOLE {
            let d = 2.0 - (t[i1] - t[i2]) * (t[i1] - t[i2]);
            if d > 0.0 {
                let s = (t[i1] + t[i2] - d.sqrt()) / 2.0;
                if s >= t[i1] && s >= t[i2] {
                    r = s;
                } else {
                    let s = (t[i1] + t[i2] + d.sqrt()) / 2.0;
                    if s >= t[i1] && s >= t[i2] {
                        r = s;
                    }
                }
            }
        }
        r = r.min(1.0 + t[i1]);
    } else if f[i2] != HOLE {
        r = r.min(1.0 + t[i2]);
    }
    r
}

/// `img` is RGB, `mask` marks the pixels to replace. Both are page-sized.
pub fn telea(img: &mut [u8], mask: &[bool], w: usize, h: usize, radius: i32) {
    let n = w * h;
    let mut f = vec![KNOWN; n];
    let mut t = vec![0.0f32; n];
    for i in 0..n {
        if mask[i] {
            f[i] = HOLE;
            t[i] = INF;
        }
    }
    // the edge of the hole starts the march
    let mut heap: BinaryHeap<Node> = BinaryHeap::new();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if f[i] != HOLE {
                continue;
            }
            let touching = (x > 0 && !mask[i - 1])
                || (x + 1 < w && !mask[i + 1])
                || (y > 0 && !mask[i - w])
                || (y + 1 < h && !mask[i + w]);
            if touching {
                f[i] = BAND;
                t[i] = 0.0;
                heap.push(Node(0.0, i));
            }
        }
    }

    while let Some(Node(_, i)) = heap.pop() {
        if f[i] != BAND {
            continue;
        }
        f[i] = KNOWN;
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                continue;
            }
            let j = ny as usize * w + nx as usize;
            if f[j] != HOLE {
                continue;
            }
            let at = |xx: i32, yy: i32| -> usize {
                (yy.clamp(0, h as i32 - 1) as usize) * w + xx.clamp(0, w as i32 - 1) as usize
            };
            t[j] = solve(at(nx - 1, ny), at(nx, ny - 1), &f, &t)
                .min(solve(at(nx + 1, ny), at(nx, ny + 1), &f, &t))
                .min(solve(at(nx - 1, ny), at(nx, ny + 1), &f, &t))
                .min(solve(at(nx + 1, ny), at(nx, ny - 1), &f, &t));
            paint(img, &f, &t, w, h, nx, ny, radius);
            f[j] = BAND;
            heap.push(Node(t[j], j));
        }
    }
}

/// One pixel's colour, averaged from the settled pixels within `radius`,
/// leaning on the ones that are nearest, most in line with the hole's edge,
/// and closest along it.
#[allow(clippy::too_many_arguments)] // a straight port of OpenCV's routine
fn paint(img: &mut [u8], f: &[u8], t: &[f32], w: usize, h: usize, x: i32, y: i32, radius: i32) {
    let idx = |xx: i32, yy: i32| (yy as usize) * w + xx as usize;
    let inside = |xx: i32, yy: i32| xx >= 0 && yy >= 0 && xx < w as i32 && yy < h as i32;

    // which way the distance grows here: the direction out of the hole
    let mut gx = 0.0f32;
    let mut gy = 0.0f32;
    if inside(x + 1, y) && inside(x - 1, y) {
        gx = (t[idx(x + 1, y)] - t[idx(x - 1, y)]) / 2.0;
    }
    if inside(x, y + 1) && inside(x, y - 1) {
        gy = (t[idx(x, y + 1)] - t[idx(x, y - 1)]) / 2.0;
    }

    let mut acc = [0.0f32; 3];
    let mut wsum = 0.0f32;
    for ny in (y - radius)..=(y + radius) {
        for nx in (x - radius)..=(x + radius) {
            if !inside(nx, ny) {
                continue;
            }
            let j = idx(nx, ny);
            if f[j] != KNOWN {
                continue;
            }
            let (dx, dy) = ((x - nx) as f32, (y - ny) as f32);
            let d2 = dx * dx + dy * dy;
            if d2 > (radius * radius) as f32 {
                continue;
            }
            let dst = 1.0 / (d2 * d2.sqrt() + 1.0e-6);
            let lev = 1.0 / (1.0 + (t[j] - t[idx(x, y)]).abs());
            let dir = ((dx * gx + dy * gy) / d2.sqrt().max(1.0e-6)).abs().max(1.0e-6);
            let wt = dst * lev * dir;
            for c in 0..3 {
                acc[c] += wt * img[j * 3 + c] as f32;
            }
            wsum += wt;
        }
    }
    if wsum > 0.0 {
        let o = idx(x, y) * 3;
        for c in 0..3 {
            img[o + c] = (acc[c] / wsum + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
}
