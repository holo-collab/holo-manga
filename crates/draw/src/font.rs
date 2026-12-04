//! A chain of fonts: each character comes from the first font that has it.
//! Glyphs are rasterised one at a time, when first needed.

use std::cell::RefCell;
use std::collections::HashMap;

use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont, point};

use crate::text::GlyphMetrics;

/// A glyph's coverage (0..=255 per pixel), placed relative to the pen:
/// `left` px right of it and `top` px below the baseline (negative = above).
#[derive(Debug)]
pub struct GlyphBitmap {
    pub w: u32,
    pub h: u32,
    pub left: f32,
    pub top: f32,
    pub coverage: Vec<u8>,
}

/// Past this many remembered letters the memory is dropped and refilled as needed.
const CACHE_LIMIT: usize = 4096;

/// What is remembered about one character: which font draws it, with which glyph,
/// and its advance per unit of scale (the advance is linear in the size).
#[derive(Clone, Copy)]
struct Looked {
    font: usize,
    id: GlyphId,
    advance_per_px: f32,
}

pub struct FontSet {
    fonts: Vec<FontRef<'static>>,
    /// Character to its font, glyph and unscaled advance; `None` when no font has it.
    looked: RefCell<HashMap<char, Option<Looked>>>,
    /// The same for plain ASCII, by index: most text, and no hashing.
    ascii: RefCell<[Option<Option<Looked>>; 128]>,
}

impl FontSet {
    /// `fonts` in fallback order.
    pub fn new(fonts: Vec<FontRef<'static>>) -> FontSet {
        FontSet { fonts, looked: RefCell::new(HashMap::new()), ascii: RefCell::new([None; 128]) }
    }

    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty()
    }

    fn find(&self, c: char) -> Option<(&FontRef<'static>, GlyphId)> {
        self.look(c).map(|l| (&self.fonts[l.font], l.id))
    }

    /// The font lookup and the unscaled advance, worked out once per character.
    fn look(&self, c: char) -> Option<Looked> {
        if c.is_ascii() {
            let i = c as usize;
            if let Some(hit) = self.ascii.borrow()[i] {
                return hit;
            }
            let found = self.search(c);
            self.ascii.borrow_mut()[i] = Some(found);
            return found;
        }
        if let Some(hit) = self.looked.borrow().get(&c) {
            return *hit;
        }
        let found = self.search(c);
        let mut map = self.looked.borrow_mut();
        if map.len() >= CACHE_LIMIT {
            map.clear();
        }
        map.insert(c, found);
        found
    }

    fn search(&self, c: char) -> Option<Looked> {
        self.fonts.iter().enumerate().find_map(|(i, f)| {
            let id = f.glyph_id(c);
            (id.0 != 0).then(|| {
                let h = f.height_unscaled();
                let advance_per_px = if h > 0.0 { f.h_advance_unscaled(id) / h } else { 0.0 };
                Looked { font: i, id, advance_per_px }
            })
        })
    }

    pub fn ascent(&self, px: f32) -> f32 {
        self.fonts.first().map_or(0.0, |f| f.as_scaled(PxScale::from(px)).ascent())
    }

    /// Android sizes text by its em; ab_glyph scales by line height
    /// (ascent - descent). Convert an em size in px to ab_glyph's scale.
    pub fn px_for_em(&self, em_px: f32) -> f32 {
        let Some(f) = self.fonts.first() else { return em_px };
        match f.units_per_em() {
            Some(upm) if upm > 0.0 => em_px * f.height_unscaled() / upm,
            _ => em_px,
        }
    }

    pub fn raster(&self, c: char, px: f32) -> Option<GlyphBitmap> {
        if c.is_whitespace() {
            return None;
        }
        let (font, id) = self.find(c)?;
        let outlined = font.outline_glyph(id.with_scale_and_position(PxScale::from(px), point(0.0, 0.0)))?;
        let b = outlined.px_bounds();
        let (w, h) = (b.width().ceil() as u32, b.height().ceil() as u32);
        if w == 0 || h == 0 {
            return None;
        }
        let mut coverage = vec![0u8; (w * h) as usize];
        outlined.draw(|x, y, v| {
            if x < w && y < h {
                coverage[(y * w + x) as usize] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        Some(GlyphBitmap { w, h, left: b.min.x, top: b.min.y, coverage })
    }
}

impl GlyphMetrics for FontSet {
    fn advance(&self, c: char, px: f32) -> f32 {
        self.look(c).map_or(0.0, |l| l.advance_per_px * px)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::GlyphMetrics;

    const DEJAVU: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";

    fn dejavu() -> Option<ab_glyph::FontRef<'static>> {
        let Ok(bytes) = std::fs::read(DEJAVU) else {
            eprintln!("skipping: {DEJAVU} not found");
            return None;
        };
        let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        Some(ab_glyph::FontRef::try_from_slice(bytes).unwrap())
    }

    /// The advance as the font itself gives it, with no remembering.
    fn measured(set: &FontSet, c: char, px: f32) -> f32 {
        set.fonts.iter().find_map(|f| {
            let id = f.glyph_id(c);
            (id.0 != 0).then(|| f.as_scaled(PxScale::from(px)).h_advance(id))
        }).unwrap_or(0.0)
    }

    #[test]
    fn cached_advances_match_uncached() {
        let Some(f) = dejavu() else { return };
        let set = FontSet::new(vec![f]);
        for _ in 0..2 {
            for c in "AWiy m.,0Q設é".chars() {
                for px in [9.0, 13.5, 20.0, 31.7, 64.0] {
                    let (a, b) = (set.advance(c, px), measured(&set, c, px));
                    assert!((a - b).abs() < 1e-3, "{c} at {px}: {a} vs {b}");
                }
            }
        }
    }

    #[test]
    fn the_remembered_letters_stay_bounded() {
        let Some(f) = dejavu() else { return };
        let set = FontSet::new(vec![f]);
        for n in 0..(CACHE_LIMIT as u32 * 2) {
            if let Some(c) = char::from_u32(0x4E00 + n) {
                set.advance(c, 12.0);
            }
        }
        assert!(set.looked.borrow().len() <= CACHE_LIMIT);
        assert!(set.advance('A', 20.0) > 0.0);
    }

    #[test]
    fn advances_differ_by_letter() {
        let Some(f) = dejavu() else { return };
        let set = FontSet::new(vec![f]);
        assert!(set.advance('W', 20.0) > set.advance('i', 20.0));
        assert!(set.advance('i', 20.0) > 0.0);
    }

    #[test]
    fn rasterises_a_letter_but_not_a_space() {
        let Some(f) = dejavu() else { return };
        let set = FontSet::new(vec![f]);
        let a = set.raster('A', 32.0).expect("A");
        assert!(a.w > 0 && a.h > 0);
        assert_eq!(a.coverage.len(), (a.w * a.h) as usize);
        assert!(a.coverage.iter().any(|&c| c > 200));
        assert!(a.top < 0.0, "A sits above the baseline");
        assert!(set.raster(' ', 32.0).is_none());
        assert!(set.ascent(32.0) > 0.0);
    }

    #[test]
    fn missing_glyph_in_every_font() {
        let (Some(a), Some(b)) = (dejavu(), dejavu()) else { return };
        let set = FontSet::new(vec![a, b]);
        assert_eq!(set.advance('設', 20.0), 0.0);
        assert!(set.raster('設', 20.0).is_none());
        assert!(set.advance('A', 20.0) > 0.0);
    }

    #[test]
    fn em_size_converts_to_a_larger_line_height() {
        let Some(f) = dejavu() else { return };
        let set = FontSet::new(vec![f]);
        let px = set.px_for_em(20.0);
        assert!(px > 20.0 && px < 30.0, "{px}");
    }

    #[test]
    fn empty_set_is_harmless() {
        let set = FontSet::new(vec![]);
        assert!(set.is_empty());
        assert_eq!(set.advance('A', 20.0), 0.0);
        assert!(set.raster('A', 20.0).is_none());
        assert_eq!(set.ascent(20.0), 0.0);
        assert_eq!(set.px_for_em(20.0), 20.0);
    }
}
