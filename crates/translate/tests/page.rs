use holo_translate::lines::Script;
use holo_translate::{page, strips};

#[test]
fn junk_is_dropped() {
    assert!(page::is_junk("ジッ", Script::Korean));
    assert!(page::is_junk("0O0OG", Script::Chinese));
    assert!(page::is_junk("|- R 2", Script::Japanese));
    assert!(!page::is_junk("그게", Script::Korean));
    assert!(!page::is_junk("但是", Script::Chinese));
    assert!(!page::is_junk("はあ", Script::Japanese));
    assert!(page::is_junk("F", Script::Latin));
    assert!(page::is_junk("8 !", Script::Latin));
    assert!(!page::is_junk("Hey!!", Script::Latin));
    assert!(!page::is_junk("Él", Script::Latin));
    assert!(page::is_short_cry("A!", Script::Latin));
}

#[test]
fn a_one_letter_cry_is_a_short_cry() {
    assert!(page::is_short_cry("え！？", Script::Japanese));
    assert!(page::is_short_cry("あ!", Script::Japanese));
    assert!(page::is_short_cry("뭐?", Script::Korean));
    assert!(!page::is_short_cry("え", Script::Japanese));
    assert!(!page::is_short_cry("F！", Script::Japanese));
    assert!(!page::is_short_cry("！？", Script::Japanese));
    assert!(!page::is_short_cry("え 8！", Script::Japanese));
}

#[test]
fn tall_strip_is_cut_with_overlap() {
    let p = strips::pieces(800, 4000);
    assert!(p.len() > 1);
    assert_eq!(p[0][1], 0);
    assert_eq!(p.last().unwrap()[3], 4000);
    for q in &p {
        assert_eq!((q[0], q[2]), (0, 800));
        assert!(q[3] - q[1] <= 1200, "{q:?}");
    }
    for w in p.windows(2) {
        assert!(w[0][3] >= w[1][1] + 200, "neighbours overlap: {w:?}");
    }
    assert_eq!(strips::pieces(800, 1000), vec![[0, 0, 800, 1000]]);
}

#[cfg(feature = "onnx")]
mod with_models {
    use super::*;
    use holo_translate::mask::Mask;
    use holo_translate::page::Models;
    use holo_translate::reader::Reader;
    use holo_translate::{bubble, img, model, sorter, tracer};
    use image::{Rgb, RgbImage, imageops};

    fn models(dir: &std::path::Path, reader: &str, dict: &str) -> Models {
        let m = dir.join("models");
        Models {
            sorter: model::open(&m.join("v4s_float_0514.onnx")).unwrap(),
            tracer: model::open(&m.join("ctm384.onnx")).unwrap(),
            reader: Reader::open(model::open(&m.join(reader)).unwrap(), &m.join(dict)).unwrap(),
        }
    }

    #[test]
    fn bubble_shapes_on_a_white_page() {
        let a = holo_translate::assets();
        let p = a.join("data/ja/001ebedc/p01.jpg");
        if !p.is_file() {
            eprintln!("assets missing — skipping");
            return;
        }
        let im = img::load(&p).unwrap();
        let (w, h) = (im.width() as usize, im.height() as usize);
        let found = sorter::find(model::open(&a.join("models/v4s_float_0514.onnx")).unwrap().as_mut(), &im).unwrap();
        let texts: Vec<[usize; 4]> = found.iter().filter(|f| f.kind != sorter::Kind::Bubble).map(|f| f.box_).collect();
        let ink: Mask = tracer::ink(model::open(&a.join("models/ctm384.onnx")).unwrap().as_mut(), &im, &texts).unwrap();
        let gray = img::gray(&im);
        let bubbles: Vec<[usize; 4]> = found.iter().filter(|f| f.kind == sorter::Kind::Bubble).map(|f| f.box_).collect();
        assert_eq!(bubbles.len(), 9);
        let shaped = bubbles.iter().filter(|b| bubble::shape(&gray, w, h, **b, &texts, &ink).is_some()).count();
        assert!(shaped >= 8, "{shaped} of 9 bubbles got a shape");
    }

    #[test]
    fn box_seen_twice_is_kept_once() {
        // An 800x3000 strip with one bubble straddling the bottom edge of the
        // first piece, so the first piece sees only part of it.
        let a = holo_translate::assets();
        let p = a.join("data/ko/8034447a/p01.jpg");
        if !p.is_file() {
            eprintln!("assets missing — skipping");
            return;
        }
        let src = img::load(&p).unwrap();
        let mut strip = RgbImage::from_pixel(800, 3000, Rgb([255, 255, 255]));
        // The "그게 / 부모님한테 / 말하는 건 / 부끄럽잖아!!" text sits at x 1021..1234,
        // y 194..418 on the page; this crop puts it at y 1094..1318.
        let crop = imageops::crop_imm(&src, 700, 0, 650, 1000).to_image();
        imageops::replace(&mut strip, &crop, 0, 900);
        let mut m = models(&a, "ko.onnx", "ko.dict.txt");
        let got = page::read_page(&mut m, &strip, Script::Korean).unwrap();
        let hits: Vec<&str> = got.boxes.iter().map(|b| b.text.as_str()).filter(|t| t.contains("부끄") || t.contains("모님")).collect();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].contains("그게") && hits[0].contains("부끄럽잖아"), "{hits:?}");
        let ns: Vec<usize> = got.boxes.iter().map(|b| b.n).collect();
        assert_eq!(ns, (1..=got.boxes.len()).collect::<Vec<_>>());
    }
}

/// Captions on artwork set their two lines a few pixels apart; read as one
/// squashed line they lost letters and whole lines.
#[test]
fn close_set_caption_lines_are_read_whole() {
    let a = holo_translate::assets();
    let dir = a.join("data/layout");
    if std::env::var("MANGATL_TFLITE_LIB").is_err() || !dir.join("ja-p02.png").is_file() {
        eprintln!("assets or MANGATL_TFLITE_LIB missing — skipping");
        return;
    }
    let mut models = holo_translate::pack::open_models(&a.join("pack"), Script::Japanese).unwrap();
    let mut all = String::new();
    for f in ["ja-p00.png", "ja-p02.png"] {
        let im = holo_translate::img::load(&dir.join(f)).unwrap();
        for b in page::read_page(&mut models, &im, Script::Japanese).unwrap().boxes {
            all += &b.text;
            all.push('\n');
        }
    }
    for want in ["引退前の最後の日", "になると思う", "コーヒーの匂いがする", "子どもだ"] {
        assert!(all.contains(want), "{want:?} not read; got:\n{all}");
    }
}

/// A two-letter name in a column, read with its letters turned on their
/// side, came out as another name: sideways, 早 looks like 叶.
#[test]
fn a_short_column_is_read_with_its_letters_upright() {
    let a = holo_translate::assets();
    let dir = a.join("data/layout");
    if std::env::var("MANGATL_TFLITE_LIB").is_err() || !dir.join("zh-p01.jpg").is_file() {
        eprintln!("assets or MANGATL_TFLITE_LIB missing — skipping");
        return;
    }
    let mut models = holo_translate::pack::open_models(&a.join("pack"), Script::Chinese).unwrap();
    let mut read = |f: &str| -> String {
        let im = holo_translate::img::load(&dir.join(f)).unwrap();
        page::read_page(&mut models, &im, Script::Chinese).unwrap().boxes.iter().map(|b| b.text.clone() + "\n").collect()
    };
    let p0 = read("zh-p00.jpg");
    assert!(p0.contains("早苗"), "the name was misread:\n{p0}");
    assert!(p0.contains("我也没做什么…"), "a column's dots turned into something else:\n{p0}");
    let p1 = read("zh-p01.jpg");
    assert!(p1.contains("你们"), "a longer column changed:\n{p1}");
}

/// Columns set in a neat grid, letters evenly spaced both ways, look like
/// rows too. Reading the block a second way to split close rows must not
/// turn the columns into rows: every letter comes out right, in the wrong
/// order, and the reader is just as sure of it.
#[test]
fn columns_in_a_grid_are_read_down() {
    let a = holo_translate::assets();
    let dir = a.join("data/layout");
    if std::env::var("MANGATL_TFLITE_LIB").is_err() || !dir.join("ja-grid-p16.png").is_file() {
        eprintln!("assets or MANGATL_TFLITE_LIB missing — skipping");
        return;
    }
    let mut models = holo_translate::pack::open_models(&a.join("pack"), Script::Japanese).unwrap();
    let mut all = String::new();
    for f in ["ja-grid-p16.png", "ja-grid-p03.png"] {
        let im = holo_translate::img::load(&dir.join(f)).unwrap();
        for b in page::read_page(&mut models, &im, Script::Japanese).unwrap().boxes {
            all += &b.text;
            all.push('\n');
        }
    }
    for want in ["もしかして ケンジ", "転移者", "いや ジで", "だよ"] {
        assert!(all.contains(want), "{want:?} not read; got:\n{all}");
    }
}

/// "え!?" in its own balloon is one letter of Japanese, and was dropped with
/// the stray marks and sound effects.
#[test]
fn a_one_letter_cry_in_a_balloon_is_kept() {
    let a = holo_translate::assets();
    let dir = a.join("data/layout");
    if std::env::var("MANGATL_TFLITE_LIB").is_err() || !dir.join("ja-grid-p02.png").is_file() {
        eprintln!("assets or MANGATL_TFLITE_LIB missing — skipping");
        return;
    }
    let mut models = holo_translate::pack::open_models(&a.join("pack"), Script::Japanese).unwrap();
    let im = holo_translate::img::load(&dir.join("ja-grid-p02.png")).unwrap();
    let texts: Vec<String> = page::read_page(&mut models, &im, Script::Japanese).unwrap().boxes.into_iter().map(|b| b.text).collect();
    assert!(texts.iter().any(|t| t == "え！？"), "not kept: {texts:?}");
}

/// 元気に and してたか!? are two columns set so close that their letters
/// interlock: no clear line runs between them, so they were cut as one wide
/// column and read as 気！？.
#[test]
fn touching_columns_are_read_apart() {
    let a = holo_translate::assets();
    let dir = a.join("data/layout");
    if std::env::var("MANGATL_TFLITE_LIB").is_err() || !dir.join("ja-grid-p02.png").is_file() {
        eprintln!("assets or MANGATL_TFLITE_LIB missing — skipping");
        return;
    }
    let mut models = holo_translate::pack::open_models(&a.join("pack"), Script::Japanese).unwrap();
    let im = holo_translate::img::load(&dir.join("ja-grid-p02.png")).unwrap();
    let texts: Vec<String> = page::read_page(&mut models, &im, Script::Japanese).unwrap().boxes.into_iter().map(|b| b.text).collect();
    assert!(texts.iter().any(|t| t.starts_with("元気に ") && t.contains("たか！？")), "still merged: {texts:?}");
}

/// 結 and 構 are each a left and a right half; split down the middle the
/// column still looks like two columns. It must stay one.
#[test]
fn a_column_of_two_part_letters_is_not_split() {
    let a = holo_translate::assets();
    let p = a.join("data/ja/6c632843/p04.jpg");
    if std::env::var("MANGATL_TFLITE_LIB").is_err() || !p.is_file() {
        eprintln!("assets or MANGATL_TFLITE_LIB missing — skipping");
        return;
    }
    let mut models = holo_translate::pack::open_models(&a.join("pack"), Script::Japanese).unwrap();
    let im = holo_translate::img::load(&p).unwrap();
    let texts: Vec<String> = page::read_page(&mut models, &im, Script::Japanese).unwrap().boxes.into_iter().map(|b| b.text).collect();
    assert!(texts.iter().any(|t| t.contains("ギターって 結構")), "結構 was split: {texts:?}");
}
