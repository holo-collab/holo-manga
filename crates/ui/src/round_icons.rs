//! Modern's small icons: the same 24 grid and 1.9 stroke as Classic's, drawn with rounded
//! corners and softer shapes. An icon with no drawing here keeps the one it has.

use crate::glass::{arc_pts, LineIcon};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use std::f32::consts::{FRAC_PI_2, PI};

/// `pts` with every corner cut `r` back along both of its sides and joined by a curve. A side
/// shorter than two cuts shares itself between its corners. `closed` joins the last point to
/// the first (do not repeat the first point).
pub(crate) fn round_path(pts: &[(f32, f32)], r: f32, closed: bool) -> Vec<(f32, f32)> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(n * 7 + 1);
    for i in 0..n {
        let b = pts[i];
        if !closed && (i == 0 || i == n - 1) {
            out.push(b);
            continue;
        }
        let (a, c) = (pts[(i + n - 1) % n], pts[(i + 1) % n]);
        let (d1, d2) = (((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt(), ((c.0 - b.0).powi(2) + (c.1 - b.1).powi(2)).sqrt());
        let t = r.min(d1 * 0.5).min(d2 * 0.5);
        if t < 0.05 {
            out.push(b);
            continue;
        }
        let (p, q) = ((b.0 + (a.0 - b.0) / d1 * t, b.1 + (a.1 - b.1) / d1 * t), (b.0 + (c.0 - b.0) / d2 * t, b.1 + (c.1 - b.1) / d2 * t));
        for s in 0..=6 {
            let u = s as f32 / 6.0;
            let v = 1.0 - u;
            out.push((v * v * p.0 + 2.0 * v * u * b.0 + u * u * q.0, v * v * p.1 + 2.0 * v * u * b.1 + u * u * q.1));
        }
    }
    if closed {
        out.push(out[0]);
    }
    out
}

/// The pen an icon is drawn with: where its 24 grid sits, its stroke and its colour.
pub(crate) struct Pen<'a> {
    pub batch: &'a mut Batch,
    pub ox: f32,
    pub oy: f32,
    pub k: f32,
    pub w: f32,
    pub col: Rgba,
}

impl Pen<'_> {
    pub(crate) fn line(&mut self, pts: &[(f32, f32)]) {
        for p in pts.windows(2) {
            self.batch.stroke(self.ox + p[0].0 * self.k, self.oy + p[0].1 * self.k, self.ox + p[1].0 * self.k, self.oy + p[1].1 * self.k, self.w, self.col);
        }
    }

    /// A rounded box whose stroke runs along (`x0`, `y0`) to (`x1`, `y1`), corners of radius `r`.
    pub(crate) fn ring(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) {
        let h = self.w * 0.5;
        let rect = Rect::new(self.ox + x0 * self.k - h, self.oy + y0 * self.k - h, (x1 - x0) * self.k + self.w, (y1 - y0) * self.k + self.w);
        self.batch.outline(rect, self.col, r * self.k + h, self.w);
    }

    pub(crate) fn dot(&mut self, x: f32, y: f32, r: f32) {
        self.batch.circle(self.ox + x * self.k, self.oy + y * self.k, r * self.k, self.col);
    }
}

/// The rotate icon's arrow on the 24 grid: the arc over the top and down the right side, and the
/// two strokes of its head, pointing down where the arc ends.
pub(crate) fn rotate_arrow() -> (Vec<(f32, f32)>, Vec<(f32, f32)>) {
    let (cx, cy, r) = (11.5, 12.5, 8.0);
    let (a0, a1) = (-115.0f32.to_radians(), 15.0f32.to_radians());
    let arc = arc_pts(cx, cy, r, a0, a1, 20);
    let end = *arc.last().unwrap();
    let (sin, cos) = a1.sin_cos();
    // Back along the arc's direction at its end, and across it.
    let (back, side) = ((sin, -cos), (cos, sin));
    let tip = (end.0 + back.0 * 0.0, end.1 + back.1 * 0.0);
    let base = (end.0 + back.0 * 3.0, end.1 + back.1 * 3.0);
    let head = vec![(base.0 - side.0 * 2.6, base.1 - side.1 * 2.6), tip, (base.0 + side.0 * 2.6, base.1 + side.1 * 2.6)];
    (arc, head)
}

/// The Library tab: two books standing and one leaning on them.
pub(crate) fn library_tab(pen: &mut Pen) {
    pen.ring(3.17, 4.5, 6.37, 19.5, 1.3);
    pen.ring(9.17, 4.5, 12.37, 19.5, 1.3);
    // The third book rests on its near corner, tipped 12 degrees onto its neighbour.
    let (px, py, bw, bh) = (17.7, 19.5, 3.2, 13.6);
    let (sin, cos) = 12.0f32.to_radians().sin_cos();
    let corners = [(0.0, 0.0), (bw, 0.0), (bw, -bh), (0.0, -bh)];
    let turned: Vec<(f32, f32)> = corners.iter().map(|&(x, y)| (px + x * cos + y * sin, py - x * sin + y * cos)).collect();
    pen.line(&round_path(&turned, 1.3, true));
}

/// The Updates tab's bell: dome, flared sides with a soft rim, and the clapper.
pub(crate) fn bell_tab(pen: &mut Pen) {
    let mut pts = vec![(3.4, 17.0), (4.6, 14.8), (5.5, 11.5), (6.0, 8.0)];
    pts.extend(arc_pts(12.0, 8.0, 6.0, PI, 2.0 * PI, 12));
    pts.extend([(18.5, 11.5), (19.4, 14.8), (20.6, 17.0)]);
    pen.line(&round_path(&pts, 1.5, true));
    pen.line(&arc_pts(12.0, 19.1, 1.9, PI, 0.0, 10));
}

/// Draws Modern's `icon` if it has one, and says whether it did.
pub(crate) fn draw(pen: &mut Pen, icon: LineIcon) -> bool {
    match icon {
        LineIcon::Book => {
            // A closed book: its cover, the spine down its left side and a short title.
            pen.ring(4.5, 3.0, 19.5, 21.0, 2.8);
            pen.line(&[(8.7, 3.0), (8.7, 21.0)]);
            pen.line(&[(12.2, 8.0), (16.0, 8.0)]);
        }
        LineIcon::Tag => {
            pen.line(&round_path(&[(3.2, 3.2), (11.6, 3.2), (20.8, 12.4), (12.4, 20.8), (3.2, 11.6)], 2.2, true));
            pen.dot(7.7, 7.7, 1.25);
        }
        LineIcon::Trash => {
            pen.line(&[(4.0, 6.6), (20.0, 6.6)]);
            pen.line(&round_path(&[(9.2, 6.6), (9.2, 3.6), (14.8, 3.6), (14.8, 6.6)], 1.5, false));
            pen.line(&round_path(&[(5.8, 6.6), (6.7, 20.4), (17.3, 20.4), (18.2, 6.6)], 2.4, false));
            pen.line(&[(10.0, 10.6), (10.2, 16.4)]);
            pen.line(&[(14.0, 10.6), (13.8, 16.4)]);
        }
        LineIcon::PhoneDown => {
            pen.ring(7.95, 3.95, 16.05, 20.05, 2.2);
            pen.line(&[(12.0, 7.5), (12.0, 13.5)]);
            pen.line(&[(9.5, 11.0), (12.0, 13.5), (14.5, 11.0)]);
        }
        LineIcon::Puzzle => {
            let mut pts: Vec<(f32, f32)> = vec![(10.0, 6.0), (10.0, 4.0)];
            pts.extend(arc_pts(12.0, 4.0, 2.0, PI, 2.0 * PI, 10));
            pts.extend([(14.0, 6.0), (18.0, 6.0), (18.0, 10.0), (16.0, 10.0)]);
            pts.extend(arc_pts(16.0, 12.0, 2.0, -FRAC_PI_2, FRAC_PI_2, 10));
            pts.extend([(18.0, 14.0), (18.0, 18.0), (14.0, 18.0), (14.0, 16.0)]);
            pts.extend(arc_pts(12.0, 16.0, 2.0, 0.0, PI, 10));
            pts.extend([(10.0, 18.0), (6.0, 18.0), (6.0, 14.0), (8.0, 14.0)]);
            pts.extend(arc_pts(8.0, 12.0, 2.0, FRAC_PI_2, 3.0 * FRAC_PI_2, 10));
            pts.extend([(6.0, 10.0), (6.0, 6.0)]);
            pen.line(&round_path(&pts, 1.2, true));
        }
        LineIcon::Pin | LineIcon::PinFilled => {
            let outline = [(9.0, 3.0), (15.0, 3.0), (14.0, 9.0), (17.0, 12.0), (17.0, 14.0), (7.0, 14.0), (7.0, 12.0), (10.0, 9.0)];
            if icon == LineIcon::PinFilled {
                // Filled in rows a half step apart, a little inside the rounded outline.
                let edges = |y: f32| -> (f32, f32) {
                    if y <= 9.0 {
                        let t = (y - 3.0) / 6.0;
                        (9.0 + t, 15.0 - t)
                    } else if y <= 12.0 {
                        let t = (y - 9.0) / 3.0;
                        (10.0 - 3.0 * t, 14.0 + 3.0 * t)
                    } else {
                        (7.0, 17.0)
                    }
                };
                let mut y = 3.4;
                while y < 13.6 {
                    let (a, b) = edges(y + 0.25);
                    pen.batch.rect(Rect::new(pen.ox + (a + 0.4) * pen.k, pen.oy + y * pen.k, (b - a - 0.8) * pen.k, 0.5 * pen.k + 0.5), pen.col, 0.0);
                    y += 0.5;
                }
            }
            pen.line(&round_path(&outline, 1.0, true));
            pen.line(&[(12.0, 14.0), (12.0, 21.0)]);
        }
        LineIcon::PlayOutline | LineIcon::Play => pen.line(&round_path(&[(8.0, 5.0), (19.0, 12.0), (8.0, 19.0)], 1.7, true)),
        LineIcon::Copy => {
            pen.ring(8.6, 8.6, 20.2, 20.2, 2.6);
            // The sheet behind: what shows of it past the one in front.
            let mut pts = arc_pts(13.0, 6.2, 2.4, 0.0, -FRAC_PI_2, 6);
            pts.extend(arc_pts(6.2, 6.2, 2.4, -FRAC_PI_2, -PI, 6));
            pts.extend(arc_pts(6.2, 13.0, 2.4, PI, FRAC_PI_2, 6));
            pen.line(&pts);
        }
        LineIcon::Lock => {
            pen.ring(5.0, 10.6, 19.0, 21.0, 2.8);
            let mut pts = vec![(8.2, 10.6), (8.2, 7.6)];
            pts.extend(arc_pts(12.0, 7.6, 3.8, PI, 2.0 * PI, 14));
            pts.push((15.8, 10.6));
            pen.line(&pts);
            pen.dot(12.0, 15.8, 1.3);
        }
        LineIcon::LockOpen => {
            pen.ring(5.0, 10.6, 19.0, 21.0, 2.8);
            let mut pts = vec![(8.2, 10.6), (8.2, 7.6)];
            pts.extend(arc_pts(12.0, 7.6, 3.8, PI, 1.85 * PI, 12));
            pen.line(&pts);
            pen.dot(12.0, 15.8, 1.3);
        }
        LineIcon::Gear => {
            // A wheel of eight teeth round a hub.
            let mut pts = Vec::with_capacity(32);
            for i in 0..8 {
                let base = i as f32 * 45.0;
                for (da, r) in [(-14.0f32, 7.4f32), (-8.0, 9.3), (8.0, 9.3), (14.0, 7.4)] {
                    let a = (base + da).to_radians();
                    pts.push((12.0 + r * a.cos(), 12.0 + r * a.sin()));
                }
            }
            pen.line(&round_path(&pts, 0.7, true));
            pen.ring(9.0, 9.0, 15.0, 15.0, 3.0);
        }
        LineIcon::Data => {
            pen.ring(4.95, 5.95, 19.05, 10.05, 1.3);
            pen.ring(4.95, 13.95, 19.05, 18.05, 1.3);
            pen.dot(8.0, 8.0, 1.0);
            pen.dot(8.0, 16.0, 1.0);
        }
        LineIcon::Reader => {
            // Two open pages: rounded outer corners, the inner edges curling to the spine.
            let mut left = vec![(3.0, 5.0), (10.0, 5.0)];
            left.extend(arc_pts(10.0, 7.0, 2.0, -FRAC_PI_2, 0.0, 6));
            left.push((12.0, 19.0));
            left.extend(arc_pts(10.0, 19.0, 2.0, 0.0, -FRAC_PI_2, 6));
            left.push((3.0, 17.0));
            let left = round_path(&left, 1.6, true);
            let right: Vec<(f32, f32)> = left.iter().map(|&(x, y)| (24.0 - x, y)).collect();
            pen.line(&left);
            pen.line(&right);
        }
        LineIcon::Player => {
            pen.ring(4.95, 5.95, 19.05, 18.05, 2.8);
            pen.line(&round_path(&[(10.0, 9.0), (15.0, 12.0), (10.0, 15.0)], 0.9, true));
        }
        LineIcon::SkipPrev => {
            pen.line(&[(6.0, 5.0), (6.0, 19.0)]);
            pen.line(&round_path(&[(18.0, 5.0), (9.0, 12.0), (18.0, 19.0)], 1.6, true));
        }
        LineIcon::SkipNext => {
            pen.line(&[(18.0, 5.0), (18.0, 19.0)]);
            pen.line(&round_path(&[(6.0, 5.0), (15.0, 12.0), (6.0, 19.0)], 1.6, true));
        }
        LineIcon::List => {
            pen.ring(3.95, 5.95, 20.05, 18.05, 2.8);
            pen.line(&[(7.0, 11.6), (11.0, 11.6)]);
            pen.line(&[(13.4, 11.6), (17.0, 11.6)]);
            pen.line(&[(7.0, 14.8), (17.0, 14.8)]);
        }
        LineIcon::Chapters => {
            for y in [6.5, 12.0, 17.5] {
                pen.dot(4.8, y, 1.55);
                pen.line(&[(9.5, y), (20.0, y)]);
            }
        }
        LineIcon::Rotate => {
            let (arc, head) = rotate_arrow();
            pen.ring(5.4, 10.4, 11.6, 20.6, 1.9);
            pen.line(&arc);
            pen.line(&round_path(&head, 0.9, false));
        }
        LineIcon::Expand => {
            pen.line(&round_path(&[(4.0, 9.0), (4.0, 4.0), (9.0, 4.0)], 2.0, false));
            pen.line(&round_path(&[(15.0, 4.0), (20.0, 4.0), (20.0, 9.0)], 2.0, false));
            pen.line(&round_path(&[(20.0, 15.0), (20.0, 20.0), (15.0, 20.0)], 2.0, false));
            pen.line(&round_path(&[(9.0, 20.0), (4.0, 20.0), (4.0, 15.0)], 2.0, false));
        }
        LineIcon::Shrink => {
            pen.line(&round_path(&[(4.0, 9.0), (9.0, 9.0), (9.0, 4.0)], 2.0, false));
            pen.line(&round_path(&[(15.0, 4.0), (15.0, 9.0), (20.0, 9.0)], 2.0, false));
            pen.line(&round_path(&[(20.0, 15.0), (15.0, 15.0), (15.0, 20.0)], 2.0, false));
            pen.line(&round_path(&[(9.0, 20.0), (9.0, 15.0), (4.0, 15.0)], 2.0, false));
        }
        _ => return false,
    }
    true
}
