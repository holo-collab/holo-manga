//! Opening and leaving a page (Modern): the page that comes in slides from the right while the
//! one it covers drifts left and fades, and the other way on Back. Only the page moves; the
//! glass controls (header, bars) are drawn after it and stay where they are. The old page is the
//! last frame's picture of it (what was drawn before its controls), kept while no slide is on.

use manga_core::ui::AppState;
use manga_draw::batch::{Batch, Instance};
use manga_core::motion::lerp;
use manga_draw::{Rect, Rgba};
use crate::palette::palette;
use std::cell::RefCell;

thread_local! {
    static OLD_PAGE: RefCell<Vec<Instance>> = const { RefCell::new(Vec::new()) };
    /// The header's trailing capsule as drawn last frame (before any slide): its place and
    /// everything drawn on it.
    static OLD_TRAIL: RefCell<(Option<Rect>, Vec<Instance>)> = const { RefCell::new((None, Vec::new())) };
}

fn centre_in(i: &Instance, r: Rect) -> bool {
    let (cx, cy) = (i.rect[0] + i.rect[2] * 0.5, i.rect[1] + i.rect[3] * 0.5);
    cx >= r.x && cx <= r.x + r.w && cy >= r.y && cy <= r.y + r.h
}

/// The capsule's own shape (glass, edge, shadow) is as big as the capsule; the rest on it is
/// icons.
fn is_body(i: &Instance, r: Rect) -> bool {
    i.rect[2] >= r.w * 0.9 && i.rect[3] >= r.h * 0.9
}

/// 1 when the middle of `i` is well inside `cap`, falling to 0 at its edge: an icon is not drawn
/// outside the glass it sits on, whichever size the glass is at that moment.
fn inside_factor(i: &Instance, cap: Rect) -> f32 {
    let cx = i.rect[0] + i.rect[2] * 0.5;
    let room = (cx - cap.x).min(cap.x + cap.w - cx);
    (room / (i.rect[2] * 0.5).max(1.0)).clamp(0.0, 1.0)
}

fn faded(mut i: Instance, a: f32) -> Instance {
    for c in &mut i.color {
        *c *= a;
    }
    i
}

/// The trailing capsule on a page change: it changes size in place (with the page's spring)
/// and its icons cross-fade; one that was not there forms, one that is not there any more
/// dissolves. `now` is where the capsule is now, `from` where it was (None for neither).
fn trailing_change(batch: &mut Batch, st: &AppState, now: Option<Rect>, q: f32) {
    let (old_rect, old_items) = OLD_TRAIL.with(|o| o.borrow().clone());
    let cf = batch.controls_from();
    if let Some(t) = now {
        // What is drawn on the new capsule.
        let from = old_rect.unwrap_or(t);
        let to = Rect::new(lerp(from.x, t.x, q), lerp(from.y, t.y, q), lerp(from.w, t.w, q), lerp(from.h, t.h, q));
        let (kx, ky) = (to.w / t.w.max(1.0), to.h / t.h.max(1.0));
        let appear = if old_rect.is_some() { 1.0 } else { q };
        let n = batch.len();
        batch.map_range(cf, n, |i| {
            if !centre_in(&i, t) {
                return i;
            }
            if is_body(&i, t) {
                let mut j = i;
                j.rect = [to.x + (i.rect[0] - t.x) * kx, to.y + (i.rect[1] - t.y) * ky, i.rect[2] * kx, i.rect[3] * ky];
                faded(j, appear)
            } else {
                faded(i, q * inside_factor(&i, to))
            }
        });
    }
    if let Some(o) = old_rect {
        // The old capsule's icons fade out where they were; a capsule that is gone fades whole.
        let gone = now.is_none();
        let n = batch.len();
        let _ = n;
        // ... and only while they are still over the glass (the capsule's size now).
        let cap = match now {
            Some(t) => Rect::new(lerp(o.x, t.x, q), lerp(o.y, t.y, q), lerp(o.w, t.w, q), lerp(o.h, t.h, q)),
            None => o,
        };
        batch.insert_at(usize::MAX, old_items.iter().filter(|i| gone || !is_body(i, o)).map(|i| faded(*i, (1.0 - q) * inside_factor(i, cap))));
    }
    let _ = st;
}

/// Called once per frame when the page and its controls are drawn: puts the slide in, or, when
/// no slide is on, keeps this frame's page as the one a later slide will start from.
pub(crate) fn finish(batch: &mut Batch, st: &AppState) {
    batch.mark_controls();
    if !palette(st).round {
        return;
    }
    OLD_PAGE.with(|old| match st.page_slide_now(st.width) {
        Some(s) => {
            let old = old.borrow();
            batch.slide_page(&old, s.old_dx, s.old_a, s.new_dx, s.new_a);
            trailing_change(batch, st, st.header_rects().trailing.filter(|_| header_on(st)), st.page_change_progress());
            // Under both pages: their own colour fading must not show the window behind.
            let under = Rgba::hex(crate::draw_ui::bg(st));
            batch.rect_first(Rect::new(0.0, 0.0, st.width, st.height), under, 0.0);
        }
        None => {
            let mut old = old.borrow_mut();
            old.clear();
            old.extend_from_slice(batch.page_part());
            OLD_TRAIL.with(|o| {
                let mut o = o.borrow_mut();
                o.1.clear();
                o.0 = st.header_rects().trailing.filter(|_| header_on(st));
                if let Some(t) = o.0 {
                    let cf = batch.controls_from();
                    let n = batch.len();
                    o.1.extend(batch.range(cf, n).iter().filter(|i| centre_in(i, t)).copied());
                }
            });
        }
    });
}

/// The page has a header with controls at its right (not the reader, the player or the
/// first-start pages, which never get here).
fn header_on(st: &AppState) -> bool {
    st.header_rects().trailing.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capsule(b: &mut Batch, r: Rect) {
        b.rect(r, Rgba::hex(0xffffff), r.h * 0.5);
        b.circle(r.x + r.w * 0.5, r.y + r.h * 0.5, 4.0, Rgba::hex(0x000000));
    }

    #[test]
    fn the_trailing_capsule_resizes_in_place_and_its_icons_cross_fade() {
        let st = AppState::new(1.0);
        let (old, new) = (Rect::new(300.0, 10.0, 100.0, 44.0), Rect::new(340.0, 10.0, 60.0, 44.0));
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0x123456), 0.0);
        b.mark_controls();
        capsule(&mut b, old);
        let cf = b.controls_from();
        OLD_TRAIL.with(|o| *o.borrow_mut() = (Some(old), b.range(cf, b.len()).to_vec()));
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0x123456), 0.0);
        b.mark_controls();
        capsule(&mut b, new);
        trailing_change(&mut b, &st, Some(new), 0.5);
        let it = b.instances();
        assert_eq!(it.len(), 4, "page, body, new icon, old icon");
        assert!(it[1].rect[2] > 60.0 && it[1].rect[2] < 100.0, "the body is between the two sizes: {}", it[1].rect[2]);
        assert!((it[2].color[3] - 0.5).abs() < 1e-6, "the new icon fades in");
        assert!(it[3].color[3] > 0.0 && it[3].color[3] <= 0.5 && it[3].rect[0] > 340.0, "the old icon fades out where it was");
        // An old icon that the shrinking capsule has left behind is not drawn at all.
        let mut b = Batch::new();
        b.mark_controls();
        capsule(&mut b, new);
        trailing_change(&mut b, &st, Some(new), 0.5);
        let old_icon_cx = 350.0;
        let cap_left = lerp(300.0, 340.0, 0.5);
        assert!(old_icon_cx > cap_left, "(the icon is inside at this moment)");
        let mut b = Batch::new();
        b.mark_controls();
        let (far_old, far_new) = (Rect::new(300.0, 10.0, 100.0, 44.0), Rect::new(360.0, 10.0, 40.0, 44.0));
        capsule(&mut b, far_new);
        OLD_TRAIL.with(|o| {
            let mut items = Vec::new();
            let mut tmp = Batch::new();
            tmp.circle(310.0, 32.0, 4.0, Rgba::hex(0x000000));
            tmp.rect(far_old, Rgba::hex(0xffffff), 22.0);
            items.extend_from_slice(tmp.instances());
            *o.borrow_mut() = (Some(far_old), items);
        });
        trailing_change(&mut b, &st, Some(far_new), 0.8);
        assert_eq!(b.instances().last().unwrap().color[3], 0.0, "an old icon outside the capsule is gone");
        // Done: the body is the new capsule and the old icon is gone.
        let mut b = Batch::new();
        b.mark_controls();
        capsule(&mut b, new);
        trailing_change(&mut b, &st, Some(new), 1.0);
        assert_eq!(b.instances()[0].rect, [340.0, 10.0, 60.0, 44.0]);
        assert_eq!(b.instances().last().unwrap().color[3], 0.0, "the old icon is fully gone");
    }
}
