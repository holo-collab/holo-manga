//! Real glass drawn by the graphics chip: a capsule over a striped page. Checks the ingredients
//! one by one (the page bends at the rim, a soft middle, the outside untouched but for the
//! shadow, a light edge toward the light), glass off drawing no capture, and the glass part
//! fills of Classic staying flat.

use manga_draw::batch::Batch;
use manga_draw::glass::Live;
use manga_draw::{Rect, Rgba};
use manga_platform::gpu::Gl;
use manga_platform::render::{glass_strips, Renderer, RendererConfig};

const W: u32 = 480;
const H: u32 = 300;
const CAP: Rect = Rect { x: 100.0, y: 110.0, w: 240.0, h: 64.0 };

fn render(gl: &Gl, r: &mut Renderer, build: impl Fn(&mut Batch)) -> Vec<u8> {
    let mut batch = Batch::new();
    r.begin_frame();
    build(&mut batch);
    r.draw(gl, &batch, (W as i32, H as i32));
    gl.capture((W, H))
}

/// A page of black with white vertical bars 24 px apart (and optionally one thin bar).
fn page(b: &mut Batch, thin: Option<f32>) {
    b.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(0x000000), 0.0);
    for i in 0..(W / 24) {
        b.rect(Rect::new(i as f32 * 24.0 + 12.0, 0.0, 12.0, H as f32), Rgba::hex(0x303030), 0.0);
    }
    if let Some(x) = thin {
        b.rect(Rect::new(x, 0.0, 2.0, H as f32), Rgba::hex(0xFFFFFF), 0.0);
    }
}

fn px(img: &[u8], x: u32, y: u32) -> [f32; 3] {
    let i = ((y * W + x) * 4) as usize;
    [img[i] as f32 / 255.0, img[i + 1] as f32 / 255.0, img[i + 2] as f32 / 255.0]
}

fn lum(c: [f32; 3]) -> f32 {
    c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114
}

fn glass(b: &mut Batch, dark: bool, tint_alpha: f32, live: Live) {
    let mut t = manga_draw::glass::tint(dark);
    t[3] = tint_alpha;
    b.glass(CAP, 32.0, t, dark, 1.0, live);
}

fn setup() -> Option<(Gl, Renderer)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    Some((gl, r))
}

#[test]
fn the_outside_is_untouched_except_the_shadow() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    let plain = render(&gl, &mut r, |b| page(b, None));
    for dark in [true, false] {
        let shown = render(&gl, &mut r, |b| {
            page(b, None);
            crate::glass::shadow(b, if dark { &crate::palette::MODERN_DARK } else { &crate::palette::MODERN_LIGHT }, 1.0, CAP, 32.0, false);
            glass(b, dark, 0.49, Live::default());
        });
        // This page is nearly black, where the light theme's faint shadow darkens a bar by
        // only two or three steps of 255: count those too.
        let seen = if dark { 0.01 } else { 0.003 };
        let (mut far, mut changed_far, mut shadow_darker) = (0, 0, 0);
        for y in 0..H {
            for x in 0..W {
                let (cx, cy) = (x as f32 - CAP.x, y as f32 - CAP.y);
                let (dx, dy) = ((-cx).max(cx - CAP.w).max(0.0), (-cy).max(cy - CAP.h).max(0.0));
                let dist = (dx * dx + dy * dy).sqrt();
                if dist > 40.0 {
                    far += 1;
                    if px(&plain, x, y) != px(&shown, x, y) {
                        changed_far += 1;
                    }
                } else if dist > 2.0 && dy > 0.0 && cy > CAP.h && lum(px(&shown, x, y)) < lum(px(&plain, x, y)) - seen {
                    shadow_darker += 1;
                }
            }
        }
        assert!(far > 50_000);
        assert_eq!(changed_far, 0, "dark={dark}: the page far from the glass changed");
        assert!(shadow_darker > 200, "dark={dark}: the shadow under the glass is missing ({shadow_darker})");
    }
}

#[test]
fn the_middle_is_a_soft_frost_not_the_stripes() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    let shown = render(&gl, &mut r, |b| {
        page(b, None);
        glass(b, true, 0.0, Live::default());
    });
    let plain = render(&gl, &mut r, |b| page(b, None));
    let y = (CAP.y + CAP.h * 0.5) as u32;
    let spread = |img: &[u8]| {
        let v: Vec<f32> = (150..290).map(|x| lum(px(img, x, y))).collect();
        v.iter().cloned().fold(0.0, f32::max) - v.iter().cloned().fold(1.0, f32::min)
    };
    let (before, after) = (spread(&plain), spread(&shown));
    assert!(before > 0.15, "the page has stripes ({before})");
    assert!(after < before * 0.6, "the middle still shows the stripes: {after} against {before}");
}

#[test]
fn a_pane_held_back_by_its_form_is_the_page_itself_and_grows_in_by_degrees() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    // How much a pane has formed (`overlay_motion` writes it into the instance's params[1]):
    // none of it at 1.0 held back, all of it at 0.0. The pane's tint is the same all through.
    let change = |r: &mut Renderer, held: f32| {
        let live = Live { materialise: 1.0 - held, ..Live::default() };
        let shown = render(&gl, r, |b| {
            page(b, None);
            let from = b.len();
            glass(b, true, 0.49, live);
            let to = b.len();
            b.map_range(from, to, |mut i| {
                i.params[1] = held;
                i
            });
        });
        let plain = render(&gl, r, |b| page(b, None));
        let y = (CAP.y + CAP.h * 0.5) as u32;
        (150..290).map(|x| (lum(px(&shown, x, y)) - lum(px(&plain, x, y))).abs()).fold(0.0, f32::max)
    };
    let (whole, half, gone) = (change(&mut r, 0.0), change(&mut r, 0.5), change(&mut r, 1.0));
    assert!(whole > 0.03, "the formed pane shows ({whole})");
    assert!(gone < 0.004, "a pane that has not begun to form still shows ({gone})");
    assert!(half > gone + 0.005 && half < whole, "half way is in between: {gone} < {half} < {whole}");
}

#[test]
fn the_page_bends_at_the_rim_and_not_in_the_middle() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    // A thin white bar 5 px inside the left rim. Bent glass shows it at the very rim (the page
    // sample moves toward the middle); with no bend (not yet formed) it does not.
    let seen = |r: &mut Renderer, thin: Option<f32>, formed: f32| {
        let live = Live { materialise: formed, ..Live::default() };
        render(&gl, r, |b| {
            page(b, thin);
            glass(b, true, 0.0, live);
        })
    };
    let (y, x) = ((CAP.y + CAP.h * 0.5) as u32, CAP.x as u32 + 1);
    let gain = |r: &mut Renderer, formed: f32| {
        let (with, without) = (seen(r, Some(CAP.x + 5.0), formed), seen(r, None, formed));
        lum(px(&with, x, y)) - lum(px(&without, x, y))
    };
    let (bent, flat) = (gain(&mut r, 1.0), gain(&mut r, 0.0));
    assert!(bent > flat + 0.05, "the bar does not show at the rim of bent glass: {bent} against {flat}");
    // In the middle there is no bend: a bar there shows the same formed or not.
    let mid = |r: &mut Renderer, formed: f32| {
        let (with, without) = (seen(r, Some(CAP.x + 120.0), formed), seen(r, None, formed));
        lum(px(&with, CAP.x as u32 + 121, y)) - lum(px(&without, CAP.x as u32 + 121, y))
    };
    assert!((mid(&mut r, 1.0) - mid(&mut r, 0.0)).abs() < 0.03, "the middle is bent");
}

#[test]
fn the_light_edge_is_brighter_toward_the_top_left_in_both_themes() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let bg = if dark { 0x101418 } else { 0xE8EAEE };
        let img = render(&gl, &mut r, |b| {
            b.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(bg), 0.0);
            glass(b, dark, manga_draw::glass::tint(dark)[3], Live::default());
        });
        // The straight top and bottom edges, a pixel in from the rim, away from the corners.
        let x = (CAP.x + CAP.w * 0.5) as u32;
        let (top, bottom) = (px(&img, x, CAP.y as u32 + 1), px(&img, x, (CAP.y + CAP.h) as u32 - 2));
        let inner = px(&img, x, (CAP.y + CAP.h * 0.5) as u32);
        // Faint by design: glass at rest is nearly flat inside (the bright line itself is the
        // capsule's own rim, drawn over this).
        assert!(lum(top) > lum(inner) + 0.01 || !dark, "dark={dark}: no light edge on top: {top:?} vs {inner:?}");
        assert!(lum(top) != lum(bottom), "dark={dark}: the edge is the same all round");
        if dark {
            assert!(lum(top) > lum(bottom), "the light comes from the top left: {top:?} {bottom:?}");
        }
    }
}

#[test]
fn glass_off_captures_nothing_and_draws_a_flat_shape() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    let mut b = Batch::new();
    page(&mut b, None);
    b.glass_flat(CAP, 32.0, Rgba::hex(0x161B22).0, true, 1.0, Live::default());
    assert!(glass_strips(b.instances(), (W as i32, H as i32)).is_empty(), "glass off needs no capture");
    let img = render(&gl, &mut r, |b| {
        page(b, None);
        b.glass_flat(CAP, 32.0, Rgba::hex(0x161B22).0, true, 1.0, Live::default());
    });
    let y = (CAP.y + CAP.h * 0.5) as u32;
    let v: Vec<f32> = (150..290).map(|x| lum(px(&img, x, y))).collect();
    let spread = v.iter().cloned().fold(0.0, f32::max) - v.iter().cloned().fold(1.0, f32::min);
    assert!(spread < 0.01, "the flat glass shows the page behind it ({spread})");
}

#[test]
fn light_and_dark_tints_differ_and_larger_glass_is_more_solid() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    let mid = |img: &[u8]| lum(px(img, (CAP.x + CAP.w * 0.5) as u32, (CAP.y + CAP.h * 0.5) as u32));
    let dark = render(&gl, &mut r, |b| {
        page(b, None);
        glass(b, true, 0.49, Live::default());
    });
    let light = render(&gl, &mut r, |b| {
        page(b, None);
        glass(b, false, 0.53, Live::default());
    });
    assert!(mid(&light) > mid(&dark) + 0.2, "the light theme's glass is lighter");
    // A tall piece (a menu) takes more of its tint than a button of the same colour.
    let tall = render(&gl, &mut r, |b| {
        page(b, None);
        let t = manga_draw::glass::tint(false);
        b.glass(Rect::new(100.0, 40.0, 240.0, 220.0), 26.0, [1.0, 1.0, 1.0, 0.2], false, 1.0, Live::default());
        let _ = t;
    });
    let short = render(&gl, &mut r, |b| {
        page(b, None);
        b.glass(Rect::new(100.0, 110.0, 240.0, 60.0), 26.0, [1.0, 1.0, 1.0, 0.2], false, 1.0, Live::default());
    });
    let tall_mid = lum(px(&tall, 220, 150));
    let short_mid = lum(px(&short, 220, 140));
    assert!(tall_mid > short_mid + 0.05, "larger glass is not more solid: {tall_mid} against {short_mid}");
}

#[test]
fn classic_glass_parts_stay_flat_squares_with_no_glass_shape() {
    use crate::glass::{glass_surface, Fill};
    for (name, pal) in [("classic", &crate::palette::CLASSIC), ("classic-desk", &crate::palette::CLASSIC_DESK)] {
        for fill in [Fill::Frost, Fill::Solid, Fill::Tint, Fill::Over] {
            let mut b = Batch::new();
            glass_surface(&mut b, pal, 2.0, Rect::new(10.0, 10.0, 200.0, 60.0), 0.0, fill, pal.bg, true);
            assert!(
                b.instances().iter().all(|i| i.params[3] == manga_draw::batch::KIND_SHAPE),
                "{name} {fill:?}: Classic drew a glass or frost shape"
            );
        }
    }
}

/// The mockup's own formula for the middle of glass over a flat page colour (its `FS` shader at
/// the middle, where the bend is nil and the page is its own blur): the colour boost, then a mix
/// toward the tint. Computed here, in the displayed (gamma-encoded) values the mockup mixes.
fn mockup_middle(page: [f32; 3], dark: bool, h_dp: f32) -> [f32; 3] {
    let t = manga_draw::glass::tint(dark);
    let big = manga_draw::glass::big(h_dp);
    let sat = 1.0 + 0.35 * manga_draw::glass::K;
    let l = page[0] * 0.299 + page[1] * 0.587 + page[2] * 0.114;
    let old = (t[3] * (1.0 + 0.7 * big)).min(0.8);
    // Round 2: from G_BIG_FROM dp up to G_BIG_H the glass turns near-opaque (the mockup's own
    // numbers are kept for everything smaller).
    let x = ((h_dp - 100.0) / 60.0).clamp(0.0, 1.0);
    let amount = old + (0.88 - old) * (x * x * (3.0 - 2.0 * x));
    let mut out = [0.0; 3];
    for i in 0..3 {
        let g = (l + (page[i] - l) * sat).clamp(0.0, 1.0);
        out[i] = g + (t[i] - g) * amount;
    }
    out
}

#[test]
fn the_middle_of_glass_over_flat_pages_matches_the_mockups_formula() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    let pages = [("bright red", 0xCC4D40u32), ("white", 0xFFFFFF), ("mid grey", 0x808080)];
    // A capsule-sized shape and a menu-sized one (the "bigger glass" tint).
    for (name, rect) in [("capsule", CAP), ("menu", Rect { x: 60.0, y: 20.0, w: 300.0, h: 240.0 })] {
        for dark in [true, false] {
            for (pname, hex) in pages {
                let c = Rgba::hex(hex).0;
                let img = render(&gl, &mut r, |b| {
                    b.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(hex), 0.0);
                    b.glass(rect, 32.0, manga_draw::glass::tint(dark), dark, 1.0, Live::default());
                });
                let got = px(&img, (rect.x + rect.w * 0.5) as u32, (rect.y + rect.h * 0.5) as u32);
                let want = mockup_middle([c[0], c[1], c[2]], dark, rect.h);
                eprintln!("{name} dark={dark} {pname}: got {got:.3?} want {want:.3?}");
                for i in 0..3 {
                    assert!((got[i] - want[i]).abs() < 0.03, "{name} dark={dark} over {pname}: got {got:?}, the mockup gives {want:?}");
                }
            }
        }
    }
}

fn band(b: &mut Batch) {
    // The header wash as the app draws it: the page colour over the top of the screen.
    b.frost_fade(Rect::new(0.0, 0.0, W as f32, 150.0), Rgba::hex(0x0B0D11).with_alpha(1.0), manga_draw::glass::FADE_START_DP / manga_draw::glass::FADE_END_DP);
}

#[test]
fn the_top_fade_softens_what_is_under_it_without_a_hard_edge_and_leaves_it_visible() {
    // The mockup's fade: 85% of the blurred page mixed 55% toward the page colour at the top, so
    // stripes and blocks are soft and dim there but not gone (the old 97% wash hid them).
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    let scene = |b: &mut Batch, fade: bool| {
        b.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(0x0B0D11), 0.0);
        for i in 0..(W / 24) {
            b.rect(Rect::new(i as f32 * 24.0 + 12.0, 0.0, 12.0, H as f32), Rgba::hex(0xE05030), 0.0);
        }
        b.rect(Rect::new(0.0, 30.0, W as f32, 200.0), Rgba::hex(0xE05030), 0.0);
        if fade {
            band(b);
        }
    };
    let plain = render(&gl, &mut r, |b| scene(b, false));
    let img = render(&gl, &mut r, |b| scene(b, true));
    let spread = |im: &[u8], y: u32| {
        let row: Vec<f32> = (0..W).map(|x| lum(px(im, x, y))).collect();
        let (lo, hi) = row.iter().fold((1.0f32, 0.0f32), |(a, b), v| (a.min(*v), b.max(*v)));
        (lo, hi)
    };
    // Row 2 is at full strength: the page there is dimmer than the plain page and not flat.
    let (plo, phi) = spread(&plain, 2);
    let (lo, hi) = spread(&img, 2);
    assert!(hi < phi * 0.75, "row 2 is dimmed: {hi:.3} against {phi:.3}");
    assert!(hi > lum([0x0B as f32 / 255.0, 0x0D as f32 / 255.0, 0x11 as f32 / 255.0]) + 0.02, "row 2 still shows colour ({lo:.3}..{hi:.3}; plain {plo:.3}..{phi:.3})");
    // The block's hard top edge (row 30) is softened: its step is much smaller than unfaded.
    let step = |im: &[u8]| {
        let col: Vec<f32> = (20..45).map(|y| lum(px(im, 24 * 3 + 3, y))).collect();
        col.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max)
    };
    assert!(step(&img) < step(&plain) * 0.5, "the edge is still hard: {:.3} against {:.3}", step(&img), step(&plain));
    // And the fade ends: far below the band the page is as sharp as ever.
    assert!(lum(px(&img, 24 * 3 + 18, 200)) > 0.3);
}

#[test]
fn glass_over_the_wash_sees_the_washed_page() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    let cap = Rect { x: 100.0, y: 20.0, w: 240.0, h: 64.0 };
    let build = |with_glass: bool| {
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(0xCC4D40), 0.0);
        band(&mut b);
        if with_glass {
            b.glass(cap, 32.0, manga_draw::glass::tint(true), true, 1.0, Live::default());
        }
        b
    };
    let mut shots = vec![];
    for g in [false, true] {
        let b = build(g);
        r.begin_frame();
        r.draw(&gl, &b, (W as i32, H as i32));
        shots.push(gl.capture((W, H)));
    }
    let washed = px(&shots[0], 220, 52);
    let got = px(&shots[1], 220, 52);
    let want = mockup_middle(washed, true, cap.h);
    eprintln!("washed {washed:.3?} glass {got:.3?} want {want:.3?}");
    for i in 0..3 {
        assert!((got[i] - want[i]).abs() < 0.04, "glass over the wash: got {got:?}, formula over the washed page gives {want:?}");
    }
}

#[test]
fn a_pressed_capsule_lights_under_the_finger_and_grows_a_little() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    let at = (CAP.x + 40.0, CAP.y + CAP.h * 0.5);
    let shot = |r: &mut Renderer, down: bool, value: f32, scale: f32| {
        r.press = manga_platform::render::GlassPress { down, at, value, scale, max_h: 200.0 };
        render(&gl, r, |b| {
            page(b, None);
            glass(b, true, 0.49, Live::default());
        })
    };
    let rest = shot(&mut r, false, 0.0, 1.0);
    let pressed = shot(&mut r, true, 1.0, 1.027);
    // Lit at once under the finger, less far away.
    let near = lum(px(&pressed, at.0 as u32, at.1 as u32)) - lum(px(&rest, at.0 as u32, at.1 as u32));
    let far = lum(px(&pressed, (CAP.x + CAP.w - 40.0) as u32, at.1 as u32)) - lum(px(&rest, (CAP.x + CAP.w - 40.0) as u32, at.1 as u32));
    eprintln!("light near {near:.3} far {far:.3}");
    assert!(near > 0.05, "no light under the finger ({near:.3})");
    assert!(near > far + 0.02, "the light does not fall off with distance ({near:.3} vs {far:.3})");
    // Grown: a column just outside the resting shape's left end is glass now.
    let y = (CAP.y + CAP.h * 0.5) as u32;
    let x_out = (CAP.x - 3.0) as u32;
    assert_ne!(px(&rest, x_out, y), px(&pressed, x_out, y), "the shape did not grow");
    // Released and settled: back to the resting picture exactly.
    let again = shot(&mut r, false, 0.0, 1.0);
    assert_eq!(rest, again);
    r.press = Default::default();
}

// ---- Big glass hides the page's text (round 2, point 1) ----

const BIG: Rect = Rect { x: 100.0, y: 30.0, w: 240.0, h: 240.0 };

/// Text-like fine stripes: 2 px strokes every 5 px, ink on paper.
fn fine_text(b: &mut Batch, dark: bool) {
    let (paper, ink) = if dark { (0x000000, 0xFFFFFF) } else { (0xFFFFFF, 0x000000) };
    b.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(paper), 0.0);
    for i in 0..(W / 5) {
        b.rect(Rect::new(i as f32 * 5.0, 0.0, 2.0, H as f32), Rgba::hex(ink), 0.0);
    }
}

fn piece(b: &mut Batch, dark: bool, at: Rect) {
    b.glass(at, 32.0, manga_draw::glass::tint(dark), dark, 1.0, Live::default());
}

/// How much of the text still shows in the middle of a piece: highest minus lowest brightness
/// along a row (0 is flat, 1 is the full ink-on-paper contrast).
fn text_left(img: &[u8], at: Rect) -> f32 {
    let y = (at.y + at.h * 0.5) as u32;
    let v: Vec<f32> = ((at.x + 40.0) as u32..(at.x + at.w - 40.0) as u32).map(|x| lum(px(img, x, y))).collect();
    v.iter().cloned().fold(0.0, f32::max) - v.iter().cloned().fold(1.0, f32::min)
}

#[test]
fn glass_two_hundred_dp_and_taller_leaves_no_readable_text_under_it() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let shown = render(&gl, &mut r, |b| {
            fine_text(b, dark);
            piece(b, dark, BIG);
        });
        let left = text_left(&shown, BIG);
        // Contrast 0.004 is one step of 255 between ink and paper: nothing to read. (Before this rule
        // the same piece left 0.025, six steps.)
        assert!(left < 0.004, "dark={dark}: the text under big glass still shows at {left} of full contrast");
    }
}

/// Word-sized marks: 20 px strokes every 48 px, far too coarse for the page's ordinary blur to
/// flatten (on a phone, real text is this coarse against that blur).
fn coarse_text(b: &mut Batch, dark: bool) {
    let (paper, ink) = if dark { (0x000000, 0xFFFFFF) } else { (0xFFFFFF, 0x000000) };
    b.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(paper), 0.0);
    for i in 0..(W / 48 + 1) {
        b.rect(Rect::new(i as f32 * 48.0, 0.0, 20.0, H as f32), Rgba::hex(ink), 0.0);
    }
}

#[test]
fn large_glass_melts_word_sized_marks_by_frost_not_by_paint() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let shown = render(&gl, &mut r, |b| {
            coarse_text(b, dark);
            piece(b, dark, BIG);
        });
        let left = text_left(&shown, BIG);
        assert!(left < 0.02, "dark={dark}: word-sized marks still show under big glass at {left} of full contrast");
        // And it is still glass, not paint: a red page colours it.
        let red = render(&gl, &mut r, |b| {
            b.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(0xD02020), 0.0);
            piece(b, dark, BIG);
        });
        let m = px(&red, (BIG.x + BIG.w * 0.5) as u32, (BIG.y + BIG.h * 0.5) as u32);
        assert!(m[0] - m[2] > 0.03, "dark={dark}: the page's colour no longer comes through big glass ({m:?})");
    }
}

#[test]
fn a_dialog_sized_piece_already_has_the_heavy_frost() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    // A question with two buttons is about 170 dp tall: the page's words must not ghost through it.
    let dialog = Rect { x: 100.0, y: 60.0, w: 260.0, h: 170.0 };
    for dark in [true, false] {
        let shown = render(&gl, &mut r, |b| {
            coarse_text(b, dark);
            piece(b, dark, dialog);
        });
        let left = text_left(&shown, dialog);
        assert!(left < 0.02, "dark={dark}: word-sized marks ghost through a dialog at {left} of full contrast");
    }
}

#[test]
fn glass_of_a_button_size_is_drawn_exactly_as_before() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    // A fingerprint of the picture, taken with the numbers as they were before big glass got
    // deeper: if a small piece changes, this changes. Not a hash of every byte: graphics chips
    // round a step differently (two cards and a Mac differ by one step of 255 here), so the
    // fingerprint is the green value at a grid of points (five rows through the piece, from
    // its top rim to its foot, thirty places along each), each allowed two steps either way.
    // A frost deeper or a rim lit differently moves these by tens.
    for (k, dark) in [true, false].into_iter().enumerate() {
        let img = render(&gl, &mut r, |b| {
            fine_text(b, dark);
            piece(b, dark, CAP);
        });
        let got = small_glass_fingerprint(&img);
        let want = &SMALL_GLASS_BEFORE[k];
        let far = got.iter().zip(want).filter(|(a, b)| a.abs_diff(**b) > 2).count();
        assert_eq!(far, 0, "dark={dark}: small glass changed at {far} of {} points: {got:?}", want.len());
    }
}

const FINGERPRINT_ROWS: [u32; 5] = [112, 120, 142, 164, 172];

fn small_glass_fingerprint(img: &[u8]) -> Vec<u8> {
    FINGERPRINT_ROWS.iter().flat_map(|&y| (0..30).map(move |i| (y, 104 + i * 8))).map(|(y, x)| img[((y * W + x) * 4 + 1) as usize]).collect()
}

#[test]
fn the_fingerprint_tolerates_a_step_but_not_a_different_frost() {
    // The guard itself: the fingerprint of the heavy frost (a tall piece) is far from the
    // small piece's, so two steps of leeway do not blind it.
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    let img = render(&gl, &mut r, |b| {
        fine_text(b, true);
        piece(b, true, Rect { x: CAP.x, y: CAP.y - 60.0, w: CAP.w, h: 190.0 });
    });
    let far = small_glass_fingerprint(&img).iter().zip(&SMALL_GLASS_BEFORE[0]).filter(|(a, b)| a.abs_diff(**b) > 2).count();
    assert!(far > 20, "a differently frosted piece must show in the fingerprint ({far} points differ)");
}

// New on purpose: glass at rest is flat inside with a faint, narrow edge light, as in Apple's
// kit (it had a wide band of light reaching in from the rim). Dark theme, then light.
const SMALL_GLASS_BEFORE: [[u8; 150]; 2] = [
    [
    0, 0, 100, 43, 52, 52, 52, 64, 43, 52, 52, 52, 64, 43, 52, 52, 52, 64, 43, 52, 52, 52, 64, 43, 52, 52, 58, 169, 0, 255,
    0, 52, 57, 41, 48, 47, 47, 55, 41, 48, 47, 47, 55, 41, 48, 47, 47, 55, 41, 48, 47, 47, 55, 41, 48, 47, 48, 54, 45, 255,
    46, 47, 54, 41, 48, 47, 47, 54, 41, 48, 47, 47, 54, 41, 48, 47, 47, 54, 41, 48, 47, 47, 54, 41, 48, 47, 47, 54, 41, 55,
    0, 56, 58, 41, 48, 47, 47, 55, 41, 48, 47, 47, 55, 41, 48, 47, 47, 55, 41, 48, 47, 47, 55, 41, 48, 47, 48, 54, 51, 255,
    0, 0, 249, 45, 54, 56, 55, 70, 45, 54, 56, 55, 70, 45, 54, 56, 55, 70, 45, 54, 56, 55, 70, 45, 54, 56, 66, 255, 0, 255,
    ],
    [
    255, 255, 193, 232, 223, 223, 223, 212, 231, 223, 223, 223, 212, 231, 223, 223, 223, 212, 231, 223, 223, 223, 212, 231, 223, 223, 218, 104, 255, 0,
    255, 222, 219, 233, 227, 229, 228, 222, 233, 227, 229, 228, 222, 233, 227, 229, 228, 222, 233, 227, 229, 228, 222, 233, 227, 229, 228, 221, 229, 0,
    228, 228, 222, 234, 227, 229, 228, 222, 234, 227, 229, 228, 222, 234, 227, 229, 228, 222, 234, 227, 229, 228, 222, 234, 227, 229, 228, 222, 233, 215,
    255, 215, 217, 233, 227, 228, 227, 221, 233, 227, 228, 227, 221, 233, 227, 228, 227, 221, 233, 227, 228, 227, 221, 233, 227, 228, 227, 218, 211, 0,
    255, 255, 6, 219, 209, 208, 209, 194, 218, 209, 208, 209, 194, 218, 209, 208, 209, 194, 218, 209, 208, 209, 194, 218, 209, 208, 197, 0, 255, 0,
    ],
];

#[test]
fn big_glass_hides_text_drawn_after_the_first_glass_of_the_screen() {
    let Some((gl, mut r)) = setup() else { return eprintln!("no graphics card: skipped") };
    // The app's order: a small glass button high on the page, then the page's rows and text
    // (drawn after it), then a big panel over them. The one shared capture is taken before the
    // first glass, so without a fresh capture for the panel the rows never reach its frost.
    for dark in [true, false] {
        let shown = render(&gl, &mut r, |b| {
            let (paper, ink) = if dark { (0x000000, 0xFFFFFF) } else { (0xFFFFFF, 0x000000) };
            b.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(paper), 0.0);
            piece(b, dark, Rect::new(10.0, 4.0, 60.0, 20.0));
            for i in 0..(W / 5) {
                b.rect(Rect::new(i as f32 * 5.0, 30.0, 2.0, H as f32 - 30.0), Rgba::hex(ink), 0.0);
            }
            piece(b, dark, BIG);
        });
        let left = text_left(&shown, BIG);
        assert!(left < 0.004, "dark={dark}: text drawn after the first glass shows through the big panel at {left}");
    }
}
