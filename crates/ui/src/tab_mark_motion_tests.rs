//! The chosen mark of the tab bar (and of the side rail) through a tab change, frame by frame,
//! on a real (headless) graphics card: it must be ONE shape from rest through its trip and back
//! to rest, with nothing that jumps in a single frame.
//! `TABMARK_SHOTS=/abs/prefix` saves the bar of every frame as raw RGBA; `TABMARK_TABLE=1` prints
//! the numbers. `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu tab_mark_motion`.

use manga_core::db::MangaDb;
use manga_core::model::{Look, MediaKind, ThemeMode};
use manga_core::ui::{AppState, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const PHONE: (f32, f32, f32) = (1080.0, 2340.0, 2.8125);
/// The opened Fold: the side rail (also a computer window's).
const FOLD: (f32, f32, f32) = (1080.0, 1296.0, 1.5625);

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Bar {
    Tab,
    Rail,
}

impl Bar {
    fn screen(self) -> (f32, f32, f32) {
        if self == Bar::Tab { PHONE } else { FOLD }
    }
}

fn state(bar: Bar, dark: bool, frosted: bool, reduced: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let (w, h, d) = bar.screen();
    let mut st = AppState::new(d);
    st.width = w;
    st.height = h;
    st.top_ins = 24.0 * d;
    st.bot_ins = 16.0 * d;
    st.clock_ms = 1_796_328_000_000;
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = frosted;
    st.settings.reduce_motion = reduced;
    st.settings.reduce_chosen = reduced;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    st.set_window_width(w);
    st.fit_frame();
    (db, st)
}

pub(crate) struct Frame {
    /// The whole screen as the app drew it (icons and words included).
    pub img: Vec<u8>,
    pub bar: Rect,
    pub mark: Rect,
    /// What the mark alone looks like: the bar with the mark minus the bar without it.
    pub probe: Probe,
    /// How many shapes the mark is drawn with (an outlined capsule is one).
    pub shapes: usize,
    /// The bar and its mark alone, over the plain page (no icons, no words).
    pub alone: Vec<u8>,
    /// The mark is still travelling between tabs this frame.
    pub travelling: bool,
}

/// What one frame's mark measures along its middle row (pixels, brightness 0..255).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Probe {
    pub from: f32,
    pub to: f32,
    pub size: f32,
    /// Brightness at the mark's middle.
    pub body: f32,
    /// The brightest the row gets within a quarter of the mark's short side of its left edge, over the body.
    pub rim: f32,
}

fn lum(img: &[u8], w: u32, x: u32, y: u32) -> f32 {
    let i = ((y * w + x) * 4) as usize;
    (img[i] as f32 + img[i + 1] as f32 + img[i + 2] as f32) / 3.0
}

fn probe(with: &[u8], without: &[u8], w: u32, mark: Rect) -> Probe {
    let (cx, cy) = ((mark.x + mark.w * 0.5) as u32, (mark.y + mark.h * 0.5) as u32);
    let (lo, hi) = ((mark.x - mark.w * 0.4).max(0.0) as u32, (mark.x + mark.w * 1.4) as u32);
    let (mut from, mut to) = (f32::NAN, f32::NAN);
    for x in lo..=hi {
        if (lum(with, w, x, cy) - lum(without, w, x, cy)).abs() > 4.0 {
            if from.is_nan() {
                from = x as f32;
            }
            to = x as f32 + 1.0;
        }
    }
    let mut body = 0.0;
    for dy in 0..9 {
        for dx in 0..9 {
            body += lum(with, w, cx - 4 + dx, cy - 4 + dy);
        }
    }
    body /= 81.0;
    let mut rim: f32 = 0.0;
    if !from.is_nan() {
        for x in from as u32..(from + mark.h.min(mark.w) * 0.25) as u32 {
            rim = rim.max(lum(with, w, x, cy));
        }
    }
    // The width is twice the way from the left edge to the middle (the mark swells and stretches about
    // its middle); the right edge is not read, where the bar's own end is.
    Probe { from, to, size: 2.0 * (cx as f32 - from), body, rim: rim - body }
}

/// The mark as the app draws it this frame.
fn mark_rect(bar: Bar, st: &AppState) -> Rect {
    let d = st.density;
    if bar == Bar::Tab {
        let b = st.nav_bar_drawn_rect();
        let it0 = st.tab_item_rect(b, 0);
        let stretch = st.tab_mark_stretch_dp(it0.w / d) * d;
        Rect::new(it0.x + st.tab_mark_place() * it0.w - stretch * 0.5, it0.y, it0.w + stretch, it0.h)
    } else {
        let mut mark = st.rail_mark_rect(st.tab_mark_place());
        let stretch = st.tab_mark_stretch_dp(st.rail_tab_rect(0).h / d) * d;
        mark.y -= stretch * 0.5;
        mark.h += stretch;
        mark
    }
}

/// The bar, the mark and nothing else, over the plain page.
fn mark_only(bar: Bar, gl: &Gl, r: &mut Renderer, st: &AppState, with_mark: bool) -> (Vec<u8>, usize) {
    use crate::draw_ui::{bar_glass, bg};
    use crate::palette::palette;
    let pal = palette(st);
    let d = st.density;
    let (w, h, _) = bar.screen();
    let mark = mark_rect(bar, st);
    let mut b = Batch::new();
    r.begin_frame();
    b.rect(Rect::new(0.0, 0.0, w, h), manga_draw::Rgba::hex(bg(st)), 0.0);
    let zone;
    if bar == Bar::Tab {
        zone = st.nav_bar_drawn_rect();
        crate::glass::draw_bar(&mut b, pal, d, zone, bar_glass(st), bg(st));
    } else {
        // As `draw_glass_rail` lays the rail's bar: flat glass with its thin line.
        zone = st.rail_panel_rect();
        let dark = crate::glass::is_dark(pal);
        b.glass_flat(zone, zone.w * 0.5, manga_draw::Rgba::hex(pal.glass).0, dark, d, crate::glass::live());
        b.outline(zone, if dark { manga_draw::Rgba::hex(0xFFFFFF).with_alpha(0.16) } else { manga_draw::Rgba::hex(0x000000).with_alpha(0.06) }, zone.w * 0.5, d);
    }
    let from = b.len();
    if with_mark {
        if bar == Bar::Tab {
            crate::glass::draw_tab_mark(&mut b, pal, d, mark, zone, 1.0, st.tab_mark_travelling());
        } else {
            crate::glass::draw_rail_mark(&mut b, pal, d, mark, zone, st.tab_mark_travelling());
        }
    }
    // Shapes the size of the mark: its capsule, its lens (a shadow is a glow, not a shape).
    let shapes = b.instances()[from..].iter().filter(|i| i.rect[2] > mark.w * 0.8 && i.rect[3] > mark.h * 0.8 && i.color[3] * 255.0 > 3.0 && !(i.params[3] == manga_draw::batch::KIND_SHAPE && i.params[2] > 0.0)).count();
    r.draw(gl, &b, (w as i32, h as i32));
    (gl.capture((w as u32, h as u32)), shapes)
}

/// Rests on `from`, changes to `to`, and draws `n` frames 1/60 s apart (the first is the frame
/// after the tap itself), then the picture long after.
pub(crate) fn tab_change(bar: Bar, dark: bool, frosted: bool, reduced: bool, from: MainTab, to: MainTab, n: usize) -> Option<(Frame, Vec<Frame>, Frame)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (db, mut st) = state(bar, dark, frosted, reduced);
    let (w, h, _) = bar.screen();
    let size = (w as u32, h as u32);
    let mut b = Batch::new();
    st.switch_main_tab(from, &db);
    manga_platform::render::settle_frames(40, |_| {
        st.advance_motion_ms(100.0);
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
    let shot = |gl: &Gl, r: &mut Renderer, st: &AppState| {
        let img = gl.capture(size);
        let mark = mark_rect(bar, st);
        let (without, _) = mark_only(bar, gl, r, st, false);
        let (alone, shapes) = mark_only(bar, gl, r, st, true);
        let probe = probe(&alone, &without, size.0, mark);
        let bar_rect = if bar == Bar::Tab { st.nav_bar_drawn_rect() } else { st.rail_panel_rect() };
        Frame { img, bar: bar_rect, mark, probe, shapes, alone, travelling: st.tab_mark_travelling() }
    };
    let before = shot(&gl, &mut r, &st);
    st.switch_main_tab(to, &db);
    let mut out = Vec::new();
    manga_platform::render::settle_frames(n, |_| {
        st.advance_motion_ms(1000.0 / 60.0);
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
        out.push(shot(&gl, &mut r, &st));
 r.wants_redraw()
});
    manga_platform::render::settle_frames(60, |_| {
        st.advance_motion_ms(100.0);
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
 r.wants_redraw()
});
    let rest = shot(&gl, &mut r, &st);
    Some((before, out, rest))
}

/// The pixels of a frame (the whole screen as drawn), cropped (x, y, w, h).
fn crop(img: &[u8], w: u32, rect: (u32, u32, u32, u32)) -> Vec<u8> {
    let mut v = Vec::with_capacity((rect.2 * rect.3 * 4) as usize);
    for y in rect.1..rect.1 + rect.3 {
        let i = ((y * w + rect.0) * 4) as usize;
        v.extend_from_slice(&img[i..i + (rect.2 * 4) as usize]);
    }
    v
}

#[allow(dead_code)]
fn table(name: &str, frames: &[Frame], rest: &Frame) {
    eprintln!("{name}: frame from to size body rim shapes");
    for (k, f) in frames.iter().enumerate() {
        let p = f.probe;
        eprintln!("{k:3} {:7.1} {:7.1} {:6.1} {:6.1} {:6.1} {}", p.from, p.to, p.size, p.body, p.rim, f.shapes);
    }
    let p = rest.probe;
    eprintln!("rest {:7.1} {:7.1} {:6.1} {:6.1} {:6.1} {}", p.from, p.to, p.size, p.body, p.rim, rest.shapes);
}

/// The cases: (name, bar, dark, frosted, from, to).
const CASES: [(&str, Bar, bool, bool, usize, usize); 8] = [
    ("near", Bar::Tab, true, true, 0, 1),
    ("far", Bar::Tab, true, true, 0, 4),
    ("light", Bar::Tab, false, true, 0, 4),
    ("flat", Bar::Tab, true, false, 0, 4),
    ("flat-light", Bar::Tab, false, false, 0, 4),
    ("rail", Bar::Rail, true, true, 0, 4),
    ("rail-light", Bar::Rail, false, true, 0, 4),
    ("rail-near", Bar::Rail, true, true, 0, 1),
];

/// Saves every frame of the bar (as the app drew it) and the table, for the contact sheets.
#[test]
fn dump_tab_change_frames() {
    let Ok(prefix) = std::env::var("TABMARK_SHOTS") else { return };
    for (name, bar, dark, frosted, a, b) in CASES {
        let Some((_, frames, rest)) = tab_change(bar, dark, frosted, false, MainTab::ALL[a], MainTab::ALL[b], 70) else { return };
        let (w, _, d) = bar.screen();
        let r = frames[0].bar;
        let pad = (8.0 * d) as u32;
        let rect = (r.x as u32 - pad.min(r.x as u32), r.y as u32 - pad, r.w as u32 + 2 * pad.min(r.x as u32), r.h as u32 + 2 * pad);
        for (k, f) in frames.iter().enumerate() {
            std::fs::write(format!("{prefix}-{name}-{k:02}.rgba"), crop(&f.img, w as u32, rect)).unwrap();
        }
        std::fs::write(format!("{prefix}-{name}-rest.rgba"), crop(&rest.img, w as u32, rect)).unwrap();
        std::fs::write(format!("{prefix}-{name}.size"), format!("{} {}", rect.2, rect.3)).unwrap();
        let mut t = String::new();
        for (k, f) in frames.iter().chain(std::iter::once(&rest)).enumerate() {
            let p = f.probe;
            t += &format!("{k},{},{},{},{},{},{}\n", p.from, p.to, p.size, p.body, p.rim, f.shapes);
        }
        std::fs::write(format!("{prefix}-{name}.csv"), t).unwrap();
    }
}

#[test]
fn print_tab_change_numbers() {
    let Ok(which) = std::env::var("TABMARK_TABLE") else { return };
    for (name, bar, dark, frosted, a, b) in CASES {
        if which != "all" && which != name {
            continue;
        }
        let Some((_, frames, rest)) = tab_change(bar, dark, frosted, false, MainTab::ALL[a], MainTab::ALL[b], 70) else { return };
        table(name, &frames, &rest);
    }
}

/// Largest difference of any one pixel between two pictures of the same size.
fn most_different(a: &[u8], b: &[u8]) -> i32 {
    a.iter().zip(b).map(|(x, y)| (*x as i32 - *y as i32).abs()).max().unwrap_or(0)
}

/// What counts as one small step between two frames, as a share of the whole change the same
/// number measures over the run (so the side rail, whose dark capsule turns into a bright lens,
/// is held to the same: no more than 30 per cent of the way in one frame, brightness; a third, rim; a
/// half, width, which also reads the shadow's edge and the stretch of a mark setting off). Measured on
/// the smooth run, the worst steps are about a sixth to a quarter.
const BODY_SHARE: f32 = 0.30;
const RIM_SHARE: f32 = 0.33;
const SIZE_SHARE: f32 = 0.5;

fn span(v: impl Iterator<Item = f32>) -> f32 {
    let (lo, hi) = v.filter(|x| x.is_finite()).fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    hi - lo
}

/// What a tab change must look like: one shape the whole way, and nothing that jumps in a frame.
fn assert_one_continuous_shape(name: &str, bar: Bar, frosted: bool, before: &Frame, frames: &[Frame], rest: &Frame) {
    let all: Vec<&Frame> = std::iter::once(before).chain(frames).chain(std::iter::once(rest)).collect();
    let (body_span, rim_span, size_span) = (span(all.iter().map(|f| f.probe.body)), span(all.iter().map(|f| f.probe.rim)), span(all.iter().map(|f| f.probe.size)));
    for (k, w) in all.windows(2).enumerate() {
        let (p, q) = (w[0].probe, w[1].probe);
        assert!(w[1].shapes <= 1, "{name}: frame {k}: the mark is drawn as {} shapes at once", w[1].shapes);
        assert!((q.body - p.body).abs() <= BODY_SHARE * body_span.max(8.0), "{name}: frame {k}: the body jumps from {:.1} to {:.1} (the whole change is {body_span:.1})", p.body, q.body);
        // The width and the rim are read on the tab bar, where the mark stands clear of the bar at every step;
        // on the rail the dark capsule passes the bar's own brightness on its way to the lens, so there is a
        // frame with no edge to read (the picture sheets show it whole).
        if bar == Bar::Tab {
            assert!(!q.from.is_nan() && !p.from.is_nan(), "{name}: frame {k}: the mark has gone");
            // (Without Frosted glass there is no lens and no rim: the plain capsule's "rim" reads the bar beside it.)
            // (The light bar is frosted wide and tinted, so the lens's rim is a faint edge there: the whole reading is under 8 px, not 12, and
            // one pixel of the edge moves it by several. It is held to a third of a floor of 24 px there, which still catches a real jump.)
            let rim_floor = if name == "light" { 24.0 } else { 12.0 };
            assert!(!frosted || (q.rim - p.rim).abs() <= RIM_SHARE * rim_span.max(rim_floor), "{name}: frame {k}: the rim jumps from {:.1} to {:.1} (the whole change is {rim_span:.1})", p.rim, q.rim);
            // (The stretch a mark has while it speeds off and arrives is its own, older motion, set by
            // the speed; the width is read once it has stopped travelling.)
            if !w[0].travelling && !w[1].travelling {
                assert!((q.size - p.size).abs() <= SIZE_SHARE * size_span.max(8.0), "{name}: frame {k}: the width jumps from {:.1} to {:.1} (the whole change is {size_span:.1})", p.size, q.size);
            }
        }
    }
    // Never darker than both the capsule and the lens (the muddy moment of a cross-fade).
    let lo = before.probe.body.min(rest.probe.body).min(frames.iter().map(|f| f.probe.body).fold(f32::MIN, f32::max));
    for (k, f) in frames.iter().enumerate() {
        assert!(f.probe.body >= lo - 4.0, "{name}: frame {k}: the body ({:.1}) is darker than both the capsule and the lens ({lo:.1})", f.probe.body);
    }
    // The last frame that still moves is the resting picture to within a rounding step.
    let last = frames.iter().rposition(|f| most_different(&f.alone, &rest.alone) > 0).map(|k| k as i32).unwrap_or(-1);
    assert!(last < frames.len() as i32 - 2, "{name}: it is still moving in the last frame ({last})");
    if last >= 0 {
        let d = most_different(&frames[last as usize].alone, &rest.alone);
        // (A spring's last, sub-pixel steps move an edge pixel by a few levels; a pop would be tens.)
        assert!(d <= 6, "{name}: the last frame that moves (frame {last}) is {d} levels from the resting picture");
    }
    // Long after, the bar is exactly the resting picture.
    let tail = frames.last().unwrap();
    assert_eq!(most_different(&tail.alone, &rest.alone), 0, "{name}: the mark has not settled");
}

#[test]
fn the_tab_bars_mark_is_one_shape_from_rest_through_its_trip_and_back() {
    for (name, bar, dark, frosted, a, b) in CASES {
        if std::env::var("TABMARK_ONLY").is_ok_and(|o| !name.starts_with(&o)) {
            continue;
        }
        let Some((before, frames, rest)) = tab_change(bar, dark, frosted, false, MainTab::ALL[a], MainTab::ALL[b], 90) else { return eprintln!("no graphics card: skipped") };
        assert_one_continuous_shape(name, bar, frosted, &before, &frames, &rest);
        // And at rest nothing is left moving: the bar goes back to no redraws.
        assert!(!manga_core::motion::knobs_moving(), "{name}: a spring is still stepping at rest");
    }
}

// ---- the siblings: the segmented control's thumb and the switch's knob ----

/// A small control drawn alone over the plain page, one frame at a time.
struct Bench {
    gl: Gl,
    r: Renderer,
}

const BW: u32 = 480;
const BH: u32 = 160;
const BD: f32 = 2.0;

impl Bench {
    fn new() -> Option<Bench> {
        let gl = Gl::headless()?;
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        r.load_fonts();
        Some(Bench { gl, r })
    }

    fn frame(&mut self, pal: &crate::palette::Palette, page: u64, draw: impl FnOnce(&Gl, &mut Renderer, &mut Batch)) -> Vec<u8> {
        manga_core::motion::set_lens(true);
        manga_core::motion::set_touch(None);
        manga_core::motion::set_frame(false, page, 0.0);
        let mut b = Batch::new();
        self.r.begin_frame();
        b.rect(Rect::new(0.0, 0.0, BW as f32, BH as f32), manga_draw::Rgba::hex(pal.bg), 0.0);
        draw(&self.gl, &mut self.r, &mut b);
        self.r.draw(&self.gl, &b, (BW as i32, BH as i32));
        self.gl.capture((BW, BH))
    }
}

/// A thumb or knob through a change: (centre x, body brightness at its left cap, brightness at the
/// centre) per frame, 40 frames at rest on `from`, `n` frames after the change to `to`.
fn control_run(kind: &str, dark: bool, parts: usize, from: usize, to: usize, n: usize) -> Option<Vec<(f32, f32, f32)>> {
    use crate::palette::{MODERN_DARK, MODERN_LIGHT};
    let mut bench = Bench::new()?;
    let pal = if dark { &MODERN_DARK } else { &MODERN_LIGHT };
    let seg = manga_core::ui::glass_parts::segmented(40.0, 50.0, 400.0, parts, BD);
    let sw = Rect::new(60.0, 50.0, 64.0 * BD, 28.0 * BD);
    let page = 9100 + parts as u64 + dark as u64 * 10 + (kind == "knob") as u64 * 100;
    let mut out = Vec::new();
    for k in 0..40 + n {
        let active = if k < 40 { from } else { to };
        manga_core::motion::step_knobs(1.0 / 60.0, false);
        let img = bench.frame(pal, page, |gl, r, b| {
            if kind == "thumb" {
                crate::glass::draw_segmented(gl, r, b, pal, BD, &seg, &["One", "Two", "Three"][..parts], active);
            } else {
                crate::glass::draw_switch(b, pal, BD, sw, active == 1);
            }
        });
        if k < 40 {
            continue;
        }
        let (cx, cy, left) = if kind == "thumb" {
            let place = manga_core::motion::knob_at(seg.track.x, seg.track.y, active as f32);
            let t0 = seg.thumbs[0];
            let r = Rect::new(t0.x + place * t0.w, t0.y, t0.w, t0.h);
            (r.x + r.w * 0.5, r.y + r.h * 0.5, r.x + r.h * 0.35)
        } else {
            let t = manga_core::motion::knob_state(sw.x, sw.y, active as f32).0;
            let (kw, pad) = (manga_core::ui::glass_parts::GLASS_SWITCH_KNOB_W_DP * BD, manga_core::ui::glass_parts::GLASS_SWITCH_PAD_DP * BD);
            let x = sw.x + pad + kw * 0.5 + (sw.w - 2.0 * pad - kw) * t;
            (x, sw.y + sw.h * 0.5, x - kw * 0.5 + 0.35 * manga_core::ui::glass_parts::GLASS_SWITCH_KNOB_H_DP * BD)
        };
        let mean = |x: f32, y: f32| {
            let mut s = 0.0;
            for dy in 0..5 {
                for dx in 0..5 {
                    s += lum(&img, BW, x as u32 - 2 + dx, y as u32 - 2 + dy);
                }
            }
            s / 25.0
        };
        out.push((cx, mean(left, cy), mean(cx, cy - 20.0)));
    }
    Some(out)
}

#[test]
fn print_control_runs() {
    let Ok(which) = std::env::var("TABMARK_TABLE") else { return };
    if which != "all" && which != "controls" {
        return;
    }
    for (kind, dark, parts, from, to) in [("thumb", true, 2usize, 0usize, 1usize), ("thumb", true, 3, 0, 2), ("thumb", false, 2, 0, 1), ("knob", true, 2, 0, 1), ("knob", false, 2, 0, 1)] {
        let Some(run) = control_run(kind, dark, parts, from, to, 90) else { return };
        eprintln!("CTL {kind} dark={dark} parts={parts}: frame x left top");
        for (k, (x, l, c)) in run.iter().enumerate() {
            eprintln!("{k:3} {x:7.1} {l:6.1} {c:6.1}");
        }
    }
}

/// The segmented control's thumb, which turns into the same lens: its brightness at the middle
/// of the thumb (picked above the words) goes by a small step a frame the whole way, and the
/// lens does not drop out in one frame at the end (it used to jump 20 levels in the dark theme).
#[test]
fn the_segmented_thumb_is_one_shape_through_a_change() {
    for (dark, parts, from, to) in [(true, 2usize, 0usize, 1usize), (true, 3, 0, 2), (false, 2, 0, 1)] {
        let Some(run) = control_run("thumb", dark, parts, from, to, 90) else { return eprintln!("no graphics card: skipped") };
        let centre: Vec<f32> = run.iter().map(|r| r.2).collect();
        let worst = centre.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(worst <= THUMB_STEP, "dark {dark}, {parts} parts: the thumb's body jumps by {worst:.1} in one frame: {centre:?}");
        let end = centre.len() - 1;
        assert!((centre[end] - centre[end - 1]).abs() < 0.5, "it has settled");
    }
}

/// The largest change of the thumb's body between two frames (levels of 255).
const THUMB_STEP: f32 = 4.0;

/// With Reduce motion the mark does not travel or swell: it is the capsule on the new tab from
/// the first frame, and nothing about it changes afterwards.
#[test]
fn with_reduce_motion_the_mark_is_the_capsule_on_the_new_tab_at_once() {
    for (dark, frosted) in [(true, true), (false, true), (true, false)] {
        let Some((before, frames, rest)) = tab_change(Bar::Tab, dark, frosted, true, MainTab::Library, MainTab::More, 12) else { return eprintln!("no graphics card: skipped") };
        for (k, f) in frames.iter().enumerate() {
            assert_eq!(f.shapes, 1, "frame {k}");
            assert_eq!(most_different(&f.alone, &rest.alone), 0, "dark {dark}, frosted {frosted}: frame {k} is already the resting picture");
        }
        assert!((before.probe.size - rest.probe.size).abs() <= 1.0 && (before.probe.body - rest.probe.body).abs() <= 1.0, "the same capsule, moved");
    }
}

#[test]
fn wgpu_overlay_lens_renders_for_bar_and_rail_in_dark_and_light() {
    let out_dir = std::env::var("WGPU_SHOT_OUT").ok();
    for (bar, name) in [(Bar::Tab, "bar"), (Bar::Rail, "rail")] {
        for dark in [true, false] {
            let Some((_, frames, rest)) = tab_change(bar, dark, true, false, MainTab::Library, MainTab::Browse, 8) else {
                return eprintln!("no graphics card: skipped");
            };
            let (w, h, _) = bar.screen();
            let mid = &frames[3];
            assert!(mid.travelling, "{name} dark={dark}: should still be travelling at 67 ms");
            assert!(most_different(&mid.img, &rest.img) > 10, "{name} dark={dark}: wgpu overlay frame should differ cleanly from rest");
            if let Some(ref dir) = out_dir {
                std::fs::create_dir_all(dir).unwrap();
                let img = image::RgbaImage::from_raw(w as u32, h as u32, mid.img.clone()).unwrap();
                let crop_img = if bar == Bar::Tab {
                    let y = (mid.bar.y - 60.0).max(0.0) as u32;
                    let ch = (h as u32).saturating_sub(y).min(340);
                    image::imageops::crop_imm(&img, 0, y, w as u32, ch).to_image()
                } else {
                    let ch = (mid.bar.h as u32 + 120).min(h as u32);
                    let y = (mid.bar.y - 60.0).max(0.0) as u32;
                    image::imageops::crop_imm(&img, 0, y, 360.min(w as u32), ch).to_image()
                };
                crop_img.save(format!("{dir}/wgpu_{name}_{}.png", if dark { "dark" } else { "light" })).unwrap();
            }
        }
    }
}

#[test]
fn wgpu_media_switch_overlay_lens_and_global_search_opening_render_cleanly() {
    let out_dir = std::env::var("WGPU_SHOT_OUT").ok();
    for dark in [true, false] {
        let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        r.load_fonts();
        let mut pages = PagePass::new(&gl);
        let (db, mut st) = state(Bar::Tab, dark, true, false);
        let (w, h, _) = Bar::Tab.screen();
        let size = (w as u32, h as u32);
        let mut b = Batch::new();
        manga_platform::render::settle_frames(40, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
            r.wants_redraw()
        });
        st.set_media_kind(MediaKind::Anime, &db);
        let mut mid = Vec::new();
        manga_platform::render::settle_frames(4, |_| {
            st.advance_motion_ms(1000.0 / 60.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
            mid = gl.capture(size);
            r.wants_redraw()
        });
        manga_platform::render::settle_frames(60, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
            r.wants_redraw()
        });
        let rest = gl.capture(size);
        assert!(most_different(&mid, &rest) > 10, "media switch dark={dark}: mid-slide must differ cleanly from rest");
        if let Some(ref dir) = out_dir {
            std::fs::create_dir_all(dir).unwrap();
            let sw = st.media_switch_rect();
            let y = (sw.y - 40.0).max(0.0) as u32;
            let ch = (sw.h as u32 + 90).min(size.1.saturating_sub(y));
            for (tag, raw) in [("mid", mid), ("rest", rest)] {
                let img = image::RgbaImage::from_raw(size.0, size.1, raw).unwrap();
                image::imageops::crop_imm(&img, 0, y, size.0, ch).to_image()
                    .save(format!("{dir}/wgpu_media_switch_{tag}_{}.png", if dark { "dark" } else { "light" })).unwrap();
            }
        }
    }

    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (db, mut st) = state(Bar::Tab, true, true, false);
    st.switch_main_tab(MainTab::Browse, &db);
    let (w, h, _) = Bar::Tab.screen();
    let size = (w as u32, h as u32);
    let mut b = Batch::new();
    manga_platform::render::settle_frames(40, |_| {
        st.advance_motion_ms(100.0);
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
        r.wants_redraw()
    });
    st.push_screen(Screen::GlobalSearch);
    let mut opening = Vec::new();
    manga_platform::render::settle_frames(2, |_| {
        st.advance_motion_ms(1000.0 / 60.0);
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
        opening = gl.capture(size);
        r.wants_redraw()
    });
    let field = st.search_field_rect().expect("GlobalSearch field");
    manga_platform::render::settle_frames(50, |_| {
        st.advance_motion_ms(100.0);
        draw_app(&gl, &mut r, &mut pages, &mut b, &mut st);
        r.wants_redraw()
    });
    let settled = gl.capture(size);
    let (px, py) = ((field.x + field.w * 0.72) as u32, (field.y + field.h * 0.5) as u32);
    let open_lum = lum(&opening, size.0, px, py);
    let settled_lum = lum(&settled, size.0, px, py);
    assert!((open_lum - settled_lum).abs() < 12.0, "GlobalSearch opening field right side covered by ghost: open={open_lum:.1} settled={settled_lum:.1}");
    if let Some(ref dir) = out_dir {
        let img = image::RgbaImage::from_raw(size.0, size.1, opening).unwrap();
        let ch = ((field.y + field.h + 80.0) as u32).min(size.1);
        image::imageops::crop_imm(&img, 0, 0, size.0, ch).to_image()
            .save(format!("{dir}/wgpu_global_search_opening.png")).unwrap();
    }
}
