//! Apple's design kit, the colours and the shared controls: the choices the drawing makes before
//! any pixel is painted (which kind of button gets which fill and words), and the pieces that
//! need no text. The ones with real pictures are in the screen tests.

use crate::glass::{button_look, draw_play_button, draw_prominent_fill};
use crate::palette::{MODERN_DARK, MODERN_LIGHT};
use manga_core::ui::ui_parts::ButtonKind;
use manga_draw::batch::Batch;
use manga_draw::Rect;

const D: f32 = 3.0;

#[test]
fn every_modern_button_is_glass_and_only_the_main_one_is_filled_with_the_accent() {
    for (name, p) in [("dark", &MODERN_DARK), ("light", &MODERN_LIGHT)] {
        // The main action: the accent fill with white words.
        let l = button_look(p, ButtonKind::Primary, false);
        assert_eq!((l.fill, l.words), (Some(p.main), p.on_main), "{name}: Glass Prominent");
        // Every other kind is plain glass with the normal words: the kit has no flat tinted button,
        // so "In library" and its like are the plain Glass kind.
        for kind in [ButtonKind::Tinted, ButtonKind::Quiet] {
            let l = button_look(p, kind, false);
            assert_eq!((l.fill, l.words), (None, p.text), "{name} {kind:?}: plain Glass");
        }
        // Destructive: red words on plain glass; a destructive main action is filled red.
        assert_eq!(button_look(p, ButtonKind::Quiet, true).words, p.red, "{name}: red words");
        assert_eq!(button_look(p, ButtonKind::Tinted, true).words, p.red, "{name}: red words");
        let l = button_look(p, ButtonKind::Primary, true);
        assert_eq!((l.fill, l.words), (Some(p.red), p.on_main), "{name}: Glass Prominent, destructive");
    }
}

#[test]
fn a_filled_button_keeps_the_light_rim_of_glass() {
    let mut b = Batch::new();
    draw_prominent_fill(&mut b, &MODERN_DARK, D, Rect::new(10.0, 10.0, 300.0, 44.0 * D), MODERN_DARK.main);
    let inst = b.instances();
    assert!(inst.iter().any(|i| i.params[1] == 0.0 && (i.color[2] - 1.0).abs() < 0.01 && i.color[0] < 0.1), "the accent fill");
    assert!(inst.iter().any(|i| i.params[1] > 0.0 && i.color[3] > 0.1), "and a thin light rim round it: {inst:?}");
}

#[test]
fn the_main_round_button_is_filled_with_the_accent_and_has_the_rim() {
    for p in [&MODERN_DARK, &MODERN_LIGHT] {
        let mut b = Batch::new();
        draw_play_button(&mut b, p, D, Rect::new(10.0, 10.0, 44.0 * D, 44.0 * D));
        let inst = b.instances();
        let main = |i: &manga_draw::batch::Instance| {
            let q = |v: f32| (v * 255.0).round() as u32;
            ((q(i.color[0]) << 16) | (q(i.color[1]) << 8) | q(i.color[2])) == p.main && i.params[1] == 0.0
        };
        assert!(inst.iter().any(main), "the accent disc");
        assert!(inst.iter().any(|i| i.params[1] > 0.0), "the rim");
    }
}

#[test]
fn the_search_field_is_a_plain_filled_capsule_not_glass_and_its_clear_mark_is_a_grey_disc() {
    use crate::glass::{draw_clear_disc, draw_search_field};
    use manga_draw::batch::KIND_GLASS;
    for (name, p) in [("dark", &MODERN_DARK), ("light", &MODERN_LIGHT)] {
        let r = Rect::new(10.0, 10.0, 300.0 * D, 44.0 * D);
        let mut b = Batch::new();
        draw_search_field(&mut b, p, D, r, r.h * 0.5, 1.0);
        let inst = b.instances();
        assert_eq!(inst.len(), 1, "{name}: one flat piece, no shadow, no rim, no bevel");
        assert!(inst.iter().all(|i| i.params[3] != KIND_GLASS), "{name}: not glass");
        let q = |v: f32| (v * 255.0).round() as u32;
        let c = inst[0].color;
        assert_eq!((q(c[0]) << 16) | (q(c[1]) << 8) | q(c[2]), p.raised, "{name}: Apple's neutral field grey");
        assert_eq!(inst[0].params[0], r.h * 0.5, "{name}: fully round ends");
        // The clear mark: a round grey disc with the cross cut out of it.
        let mut b = Batch::new();
        draw_clear_disc(&mut b, p, D, 100.0, 100.0);
        let inst = b.instances();
        assert!(inst.iter().any(|i| i.rect[2] == i.rect[3] && i.params[0] >= i.rect[2] * 0.5 - 0.01 && i.params[1] == 0.0), "{name}: a disc");
        assert!(inst.len() >= 3, "{name}: and the cross strokes on it");
    }
}

#[test]
fn the_slider_knob_is_apples_white_capsule_37_by_24_and_the_fill_is_the_accent() {
    manga_core::motion::set_lens(false);
    manga_core::motion::set_touch(None);
    manga_core::motion::set_frame(false, 9100, 0.0);
    let touch = Rect::new(100.0, 100.0, 300.0 * D, 44.0 * D);
    let mut b = Batch::new();
    crate::media_draw::slider(&mut b, D, touch, 0.4, false, false);
    let inst = b.instances();
    let knob = inst.iter().find(|i| (i.rect[2] - 37.0 * D).abs() < 0.5 && (i.rect[3] - 24.0 * D).abs() < 0.5).expect("a 37 by 24 knob");
    assert!(knob.color[0] > 0.99 && knob.color[1] > 0.99 && knob.color[2] > 0.99, "white");
    assert!((knob.params[0] - 12.0 * D).abs() < 0.5, "a capsule: round ends");
    let fill = inst.iter().find(|i| i.rect[3] == 4.0 * D && i.color[2] > 0.9 && i.color[0] < 0.1 && i.color[1] > 0.4).expect("the accent fill");
    assert!((fill.color[1] * 255.0 - 145.0).abs() < 2.0, "0091FF");
    // At either end the knob stays inside the slider's width.
    for frac in [0.0, 1.0] {
        let mut b = Batch::new();
        crate::media_draw::slider(&mut b, D, touch, frac, false, false);
        let k = b.instances().iter().find(|i| (i.rect[2] - 37.0 * D).abs() < 0.5).unwrap().rect;
        assert!(k[0] >= touch.x - 0.5 && k[0] + k[2] <= touch.x + touch.w + 0.5, "frac {frac}: {k:?}");
    }
}

#[test]
fn the_modern_spinner_is_twelve_grey_spokes_and_classics_stays_its_blue_dots() {
    use crate::draw_ui::draw_spinner;
    use crate::palette::CLASSIC;
    for (name, p) in [("dark", &MODERN_DARK), ("light", &MODERN_LIGHT)] {
        let mut b = Batch::new();
        let mut animating = false;
        draw_spinner(&mut b, p, &mut animating, 100.0, 100.0, 30.0);
        assert!(animating, "{name}: it asks for frames while it shows");
        let inst = b.instances();
        // Thin spokes, each a line of small solid dots: all grey, none at the middle, none past the radius.
        let mut angles = std::collections::BTreeSet::new();
        for i in inst {
            let (r, g, bl) = (i.color[0], i.color[1], i.color[2]);
            assert!((r - bl).abs() < 0.08 && (g - bl).abs() < 0.08 && i.color[3] > 0.99, "{name}: a solid grey spoke, got {:?}", i.color);
            let (x, y) = (i.rect[0] + i.rect[2] * 0.5 - 100.0, i.rect[1] + i.rect[3] * 0.5 - 100.0);
            let dist = (x * x + y * y).sqrt();
            assert!(dist >= 30.0 * 0.5 && dist <= 30.0 + 0.1, "{name}: spokes run from half the radius to the radius, got {dist}");
            assert!(i.rect[2] < 30.0 * 0.3, "{name}: thin");
            angles.insert(((y.atan2(x) / std::f32::consts::TAU * 12.0).round() as i32).rem_euclid(12));
        }
        assert_eq!(angles.len(), 12, "{name}: twelve spokes");
    }
    let mut b = Batch::new();
    draw_spinner(&mut b, &CLASSIC, &mut false, 100.0, 100.0, 30.0);
    assert_eq!(b.instances().len(), 12);
    assert!(b.instances().iter().all(|i| i.params[0] > 0.0 && (i.rect[2] - i.rect[3]).abs() < 0.01), "Classic: round dots");
}

#[test]
fn the_chosen_tab_sits_in_a_neutral_capsule_that_is_not_tinted_with_the_accent() {
    use crate::glass::{chosen_capsule, lens_body_on_glass};
    for (name, p, lighter_than_bar) in [("dark", &MODERN_DARK, true), ("light", &MODERN_LIGHT, false)] {
        let c = chosen_capsule(p);
        let (r, g, b) = (c.0[0], c.0[1], c.0[2]);
        assert!((r - b).abs() < 0.04 && (g - b).abs() < 0.04, "{name}: a neutral grey, not blue-tinted: {c:?}");
        let bar = (p.glass >> 16 & 0xFF) as f32 / 255.0;
        assert_eq!(r > bar, lighter_than_bar, "{name}: Apple's capsule is lighter than the dark bar and a shade off the white one");
        // The lens at rest on the bar takes the same body.
        let l = lens_body_on_glass(p);
        assert!((l.0[0] - r).abs() < 0.04 && (l.0[2] - b).abs() < 0.04, "{name}: the lens carries the same tone: {l:?}");
        assert!(l.0[3] >= 0.8, "{name}: solid enough that the chosen words stay readable over any page");
    }
}

/// Pictures for the side-by-side with Apple's kit: every part of this job once on a page, in both
/// themes, at twice size. `KITA_BOARD=/path/prefix` saves them as raw RGBA (800 by 1100 pixels);
/// without it the test only checks that everything draws.
#[cfg(feature = "wgpu")]
#[test]
fn the_parts_of_the_kit_draw_on_one_board_in_both_themes() {
    use crate::glass::*;
    use crate::palette::{Palette, Role};
    use manga_core::ui::glass_parts as gp;
    use manga_draw::Rgba;
    use manga_platform::gpu::Gl;
    use manga_platform::render::{Renderer, RendererConfig};
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let (w, h, d) = (400.0f32, 550.0f32, 2.0f32);
    for (name, pal) in [("dark", &MODERN_DARK), ("light", &MODERN_LIGHT)] {
        let pal: &Palette = pal;
        manga_core::motion::set_lens(true);
        manga_core::motion::set_touch(None);
        manga_core::motion::set_frame(false, 9500, 0.0);
        let mut px = Vec::new();
        for _ in 0..20 {
            r.begin_frame();
            let mut b = Batch::new();
            b.rect(Rect::new(0.0, 0.0, w * d, h * d), Rgba::hex(pal.bg), 0.0);
            // Something under the glass so the rim and the bend show.
            b.rect(Rect::new(0.0, 28.0 * d, w * d, 60.0 * d), Rgba::hex(pal.card), 0.0);
            // Switches.
            for (i, on) in [false, true].into_iter().enumerate() {
                let sw = Rect::new((20.0 + i as f32 * 90.0) * d, 40.0 * d, 64.0 * d, 28.0 * d);
                draw_switch(&mut b, pal, d, sw, on);
            }
            // Buttons: Glass, Glass Prominent, destructive on glass, destructive prominent.
            let words = ["Button", "Button", "Delete", "Delete"];
            let kinds = [(ButtonKind::Quiet, false), (ButtonKind::Primary, false), (ButtonKind::Quiet, true), (ButtonKind::Primary, true)];
            for i in 0..4 {
                let rect = Rect::new((20.0 + (i % 2) as f32 * 130.0) * d, (100.0 + (i / 2) as f32 * 50.0) * d, 120.0 * d, 34.0 * d);
                draw_button(&gl, &mut r, &mut b, pal, d, rect, words[i], kinds[i].0, kinds[i].1);
            }
            // A small glass button (chip) chosen and not, and the round main button.
            draw_row_chip(&gl, &mut r, &mut b, pal, d, Rect::new(20.0 * d, 210.0 * d, 80.0 * d, 29.0 * d), "Reading", false, true);
            draw_row_chip(&gl, &mut r, &mut b, pal, d, Rect::new(110.0 * d, 210.0 * d, 80.0 * d, 29.0 * d), "All", true, true);
            draw_play_button(&mut b, pal, d, Rect::new(300.0 * d, 205.0 * d, 44.0 * d, 44.0 * d));
            // Segmented control.
            let seg = gp::segmented(20.0 * d, 260.0 * d, 220.0 * d, 2, d);
            draw_segmented(&gl, &mut r, &mut b, pal, d, &seg, &["Manga", "Anime"], 0);
            // Slider on a dark bar.
            let bar = Rect::new(20.0 * d, 310.0 * d, 360.0 * d, 44.0 * d);
            draw_capsule(&mut b, &crate::palette::READER, d, bar, Fill::Over, 0);
            crate::media_draw::slider(&mut b, d, Rect::new(40.0 * d, 310.0 * d, 320.0 * d, 44.0 * d), 0.4, false, false);
            // Search field with the clear disc, round glass buttons.
            let back = gp::round_button(20.0 * d, 390.0 * d, d);
            draw_capsule(&mut b, pal, d, back, Fill::Frost, pal.bg);
            draw_back_chevron(&mut b, back.x + back.w * 0.5, back.y + back.h * 0.5, d, glass_ink(pal, false));
            let field = Rect::new(76.0 * d, 368.0 * d, 304.0 * d, 44.0 * d);
            draw_search_field(&mut b, pal, d, field, field.h * 0.5, 1.0);
            r.text(&gl, &mut b, "Search", field.x + 44.0 * d, field.y + 28.0 * d, 17.0 * d, 200.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Body));
            draw_clear_disc(&mut b, pal, d, field.x + field.w - 22.0 * d, field.y + field.h * 0.5);
            // Spinner.
            let mut anim = false;
            crate::draw_ui::draw_spinner(&mut b, pal, &mut anim, 40.0 * d, 450.0 * d, 14.0 * d);
            // Tab bar with a chosen tab.
            let bar = gp::tab_bar(w * d, h * d, 8.0 * d, d);
            draw_bar(&mut b, pal, d, bar, Fill::Frost, pal.bg);
            draw_tab_mark(&mut b, pal, d, gp::bar_item(bar, 0, 5, d), bar, 1.0, false);
            for i in 0..5 {
                let item = gp::bar_item(bar, i, 5, d);
                draw_bar_item(&gl, &mut r, &mut b, pal, d, item, ["Library", "Updates", "History", "Browse", "More"][i], false, false, |bb, cx, cy, col| bb.circle(cx, cy, 8.0 * d, col));
            }
            r.draw(&gl, &b, ((w * d) as i32, (h * d) as i32));
            px = gl.capture(((w * d) as u32, (h * d) as u32));
            if !r.wants_redraw() {
                break;
            }
        }
        assert!(px.iter().any(|v| *v != px[0]), "{name}: something is drawn");
        if let Ok(prefix) = std::env::var("KITA_BOARD") {
            std::fs::write(format!("{prefix}-{name}.rgba"), &px).unwrap();
        }
    }
}

#[test]
fn small_glass_has_a_visible_thin_rim_all_round() {
    use crate::glass::{draw_capsule, Fill};
    for (name, p) in [("dark", &MODERN_DARK), ("light", &MODERN_LIGHT)] {
        let mut b = Batch::new();
        let r = Rect::new(10.0, 10.0, 120.0 * D, 34.0 * D);
        draw_capsule(&mut b, p, D, r, Fill::Solid, p.bg);
        let rim = b.instances().iter().find(|i| i.params[1] > 0.0 && i.params[3] == 0.0 && (i.rect[2] - r.w).abs() < 0.5).unwrap_or_else(|| panic!("{name}: no rim line round the capsule"));
        assert!(rim.color[3] > 0.1, "{name}: a clear line, not a whisper: {:?}", rim.color);
        assert!((rim.params[0] - r.h * 0.5).abs() < 0.5, "{name}: it follows the round ends");
        assert!(rim.params[1] <= 1.6 * D, "{name}: and stays thin");
    }
}

/// The owner's phone, 2026-12-06: going from More to Settings the Back button flickered before it
/// settled. A recording showed the button forming without its rim line, which then appeared in
/// one frame at the very end. The line comes in with the glass.
#[test]
fn a_forming_capsules_rim_line_comes_in_with_the_glass_not_in_one_step_at_the_end() {
    use crate::glass::{draw_capsule_formed, Fill};
    for (name, p) in [("dark", &MODERN_DARK), ("light", &MODERN_LIGHT)] {
        let r = Rect::new(10.0, 10.0, 44.0 * D, 44.0 * D);
        let rim_at = |form: f32| {
            let mut b = Batch::new();
            draw_capsule_formed(&mut b, p, D, r, Fill::Solid, p.bg, form);
            b.instances().iter().find(|i| i.params[1] > 0.0 && i.params[3] == 0.0 && (i.rect[2] - r.w).abs() < 0.5).map(|i| i.color[3]).unwrap_or(0.0)
        };
        let whole = rim_at(1.0);
        assert!(whole > 0.1, "{name}: the settled button has its line");
        let (half, nearly) = (rim_at(0.5), rim_at(0.99));
        assert!(half > whole * 0.3 && half < whole * 0.7, "{name}: half formed, the line is half there: {half} of {whole}");
        assert!(nearly > whole * 0.9, "{name}: and nearly whole just before it settles: {nearly} of {whole}");
    }
}
