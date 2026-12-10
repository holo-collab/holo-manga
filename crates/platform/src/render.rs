//! The one renderer: every shape, icon and glyph in a single instanced draw call.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use manga_draw::atlas::ShelfPacker;
use manga_draw::batch::Batch;
use manga_draw::font::FontSet;

use crate::fonts::{self, Weight};
use crate::gpu::{self, Format, Gl};
use manga_draw::slots::SlotPool;
use manga_draw::text::{layout_line, shorten_keeping_end};
use manga_draw::{Rect, Rgba};

/// One line of writing as drawn this frame (pixels): the words, where they start, the baseline,
/// the size and the laid-out width. Collected only between `text_log_start` and `text_log_stop`
/// (the iPhone test script's "tap by name" reads it); otherwise nothing is kept.
#[derive(Clone, Debug)]
pub struct DrawnText {
    pub text: String,
    pub x: f32,
    pub baseline: f32,
    pub em_px: f32,
    pub width: f32,
    pub max_w: f32,
    pub truncated: bool,
}

thread_local! {
    static TEXT_LOG: std::cell::RefCell<Option<Vec<DrawnText>>> = const { std::cell::RefCell::new(None) };
    /// How many lines were logged when the overlays (sheets, menus, questions) began to be drawn.
    static TEXT_MARK: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// The overlays start here: lines logged from now on stand over the page.
pub fn text_log_mark() {
    TEXT_LOG.with(|l| {
        if let Some(v) = l.borrow().as_ref() {
            TEXT_MARK.with(|m| m.set(Some(v.len())));
        }
    });
}

/// Starts (or restarts, emptied) collecting the lines drawn from now on.
pub fn text_log_start() {
    TEXT_LOG.with(|l| *l.borrow_mut() = Some(Vec::new()));
}

/// The lines collected so far; collecting goes on, emptied. Empty when it was never started.
pub fn text_log_take() -> Vec<DrawnText> {
    TEXT_MARK.with(|m| m.set(None));
    TEXT_LOG.with(|l| l.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default())
}

/// Where the overlays began in the lines last taken (None: no overlay pass this frame). Read before `text_log_take`.
pub fn text_log_overlay_from() -> Option<usize> {
    TEXT_MARK.with(|m| m.get())
}

pub fn text_log_stop() {
    TEXT_LOG.with(|l| *l.borrow_mut() = None);
}

/// Switches for testing the letter atlas on a real phone. Built in only with the `debug-props`
/// feature (never in a normal build), and only on Android: they are system properties, read once
/// when the renderer is made. `debug.holo.atlas_start` is the starting side of the letter atlas in
/// pixels (256 makes ordinary pages grow it), `debug.holo.atlas_cap` the tallest it may grow, and
/// `debug.holo.atlas_fail` = 1 makes every growth report a failure.
mod debug_props {
    #[derive(Default)]
    pub struct Props {
        pub atlas_start: Option<u32>,
        pub atlas_cap: Option<u32>,
        pub atlas_fail: bool,
    }

    #[cfg(all(feature = "debug-props", target_os = "android"))]
    fn prop(name: &str) -> Option<String> {
        let key = std::ffi::CString::new(name).ok()?;
        let mut buf = [0 as std::os::raw::c_char; 92];
        let n = unsafe { libc::__system_property_get(key.as_ptr(), buf.as_mut_ptr()) };
        if n <= 0 {
            return None;
        }
        let s = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
        Some(s).filter(|s| !s.is_empty())
    }

    #[cfg(all(feature = "debug-props", target_os = "android"))]
    pub fn read() -> Props {
        let num = |n: &str| prop(n).and_then(|v| v.parse::<u32>().ok()).filter(|v| *v >= 64);
        let p = Props { atlas_start: num("debug.holo.atlas_start"), atlas_cap: num("debug.holo.atlas_cap"), atlas_fail: prop("debug.holo.atlas_fail").is_some_and(|v| v == "1") };
        log::warn!("debug props: atlas_start {:?} atlas_cap {:?} atlas_fail {}", p.atlas_start, p.atlas_cap, p.atlas_fail);
        p
    }

    #[cfg(not(all(feature = "debug-props", target_os = "android")))]
    pub fn read() -> Props {
        Props::default()
    }
}

/// Texture sizes, set by each app.
#[derive(Clone, Copy, Debug)]
pub struct RendererConfig {
    /// Picture atlas (icons, thumbnails): its starting size. It grows
    /// taller, up to `image_atlas_max_h`, when asked to hold more.
    pub image_atlas: (u32, u32),
    pub image_atlas_max_h: u32,
    pub glyph_atlas: (u32, u32),
}

impl RendererConfig {
    /// Starts 2048×1024 (about 72 home-size icons) and grows to hold every
    /// app, so no icon is pushed out and drawn grey while scrolling. 4096 is
    /// safe on every OpenGL ES 3 phone.
    pub const LAUNCHER: RendererConfig =
        RendererConfig { image_atlas: (2048, 1024), image_atlas_max_h: 4096, glyph_atlas: (1024, 1024) };
    /// 96 thumbnail slots of 256 px (24 MB); grows to 128 (32 MB) when a
    /// big screen or small tiles need more than 96 at once.
    pub const GALLERY: RendererConfig =
        RendererConfig { image_atlas: (2048, 3072), image_atlas_max_h: 4096, glyph_atlas: (1024, 1024) };
}

#[derive(Clone, Copy)]
struct GlyphSlot {
    uv: [f32; 4],
    w: f32,
    h: f32,
    left: f32,
    top: f32,
    /// The size it was made at (to make it again when the atlas is repacked) and the frame it
    /// was last drawn in.
    px: f32,
    last: u64,
}

/// For tests that draw frames and then read a picture or a log. Letters are made under a time
/// budget per frame, so a fixed count of frames can end with words still waiting on a busy
/// machine. Draws at least `min` frames, then more until `frame` (which draws one frame and says
/// whether the renderer still wants another, `Renderer::wants_redraw`) says no. Fails loudly,
/// naming the test, if it never settles. Returns the number of frames drawn.
#[doc(hidden)]
pub fn settle_frames(min: usize, mut frame: impl FnMut(usize) -> bool) -> usize {
    const EXTRA: usize = 600;
    for n in 0..min + EXTRA {
        let more = frame(n);
        if n + 1 >= min && !more {
            return n + 1;
        }
    }
    let t = std::thread::current();
    panic!("test {}: the renderer still asked for another frame after {} frames", t.name().unwrap_or("?"), min + EXTRA);
}

/// What makes a texture taller; it gives the reason when it cannot.
pub type GrowFn = fn(&Gl, &mut gpu::Texture, Format, u32, u32, u32) -> Result<(), String>;

/// The tallest the letter atlas grows, however much the chip allows.
const GLYPH_ATLAS_MAX_H: u32 = 8192;

/// How full the letter atlas is, for measuring and for tests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphAtlasStats {
    pub size: (u32, u32),
    /// Letters held (not counting spaces).
    pub letters: usize,
    /// The area of the letters' pictures, in pixels, and their share of the atlas (0..1).
    pub used_px: u64,
    pub fill: f32,
}

struct Atlas {
    tex: gpu::Texture,
    format: Format,
    packer: ShelfPacker,
    /// Set when it filled up; it is emptied at the start of the next frame so
    /// nothing already queued this frame points at overwritten pixels.
    full: bool,
}

impl Atlas {
    fn new(gl: &Gl, format: Format, (w, h): (u32, u32)) -> Atlas {
        Atlas { tex: gpu::texture(gl, format, (w, h)), format, packer: ShelfPacker::new(w, h), full: false }
    }

    /// Copy `pixels` in; returns the letter's texel box, or `None` (and marks full).
    fn put(&mut self, gl: &Gl, w: u32, h: u32, pixels: &[u8]) -> Option<[f32; 4]> {
        if self.full {
            return None;
        }
        let Some((x, y)) = self.packer.alloc(w, h) else {
            self.full = true;
            return None;
        };
        gpu::write(gl, &self.tex, self.format, x, y, w, h, pixels);
        // In texels, not fractions: the shader divides by the picture's size, so a taller atlas
        // changes no letter already queued or kept (a page sliding away, a panel closing).
        Some([x as f32, y as f32, (x + w) as f32, (y + h) as f32])
    }
}

pub struct Renderer {
    pass: gpu::UiPass,
    icons: Atlas,
    /// Icon slots inside `icons`; sized by the first icon drawn.
    icon_slots: Option<SlotPool>,
    /// Current height of the icon atlas (its width stays cfg.image_atlas.0).
    icon_h: u32,
    /// Covers and icons asked about while drawing the frame now, and the frame before: (in the store, not in it).
    icon_asked: (u32, u32),
    icon_asked_last: (u32, u32),
    cfg: RendererConfig,
    glyphs: Atlas,
    glyph_keys: HashMap<(char, u32, Weight), Option<GlyphSlot>>,
    /// The tallest the letter atlas may grow (the chip's limit, or `GLYPH_ATLAS_MAX_H`).
    glyph_max_h: u32,
    /// Makes a texture taller (replaceable so a test can report a failure).
    grower: GrowFn,
    /// Counts frames, to know which letters were drawn lately.
    frame: u64,
    /// The atlas filled up at its tallest last frame: make room before this frame's first letter.
    evict_pending: bool,
    /// One set per weight, loaded the first time that weight is drawn.
    fonts: [Option<FontSet>; 4],
    last_log: Instant,
    redraw: bool,
    /// Time spent this frame rasterising new glyphs and loading font weights.
    pub spent_glyphs: Duration,
    pub spent_fonts: Duration,
    /// Letter drawing allowed per frame; a line needing more waits a frame.
    glyph_budget: Duration,
    /// How far the frosted glass blur reaches, in pixels (set by the drawing code each frame).
    pub frost_radius: f32,
    /// How far right the page being drawn will be moved when the frame is finished (a page
    /// laid out beside the desktop's side panel). A capture draws what is in the batch now, so
    /// it moves that first, and its regions with it: the blurred copy then matches the screen.
    pub page_shift: f32,
    /// `capture_backdrop` already started this frame's drawing.
    captured: bool,
    /// The press on a glass control, set by the drawing code each frame.
    pub press: GlassPress,
    press_rect: Option<[f32; 4]>,
}

/// A finger or mouse button held on a small piece of glass: the glass lights up under it (0..1)
/// and grows a little. The drawing code sets this each frame from its springs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlassPress {
    /// The pointer is down (and has not turned into a drag).
    pub down: bool,
    pub at: (f32, f32),
    /// Press light, 0..1.
    pub value: f32,
    /// Growth, 1.0 = none.
    pub scale: f32,
    /// Only glass up to this tall (screen pixels) takes a press: menus and sheets do not.
    pub max_h: f32,
}

/// The glass shape the pointer is on: the last (topmost) real or flat glass instance that holds
/// the point and is not taller than `max_h`.
pub fn glass_under(items: &[manga_draw::batch::Instance], at: (f32, f32), max_h: f32) -> Option<[f32; 4]> {
    items
        .iter()
        .rev()
        .filter(|i| i.params[3] == manga_draw::batch::KIND_GLASS && !is_lens(i) && i.rect[3] <= max_h)
        .map(|i| i.rect)
        .find(|r| at.0 >= r[0] && at.0 <= r[0] + r[2] && at.1 >= r[1] && at.1 <= r[1] + r[3])
}

/// The items with the pressed glass lit and grown about its middle. `None` when no glass is
/// pressed (nothing is copied then).
pub fn press_patch(items: &[manga_draw::batch::Instance], rect: [f32; 4], press: &GlassPress) -> Option<Vec<manga_draw::batch::Instance>> {
    if press.value <= 0.0005 && (press.scale - 1.0).abs() < 0.0005 {
        return None;
    }
    let same = |r: &[f32; 4]| (0..4).all(|k| (r[k] - rect[k]).abs() < 0.5);
    let at = items.iter().position(|i| i.params[3] == manga_draw::batch::KIND_GLASS && same(&i.rect))?;
    let mut out = items.to_vec();
    let i = &mut out[at];
    i.uv[2] = press.value;
    i.extra[0] = press.at.0 - rect[0];
    i.extra[1] = press.at.1 - rect[1];
    let (cx, cy) = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
    let (w, h) = (rect[2] * press.scale, rect[3] * press.scale);
    i.rect = [cx - w * 0.5, cy - h * 0.5, w, h];
    Some(out)
}

impl Renderer {
    pub fn new(gl: &Gl, mut cfg: RendererConfig) -> Renderer {
        let debug = debug_props::read();
        if let Some(n) = debug.atlas_start {
            cfg.glyph_atlas = (n, n);
        }
        // The store never grows past what this graphics chip can hold in one picture.
        cfg.image_atlas_max_h = cfg.image_atlas_max_h.min(gpu::max_texture_size(gl)).max(cfg.image_atlas.1);
        Renderer {
            pass: gpu::UiPass::new(gl),
            icons: Atlas::new(gl, Format::Rgba8, cfg.image_atlas),
            glyphs: Atlas::new(gl, Format::R8, cfg.glyph_atlas),
            icon_slots: None,
            icon_h: cfg.image_atlas.1,
            icon_asked: (0, 0),
            icon_asked_last: (0, 0),
            glyph_max_h: debug.atlas_cap.unwrap_or(GLYPH_ATLAS_MAX_H).min(gpu::max_texture_size(gl)).max(cfg.glyph_atlas.1),
            grower: if debug.atlas_fail { |_, _, _, _, _, _| Err("forced by debug.holo.atlas_fail".to_string()) } else { gpu::grow },
            frame: 0,
            evict_pending: false,
            cfg,
            glyph_keys: HashMap::new(),
            // Regular is needed by every screen (and for line heights): load it now.
            fonts: [None, Some(fonts::load_weight(Weight::Regular)), None, None],
            last_log: Instant::now() - Duration::from_secs(60),
            redraw: false,
            spent_glyphs: Duration::ZERO,
            spent_fonts: Duration::ZERO,
            glyph_budget: Duration::from_millis(3),
            frost_radius: 22.0,
            page_shift: 0.0,
            captured: false,
            press: GlassPress { scale: 1.0, ..GlassPress::default() },
            press_rect: None,
        }
    }

    /// Whether the pointer is on a piece of glass that takes a press, and if so whether it is a
    /// bar (wide: the tab bar, a reader bar) rather than a button.
    pub fn pressed_glass(&self) -> Option<bool> {
        self.press_rect.map(|r| r[2] > r[3] * 3.2)
    }

    /// Returns the old budget, so a caller can lift it for a while.
    pub fn set_glyph_budget(&mut self, budget: Duration) -> Duration {
        std::mem::replace(&mut self.glyph_budget, budget)
    }

    /// Load every font weight now, so none is first loaded mid-movement.
    pub fn load_fonts(&mut self) {
        for w in [Weight::Light, Weight::Regular, Weight::Medium, Weight::Bold] {
            self.font(w);
        }
    }

    /// Call before building each frame: empties any atlas that filled up last frame.
    pub fn begin_frame(&mut self) {
        self.redraw = false;
        self.captured = false;
        self.spent_glyphs = Duration::ZERO;
        self.spent_fonts = Duration::ZERO;
        self.icon_asked_last = std::mem::take(&mut self.icon_asked);
        if let Some(slots) = self.icon_slots.as_mut() {
            slots.begin_frame();
        }
        self.frame += 1;
        // Only at the tallest size: the first letter of this frame makes room (it needs the chip).
        self.evict_pending = self.glyphs.full;
    }

    /// The letter atlas is as tall as it may be and full: keep the letters drawn in the last frame
    /// and as many of the next most recent as fill half the atlas, and pack them again from the top.
    /// The rest are made again when they are next needed.
    fn evict_glyphs(&mut self, gl: &Gl) {
        let (w, h) = self.glyphs.packer.size();
        let room = (w as u64 * h as u64) / 2;
        let mut all: Vec<((char, u32, Weight), Option<GlyphSlot>)> = self.glyph_keys.drain().collect();
        all.sort_by_key(|(_, s)| std::cmp::Reverse(s.map_or(u64::MAX, |g| g.last)));
        self.glyphs.packer.reset();
        self.glyphs.full = false;
        // Blank the picture first: what the old letters left between the new ones would be
        // sampled at the edges of the new letters (faint boxes, cut tails).
        gpu::write(gl, &self.glyphs.tex, Format::R8, 0, 0, w, h, &vec![0u8; w as usize * h as usize]);
        let (mut area, mut kept, total) = (0u64, 0usize, all.len());
        for (key, slot) in all {
            let Some(old) = slot else {
                self.glyph_keys.insert(key, None);
                continue;
            };
            let a = (old.w as u64 + 1) * (old.h as u64 + 1);
            if old.last + 1 < self.frame && area + a > room {
                continue;
            }
            let Some(fonts) = self.fonts[key.2 as usize].as_ref() else { continue };
            let Some(g) = fonts.raster(key.0, old.px) else { continue };
            let Some(uv) = self.glyphs.put(gl, g.w, g.h, &g.coverage) else { continue };
            area += a;
            kept += 1;
            self.glyph_keys.insert(key, Some(GlyphSlot { uv, last: old.last, ..old }));
        }
        self.glyphs.full = false;
        self.evict_pending = false;
        log::info!("glyph atlas full at {w}x{h}: kept {kept} of {total} letters");
    }

    /// True when something was skipped this frame and another frame is needed.
    /// Forget every rasterised glyph; they're drawn again when next used.
    pub fn trim_glyphs(&mut self) {
        self.glyphs.packer.reset();
        self.glyphs.full = false;
        self.glyph_keys = HashMap::new();
    }

    pub fn wants_redraw(&self) -> bool {
        self.redraw
    }

    fn slot_uv(&self, (x, y): (u32, u32), size: u32) -> [f32; 4] {
        let (sw, sh) = (self.cfg.image_atlas.0 as f32, self.icon_h as f32);
        [x as f32 / sw, y as f32 / sh, (x + size) as f32 / sw, (y + size) as f32 / sh]
    }

    /// Where an icon already in the atlas sits, without needing its pixels.
    pub fn icon_uv(&mut self, key: &str) -> Option<[f32; 4]> {
        let Some(slots) = self.icon_slots.as_mut() else {
            self.icon_asked.1 += 1;
            return None;
        };
        let size = slots.slot_size();
        let Some(at) = slots.get(key) else {
            self.icon_asked.1 += 1;
            return None;
        };
        self.icon_asked.0 += 1;
        Some(self.slot_uv(at, size))
    }

    /// Make room for `count` icons of `px` pixels: the atlas grows taller,
    /// copying what's in it, so every icon stays where it is.
    pub fn reserve_icons(&mut self, gl: &Gl, count: usize, px: u32) {
        if px == 0 || self.icon_slots.as_ref().is_some_and(|p| p.slot_size() != px) {
            return;
        }
        let need = SlotPool::height_for(self.cfg.image_atlas.0, count, px).min(self.cfg.image_atlas_max_h);
        if need <= self.icon_h {
            return;
        }
        if let Err(why) = gpu::grow(gl, &mut self.icons.tex, Format::Rgba8, self.cfg.image_atlas.0, self.icon_h, need) {
            log::warn!("icon atlas could not grow ({why}); it stays {}x{}", self.cfg.image_atlas.0, self.icon_h);
            return;
        }
        log::info!("icon atlas grown {}x{} -> {}x{need} for {count} icons", self.cfg.image_atlas.0, self.icon_h, self.cfg.image_atlas.0);
        self.icon_h = need;
        if let Some(p) = self.icon_slots.as_mut() {
            p.grow(need);
        }
    }

    /// Covers and icons the frame now has asked for so far: (in the store, not in it).
    pub fn icons_this_frame(&self) -> (u32, u32) {
        self.icon_asked
    }

    /// The same for the frame before.
    pub fn icons_last_frame(&self) -> (u32, u32) {
        self.icon_asked_last
    }

    /// Grows the store to hold everything the last frame asked for, plus about a row more, as far
    /// as the ceiling allows. True when it got bigger.
    pub fn fit_icons(&mut self, gl: &Gl) -> bool {
        let Some(slots) = self.icon_slots.as_ref() else { return false };
        let px = slots.slot_size();
        let before = self.icon_h;
        let step = self.cfg.image_atlas.0 as usize / (px as usize + 1);
        let asked = (self.icon_asked.0 + self.icon_asked.1).max(self.icon_asked_last.0 + self.icon_asked_last.1) as usize;
        self.reserve_icons(gl, asked + step.max(1), px);
        self.icon_h > before
    }

    /// How many icons the atlas holds now (0 before the first one).
    pub fn icon_capacity(&self) -> usize {
        self.icon_slots.as_ref().map_or(0, SlotPool::capacity)
    }

    /// An icon can go in without pushing another out.
    pub fn icon_room(&self) -> bool {
        self.icon_slots.as_ref().is_none_or(SlotPool::has_free)
    }

    /// Drop an icon whose app changed.
    pub fn forget_icon(&mut self, key: &str) {
        if let Some(slots) = self.icon_slots.as_mut() {
            slots.forget(key);
        }
    }

    /// Put a square icon in a slot (reusing the slot drawn longest ago when
    /// all are taken); returns its uv. `None` when every slot is already
    /// drawn this frame.
    pub fn icon(&mut self, gl: &Gl, key: &str, rgba: &[u8], w: u32, h: u32) -> Option<[f32; 4]> {
        if w != h || rgba.len() != (w * h * 4) as usize {
            log::warn!("icon {key}: not a square RGBA image ({w}x{h})");
            return None;
        }
        if self.icon_slots.as_ref().is_none_or(|p| p.slot_size() != w) {
            let pool = SlotPool::new(self.cfg.image_atlas.0, self.icon_h, w);
            log::info!("icon slots: {} of {w}px", pool.capacity());
            self.icon_slots = Some(pool);
        }
        let slots = self.icon_slots.as_mut()?;
        if let Some(at) = slots.get(key) {
            return Some(self.slot_uv(at, w));
        }
        // Every slot is already drawn this frame. Another frame wouldn't
        // help, so draw a placeholder rather than asking for one.
        let Some((x, y)) = slots.insert(key) else {
            return None;
        };
        gpu::write(gl, &self.icons.tex, Format::Rgba8, x, y, w, h, rgba);
        Some(self.slot_uv((x, y), w))
    }

    fn font(&mut self, weight: Weight) -> &FontSet {
        if self.fonts[weight as usize].is_none() {
            let t = Instant::now();
            self.fonts[weight as usize] = Some(fonts::load_weight(weight));
            self.spent_fonts += t.elapsed();
        }
        self.fonts[weight as usize].as_ref().expect("just loaded")
    }

    /// Width of one line of text, without drawing it.
    pub fn measure(&mut self, s: &str, em_px: f32, max_w: f32, weight: Weight) -> f32 {
        let fonts = self.font(weight);
        layout_line(s, fonts.px_for_em(em_px), max_w, fonts).width
    }

    /// `start` + `end` on one line no wider than `max_w`; if too long, `start` is cut
    /// with "…" and `end` kept whole.
    pub fn shorten_keeping_end(&mut self, start: &str, end: &str, em_px: f32, max_w: f32, weight: Weight) -> String {
        let fonts = self.font(weight);
        shorten_keeping_end(start, end, fonts.px_for_em(em_px), max_w, fonts)
    }

    /// Width with `spacing_px` added after every glyph but the last.
    pub fn measure_spaced(&mut self, s: &str, em_px: f32, spacing_px: f32, weight: Weight) -> f32 {
        let n = s.chars().count();
        self.measure(s, em_px, f32::MAX, weight) + spacing_px * n.saturating_sub(1) as f32
    }

    /// Height from baseline to the top of capitals-and-ascenders for `em_px`.
    pub fn ascent(&self, em_px: f32) -> f32 {
        let fonts = self.fonts[Weight::Regular as usize].as_ref().expect("loaded in new");
        fonts.ascent(fonts.px_for_em(em_px))
    }

    /// Lay out one line at an Android-style em size and queue its glyphs.
    /// Returns the laid-out width.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, gl: &Gl, batch: &mut Batch, s: &str, x: f32, baseline: f32, em_px: f32, max_w: f32, color: Rgba, weight: Weight) -> f32 {
        self.text_spaced(gl, batch, s, x, baseline, em_px, 0.0, max_w, color, weight)
    }

    /// As `text`, with `spacing_px` added after every glyph (letter spacing).
    #[allow(clippy::too_many_arguments)]
    pub fn text_spaced(
        &mut self,
        gl: &Gl,
        batch: &mut Batch,
        s: &str,
        x: f32,
        baseline: f32,
        em_px: f32,
        spacing_px: f32,
        max_w: f32,
        color: Rgba,
        weight: Weight,
    ) -> f32 {
        self.font(weight);
        let fonts = self.fonts[weight as usize].as_ref().expect("loaded above");
        let px = fonts.px_for_em(em_px);
        let line = layout_line(s, px, max_w, fonts);
        let size_key = (px * 2.0).round() as u32;
        let width = line.width + spacing_px * line.glyphs.len().saturating_sub(1) as f32;
        TEXT_LOG.with(|l| {
            if let Some(v) = l.borrow_mut().as_mut() {
                v.push(DrawnText {
                    text: s.to_string(),
                    x,
                    baseline,
                    em_px,
                    width,
                    max_w,
                    truncated: line.truncated,
                });
            }
        });
        // Out of time this frame and this line needs new letters: next frame.
        if self.spent_glyphs >= self.glyph_budget
            && line.glyphs.iter().any(|&(c, _)| !self.glyph_keys.contains_key(&(c, size_key, weight)))
        {
            self.redraw = true;
            return width;
        }
        if self.evict_pending {
            self.evict_glyphs(gl);
        }
        for (n, &(c, gx)) in line.glyphs.iter().enumerate() {
            let key = (c, size_key, weight);
            let frame = self.frame;
            let slot = match self.glyph_keys.get_mut(&key) {
                Some(slot) => {
                    if let Some(g) = slot {
                        g.last = frame;
                    }
                    *slot
                }
                None => {
                    let t = Instant::now();
                    let made = self.make_glyph(gl, c, px, weight);
                    self.spent_glyphs += t.elapsed();
                    match made {
                        Some(slot) => {
                            self.glyph_keys.insert(key, slot);
                            slot
                        }
                        None => {
                            self.redraw = true;
                            None
                        }
                    }
                }
            };
            if let Some(g) = slot {
                let gx = gx + n as f32 * spacing_px;
                batch.glyph(Rect::new(x + gx + g.left, baseline + g.top, g.w, g.h), g.uv, color);
            }
        }
        line.width + spacing_px * line.glyphs.len().saturating_sub(1) as f32
    }

    /// A letter's picture in the atlas. `Some(None)` is a letter with nothing to draw (a space, or
    /// one too big for the atlas); `None` is no room even at the tallest size (this frame only: the
    /// next frame's first letter makes room).
    fn make_glyph(&mut self, gl: &Gl, c: char, px: f32, weight: Weight) -> Option<Option<GlyphSlot>> {
        let fonts = self.fonts[weight as usize].as_ref().expect("loaded above");
        let Some(g) = fonts.raster(c, px) else { return Some(None) };
        let (aw, _) = self.glyphs.packer.size();
        if g.w > aw || g.h > self.glyph_max_h {
            return Some(None);
        }
        let mut uv = self.glyphs.put(gl, g.w, g.h, &g.coverage);
        while uv.is_none() && self.grow_glyphs(gl) {
            uv = self.glyphs.put(gl, g.w, g.h, &g.coverage);
        }
        uv.map(|uv| Some(GlyphSlot { uv, w: g.w as f32, h: g.h as f32, left: g.left, top: g.top, px, last: self.frame }))
    }

    /// The letter atlas is full and may still grow: twice as tall (up to its limit), what it holds
    /// kept where it is. Letters point at texels, so none already queued, remembered or held by a page
    /// that is sliding away needs touching.
    fn grow_glyphs(&mut self, gl: &Gl) -> bool {
        let (w, old_h) = self.glyphs.packer.size();
        if old_h >= self.glyph_max_h {
            return false;
        }
        let new_h = (old_h * 2).min(self.glyph_max_h);
        if let Err(why) = (self.grower)(gl, &mut self.glyphs.tex, Format::R8, w, old_h, new_h) {
            // The old texture is untouched: stay at this size for good, and repack in place when it fills
            // (the same path as at the tallest size), so no letter is ever drawn from a blank picture.
            log::warn!("glyph atlas could not grow {w}x{old_h} -> {w}x{new_h} ({why}); it stays {w}x{old_h} and repacks in place");
            self.glyph_max_h = old_h;
            return false;
        }
        self.glyphs.packer.grow(new_h);
        self.glyphs.full = false;
        log::info!("glyph atlas grown {w}x{old_h} -> {w}x{new_h}");
        true
    }

    /// How full the letter atlas is.
    pub fn glyph_atlas_stats(&self) -> GlyphAtlasStats {
        let size = self.glyphs.packer.size();
        let (mut used, mut n) = (0u64, 0usize);
        for g in self.glyph_keys.values().flatten() {
            used += g.w as u64 * g.h as u64;
            n += 1;
        }
        GlyphAtlasStats { size, letters: n, used_px: used, fill: used as f32 / (size.0 as f32 * size.1 as f32) }
    }

    /// Tests only: how the letter atlas is made taller (a double that reports a failure).
    pub fn set_atlas_grower(&mut self, f: GrowFn) {
        self.grower = f;
    }

    /// Tests only: the tallest the letter atlas may grow.
    pub fn set_glyph_atlas_max_h(&mut self, h: u32) {
        self.glyph_max_h = h.max(self.glyphs.packer.size().1);
    }

    pub fn draw(&mut self, gl: &Gl, batch: &Batch, screen: (i32, i32)) {
        // After a capture the frame is already under way: draw over it.
        self.draw_layer(gl, batch, screen, !self.captured);
    }

    /// Frosted glass: draws what is in `batch` so far, keeps a blurred copy of the strips
    /// `regions` cover, and empties `batch`. `Batch::frost` shapes drawn after this show that
    /// copy under their tint. Call it after the content and before the bars; the next
    /// `draw` carries on over what is already drawn. Never called when glass is off.
    pub fn capture_backdrop(&mut self, gl: &Gl, batch: &mut Batch, screen: (i32, i32), regions: &[Rect]) {
        batch.shift_x(0, self.page_shift);
        self.draw_layer(gl, batch, screen, !self.captured);
        self.captured = true;
        batch.clear();
        let moved: Vec<Rect> = regions.iter().map(|r| Rect::new(r.x + self.page_shift, r.y, r.w, r.h)).collect();
        self.pass.capture_backdrop(gl, screen, &moved, self.frost_radius);
    }

    /// As `capture_backdrop`, for a screen whose content was already drawn straight to the
    /// frame (the reader's pages): what is there is kept, not cleared.
    pub fn capture_backdrop_over(&mut self, gl: &Gl, batch: &mut Batch, screen: (i32, i32), regions: &[Rect]) {
        batch.shift_x(0, self.page_shift);
        self.draw_layer(gl, batch, screen, false);
        self.captured = true;
        batch.clear();
        let moved: Vec<Rect> = regions.iter().map(|r| Rect::new(r.x + self.page_shift, r.y, r.w, r.h)).collect();
        self.pass.capture_backdrop(gl, screen, &moved, self.frost_radius);
    }

    /// `clear: false` draws over what's already there (the gallery's photo).
    ///
    /// Glass: when the batch holds frosted or real glass, everything before the first piece is
    /// drawn, then the strips of the screen the glass covers are copied and blurred once (one
    /// shared capture for all the glass on screen), then the rest is drawn over. Nothing is
    /// captured when there is no glass, which is how glass off costs nothing.
    pub fn draw_layer(&mut self, gl: &Gl, batch: &Batch, screen: (i32, i32), clear: bool) {
        // Lenses and what goes over them are painted after the whole page, before its controls.
        let ordered = batch.in_draw_order();
        let items = ordered.as_deref().unwrap_or(batch.instances());
        // The pointer's glass is found when it goes down and kept until its light has faded.
        if self.press.down && self.press_rect.is_none() {
            self.press_rect = glass_under(items, self.press.at, self.press.max_h);
        } else if !self.press.down && self.press.value <= 0.0005 && (self.press.scale - 1.0).abs() < 0.0005 {
            self.press_rect = None;
        }
        let patched = self.press_rect.and_then(|r| press_patch(items, r, &self.press));
        let items = patched.as_deref().unwrap_or(items);
        let first = if self.captured { None } else { items.iter().position(needs_backdrop) };
        match first {
            None => self.pass.draw(gl, &self.icons.tex, &self.glyphs.tex, items, screen, clear),
            Some(k) => {
                // A header wash (frost) comes before the glass over it: the glass must see the
                // page as washed, so the wash is drawn from its own capture and the glass takes
                // a second one. Without a wash in front there is one capture.
                let g = items[k..].iter().position(|i| is_real_glass(i) && !is_lens(i)).map(|n| n + k).filter(|&g| g > k);
                self.pass.draw(gl, &self.icons.tex, &self.glyphs.tex, &items[..k], screen, clear);
                if let Some(g) = g {
                    let regions = glass_strips(&items[k..g], screen);
                    self.pass.capture_backdrop(gl, screen, &regions, self.frost_radius);
                    self.pass.draw(gl, &self.icons.tex, &self.glyphs.tex, &items[k..g], screen, false);
                    let regions = glass_strips(&items[g..], screen);
                    self.pass.capture_backdrop(gl, screen, &regions, self.frost_radius);
                    self.pass.draw(gl, &self.icons.tex, &self.glyphs.tex, &items[g..], screen, false);
                } else {
                    let regions = glass_strips(&items[k..], screen);
                    self.pass.capture_backdrop(gl, screen, &regions, self.frost_radius);
                    self.pass.draw(gl, &self.icons.tex, &self.glyphs.tex, &items[k..], screen, false);
                }
                self.captured = true;
            }
        }
        if items.is_empty() {
            return;
        }
        if self.last_log.elapsed() >= Duration::from_secs(5) {
            log::info!("draw calls: 1, instances: {}", items.len());
            self.last_log = Instant::now();
        }
    }
}

/// The strips of the screen glass shapes cover, as few as possible (at most four): shapes whose
/// rows overlap share a strip, then the closest are joined until four are left. A shape's
/// shadow is not glass and needs no strip.
pub fn glass_strips(items: &[manga_draw::batch::Instance], screen: (i32, i32)) -> Vec<Rect> {
    let mut strips: Vec<Rect> = Vec::new();
    for i in items.iter().filter(|i| needs_backdrop(i)) {
        let r = Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]);
        if r.x + r.w <= 0.0 || r.y + r.h <= 0.0 || r.x >= screen.0 as f32 || r.y >= screen.1 as f32 {
            continue;
        }
        match strips.iter_mut().find(|s| r.y < s.y + s.h && s.y < r.y + r.h) {
            Some(s) => *s = union(*s, r),
            None => strips.push(r),
        }
    }
    // Rows that grew together may now overlap: join until none do, then down to four.
    loop {
        let mut joined = false;
        'scan: for a in 0..strips.len() {
            for b in a + 1..strips.len() {
                if strips[a].y < strips[b].y + strips[b].h && strips[b].y < strips[a].y + strips[a].h {
                    let u = union(strips[a], strips[b]);
                    strips[a] = u;
                    strips.remove(b);
                    joined = true;
                    break 'scan;
                }
            }
        }
        if !joined {
            break;
        }
    }
    strips.sort_by(|a, b| a.y.total_cmp(&b.y));
    while strips.len() > crate::gpu::MAX_REGIONS {
        // Join the two neighbours with the smallest gap.
        let at = (0..strips.len() - 1).min_by(|&a, &b| gap(strips[a], strips[a + 1]).total_cmp(&gap(strips[b], strips[b + 1]))).unwrap_or(0);
        let u = union(strips[at], strips[at + 1]);
        strips[at] = u;
        strips.remove(at + 1);
    }
    strips
}

/// A glass lens (a control's thumb or knob; see `Batch::glass_lens`).
pub fn is_lens(i: &manga_draw::batch::Instance) -> bool {
    i.params[3] == manga_draw::batch::KIND_GLASS && i.params[2] > 0.5
}

/// Real glass that is not the flat kind: it takes a capture of the page behind it.
pub fn is_real_glass(i: &manga_draw::batch::Instance) -> bool {
    i.params[3] == manga_draw::batch::KIND_GLASS && i.extra[2] < 0.5
}

/// Whether a shape shows the blurred page behind it (frost, or real glass that is not the flat
/// kind). Flat glass (glass off, over a picture) needs no capture.
pub fn needs_backdrop(i: &manga_draw::batch::Instance) -> bool {
    use manga_draw::batch::{KIND_FROST, KIND_GLASS};
    i.params[3] == KIND_FROST || (i.params[3] == KIND_GLASS && i.extra[2] < 0.5)
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let (x1, y1) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

fn gap(a: Rect, b: Rect) -> f32 {
    (b.y - (a.y + a.h)).max(0.0)
}

#[cfg(test)]
mod press_tests {
    use super::*;
    use manga_draw::batch::{Batch, KIND_GLASS};
    use manga_draw::glass::Live;

    fn glass_batch() -> Batch {
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 400.0, 800.0), manga_draw::Rgba::hex(0x101010), 0.0);
        b.glass(Rect::new(20.0, 20.0, 120.0, 60.0), 30.0, [0.1, 0.1, 0.1, 0.5], true, 1.0, Live::default());
        b.glass(Rect::new(20.0, 600.0, 360.0, 300.0), 30.0, [0.1, 0.1, 0.1, 0.5], true, 1.0, Live::default());
        b
    }

    #[test]
    fn the_pointer_finds_small_glass_and_not_a_big_menu() {
        let b = glass_batch();
        assert_eq!(glass_under(b.instances(), (50.0, 40.0), 200.0), Some([20.0, 20.0, 120.0, 60.0]));
        assert_eq!(glass_under(b.instances(), (50.0, 700.0), 200.0), None, "a menu is taller than a button");
        assert_eq!(glass_under(b.instances(), (300.0, 400.0), 200.0), None, "the page is not glass");
    }

    #[test]
    fn a_press_lights_and_grows_only_the_pressed_glass() {
        let b = glass_batch();
        let rect = [20.0, 20.0, 120.0, 60.0];
        let press = GlassPress { down: true, at: (50.0, 40.0), value: 0.8, scale: 1.027, max_h: 200.0 };
        let out = press_patch(b.instances(), rect, &press).unwrap();
        let (old, new) = (&b.instances()[1], &out[1]);
        assert_eq!(new.params[3], KIND_GLASS);
        assert!((new.uv[2] - 0.8).abs() < 1e-6 && (new.extra[0] - 30.0).abs() < 1e-4 && (new.extra[1] - 20.0).abs() < 1e-4);
        assert!((new.rect[2] / old.rect[2] - 1.027).abs() < 1e-4);
        // Grown about its middle.
        assert!(((new.rect[0] + new.rect[2] * 0.5) - 80.0).abs() < 1e-3);
        assert_eq!(out[2], b.instances()[2]);
        assert_eq!(out[0], b.instances()[0]);
    }

    #[test]
    fn at_rest_nothing_is_copied() {
        let b = glass_batch();
        let press = GlassPress { scale: 1.0, ..GlassPress::default() };
        assert!(press_patch(b.instances(), [20.0, 20.0, 120.0, 60.0], &press).is_none());
    }
}

#[cfg(all(test, feature = "wgpu"))]
mod text_log_tests {
    use super::*;

    #[test]
    fn a_normal_run_records_no_words_and_a_logged_run_records_them_with_their_places() {
        let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        r.load_fonts();
        let mut b = Batch::new();
        text_log_stop();
        r.text(&gl, &mut b, "Library", 10.0, 40.0, 16.0, 300.0, Rgba::hex(0xffffff), Weight::Regular);
        assert!(text_log_take().is_empty(), "nothing is kept unless asked");
        text_log_start();
        let w = r.text(&gl, &mut b, "Library", 10.0, 40.0, 16.0, 300.0, Rgba::hex(0xffffff), Weight::Regular);
        text_log_mark();
        r.text(&gl, &mut b, "Sheet", 10.0, 80.0, 16.0, 300.0, Rgba::hex(0xffffff), Weight::Regular);
        assert_eq!(text_log_overlay_from(), Some(1), "lines after the mark are the overlay's");
        let got = text_log_take();
        assert_eq!(got.len(), 2);
        assert_eq!(text_log_overlay_from(), None);
        assert_eq!((got[0].text.as_str(), got[0].x, got[0].baseline, got[0].width), ("Library", 10.0, 40.0, w));
        assert!(text_log_take().is_empty(), "taking empties it");
        text_log_stop();
        r.text(&gl, &mut b, "More", 10.0, 40.0, 16.0, 300.0, Rgba::hex(0xffffff), Weight::Regular);
        assert!(text_log_take().is_empty(), "stopped means nothing is kept");
    }
}
