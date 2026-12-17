//! The moving parts of Modern's controls as they are drawn: a switch's knob and a segmented
//! control's thumb slide between their places (and jump with reduced motion). These read the
//! drawing list, so they need no graphics card.

#[cfg(feature = "wgpu")]
use crate::glass::draw_segmented;
use crate::glass::draw_switch;
use crate::palette::MODERN_LIGHT;
#[cfg(feature = "wgpu")]
use manga_core::ui::glass_parts as gp;
use manga_core::motion::{knobs_moving, set_frame, step_knobs};
use manga_draw::batch::Batch;
use manga_draw::Rect;

const D: f32 = 3.0;

fn knob_x(batch: &Batch) -> f32 {
    // The knob is the last circle drawn: a white round shape as wide as it is high.
    let i = batch.instances().last().unwrap();
    i.rect[0] + i.rect[2] * 0.5
}

fn switch_at(on: bool) -> f32 {
    let mut b = Batch::new();
    draw_switch(&mut b, &MODERN_LIGHT, D, Rect::new(100.0, 100.0, 64.0 * D, 28.0 * D), on);
    knob_x(&b)
}

#[test]
fn a_switch_knob_slides_from_one_end_to_the_other_with_a_spring() {
    set_frame(false, 101, 0.0);
    let off = switch_at(false);
    assert!(!knobs_moving(), "first sight: at rest");
    let on_target = {
        // The same switch, now on: it heads there; read where it is as time passes.
        let mut seen = Vec::new();
        for _ in 0..60 {
            seen.push(switch_at(true));
            step_knobs(1.0 / 60.0, false);
        }
        seen
    };
    assert!((on_target[0] - off).abs() < 0.01, "it starts where it was");
    let end = *on_target.last().unwrap();
    assert!(end > off + 20.0 * D * 0.9, "it ends at the other end: {off} -> {end}");
    let mid = on_target[4];
    assert!(mid > off + 1.0 && mid < end - 1.0, "partway after five steps: {mid}");
    assert!(on_target.windows(2).all(|w| w[1] >= w[0] - 1e-3), "moves one way (little bounce at Subtle)");
    assert!(!knobs_moving(), "settled: nothing asks for frames");
}

#[test]
fn with_reduced_motion_the_knob_jumps() {
    set_frame(true, 102, 0.0);
    let off = switch_at(false);
    let on = switch_at(true);
    assert!(on > off + 20.0 * D * 0.9);
    assert!(!knobs_moving());
}

#[cfg(feature = "wgpu")]
#[test]
fn the_segmented_thumb_is_one_piece_that_slides_to_the_chosen_part() {
    set_frame(false, 103, 0.0);
    let seg = gp::segmented(50.0, 50.0, 300.0, 3, D);
    let labels = ["Dark", "Light", "System"];
    let pal = &MODERN_LIGHT;
    let Some(gl) = manga_platform::Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = manga_platform::render::Renderer::new(&gl, manga_platform::render::RendererConfig::LAUNCHER);
    r.load_fonts();
    let thumb_x = |active: usize, r: &mut manga_platform::render::Renderer| {
        let mut b = Batch::new();
        draw_segmented(&gl, r, &mut b, pal, D, &seg, &labels, active);
        // The thumb: the filled instance as wide as a part.
        b.instances().iter().find(|i| (i.rect[2] - seg.thumbs[0].w).abs() < 0.01 && i.params[1] == 0.0 && i.params[3] == manga_draw::batch::KIND_SHAPE && i.color[3] > 0.5).map(|i| i.rect[0]).unwrap()
    };
    let at0 = thumb_x(0, &mut r);
    assert!((at0 - seg.thumbs[0].x).abs() < 0.01);
    let first = thumb_x(2, &mut r);
    assert!((first - at0).abs() < 0.01, "it has not moved yet");
    for _ in 0..4 {
        step_knobs(1.0 / 60.0, false);
    }
    let mid = thumb_x(2, &mut r);
    assert!(mid > at0 + 5.0 && mid < seg.thumbs[2].x - 5.0, "partway: {mid}");
    for _ in 0..120 {
        step_knobs(1.0 / 60.0, false);
    }
    assert!((thumb_x(2, &mut r) - seg.thumbs[2].x).abs() < 0.01, "it arrives under the chosen part");
}
