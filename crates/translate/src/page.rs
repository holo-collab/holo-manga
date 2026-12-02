//! Reading every piece of text on one page.

use crate::bubble::{self, Shape};
use crate::lines::{self, Script};
use crate::mask::{self, Mask};
use crate::model::Model;
use crate::reader::Reader;
use crate::sorter::{self, Found, Kind};
use crate::{img, strips, tracer};
use anyhow::Result;
use image::{RgbImage, imageops};

pub struct Models {
    pub sorter: Box<dyn Model>,
    pub tracer: Box<dyn Model>,
    pub reader: Reader,
}

#[derive(Clone, Debug)]
pub struct TextBox {
    /// From 1, in reading order.
    pub n: usize,
    pub kind: Kind,
    pub box_: [usize; 4],
    pub text: String,
    /// Index into `PageText::bubbles` of the balloon this text sits in.
    pub bubble: Option<usize>,
}

pub struct PageText {
    pub boxes: Vec<TextBox>,
    pub bubbles: Vec<Shape>,
    /// The tracer's generous outline of all the writing: what gets wiped.
    pub ink: Mask,
}

fn in_script(c: char, script: Script) -> bool {
    let han = matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3134F) || c == '々';
    match script {
        Script::Japanese => han || matches!(c as u32, 0x3041..=0x309F | 0x30A0..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F),
        Script::Chinese => han,
        Script::Korean => matches!(c as u32, 0xAC00..=0xD7A3 | 0x1100..=0x11FF | 0x3130..=0x318F),
        Script::Latin => c.is_ascii_alphabetic() || (c.is_alphabetic() && matches!(c as u32, 0xC0..=0x24F | 0x1E00..=0x1EFF)),
    }
}

/// True when a reading has fewer than two characters of the page's script:
/// sound effects in another script, credits, scribbles.
pub fn is_junk(text: &str, script: Script) -> bool {
    text.chars().filter(|&c| in_script(c, script)).count() < 2
}

/// One letter of the page's script with a ! or ? after it, and nothing else:
/// "え!?", "あ!". Kept in a balloon although `is_junk` says otherwise.
pub fn is_short_cry(text: &str, script: Script) -> bool {
    let mut chars = text.chars().filter(|c| !c.is_whitespace());
    let Some(first) = chars.next() else { return false };
    let rest: Vec<char> = chars.collect();
    in_script(first, script)
        && rest.iter().any(|c| matches!(c, '!' | '?' | '！' | '？'))
        && rest.iter().all(|c| matches!(c, '!' | '?' | '！' | '？' | '…' | '⁉' | '‼'))
}

/// Run the sorter over each piece of the page, shift the boxes back, and join
/// the ones two pieces both saw.
fn sort_page(m: &mut dyn Model, page: &RgbImage) -> Result<Vec<Found>> {
    let (w, h) = (page.width() as usize, page.height() as usize);
    // (found, cut by a piece edge that is not the page edge)
    let mut all: Vec<(Found, bool)> = Vec::new();
    for [px0, py0, px1, py1] in strips::pieces(w, h) {
        let piece = imageops::crop_imm(page, px0 as u32, py0 as u32, (px1 - px0) as u32, (py1 - py0) as u32).to_image();
        for mut f in sorter::find(m, &piece)? {
            let cut = (py0 > 0 && f.box_[1] <= 2) || (py1 < h && f.box_[3] + 2 >= py1 - py0);
            f.box_ = [f.box_[0] + px0, f.box_[1] + py0, f.box_[2] + px0, f.box_[3] + py0];
            all.push((f, cut));
        }
    }
    // A box the edge cut joins whatever it overlaps; two whole boxes join
    // when they mostly overlap. Repeat until nothing changes.
    loop {
        let mut joined = false;
        'scan: for i in 0..all.len() {
            for j in i + 1..all.len() {
                let (a, b) = (&all[i], &all[j]);
                if (a.0.kind == Kind::Bubble) != (b.0.kind == Kind::Bubble) {
                    continue;
                }
                let inter = area(intersect(a.0.box_, b.0.box_));
                let cut = a.1 || b.1;
                if inter == 0 || !(cut || iou(a.0.box_, b.0.box_) > 0.5) {
                    continue;
                }
                let (keep, drop) = if a.0.conf >= b.0.conf { (i, j) } else { (j, i) };
                let mut f = all[keep].0.clone();
                if cut {
                    f.box_ = union(a.0.box_, b.0.box_);
                }
                let still_cut = a.1 && b.1;
                all[keep] = (f, still_cut);
                all.remove(drop);
                joined = true;
                break 'scan;
            }
        }
        if !joined {
            break;
        }
    }
    Ok(all.into_iter().map(|(f, _)| f).collect())
}

/// Find, trace and read all the text on `page`.
pub fn read_page(models: &mut Models, page: &RgbImage, script: Script) -> Result<PageText> {
    let (w, h) = (page.width() as usize, page.height() as usize);
    let found = sort_page(models.sorter.as_mut(), page)?;
    let texts: Vec<&Found> = found.iter().filter(|f| f.kind != Kind::Bubble).collect();
    let text_boxes: Vec<[usize; 4]> = texts.iter().map(|f| f.box_).collect();
    let ink = tracer::ink(models.tracer.as_mut(), page, &text_boxes)?;
    let gray = img::gray(page);

    // Balloon shapes; `slot[i]` is where balloon i landed in `bubbles`.
    let in_bubble: Vec<[usize; 4]> = texts.iter().filter(|f| f.kind == Kind::TextInBubble).map(|f| f.box_).collect();
    let balloons: Vec<[usize; 4]> = found.iter().filter(|f| f.kind == Kind::Bubble).map(|f| f.box_).collect();
    let mut bubbles = Vec::new();
    let mut slot = Vec::new();
    for b in &balloons {
        match bubble::shape(&gray, w, h, *b, &in_bubble, &ink) {
            Some(mask) => {
                slot.push(Some(bubbles.len()));
                bubbles.push(Shape { box_: *b, mask });
            }
            None => slot.push(None),
        }
    }

    let mut boxes = Vec::new();
    for f in &texts {
        let letters = lines::letters_only(&ink, &gray, w, f.box_);
        let joined = lines::cut(&letters, f.box_, script);
        if joined.boxes.is_empty() {
            continue;
        }
        let (mut text, sure) = read_lines(models, page, &joined)?;
        // Rows a few pixels apart may be two lines, or one Korean line cut by
        // the gaps in its letters. Read it both ways and keep the surer one.
        // Columns are never re-read as rows (see `lines::cut_apart`).
        let apart = lines::cut_apart(&letters, f.box_, script);
        if !joined.vertical && apart.boxes != joined.boxes {
            let (t, s) = read_lines(models, page, &apart)?;
            if s > sure {
                text = t;
            }
        }
        if is_junk(&text, script) && !(f.kind == Kind::TextInBubble && is_short_cry(&text, script)) {
            continue;
        }
        let bubble = if f.kind == Kind::TextInBubble {
            balloons
                .iter()
                .enumerate()
                .map(|(i, b)| (i, area(intersect(*b, f.box_))))
                .filter(|&(_, a)| a > 0)
                .max_by_key(|&(i, a)| (a, std::cmp::Reverse(i)))
                .and_then(|(i, _)| slot[i])
        } else {
            None
        };
        boxes.push(TextBox { n: 0, kind: f.kind, box_: f.box_, text, bubble });
    }

    // Japanese pages read right to left; Korean and Chinese left to right.
    let keyed: Vec<[usize; 4]> = boxes
        .iter()
        .map(|b| if script == Script::Japanese { b.box_ } else { [w - b.box_[2], b.box_[1], w - b.box_[0], b.box_[3]] })
        .collect();
    let order = mask::reading_order(keyed);
    let mut sorted: Vec<TextBox> = order.into_iter().map(|i| boxes[i].clone()).collect();
    for (k, b) in sorted.iter_mut().enumerate() {
        b.n = k + 1;
    }
    Ok(PageText { boxes: sorted, bubbles, ink })
}

/// Read a block's lines in order. Returns the text and how sure the reader
/// was on average, each line counting by its number of letters.
fn read_lines(models: &mut Models, page: &RgbImage, cut: &lines::Lines) -> Result<(String, f32)> {
    let mut th: Vec<usize> = cut.boxes.iter().map(|q| (q[2] - q[0]).min(q[3] - q[1])).collect();
    th.sort_unstable();
    let thickness = th[th.len() / 2];
    let mut parts = Vec::new();
    let (mut sure, mut letters) = (0f32, 0usize);
    for q in &cut.boxes {
        let (mut t, mut s) = models.reader.read_scored(page, *q, cut.vertical, thickness)?;
        // A column of one or two letters is read upright too; the upright
        // reading wins only when it is clearly surer and changes letters,
        // not just punctuation (a column's ⋮ reads as ： when upright).
        let (cw, ch) = (q[2] - q[0], q[3] - q[1]);
        if cut.vertical && ch as f32 <= 2.6 * cw as f32 {
            let (u, us) = models.reader.read_upright(page, *q, thickness)?;
            let letters = |x: &str| x.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
            if us >= s + 0.25 && !letters(&u).is_empty() && letters(&u) != letters(&t) {
                (t, s) = (u, us);
            }
        }
        if !t.is_empty() {
            let n = t.chars().filter(|c| !c.is_whitespace()).count();
            sure += s * n as f32;
            letters += n;
            parts.push(t);
        }
    }
    Ok((parts.join(" "), if letters == 0 { 0.0 } else { sure / letters as f32 }))
}

fn intersect(a: [usize; 4], b: [usize; 4]) -> [usize; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

fn union(a: [usize; 4], b: [usize; 4]) -> [usize; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn area(b: [usize; 4]) -> usize {
    b[2].saturating_sub(b[0]) * b[3].saturating_sub(b[1])
}

fn iou(a: [usize; 4], b: [usize; 4]) -> f64 {
    let i = area(intersect(a, b)) as f64;
    i / ((area(a) + area(b)) as f64 - i).max(1.0)
}
