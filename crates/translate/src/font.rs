//! Setting words on the page. The fonts travel inside the program, so nothing
//! has to be installed on the machine that runs it. Comic Neue Bold letters
//! every language whose letters it has; Pangolin, which also has Vietnamese,
//! Turkish and Cyrillic letters, letters the rest.

use ab_glyph::{Font as _, FontRef, PxScale, ScaleFont};

const COMIC_NEUE: &[u8] = include_bytes!("../assets/ComicNeue-Bold.otf");
const PANGOLIN: &[u8] = include_bytes!("../assets/Pangolin-Regular.ttf");

/// The languages a chapter can be translated into, as people name them, each
/// with the letters beyond a-z it is written with.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("English", ""),
    ("Indonesian", ""),
    ("Malay", ""),
    ("Filipino", "ñÑ"),
    ("Spanish", "áéíóúüñÁÉÍÓÚÜÑ¿¡"),
    ("Portuguese", "áâãàçéêíóôõúÁÂÃÀÇÉÊÍÓÔÕÚ"),
    ("French", "àâæçéèêëîïôœùûüÿÀÂÆÇÉÈÊËÎÏÔŒÙÛÜŸ«»"),
    ("German", "äöüßÄÖÜ"),
    ("Italian", "àèéìíòóùÀÈÉÌÍÒÓÙ"),
    ("Dutch", "éëïöÉËÏÖ"),
    ("Polish", "ąćęłńóśźżĄĆĘŁŃÓŚŹŻ"),
    ("Turkish", "çğıİöşüÇĞÖŞÜ"),
    (
        "Vietnamese",
        "ăâđêôơưĂÂĐÊÔƠƯàảãáạằẳẵắặầẩẫấậèẻẽéẹềểễếệìỉĩíịòỏõóọồổỗốộờởỡớợùủũúụừửữứựỳỷỹýỵ\
         ÀẢÃÁẠẰẲẴẮẶẦẨẪẤẬÈẺẼÉẸỀỂỄẾỆÌỈĨÍỊÒỎÕÓỌỒỔỖỐỘỜỞỠỚỢÙỦŨÚỤỪỬỮỨỰỲỶỸÝỴ",
    ),
    ("Russian", "абвгдеёжзийклмнопрстуфхцчшщъыьэюяАБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ"),
];

pub struct Font {
    face: FontRef<'static>,
    name: &'static str,
}

impl Font {
    /// Comic Neue Bold.
    pub fn load() -> anyhow::Result<Self> {
        Ok(Font { face: FontRef::try_from_slice(COMIC_NEUE)?, name: "Comic Neue" })
    }

    /// The font for pages translated into `language`: Comic Neue when it has
    /// all of that language's letters, Pangolin when it does not.
    pub fn for_language(language: &str) -> anyhow::Result<Self> {
        let neue = Font::load()?;
        let letters = LANGUAGES.iter().find(|l| l.0.eq_ignore_ascii_case(language.trim())).map(|l| l.1).unwrap_or("");
        if letters.chars().all(|c| neue.has(c)) {
            return Ok(neue);
        }
        Ok(Font { face: FontRef::try_from_slice(PANGOLIN)?, name: "Pangolin" })
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// A size means the same thing here as it does everywhere else: the height
    /// of the em square. ab_glyph's own scale counts from the top of the
    /// ascender to the bottom of the descender instead, which for this font is
    /// about 15% larger — enough to pick a visibly different size for a line.
    fn px(&self, size: f32) -> PxScale {
        let upem = self.face.units_per_em().unwrap_or(1000.0);
        PxScale::from(size * self.face.height_unscaled() / upem)
    }

    fn scaled(&self, size: f32) -> impl ScaleFont<&FontRef<'static>> {
        self.face.as_scaled(self.px(size))
    }

    /// How wide a line comes out — the number the wrapping decides on.
    pub fn width(&self, text: &str, size: f32) -> f32 {
        let f = self.scaled(size);
        text.chars().map(|c| f.h_advance(f.glyph_id(c))).sum()
    }

    /// False if the font has no such character, which would otherwise print as
    /// a hollow box.
    pub fn has(&self, c: char) -> bool {
        self.face.glyph_id(c).0 != 0
    }

    /// One line of text drawn into its own small coverage map, and where that
    /// map sits relative to the left edge and the top of the line. Keeping it
    /// small matters: the outline behind on-artwork text is made by widening
    /// this, and widening a page-sized map would be far too slow.
    pub fn render(&self, text: &str, size: f32) -> Option<Bitmap> {
        let f = self.scaled(size);
        let base = f.ascent();
        let mut pen = 0.0f32;
        let mut shapes = Vec::new();
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for c in text.chars() {
            let id = f.glyph_id(c);
            let g = id.with_scale_and_position(self.px(size), ab_glyph::point(pen, base));
            pen += f.h_advance(id);
            if let Some(o) = self.face.outline_glyph(g) {
                let bb = o.px_bounds();
                x0 = x0.min(bb.min.x as i32);
                y0 = y0.min(bb.min.y as i32);
                x1 = x1.max(bb.max.x as i32 + 1);
                y1 = y1.max(bb.max.y as i32 + 1);
                shapes.push((o, bb));
            }
        }
        if shapes.is_empty() {
            return None;
        }
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let mut cov = vec![0.0f32; w * h];
        for (o, bb) in shapes {
            o.draw(|gx, gy, v| {
                let px = bb.min.x as i32 + gx as i32 - x0;
                let py = bb.min.y as i32 + gy as i32 - y0;
                if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                    let i = py as usize * w + px as usize;
                    cov[i] = (cov[i] + v).min(1.0);
                }
            });
        }
        Some(Bitmap { w, h, ox: x0, oy: y0, cov })
    }
}

/// A small grey coverage map: how much of each pixel one line of text covers.
pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub ox: i32,
    pub oy: i32,
    pub cov: Vec<f32>,
}

impl Bitmap {
    /// The same shape widened by `r` pixels — the outline drawn behind text
    /// that sits on artwork, so it stays readable over a busy drawing.
    pub fn spread(&self, r: usize) -> Bitmap {
        if r == 0 {
            return Bitmap { w: self.w, h: self.h, ox: self.ox, oy: self.oy, cov: self.cov.clone() };
        }
        let ri = r as i32;
        let (w, h) = (self.w + 2 * r, self.h + 2 * r);
        let mut cov = vec![0.0f32; w * h];
        let mut hit = Vec::new();
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                if dx * dx + dy * dy <= ri * ri {
                    hit.push((dx, dy));
                }
            }
        }
        for y in 0..self.h as i32 {
            for x in 0..self.w as i32 {
                let v = self.cov[y as usize * self.w + x as usize];
                if v <= 0.0 {
                    continue;
                }
                for (dx, dy) in &hit {
                    let i = (y + dy + ri) as usize * w + (x + dx + ri) as usize;
                    if cov[i] < v {
                        cov[i] = v;
                    }
                }
            }
        }
        Bitmap { w, h, ox: self.ox - ri, oy: self.oy - ri, cov }
    }
}
