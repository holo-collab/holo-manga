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
    static LIBRARY_PILL: RefCell<Layer> = RefCell::new(Layer::default());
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

/// How much of the glass body (blur, tint, light edge, shadow) is there at `form`: it forms first.
fn body_of(form: f32) -> f32 {
    manga_core::motion::sstep(0.0, 0.6, form)
}

/// How much of what is written or drawn on the body (words, buttons, icons) is there: it arrives
/// only once the body is whole, and on leaving goes first. Never a frame of readable words over
/// a page still showing sharp through half-formed glass.
fn words_of(form: f32) -> f32 {
    manga_core::motion::sstep(0.65, 1.0, form)
}

/// The glass body of the overlay: its big piece of glass (not a button) and the shadow under it.
fn is_body(i: &Instance, b: [f32; 4]) -> bool {
    let area = |w: f32, h: f32| w.max(0.0) * h.max(0.0);
    let glass = i.params[3] == manga_draw::batch::KIND_GLASS && area(i.rect[2], i.rect[3]) >= 0.5 * area(b[2] - b[0], b[3] - b[1]);
    let shadow = i.params[3] == manga_draw::batch::KIND_SHAPE && i.params[2] > 0.0 && i.params[1] == 0.0;
    glass || shadow
}

/// The overlay has a body of real (blurring) glass: the page shows through it.
fn has_glass_body(items: &[Instance], b: [f32; 4]) -> bool {
    items.iter().any(|i| is_real_glass(i) && is_body(i, b))
}

/// `i` as it is at `form` (0 gone, 1 whole), every piece fading together.
fn at_form(i: Instance, form: f32, style: Style, reduced: bool, b: [f32; 4], w: f32, h: f32) -> Instance {
    at_form_with(i, form, style, reduced, b, w, h, false)
}

/// `at_form`; with `stagger` (the overlay's body is real glass, which the page shows through)
/// the body forms first and the words and buttons come after it.
#[allow(clippy::too_many_arguments)]
fn at_form_with(mut i: Instance, form: f32, style: Style, reduced: bool, b: [f32; 4], w: f32, h: f32, stagger: bool) -> Instance {
    let dim = is_dim(&i, w, h);
    let mut sheet = false;
    if !reduced && !dim {
        match style {
            Style::Sheet => {
                // The sheet itself does not fade: it rises (its edge is the first thing seen).
                i.rect[1] += (1.0 - form) * (h - b[1]);
                sheet = true;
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
    let a = if sheet {
        1.0
    } else if dim || !stagger {
        form
    } else if is_body(&i, b) {
        body_of(form)
    } else {
        words_of(form)
    };
    fade(i, a)
}

/// `i` at `a` (0 gone, 1 whole) where it stands. Real glass forms the way glass does: the shader
/// eases in its bend, tint and light edge (`materialise`) and, for a pane, the blurred body
/// itself (`params[1]`, how much of the body is held back), so the pane does not pop in whole
/// on the first frame. Everything else (and flat glass, which also scales its light edge) fades
/// by its colour.
pub(crate) fn fade(mut i: Instance, a: f32) -> Instance {
    if i.params[3] == manga_draw::batch::KIND_GLASS {
        // Glass's light edge is added by the shader on top of its colour, so every kind of glass
        // scales it by `materialise` (flat glass also fades its colour, below).
        i.uv[1] *= a;
        if is_real_glass(&i) {
            if i.params[2] < 0.5 {
                i.params[1] = 1.0 - a;
            }
            return i;
        }
    }
    for c in &mut i.color {
        *c *= a;
    }
    i
}

/// What was drawn in `from..to` (a page's bars), forming or leaving in place at `a`.
pub(crate) fn fade_range(batch: &mut Batch, from: usize, to: usize, a: f32) {
    if a < 0.999 && to > from {
        batch.map_range(from, to, |i| fade(i, a));
    }
}

/// Glass that bends and blurs the page behind it (not the flat twin, which fades by colour).
fn is_real_glass(i: &Instance) -> bool {
    i.params[3] == manga_draw::batch::KIND_GLASS && i.extra[2] < 0.5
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
        let stagger = has_glass_body(&l.last, b);
        if live {
            batch.map_range(from, to, |i| at_form_with(i, form, style, reduced, b, w, h, stagger));
        } else if form > 0.003 {
            batch.insert_at(from, l.last.iter().map(|i| at_form_with(*i, form, style, reduced, b, w, h, stagger)));
        }
    });
}

/// The "Checking N of M" pill (drawn `from..to`; empty when it is not up): it forms in place and
/// leaves the same way.
pub(crate) fn finish_library_pill(batch: &mut Batch, st: &AppState, from: usize, to: usize) {
    let pal = palette(st);
    if !pal.round || pal.square {
        return;
    }
    run(&LIBRARY_PILL, batch, st, from, to, st.library_pill_form(), true);
}

/// Called once a frame with the places the sheets and dialogs were drawn (`from..to`; empty when
/// none is open) and the places the message pill was drawn (`pill_from..pill_to`). The pill
/// goes first so the places stay true.
pub(crate) fn finish(batch: &mut Batch, st: &AppState, over: (usize, usize), pill: (usize, usize)) {
    let pal = palette(st);
    if !pal.round || pal.square {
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

    /// A dialog's real glass (blurred and bent page behind it) and its flat twin.
    fn glass_panel(flat: bool) -> Instance {
        let mut b = Batch::new();
        let r = Rect::new(100.0, 900.0, 880.0, 500.0);
        let live = manga_draw::glass::Live::default();
        if flat {
            b.glass_flat(r, 40.0, [0.1, 0.1, 0.1, 0.6], true, 3.0, live);
        } else {
            b.glass(r, 40.0, [0.1, 0.1, 0.1, 0.4], true, 3.0, live);
        }
        b.instances()[0]
    }

    #[test]
    fn real_glass_forms_by_its_own_materialise_and_its_body_fades_in_with_it() {
        let g = glass_panel(false);
        let bb = [100.0, 900.0, 980.0, 1400.0];
        let half = at_form(g, 0.5, Style::Form, false, bb, 1080.0, 2400.0);
        assert!((half.uv[1] - 0.5).abs() < 1e-6, "materialise follows the form: {:?}", half.uv);
        assert!((half.params[1] - 0.5).abs() < 1e-6, "the blurred body is half there: {:?}", half.params);
        assert_eq!(half.color, g.color, "the tint is the shader's to ease in, not a colour multiply");
        let start = at_form(g, 0.0, Style::Form, false, bb, 1080.0, 2400.0);
        assert_eq!((start.uv[1], start.params[1]), (0.0, 1.0), "nothing of the body at the first frame");
        let whole = at_form(g, 1.0, Style::Form, false, bb, 1080.0, 2400.0);
        assert_eq!((whole.uv[1], whole.params[1]), (g.uv[1], g.params[1]), "whole once formed");
        let reduced = at_form(g, 0.5, Style::Form, true, bb, 1080.0, 2400.0);
        assert_eq!((reduced.rect, reduced.uv[1]), (g.rect, 0.5), "reduced motion: no travel, the same ease");
    }

    /// A dialog as the drawing lays it down: the dim, the shadow, the glass body, a glass button and
    /// a word (a plain shape stands in for it).
    fn dialog() -> Vec<Instance> {
        let mut b = Batch::new();
        let live = manga_draw::glass::Live::default();
        b.rect(Rect::new(0.0, 0.0, 1080.0, 2400.0), Rgba::hex(0x000000).with_alpha(0.6), 0.0);
        b.glow(Rect::new(100.0, 900.0, 880.0, 500.0), Rgba::hex(0x000000).with_alpha(0.3), 40.0, 30.0);
        b.glass(Rect::new(100.0, 900.0, 880.0, 500.0), 40.0, [0.1, 0.1, 0.1, 0.4], true, 3.0, live);
        b.glass(Rect::new(160.0, 1280.0, 360.0, 90.0), 45.0, [0.2, 0.2, 0.2, 0.3], true, 3.0, live);
        b.rect(Rect::new(200.0, 950.0, 300.0, 40.0), Rgba::hex(0xffffff), 0.0);
        b.instances().to_vec()
    }

    #[test]
    fn the_body_forms_first_and_the_words_and_buttons_arrive_once_it_is_whole() {
        let items = dialog();
        let bb = bounds(&items, 1080.0, 2400.0).unwrap();
        let at = |f: f32| -> Vec<Instance> { items.iter().map(|i| at_form_with(*i, f, Style::Form, false, bb, 1080.0, 2400.0, true)).collect() };
        // [dim, shadow, body, button, word]
        for f in [0.1_f32, 0.3, 0.5, 0.64] {
            let v = at(f);
            assert_eq!(v[4].color[3], 0.0, "form {f}: no word yet, or it would sit on the page showing through");
            assert_eq!(v[3].uv[1], 0.0, "form {f}: no button yet");
            assert_eq!(v[3].params[1], 1.0, "form {f}: nor its body");
        }
        let v = at(0.3);
        assert!(v[2].uv[1] > 0.1 && v[2].uv[1] < 0.9, "the body is on its way at 0.3: {:?}", v[2].uv);
        assert!(v[1].color[3] > 0.0, "and so is the shadow");
        let v = at(0.65);
        assert!((v[2].uv[1] - 1.0).abs() < 1e-3 && v[2].params[1] < 1e-3, "the body is whole when the words begin: {:?}", v[2]);
        let v = at(0.825);
        assert!(v[4].color[3] > 0.2 && v[4].color[3] < 0.8, "the words are half there later: {}", v[4].color[3]);
        let v = at(1.0);
        assert_eq!((v[4].color[3], v[3].uv[1], v[2].uv[1]), (items[4].color[3], items[3].uv[1], items[2].uv[1]), "all whole");
        // Leaving is the same function run backwards: the words are gone while the body still is.
        let v = at(0.7);
        assert!(v[4].color[3] < 0.2 && v[2].uv[1] > 0.99, "words first, body last");
    }

    #[test]
    fn only_an_overlay_with_a_real_glass_body_is_staggered() {
        let items = dialog();
        let bb = bounds(&items, 1080.0, 2400.0).unwrap();
        assert!(has_glass_body(&items, bb));
        let mut flat = Batch::new();
        flat.rect(Rect::new(100.0, 900.0, 880.0, 500.0), Rgba::hex(0xffffff), 20.0);
        let fi = flat.instances().to_vec();
        assert!(!has_glass_body(&fi, bounds(&fi, 1080.0, 2400.0).unwrap()), "a plain panel hides the page: it just fades");
    }

    #[test]
    fn reduced_motion_staggers_the_same_way_without_any_travel() {
        let items = dialog();
        let bb = bounds(&items, 1080.0, 2400.0).unwrap();
        let v: Vec<Instance> = items.iter().map(|i| at_form_with(*i, 0.4, Style::Form, true, bb, 1080.0, 2400.0, true)).collect();
        assert_eq!(v[2].rect, items[2].rect);
        assert_eq!(v[4].color[3], 0.0);
        assert!(v[2].uv[1] > 0.3);
    }

    #[test]
    fn bars_drawn_in_a_range_form_in_place_glass_by_materialise_and_the_rest_by_colour() {
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0xffffff), 0.0);
        let from = b.len();
        b.rect(Rect::new(20.0, 20.0, 10.0, 10.0), Rgba::hex(0xffffff), 0.0);
        b.glass(Rect::new(40.0, 40.0, 200.0, 60.0), 30.0, [0.1, 0.1, 0.1, 0.4], true, 3.0, manga_draw::glass::Live::default());
        let before: Vec<Instance> = b.instances().to_vec();
        let n = b.len();
        fade_range(&mut b, from, n, 0.5);
        let after = b.instances();
        assert_eq!(after[0], before[0], "outside the range nothing changes");
        assert_eq!(after[1].rect, before[1].rect, "nothing moves");
        assert!((after[1].color[3] - before[1].color[3] * 0.5).abs() < 1e-6);
        assert_eq!((after[2].uv[1], after[2].params[1], after[2].color), (0.5, 0.5, before[2].color));
        fade_range(&mut b, from, n, 1.0);
        assert_eq!(b.instances()[2].uv[1], 0.5, "whole is a no-op");
    }

    #[test]
    fn flat_glass_and_everything_else_still_fade_by_colour() {
        let bb = [100.0, 900.0, 980.0, 1400.0];
        let f = glass_panel(true);
        let half = at_form(f, 0.5, Style::Form, false, bb, 1080.0, 2400.0);
        assert!((half.color[3] - f.color[3] * 0.5).abs() < 1e-6, "flat glass fades its colour");
        assert_eq!(half.params[1], f.params[1], "and has no blurred body to hold back");
        assert!((half.uv[1] - 0.5).abs() < 1e-6, "its light edge is added on top of the colour, so it fades by materialise too: {:?}", half.uv);
    }

    #[test]
    fn a_sheet_of_glass_keeps_its_body_while_it_rises() {
        let g = glass_panel(false);
        let bb = [100.0, 900.0, 980.0, 1400.0];
        let half = at_form(g, 0.5, Style::Sheet, false, bb, 1080.0, 2400.0);
        assert_eq!((half.uv[1], half.params[1], half.color), (g.uv[1], g.params[1], g.color));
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

    #[test]
    fn the_checking_pill_forms_in_place_and_is_put_back_while_it_leaves() {
        let mut st = state();
        st.screen = manga_core::ui::Screen::Main(manga_core::ui::MainTab::Library);
        st.lib_sync = Some(manga_core::ui::LibrarySync { total: 10, ..Default::default() });
        st.advance_motion_ms(0.0);
        st.advance_motion_ms(40.0);
        let form = st.library_pill_form();
        assert!(form > 0.0 && form < 0.9, "on its way: {form}");
        let pill = Rect::new(200.0, 2100.0, 680.0, 120.0);
        let mut b = Batch::new();
        b.rect(pill, Rgba::hex(0xffffff), 60.0);
        finish_library_pill(&mut b, &st, 0, 1);
        let i = b.instances()[0];
        assert!(i.rect[2] < 680.0 && i.color[3] < 1.0, "smaller and fainter while it forms: {:?}", i);
        // It ends: nothing is drawn, and the last picture is put back, fading out.
        for _ in 0..80 {
            st.advance_motion_ms(16.0);
        }
        let mut b = Batch::new();
        b.rect(pill, Rgba::hex(0xffffff), 60.0);
        finish_library_pill(&mut b, &st, 0, 1);
        assert_eq!(b.instances()[0].rect, [200.0, 2100.0, 680.0, 120.0], "settled: drawn as it is");
        st.lib_sync = None;
        st.advance_motion_ms(0.0);
        st.advance_motion_ms(40.0);
        let mut b = Batch::new();
        finish_library_pill(&mut b, &st, 0, 0);
        assert_eq!(b.len(), 1, "the pill is put back while it leaves");
        assert!(b.instances()[0].color[3] > 0.0 && b.instances()[0].color[3] < 1.0);
    }

    #[test]
    fn classic_skips_overlay_motion_and_cloning() {
        let mut st = state();
        st.settings.look = manga_core::model::Look::Classic;
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 100.0, 100.0), Rgba::hex(0x181818), 0.0);
        finish(&mut b, &st, (0, 1), (0, 0));
        finish_library_pill(&mut b, &st, 0, 1);
        assert_eq!(b.len(), 1);
        assert_eq!(b.instances()[0].color, [0x18 as f32 / 255.0, 0x18 as f32 / 255.0, 0x18 as f32 / 255.0, 1.0]);
    }
}
