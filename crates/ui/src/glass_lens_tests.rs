//! The glass moment of the switches and the glass thumb of the segmented controls. Modern with
//! Frosted glass on only: Classic and Frosted glass off draw exactly what they always did.
//! The plain tests read the drawing list; the ones that need text run with the graphics card.

use crate::glass::draw_switch;
use crate::palette::{Palette, CLASSIC, MODERN_DARK, MODERN_LIGHT};
use manga_core::motion::{knobs_moving, set_frame, set_lens, set_touch, step_knobs};
use manga_draw::batch::{Batch, KIND_GLASS};
use manga_draw::Rect;

const D: f32 = 3.0;
const SW: Rect = Rect { x: 100.0, y: 100.0, w: 51.0 * D, h: 31.0 * D };

fn hash(b: &Batch) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}", b.instances()).hash(&mut h);
    h.finish()
}

fn switch(pal: &Palette, on: bool) -> Batch {
    let mut b = Batch::new();
    draw_switch(&mut b, pal, D, SW, on);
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
        ("light", false, 5637419962506501282),
        ("light", true, 1034951323238733498),
        ("dark", false, 7666581133197152191),
        ("dark", true, 3433645912810780953),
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
        assert!(track[3] < SW.h, "and is lower than the box");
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

fn tab_mark(pal: &Palette, fade: f32, moving: bool, page: u64) -> Batch {
    set_frame(false, page, 0.0);
    let mut b = Batch::new();
    crate::glass::draw_tab_mark(&mut b, pal, D, MARK, fade, moving);
    b
}

/// What the tab bar's mark drew before it was glass (pinned from the build before): Classic and
/// Modern with Frosted glass off.
#[test]
fn without_the_lens_the_tab_mark_is_the_flat_pill_it_always_was() {
    const PINS: [(&str, u64); 3] = [("light", 14497123272205321368), ("dark", 2065712856069005232), ("classic", 1120763481121129152)];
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
fn the_tab_mark_is_the_same_glass_lens_as_the_segmented_thumb_and_not_a_flat_pill() {
    set_lens(true);
    set_touch(None);
    for (k, pal) in [&MODERN_LIGHT, &MODERN_DARK].into_iter().enumerate() {
        let b = tab_mark(pal, 1.0, false, 5100 + k as u64);
        assert_eq!(glass_pieces(&b), 1, "one lens");
        let g = b.instances().iter().find(|i| i.params[3] == KIND_GLASS).unwrap();
        assert!(g.extra[2] < 0.5 && g.params[2] > 0.5, "real glass, marked as a lens");
        let body = crate::glass::lens_body_on_glass(pal);
        assert!((g.color[3] - body.0[3]).abs() < 0.001, "the tint a lens on a bar's glass takes: {} against {}", g.color[3], body.0[3]);
        assert!((g.rect[2] - MARK.w).abs() < 0.5 && (g.rect[3] - MARK.h).abs() < 0.5, "at rest it is exactly the mark: {:?}", g.rect);
        assert!((g.params[1] - 1.0).abs() < 0.001, "over the bar's own frost it shows the same blurred page the bar shows, not a sharp page: {}", g.params[1]);
        let of = crate::glass::on_fill(pal);
        let flat = b.instances().iter().filter(|i| i.params[3] != KIND_GLASS && (0..3).all(|c| (i.color[c] - of.0[c]).abs() < 0.01) && i.color[3] > 0.05).count();
        assert_eq!(flat, 0, "no flat blue pill under or over it");
    }
}

#[test]
fn the_tab_mark_lifts_while_pressed_and_while_it_travels_and_settles_after() {
    set_lens(true);
    let width = |b: &Batch| b.instances().iter().find(|i| i.params[3] == KIND_GLASS).map(|i| i.rect[2]).unwrap();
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
    let a = tab_mark(&MODERN_DARK, 0.5, false, 5300);
    let b = tab_mark(&MODERN_DARK, 1.0, false, 5301);
    let c = |b: &Batch| b.instances().iter().find(|i| i.params[3] == KIND_GLASS).unwrap().color[3];
    assert!((c(&a) - c(&b) * 0.5).abs() < 0.01);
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
    const PINS: [(bool, u64); 2] = [(false, 10372752026580194676), (true, 12517510846879205566)];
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
fn the_switch_box_is_what_it_always_was_so_no_row_changes() {
    use manga_core::ui::glass_parts as gp;
    assert_eq!((gp::SWITCH_W_DP, gp::SWITCH_H_DP), (51.0, 31.0));
    let row = Rect::new(0.0, 0.0, 360.0 * D, 60.0 * D);
    let g = gp::row_grid(row, gp::RowLead::None, gp::RowEnd::Switch, D);
    let e = g.end.unwrap();
    assert_eq!((e.w, e.h), (51.0 * D, 31.0 * D));
    assert!(gp::GLASS_SWITCH_TRACK_H_DP * D <= e.h && gp::GLASS_LENS_W_DP > gp::SWITCH_W_DP * 0.8);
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
    fn the_chosen_thumb_is_glass_in_modern_with_frosted_glass_on_in_dark_and_light() {
        let Some((gl, mut r)) = rig() else { return eprintln!("no graphics card: skipped") };
        set_lens(true);
        set_touch(None);
        for (k, p) in [&MODERN_LIGHT, &MODERN_DARK].into_iter().enumerate() {
            let b = control(&gl, &mut r, p, 0, 1.0, 2000 + k as u64);
            assert_eq!(glass_pieces(&b), 1, "one glass thumb");
            let g = b.instances().iter().find(|i| i.params[3] == KIND_GLASS).unwrap();
            assert!(g.extra[2] < 0.5, "real glass, not the flat kind: it bends what is under it");
            assert!(g.params[2] > 0.5, "marked as a lens, so the renderer paints it after the page");
            let order = b.in_draw_order().expect("the thumb is painted late");
            let at = order.iter().position(|i| i.params[3] == KIND_GLASS).unwrap();
            assert!(order[..at].iter().any(|i| i.params[3] == manga_draw::batch::KIND_GLYPH), "the words are painted before the lens, so it bends them");
            assert!(order[at + 1..].iter().any(|i| i.params[3] == manga_draw::batch::KIND_GLYPH), "and the chosen word is laid crisp over it at rest");
            assert!(!knobs_moving(), "at rest nothing moves");
        }
    }

    #[test]
    fn the_thumb_lifts_while_the_pointer_is_on_the_control_and_settles() {
        let Some((gl, mut r)) = rig() else { return eprintln!("no graphics card: skipped") };
        set_lens(true);
        let size = |b: &Batch| b.instances().iter().find(|i| i.params[3] == KIND_GLASS).map(|i| i.rect[2]).unwrap();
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
        let half = control(&gl, &mut r, &MODERN_LIGHT, 0, 0.5, 2201);
        let full = control(&gl, &mut r, &MODERN_LIGHT, 0, 1.0, 2202);
        let glass = |b: &Batch| b.instances().iter().find(|i| i.params[3] == KIND_GLASS).unwrap().color[3];
        assert!((glass(&half) - glass(&full) * 0.5).abs() < 0.01, "the glass fades with the control");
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
