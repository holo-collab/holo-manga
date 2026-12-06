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
