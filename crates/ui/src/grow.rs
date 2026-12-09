//! A panel that grows out of the button that opened it (the Library's filter sheet, the
//! Download list, the Migrate question, the reader's and the player's settings) and shrinks back
//! into it. The glass is the shared menu's (same shape, same spring, same Reduce motion); what is
//! inside is drawn by the page that owns the panel, at its finished place, and is carried along
//! with the glass's top left corner, fading in late and cut off wherever the glass has not yet
//! reached. When the panel closes its state is already gone, so its last content is kept and
//! replayed. When the list inside changes (a tab, a player list) the old content fades out as
//! the new fades in.

use crate::draw_ui::bg;
use crate::glass::{self, Fill};
use crate::palette::{palette, Palette};
use manga_core::motion::{MenuShape, MENU_DRAWN_FROM};
use manga_core::ui::{AppState, PanelKind, PopView};
use manga_draw::batch::{Batch, Instance};
use manga_draw::Rect;
use std::cell::RefCell;

#[derive(Default)]
struct Kept {
    key: u64,
    sub: u64,
    content: Vec<Instance>,
    /// What the list before this one drew, while it fades out.
    prev: Vec<Instance>,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::new(Kept::default());
}

/// How the glass is filled: the palette, the fill, and what is under it.
pub(crate) struct Frame<'a> {
    pub pal: &'a Palette,
    pub fill: Fill,
    pub under: u32,
}

/// Draws a panel's content with its switches and thumbs flat (not the bending lens). A lens
/// sees the page behind the panel, not the panel's own frosted glass, so inside a panel it
/// would show the page's words crisp through the thumb.
pub(crate) fn flat_lenses(f: impl FnOnce()) {
    let was = manga_core::motion::lens_on();
    manga_core::motion::set_lens(false);
    f();
    manga_core::motion::set_lens(was);
}

/// The glass fill of the panels that hang over the page (not over a picture).
pub(crate) fn page_frame(st: &AppState) -> Frame<'static> {
    Frame { pal: palette(st), fill: crate::draw_ui::control_glass(st), under: bg(st) }
}

/// One piece of content at the glass's moment: carried along by (`dx`, `dy`), faded by `a` and
/// by how far the glass `m` has come over it. None when nothing of it shows.
pub(crate) fn content_at(mut i: Instance, dx: f32, dy: f32, m: Rect, a: f32) -> Option<Instance> {
    i.rect[0] += dx;
    i.rect[1] += dy;
    let rect = Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]);
    let k = a * crate::title_draw::line_covered(m, rect);
    if k <= 0.004 {
        return None;
    }
    for c in &mut i.color {
        *c *= k;
    }
    Some(i)
}

fn live_of(shape: &MenuShape) -> manga_draw::glass::Live {
    manga_draw::glass::Live { materialise: shape.materialise, thickness: shape.thickness, ..Default::default() }
}

/// Puts the grown panel round what the page drew from `from` to now (nothing drawn there means
/// the panel is closing: its kept content is replayed). Call once a frame while `view` is
/// there.
pub(crate) fn finish(batch: &mut Batch, st: &AppState, view: &PopView, from: usize, frame: Frame) {
    let shape = st.pop_shape(view);
    let d = st.density;
    // Not yet formed (or just gone): the button is all there is.
    let formed = shape.materialise >= MENU_DRAWN_FROM;
    let live = batch.len() > from;
    let m = Rect::new(shape.x, shape.y, shape.w, shape.h);
    let (dx, dy) = (shape.x - view.rect.x, shape.y - view.rect.y);
    let swap = st.motion.swap.x.clamp(0.0, 1.0);
    let mut before: Vec<Instance> = Vec::new();

    let (content, prev) = KEPT.with(|k| {
        let mut k = k.borrow_mut();
        if live {
            let now: Vec<Instance> = batch.range(from, batch.len()).to_vec();
            if k.key == view.key && k.sub != view.sub && !k.content.is_empty() {
                k.prev = std::mem::take(&mut k.content);
            }
            if k.key != view.key {
                k.prev.clear();
            }
            k.key = view.key;
            k.sub = view.sub;
            k.content = now;
        } else if k.key != view.key {
            return (Vec::new(), Vec::new());
        }
        if swap >= 0.999 {
            k.prev.clear();
        }
        (if live { Vec::new() } else { k.content.clone() }, k.prev.clone())
    });

    if !formed {
        // Nothing of the panel shows yet: take back what the page drew.
        if live {
            batch.map_range(from, batch.len(), |mut i| {
                i.color = [0.0; 4];
                i
            });
        }
        return;
    }

    if view.dim {
        let mut t = Batch::new();
        glass::draw_scrim(&mut t, frame.pal, Rect::new(0.0, 0.0, st.width, st.height));
        let a = st.motion.pop.x.clamp(0.0, 1.0);
        before.extend(t.range(0, t.len()).iter().map(|i| {
            let mut i = *i;
            for c in &mut i.color {
                *c *= a;
            }
            i
        }));
    }
    let mut t = Batch::new();
    // A sheet or panel reads as solid, like the question box: the blurred covers behind it never show through its
    // rows (a menu keeps the glass).
    let fill = if view.panel.is_some() && frame.fill != Fill::Over { Fill::Solid } else { frame.fill };
    crate::parts::draw_menu_frame_live(&mut t, frame.pal, d, m, shape.radius, fill, frame.under, live_of(&shape));
    before.extend_from_slice(t.range(0, t.len()));

    let words = shape.words;
    let outgoing = if prev.is_empty() { 0.0 } else { 1.0 - swap };
    let incoming = if prev.is_empty() { 1.0 } else { swap };
    before.extend(prev.iter().filter_map(|i| content_at(*i, dx, dy, m, words * outgoing)));
    if live {
        // The page's own pieces were drawn at the finished place: carry them along.
        let end = batch.len();
        batch.map_range(from, end, |i| {
            content_at(i, dx, dy, m, words * incoming).unwrap_or_else(|| {
                let mut z = i;
                z.color = [0.0; 4];
                z
            })
        });
    } else {
        before.extend(content.iter().filter_map(|i| content_at(*i, dx, dy, m, words)));
    }
    batch.insert_at(from, before.into_iter());
    // The page's own lenses (a switch, a segmented thumb) are painted before this panel, not over it.
    batch.controls_no_later_than(from);
}

/// Called once a frame: when no panel is open or closing, forget what it drew.
pub(crate) fn idle(st: &AppState) {
    if st.pop_view().is_none_or(|v| v.panel.is_none()) {
        KEPT.with(|k| {
            let mut k = k.borrow_mut();
            if k.key != 0 || !k.content.is_empty() {
                *k = Kept::default();
            }
        });
    }
}

/// The panel of `kind` that is open or closing, if it is that one.
pub(crate) fn view_of(st: &AppState, kind: PanelKind) -> Option<PopView> {
    st.pop_view().filter(|v| v.panel == Some(kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(x: f32, y: f32, w: f32, h: f32) -> Instance {
        Instance { rect: [x, y, w, h], color: [1.0; 4], uv: [0.0; 4], params: [0.0; 4], extra: [0.0; 4] }
    }

    #[test]
    fn the_content_of_a_panel_is_drawn_with_flat_thumbs_and_the_lens_comes_back_after() {
        manga_core::motion::set_lens(true);
        let mut inside = true;
        flat_lenses(|| inside = manga_core::motion::lens_on());
        assert!(!inside, "no lens while the panel's content is drawn");
        assert!(manga_core::motion::lens_on(), "and the page's own lenses are as they were after");
        manga_core::motion::set_lens(false);
        flat_lenses(|| {});
        assert!(!manga_core::motion::lens_on());
    }

    #[test]
    fn content_is_carried_with_the_glass_and_shows_only_where_the_glass_has_reached() {
        let finished = Rect::new(100.0, 100.0, 300.0, 400.0);
        let line = inst(110.0, 120.0, 280.0, 40.0);
        // Glass still the size of a button at the top right: the line is not under it yet.
        let small = Rect::new(340.0, 100.0, 50.0, 40.0);
        let (dx, dy) = (small.x - finished.x, small.y - finished.y);
        assert!(content_at(line, dx, dy, small, 1.0).is_none(), "nothing hangs out of a small glass");
        // Fully grown: the line is where it was drawn, whole.
        let l = content_at(line, 0.0, 0.0, finished, 1.0).expect("shows in the finished glass");
        assert_eq!(l.rect, line.rect);
        assert_eq!(l.color, [1.0; 4]);
        // Half-faded words are half as strong.
        assert_eq!(content_at(line, 0.0, 0.0, finished, 0.5).unwrap().color, [0.5; 4]);
    }
}
