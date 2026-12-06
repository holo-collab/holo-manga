//! The loading parts against the kit's measurements and Classic's flat twin (no graphics card
//! needed: the shapes in the batch are read directly).

use manga_draw::batch::Batch;
use manga_draw::Rect;

use crate::loading::*;
use crate::palette::{CLASSIC, CLASSIC_DESK, MODERN_DARK, MODERN_LIGHT, READER};

/// Premultiplied alpha of a shape.
fn alpha(i: &manga_draw::batch::Instance) -> f32 {
    i.color[3]
}

#[test]
fn the_kit_indicator_has_eight_spokes_at_sixty_percent_down_to_nine() {
    assert_eq!(SPOKES, 8);
    assert!((spoke_alpha(0) - 0.60).abs() < 1e-6, "the head");
    assert!((spoke_alpha(1) - 0.5255).abs() < 1e-3);
    assert!((spoke_alpha(7) - 0.09).abs() < 0.005, "the weakest, as the kit's {}", spoke_alpha(7));
    for age in 1..SPOKES {
        assert!(spoke_alpha(age) < spoke_alpha(age - 1), "each one behind is weaker");
    }
    assert_eq!((SMALL_DP, REGULAR_DP, LARGE_DP), (14.0, 20.0, 35.0), "the kit's three sizes");
}

#[test]
fn the_head_steps_eight_times_a_second_and_comes_round_after_a_turn() {
    assert_eq!(head_step(0.0, 8.0), 0);
    assert_eq!(head_step(0.13, 8.0), 1);
    assert_eq!(head_step(0.99, 8.0), 7);
    assert_eq!(head_step(1.0, 8.0), 0);
    assert_eq!(head_step(1.0, 4.0), 4, "Classic's four steps a second");
}

#[test]
fn modern_draws_round_opaque_spokes_inside_its_size_in_the_kits_ink() {
    for (pal, want) in [(&MODERN_DARK, 0xEBEBF5u32), (&READER, 0xEBEBF5), (&MODERN_LIGHT, 0x3C3C43)] {
        let mut b = Batch::new();
        let d = 70.0;
        draw_activity(&mut b, pal, 0.0, 100.0, 100.0, d);
        assert!(b.len() > SPOKES, "a spoke is a run of dots");
        assert_eq!(ink(pal), want);
        for i in b.instances() {
            assert!((alpha(i) - 1.0).abs() < 1e-4, "solid colour, so no bumps where dots overlap");
            let (x, y) = (i.rect[0] + i.rect[2] * 0.5, i.rect[1] + i.rect[3] * 0.5);
            let reach = ((x - 100.0).powi(2) + (y - 100.0).powi(2)).sqrt() + i.rect[2] * 0.5;
            assert!(reach <= d * 0.5 + 0.01, "inside the outer diameter");
            assert!(i.params[0] > 0.0, "round");
        }
    }
}

#[test]
fn the_head_spoke_is_the_brightest_and_it_moves_one_spoke_a_step() {
    let mut brightest = Vec::new();
    for step in 0..SPOKES {
        let mut b = Batch::new();
        draw_activity(&mut b, &MODERN_DARK, step as f32 / 8.0 + 0.01, 0.0, 0.0, 70.0);
        // The dot colours, brightest first, tell which end of the ring is the head.
        let best = b.instances().iter().max_by(|a, c| a.color[0].partial_cmp(&c.color[0]).unwrap()).unwrap();
        let (x, y) = (best.rect[0] + best.rect[2] * 0.5, best.rect[1] + best.rect[3] * 0.5);
        let ang = (y.atan2(x) + std::f32::consts::FRAC_PI_2).rem_euclid(std::f32::consts::TAU);
        brightest.push((ang / std::f32::consts::FRAC_PI_4).round() as usize % 8);
    }
    assert_eq!(brightest, vec![0, 1, 2, 3, 4, 5, 6, 7], "clockwise from the top, one spoke a step");
}

#[test]
fn classic_draws_eight_flat_square_blocks_and_nothing_round() {
    for pal in [&CLASSIC, &CLASSIC_DESK] {
        let mut b = Batch::new();
        draw_activity(&mut b, pal, 0.3, 100.0, 100.0, 70.0);
        assert_eq!(b.len(), SPOKES);
        for i in b.instances() {
            assert_eq!(i.params[0], 0.0, "square corners");
            assert_eq!(i.rect[2], i.rect[3], "a square");
        }
    }
}

#[test]
fn a_bar_with_nothing_done_is_its_track_alone_and_never_a_dot() {
    for pal in [&MODERN_DARK, &MODERN_LIGHT, &READER, &CLASSIC, &CLASSIC_DESK] {
        let mut b = Batch::new();
        draw_bar(&mut b, pal, Rect::new(10.0, 10.0, 200.0, 8.0), 0.0);
        assert_eq!(b.len(), 1, "the track only");
        let mut b = Batch::new();
        draw_bar(&mut b, pal, Rect::new(10.0, 10.0, 200.0, 8.0), 0.5);
        assert_eq!(b.len(), 2);
        let fill = b.instances()[1];
        assert!((fill.rect[2] - 100.0).abs() < 0.01, "half of the width");
    }
}

#[test]
fn modern_bar_ends_are_fully_round_and_classics_square() {
    let mut b = Batch::new();
    draw_bar(&mut b, &MODERN_DARK, Rect::new(0.0, 0.0, 200.0, 8.0), 0.5);
    assert!(b.instances().iter().all(|i| (i.params[0] - 4.0).abs() < 0.01), "radius is half the height");
    let mut c = Batch::new();
    draw_bar(&mut c, &CLASSIC_DESK, Rect::new(0.0, 0.0, 200.0, 8.0), 0.5);
    assert!(c.instances().iter().all(|i| i.params[0] == 0.0));
}

#[test]
fn a_tiny_fill_is_never_shorter_than_the_bar_is_high() {
    let mut b = Batch::new();
    draw_bar(&mut b, &MODERN_LIGHT, Rect::new(0.0, 0.0, 200.0, 8.0), 0.01);
    assert!(b.instances()[1].rect[2] >= 8.0);
}

#[test]
fn the_pull_ring_lights_its_spokes_with_the_pull() {
    let count_lit = |fill: f32| {
        let mut b = Batch::new();
        draw_pull_ring(&mut b, &CLASSIC_DESK, fill, 0.0, 0.0, 40.0);
        // Classic's twin: one block per spoke; the lit ones are the strong colour.
        let strong = b.instances().iter().map(|i| i.color[0]).fold(0.0, f32::max);
        b.instances().iter().filter(|i| (i.color[0] - strong).abs() < 1e-4).count()
    };
    assert_eq!(count_lit(0.5), 4);
    assert_eq!(count_lit(1.0), 8);
}
