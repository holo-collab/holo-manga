//! Wiping the original words and lettering the translation.

use holo_translate::font::Font;
use holo_translate::mask::Mask;
use holo_translate::page::{PageText, TextBox};
use holo_translate::render::render;
use holo_translate::sorter::Kind;
use image::{Rgb, RgbImage};
use std::collections::BTreeMap;

fn luma(p: &Rgb<u8>) -> u32 {
    (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000
}

#[test]
fn no_lines_leaves_the_page_alone() {
    let mut page = RgbImage::from_pixel(300, 400, Rgb([255, 255, 255]));
    for x in 100..200 {
        page.put_pixel(x, 150, Rgb([0, 0, 0]));
    }
    let mut ink = Mask::new(300, 400);
    for x in 100..200 {
        ink.set(x, 150, true);
    }
    let text = PageText {
        boxes: vec![TextBox { n: 1, kind: Kind::TextInBubble, box_: [90, 140, 210, 160], text: "そう".into(), bubble: None }],
        bubbles: vec![],
        ink,
    };
    let out = render(&page, &text, &BTreeMap::new(), &Font::load().unwrap());
    assert!(out == page);
}

#[test]
fn grey_bubble_falls_back_to_the_text_box() {
    // A mid-grey balloon the shape rule cannot fill, with black writing in it.
    let (w, h) = (600u32, 800u32);
    let mut page = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = ((x as f32 - 300.0) / 200.0, (y as f32 - 360.0) / 120.0);
            if dx * dx + dy * dy < 1.0 {
                page.put_pixel(x, y, Rgb([150, 150, 150]));
            }
        }
    }
    let tb = [220usize, 320, 380, 400];
    let mut ink = Mask::new(w as usize, h as usize);
    for y in (tb[1] + 10..tb[3] - 10).step_by(20) {
        for yy in y..y + 6 {
            for x in tb[0] + 10..tb[2] - 10 {
                page.put_pixel(x as u32, yy as u32, Rgb([0, 0, 0]));
                ink.set(x, yy, true);
            }
        }
    }
    let text = PageText {
        boxes: vec![TextBox { n: 1, kind: Kind::TextInBubble, box_: tb, text: "但是".into(), bubble: None }],
        bubbles: vec![],
        ink: ink.clone(),
    };
    let lines = BTreeMap::from([(1usize, "Hello there".to_string())]);
    let out = render(&page, &text, &lines, &Font::load().unwrap());
    let mut changed_outside = 0;
    let mut new_dark_inside = 0;
    for (x, y, p) in out.enumerate_pixels() {
        let (x, y) = (x as usize, y as usize);
        let inside = x >= tb[0] && x < tb[2] && y >= tb[1] && y < tb[3];
        let before = page.get_pixel(x as u32, y as u32);
        if !inside && p != before {
            changed_outside += 1;
        }
        if inside && !ink.get(x, y) && luma(p) < 100 && luma(before) >= 100 {
            new_dark_inside += 1;
        }
    }
    assert_eq!(changed_outside, 0, "lettering spilled outside the text box");
    assert!(new_dark_inside > 50, "no lettering in the text box");
    // The old writing is gone: most of it is now the balloon's grey.
    let still_black = (0..w as usize * h as usize).filter(|&i| ink.bits[i]).filter(|&i| {
        let p = out.get_pixel((i % w as usize) as u32, (i / w as usize) as u32);
        luma(p) < 60
    });
    assert!(still_black.count() * 3 < ink.bits.iter().filter(|b| **b).count());
}

#[cfg(feature = "onnx")]
#[test]
fn a_bubble_is_wiped_and_lettered() {
    use holo_translate::lines::Script;
    use holo_translate::page::{Models, read_page};
    use holo_translate::reader::Reader;
    use holo_translate::{img, model};
    let a = holo_translate::assets();
    let p = a.join("data/ko/8034447a/p01.jpg");
    if !p.is_file() {
        eprintln!("assets missing — skipping");
        return;
    }
    let m = a.join("models");
    let mut models = Models {
        sorter: model::open(&m.join("v4s_float_0514.onnx")).unwrap(),
        tracer: model::open(&m.join("ctm384.onnx")).unwrap(),
        reader: Reader::open(model::open(&m.join("ko.onnx")).unwrap(), &m.join("ko.dict.txt")).unwrap(),
    };
    let page = img::load(&p).unwrap();
    let text = read_page(&mut models, &page, Script::Korean).unwrap();
    let b = text.boxes.iter().find(|b| b.text.contains("그게")).expect("the 그게 bubble was read");
    let shape = &text.bubbles[b.bubble.expect("the bubble got a shape")];
    let lines = BTreeMap::from([(b.n, "That's embarrassing to tell my parents!!".to_string())]);
    let out = render(&page, &text, &lines, &Font::load().unwrap());
    if let Ok(d) = std::env::var("HOLO_TEST_OUT") {
        out.save(std::path::Path::new(&d).join("render_ko_p01.png")).unwrap();
    }

    let [x0, y0, x1, y1] = b.box_;
    let (mut dark_before, mut cleared, mut new_dark) = (0, 0, 0);
    for y in y0..y1 {
        for x in x0..x1 {
            let (before, after) = (luma(page.get_pixel(x as u32, y as u32)), luma(out.get_pixel(x as u32, y as u32)));
            if before < 100 && text.ink.get(x, y) {
                dark_before += 1;
                if after >= 100 {
                    cleared += 1;
                }
            }
            if before >= 100 && after < 100 && shape.contains(x, y) {
                new_dark += 1;
            }
        }
    }
    assert!(cleared * 10 >= dark_before * 8, "only {cleared} of {dark_before} old ink pixels were cleared");
    assert!(new_dark > 100, "no new lettering in the bubble");
    let [bx0, by0, bx1, by1] = shape.box_;
    for (x, y, p) in out.enumerate_pixels() {
        let (x, y) = (x as usize, y as usize);
        if x < bx0 || x >= bx1 || y < by0 || y >= by1 {
            assert_eq!(p, page.get_pixel(x as u32, y as u32), "pixel ({x}, {y}) outside the bubble changed");
        }
    }
}

#[test]
fn two_texts_in_one_balloon_share_it() {
    // One wide balloon holding two columns of writing side by side.
    use holo_translate::bubble::Shape;
    let (w, h) = (500u32, 500u32);
    let page = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
    let bb = [50usize, 100, 450, 400];
    let mut sm = Mask::new(bb[2] - bb[0], bb[3] - bb[1]);
    for y in 0..sm.h {
        for x in 0..sm.w {
            let (dx, dy) = ((x as f32 - 200.0) / 200.0, (y as f32 - 150.0) / 150.0);
            sm.set(x, y, dx * dx + dy * dy < 1.0);
        }
    }
    let left = [110usize, 150, 210, 350];
    let right = [290usize, 150, 390, 350];
    let text = PageText {
        boxes: vec![
            TextBox { n: 1, kind: Kind::TextInBubble, box_: right, text: "그게".into(), bubble: Some(0) },
            TextBox { n: 2, kind: Kind::TextInBubble, box_: left, text: "아직".into(), bubble: Some(0) },
        ],
        bubbles: vec![Shape { box_: bb, mask: sm }],
        ink: Mask::new(w as usize, h as usize),
    };
    let font = Font::load().unwrap();
    // Lettering only the left box must stay in the left half of the balloon,
    // since the right half belongs to the other box.
    let lines = BTreeMap::from([(1usize, "Right side words here".to_string()), (2usize, "Left side words here".to_string())]);
    let both = render(&page, &text, &lines, &font);
    let only_left = render(&page, &text, &BTreeMap::from([(2usize, "Left side words here".to_string())]), &font);
    let dark_x = |im: &RgbImage| im.enumerate_pixels().filter(|(_, _, p)| luma(p) < 128).map(|(x, _, _)| x as usize).collect::<Vec<_>>();
    let xs = dark_x(&only_left);
    assert!(!xs.is_empty());
    assert!(xs.iter().all(|&x| x < 250), "left text crossed into the right half: max x {}", xs.iter().max().unwrap());
    let xs = dark_x(&both);
    assert!(xs.iter().any(|&x| x > 250) && xs.iter().any(|&x| x < 250));
}

#[test]
fn untranslated_neighbour_is_not_wiped() {
    // Two columns 6 px apart in one balloon; the reply only covered one.
    let (w, h) = (400u32, 400u32);
    let mut page = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
    let mut ink = Mask::new(w as usize, h as usize);
    let a = [150usize, 100, 200, 300];
    let b = [206usize, 100, 256, 300];
    for bx in [a, b] {
        for y in (bx[1] + 5..bx[3] - 5).step_by(12) {
            for yy in y..y + 5 {
                // Sorter boxes sit tight around the letters.
                for x in bx[0]..bx[2] {
                    page.put_pixel(x as u32, yy as u32, Rgb([0, 0, 0]));
                    ink.set(x, yy, true);
                }
            }
        }
    }
    // The tracer's outline is generous: it reaches across the gap.
    for y in 100..300 {
        for x in 195..212 {
            ink.set(x, y, true);
        }
    }
    let text = PageText {
        boxes: vec![
            TextBox { n: 1, kind: Kind::TextInBubble, box_: b, text: "그게".into(), bubble: None },
            TextBox { n: 2, kind: Kind::TextInBubble, box_: a, text: "아직".into(), bubble: None },
        ],
        bubbles: vec![],
        ink,
    };
    let out = render(&page, &text, &BTreeMap::from([(2usize, "Hi".to_string())]), &Font::load().unwrap());
    for y in b[1]..b[3] {
        for x in b[0]..b[2] {
            assert_eq!(out.get_pixel(x as u32, y as u32), page.get_pixel(x as u32, y as u32), "box 1 was touched at ({x}, {y})");
        }
    }
}

/// A narrow column of writing on the artwork, its box reaching into the edge
/// of the next balloon (as on a real Chinese page).
fn column_beside_a_balloon() -> (RgbImage, PageText) {
    use holo_translate::bubble::Shape;
    let (w, h) = (700u32, 700u32);
    let page = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
    let bb = [300usize, 250, 650, 650];
    let mut sm = Mask::new(bb[2] - bb[0], bb[3] - bb[1]);
    for y in 0..sm.h {
        for x in 0..sm.w {
            let (dx, dy) = ((x as f32 - 175.0) / 175.0, (y as f32 - 200.0) / 200.0);
            sm.set(x, y, dx * dx + dy * dy < 1.0);
        }
    }
    let text = PageText {
        boxes: vec![
            TextBox { n: 1, kind: Kind::TextOnArt, box_: [270, 200, 330, 560], text: "别让我留级啊".into(), bubble: None },
            TextBox { n: 2, kind: Kind::TextInBubble, box_: [400, 320, 560, 600], text: "我刚说这次是最后一次了".into(), bubble: Some(0) },
        ],
        bubbles: vec![Shape { box_: bb, mask: sm }],
        ink: Mask::new(w as usize, h as usize),
    };
    (page, text)
}

fn dark_in_balloon(im: &RgbImage, text: &PageText) -> Vec<(usize, usize)> {
    let s = &text.bubbles[0];
    im.enumerate_pixels()
        .filter(|(x, y, p)| luma(p) < 128 && s.contains(*x as usize, *y as usize))
        .map(|(x, y, _)| (x as usize, y as usize))
        .collect()
}

#[test]
fn text_on_the_artwork_stays_out_of_a_balloon() {
    let (page, text) = column_beside_a_balloon();
    let font = Font::load().unwrap();
    let art = BTreeMap::from([(1usize, "Don't get held back a year!".to_string())]);
    let out = render(&page, &text, &art, &font);
    assert!(out.enumerate_pixels().any(|(_, _, p)| luma(p) < 128), "the column was not lettered");
    let inside = dark_in_balloon(&out, &text);
    assert!(inside.is_empty(), "{} pixels of the column's lettering landed in the balloon, first {:?}", inside.len(), inside[0]);
}

#[test]
fn a_column_and_the_balloon_beside_it_do_not_overlap() {
    let (page, text) = column_beside_a_balloon();
    let font = Font::load().unwrap();
    let balloon = (2usize, "I just said this was the last time!".to_string());
    let both = render(&page, &text, &BTreeMap::from([(1usize, "Don't get held back a year!".to_string()), balloon.clone()]), &font);
    let alone = render(&page, &text, &BTreeMap::from([balloon]), &font);
    let alone: std::collections::HashSet<(usize, usize)> = dark_in_balloon(&alone, &text).into_iter().collect();
    let extra = dark_in_balloon(&both, &text).into_iter().filter(|p| !alone.contains(p)).count();
    assert_eq!(extra, 0, "the column's lettering ran into the balloon's line");
}

/// Every line `fit_text_to_shape` returns must sit inside the shape over the
/// whole middle of its height, where the letters are.
fn assert_lines_inside(shape: &Mask, text: &str, max: f32, min: f32) {
    use holo_translate::render::fit_text_to_shape;
    let font = Font::load().unwrap();
    let f = fit_text_to_shape(text, &font, shape, max, min).expect("something fits");
    for (i, line) in f.lines.iter().enumerate() {
        let lw = font.width(line, f.size);
        let c = f.used[i].1;
        let (x0, x1) = ((c - lw / 2.0).floor().max(0.0) as usize, (c + lw / 2.0).ceil() as usize);
        let (a, b) = (f.top + i as i64 * f.lh, f.top + (i as i64 + 1) * f.lh);
        for y in (a + f.lh / 5)..(b - f.lh / 5) {
            for x in x0..x1.min(shape.w) {
                assert!(y >= 0 && (y as usize) < shape.h && shape.get(x, y as usize), "line {i} {line:?} leaves the shape at ({x}, {y})");
            }
        }
    }
}

#[test]
fn lines_stay_inside_a_notched_shape() {
    // Wide at the bottom, a narrow strip above: centring the text after
    // measuring moved lines up into the strip.
    let mut m = Mask::new(400, 600);
    for y in 0..600 {
        for x in 0..400 {
            m.set(x, y, if y < 300 { x < 120 } else { true });
        }
    }
    assert_lines_inside(&m, "Don't get held back a year again, okay?", 60.0, 20.0);
}

#[test]
fn lines_stay_inside_a_round_balloon() {
    let mut m = Mask::new(300, 420);
    for y in 0..420 {
        for x in 0..300 {
            let (dx, dy) = ((x as f32 - 150.0) / 150.0, (y as f32 - 210.0) / 210.0);
            m.set(x, y, dx * dx + dy * dy < 1.0);
        }
    }
    assert_lines_inside(&m, "I just said this was the last time, didn't I? Honestly!", 70.0, 20.0);
}

fn no_two_lines_overlap(text: &PageText, lines: &BTreeMap<usize, String>, w: usize, h: usize) {
    let font = Font::load().unwrap();
    let placed = holo_translate::render::plan(text, lines, &font, w, h);
    assert_eq!(placed.len(), lines.len(), "every line was placed");
    let all: Vec<(usize, [i64; 4])> = placed.iter().flat_map(|p| p.line_boxes(&font).into_iter().map(move |r| (p.n, r))).collect();
    for (i, (n1, a)) in all.iter().enumerate() {
        for (n2, b) in &all[i + 1..] {
            let (ox, oy) = (a[2].min(b[2]) - a[0].max(b[0]), a[3].min(b[3]) - a[1].max(b[1]));
            assert!(n1 == n2 || ox <= 0 || oy <= 0, "box {n1} line {a:?} overlaps box {n2} line {b:?}");
        }
    }
}

#[test]
fn a_column_beside_a_balloon_is_planned_clear_of_it() {
    let (page, text) = column_beside_a_balloon();
    let lines = BTreeMap::from([
        (1usize, "Don't get held back a year!".to_string()),
        (2usize, "I just said this was the last time!".to_string()),
    ]);
    no_two_lines_overlap(&text, &lines, page.width() as usize, page.height() as usize);
}

/// Real pages where translations used to land on each other: two balloons
/// drawn into one another, captions running into balloons, lines poking out
/// of curved edges. Every box gets an English line about twice as long as
/// what it holds, as translations are.
#[test]
fn real_pages_keep_their_lines_apart() {
    use holo_translate::lines::Script;
    use holo_translate::page::read_page;
    let a = holo_translate::assets();
    let dir = a.join("data/layout");
    if std::env::var("MANGATL_TFLITE_LIB").is_err() || !dir.is_dir() {
        eprintln!("assets or MANGATL_TFLITE_LIB missing — skipping");
        return;
    }
    const WORDS: &str = "well I really did not expect to see you here today so let us talk about what happened before we go home";
    for (file, lang) in [("zh-p00.jpg", "zh"), ("zh-p03.jpg", "zh"), ("ko-p02.jpg", "ko"), ("ko-p05.jpg", "ko")] {
        let script = Script::from_lang(lang).unwrap();
        let mut models = holo_translate::pack::open_models(&a.join("pack"), script).unwrap();
        let page = holo_translate::img::load(&dir.join(file)).unwrap();
        let text = read_page(&mut models, &page, script).unwrap();
        let lines: BTreeMap<usize, String> = text
            .boxes
            .iter()
            .map(|b| {
                let want = (b.text.chars().filter(|c| !c.is_whitespace()).count() * 4).clamp(8, WORDS.len());
                let cut = WORDS[..want].rsplit_once(' ').map(|(x, _)| x).unwrap_or(&WORDS[..want]);
                (b.n, format!("{cut}!"))
            })
            .collect();
        eprintln!("{file}: {} boxes", lines.len());
        no_two_lines_overlap(&text, &lines, page.width() as usize, page.height() as usize);
    }
}
