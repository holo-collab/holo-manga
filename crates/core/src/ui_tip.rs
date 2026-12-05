//! Where a hover tip sits: under its button, unless that would cover another control, then
//! just under that control instead (or above the button when there is no room below).

use super::*;

/// The tip's box for the button `at`, `size` big, in a window of `win`, `d` the density;
/// `avoid` is every other control. All in window positions.
pub fn tip_box(at: Rect, size: (f32, f32), win: (f32, f32), d: f32, avoid: &[Rect]) -> Rect {
    let (bw, bh) = size;
    let bx = (at.x + (at.w - bw) * 0.5).clamp(4.0 * d, (win.0 - bw - 4.0 * d).max(4.0 * d));
    let hits = |y: f32| -> Option<f32> {
        let me = Rect::new(bx, y, bw, bh);
        avoid
            .iter()
            .filter(|a| **a != at && a.x < me.x + me.w && a.x + a.w > me.x && a.y < me.y + me.h && a.y + a.h > me.y)
            .map(|a| a.y + a.h)
            .fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.max(v))))
    };
    let mut y = at.y + at.h + 6.0 * d;
    for _ in 0..4 {
        match hits(y) {
            Some(bottom) => y = bottom + 4.0 * d,
            None => break,
        }
    }
    if y + bh < win.1 - 4.0 * d {
        Rect::new(bx, y, bw, bh)
    } else {
        Rect::new(bx, at.y - bh - 6.0 * d, bw, bh)
    }
}

impl AppState {
    /// Every control's rectangle in window positions (what a tip must not cover). Worked out
    /// only when a tip is about to be drawn.
    pub fn tip_avoid_rects(&self) -> Vec<Rect> {
        let sh = self.frame_shift();
        self.hover_spots_at_probe(None).into_iter().map(|s| Rect::new(s.rect.x + sh, s.rect.y, s.rect.w, s.rect.h)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tip_goes_under_its_button_when_nothing_is_there() {
        let at = Rect::new(20.0, 30.0, 44.0, 44.0);
        let b = tip_box(at, (90.0, 28.0), (1000.0, 700.0), 1.0, &[at]);
        assert_eq!((b.y, b.h), (80.0, 28.0));
        assert!(b.x >= 4.0);
    }

    #[test]
    fn a_tip_never_covers_another_control_beside_its_button() {
        let back = Rect::new(20.0, 30.0, 44.0, 44.0);
        // The chips row right under Back.
        let chips = [Rect::new(20.0, 80.0, 90.0, 36.0), Rect::new(118.0, 80.0, 60.0, 36.0), Rect::new(186.0, 80.0, 110.0, 36.0)];
        let mut avoid = vec![back];
        avoid.extend(chips);
        let b = tip_box(back, (90.0, 28.0), (1000.0, 700.0), 1.0, &avoid);
        for c in chips {
            assert!(b.y >= c.y + c.h || b.x + b.w <= c.x || b.x >= c.x + c.w, "tip {b:?} covers {c:?}");
        }
        assert!(b.y + b.h <= 700.0 - 4.0 && b.y >= 0.0);
    }

    #[test]
    fn with_no_room_below_the_tip_goes_above() {
        let at = Rect::new(500.0, 660.0, 44.0, 30.0);
        let b = tip_box(at, (90.0, 28.0), (1000.0, 700.0), 1.0, &[at]);
        assert!(b.y + b.h <= at.y);
    }
}
