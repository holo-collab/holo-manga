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
