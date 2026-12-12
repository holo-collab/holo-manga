//! Picking covers or chapters (Modern with Frosted glass on): the tray takes over the tab bar's
//! glass and the picking header takes over the ordinary one by dissolving, not in one frame.
//! The body of the bar stays; what is on it changes places: the words and icons of the state
//! that is going fade out where they were (as last drawn at rest) while the ones that are
//! coming fade in. A tray with no bar under it (the title page) forms with its glass.

use manga_core::ui::AppState;
use manga_draw::batch::{Batch, Instance};
use manga_draw::Rect;
use std::cell::RefCell;

const HDR_NORMAL: usize = 0;
const HDR_PICK: usize = 1;
const BAR_NORMAL: usize = 2;
const BAR_PICK: usize = 3;

thread_local! {
    /// What each band drew the last time it was at rest in each state, with the band it was drawn in
/// (the tab bar and the tray need not be the same height: icons only below the tab bar's words).
    static SNAP: RefCell<[(Rect, Vec<Instance>); 4]> = RefCell::new(Default::default());
}

fn centre_in(i: &Instance, r: Rect) -> bool {
    let (cx, cy) = (i.rect[0] + i.rect[2] * 0.5, i.rect[1] + i.rect[3] * 0.5);
    cx >= r.x && cx <= r.x + r.w && cy >= r.y && cy <= r.y + r.h
}

/// The band's own glass (its body, edge and shadow), as against what is drawn on it.
fn is_body(i: &Instance, r: Rect) -> bool {
    i.rect[2] >= r.w * 0.9 && i.rect[3] >= r.h * 0.9
}

fn faded(mut i: Instance, a: f32) -> Instance {
    for c in &mut i.color {
        *c *= a;
    }
    i
}

/// Called once per frame after the page and its controls are drawn.
pub(crate) fn finish(batch: &mut Batch, st: &AppState) {
    if !crate::draw_ui::glass_on(st) || st.desktop {
        return;
    }
    let (p, picking) = (st.tray_morph(), st.tray_on());
    let moving = p > 0.002 && p < 0.998;
    let hdr = Rect::new(st.content_left(), 0.0, st.content_width(), st.header_bottom());
    let bars = [(hdr, HDR_NORMAL, HDR_PICK), (st.full_bar_rect(), BAR_NORMAL, BAR_PICK)];
    let cf = batch.controls_from();
    for (band, k_normal, k_pick) in bars {
        let (cur_k, other_k) = if picking { (k_pick, k_normal) } else { (k_normal, k_pick) };
        if !moving {
            // At rest: remember this state's band for the next dissolve (no allocation once the
            // buffers have grown).
            SNAP.with(|s| {
                let mut s = s.borrow_mut();
                s[cur_k].0 = band;
                s[cur_k].1.clear();
                s[cur_k].1.extend(batch.range(cf, batch.len()).iter().filter(|i| centre_in(i, band)).copied());
            });
            continue;
        }
        let cur_a = if picking { p } else { 1.0 - p };
        let other_a = 1.0 - cur_a;
        let (other_band, other): (Rect, Vec<Instance>) = SNAP.with(|s| s.borrow()[other_k].clone());
        // The old state's own glass is told from what was drawn on it by the band it was drawn in.
        let has_body = other.iter().any(|i| is_body(i, other_band));
        let n = batch.len();
        batch.map_range(cf, n, |i| {
            if !centre_in(&i, band) {
                i
            } else if is_body(&i, band) && has_body {
                i
            } else {
                faded(i, cur_a)
            }
        });
        batch.insert_at(usize::MAX, other.iter().filter(|i| !is_body(i, other_band)).map(|i| faded(*i, other_a)));
    }
}
