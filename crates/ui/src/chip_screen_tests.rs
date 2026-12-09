//! The category chips as small glass capsules (Modern with Frosted glass on only), drawn by the
//! real screen code. `CHIP_SHOTS=/path/prefix` saves pictures as raw RGBA.

use manga_core::model::{Category, Look};
use manga_core::ui::glass_parts as gp;
use manga_draw::batch::{Batch, KIND_GLASS};
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::library_screen_tests::state;
use crate::palette::{palette, Role};

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

fn glass_pieces(b: &Batch, h: f32) -> Vec<Rect> {
    b.instances().iter().filter(|i| i.params[3] == KIND_GLASS && (i.rect[3] - h).abs() < 0.6).map(|i| Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3])).collect()
}

fn one_chip(look: Look, frosted: bool, chosen: bool) -> (Batch, Rect) {
    let (gl, mut r, _p) = gpu().expect("graphics");
    let (_db, mut st) = state(0, true, look);
    st.settings.frosted_glass = frosted;
    let pal = palette(&st);
    let d = 3.0;
    let mut b = Batch::new();
    let w = r.measure("Reading", pal.px(Role::Chip, d), 400.0, pal.weight(Role::Chip));
    let rect = gp::chip_rect(40.0, 40.0, w, d);
    crate::glass::draw_row_chip(&gl, &mut r, &mut b, pal, d, rect, "Reading", chosen, st.settings.frosted_glass);
    (b, rect)
}

/// The shape of what a batch draws: every piece's place, size, corner and line width (the colour
/// and the kind of fill are what Frosted glass changes).
fn outline_of(b: &Batch) -> Vec<([i32; 4], [i32; 3])> {
    let q = |v: f32| (v * 10.0).round() as i32;
    b.instances().iter().map(|i| ([q(i.rect[0]), q(i.rect[1]), q(i.rect[2]), q(i.rect[3])], [q(i.params[0]), q(i.params[1]), q(i.params[2])])).collect()
}

#[test]
fn a_chip_has_one_shape_in_modern_with_frosted_glass_on_or_off() {
    if gpu().is_none() {
        return eprintln!("no graphics card: skipped");
    }
    for chosen in [false, true] {
        let on = one_chip(Look::Modern, true, chosen).0;
        let off = one_chip(Look::Modern, false, chosen).0;
        assert_eq!(glass_pieces(&on, 36.0 * 3.0).len(), 1, "a capsule with its rim");
        assert_eq!(glass_pieces(&off, 36.0 * 3.0).len(), 1, "Frosted glass off: the same capsule in plain colour (chosen={chosen})");
        assert_eq!(outline_of(&on).len(), outline_of(&off).len(), "the same pieces (chosen={chosen})");
        let (a, b) = (outline_of(&on), outline_of(&off));
        // The glass body's own softness differs (it bends the page); places, sizes and corners agree.
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.0, y.0, "chosen={chosen}: same place and size");
            assert_eq!((x.1[0], x.1[1]), (y.1[0], y.1[1]), "chosen={chosen}: same corner and line");
        }
    }
    let classic = |frosted| one_chip(Look::Classic, frosted, false).0.instances().len();
    assert_eq!(glass_pieces(&one_chip(Look::Classic, true, false).0, 36.0 * 3.0).len(), 0, "Classic: flat");
    assert_eq!(classic(true), classic(false), "Classic ignores the switch");
}

#[test]
fn flat_chips_draw_exactly_what_they_drew_before() {
    if gpu().is_none() {
        return eprintln!("no graphics card: skipped");
    }
    for (look, frosted) in [(Look::Classic, false), (Look::Classic, true)] {
        for chosen in [false, true] {
            let (a, rect) = one_chip(look, frosted, chosen);
            let (gl, mut r, _p) = gpu().unwrap();
            let (_db, mut st) = state(0, true, look);
            st.settings.frosted_glass = frosted;
            let pal = palette(&st);
            let mut b = Batch::new();
            crate::glass::draw_chip(&gl, &mut r, &mut b, pal, 3.0, rect, "Reading", chosen);
            assert_eq!(a.instances().len(), b.instances().len(), "{look:?} frosted={frosted} chosen={chosen}");
            for (x, y) in a.instances().iter().zip(b.instances()) {
                assert_eq!((x.rect, x.color, x.params), (y.rect, y.color, y.params));
            }
        }
    }
}

#[test]
fn the_chosen_glass_chip_is_marked_with_the_accent_fill_and_the_others_are_not() {
    if gpu().is_none() {
        return eprintln!("no graphics card: skipped");
    }
    let (_db, st) = state(0, true, Look::Modern);
    let pal = palette(&st);
    let tint = manga_draw::Rgba::hex(pal.main).premul();
    let has_tint = |b: &Batch| b.instances().iter().any(|i| i.params[3] != KIND_GLASS && i.color == tint);
    let (chosen, _) = one_chip(Look::Modern, true, true);
    let (plain, _) = one_chip(Look::Modern, true, false);
    assert_eq!(glass_pieces(&chosen, 36.0 * 3.0).len(), 1, "the chosen chip is glass too");
    assert!(has_tint(&chosen), "the chosen chip carries the main fill");
    assert!(!has_tint(&plain), "an unchosen chip has no main fill");
}

#[test]
fn chips_scrolled_out_of_the_row_are_not_drawn() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (_db, mut st) = state(21, true, Look::Modern);
    st.categories = (0..40).map(|i| Category { id: 100 + i, name: format!("Shelf number {i}"), sort_order: i as i32 }).collect();
    let mut b = Batch::new();
    manga_platform::render::settle_frames(4, |_| {
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
    let d = st.density;
    let chips = glass_pieces(&b, gp::SEG_H_DP * d);
    assert!(chips.len() >= 2, "the row shows glass chips: {}", chips.len());
    assert!(chips.len() < 12, "forty-two chips in the row, only the ones in view drawn: {}", chips.len());
    for c in &chips {
        assert!(c.x + c.w > 0.0 && c.x < st.width, "{c:?} is in view");
    }
    st.cat_scroll = 3000.0;
    manga_platform::render::settle_frames(4, |_| {
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
    let later = glass_pieces(&b, gp::SEG_H_DP * d);
    assert!(!later.is_empty() && later.len() < 12, "{}", later.len());
}

/// Pictures of the chip row over the Library at 300 %, both ways of marking the chosen chip, and
/// the old flat row (glass off) for a before: `CHIP_SHOTS=/path/prefix`.
#[test]
fn chip_row_pictures() {
    let Ok(prefix) = std::env::var("CHIP_SHOTS") else { return };
    let Some((gl, mut r, mut pages)) = gpu() else { return };
    for dark in [true, false] {
        for (name, frosted, mark) in [("flat", false, None), ("tint", true, Some(crate::glass::ChipMark::Tint)), ("prominent", true, Some(crate::glass::ChipMark::Prominent))] {
            let (db, mut st) = state(21, dark, Look::Modern);
            st.categories = db.list_categories().unwrap();
            for n in ["Reading", "Plan to read", "Finished", "On hold", "Favourites", "Long ones"] {
                db.add_category(n).unwrap();
            }
            crate::library_screen_tests::reload(&mut st, &db, dark);
            st.settings.frosted_glass = frosted;
            crate::glass::set_chip_mark_for_tests(mark);
            st.density = 3.0;
            st.width = 390.0 * 3.0;
            st.height = 844.0 * 3.0;
            st.top_ins = 49.0 * 3.0;
            let mut covers_state = st;
            crate::library_screen_tests::paint_covers(&gl, &mut r, &covers_state);
            let mut b = Batch::new();
            manga_platform::render::settle_frames(8, |_| {
                draw_app(&gl, &mut r, &mut pages, &mut b, &mut covers_state);
 r.wants_redraw()
});
            let px = gl.capture((covers_state.width as u32, covers_state.height as u32));
            std::fs::write(format!("{prefix}-{}-{name}.rgba", if dark { "dark" } else { "light" }), px).unwrap();
        }
    }
    crate::glass::set_chip_mark_for_tests(None);
}

#[test]
fn a_glass_chip_costs_one_more_piece_than_a_flat_one() {
    if gpu().is_none() {
        return eprintln!("no graphics card: skipped");
    }
    // Pieces drawn for one chip: flat = a fill and the words; glass = a shadow and the glass on top.
    let flat = one_chip(Look::Classic, false, false).0.instances().len();
    let glass = one_chip(Look::Modern, true, false).0.instances().len();
    assert_eq!(glass, flat + 2, "an unchosen glass chip: two more pieces than the flat one (the shadow and the light rim), the glass replacing the fill");
    let chosen = one_chip(Look::Modern, true, true).0.instances().len();
    assert_eq!(chosen, glass + 2, "the chosen one adds its fill and the light rim kept round it");
}
