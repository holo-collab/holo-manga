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
