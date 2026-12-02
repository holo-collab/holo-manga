//! The words sent to the translation service, and reading its reply.
//!
//! The reply is one line per box, `3-2 Mom, are you working at this hour?`,
//! the shape Holo's Mihon fork asks for: half the size of the same answer in
//! JSON, which a service bills for and a reader waits on.

use crate::page::PageText;
use crate::sorter::Kind;
use std::collections::BTreeMap;

const SYSTEM_TEMPLATE: &str = include_str!("../assets/chapter_system_text.txt");

/// The instructions, asking for a translation into `language`.
pub fn system(language: &str) -> String {
    SYSTEM_TEMPLATE.replace("{language}", language)
}

const SEEING: &str = "
Pictures:
- Each box also comes as a picture, after the words, labelled with its number
  (\"Picture of 3-2:\"). The picture is the original. The reading next to the
  number was made by a small machine reader and can be wrong: a letter swapped
  for a similar one, letters missing, two columns run together. Read the text
  in the picture yourself and translate what it really says.
- If a picture shows only a sound effect, scribbles or no text, skip that box.
";

/// As `system`, for requests that carry pictures of the text boxes.
pub fn system_seeing(language: &str) -> String {
    system(language) + SEEING
}

/// The longest side of a box's picture; a bigger box is shrunk to this.
pub const PICTURE_SIDE: u32 = 768;

/// A picture of every box `user_text` lists, labelled as it is there, cut
/// from the page with a margin, in grey, as JPEG.
pub fn pictures(pages: &[(usize, &PageText, &image::RgbImage)]) -> Vec<crate::provider::Picture> {
    let mut out = Vec::new();
    for (n, text, im) in pages {
        let (pw, ph) = (im.width() as usize, im.height() as usize);
        for b in &text.boxes {
            if b.text.trim().is_empty() {
                continue;
            }
            let [x0, y0, x1, y1] = b.box_;
            let m = ((x1 - x0).min(y1 - y0) / 10).max(8);
            let (x0, y0) = (x0.saturating_sub(m), y0.saturating_sub(m));
            let (x1, y1) = ((x1 + m).min(pw), (y1 + m).min(ph));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let crop = image::imageops::crop_imm(*im, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
            let mut grey = image::DynamicImage::ImageRgb8(crop).into_luma8();
            let long = grey.width().max(grey.height());
            if long > PICTURE_SIDE {
                let k = PICTURE_SIDE as f32 / long as f32;
                let (w, h) = (((grey.width() as f32 * k) as u32).max(1), ((grey.height() as f32 * k) as u32).max(1));
                grey = image::imageops::resize(&grey, w, h, image::imageops::FilterType::Triangle);
            }
            let mut jpeg = Vec::new();
            if image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85).encode_image(&grey).is_ok() {
                out.push(crate::provider::Picture { label: format!("{n}-{}", b.n), jpeg });
            }
        }
    }
    out
}

/// Every box of these pages as text: `Page N`, then one line per box with its
/// number, what kind of box it is, how much room it has, and what was read.
pub fn user_text(pages: &[(usize, &PageText)]) -> String {
    let mut out = String::new();
    for (n, page) in pages {
        out += &format!("Page {n}\n");
        for b in &page.boxes {
            if b.text.trim().is_empty() {
                continue;
            }
            let kind = if b.kind == Kind::TextOnArt { "on the artwork" } else { "balloon" };
            let (w, h) = (b.box_[2] - b.box_[0], b.box_[3] - b.box_[1]);
            out += &format!("{n}-{}  [{kind}, room for about {} characters]  {}\n", b.n, room_for(w, h), b.text.trim());
        }
    }
    out
}

/// Roughly how much text fits in a box, so a line can be written to size.
/// Comic Neue at a comfortable reading size averages about half its height in
/// width per character, and lines sit about 1.2 heights apart.
fn room_for(w: usize, h: usize) -> usize {
    let size = (h as f64 * 0.10).clamp(14.0, 46.0);
    let per_line = (w as f64 / (size * 0.5)).max(1.0);
    let lines = (h as f64 / (size * 1.2)).max(1.0);
    (per_line * lines) as usize
}

/// The translated lines, keyed by (page, box). Anything that is not a numbered
/// line is ignored: code fences, a sentence before or after, the `notes:`
/// line. Sound effects (`SFX: ...`) are left as drawn, a label the model
/// copied from the question is taken off, and a line that talks about the box
/// instead of translating it is dropped. When a box is answered twice, the
/// first answer wins.
pub fn parse(reply: &str) -> BTreeMap<(usize, usize), String> {
    let mut out = BTreeMap::new();
    for raw in reply.lines() {
        let t = raw.trim();
        let Some((key, rest)) = t.split_once(char::is_whitespace) else { continue };
        // "3-2:" and "3-2." are the same answer as "3-2".
        let key = key.trim_end_matches([':', '.']);
        let Some((page, box_)) = key.split_once('-') else { continue };
        let (Ok(page), Ok(box_)) = (page.parse::<usize>(), box_.parse::<usize>()) else { continue };
        if !key.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
            continue;
        }
        let line = strip_kind(rest.trim());
        if line.is_empty() || is_commentary(line) || line.to_ascii_uppercase().starts_with("SFX:") {
            continue;
        }
        out.entry((page, box_)).or_insert_with(|| line.to_string());
    }
    out
}

/// The `notes:` line, which goes back with the next request so names and terms
/// stay the same through the chapter.
pub fn notes(reply: &str) -> Option<String> {
    reply
        .lines()
        .filter_map(|l| l.trim().strip_prefix("notes:"))
        .map(|n| n.trim().to_string())
        .rfind(|n| !n.is_empty())
}

/// Take off a box label the model copied from the question, as in
/// "balloon: Who are you?" or "[on the artwork, room for about 20 characters] Hi".
/// Left on, the label gets drawn onto the page with the line.
fn strip_kind(en: &str) -> &str {
    const KINDS: [&str; 6] = ["sign", "balloon", "caption box", "caption", "on the artwork", "narration"];
    let mut t = en.trim();
    loop {
        let low = t.to_lowercase();
        if t.starts_with('[')
            && let Some(end) = t.find(']') {
                let inside = &low[1..end];
                if inside.contains("room for") || KINDS.iter().any(|k| inside.trim() == *k || inside.starts_with(&format!("{k},"))) {
                    t = t[end + 1..].trim_start();
                    continue;
                }
            }
        let Some(k) = KINDS.iter().find(|k| low.starts_with(&format!("{k}:"))) else { break };
        t = t[k.len() + 1..].trim_start();
    }
    t
}

/// True when a line is the model talking *about* a box rather than translating
///
/// Shown a box whose reading came out as junk, a model will sometimes explain
/// itself instead of answering — "is unambiguously a scrambled, fragmented OCR
/// artifact ("a run of nonsense") that is beyond saving" — and that sentence
/// then gets typeset across the artwork, which is far worse than leaving the
/// balloon alone.
///
/// The hard phrases are ones no manga line contains. The soft words can appear
/// in real dialogue ("that's nonsense!", "the artifact"), so one of those is
/// not enough on its own: it takes two, or one in a line already too long to
/// fit any balloon.
pub fn is_commentary(en: &str) -> bool {
    let low = en.to_lowercase();
    const HARD: [&str; 14] = [
        "ocr",
        "untranslatable",
        "not translatable",
        "cannot be translated",
        "can't be translated",
        "cannot translate",
        "no meaningful translation",
        "source text",
        "original text",
        "japanese text",
        "input text",
        "raw text",
        "this box",
        "the box",
    ];
    // "ocr" has to stand alone: "procreate" is not a complaint about reading.
    let word = |w: &str| {
        low.match_indices(w).any(|(i, _)| {
            let before = low[..i].chars().next_back();
            let after = low[i + w.len()..].chars().next();
            !before.is_some_and(|c| c.is_alphanumeric())
                && !after.is_some_and(|c| c.is_alphanumeric())
        })
    };
    if HARD.iter().any(|h| if h.len() <= 4 { word(h) } else { low.contains(h) }) {
        return true;
    }
    const SOFT: [&str; 14] = [
        "nonsense",
        "gibberish",
        "garbled",
        "scrambled",
        "fragmented",
        "artifact",
        "illegible",
        "unintelligible",
        "unreadable",
        "corrupted",
        "meaningless",
        "beyond saving",
        "random characters",
        "placeholder",
    ];
    let hits = SOFT.iter().filter(|s| low.contains(*s)).count();
    hits >= 2 || (hits >= 1 && en.chars().count() > 120)
}
