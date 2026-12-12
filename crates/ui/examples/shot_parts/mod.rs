//! `shot parts <outdir>`: a sheet per part and look, every instance of the part cropped at full
//! size out of the real page renders, with its key distances; and `parts-numbers.md`.
//! Nothing here draws or lays out anything for the app: it reads what the pages drew.
use super::*;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;

pub mod desk;
mod detect;
mod extra;
mod sheet;

pub use extra::extra_setup;
use detect::*;

/// One rendered state.
pub struct Frame {
    pub state: String,
    pub size: String,
    pub look: Look,
    pub dark: bool,
    pub d: f32,
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
    pub found: Vec<Found>,
}

pub fn dump(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, o: &Opt) {
    if let Ok(band) = std::env::var("DUMP_BAND") {
        let (_db, mut st) = setup(o);
        let (_w, _h, _px, inst) = render(gl, r, pages, &mut st, o);
        let d = st.density;
        let v: Vec<f32> = band.split(',').filter_map(|x| x.parse().ok()).collect();
        for i in &inst {
            let (y, h) = (i.rect[1] / d, i.rect[3] / d);
            if y + h >= v[0] && y <= v[1] && i.params[3] != 2.0 {
                println!("k{} x{:.1} y{:.1} w{:.1} h{:.1} rad{:.1} bw{:.1} a{:.2}", i.params[3], i.rect[0] / d, y, i.rect[2] / d, h, i.params[0] / d, i.params[1] / d, i.color[3]);
            }
        }
        return;
    }
    let f = capture(gl, r, pages, o, &o.page);
    for x in &f.found {
        println!("{} | {} | {:?} | {:?}", x.part, x.variant, x.rect.map(|v| v.round()), x.nums);
    }
}

fn rect_of(r: manga_draw::Rect) -> [f32; 4] { [r.x, r.y, r.w, r.h] }

/// Renders one state and finds its parts.
fn capture(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, o: &Opt, state: &str) -> Frame {
    let (_db, mut st) = setup(o);
    let (w, h, px, inst) = render(gl, r, pages, &mut st, o);
    let d = st.density;
    let dp = |a: [f32; 4]| [a[0] / d, a[1] / d, a[2] / d, a[3] / d];
    let g = Geo {
        d, win_w: w as f32 / d, win_h: h as f32 / d,
        header_bottom: st.header_bottom() / d,
        nav: dp(rect_of(st.nav_bar_rect())), side: dp(rect_of(st.sidebar_rect())),
        modal: st.modal_shape().map(|(_, m)| dp(rect_of(m))),
        desktop: st.desktop, classic: o.look == Look::Classic, floating_bar: st.floating_bar(),
    };
    let sh = shapes(&inst, d);
    let mut found: Vec<Found> = Vec::new();
    let cs = cards(&sh, &g);
    for c in &cs {
        let rs = list_rows(&sh, &g, c);
        found.push(card_found(c, &g, rows(&sh, c).len().max(1)));
        found.extend(rs);
        found.extend(dividers(&sh, c));
    }
    found.extend(labels(&sh, &cs));
    found.extend(buttons(&sh, &g));
    found.extend(header(&sh, &g));
    found.extend(segmented(&sh, &g));
    found.extend(switches(&sh));
    found.extend(ticks(&sh));
    found.extend(covers(&sh, &inst, d));
    found.extend(row_thumbs(&sh, &cs, &inst, d));
    found.extend(modal(&g, state, st.modal_shape().map(|(k, _)| format!("{k:?}"))));
    found.extend(bars(&g));
    found.extend(progress(&sh));
    found.extend(fields(&sh, &g));
    found.extend(chips(&sh, &g));
    found.extend(fades(&g));
    // A part half under the header, the floating bar or the window's edge is not seen whole: its numbers would mislead.
    const WHOLE: [&str; 11] = ["card", "row", "divider", "section label", "cover card", "list cover", "button", "switch", "tick", "chip", "text field"];
    let hidden = |r: [f32; 4]| {
        let (t, b) = (r[1] + 8.0, r[1] + r[3] - 8.0);
        let header = t < g.header_bottom && b > g.header_bottom && r[1] > 0.0;
        let bar = !g.desktop && g.nav[3] > 0.0 && g.nav[1] > g.win_h * 0.5 && t < g.nav[1] + g.nav[3] && b > g.nav[1];
        header || bar || b + 8.0 > g.win_h
    };
    found.retain(|f| !WHOLE.contains(&f.part) || !hidden(f.rect));
    // Crops stay on the picture.
    for f in &mut found {
        f.rect = [f.rect[0].max(0.0), f.rect[1].max(0.0), f.rect[2].min(g.win_w), f.rect[3].min(g.win_h)];
    }
    Frame { state: state.to_string(), size: o.size.clone(), look: o.look, dark: o.dark, d, w, h, px, found }
}

/// The states the sweep draws: every page of the picture tool plus the extra samples.
pub fn states() -> Vec<(String, String, bool, f32)> {
    let mut v: Vec<(String, String, bool, f32)> = PAGES.iter().map(|s| (s.to_string(), s.to_string(), false, 0.0)).collect();
    v.extend(extra::EXTRA.iter().map(|s| (s.0.to_string(), s.1.to_string(), s.2, s.3)));
    v.extend(extra::modal_states());
    v
}

fn look_name(look: Look, dark: bool) -> &'static str {
    match (look, dark) { (Look::Classic, _) => "classic-dark", (_, true) => "modern-dark", _ => "modern-light" }
}

pub fn run(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, outdir: &str) {
    std::fs::create_dir_all(outdir).unwrap();
    let only = std::env::var("PARTS_ONLY").ok();
    let sizes: Vec<&str> = std::env::var("PARTS_SIZES").map(|v| Box::leak(v.into_boxed_str()).split(',').collect()).unwrap_or(vec!["phone", "iphone", "desktop"]);
    let mut frames: Vec<Frame> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    for (look, dark) in [(Look::Modern, true), (Look::Modern, false), (Look::Classic, true)] {
        for size in &sizes {
            for (state, page, anime, scroll) in states() {
                if only.as_ref().is_some_and(|o| !state.contains(o.as_str())) { continue; }
                let o = Opt { page: page.to_string(), size: size.to_string(), look, dark, anime, scroll, ..Opt::default() };
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| capture(gl, r, pages, &o, &state)));
                match res {
                    Ok(f) => frames.push(f),
                    Err(e) => {
                        let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                        failed.push(format!("{state} | {size} | {} | {why}", look_name(look, dark)));
                    }
                }
            }
        }
    }
    // Pictures of the whole states are kept for a look-over of what the detectors saw.
    if std::env::var("PARTS_KEEP").is_ok() {
        let mut legend: Vec<&'static str> = Vec::new();
        for f in &frames {
            let mut px = f.px.clone();
            for x in &f.found {
                let k = match legend.iter().position(|p| *p == x.part) { Some(k) => k, None => { legend.push(x.part); legend.len() - 1 } };
                let col = [[255u8, 60, 60], [60, 255, 60], [80, 140, 255], [255, 255, 0], [255, 0, 255], [0, 255, 255], [255, 150, 0], [180, 100, 255]][k % 8];
                let (x0, y0) = ((x.rect[0] * f.d) as i64, (x.rect[1] * f.d) as i64);
                let (x1, y1) = (((x.rect[0] + x.rect[2]) * f.d) as i64, ((x.rect[1] + x.rect[3]) * f.d) as i64);
                for xx in x0..x1 { for yy in [y0, y1 - 1] { if xx >= 0 && yy >= 0 && (xx as u32) < f.w && (yy as u32) < f.h { let i = ((yy as u32 * f.w + xx as u32) * 4) as usize; px[i..i + 3].copy_from_slice(&col); } } }
                for yy in y0..y1 { for xx in [x0, x1 - 1] { if xx >= 0 && yy >= 0 && (xx as u32) < f.w && (yy as u32) < f.h { let i = ((yy as u32 * f.w + xx as u32) * 4) as usize; px[i..i + 3].copy_from_slice(&col); } } }
            }
            save_png(&format!("{outdir}/states/{}-{}-{}.png", f.state, f.size, look_name(f.look, f.dark)), f.w, f.h, &px);
        }
        let l: Vec<String> = legend.iter().enumerate().map(|(k, p)| format!("{p}: colour {}", k % 8)).collect();
        std::fs::write(format!("{outdir}/states/legend.txt"), l.join("\n")).unwrap();
    }
    sheet::build(gl, r, &frames, outdir, &failed);
}

#[allow(dead_code)]
fn _unused(_: Rect, _: Rgba, _: Weight) {}
