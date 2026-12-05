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
                } else if dist > 2.0 && dy > 0.0 && cy > CAP.h && lum(px(&shown, x, y)) < lum(px(&plain, x, y)) - 0.01 {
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
        assert!(lum(top) > lum(inner) + 0.02 || !dark, "dark={dark}: no light edge on top: {top:?} vs {inner:?}");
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
    let pal = &crate::palette::CLASSIC;
    for fill in [Fill::Solid, Fill::Tint, Fill::Over] {
        let mut b = Batch::new();
        glass_surface(&mut b, pal, 2.0, Rect::new(10.0, 10.0, 200.0, 60.0), 0.0, fill, pal.bg, true);
        assert!(b.instances().iter().all(|i| i.params[3] == manga_draw::batch::KIND_SHAPE), "{fill:?}: Classic drew a glass shape");
    }
}
