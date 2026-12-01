//! Bitmap operations the pipeline leans on.
//!
//! These stand in for SciPy's `ndimage`, which has no Rust equivalent. Each
//! one is written to give the same answer as the call it replaces, because the
//! Python and this have to agree page for page.

/// A page-sized bitmap.
#[derive(Clone)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub bits: Vec<bool>,
}

impl Mask {
    pub fn new(w: usize, h: usize) -> Self {
        Mask { w, h, bits: vec![false; w * h] }
    }
    #[inline]
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.bits[y * self.w + x]
    }
    #[inline]
    pub fn set(&mut self, x: usize, y: usize, v: bool) {
        self.bits[y * self.w + x] = v;
    }
}

/// Grow by a square kernel, in two passes because a square is separable.
///
/// The window is [-k/2, k/2] for an odd kernel and [-k/2, k/2-1] for an even
/// one, which is where OpenCV anchors it. Treating an even kernel as odd makes
/// it one pixel wider and merges pieces of text that should stay apart.
pub fn dilate(m: &Mask, k: usize) -> Mask {
    if k <= 1 {
        return m.clone();
    }
    let before = k / 2;
    let after = k - 1 - before;
    let mut a = Mask::new(m.w, m.h);
    for y in 0..m.h {
        // running count of set pixels in the window
        let row = y * m.w;
        let mut on = 0usize;
        for x in 0..(after + 1).min(m.w) {
            if m.bits[row + x] {
                on += 1;
            }
        }
        for x in 0..m.w {
            a.bits[row + x] = on > 0;
            if x >= before && m.bits[row + x - before] {
                on -= 1;
            }
            let add = x + after + 1;
            if add < m.w && m.bits[row + add] {
                on += 1;
            }
        }
    }
    let mut b = Mask::new(m.w, m.h);
    for x in 0..m.w {
        let mut on = 0usize;
        for y in 0..(after + 1).min(m.h) {
            if a.bits[y * m.w + x] {
                on += 1;
            }
        }
        for y in 0..m.h {
            b.bits[y * m.w + x] = on > 0;
            if y >= before && a.bits[(y - before) * m.w + x] {
                on -= 1;
            }
            let add = y + after + 1;
            if add < m.h && a.bits[add * m.w + x] {
                on += 1;
            }
        }
    }
    b
}


/// Label the set pixels. Connectivity matters and the two libraries differ:
/// SciPy's `ndimage.label` is 4-connected by default, OpenCV's
/// `connectedComponents` is 8-connected. Using 4 where the Python used OpenCV
/// split one piece of writing into two on a real page.
pub fn label4(m: &Mask) -> (Vec<u32>, usize) {
    label_conn(m, false)
}

pub fn label8(m: &Mask) -> (Vec<u32>, usize) {
    label_conn(m, true)
}

fn label_conn(m: &Mask, eight: bool) -> (Vec<u32>, usize) {
    let mut lab = vec![0u32; m.w * m.h];
    let mut next = 0u32;
    let mut stack: Vec<usize> = Vec::new();
    for start in 0..m.bits.len() {
        if !m.bits[start] || lab[start] != 0 {
            continue;
        }
        next += 1;
        lab[start] = next;
        stack.push(start);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % m.w, i / m.w);
            let push = |nx: usize, ny: usize, lab: &mut Vec<u32>, st: &mut Vec<usize>| {
                let j = ny * m.w + nx;
                if m.bits[j] && lab[j] == 0 {
                    lab[j] = next;
                    st.push(j);
                }
            };
            if x > 0 {
                push(x - 1, y, &mut lab, &mut stack);
            }
            if x + 1 < m.w {
                push(x + 1, y, &mut lab, &mut stack);
            }
            if y > 0 {
                push(x, y - 1, &mut lab, &mut stack);
            }
            if y + 1 < m.h {
                push(x, y + 1, &mut lab, &mut stack);
            }
            if eight {
                for (dx, dy) in [(-1i64, -1i64), (1, -1), (-1, 1), (1, 1)] {
                    let nx = x as i64 + dx;
                    let ny = y as i64 + dy;
                    if nx >= 0 && ny >= 0 && (nx as usize) < m.w && (ny as usize) < m.h {
                        push(nx as usize, ny as usize, &mut lab, &mut stack);
                    }
                }
            }
        }
    }
    (lab, next as usize)
}


/// Boxes of every labelled region: (x0, y0, x1, y1, pixel count).
pub fn boxes(lab: &[u32], n: usize, w: usize) -> Vec<(usize, usize, usize, usize, usize)> {
    let mut out = vec![(usize::MAX, usize::MAX, 0usize, 0usize, 0usize); n + 1];
    for (i, &l) in lab.iter().enumerate() {
        if l == 0 {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let e = &mut out[l as usize];
        e.0 = e.0.min(x);
        e.1 = e.1.min(y);
        e.2 = e.2.max(x + 1);
        e.3 = e.3.max(y + 1);
        e.4 += 1;
    }
    out.remove(0);
    out
}

/// Manga reading order: right to left, top to bottom, rows grouped by how much
/// they overlap vertically.
pub fn reading_order(mut boxes: Vec<[usize; 4]>) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..boxes.len()).collect();
    idx.sort_by_key(|&i| boxes[i][1]);
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for &i in &idx {
        let (y0, y1) = (boxes[i][1], boxes[i][3]);
        let mut placed = false;
        for row in rows.iter_mut() {
            let ry0 = row.iter().map(|&j| boxes[j][1]).min().unwrap();
            let ry1 = row.iter().map(|&j| boxes[j][3]).max().unwrap();
            let over = y1.min(ry1) as i64 - y0.max(ry0) as i64;
            if over > (0.35 * (y1 - y0).min(ry1 - ry0) as f64) as i64 {
                row.push(i);
                placed = true;
                break;
            }
        }
        if !placed {
            rows.push(vec![i]);
        }
    }
    let mut order = Vec::new();
    for mut row in rows {
        row.sort_by_key(|&j| std::cmp::Reverse(boxes[j][2]));
        order.extend(row);
    }
    boxes.clear();
    order
}

/// SciPy's `binary_dilation(..., iterations=n)`: a plus-shaped step, repeated.
/// Two steps make a diamond two pixels across, which is not the same as the
/// 5x5 square a single square kernel would give.
pub fn dilate_cross(m: &Mask, iters: usize) -> Mask {
    let mut cur = m.clone();
    for _ in 0..iters {
        let mut next = Mask::new(m.w, m.h);
        for y in 0..m.h {
            for x in 0..m.w {
                let i = y * m.w + x;
                if cur.bits[i]
                    || (x > 0 && cur.bits[i - 1])
                    || (x + 1 < m.w && cur.bits[i + 1])
                    || (y > 0 && cur.bits[i - m.w])
                    || (y + 1 < m.h && cur.bits[i + m.w])
                {
                    next.bits[i] = true;
                }
            }
        }
        cur = next;
    }
    cur
}

/// SciPy's `binary_erosion(..., iterations=n)`: the plus-shaped step again,
/// this time eating the shape in from its edge.
pub fn erode_cross(m: &Mask, iters: usize) -> Mask {
    let mut cur = m.clone();
    for _ in 0..iters {
        let mut next = Mask::new(m.w, m.h);
        for y in 0..m.h {
            for x in 0..m.w {
                let i = y * m.w + x;
                if !cur.bits[i] {
                    continue;
                }
                // outside the page counts as empty, which is what scipy does
                let keep = x > 0
                    && cur.bits[i - 1]
                    && x + 1 < m.w
                    && cur.bits[i + 1]
                    && y > 0
                    && cur.bits[i - m.w]
                    && y + 1 < m.h
                    && cur.bits[i + m.w];
                next.bits[i] = keep;
            }
        }
        cur = next;
    }
    cur
}
