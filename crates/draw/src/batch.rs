//! Everything drawn in a frame, as one list of instances for one draw call.

use bytemuck::{Pod, Zeroable};

use crate::{Rect, Rgba};

pub const KIND_SHAPE: f32 = 0.0;
pub const KIND_IMAGE: f32 = 1.0;
pub const KIND_GLYPH: f32 = 2.0;
/// Shows the blurred copy of the screen behind it under a tint (see `Renderer::capture_backdrop`).
pub const KIND_FROST: f32 = 3.0;
/// Real glass: the page behind it bends at the rim, a soft blurred middle, tint, light edge (see
/// `glass`). Needs the backdrop, which the renderer captures before the first glass shape.
pub const KIND_GLASS: f32 = 4.0;
/// `params.z` of a glass piece that is a tab mark: a lens (anything over 0.5 is) with a capsule's
/// look of its own that it turns into continuously (see `Batch::glass_mark`).
pub const GLASS_MARK: f32 = 2.0;
/// How much of the glass's usual blur a lens keeps: a small share, so the words and the track
/// under it stay readable as they bend.
pub const LENS_BLUR: f32 = 0.18;

/// One shape, image or glyph. The shader reads exactly this layout.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Instance {
    /// x, y, w, h in pixels.
    pub rect: [f32; 4],
    /// Premultiplied colour (for images: opacity in every channel).
    pub color: [f32; 4],
    /// u0, v0, u1, v1 in the atlas, 0..=1.
    pub uv: [f32; 4],
    /// Corner radius, border width (0 = filled), softness (0 = crisp), kind.
    pub params: [f32; 4],
    /// Image mask radius (0 = square); the rest is reserved.
    pub extra: [f32; 4],
}

fn moved_faded(mut i: Instance, dx: f32, a: f32) -> Instance {
    i.rect[0] += dx;
    // Premultiplied: fading is scaling every channel (images carry their opacity the same way).
    for c in &mut i.color {
        *c *= a;
    }
    i
}

thread_local! {
    /// Square mode: every rounded shape is drawn with square corners. Classic in a computer's
    /// window draws Modern's places in its own flat, square style; the screen code turns this on
    /// for that frame. Dots and strokes (`circle`, `stroke`) stay round: they are icon parts.
    static SQUARE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Turns square mode on or off for the frames drawn on this thread.
pub fn set_square(on: bool) {
    SQUARE.with(|s| s.set(on));
}

fn sq(radius: f32) -> f32 {
    if SQUARE.with(|s| s.get()) { 0.0 } else { radius }
}

#[derive(Default)]
pub struct Batch {
    items: Vec<Instance>,
    /// Where the page's own controls (header, bars) begin: everything before is the page.
    controls: Option<usize>,
    /// Pieces drawn in the page that must be painted after all of it (a glass lens over a
    /// control: it bends what is under it, so everything under it must already be there): the
    /// ranges of `items`, in the order they were given.
    late: Vec<(usize, usize)>,
}

impl Batch {
    pub fn new() -> Batch {
        Batch::default()
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.controls = None;
        self.late.clear();
    }

    /// What was drawn from `from` up to now is painted after the rest of the page, just before
    /// its controls (see `in_draw_order`). Nothing is stored for a frame that has none.
    pub fn defer(&mut self, from: usize) {
        let to = self.items.len();
        if to > from {
            self.late.push((from, to));
        }
    }

    /// The items in the order they are painted: the pieces given to `defer` that lie in the page
    /// (before its controls) move to where the controls begin, so a glass lens sees the whole
    /// page and the header's wash still sees it too. None when nothing was deferred.
    pub fn in_draw_order(&self) -> Option<Vec<Instance>> {
        if self.late.is_empty() {
            return None;
        }
        let c = self.controls_from();
        let moved: Vec<(usize, usize)> = self.late.iter().copied().filter(|&(_, to)| to <= c).collect();
        if moved.is_empty() {
            return None;
        }
        let mut out = Vec::with_capacity(self.items.len());
        let is_moved = |k: usize| moved.iter().any(|&(a, b)| k >= a && k < b);
        for (k, it) in self.items.iter().enumerate().take(c) {
            if !is_moved(k) {
                out.push(*it);
            }
        }
        for &(a, b) in &moved {
            out.extend_from_slice(&self.items[a..b]);
        }
        out.extend_from_slice(&self.items[c..]);
        Some(out)
    }

    /// Says that what is drawn from here on is the page's controls (header, bars) and not the
    /// page itself. The first call of a frame counts; later ones change nothing.
    pub fn mark_controls(&mut self) {
        if self.controls.is_none() {
            self.controls = Some(self.items.len());
        }
    }

    /// What is drawn from `at` on (a panel over the page) is painted over the lenses drawn before
    /// it, not under them: the controls begin there, unless they already begin earlier.
    pub fn controls_no_later_than(&mut self, at: usize) {
        if self.controls.is_none_or(|c| c > at) {
            self.controls = Some(at.min(self.items.len()));
        }
    }

    /// The page, as drawn so far: everything before its controls.
    pub fn page_part(&self) -> &[Instance] {
        &self.items[..self.controls.unwrap_or(self.items.len()).min(self.items.len())]
    }

    /// Where the page's controls begin (the end of the page when none were marked).
    pub fn controls_from(&self) -> usize {
        self.controls.unwrap_or(self.items.len()).min(self.items.len())
    }

    /// What was drawn from `from` up to `to`.
    pub fn range(&self, from: usize, to: usize) -> &[Instance] {
        let to = to.min(self.items.len());
        &self.items[from.min(to)..to]
    }

    /// Changes everything drawn from `from` up to `to` with `f` (an overlay opening or closing
    /// moves and fades what it drew).
    pub fn map_range(&mut self, from: usize, to: usize, mut f: impl FnMut(Instance) -> Instance) {
        let to = to.min(self.items.len());
        for i in &mut self.items[from.min(to)..to] {
            *i = f(*i);
        }
    }

    /// Cuts what was drawn from `from` on at the lines `y0` (top) and `y1` (bottom), by pixels:
    /// a glyph is cut together with its picture in the atlas, a flat rectangle (a divider) is
    /// cut to size, and a small round shape (a tick disc, a dot of an icon) shows while more
    /// than half of it is inside. What lies wholly outside is hidden. Rounded bars (a highlight)
    /// are not cut here: their owner draws them already cut (`rect_tb`).
    pub fn clip_y(&mut self, from: usize, y0: f32, y1: f32) {
        let from = from.min(self.items.len());
        for i in &mut self.items[from..] {
            let (top, h) = (i.rect[1], i.rect[3]);
            if h <= 0.0 {
                continue;
            }
            let (a, b) = (top.max(y0), (top + h).min(y1));
            if b - a <= 0.0 {
                i.color = [0.0; 4];
                continue;
            }
            if (b - a - h).abs() < 0.001 {
                continue;
            }
            let flat = i.params[3] == KIND_GLYPH || (i.params[3] == KIND_SHAPE && i.params[0] <= 0.5 * i.rect[2].min(h) * 0.2);
            if flat {
                if i.params[3] == KIND_GLYPH {
                    let (v0, v1) = (i.uv[1], i.uv[3]);
                    i.uv[1] = v0 + (v1 - v0) * (a - top) / h;
                    i.uv[3] = v0 + (v1 - v0) * (b - top) / h;
                }
                i.rect[1] = a;
                i.rect[3] = b - a;
            } else if b - a < h * 0.5 {
                i.color = [0.0; 4];
            }
        }
    }

    /// What was drawn from `from` up to `to` is painted last, after everything drawn since (a
    /// question over the page that was drawn before the side panel).
    pub fn move_to_end(&mut self, from: usize, to: usize) {
        let to = to.min(self.items.len());
        let from = from.min(to);
        let n = to - from;
        if n == 0 || to == self.items.len() {
            return;
        }
        let moved: Vec<Instance> = self.items.drain(from..to).collect();
        let tail = self.items.len();
        self.items.extend(moved);
        let after = |k: usize| if k >= to { k - n } else if k >= from { k - from + tail } else { k };
        if let Some(c) = self.controls.as_mut() {
            if *c >= to {
                *c -= n;
            }
        }
        for r in &mut self.late {
            let (a, b) = (r.0, r.1);
            if a >= from && b <= to {
                *r = (after(a), after(a) + (b - a));
            } else if a >= to {
                *r = (a - n, b - n);
            }
        }
    }

    /// Puts `items` in at `at`, as if they had been drawn there (a closing overlay's last
    /// picture).
    pub fn insert_at(&mut self, at: usize, items: impl Iterator<Item = Instance>) {
        let at = at.min(self.items.len());
        let n0 = self.items.len();
        self.items.splice(at..at, items);
        let added = self.items.len() - n0;
        if let Some(c) = self.controls.as_mut() {
            if *c >= at {
                *c += added;
            }
        }
        for r in &mut self.late {
            if r.0 >= at {
                r.0 += added;
                r.1 += added;
            }
        }
    }

    /// A rectangle drawn under everything so far.
    pub fn rect_first(&mut self, r: Rect, color: Rgba, radius: f32) {
        let was = self.items.len();
        self.rect(r, color, radius);
        let last = self.items.pop().unwrap();
        debug_assert_eq!(was, self.items.len());
        self.items.insert(0, last);
        if let Some(c) = self.controls.as_mut() {
            *c += 1;
        }
    }

    /// Slides the page: the old one (its pictures, `old`) goes under the new one, each moved
    /// by its own `dx` and faded by its own `a`; the controls are not touched. No new memory
    /// is taken once `self` has grown to the frame's size.
    pub fn slide_page(&mut self, old: &[Instance], old_dx: f32, old_a: f32, new_dx: f32, new_a: f32) {
        let c = self.controls.unwrap_or(self.items.len()).min(self.items.len());
        for i in &mut self.items[..c] {
            *i = moved_faded(*i, new_dx, new_a);
        }
        self.items.splice(0..0, old.iter().map(|i| moved_faded(*i, old_dx, old_a)));
        self.controls = Some(c + old.len());
    }

    pub fn instances(&self) -> &[Instance] {
        &self.items
    }

    fn push(&mut self, r: Rect, color: [f32; 4], uv: [f32; 4], params: [f32; 4], extra: [f32; 4]) {
        self.items.push(Instance { rect: [r.x, r.y, r.w, r.h], color, uv, params, extra });
    }

    /// How many things are drawn so far.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Moves everything drawn since `from` right by `dx`: a page laid out in a narrower
    /// window, placed beside the desktop's sidebar.
    pub fn shift_x(&mut self, from: usize, dx: f32) {
        let from = from.min(self.items.len());
        for i in &mut self.items[from..] {
            i.rect[0] += dx;
        }
    }

    /// Scales everything drawn since `from` by `k` about the point (`cx`, `cy`): sizes, places and corner radii.
    pub fn scale_about(&mut self, from: usize, cx: f32, cy: f32, k: f32) {
        let from = from.min(self.items.len());
        for i in &mut self.items[from..] {
            i.rect = [cx + (i.rect[0] - cx) * k, cy + (i.rect[1] - cy) * k, i.rect[2] * k, i.rect[3] * k];
            i.params[0] *= k;
        }
    }

    /// Moves everything drawn since `from` down by `dy`.
    pub fn shift_y(&mut self, from: usize, dy: f32) {
        let from = from.min(self.items.len());
        for i in &mut self.items[from..] {
            i.rect[1] += dy;
        }
    }

    pub fn rect(&mut self, r: Rect, color: Rgba, radius: f32) {
        self.push(r, color.premul(), [0.0; 4], [sq(radius), 0.0, 0.0, KIND_SHAPE], [0.0; 4]);
    }

    /// A rounded rectangle that square mode leaves alone: a miniature of the other look inside a picture
    /// (Appearance's Modern tile on Classic's flat page).
    pub fn rect_raw(&mut self, r: Rect, color: Rgba, radius: f32) {
        self.push(r, color.premul(), [0.0; 4], [radius, 0.0, 0.0, KIND_SHAPE], [0.0, 0.0, radius, 1.0]);
    }

    /// A rectangle with one radius on its top corners and another on its bottom ones: a row
    /// in the middle of a card is square, the first and last carry the card's corners.
    pub fn rect_tb(&mut self, r: Rect, color: Rgba, top: f32, bottom: f32) {
        self.push(r, color.premul(), [0.0; 4], [sq(top), 0.0, 0.0, KIND_SHAPE], [0.0, 0.0, sq(bottom), 1.0]);
    }

    pub fn circle(&mut self, cx: f32, cy: f32, radius: f32, color: Rgba) {
        let r = Rect::new(cx - radius, cy - radius, radius * 2.0, radius * 2.0);
        self.push(r, color.premul(), [0.0; 4], [radius, 0.0, 0.0, KIND_SHAPE], [0.0; 4]);
    }

    /// An outline whose rounding square mode leaves alone: the rings and rounded boxes inside
    /// Classic's icons are drawn as they always were.
    pub fn outline_raw(&mut self, r: Rect, color: Rgba, radius: f32, width: f32) {
        self.push(r, color.premul(), [0.0; 4], [radius, width, 0.0, KIND_SHAPE], [0.0; 4]);
    }

    pub fn outline(&mut self, r: Rect, color: Rgba, radius: f32, width: f32) {
        self.push(r, color.premul(), [0.0; 4], [sq(radius), width, 0.0, KIND_SHAPE], [0.0; 4]);
    }

    /// Axis-aligned lines only.
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Rgba) {
        debug_assert!(x0 == x1 || y0 == y1, "only horizontal or vertical lines");
        let (dx, dy) = ((x1 - x0).abs(), (y1 - y0).abs());
        let r = if dx >= dy {
            Rect::new(x0.min(x1), y0 - width / 2.0, dx, width)
        } else {
            Rect::new(x0 - width / 2.0, y0.min(y1), width, dy)
        };
        self.rect(r, color, 0.0);
    }

    /// A line at any angle, drawn as round dots close enough to read as one stroke.
    /// Use opaque colours: where dots overlap, see-through ones would show bumps.
    pub fn stroke(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Rgba) {
        let len = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
        let steps = (len / (width * 0.25).max(0.5)).ceil().max(1.0) as usize;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            let dot = Rect::new(x - width / 2.0, y - width / 2.0, width, width);
            self.push(dot, color.premul(), [0.0; 4], [width / 2.0, 0.0, 0.0, KIND_SHAPE], [0.0; 4]);
        }
    }

    /// A soft halo `spread` px wide around `r`.
    pub fn glow(&mut self, r: Rect, color: Rgba, radius: f32, spread: f32) {
        let g = Rect::new(r.x - spread, r.y - spread, r.w + spread * 2.0, r.h + spread * 2.0);
        self.push(g, color.premul(), [0.0; 4], [sq(radius) + spread, 0.0, spread, KIND_SHAPE], [0.0; 4]);
    }

    /// An icon from the icon atlas, optionally masked to a rounded shape.
    pub fn image(&mut self, r: Rect, uv: [f32; 4], mask_radius: f32, opacity: f32) {
        self.push(r, [opacity; 4], uv, [0.0, 0.0, 0.0, KIND_IMAGE], [sq(mask_radius), 0.0, 0.0, 0.0]);
    }

    /// Frosted glass: the blurred screen behind `r`, under `tint`, clipped to the rounded rect.
    pub fn frost(&mut self, r: Rect, radius: f32, tint: Rgba) {
        self.push(r, tint.premul(), [0.0; 4], [sq(radius), 0.0, 0.0, KIND_FROST], [0.0; 4]);
    }

    /// Real glass over the page behind it (see `glass`): `tint` is the glass colour (its alpha the
    /// strength), `dark` the theme, `density` the screen's dp size in pixels, `live` the values
    /// that move.
    pub fn glass(&mut self, r: Rect, radius: f32, tint: [f32; 4], dark: bool, density: f32, live: crate::glass::Live) {
        self.push(
            r,
            tint,
            [live.thickness, live.materialise, live.press, if dark { 1.0 } else { 0.0 }],
            [sq(radius), 0.0, 0.0, KIND_GLASS],
            [live.touch.0, live.touch.1, 0.0, density],
        );
    }

    /// `glass` that also takes `frost` (0..1) of the wide frost large glass has: a light bar over covers and pale gaps.
    #[allow(clippy::too_many_arguments)]
    pub fn glass_frosted(&mut self, r: Rect, radius: f32, tint: [f32; 4], dark: bool, density: f32, live: crate::glass::Live, frost: f32) {
        self.push(
            r,
            tint,
            [live.thickness, live.materialise, live.press, if dark { 1.0 } else { 0.0 }],
            [sq(radius), 0.0, 0.0, KIND_GLASS],
            // extra.z: 1 is flat glass, a negative one the share of wide frost to take (a pane's params.y is its forming).
            [live.touch.0, live.touch.1, -frost.clamp(0.0, 1.0), density],
        );
    }

    /// Real glass for a small moving piece in the page (a control's thumb or knob): the same
    /// glass, marked as a lens so the renderer paints it after the whole page and does not split
    /// its capture for it.
    pub fn glass_lens(&mut self, r: Rect, radius: f32, tint: [f32; 4], dark: bool, density: f32, live: crate::glass::Live) {
        self.glass_lens_blur(r, radius, tint, dark, density, live, LENS_BLUR);
    }

    /// `glass_lens` with its own share of the glass's blur (`blur` 0..1). A lens that sits on
    /// other glass (the tab bar's mark) takes the whole blur, so inside it the page looks as it
    /// does in the glass around it and no sharp page shows through.
    #[allow(clippy::too_many_arguments)]
    pub fn glass_lens_blur(&mut self, r: Rect, radius: f32, tint: [f32; 4], dark: bool, density: f32, live: crate::glass::Live, blur: f32) {
        self.push(
            r,
            tint,
            [live.thickness, live.materialise, live.press, if dark { 1.0 } else { 0.0 }],
            [sq(radius), blur, 1.0, KIND_GLASS],
            [live.touch.0, live.touch.1, 0.0, density],
        );
    }

    /// A tab mark: the capsule of the tab bar or of the side rail, ONE shape that is the flat
    /// capsule at `lens` 0 and the glass lens at `lens` 1, every property (size is the caller's,
    /// the body's tint and strength, the bend, the light edge, the press light) changing
    /// continuously between them. `tint` is the lens's body (colour and strength); the capsule
    /// has the same colour darkened `rest_dark` (0..1, toward black) at `rest_alpha` strength.
    /// `fade` 0..1 draws the whole piece at that strength (the bar shrinking). Marked
    /// `params.z` 2, which the shaders read as a lens that also has its capsule. At `lens` 0 and
    /// `fade` 1 it looks exactly as a `rect` of the capsule's colour does.
    #[allow(clippy::too_many_arguments)]
    pub fn glass_mark(&mut self, r: Rect, radius: f32, tint: [f32; 4], rest_dark: f32, rest_alpha: f32, dark: bool, density: f32, thickness: f32, lens: f32, fade: f32, blur: f32) {
        self.push(
            r,
            tint,
            [thickness, lens, fade, if dark { 1.0 } else { 0.0 }],
            [radius, blur, GLASS_MARK, KIND_GLASS],
            [rest_dark, rest_alpha, 0.0, density],
        );
    }

    /// The same shape and light edge without a page behind it: `color` (its alpha how solid),
    /// no bend and no blur. Glass off, and glass over a picture that is not ours to blur.
    pub fn glass_flat(&mut self, r: Rect, radius: f32, color: [f32; 4], dark: bool, density: f32, live: crate::glass::Live) {
        self.push(
            r,
            color,
            [live.thickness, live.materialise, live.press, if dark { 1.0 } else { 0.0 }],
            [sq(radius), 0.0, 0.0, KIND_GLASS],
            [live.touch.0, live.touch.1, 1.0, density],
        );
    }

    /// Frosted glass that fades out downward: the blurred screen under `tint`, full strength
    /// down to `solid` (0..1 of the height) and fading to nothing at the bottom edge, so a
    /// page scrolling under a header goes from blurred to sharp without a line.
    pub fn frost_fade(&mut self, r: Rect, tint: Rgba, solid: f32) {
        self.push(r, tint.premul(), [0.0; 4], [0.0, 0.0, 0.0, KIND_FROST], [0.0, solid.clamp(0.01, 0.99), 0.0, 0.0]);
    }

    /// A glyph from the glyph atlas, tinted with `color`.
    pub fn glyph(&mut self, r: Rect, uv: [f32; 4], color: Rgba) {
        self.push(r, color.premul(), uv, [0.0, 0.0, 0.0, KIND_GLYPH], [0.0; 4]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_y_cuts_glyphs_with_their_picture_and_flat_bars_to_size_and_hides_what_is_outside() {
        let mut b = Batch::new();
        b.glyph(Rect::new(0.0, 10.0, 8.0, 20.0), [0.0, 0.0, 1.0, 1.0], Rgba::hex(0xffffff));
        b.rect(Rect::new(0.0, 0.0, 50.0, 1.0), Rgba::hex(0xffffff), 0.0);
        b.rect(Rect::new(0.0, 100.0, 50.0, 10.0), Rgba::hex(0xffffff), 0.0);
        b.circle(5.0, 28.0, 4.0, Rgba::hex(0xffffff));
        b.clip_y(0, 20.0, 90.0);
        let i = b.instances();
        assert_eq!(i[0].rect, [0.0, 20.0, 8.0, 10.0]);
        assert_eq!((i[0].uv[1], i[0].uv[3]), (0.5, 1.0));
        assert_eq!(i[1].color, [0.0; 4], "a bar outside is hidden");
        assert_eq!(i[2].color, [0.0; 4]);
        assert_ne!(i[3].color, [0.0; 4], "a disc more than half inside stays");
    }

    #[test]
    fn a_page_drawn_beside_the_sidebar_moves_right_and_nothing_else_does() {
        let mut b = Batch::new();
        b.rect(Rect::new(1.0, 2.0, 3.0, 4.0), Rgba::hex(0xffffff), 0.0);
        let from = b.len();
        b.glyph(Rect::new(10.0, 20.0, 5.0, 6.0), [0.0; 4], Rgba::hex(0xffffff));
        b.image(Rect::new(30.0, 40.0, 7.0, 8.0), [0.0; 4], 0.0, 1.0);
        b.shift_x(from, 100.0);
        let xs: Vec<[f32; 4]> = b.instances().iter().map(|i| i.rect).collect();
        assert_eq!(xs, vec![[1.0, 2.0, 3.0, 4.0], [110.0, 20.0, 5.0, 6.0], [130.0, 40.0, 7.0, 8.0]]);
    }

    use super::*;
    use crate::{Rect, Rgba};

    fn only(b: &Batch) -> Instance {
        assert_eq!(b.instances().len(), 1);
        b.instances()[0]
    }

    #[test]
    fn stroke_follows_a_diagonal_from_end_to_end() {
        let mut b = Batch::new();
        b.stroke(0.0, 30.0, 30.0, 0.0, 4.0, Rgba::hex(0xFFFFFF));
        let dots = b.instances();
        assert!(dots.len() >= 20, "close enough together to read as one line");
        let centre = |i: &Instance| (i.rect[0] + i.rect[2] / 2.0, i.rect[1] + i.rect[3] / 2.0);
        assert_eq!(centre(&dots[0]), (0.0, 30.0));
        assert_eq!(centre(dots.last().unwrap()), (30.0, 0.0));
        for d in dots {
            let (x, y) = centre(d);
            assert!((x + y - 30.0).abs() < 1e-3, "every dot sits on the line");
            assert_eq!((d.rect[2], d.rect[3], d.params[0]), (4.0, 4.0, 2.0), "round dots as wide as the line");
        }
    }

    #[test]
    fn instance_is_five_vec4s() {
        assert_eq!(std::mem::size_of::<Instance>(), 80);
    }

    #[test]
    fn rect_is_a_premultiplied_rounded_shape() {
        let mut b = Batch::new();
        b.rect(Rect::new(1.0, 2.0, 3.0, 4.0), Rgba::hex(0xFF0000).with_alpha(0.5), 6.0);
        let i = only(&b);
        assert_eq!(i.rect, [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(i.color, [0.5, 0.0, 0.0, 0.5]);
        assert_eq!(i.params, [6.0, 0.0, 0.0, KIND_SHAPE]);
    }

    #[test]
    fn circle_is_a_rect_with_half_size_radius() {
        let mut b = Batch::new();
        b.circle(50.0, 60.0, 10.0, Rgba::hex(0xFFFFFF));
        let i = only(&b);
        assert_eq!(i.rect, [40.0, 50.0, 20.0, 20.0]);
        assert_eq!(i.params, [10.0, 0.0, 0.0, KIND_SHAPE]);
    }

    #[test]
    fn outline_sets_border_width() {
        let mut b = Batch::new();
        b.outline(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0xFFFFFF), 3.0, 2.0);
        assert_eq!(only(&b).params, [3.0, 2.0, 0.0, KIND_SHAPE]);
    }

    #[test]
    fn glow_grows_by_spread_and_softens() {
        let mut b = Batch::new();
        b.glow(Rect::new(10.0, 10.0, 20.0, 20.0), Rgba::hex(0x33B5E5), 4.0, 8.0);
        let i = only(&b);
        assert_eq!(i.rect, [2.0, 2.0, 36.0, 36.0]);
        assert_eq!(i.params, [12.0, 0.0, 8.0, KIND_SHAPE]);
    }

    #[test]
    fn horizontal_and_vertical_lines() {
        let mut b = Batch::new();
        b.line(0.0, 5.0, 100.0, 5.0, 2.0, Rgba::hex(0xFFFFFF));
        b.line(7.0, 0.0, 7.0, 50.0, 1.0, Rgba::hex(0xFFFFFF));
        assert_eq!(b.instances()[0].rect, [0.0, 4.0, 100.0, 2.0]);
        assert_eq!(b.instances()[1].rect, [6.5, 0.0, 1.0, 50.0]);
    }

    #[test]
    fn image_and_glyph_kinds() {
        let mut b = Batch::new();
        b.image(Rect::new(0.0, 0.0, 48.0, 48.0), [0.0, 0.0, 0.5, 0.5], 24.0, 0.8);
        b.glyph(Rect::new(1.0, 1.0, 8.0, 12.0), [0.1, 0.1, 0.2, 0.2], Rgba::hex(0xFFFFFF));
        let img = b.instances()[0];
        assert_eq!(img.params[3], KIND_IMAGE);
        assert_eq!(img.uv, [0.0, 0.0, 0.5, 0.5]);
        assert_eq!(img.extra[0], 24.0);
        assert_eq!(img.color, [0.8; 4]);
        let gl = b.instances()[1];
        assert_eq!(gl.params[3], KIND_GLYPH);
        assert_eq!(gl.color, [1.0; 4]);
    }

    #[test]
    fn frost_is_a_tinted_rounded_shape_of_its_own_kind() {
        let mut b = Batch::new();
        b.frost(Rect::new(1.0, 2.0, 30.0, 40.0), 12.0, Rgba::hex(0xFF0000).with_alpha(0.5));
        let i = only(&b);
        assert_eq!(i.rect, [1.0, 2.0, 30.0, 40.0]);
        assert_eq!(i.color, [0.5, 0.0, 0.0, 0.5]);
        assert_eq!(i.params, [12.0, 0.0, 0.0, KIND_FROST]);
    }

    #[test]
    fn a_fading_frost_carries_where_it_starts_to_fade() {
        let mut b = Batch::new();
        b.frost_fade(Rect::new(0.0, 0.0, 10.0, 100.0), Rgba::hex(0x101010).with_alpha(0.6), 0.62);
        let i = only(&b);
        assert_eq!(i.params, [0.0, 0.0, 0.0, KIND_FROST]);
        assert_eq!(i.extra, [0.0, 0.62, 0.0, 0.0]);
        // A plain frost does not fade.
        let mut b = Batch::new();
        b.frost(Rect::new(0.0, 0.0, 10.0, 100.0), 0.0, Rgba::hex(0x101010).with_alpha(0.6));
        assert_eq!(only(&b).extra, [0.0; 4]);
    }

    #[test]
    fn clear_empties() {
        let mut b = Batch::new();
        b.circle(0.0, 0.0, 1.0, Rgba::hex(0));
        b.clear();
        assert!(b.instances().is_empty());
    }

    #[test]
    fn sliding_a_page_moves_and_fades_each_page_and_leaves_the_controls_alone() {
        let mut old = Batch::new();
        old.rect(Rect::new(10.0, 0.0, 5.0, 5.0), Rgba::hex(0xffffff), 0.0);
        let old: Vec<Instance> = old.instances().to_vec();
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 20.0, 20.0), Rgba::hex(0xffffff), 0.0);
        b.mark_controls();
        b.mark_controls();
        b.circle(1.0, 1.0, 1.0, Rgba::hex(0xff0000));
        b.slide_page(&old, -28.0, 0.5, 100.0, 0.25);
        let it = b.instances();
        assert_eq!(it.len(), 3);
        assert_eq!(it[0].rect[0], -18.0, "the old page, moved");
        assert_eq!(it[0].color[3], 0.5, "and faded");
        assert_eq!((it[1].rect[0], it[1].color[3]), (100.0, 0.25), "the new page");
        assert_eq!((it[2].rect[0], it[2].color[3]), (0.0, 1.0), "the control stays where it was, as bright");
        assert_eq!(b.page_part().len(), 2, "the controls still start after the pages");
    }

    #[test]
    fn a_deferred_lens_is_painted_after_the_whole_page_and_before_the_controls() {
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0xff0000), 0.0); // page, before the lens
        let a = b.len();
        b.glass_lens(Rect::new(1.0, 1.0, 4.0, 4.0), 2.0, [1.0, 1.0, 1.0, 0.3], false, 1.0, crate::glass::Live::default());
        b.defer(a);
        b.rect(Rect::new(20.0, 0.0, 10.0, 10.0), Rgba::hex(0x00ff00), 0.0); // page, after the lens
        b.mark_controls();
        b.rect(Rect::new(0.0, 0.0, 50.0, 5.0), Rgba::hex(0x0000ff), 0.0); // header
        let o = b.in_draw_order().expect("something was deferred");
        let kinds: Vec<f32> = o.iter().map(|i| i.params[3]).collect();
        assert_eq!(o.len(), 4);
        assert_eq!(kinds[2], KIND_GLASS, "the lens comes after both page pieces: {kinds:?}");
        assert_eq!(o[3].rect[2], 50.0, "and the header after the lens");
        assert_eq!((o[2].params[2], o[2].extra[2]), (1.0, 0.0), "real glass, marked as a lens");
        assert_eq!(b.instances().len(), 4, "the batch itself is as it was drawn");
    }

    #[test]
    fn a_panel_pinned_at_a_place_stays_over_the_lenses_drawn_before_it() {
        let mut b = Batch::new();
        let a = b.len();
        b.glass_lens(Rect::new(1.0, 1.0, 4.0, 4.0), 2.0, [1.0; 4], false, 1.0, crate::glass::Live::default());
        b.defer(a);
        let at = b.len();
        b.rect(Rect::new(0.0, 0.0, 99.0, 99.0), Rgba::hex(0x00ff00), 0.0); // the panel
        // Without a marker the page's lens is carried to the very end, over the panel.
        assert_eq!(b.in_draw_order().expect("deferred")[1].params[3], KIND_GLASS);
        b.controls_no_later_than(at);
        let o = b.in_draw_order().expect("deferred");
        assert_eq!(o[0].params[3], KIND_GLASS, "the lens first");
        assert_eq!(o[1].rect[2], 99.0, "then the panel over it");
    }

    #[test]
    fn nothing_deferred_means_no_reordering_and_a_lens_in_the_controls_stays_where_it_is() {
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0xff0000), 0.0);
        assert!(b.in_draw_order().is_none());
        b.mark_controls();
        let a = b.len();
        b.glass_lens(Rect::new(1.0, 1.0, 4.0, 4.0), 2.0, [1.0; 4], false, 1.0, crate::glass::Live::default());
        b.defer(a);
        assert!(b.in_draw_order().is_none(), "a lens drawn in the header is not moved out of it");
    }

    #[test]
    fn what_was_drawn_in_a_range_can_be_moved_to_be_painted_last() {
        let mut b = Batch::new();
        let w = |n: f32| Rect::new(0.0, 0.0, n, 1.0);
        b.rect(w(1.0), Rgba::hex(0xff0000), 0.0);
        b.mark_controls();
        b.controls_no_later_than(1);
        b.rect(w(2.0), Rgba::hex(0xff0000), 0.0);
        b.rect(w(3.0), Rgba::hex(0xff0000), 0.0);
        b.rect(w(4.0), Rgba::hex(0xff0000), 0.0);
        b.move_to_end(1, 3);
        let widths: Vec<f32> = b.instances().iter().map(|i| i.rect[2]).collect();
        assert_eq!(widths, vec![1.0, 4.0, 2.0, 3.0], "the two came last, in their order");
        assert_eq!(b.controls_from(), 1, "the page's controls begin where they did");
        let before = b.len();
        b.move_to_end(1, before);
        assert_eq!(b.len(), before, "a range already at the end changes nothing");
    }
}
