//! A button that sits inside a list row or a card is flat in Modern: a quiet neutral fill, no
//! drop shadow round it, no glass rim, no gradient. Measured on real pixels:
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu nested_button`.

use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_core::model::Look;
use manga_core::ui::{AppState, SetRowKind};
use manga_platform::gpu::Gl;
use manga_platform::render::{Renderer, RendererConfig};

use crate::palette::palette;

const D: f32 = 2.0;
const W: u32 = 780;
const H: u32 = 600;

fn at(px: &[u8], x: f32, y: f32) -> [u8; 3] {
    let i = ((y as usize) * W as usize + x as usize) * 4;
    [px[i], px[i + 1], px[i + 2]]
}

fn near(a: [u8; 3], b: [u8; 3], tol: i32) -> bool {
    (0..3).all(|i| (a[i] as i32 - b[i] as i32).abs() <= tol)
}

fn hex3(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

/// What is round the pill and what the pill is made of: pixels just outside its edge must be
/// the card's own colour, and the pill's own colour is the same at its rim and in its middle.
fn assert_flat(tag: &str, px: &[u8], b: Rect, card: [u8; 3]) {
    let (cx, cy) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
    for gap in [2.0, 4.0, 7.0] {
        let g = gap * D;
        for (name, x, y) in [("below", cx, b.y + b.h + g), ("above", cx, b.y - g), ("left", b.x - g, cy), ("right", b.x + b.w + g, cy), ("below-left", b.x + b.h * 0.5, b.y + b.h + g)] {
            let p = at(px, x, y);
            assert!(near(p, card, 1), "{tag}: {name} {gap} dp outside the pill is {p:?}, not the card's {card:?} (a shadow)");
        }
    }
    // The fill: the middle of the left cap, the top edge strip and the bottom edge strip agree.
    let mid = at(px, b.x + 9.0 * D, cy);
    let top = at(px, cx, b.y + 1.5 * D);
    let bot = at(px, cx, b.y + b.h - 1.5 * D);
    let tl = at(px, b.x + b.h * 0.5, b.y + 1.5 * D);
    for (name, p) in [("top edge", top), ("bottom edge", bot), ("top-left", tl)] {
        assert!(near(p, mid, 1), "{tag}: the {name} of the pill is {p:?} but its middle is {mid:?} (a rim or a gradient)");
    }
    assert!(!near(mid, card, 3), "{tag}: the pill is not told from the card ({mid:?})");
}

fn setup(dark: bool) -> (AppState, [u8; 3]) {
    let (_db, mut st) = crate::settings_screen_tests::base(dark, Look::Modern);
    st.width = W as f32;
    st.height = H as f32;
    let pal = palette(&st);
    (st, hex3(pal.card))
}

/// Tracking's "Sign in" row, drawn by the settings row code.
#[test]
fn nested_button_in_a_settings_row_is_flat_in_modern_light_and_dark() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    for dark in [false, true] {
        let (mut st, card_c) = setup(dark);
        let pal = palette(&st);
        let tag = if dark { "modern dark" } else { "modern light" };
        let mut batch = Batch::new();
        batch.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(pal.bg), 0.0);
        let row_h = 64.0 * D;
        let card = st.card_row_rect(Rect::new(0.0, 100.0 * D, st.width, row_h * 3.0));
        batch.rect(card, Rgba::hex(pal.card), pal.r_card * D);
        let kind = SetRowKind::Action("Sign in");
        let y = 100.0 * D + row_h;
        let st_w = st.width;
        crate::draw_ui::draw_settings_row(&gl, &mut r, &mut batch, &mut st, &pal, D, (0.0, st_w), y, row_h, 1, "AniList", "", &kind, false, false, false);
        r.draw_layer(&gl, &batch, (W as i32, H as i32), true);
        let px = gl.capture((W, H));
        let row = st.card_row_rect(Rect::new(0.0, y, st.width, row_h));
        let b = crate::draw_ui::settings_row_grid(&mut r, &pal, D, row, &kind).end.expect("the row has a button");
        assert_flat(tag, &px, b, card_c);
    }
}

/// The shared nested button, every kind (the add-ons, the extension rows, the repositories, the
/// banners and the update cards all draw through it): flat on a card in both themes.
#[test]
fn every_kind_of_nested_button_is_flat_on_a_card() {
    use manga_core::ui::ui_parts::ButtonKind;
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    for dark in [false, true] {
        let (st, card_c) = setup(dark);
        let pal = palette(&st);
        for (kind, danger, name) in [(ButtonKind::Quiet, false, "quiet"), (ButtonKind::Tinted, false, "tinted"), (ButtonKind::Quiet, true, "danger"), (ButtonKind::Primary, false, "primary")] {
            let mut batch = Batch::new();
            batch.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(pal.bg), 0.0);
            let card = Rect::new(20.0 * D, 40.0 * D, 340.0 * D, 120.0 * D);
            batch.rect(card, Rgba::hex(pal.card), pal.r_card * D);
            let b = Rect::new(200.0 * D, 80.0 * D, 96.0 * D, 36.0 * D);
            crate::parts::draw_nested_button(&gl, &mut r, &mut batch, &pal, D, b, "Install", kind, danger);
            r.draw_layer(&gl, &batch, (W as i32, H as i32), true);
            let px = gl.capture((W, H));
            let tag = format!("{} {name}", if dark { "modern dark" } else { "modern light" });
            if kind == ButtonKind::Primary {
                // The accent fill: flat too, nothing round it.
                for (x, y) in [(b.x + b.w * 0.5, b.y + b.h + 4.0 * D), (b.x - 4.0 * D, b.y + b.h * 0.5), (b.x + b.w * 0.5, b.y - 4.0 * D)] {
                    assert!(near(at(&px, x, y), card_c, 1), "{tag}: a halo round the pill at {x},{y}");
                }
            } else {
                assert_flat(&tag, &px, b, card_c);
            }
        }
    }
}

/// The words on the neutral fill stay comfortably readable: the ink and the error red against
/// the fill, in both themes.
#[test]
fn words_on_the_nested_fill_stay_readable() {
    fn lum(c: u32) -> f32 {
        let f = |v: u32| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f((c >> 16) & 0xFF) + 0.7152 * f((c >> 8) & 0xFF) + 0.0722 * f(c & 0xFF)
    }
    let ratio = |a: u32, b: u32| {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    };
    for dark in [false, true] {
        let (st, _) = setup(dark);
        let pal = palette(&st);
        let fill = crate::glass::nested_fill(&pal);
        assert!(ratio(pal.text, fill) >= 7.0, "ink on the fill, dark {dark}: {}", ratio(pal.text, fill));
        assert!(ratio(pal.error_text, fill) >= 3.5, "red on the fill, dark {dark}: {}", ratio(pal.error_text, fill));
    }
}
