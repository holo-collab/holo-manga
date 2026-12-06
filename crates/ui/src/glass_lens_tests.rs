//! The glass moment of the switches and the glass thumb of the segmented controls. Modern with
//! Frosted glass on only: Classic and Frosted glass off draw exactly what they always did.
//! The plain tests read the drawing list; the ones that need text run with the graphics card.

use crate::glass::draw_switch;
use crate::palette::{Palette, CLASSIC, MODERN_DARK, MODERN_LIGHT};
use manga_core::motion::{knobs_moving, set_frame, set_lens, set_touch, step_knobs};
use manga_draw::batch::{Batch, KIND_GLASS};
use manga_draw::Rect;

const D: f32 = 3.0;
/// The box Modern's switch is drawn in (Apple's 64 by 28); Classic's old drawing keeps its own.
const SW: Rect = Rect { x: 100.0, y: 100.0, w: 64.0 * D, h: 28.0 * D };
const SW_CLASSIC: Rect = Rect { x: 100.0, y: 100.0, w: 51.0 * D, h: 31.0 * D };

fn hash(b: &Batch) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}", b.instances()).hash(&mut h);
    h.finish()
}

fn switch(pal: &Palette, on: bool) -> Batch {
    let mut b = Batch::new();
    draw_switch(&mut b, pal, D, if pal.round { SW } else { SW_CLASSIC }, on);
    b
}

fn glass_pieces(b: &Batch) -> usize {
    b.instances().iter().filter(|i| i.params[3] == KIND_GLASS).count()
}

fn press_on_switch() {
    set_touch(Some((SW.x + SW.w * 0.5, SW.y + SW.h * 0.5)));
}

/// A switch drawn the first time it is seen (at rest) on its own page number.
fn at_rest(pal: &Palette, on: bool, page: u64) -> Batch {
    set_frame(false, page, 0.0);
    switch(pal, on)
}

/// What the switch drew before the glass moment existed: pinned from the build before it, for
/// Classic and for Modern with Frosted glass off (the lens off), held or not.
#[test]
fn without_the_lens_a_switch_draws_exactly_what_it_always_did() {
    const PINS: [(&str, bool, u64); 6] = [
        ("light", false, 7530942873748715787),
        ("light", true, 1613721348991470026),
        ("dark", false, 17506160390654900276),
        ("dark", true, 15122566536449314091),
        ("classic", false, 5141976696976871846),
        ("classic", true, 4326170206195431628),
    ];
    set_lens(false);
    for (k, (name, on, pin)) in PINS.into_iter().enumerate() {
        let pal = match name {
            "light" => &MODERN_LIGHT,
            "dark" => &MODERN_DARK,
            _ => &CLASSIC,
        };
        set_touch(None);
        let rest = hash(&at_rest(pal, on, 800 + k as u64));
        press_on_switch();
        let held = hash(&at_rest(pal, on, 900 + k as u64));
        set_touch(None);
        assert_eq!(rest, held, "{name} {on}: holding it changes nothing without the lens");
        assert_eq!(rest, pin, "{name} {on}: the same pixels as before");
    }
}

/// The owner, 2026-12-06: "why motion on the switch locked behind frosted glass?" With Frosted
/// glass off the knob slid but no longer swelled under the finger and on its way. The motion is
/// the switch's own; only the see-through glass needs Frosted glass.
#[test]
fn with_frosted_glass_off_the_knob_still_swells_while_held_in_plain_white_and_settles_back() {
    set_lens(false);
    // The tallest white capsule of the switch: its knob.
    let knob_h = |b: &Batch| b.instances().iter().filter(|i| i.params[3] != KIND_GLASS && i.params[1] == 0.0 && i.color[0] > 0.9 && i.color[2] > 0.9 && i.color[3] > 0.9 && i.rect[2] > i.rect[3] * 1.1).map(|i| i.rect[3]).fold(0.0, f32::max);
    for (k, p) in [&MODERN_LIGHT, &MODERN_DARK].into_iter().enumerate() {
        let page = 1200 + k as u64;
        set_touch(None);
        let rest = knob_h(&at_rest(p, false, page));
        assert!(rest > 0.0, "the knob is found");
        press_on_switch();
        let mut b = Batch::new();
        for _ in 0..40 {
            step_knobs(1.0 / 60.0, false);
            set_frame(false, page, 0.0);
            b = switch(p, false);
        }
        assert_eq!(glass_pieces(&b), 0, "no glass without Frosted glass");
        assert!(knob_h(&b) > rest * 1.2, "held, the white knob has swelled: {} against {rest}", knob_h(&b));
        set_touch(None);
        for _ in 0..180 {
            step_knobs(1.0 / 60.0, false);
            set_frame(false, page, 0.0);
            b = switch(p, false);
        }
        assert!((knob_h(&b) - rest).abs() < 0.01, "let go, it settles back");
        assert!(!knobs_moving(), "and nothing asks for frames");
        // Reduce motion: no swelling at all.
        press_on_switch();
        for _ in 0..40 {
            step_knobs(1.0 / 60.0, true);
            set_frame(true, page + 50, 0.0);
            b = switch(p, false);
        }
        assert!((knob_h(&b) - rest).abs() < 0.01, "Reduce motion keeps it still");
        set_touch(None);
    }
}

#[test]
fn at_rest_a_switch_is_plain_with_no_glass_in_modern() {
    set_lens(true);
    set_touch(None);
    for (k, p) in [&MODERN_LIGHT, &MODERN_DARK].into_iter().enumerate() {
        for on in [false, true] {
            let b = at_rest(p, on, 1000 + k as u64 * 2 + on as u64);
            assert_eq!(glass_pieces(&b), 0, "a switch at rest draws no glass");
        }
    }
    assert!(!knobs_moving());
}

#[test]
fn a_held_switch_knob_turns_to_glass_and_a_quick_tap_still_shows_it_on_the_way() {
    set_lens(true);
    for (k, p) in [&MODERN_LIGHT, &MODERN_DARK].into_iter().enumerate() {
        let page = 1100 + k as u64;
        set_frame(false, page, 0.0);
        set_touch(None);
        switch(p, false);
        // Finger down on it.
        press_on_switch();
        let mut shown = false;
        for _ in 0..12 {
            step_knobs(1.0 / 60.0, false);
            set_frame(false, page, 0.0);
            shown |= glass_pieces(&switch(p, false)) > 0;
        }
        assert!(shown, "held: the knob has turned to glass");
        // Let go and tap through: the value changes and the knob travels, still glass on the way.
        set_touch(None);
        set_frame(false, page, 0.0);
        let first = switch(p, true);
        step_knobs(1.0 / 60.0, false);
        set_frame(false, page, 0.0);
        let on_the_way = switch(p, true);
        assert!(glass_pieces(&first) > 0 || glass_pieces(&on_the_way) > 0, "a plain tap shows the glass moment while it travels");
        for _ in 0..180 {
            step_knobs(1.0 / 60.0, false);
            set_frame(false, page, 0.0);
            switch(p, true);
        }
        set_frame(false, page, 0.0);
        let after = switch(p, true);
        assert_eq!(glass_pieces(&after), 0, "settled: white again, no glass");
        assert!(!knobs_moving(), "and nothing asks for frames");
    }
}

fn pieces(b: &Batch) -> Vec<(f32, [f32; 4])> {
    b.instances().iter().map(|i| (i.params[3], i.rect)).collect()
}

#[test]
fn at_rest_the_switch_is_a_wide_track_with_a_capsule_knob_wider_than_tall_and_no_glass() {
    set_lens(true);
    set_touch(None);
    for (k, on) in [false, true].into_iter().enumerate() {
        let b = at_rest(&MODERN_LIGHT, on, 3000 + k as u64);
        assert_eq!(glass_pieces(&b), 0);
        let rects: Vec<[f32; 4]> = pieces(&b).into_iter().map(|p| p.1).collect();
        let track = rects[0];
        assert_eq!(track[2], SW.w, "the track fills the switch's box in width");
        assert_eq!(track[3], SW.h, "and is as high as Apple's 28 dp track");
        let knob = rects.iter().skip(1).filter(|r| r[2] > r[3] * 1.2).count();
        assert!(knob >= 1, "a capsule knob wider than tall: {rects:?}");
    }
}

#[test]
fn a_held_knob_is_a_lens_taller_than_the_track_with_one_clean_edge_over_off_and_on_tracks() {
    set_lens(true);
    for (k, on) in [false, true].into_iter().enumerate() {
        let page = 3100 + k as u64;
        set_frame(false, page, 0.0);
        set_touch(None);
        let rest = switch(&MODERN_LIGHT, on);
        let track_h = rest.instances()[0].rect[3];
        press_on_switch();
        let mut b = rest;
        for _ in 0..40 {
            step_knobs(1.0 / 60.0, false);
            set_frame(false, page, 0.0);
            b = switch(&MODERN_LIGHT, on);
        }
        set_touch(None);
        let lens = b.instances().iter().find(|i| i.params[3] == KIND_GLASS).expect("the knob turned to glass");
        assert!(lens.extra[2] < 0.5 && lens.params[2] > 0.5, "real glass, marked as a lens");
        assert!(lens.rect[3] > track_h * 1.2, "it stands out of the track's height: {} against {track_h}", lens.rect[3]);
        assert!(lens.rect[2] > lens.rect[3], "a capsule");
        // One edge: no white capsule is left showing around it.
        let white = b.instances().iter().filter(|i| i.params[3] != KIND_GLASS && i.color[0] > 0.9 && i.color[1] > 0.9 && i.color[2] > 0.9 && i.color[3] > 0.2 && i.rect[2] > i.rect[3] * 1.2 && (i.rect[3] - lens.rect[3]).abs() > 0.5).count();
        assert_eq!(white, 0, "no second outline");
    }
}

const MARK: Rect = Rect { x: 100.0, y: 100.0, w: 70.0 * D, h: 52.0 * D };

/// The bar the mark lives in: five tabs wide, the mark's own height plus the bar's padding.
const BAR: Rect = Rect { x: 90.0, y: 90.0, w: 5.0 * 70.0 * D + 20.0, h: 52.0 * D + 20.0 };

fn tab_mark(pal: &Palette, fade: f32, moving: bool, page: u64) -> Batch {
    tab_mark_at(pal, MARK.x, fade, moving, page)
}

fn tab_mark_at(pal: &Palette, x: f32, fade: f32, moving: bool, page: u64) -> Batch {
    set_frame(false, page, 0.0);
    let mut b = Batch::new();
    crate::glass::draw_tab_mark(&mut b, pal, D, Rect { x, ..MARK }, BAR, fade, moving);
    b
}

/// The owner's phone, 2026-12-06: with Frosted glass on the mark flickered when changing tabs.
/// A recording showed it flat the whole way across, then flipping between the flat capsule and
/// the lens frame by frame as it settled, then a pop at the end. The lift was remembered by the
/// mark's own place, so every step of its travel began a new one.
#[test]
fn the_tab_mark_stays_lifted_all_the_way_across_the_bar() {
    set_lens(true);
    set_touch(None);
    // The lens's thickness in each frame of a trip to the right (None: no lens that frame).
    let mut seen = Vec::new();
    for k in 0..24 {
        step_knobs(1.0 / 60.0, false);
        let b = tab_mark_at(&MODERN_DARK, MARK.x + k as f32 * 7.3, 1.0, true, 5300);
        seen.push(b.instances().iter().find(|i| i.params[3] == KIND_GLASS).map(|i| i.uv[0]));
    }
    let from = seen.iter().position(|s| s.is_some()).expect("it lifts on the way");
    assert!(from <= 3, "it lifts as soon as it sets off, not at the end: first lens in frame {from}");
    let thick: Vec<f32> = seen[from..].iter().map(|s| s.expect("once lifted it does not drop back on the way")).collect();
    assert!(thick.windows(2).all(|w| w[1] >= w[0] - 1e-4), "and only rises while it travels: {thick:?}");
    // Landing: the lens fades away with its lift, so the last frame that still has one is all
    // but gone (it used to stay at full strength over the capsule, then vanish in one frame).
    let mut last = 1.0;
    for _ in 0..120 {
        step_knobs(1.0 / 60.0, false);
        let b = tab_mark_at(&MODERN_DARK, MARK.x + 23.0 * 7.3, 1.0, false, 5300);
        match b.instances().iter().find(|i| i.params[3] == KIND_GLASS) {
            Some(g) => last = g.uv[1],
            None => break,
        }
    }
    assert!(last < 0.06, "the lens is nearly gone before it is dropped: {last}");
}

fn rail_mark_at_rest(pal: &Palette, page: u64) -> Batch {
    set_frame(false, page, 0.0);
    let mut b = Batch::new();
    let zone = Rect { x: 40.0, y: 40.0, w: 70.0 * D, h: 5.0 * 56.0 * D };
    let mark = Rect { x: 40.0 + 12.0 * D, y: 40.0 + 56.0 * D, w: 45.0 * D, h: 64.0 * D };
    crate::glass::draw_rail_mark(&mut b, pal, D, mark, zone, false);
    b
}

/// The mark at rest, with the lens on, is the flat capsule it always was (pinned from the build
/// before the mark became one continuous shape): the tab bar's and the side rail's, both themes.
#[test]
fn at_rest_with_the_lens_on_the_marks_are_the_flat_capsules_they_always_were() {
    const PINS: [(&str, u64, u64); 2] = [("light", 5996270198968346385, 4272662055098104037), ("dark", 5145756112345900067, 2119073821071911213)];
    set_lens(true);
    set_touch(None);
    for (k, (name, tab_pin, rail_pin)) in PINS.into_iter().enumerate() {
        let pal = if name == "light" { &MODERN_LIGHT } else { &MODERN_DARK };
        let tab = tab_mark(pal, 1.0, false, 5400 + k as u64);
        let rail = rail_mark_at_rest(pal, 5410 + k as u64);
        assert_eq!((glass_pieces(&tab), glass_pieces(&rail)), (0, 0), "{name}: flat at rest");
        assert_eq!(hash(&tab), tab_pin, "{name}: the tab bar's capsule");
        assert_eq!(hash(&rail), rail_pin, "{name}: the rail's capsule");
    }
}

/// How many capsule-sized pieces (not shadows) a mark is drawn with this frame.
fn mark_shapes(b: &Batch, w: f32, h: f32) -> usize {
    b.instances().iter().filter(|i| i.rect[2] > w * 0.9 && i.rect[3] > h * 0.9 && !(i.params[3] == manga_draw::batch::KIND_SHAPE && i.params[2] > 0.0)).count()
}

/// The owner's phone, 2026-12-06, after the first fix: the mark was still two shapes while it
/// travelled (the flat capsule faded out under a lens that faded in, and the lens at half
/// strength was darker than both), and at the end the lens dropped out in one frame. Now it is
/// one shape from rest to lens and back: one piece in every frame, its lens amount (the shader's
/// own `materialise`) only rising on the way out and only falling on the way back, by small steps.
#[test]
fn the_tab_mark_is_one_shape_in_every_frame_from_rest_to_lens_and_back() {
    use manga_draw::batch::GLASS_MARK;
    set_lens(true);
    set_touch(None);
    for (k, pal) in [&MODERN_LIGHT, &MODERN_DARK].into_iter().enumerate() {
        let page = 5500 + k as u64;
        let rest = tab_mark(pal, 1.0, false, page);
        assert_eq!(mark_shapes(&rest, MARK.w, MARK.h), 1, "at rest: the capsule");
        let (mut amounts, mut x) = (Vec::new(), MARK.x);
        for f in 0..40 {
            step_knobs(1.0 / 60.0, false);
            x += 6.0;
            let b = tab_mark_at(pal, x, 1.0, true, page);
            assert_eq!(mark_shapes(&b, MARK.w, MARK.h), 1, "{k}: one shape while it travels (frame {f})");
            amounts.push(b.instances().iter().find(|i| i.params[3] == KIND_GLASS).map(|i| (i.uv[1], i.params[2])));
        }
        let up: Vec<f32> = amounts.iter().map(|a| a.map_or(0.0, |(l, z)| { assert_eq!(z, GLASS_MARK, "the lens is the mark's own shape"); l })).collect();
        assert!(up.windows(2).all(|w| w[1] >= w[0] - 1e-5 && w[1] - w[0] <= 0.2), "{k}: the lens amount rises by small steps: {up:?}");
        assert!(*up.last().unwrap() > 0.95, "{k}: and reaches the whole lens: {up:?}");
        let mut down = Vec::new();
        for f in 0..120 {
            step_knobs(1.0 / 60.0, false);
            let b = tab_mark_at(pal, x, 1.0, false, page);
            assert_eq!(mark_shapes(&b, MARK.w, MARK.h), 1, "{k}: one shape while it settles (frame {f})");
            down.push(b.instances().iter().find(|i| i.params[3] == KIND_GLASS).map_or(0.0, |i| i.uv[1]));
        }
        assert!(down.windows(2).all(|w| w[1] <= w[0] + 1e-5 && w[0] - w[1] <= 0.2), "{k}: it falls by small steps: {down:?}");
        assert!(*down.iter().find(|l| **l > 0.0).unwrap() > 0.5 && down.iter().rev().take_while(|l| **l == 0.0).count() > 20, "{k}: it ends at the capsule: {down:?}");
        // The last piece before the capsule is all but the capsule already.
        let last = down.iter().copied().filter(|l| *l > 0.0).last().unwrap();
        assert!(last <= 0.006, "{k}: the lens is a few thousandths when it is dropped: {last}");
        let end = tab_mark_at(pal, MARK.x, 1.0, false, page);
        assert_eq!(glass_pieces(&end), 0, "{k}: settled: flat again");
    }
}

/// The side rail's mark is the same single shape.
#[test]
fn the_rails_mark_is_one_shape_in_every_frame_from_rest_to_lens_and_back() {
    set_lens(true);
    set_touch(None);
    let zone = Rect { x: 40.0, y: 40.0, w: 70.0 * D, h: 5.0 * 56.0 * D };
    for (k, pal) in [&MODERN_LIGHT, &MODERN_DARK].into_iter().enumerate() {
        let page = 5600 + k as u64;
        let mark_at = |y: f32, moving: bool| {
            set_frame(false, page, 0.0);
            let mut b = Batch::new();
            crate::glass::draw_rail_mark(&mut b, pal, D, Rect { x: 40.0 + 12.0 * D, y, w: 45.0 * D, h: 64.0 * D }, zone, moving);
            b
        };
        let (mut y, mut seen) = (zone.y + 56.0 * D, Vec::new());
        for _ in 0..40 {
            step_knobs(1.0 / 60.0, false);
            y += 6.0;
            let b = mark_at(y, true);
            assert_eq!(mark_shapes(&b, 45.0 * D, 64.0 * D), 1, "{k}: one shape while it travels");
            seen.push(b.instances().iter().find(|i| i.params[3] == KIND_GLASS).map_or(0.0, |i| i.uv[1]));
        }
        assert!(seen.windows(2).all(|w| w[1] >= w[0] - 1e-5 && w[1] - w[0] <= 0.2) && *seen.last().unwrap() > 0.95, "{k}: {seen:?}");
        let mut down = Vec::new();
        for _ in 0..120 {
            step_knobs(1.0 / 60.0, false);
            let b = mark_at(y, false);
            assert_eq!(mark_shapes(&b, 45.0 * D, 64.0 * D), 1, "{k}: one shape while it settles");
            down.push(b.instances().iter().find(|i| i.params[3] == KIND_GLASS).map_or(0.0, |i| i.uv[1]));
        }
        assert!(down.windows(2).all(|w| w[1] <= w[0] + 1e-5 && w[0] - w[1] <= 0.2), "{k}: {down:?}");
        assert!(down.iter().copied().filter(|l| *l > 0.0).last().unwrap() <= 0.006, "{k}: the lens is a few thousandths when it is dropped");
    }
}

/// What the tab bar's mark drew before it was glass (pinned from the build before): Classic and
/// Modern with Frosted glass off.
#[test]
fn without_the_lens_the_tab_mark_is_the_flat_pill_it_always_was() {
    const PINS: [(&str, u64); 3] = [("light", 5996270198968346385), ("dark", 5145756112345900067), ("classic", 1120763481121129152)];
    set_lens(false);
    set_touch(None);
    for (k, (name, pin)) in PINS.into_iter().enumerate() {
        let pal = match name {
            "light" => &MODERN_LIGHT,
            "dark" => &MODERN_DARK,
            _ => &CLASSIC,
        };
        let b = tab_mark(pal, 1.0, k == 1, 5000 + k as u64);
        assert_eq!(glass_pieces(&b), 0, "{name}: no glass without the lens");
        assert_eq!(hash(&b), pin, "{name}: the flat pill is unchanged");
    }
}

#[test]
fn the_tab_mark_is_a_flat_neutral_capsule_at_rest_and_the_same_glass_lens_as_the_segmented_thumb_while_it_travels() {
    set_lens(true);
    set_touch(None);
    for (k, pal) in [&MODERN_LIGHT, &MODERN_DARK].into_iter().enumerate() {
        // At rest (Apple's picture): a flat neutral capsule exactly the mark, no glass, no accent tint.
        let rest = tab_mark(pal, 1.0, false, 5100 + k as u64);
        assert_eq!(glass_pieces(&rest), 0, "no glass at rest");
        let cap = crate::glass::chosen_capsule(pal);
        let flat = rest.instances().iter().find(|i| (i.rect[2] - MARK.w).abs() < 0.5 && (i.rect[3] - MARK.h).abs() < 0.5).expect("the capsule");
        assert!((flat.color[0] - cap.0[0]).abs() < 0.01 && (flat.color[2] - cap.0[2]).abs() < 0.01, "the neutral capsule: {:?}", flat.color);
        // Travelling: it lifts into the same lens as the segmented thumb.
        let mut b = rest;
        for _ in 0..30 {
            step_knobs(1.0 / 60.0, false);
            b = tab_mark(pal, 1.0, true, 5100 + k as u64);
        }
        assert_eq!(glass_pieces(&b), 1, "one lens");
        let g = b.instances().iter().find(|i| i.params[3] == KIND_GLASS).unwrap();
        assert!(g.extra[2] < 0.5 && g.params[2] > 0.5, "real glass, marked as a lens");
        let body = crate::glass::lens_body_on_glass(pal);
        assert!((g.color[3] - body.0[3]).abs() < 0.001, "the tint a lens on a bar's glass takes: {} against {}", g.color[3], body.0[3]);
        assert!((g.params[1] - 1.0).abs() < 0.001, "over the bar's own frost it shows the same blurred page the bar shows, not a sharp page: {}", g.params[1]);
        for _ in 0..90 {
            step_knobs(1.0 / 60.0, false);
            tab_mark(pal, 1.0, false, 5100 + k as u64);
        }
    }
}

#[test]
fn the_tab_mark_lifts_while_pressed_and_while_it_travels_and_settles_after() {
    set_lens(true);
    // The mark's width: the lens while it is lifted, else the flat capsule at rest.
    let width = |b: &Batch| b.instances().iter().find(|i| i.params[3] == KIND_GLASS).map(|i| i.rect[2]).unwrap_or(MARK.w);
    set_touch(None);
    let rest = width(&tab_mark(&MODERN_LIGHT, 1.0, false, 5200));
    let mut lifted = 0.0;
    for _ in 0..30 {
        step_knobs(1.0 / 60.0, false);
        lifted = width(&tab_mark(&MODERN_LIGHT, 1.0, true, 5200));
    }
    assert!(lifted > rest * 1.04, "it grows on its way between tabs: {rest} -> {lifted}");
    for _ in 0..90 {
        step_knobs(1.0 / 60.0, false);
        tab_mark(&MODERN_LIGHT, 1.0, false, 5200);
    }
    assert!((width(&tab_mark(&MODERN_LIGHT, 1.0, false, 5200)) - rest).abs() < 0.01, "and settles back");
    // Held by a finger on the bar: the same.
    set_touch(Some((MARK.x + 5.0, MARK.y + 5.0)));
    for _ in 0..30 {
        step_knobs(1.0 / 60.0, false);
        lifted = width(&tab_mark(&MODERN_LIGHT, 1.0, false, 5200));
    }
    assert!(lifted > rest * 1.04, "and under a finger: {lifted}");
    set_touch(None);
}

#[test]
fn a_half_faded_tab_mark_takes_its_glass_with_it() {
    set_lens(true);
    set_touch(None);
    // On its way between tabs (at rest the mark is a flat capsule).
    let (mut a, mut b) = (Batch::new(), Batch::new());
    for _ in 0..30 {
        step_knobs(1.0 / 60.0, false);
        a = tab_mark(&MODERN_DARK, 0.5, true, 5300);
        b = tab_mark(&MODERN_DARK, 1.0, true, 5300);
    }
    // The mark is drawn at half strength as a whole (its live press slot says how strongly).
    let c = |b: &Batch| b.instances().iter().find(|i| i.params[3] == KIND_GLASS).unwrap().uv[2];
    assert!((c(&a) - c(&b) * 0.5).abs() < 0.01 && c(&b) > 0.99);
    assert_eq!(tab_mark(&MODERN_DARK, 0.0, false, 5302).instances().len(), 0);
}

const SLIDER: Rect = Rect { x: 100.0, y: 100.0, w: 300.0 * D, h: 44.0 * D };

fn slider_at(grown: bool, page: u64) -> Batch {
    set_frame(false, page, 0.0);
    let mut b = Batch::new();
    crate::media_draw::slider(&mut b, D, SLIDER, 0.4, false, grown);
    b
}

/// What the reader's and the player's slider drew before its knob could turn to glass (pinned
/// from the build before): the lens off, held or not.
#[test]
fn without_the_lens_the_slider_draws_exactly_what_it_always_did() {
    const PINS: [(bool, u64); 2] = [(false, 17356741650944601644), (true, 4058422886589209243)];
    set_lens(false);
    set_touch(Some((SLIDER.x + SLIDER.w * 0.4, SLIDER.y + SLIDER.h * 0.5)));
    for (k, (grown, pin)) in PINS.into_iter().enumerate() {
        let b = slider_at(grown, 6000 + k as u64);
        assert_eq!(glass_pieces(&b), 0);
        assert_eq!(hash(&b), pin, "grown {grown}");
    }
    set_touch(None);
}

#[test]
fn a_held_slider_knob_turns_to_a_glass_lens_and_goes_back_to_the_white_knob() {
    set_lens(true);
    set_touch(None);
    let rest = slider_at(false, 6100);
    assert_eq!(glass_pieces(&rest), 0, "at rest the knob is the plain white one");
    let mut held = rest;
    for _ in 0..40 {
        step_knobs(1.0 / 60.0, false);
        held = slider_at(true, 6100);
    }
    let lens = held.instances().iter().find(|i| i.params[3] == KIND_GLASS).expect("the knob turned to glass while held");
    assert!(lens.extra[2] < 0.5 && lens.params[2] > 0.5, "real glass, marked as a lens");
    assert!((lens.params[1] - 1.0).abs() < 0.001, "it sits on the bar's own glass, so it shows the bar's blurred page");
    assert!(lens.rect[2] > 30.0 * D && lens.rect[3] > 24.0 * D, "bigger than the 20 dp knob: {:?}", lens.rect);
    let cx = lens.rect[0] + lens.rect[2] * 0.5;
    assert!((cx - (SLIDER.x + SLIDER.w * 0.4)).abs() < 1.0, "centred on the value: {cx}");
    // One edge: no white disc left around it.
    let white = held.instances().iter().filter(|i| i.params[3] != KIND_GLASS && i.color[0] > 0.9 && i.color[1] > 0.9 && i.color[2] > 0.9 && i.color[3] > 0.2 && (i.rect[2] - i.rect[3]).abs() < 1.0 && i.rect[2] < 30.0 * D).count();
    assert_eq!(white, 0, "no white knob under the glass");
    set_touch(None);
    slider_at(false, 6100);
    for _ in 0..90 {
        step_knobs(1.0 / 60.0, false);
        slider_at(false, 6100);
    }
    assert_eq!(glass_pieces(&slider_at(false, 6100)), 0, "back to the white knob");
    assert!(!knobs_moving());
}

#[test]
fn the_switch_is_apples_64_by_28_and_its_row_gives_it_that_box() {
    use manga_core::ui::glass_parts as gp;
    assert_eq!((gp::SWITCH_W_DP, gp::SWITCH_H_DP), (64.0, 28.0), "Apple's switch is 64 by 28");
    let row = Rect::new(0.0, 0.0, 360.0 * D, 60.0 * D);
    let g = gp::row_grid(row, gp::RowLead::None, gp::RowEnd::Switch, D);
    let e = g.end.unwrap();
    assert_eq!((e.w, e.h), (64.0 * D, 28.0 * D));
    assert_eq!((gp::GLASS_SWITCH_KNOB_W_DP, gp::GLASS_SWITCH_KNOB_H_DP), (36.0, 24.0), "a capsule knob nearly the track's height");
    assert!(gp::GLASS_SWITCH_TRACK_H_DP * D <= e.h && gp::GLASS_LENS_W_DP > gp::SWITCH_W_DP * 0.6);
}

#[test]
fn with_reduce_motion_the_switch_has_no_glass_moment() {
    set_lens(true);
    press_on_switch();
    for on in [false, true] {
        set_frame(true, 1200, 0.0);
        assert_eq!(glass_pieces(&switch(&MODERN_LIGHT, on)), 0);
    }
    set_touch(None);
}

#[cfg(feature = "wgpu")]
mod segmented {
    use super::*;
    use crate::glass::draw_segmented_faded;
    use manga_core::ui::glass_parts as gp;
    use manga_platform::render::{Renderer, RendererConfig};

    const LABELS: [&str; 2] = ["Manga", "Anime"];

    fn rig() -> Option<(manga_platform::Gl, Renderer)> {
        let gl = manga_platform::Gl::headless()?;
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        r.load_fonts();
        Some((gl, r))
    }

    fn control(gl: &manga_platform::Gl, r: &mut Renderer, pal: &Palette, active: usize, fade: f32, page: u64) -> Batch {
        set_frame(false, page, 0.0);
        let seg = gp::segmented(50.0, 50.0, 300.0, 2, D);
        let mut b = Batch::new();
        draw_segmented_faded(gl, r, &mut b, pal, D, &seg, &LABELS, active, fade);
        b
    }

    #[test]
    fn at_rest_the_chosen_segment_is_a_lighter_flat_capsule_and_glass_only_while_touched() {
        let Some((gl, mut r)) = rig() else { return eprintln!("no graphics card: skipped") };
        set_lens(true);
        set_touch(None);
        for (k, p) in [&MODERN_LIGHT, &MODERN_DARK].into_iter().enumerate() {
            // At rest (the kit's picture): a lighter round capsule on the track, no glass.
            let b = control(&gl, &mut r, p, 0, 1.0, 2000 + k as u64);
            assert_eq!(glass_pieces(&b), 0, "at rest the chosen segment is flat, not glass");
            let seg = gp::segmented(50.0, 50.0, 300.0, 2, D);
            let thumb = b.instances().iter().find(|i| i.params[3] == 0.0 && (i.rect[2] - seg.thumbs[0].w).abs() < 1.0 && i.color[3] > 0.2 && i.params[0] > 0.0).expect("the lighter capsule");
            assert!((thumb.params[0] - thumb.rect[3] * 0.5).abs() < 1.0, "fully round ends");
            assert!(!knobs_moving(), "at rest nothing moves");
            // Touched: the same piece becomes the glass lens, painted late so it bends the words.
            set_touch(Some((60.0, 60.0)));
            let mut held = Batch::new();
            for _ in 0..12 {
                step_knobs(1.0 / 60.0, false);
                held = control(&gl, &mut r, p, 0, 1.0, 2000 + k as u64);
            }
            set_touch(None);
            assert_eq!(glass_pieces(&held), 1, "touched: one glass thumb");
            let g = held.instances().iter().find(|i| i.params[3] == KIND_GLASS).unwrap();
            assert!(g.extra[2] < 0.5 && g.params[2] > 0.5, "real glass, marked as a lens");
            for _ in 0..90 {
                step_knobs(1.0 / 60.0, false);
                control(&gl, &mut r, p, 0, 1.0, 2000 + k as u64);
            }
            assert!(!knobs_moving());
        }
    }

    /// The kit: every label is white (the page's text colour), the chosen one is not greyed out
    /// or coloured differently.
    #[test]
    fn all_the_labels_of_a_segmented_control_are_in_the_text_colour() {
        let Some((gl, mut r)) = rig() else { return eprintln!("no graphics card: skipped") };
        set_lens(true);
        set_touch(None);
        for (k, p) in [&MODERN_LIGHT, &MODERN_DARK].into_iter().enumerate() {
            let b = control(&gl, &mut r, p, 0, 1.0, 2400 + k as u64);
            let text = |v: u32, sh: u32| ((v >> sh) & 0xFF) as f32 / 255.0;
            let glyphs: Vec<_> = b.instances().iter().filter(|i| i.params[3] == manga_draw::batch::KIND_GLYPH && i.color[3] > 0.5).collect();
            assert!(!glyphs.is_empty());
            for g in glyphs {
                let a = g.color[3];
                assert!((g.color[0] / a - text(p.text, 16)).abs() < 0.03 && (g.color[2] / a - text(p.text, 0)).abs() < 0.03, "a label is not in the text colour: {:?}", g.color);
            }
        }
    }

    #[test]
    fn the_thumb_lifts_while_the_pointer_is_on_the_control_and_settles() {
        let Some((gl, mut r)) = rig() else { return eprintln!("no graphics card: skipped") };
        set_lens(true);
        // The thumb's width: the glass lens while it is lifted, else the flat capsule at rest.
        let flat_w = gp::segmented(50.0, 50.0, 300.0, 2, D).thumbs[0].w;
        let size = |b: &Batch| b.instances().iter().find(|i| i.params[3] == KIND_GLASS).map(|i| i.rect[2]).unwrap_or(flat_w);
        set_touch(None);
        let rest = size(&control(&gl, &mut r, &MODERN_LIGHT, 0, 1.0, 2100));
        set_touch(Some((60.0, 60.0)));
        let mut held = 0.0f32;
        for _ in 0..20 {
            step_knobs(1.0 / 60.0, false);
            held = size(&control(&gl, &mut r, &MODERN_LIGHT, 0, 1.0, 2100));
        }
        assert!(held > rest * 1.04, "the thumb grows while held: {rest} -> {held}");
        set_touch(None);
        control(&gl, &mut r, &MODERN_LIGHT, 0, 1.0, 2100);
        for _ in 0..60 {
            step_knobs(1.0 / 60.0, false);
            control(&gl, &mut r, &MODERN_LIGHT, 0, 1.0, 2100);
        }
        assert!((size(&control(&gl, &mut r, &MODERN_LIGHT, 0, 1.0, 2100)) - rest).abs() < 0.01, "and settles back");
        assert!(!knobs_moving());
    }

    #[test]
    fn a_control_faded_to_nothing_draws_nothing_and_a_half_faded_one_takes_its_glass_with_it() {
        let Some((gl, mut r)) = rig() else { return eprintln!("no graphics card: skipped") };
        set_lens(true);
        set_touch(None);
        assert_eq!(control(&gl, &mut r, &MODERN_LIGHT, 0, 0.0, 2200).instances().len(), 0);
        // Touched, so the thumb is glass (at rest it is a flat capsule).
        set_touch(Some((60.0, 60.0)));
        for _ in 0..12 {
            step_knobs(1.0 / 60.0, false);
            control(&gl, &mut r, &MODERN_LIGHT, 0, 1.0, 2201);
        }
        let half = control(&gl, &mut r, &MODERN_LIGHT, 0, 0.5, 2201);
        let full = control(&gl, &mut r, &MODERN_LIGHT, 0, 1.0, 2201);
        set_touch(None);
        // The thumb is drawn at half strength as a whole (its live press slot says how strongly).
        let glass = |b: &Batch| b.instances().iter().find(|i| i.params[3] == KIND_GLASS).unwrap().uv[2];
        assert!((glass(&half) - glass(&full) * 0.5).abs() < 0.01 && glass(&full) > 0.99, "the glass fades with the control");
    }

    /// What the control drew before it had glass (pinned from the build before): Classic and
    /// Modern with Frosted glass off.
    #[test]
    fn without_the_lens_the_segmented_control_draws_what_it_always_did() {
        let Some((gl, mut r)) = rig() else { return eprintln!("no graphics card: skipped") };
        set_lens(false);
        set_touch(Some((60.0, 60.0)));
        // Words come from fonts other tests share, so the pixels cannot be pinned across a whole
        // run: with the lens off the control draws no glass thumb, held or not, and the same
        // twice; Classic is the same with the lens on or off.
        for (k, p) in [&MODERN_LIGHT, &MODERN_DARK, &CLASSIC].into_iter().enumerate() {
            let a = control(&gl, &mut r, p, k.min(1), 1.0, 2300 + k as u64 * 2);
            let b = control(&gl, &mut r, p, k.min(1), 1.0, 2301 + k as u64 * 2);
            assert_eq!(glass_pieces(&a), 0, "no glass thumb without the lens");
            assert_eq!(hash(&a), hash(&b));
        }
        let off = hash(&control(&gl, &mut r, &CLASSIC, 0, 1.0, 2310));
        set_lens(true);
        let on = hash(&control(&gl, &mut r, &CLASSIC, 0, 1.0, 2311));
        assert_eq!(off, on, "Classic has no glass thumb");
        set_touch(None);
    }
}

/// The colour of the first piece drawn (the track), as 0xRRGGBB.
fn first_colour(b: &Batch) -> u32 {
    let c = b.instances()[0].color;
    let q = |v: f32| (v * 255.0).round() as u32;
    (q(c[0]) << 16) | (q(c[1]) << 8) | q(c[2])
}

#[test]
fn the_on_track_is_apples_green_in_both_themes_and_with_or_without_the_lens() {
    for lens in [true, false] {
        set_lens(lens);
        set_touch(None);
        for (k, (pal, green)) in [(&MODERN_DARK, 0x30D158_u32), (&MODERN_LIGHT, 0x34C759)].into_iter().enumerate() {
            let b = at_rest(pal, true, 7000 + k as u64 + if lens { 0 } else { 10 });
            let got = first_colour(&b);
            let diff = |a: u32, b: u32| ((a >> 16) & 0xFF).abs_diff((b >> 16) & 0xFF) + ((a >> 8) & 0xFF).abs_diff((b >> 8) & 0xFF) + (a & 0xFF).abs_diff(b & 0xFF);
            assert!(diff(got, green) <= 3, "lens {lens} theme {k}: the track is {got:06X}, Apple's is {green:06X}");
        }
    }
    set_lens(true);
}

#[test]
fn modern_draws_the_same_capsule_knob_with_frosted_glass_off_as_on() {
    // Same shapes with the plain material: the track and the capsule knob, no round knob.
    let shapes = |lens: bool, page: u64| {
        set_lens(lens);
        set_touch(None);
        pieces(&at_rest(&MODERN_DARK, true, page)).into_iter().map(|p| p.1).collect::<Vec<_>>()
    };
    let (on, off) = (shapes(true, 7100), shapes(false, 7101));
    assert_eq!(on, off, "the switch at rest is the same drawing with and without Frosted glass");
    set_lens(true);
}

#[test]
fn the_track_carries_apples_small_marks_a_bar_when_on_and_a_ring_when_off() {
    set_lens(true);
    set_touch(None);
    for (k, on) in [true, false].into_iter().enumerate() {
        let b = at_rest(&MODERN_DARK, on, 7200 + k as u64);
        let rects: Vec<[f32; 4]> = pieces(&b).into_iter().map(|p| p.1).collect();
        let (track, knob_w) = (rects[0], 36.0 * D);
        // A mark: a small piece inside the track, clear of the knob and much narrower than it.
        let marks: Vec<&[f32; 4]> = rects.iter().skip(1).filter(|r| r[2] < knob_w * 0.5 && r[3] < track[3] && r[0] >= track[0] && r[0] + r[2] <= track[0] + track[2]).collect();
        assert!(!marks.is_empty(), "on={on}: no mark on the track: {rects:?}");
        let knob = rects.iter().skip(1).find(|r| r[2] > knob_w * 0.9).expect("the knob");
        let mid = track[0] + track[2] * 0.5;
        let mark_x = marks[0][0] + marks[0][2] * 0.5;
        // On: the knob is at the right, the bar at the left. Off: the other way round.
        assert_eq!(mark_x < mid, knob[0] > mid - knob[2] * 0.5, "on={on}: the mark sits on the free side of the track");
    }
}
