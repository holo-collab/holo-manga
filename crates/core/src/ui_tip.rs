//! Where a hover tip sits: under its button, unless that would cover another small control,
//! then just under that control instead, as long as that keeps it near its button (or above
//! the button when there is no room below).

use super::*;

/// A tip keeps off small controls (buttons, chips, name rows). Anything taller is a picture or
/// a card, and a tip over a corner of one hides nothing that matters.
pub const TIP_AVOID_MAX_H_DP: f32 = 72.0;
/// How far under its button a tip may be carried before it is no longer that button's tip.
pub const TIP_MAX_DROP_DP: f32 = 120.0;

/// The tip's box for the button `at`, `size` big, in a window of `win`, `d` the density;
/// `avoid` is every other control. All in window positions.
pub fn tip_box(at: Rect, size: (f32, f32), win: (f32, f32), d: f32, avoid: &[Rect]) -> Rect {
    let (bw, bh) = size;
    let bx = (at.x + (at.w - bw) * 0.5).clamp(4.0 * d, (win.0 - bw - 4.0 * d).max(4.0 * d));
    let hits = |y: f32| -> Option<f32> {
        let me = Rect::new(bx, y, bw, bh);
        avoid
            .iter()
            .filter(|a| **a != at && a.h <= TIP_AVOID_MAX_H_DP * d && a.x < me.x + me.w && a.x + a.w > me.x && a.y < me.y + me.h && a.y + a.h > me.y)
            .map(|a| a.y + a.h)
            .fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.max(v))))
    };
    let under = at.y + at.h + 6.0 * d;
    let mut y = under;
    for _ in 0..4 {
        match hits(y) {
            Some(bottom) => y = bottom + 4.0 * d,
            None => break,
        }
    }
    // Carried too far, or still on something: it is this button's tip, so it stays under it.
    if y - (at.y + at.h) > TIP_MAX_DROP_DP * d || hits(y).is_some() {
        y = under;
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
    fn a_tip_stays_near_its_button_on_a_page_full_of_rows_and_covers() {
        // The search page with results: chips, a source's name row, a row of covers, again.
        let back = Rect::new(20.0, 30.0, 44.0, 44.0);
        let mut avoid = vec![back, Rect::new(20.0, 80.0, 90.0, 36.0), Rect::new(118.0, 80.0, 60.0, 36.0)];
        let mut y = 124.0;
        for _ in 0..3 {
            avoid.push(Rect::new(0.0, y, 1000.0, 40.0));
            for k in 0..6 {
                avoid.push(Rect::new(20.0 + k as f32 * 150.0, y + 40.0, 140.0, 250.0));
            }
            y += 290.0;
        }
        let b = tip_box(back, (90.0, 28.0), (1000.0, 1100.0), 1.0, &avoid);
        // Clear of the chips and the name row, and not carried down the page past the covers.
        for small in avoid.iter().filter(|a| **a != back && a.h <= TIP_AVOID_MAX_H_DP) {
            assert!(b.y >= small.y + small.h || b.y + b.h <= small.y || b.x + b.w <= small.x || b.x >= small.x + small.w, "tip {b:?} covers {small:?}");
        }
        assert!(b.y - (back.y + back.h) <= TIP_MAX_DROP_DP, "tip {b:?} has left its button");
    }

    #[test]
    fn a_tip_that_would_have_to_go_too_far_stays_right_under_its_button() {
        let at = Rect::new(20.0, 30.0, 44.0, 44.0);
        // A wall of small controls under the button.
        let mut avoid = vec![at];
        for k in 0..8 {
            avoid.push(Rect::new(0.0, 78.0 + k as f32 * 40.0, 300.0, 38.0));
        }
        let b = tip_box(at, (90.0, 28.0), (1000.0, 700.0), 1.0, &avoid);
        assert_eq!(b.y, 80.0);
    }

    #[test]
    fn with_no_room_below_the_tip_goes_above() {
        let at = Rect::new(500.0, 660.0, 44.0, 30.0);
        let b = tip_box(at, (90.0, 28.0), (1000.0, 700.0), 1.0, &[at]);
        assert!(b.y + b.h <= at.y);
    }
}
