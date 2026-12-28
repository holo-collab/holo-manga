//! Lazy-loaded Serif, Italic, Bold-Italic, and Monospace fonts for the Light Novel reader.
//!
//! Zero font files are opened or memory-mapped until a novel page is first measured or drawn,
//! keeping startup RAM and time identical for Manga and Anime users. Upright `SansRegular` and
//! `SansBold` delegate directly to `Renderer::measure` / `Renderer::text` to share the UI glyph
//! cache; all other styles rasterize through `ab_glyph` (with synthetic italic shear when falling
//! back to an upright font) into `Renderer::mask` under a dedicated high-bit namespace so every
//! glyph still renders inside the same single-draw-call atlas.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont, VariableFont, point};
use manga_draw::batch::Batch;
use manga_draw::{Rgba};

use crate::fonts::Weight;
use crate::gpu::Gl;
use crate::render::Renderer;

const MASK_NS: u64 = 0x4E56_4C00_0000_0000;
const SYNTH_SHEAR: f32 = 0.21;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NovelFace {
    SansRegular = 0,
    SansBold = 1,
    SansItalic = 2,
    SansBoldItalic = 3,
    SerifRegular = 4,
    SerifBold = 5,
    SerifItalic = 6,
    SerifBoldItalic = 7,
    MonoRegular = 8,
    MonoBold = 9,
}

impl NovelFace {
    pub fn pick(serif: bool, bold: bool, italic: bool, code: bool) -> Self {
        if code {
            return if bold { Self::MonoBold } else { Self::MonoRegular };
        }
        match (serif, bold, italic) {
            (false, false, false) => Self::SansRegular,
            (false, true, false) => Self::SansBold,
            (false, false, true) => Self::SansItalic,
            (false, true, true) => Self::SansBoldItalic,
            (true, false, false) => Self::SerifRegular,
            (true, true, false) => Self::SerifBold,
            (true, false, true) => Self::SerifItalic,
            (true, true, true) => Self::SerifBoldItalic,
        }
    }

    pub fn is_italic(self) -> bool {
        matches!(
            self,
            Self::SansItalic | Self::SansBoldItalic | Self::SerifItalic | Self::SerifBoldItalic
        )
    }

    fn wght(self) -> f32 {
        match self {
            Self::SansBold
            | Self::SansBoldItalic
            | Self::SerifBold
            | Self::SerifBoldItalic
            | Self::MonoBold => 700.0,
            _ => 400.0,
        }
    }

    fn idx(self) -> usize {
        self as usize
    }
}

struct FaceFont {
    font: FontRef<'static>,
    /// True when this font file is already truly italic/oblique (no synthetic shear needed).
    native_italic: bool,
    em_ratio: f32,
    upm: f32,
}

struct NovelFontChain {
    fonts: Vec<FaceFont>,
    /// Immutable O(1) lock-free lookup table for ASCII characters (`0..128`).
    ascii: [Option<(usize, GlyphId, f32)>; 128],
    lookup: Mutex<HashMap<char, Option<(usize, GlyphId, f32)>>>,
    metrics: Mutex<HashMap<(usize, u16, u32), Option<(u32, u32, f32, f32)>>>,
}

/// Render-thread lock-free cache for `(mask_key, w, h, left, top)` so 60/120 Hz Serif scroll
/// frames perform ZERO mutex locks and ZERO FNV hashes per character.
struct ThreadGlyphCache {
    active_face: Option<NovelFace>,
    active_px_q4: u32,
    /// `None` = not yet populated; `Some(None)` = whitespace/empty glyph; `Some(Some(...))` = hit.
    ascii: [Option<Option<(u64, u32, u32, f32, f32)>>; 128],
    /// Bounded non-ASCII cache (curly quotes, em-dashes, accented letters, CJK).
    extra: HashMap<(NovelFace, usize, u16, u32), Option<(u64, u32, u32, f32, f32)>>,
}

impl Default for ThreadGlyphCache {
    fn default() -> Self {
        Self {
            active_face: None,
            active_px_q4: 0,
            ascii: [None; 128],
            extra: HashMap::new(),
        }
    }
}

thread_local! {
    static GLYPH_CACHE: RefCell<ThreadGlyphCache> = RefCell::new(ThreadGlyphCache::default());
}

impl NovelFontChain {
    #[inline]
    fn resolve(&self, c: char) -> Option<(usize, GlyphId, f32)> {
        if c.is_ascii() {
            return self.ascii[c as usize];
        }
        if let Ok(map) = self.lookup.lock() {
            if let Some(&hit) = map.get(&c) {
                return hit;
            }
        }
        let found = self.fonts.iter().enumerate().find_map(|(idx, slot)| {
            let id = slot.font.glyph_id(c);
            (id.0 != 0).then(|| {
                let adv_per_em = slot.font.h_advance_unscaled(id) / slot.upm;
                (idx, id, adv_per_em)
            })
        });
        if let Ok(mut map) = self.lookup.lock() {
            if map.len() > 8192 {
                map.clear();
            }
            map.insert(c, found);
        }
        found
    }

    #[inline]
    fn kern(&self, prev: Option<(usize, GlyphId)>, font_idx: usize, gid: GlyphId, em_px: f32) -> f32 {
        let Some((pidx, pgid)) = prev else { return 0.0 };
        if pidx != font_idx {
            return 0.0;
        }
        let Some(slot) = self.fonts.get(font_idx) else { return 0.0 };
        (slot.font.kern_unscaled(pgid, gid) / slot.upm) * em_px
    }

    fn measure(&self, text: &str, em_px: f32) -> f32 {
        let mut total = 0.0f32;
        let mut prev: Option<(usize, GlyphId)> = None;
        for ch in text.chars() {
            if ch == '\n' || ch == '\r' {
                prev = None;
                continue;
            }
            if let Some((fi, gid, adv_per_em)) = self.resolve(ch) {
                total += self.kern(prev, fi, gid, em_px) + adv_per_em * em_px;
                prev = Some((fi, gid));
            } else {
                total += em_px * 0.5;
                prev = None;
            }
        }
        total
    }

    fn glyph_box(&self, face: NovelFace, font_idx: usize, gid: GlyphId, px_q4: u32) -> Option<(u32, u32, f32, f32)> {
        let mkey = (font_idx, gid.0, px_q4);
        if let Ok(map) = self.metrics.lock() {
            if let Some(&hit) = map.get(&mkey) {
                return hit;
            }
        }
        let em_px = px_q4 as f32 / 4.0;
        let slot = self.fonts.get(font_idx)?;
        let shear = face.is_italic() && !slot.native_italic;
        let px_scale = PxScale::from((em_px * slot.em_ratio).max(1.0));
        let scaled = slot.font.as_scaled(px_scale);
        let glyph = gid.with_scale_and_position(px_scale, point(0.0, 0.0));
        let res = scaled.outline_glyph(glyph).and_then(|outline| {
            let bounds = outline.px_bounds();
            let bw = bounds.width().ceil().max(0.0) as u32;
            let bh = bounds.height().ceil().max(0.0) as u32;
            if bw == 0 || bh == 0 {
                return None;
            }
            if !shear {
                Some((bw, bh, bounds.min.x, bounds.min.y))
            } else {
                let y_top = bounds.min.y;
                let y_bot = bounds.min.y + bh as f32;
                let dx0 = (-y_top * SYNTH_SHEAR).min(-y_bot * SYNTH_SHEAR);
                let dx1 = (-y_top * SYNTH_SHEAR).max(-y_bot * SYNTH_SHEAR);
                let out_min_x = (bounds.min.x + dx0).floor();
                let out_max_x = (bounds.min.x + bw as f32 + dx1).ceil();
                let ow = (out_max_x - out_min_x).max(1.0) as u32;
                Some((ow, bh, out_min_x, bounds.min.y))
            }
        });
        if let Ok(mut map) = self.metrics.lock() {
            if map.len() > 8192 {
                map.clear();
            }
            map.insert(mkey, res);
        }
        res
    }

    fn rasterize(&self, face: NovelFace, font_idx: usize, gid: GlyphId, em_px: f32) -> Option<(u32, u32, f32, f32, Vec<u8>)> {
        let slot = self.fonts.get(font_idx)?;
        let shear = face.is_italic() && !slot.native_italic;
        let px_scale = PxScale::from((em_px * slot.em_ratio).max(1.0));
        let scaled = slot.font.as_scaled(px_scale);
        let glyph = gid.with_scale_and_position(px_scale, point(0.0, 0.0));
        let outline = scaled.outline_glyph(glyph)?;
        let bounds = outline.px_bounds();
        let bw = bounds.width().ceil().max(0.0) as u32;
        let bh = bounds.height().ceil().max(0.0) as u32;
        if bw == 0 || bh == 0 {
            return None;
        }
        let mut raw = vec![0u8; (bw * bh) as usize];
        outline.draw(|px, py, cov| {
            if px < bw && py < bh {
                raw[(py * bw + px) as usize] = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        if !shear {
            return Some((bw, bh, bounds.min.x, bounds.min.y, raw));
        }
        Some(shear_bitmap(bw, bh, bounds.min.x, bounds.min.y, &raw, SYNTH_SHEAR))
    }
}

/// Applies horizontal italic shear around the baseline (`y = 0`): pixels above the baseline
/// (`y < 0`) lean right by `-y * shear`. Pure safe Rust with bilinear filtering.
pub fn shear_bitmap(
    bw: u32,
    bh: u32,
    min_x: f32,
    min_y: f32,
    src: &[u8],
    shear: f32,
) -> (u32, u32, f32, f32, Vec<u8>) {
    if bw == 0 || bh == 0 || shear.abs() < 1e-4 {
        return (bw, bh, min_x, min_y, src.to_vec());
    }
    let y_top = min_y;
    let y_bot = min_y + bh as f32;
    let dx0 = (-y_top * shear).min(-y_bot * shear);
    let dx1 = (-y_top * shear).max(-y_bot * shear);
    let out_min_x = (min_x + dx0).floor();
    let out_max_x = (min_x + bw as f32 + dx1).ceil();
    let ow = (out_max_x - out_min_x).max(1.0) as u32;
    let oh = bh;
    let mut dst = vec![0u8; (ow * oh) as usize];

    let sample = |sx: f32, sy: i32| -> f32 {
        if sy < 0 || sy >= bh as i32 || sx < -1.0 || sx > bw as f32 {
            return 0.0;
        }
        let x0 = sx.floor() as i32;
        let fx = sx - x0 as f32;
        let get = |xi: i32| -> f32 {
            if xi < 0 || xi >= bw as i32 {
                0.0
            } else {
                src[(sy as u32 * bw + xi as u32) as usize] as f32
            }
        };
        get(x0) * (1.0 - fx) + get(x0 + 1) * fx
    };

    for dy in 0..oh {
        let y_rel = min_y + dy as f32 + 0.5;
        let row_off = (dy * ow) as usize;
        for dx in 0..ow {
            let x_rel = out_min_x + dx as f32 + 0.5;
            let sx = x_rel + y_rel * shear - min_x - 0.5;
            let v = sample(sx, dy as i32);
            if v > 0.5 {
                dst[row_off + dx as usize] = v.clamp(0.0, 255.0).round() as u8;
            }
        }
    }
    (ow, oh, out_min_x, min_y, dst)
}

fn font_dirs() -> Vec<PathBuf> {
    #[cfg(target_os = "android")]
    return vec![PathBuf::from("/system/fonts")];
    #[cfg(not(target_os = "android"))]
    {
        let mut dirs = Vec::new();
        if let Some(d) = std::env::var_os("HOLO_FONT_DIR") {
            dirs.push(PathBuf::from(d));
        }
        if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("fonts"))) {
            dirs.push(d);
        }
        if cfg!(windows) {
            for var in ["LOCALAPPDATA", "WINDIR"] {
                if let Some(v) = std::env::var_os(var) {
                    let base = PathBuf::from(v);
                    dirs.push(if var == "WINDIR" {
                        base.join("Fonts")
                    } else {
                        base.join("Microsoft/Windows/Fonts")
                    });
                }
            }
        } else if cfg!(target_os = "macos") {
            if let Some(h) = std::env::var_os("HOME") {
                dirs.push(PathBuf::from(h).join("Library/Fonts"));
            }
            dirs.push(PathBuf::from("/Library/Fonts"));
            dirs.push(PathBuf::from("/System/Library/Fonts"));
        } else if cfg!(target_os = "ios") {
            let root = std::env::var_os("SIMULATOR_RUNTIME_ROOT")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"));
            dirs.push(root.join("System/Library/Fonts/AppFonts"));
            dirs.push(root.join("System/Library/Fonts/WebFonts"));
            dirs.push(root.join("System/Library/Fonts/CoreUI"));
            dirs.push(root.join("System/Library/Fonts/Core"));
            dirs.push(root.join("System/Library/Fonts/LanguageSupport"));
        } else {
            if let Some(h) = std::env::var_os("HOME") {
                dirs.push(PathBuf::from(&h).join(".local/share/fonts"));
                dirs.push(PathBuf::from(&h).join(".fonts"));
            }
            dirs.push(PathBuf::from("/usr/local/share/fonts"));
            dirs.push(PathBuf::from("/usr/share/fonts"));
        }
        dirs
    }
}

#[cfg_attr(target_os = "android", allow(dead_code))]
fn index_dirs(dirs: &[PathBuf]) -> HashMap<String, PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut HashMap<String, PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                if depth < 4 {
                    walk(&p, depth + 1, out);
                }
            } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                out.entry(name.to_lowercase()).or_insert(p);
            }
        }
    }
    let mut out = HashMap::new();
    for d in dirs {
        walk(d, 0, &mut out);
    }
    out
}

fn find(name: &str) -> Option<PathBuf> {
    static INDEX: OnceLock<HashMap<String, PathBuf>> = OnceLock::new();
    #[cfg(target_os = "android")]
    {
        let _ = &INDEX;
        let p = font_dirs()[0].join(name);
        return p.exists().then_some(p);
    }
    #[cfg(not(target_os = "android"))]
    INDEX.get_or_init(|| index_dirs(&font_dirs())).get(&name.to_lowercase()).cloned()
}

fn map_font(name: &str) -> Option<&'static [u8]> {
    static MAPS: Mutex<Vec<(&'static str, &'static [u8])>> = Mutex::new(Vec::new());
    let mut maps = MAPS.lock().unwrap();
    if let Some(&(_, b)) = maps.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Some(b);
    }
    let path = find(name)?;
    let file = std::fs::File::open(path).ok()?;
    // Safety: system font files are read-only and never modified while the app runs.
    let mmap = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    let bytes: &'static [u8] = &Box::leak(Box::new(mmap))[..];
    let leaked_name: &'static str = Box::leak(name.to_string().into_boxed_str());
    maps.push((leaked_name, bytes));
    Some(bytes)
}

const CJK_FALLBACK: &[(&str, u32, bool)] = &[
    ("NotoSansCJK-Regular.ttc", 0, false),
    ("NotoSansCJK-VF.ttc", 0, false),
    ("NotoSansJP-Regular.ttf", 0, false),
    ("NotoSansSC-Regular.ttf", 0, false),
    ("PingFang.ttc", 0, false),
    ("HiraginoKakuGothic.ttc", 0, false),
    ("YuGothR.ttc", 0, false),
    ("msyh.ttc", 0, false),
    ("DroidSansFallbackFull.ttf", 0, false),
    ("DroidSansFallback.ttf", 0, false),
    ("FreeSans.ttf", 0, false),
];

fn candidates(face: NovelFace) -> Vec<(&'static str, u32, bool)> {
    let mut list: Vec<(&'static str, u32, bool)> = match face {
        NovelFace::SansRegular => vec![
            ("Roboto-Regular.ttf", 0, false),
            ("NotoSans-Regular.ttf", 0, false),
            ("segoeui.ttf", 0, false),
            ("DejaVuSans.ttf", 0, false),
            ("SFNS.ttf", 0, false),
        ],
        NovelFace::SansBold => vec![
            ("Roboto-Bold.ttf", 0, false),
            ("NotoSans-Bold.ttf", 0, false),
            ("segoeuib.ttf", 0, false),
            ("DejaVuSans-Bold.ttf", 0, false),
            ("SFNS.ttf", 0, false),
        ],
        NovelFace::SansItalic => vec![
            ("Roboto-Italic.ttf", 0, true),
            ("NotoSans-Italic.ttf", 0, true),
            ("segoeuii.ttf", 0, true),
            ("DejaVuSans-Oblique.ttf", 0, true),
            ("LiberationSans-Italic.ttf", 0, true),
            ("SFNSItalic.ttf", 0, true),
            // Upright fallbacks (will receive synthetic italic shear).
            ("Roboto-Regular.ttf", 0, false),
            ("NotoSans-Regular.ttf", 0, false),
            ("segoeui.ttf", 0, false),
            ("DejaVuSans.ttf", 0, false),
            ("SFNS.ttf", 0, false),
        ],
        NovelFace::SansBoldItalic => vec![
            ("Roboto-BoldItalic.ttf", 0, true),
            ("NotoSans-BoldItalic.ttf", 0, true),
            ("segoeuiz.ttf", 0, true),
            ("DejaVuSans-BoldOblique.ttf", 0, true),
            ("LiberationSans-BoldItalic.ttf", 0, true),
            ("SFNSItalic.ttf", 0, true),
            ("Roboto-Bold.ttf", 0, false),
            ("NotoSans-Bold.ttf", 0, false),
            ("segoeuib.ttf", 0, false),
            ("DejaVuSans-Bold.ttf", 0, false),
            ("SFNS.ttf", 0, false),
        ],
        NovelFace::SerifRegular => vec![
            ("NotoSerif-Regular.ttf", 0, false),
            // Apple Books' flagship reading serif (static TTC on iOS AppFonts & macOS Supplemental).
            ("Charter.ttc", 0, false),
            // Matthew Carter's screen-reading serif (iOS WebFonts, macOS Supplemental, Windows).
            ("Georgia.ttf", 0, false),
            ("georgia.ttf", 0, false),
            ("IowanOldStyle.ttc", 0, false),
            ("Iowan Old Style.ttc", 0, false),
            ("TimesNewRoman.ttf", 0, false),
            ("Times.ttc", 0, false),
            ("Times New Roman.ttf", 0, false),
            ("times.ttf", 0, false),
            ("LiberationSerif-Regular.ttf", 0, false),
            ("DejaVuSerif.ttf", 0, false),
            ("DroidSerif-Regular.ttf", 0, false),
            ("NewYork.ttf", 0, false),
            ("NotoSans-Regular.ttf", 0, false),
            ("Roboto-Regular.ttf", 0, false),
            ("DejaVuSans.ttf", 0, false),
        ],
        NovelFace::SerifBold => vec![
            ("NotoSerif-Bold.ttf", 0, false),
            ("Charter.ttc", 3, false),
            ("GeorgiaBold.ttf", 0, false),
            ("Georgia Bold.ttf", 0, false),
            ("georgiab.ttf", 0, false),
            ("IowanOldStyle.ttc", 1, false),
            ("Iowan Old Style.ttc", 1, false),
            ("TimesNewRomanBold.ttf", 0, false),
            ("Times.ttc", 1, false),
            ("Times New Roman Bold.ttf", 0, false),
            ("timesbd.ttf", 0, false),
            ("LiberationSerif-Bold.ttf", 0, false),
            ("DejaVuSerif-Bold.ttf", 0, false),
            ("DroidSerif-Bold.ttf", 0, false),
            ("NewYork.ttf", 0, false),
            ("NotoSerif-Regular.ttf", 0, false),
            ("Charter.ttc", 0, false),
            ("Georgia.ttf", 0, false),
            ("DejaVuSerif.ttf", 0, false),
            ("NotoSans-Bold.ttf", 0, false),
            ("Roboto-Bold.ttf", 0, false),
        ],
        NovelFace::SerifItalic => vec![
            ("NotoSerif-Italic.ttf", 0, true),
            ("Charter.ttc", 1, true),
            ("GeorgiaItalic.ttf", 0, true),
            ("Georgia Italic.ttf", 0, true),
            ("georgiai.ttf", 0, true),
            ("IowanOldStyle.ttc", 3, true),
            ("Iowan Old Style.ttc", 3, true),
            ("TimesNewRomanItalic.ttf", 0, true),
            ("Times.ttc", 2, true),
            ("Times New Roman Italic.ttf", 0, true),
            ("timesi.ttf", 0, true),
            ("LiberationSerif-Italic.ttf", 0, true),
            ("DejaVuSerif-Italic.ttf", 0, true),
            ("DroidSerif-Italic.ttf", 0, true),
            ("NewYorkItalic.ttf", 0, true),
            // Upright fallbacks (synthetic italic shear).
            ("NotoSerif-Regular.ttf", 0, false),
            ("Charter.ttc", 0, false),
            ("Georgia.ttf", 0, false),
            ("georgia.ttf", 0, false),
            ("LiberationSerif-Regular.ttf", 0, false),
            ("DejaVuSerif.ttf", 0, false),
            ("DroidSerif-Regular.ttf", 0, false),
            ("NotoSans-Regular.ttf", 0, false),
            ("Roboto-Regular.ttf", 0, false),
        ],
        NovelFace::SerifBoldItalic => vec![
            ("NotoSerif-BoldItalic.ttf", 0, true),
            ("Charter.ttc", 2, true),
            ("GeorgiaBoldItalic.ttf", 0, true),
            ("Georgia Bold Italic.ttf", 0, true),
            ("georgiaz.ttf", 0, true),
            ("IowanOldStyle.ttc", 2, true),
            ("Iowan Old Style.ttc", 2, true),
            ("TimesNewRomanBoldItalic.ttf", 0, true),
            ("Times.ttc", 3, true),
            ("Times New Roman Bold Italic.ttf", 0, true),
            ("timesbi.ttf", 0, true),
            ("LiberationSerif-BoldItalic.ttf", 0, true),
            ("DejaVuSerif-BoldItalic.ttf", 0, true),
            ("DroidSerif-BoldItalic.ttf", 0, true),
            ("NewYorkItalic.ttf", 0, true),
            ("NotoSerif-Bold.ttf", 0, false),
            ("Charter.ttc", 3, false),
            ("GeorgiaBold.ttf", 0, false),
            ("LiberationSerif-Bold.ttf", 0, false),
            ("DejaVuSerif-Bold.ttf", 0, false),
            ("DroidSerif-Bold.ttf", 0, false),
            ("NotoSerif-Regular.ttf", 0, false),
            ("DejaVuSerif.ttf", 0, false),
            ("NotoSans-Bold.ttf", 0, false),
            ("Roboto-Bold.ttf", 0, false),
        ],
        NovelFace::MonoRegular => vec![
            ("RobotoMono-Regular.ttf", 0, false),
            ("NotoSansMono-Regular.ttf", 0, false),
            ("JetBrainsMono-Regular.ttf", 0, false),
            ("Consolas.ttf", 0, false),
            ("consola.ttf", 0, false),
            ("Menlo.ttc", 0, false),
            ("CourierNew.ttf", 0, false),
            ("Courier.ttc", 0, false),
            ("LiberationMono-Regular.ttf", 0, false),
            ("DejaVuSansMono.ttf", 0, false),
            ("DroidSansMono.ttf", 0, false),
        ],
        NovelFace::MonoBold => vec![
            ("RobotoMono-Bold.ttf", 0, false),
            ("NotoSansMono-Bold.ttf", 0, false),
            ("JetBrainsMono-Bold.ttf", 0, false),
            ("Consolas Bold.ttf", 0, false),
            ("consolab.ttf", 0, false),
            ("Menlo.ttc", 1, false),
            ("CourierNewBold.ttf", 0, false),
            ("Courier.ttc", 1, false),
            ("LiberationMono-Bold.ttf", 0, false),
            ("DejaVuSansMono-Bold.ttf", 0, false),
            ("DroidSansMono.ttf", 0, false),
            ("DejaVuSansMono.ttf", 0, false),
        ],
    };
    list.extend_from_slice(CJK_FALLBACK);
    list
}

fn load_chain(face: NovelFace) -> NovelFontChain {
    let wght = face.wght();
    let mut fonts = Vec::new();
    let mut names = Vec::new();
    for (name, index, native_italic) in candidates(face) {
        let Some(bytes) = map_font(name) else { continue };
        let Ok(mut f) = FontRef::try_from_slice_and_index(bytes, index) else {
            continue;
        };
        f.set_variation(b"wght", wght);
        // Pin optical size to body reading size (14pt) so variable serifs like Apple's NewYork
        // (whose default `opsz` is 256pt display!) never render hairline strokes.
        f.set_variation(b"opsz", 14.0);
        let upm = f.units_per_em().unwrap_or(1000.0).max(1.0);
        let em_ratio = if f.height_unscaled() > 0.0 { f.height_unscaled() / upm } else { 1.0 };
        fonts.push(FaceFont {
            font: f,
            native_italic,
            em_ratio,
            upm,
        });
        names.push(name);
    }
    if names.is_empty() {
        log::warn!("novel_fonts ({face:?}): no matching system font found");
    } else {
        log::info!("novel_fonts ({face:?}): lazy-loaded {names:?}");
    }
    let mut ascii = [None; 128];
    for b in 0u8..128 {
        let c = b as char;
        ascii[b as usize] = fonts.iter().enumerate().find_map(|(idx, slot)| {
            let id = slot.font.glyph_id(c);
            (id.0 != 0).then(|| {
                let adv_per_em = slot.font.h_advance_unscaled(id) / slot.upm;
                (idx, id, adv_per_em)
            })
        });
    }
    NovelFontChain {
        fonts,
        ascii,
        lookup: Mutex::new(HashMap::new()),
        metrics: Mutex::new(HashMap::new()),
    }
}

fn chain(face: NovelFace) -> &'static NovelFontChain {
    static CHAINS: [OnceLock<NovelFontChain>; 10] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    CHAINS[face.idx()].get_or_init(|| load_chain(face))
}

#[inline]
fn glyph_mask_key(face: NovelFace, font_idx: usize, gid: GlyphId, px_q4: u32, shear: bool) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, b: u8| {
        *h = (*h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    };
    mix(&mut h, face as u8);
    for b in (font_idx as u32).to_le_bytes() {
        mix(&mut h, b);
    }
    for b in gid.0.to_le_bytes() {
        mix(&mut h, b);
    }
    for b in px_q4.to_le_bytes() {
        mix(&mut h, b);
    }
    mix(&mut h, u8::from(shear));
    MASK_NS | (h & 0x00FF_FFFF_FFFF_FFFF)
}

/// Measures text width in pixels for the given `NovelFace`.
/// Upright Sans faces delegate directly to `Renderer::measure` with zero extra font loading.
pub fn measure_text(r: &mut Renderer, text: &str, em_px: f32, face: NovelFace) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    match face {
        NovelFace::SansRegular => r.measure(text, em_px, f32::MAX, Weight::Regular),
        NovelFace::SansBold => r.measure(text, em_px, f32::MAX, Weight::Bold),
        _ => chain(face).measure(text, em_px),
    }
}

/// Draws text in pixels at `(x, baseline)` and returns its advance width.
/// Upright Sans faces delegate directly to `Renderer::text`; Serif/Italic/Mono rasterize lazily
/// into `Renderer::mask` inside the same single-draw-call glyph atlas.
#[allow(clippy::too_many_arguments)]
pub fn draw_text(
    gl: &Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    text: &str,
    x: f32,
    baseline: f32,
    em_px: f32,
    color: Rgba,
    face: NovelFace,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    match face {
        NovelFace::SansRegular => r.text(gl, batch, text, x, baseline, em_px, f32::MAX, color, Weight::Regular),
        NovelFace::SansBold => r.text(gl, batch, text, x, baseline, em_px, f32::MAX, color, Weight::Bold),
        _ => {
            let c = chain(face);
            let px_q4 = (em_px.max(1.0) * 4.0).round() as u32;
            let draw_em = px_q4 as f32 / 4.0;
            let mut pen_x = x;
            let mut prev: Option<(usize, GlyphId)> = None;
            GLYPH_CACHE.with(|cell| {
                let mut cache = cell.borrow_mut();
                if cache.active_face != Some(face) || cache.active_px_q4 != px_q4 {
                    cache.active_face = Some(face);
                    cache.active_px_q4 = px_q4;
                    cache.ascii = [None; 128];
                }
                for ch in text.chars() {
                    if ch == '\n' || ch == '\r' {
                        prev = None;
                        continue;
                    }
                    let Some((font_idx, gid, adv_per_em)) = c.resolve(ch) else {
                        pen_x += em_px * 0.5;
                        prev = None;
                        continue;
                    };
                    pen_x += c.kern(prev, font_idx, gid, em_px);
                    prev = Some((font_idx, gid));
                    if !ch.is_whitespace() {
                        let entry = if ch.is_ascii() {
                            let idx = ch as usize;
                            if let Some(hit) = cache.ascii[idx] {
                                hit
                            } else {
                                let slot = &c.fonts[font_idx];
                                let shear = face.is_italic() && !slot.native_italic;
                                let computed = c.glyph_box(face, font_idx, gid, px_q4).map(|(w, h, left, top)| {
                                    (glyph_mask_key(face, font_idx, gid, px_q4, shear), w, h, left, top)
                                });
                                cache.ascii[idx] = Some(computed);
                                computed
                            }
                        } else {
                            let ekey = (face, font_idx, gid.0, px_q4);
                            if let Some(&hit) = cache.extra.get(&ekey) {
                                hit
                            } else {
                                let slot = &c.fonts[font_idx];
                                let shear = face.is_italic() && !slot.native_italic;
                                let computed = c.glyph_box(face, font_idx, gid, px_q4).map(|(w, h, left, top)| {
                                    (glyph_mask_key(face, font_idx, gid, px_q4, shear), w, h, left, top)
                                });
                                if cache.extra.len() >= 1024 {
                                    cache.extra.clear();
                                }
                                cache.extra.insert(ekey, computed);
                                computed
                            }
                        };
                        if let Some((key, w, h, left, top)) = entry {
                            let gx = (pen_x + left).round();
                            let gy = (baseline + top).round();
                            r.mask(gl, batch, key, w, h, gx, gy, color, || {
                                c.rasterize(face, font_idx, gid, draw_em)
                                    .map(|(_, _, _, _, cov)| cov)
                                    .unwrap_or_else(|| vec![0u8; (w * h) as usize])
                            });
                        }
                    }
                    pen_x += adv_per_em * em_px;
                }
            });
            pen_x - x
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_pick_maps_styles_cleanly() {
        assert_eq!(NovelFace::pick(false, false, false, false), NovelFace::SansRegular);
        assert_eq!(NovelFace::pick(false, true, false, false), NovelFace::SansBold);
        assert_eq!(NovelFace::pick(false, false, true, false), NovelFace::SansItalic);
        assert_eq!(NovelFace::pick(false, true, true, false), NovelFace::SansBoldItalic);
        assert_eq!(NovelFace::pick(true, false, false, false), NovelFace::SerifRegular);
        assert_eq!(NovelFace::pick(true, true, false, false), NovelFace::SerifBold);
        assert_eq!(NovelFace::pick(true, false, true, false), NovelFace::SerifItalic);
        assert_eq!(NovelFace::pick(true, true, true, false), NovelFace::SerifBoldItalic);
        assert_eq!(NovelFace::pick(true, false, false, true), NovelFace::MonoRegular);
        assert_eq!(NovelFace::pick(false, true, true, true), NovelFace::MonoBold);
    }

    #[test]
    fn lazy_serif_italic_mono_chains_advance_and_rasterize() {
        for face in [
            NovelFace::SerifRegular,
            NovelFace::SerifBold,
            NovelFace::SerifItalic,
            NovelFace::SerifBoldItalic,
            NovelFace::MonoRegular,
        ] {
            let c = chain(face);
            let adv = c.measure("H", 18.0);
            assert!(adv > 0.0, "{face:?} advance should be > 0, got {adv}");
            if let Some((fi, gid, _)) = c.resolve('H') {
                let bmp = c.rasterize(face, fi, gid, 18.0).expect("rasterize H");
                assert!(bmp.0 > 0 && bmp.1 > 0 && bmp.4.iter().any(|&v| v > 0));
            }
        }
    }

    #[test]
    fn synthetic_italic_shear_expands_and_leans_top_right() {
        // 4x10 vertical bar placed above the baseline (min_y = -10.0).
        let (bw, bh) = (2u32, 10u32);
        let src = vec![255u8; (bw * bh) as usize];
        let (ow, oh, out_min_x, out_min_y, dst) = shear_bitmap(bw, bh, 0.0, -10.0, &src, 0.21);
        assert_eq!(oh, bh);
        assert_eq!(out_min_y, -10.0);
        assert!(ow > bw, "sheared bitmap should widen");
        assert!(dst.iter().any(|&v| v > 0));
        // Top row centroid must lie further right than bottom row centroid.
        let centroid = |row: u32| -> f32 {
            let mut sum = 0.0;
            let mut wt = 0.0;
            for x in 0..ow {
                let v = dst[(row * ow + x) as usize] as f32;
                sum += (out_min_x + x as f32) * v;
                wt += v;
            }
            sum / wt.max(1.0)
        };
        assert!(centroid(0) > centroid(bh - 1) + 1.0);
    }
}
