//! The chosen tab's word and icon stay readable over whatever page is under the bar: the mark's
//! glass is measured where it is drawn, over a white and a mid-grey page, in both themes.
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu tab_mark_contrast`.

use crate::glass::{draw_bar, draw_tab_mark, glass_ink, Fill};
use crate::palette::{Palette, MODERN_DARK, MODERN_LIGHT};
use manga_core::ui::glass_parts as gp;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::gpu::Gl;
use manga_platform::render::{Renderer, RendererConfig};

const W: u32 = 480;
const H: u32 = 240;
const D: f32 = 2.0;

fn lin(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn lum(c: [f32; 3]) -> f32 {
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The contrast of the chosen ink against each pixel drawn in the mark outside the icon's own
/// middle: (lowest, mean).
fn measure(gl: &Gl, r: &mut Renderer, pal: &Palette, page: u32) -> (f32, f32) {
    manga_core::motion::set_lens(true);
    manga_core::motion::set_touch(None);
    manga_core::motion::set_frame(false, 7700, 0.0);
    let bar = Rect::new(40.0, 80.0, 400.0, 64.0 * D);
    let mark = gp::bar_item(bar, 0, 5, D);
    let mut b = Batch::new();
    r.begin_frame();
    b.rect(Rect::new(0.0, 0.0, W as f32, H as f32), Rgba::hex(page), 0.0);
    draw_bar(&mut b, pal, D, bar, Fill::Frost, page);
    draw_tab_mark(&mut b, pal, D, mark, mark, 1.0, false);
    r.draw(gl, &b, (W as i32, H as i32));
    let img = gl.capture((W, H));
    let ink = glass_ink(pal, true).0;
    let ink = [ink[0], ink[1], ink[2]];
    let (mut lo, mut sum, mut n) = (f32::MAX, 0.0, 0.0);
    let cx = mark.x + mark.w * 0.5;
    for yy in (mark.y as u32 + 8..(mark.y + mark.h) as u32 - 8).step_by(3) {
        for xx in (mark.x as u32 + 10..(mark.x + mark.w) as u32 - 10).step_by(3) {
            // The icon and word sit in the middle: sample the glass round them.
            if (xx as f32 - cx).abs() < 22.0 {
                continue;
            }
            // Only well inside the capsule (not at its rim, where the bend and the light edge are).
            let (rad, cy) = (mark.h * 0.5, mark.y + mark.h * 0.5);
            let seg = (mark.w * 0.5 - rad).max(0.0);
            let dx = ((xx as f32 - cx).abs() - seg).max(0.0);
            if (dx * dx + (yy as f32 - cy).powi(2)).sqrt() > rad - 10.0 {
                continue;
            }
            let i = ((yy * W + xx) * 4) as usize;
            let px = [img[i] as f32 / 255.0, img[i + 1] as f32 / 255.0, img[i + 2] as f32 / 255.0];
            let c = contrast(ink, px);
            lo = lo.min(c);
            sum += c;
            n += 1.0;
        }
    }
    (lo, sum / n)
}

#[test]
fn the_chosen_word_keeps_its_contrast_over_a_white_and_a_grey_page_in_both_themes() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    for (name, pal) in [("dark", &MODERN_DARK), ("light", &MODERN_LIGHT)] {
        for (pname, page) in [("white", 0xFFFFFF), ("grey", 0x808080), ("black", 0x101010)] {
            let (lo, mean) = measure(&gl, &mut r, pal, page);
            eprintln!("{name}/{pname}: lowest {lo:.2} mean {mean:.2}");
            // Apple's blue on its neutral capsule is about 3 to 1 (the old pale blue gave 4.5).
            assert!(lo >= 2.8 && mean >= 2.8, "{name} theme over a {pname} page: lowest {lo:.2}, mean {mean:.2} (want 2.8)");
        }
    }
}
