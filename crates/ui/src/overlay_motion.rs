//! Sheets, dialogs and the message pill (Modern): a sheet rises from the bottom of the screen,
//! a dialog or a menu forms in place, the dim behind fades with them, and all of it goes back
//! the way it came when it closes. What was drawn is moved and faded as pictures: the open one
//! as it is drawn, the closing one from its last frame (its state is already gone).

use crate::palette::palette;
use manga_core::ui::AppState;
use manga_draw::batch::{Batch, Instance};
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Style {
    /// Rises from the bottom edge.
    Sheet,
    /// Forms where it is: grows a little from its middle while it fades in.
    Form,
}

#[derive(Default)]
struct Layer {
    last: Vec<Instance>,
    style: Option<Style>,
}

thread_local! {
    static OVERLAY: RefCell<Layer> = RefCell::new(Layer::default());
    static PILL: RefCell<Layer> = RefCell::new(Layer::default());
}

/// How far a form-in-place thing starts from its full size.
const FORM_FROM: f32 = 0.94;

fn is_dim(i: &Instance, w: f32, h: f32) -> bool {
    i.rect[2] >= w * 0.98 && i.rect[3] >= h * 0.98
}

/// The box round everything but the dim: (left, top, right, bottom).
fn bounds(items: &[Instance], w: f32, h: f32) -> Option<[f32; 4]> {
    let mut b: Option<[f32; 4]> = None;
    for i in items.iter().filter(|i| !is_dim(i, w, h) && i.rect[2] > 0.0 && i.rect[3] > 0.0) {
        let r = [i.rect[0], i.rect[1], i.rect[0] + i.rect[2], i.rect[1] + i.rect[3]];
        b = Some(match b {
            None => r,
            Some(o) => [o[0].min(r[0]), o[1].min(r[1]), o[2].max(r[2]), o[3].max(r[3])],
        });
    }
    b
}

/// A sheet is what reaches the bottom of the screen; the rest forms in place.
fn style_of(items: &[Instance], st: &AppState, force_form: bool) -> Style {
    if force_form {
        return Style::Form;
    }
    let (w, h) = (st.width, st.height);
    match bounds(items, w, h) {
        Some(b) if b[3] >= h - st.bot_ins - 24.0 * st.density && b[1] > h * 0.25 => Style::Sheet,
        _ => Style::Form,
    }
}

/// `i` as it is at `form` (0 gone, 1 whole).
fn at_form(mut i: Instance, form: f32, style: Style, reduced: bool, b: [f32; 4], w: f32, h: f32) -> Instance {
    let dim = is_dim(&i, w, h);
    let mut a = form;
    if !reduced && !dim {
        match style {
            Style::Sheet => {
                // The sheet itself does not fade: it rises (its edge is the first thing seen).
                i.rect[1] += (1.0 - form) * (h - b[1]);
                a = 1.0;
            }
            Style::Form => {
                let s = FORM_FROM + (1.0 - FORM_FROM) * form;
                let (cx, cy) = ((b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5);
                i.rect[0] = cx + (i.rect[0] - cx) * s;
                i.rect[1] = cy + (i.rect[1] - cy) * s;
                i.rect[2] *= s;
                i.rect[3] *= s;
                i.params[0] *= s;
            }
        }
    }
    for c in &mut i.color {
        *c *= a;
    }
    i
}

fn run(layer: &'static std::thread::LocalKey<RefCell<Layer>>, batch: &mut Batch, st: &AppState, from: usize, to: usize, form: f32, force_form: bool) {
    layer.with(|l| {
        let mut l = l.borrow_mut();
        let (w, h) = (st.width, st.height);
        let live = to > from;
        if live {
            l.last.clear();
            l.last.extend_from_slice(batch.range(from, to));
            l.style = Some(style_of(&l.last, st, force_form));
        }
        if live && form >= 0.999 {
            return;
        }
        let Some(style) = l.style else { return };
        let Some(b) = bounds(&l.last, w, h) else { return };
        let reduced = st.motion.reduced;
        if live {
            batch.map_range(from, to, |i| at_form(i, form, style, reduced, b, w, h));
        } else if form > 0.003 {
            batch.insert_at(from, l.last.iter().map(|i| at_form(*i, form, style, reduced, b, w, h)));
        }
    });
}

/// Called once a frame with the places the sheets and dialogs were drawn (`from..to`; empty when
/// none is open) and the places the message pill was drawn (`pill_from..pill_to`). The pill
/// goes first so the places stay true.
pub(crate) fn finish(batch: &mut Batch, st: &AppState, over: (usize, usize), pill: (usize, usize)) {
    if !palette(st).round {
        return;
    }
    run(&PILL, batch, st, pill.0, pill.1, st.toast_form(), true);
    run(&OVERLAY, batch, st, over.0, over.1, st.overlay_form(), false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use manga_draw::{Rect, Rgba};

    fn state() -> AppState {
        let mut st = AppState::new(3.0);
        st.width = 1080.0;
        st.height = 2400.0;
        st.bot_ins = 48.0;
        st.settings.look = manga_core::model::Look::Modern;
        st
    }

    /// A dim over the whole screen and a panel; `panel` is where the panel is.
    fn drawn(panel: Rect) -> Batch {
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 1080.0, 2400.0), Rgba::hex(0x000000).with_alpha(0.6), 0.0);
        b.rect(panel, Rgba::hex(0xffffff), 20.0);
        b
    }

    #[test]
    fn what_reaches_the_bottom_is_a_sheet_and_the_rest_forms_in_place() {
        let st = state();
        let sheet = drawn(Rect::new(0.0, 1500.0, 1080.0, 900.0));
        let dialog = drawn(Rect::new(100.0, 900.0, 880.0, 500.0));
        assert_eq!(style_of(sheet.instances(), &st, false), Style::Sheet);
        assert_eq!(style_of(dialog.instances(), &st, false), Style::Form);
        assert_eq!(style_of(sheet.instances(), &st, true), Style::Form, "the pill is never a sheet");
    }

    #[test]
    fn a_sheet_rises_from_below_and_the_dim_only_fades() {
        let st = state();
        let b = drawn(Rect::new(0.0, 1500.0, 1080.0, 900.0));
        let it = b.instances();
        let bb = bounds(it, 1080.0, 2400.0).unwrap();
        let (dim, panel) = (it[0], it[1]);
        let gone = at_form(panel, 0.0, Style::Sheet, false, bb, 1080.0, 2400.0);
        assert!(gone.rect[1] >= 2400.0 - 0.01, "fully below the screen");
        let half_dim = at_form(dim, 0.5, Style::Sheet, false, bb, 1080.0, 2400.0);
        assert_eq!((half_dim.rect, half_dim.color[3]), (dim.rect, dim.color[3] * 0.5), "the dim stays and fades");
        let whole = at_form(panel, 1.0, Style::Sheet, false, bb, 1080.0, 2400.0);
        assert_eq!(whole, panel);
        let _ = st;
    }

    #[test]
    fn a_dialog_grows_a_little_from_its_middle_while_it_fades_in() {
        let b = drawn(Rect::new(100.0, 900.0, 880.0, 500.0));
        let it = b.instances();
        let bb = bounds(it, 1080.0, 2400.0).unwrap();
        let start = at_form(it[1], 0.0, Style::Form, false, bb, 1080.0, 2400.0);
        assert_eq!(start.color[3], 0.0);
        assert!((start.rect[2] - 880.0 * FORM_FROM).abs() < 0.01);
        let centre = |r: [f32; 4]| (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        assert_eq!(centre(start.rect), centre(it[1].rect), "grows about its middle");
    }

    #[test]
    fn reduced_motion_only_fades() {
        let b = drawn(Rect::new(0.0, 1500.0, 1080.0, 900.0));
        let it = b.instances();
        let bb = bounds(it, 1080.0, 2400.0).unwrap();
        let p = at_form(it[1], 0.4, Style::Sheet, true, bb, 1080.0, 2400.0);
        assert_eq!(p.rect, it[1].rect);
        assert!((p.color[3] - 0.4).abs() < 1e-6);
    }

    #[test]
    fn a_closing_overlay_is_put_back_from_its_last_picture_and_an_open_one_is_changed_in_place() {
        let mut st = state();
        st.motion.sheet.x = 0.5;
        st.motion.sheet.to = 1.0;
        let panel = Rect::new(0.0, 1500.0, 1080.0, 900.0);
        // Open and half way: the two things drawn are moved.
        let mut b = drawn(panel);
        let n = b.len();
        finish(&mut b, &st, (0, n), (n, n));
        assert!(b.instances()[1].rect[1] > 1500.0, "still on its way up");
        // Closed (nothing drawn any more) but not yet gone: the picture comes back.
        let mut empty = Batch::new();
        empty.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0x123456), 0.0);
        finish(&mut empty, &st, (1, 1), (1, 1));
        assert_eq!(empty.len(), 3, "the old overlay is drawn again while it leaves");
        // Gone for good: nothing.
        st.motion.sheet.x = 0.0;
        let mut empty = Batch::new();
        finish(&mut empty, &st, (0, 0), (0, 0));
        assert_eq!(empty.len(), 0);
    }
}
