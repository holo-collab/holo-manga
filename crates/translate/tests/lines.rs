use holo_translate::lines::{self, Script};
use holo_translate::mask::Mask;

/// Sorter and tracer on a golden page, then the text box that overlaps
/// `near` the most, cut into lines.
#[cfg(feature = "onnx")]
fn cut_golden(page: &str, near: [usize; 4], script: Script) -> Option<lines::Lines> {
    use holo_translate::{img, model, sorter, tracer};
    let a = holo_translate::assets();
    let p = a.join("data").join(page);
    if !p.is_file() || !a.join("models/ctm384.onnx").is_file() {
        eprintln!("assets missing — skipping");
        return None;
    }
    let im = img::load(&p).unwrap();
    let found = sorter::find(model::open(&a.join("models/v4s_float_0514.onnx")).unwrap().as_mut(), &im).unwrap();
    let texts: Vec<[usize; 4]> = found.iter().filter(|f| f.kind != sorter::Kind::Bubble).map(|f| f.box_).collect();
    let overlap = |b: &[usize; 4]| {
        let w = b[2].min(near[2]).saturating_sub(b[0].max(near[0]));
        let h = b[3].min(near[3]).saturating_sub(b[1].max(near[1]));
        w * h
    };
    let b = *texts.iter().max_by_key(|b| overlap(b)).unwrap();
    assert!(overlap(&b) > 0, "no text box near {near:?}");
    let ink = tracer::ink(model::open(&a.join("models/ctm384.onnx")).unwrap().as_mut(), &im, &texts).unwrap();
    let gray = img::gray(&im);
    let letters = lines::letters_only(&ink, &gray, im.width() as usize, b);
    Some(lines::cut(&letters, b, script))
}

#[cfg(feature = "onnx")]
#[test]
fn korean_short_centred_lines_stay_horizontal() {
    let Some(l) = cut_golden("ko/8034447a/p01.jpg", [614, 1298, 712, 1489], Script::Korean) else { return };
    assert!(!l.vertical);
    assert_eq!(l.boxes.len(), 4, "{:?}", l.boxes);
}

#[cfg(feature = "onnx")]
#[test]
fn staggered_chinese_columns_split() {
    let Some(l) = cut_golden("zh/0911e3c7/p01.jpg", [176, 878, 274, 1186], Script::Chinese) else { return };
    assert!(l.vertical);
    assert_eq!(l.boxes.len(), 2, "{:?}", l.boxes);
}

#[cfg(feature = "onnx")]
#[test]
fn japanese_three_columns() {
    let Some(l) = cut_golden("ja/6c632843/p04.jpg", [149, 3406, 435, 3921], Script::Japanese) else { return };
    assert!(l.vertical);
    assert_eq!(l.boxes.len(), 3, "{:?}", l.boxes);
}

#[test]
fn ruby_is_dropped() {
    // Two 40-px columns of "letters" and a thin 12-px column of ruby beside the first.
    let mut m = Mask::new(200, 300);
    let mut col = |x0: usize, x1: usize| {
        for y in (20..280).filter(|y| y % 30 < 24) {
            for x in x0..x1 {
                m.set(x, y, true);
            }
        }
    };
    col(140, 180);
    col(122, 134);
    col(40, 80);
    let l = lines::cut(&m, [0, 0, 200, 300], Script::Japanese);
    assert!(l.vertical);
    assert_eq!(l.boxes.len(), 2, "{:?}", l.boxes);
    assert!(l.boxes[0][0] >= 140, "right-hand column first: {:?}", l.boxes);
}

#[cfg(feature = "onnx")]
#[test]
fn short_line_beside_long_ones_is_kept() {
    // "그게" over three much longer lines.
    let Some(l) = cut_golden("ko/8034447a/p01.jpg", [1021, 194, 1234, 418], Script::Korean) else { return };
    assert!(!l.vertical);
    assert_eq!(l.boxes.len(), 4, "{:?}", l.boxes);
    assert!(l.boxes[0][1] < 230, "first line starts near the top: {:?}", l.boxes);
}
