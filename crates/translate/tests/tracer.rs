#![cfg(feature = "onnx")]

use holo_translate::{img, model, tracer};

#[test]
fn marks_the_letters_in_a_bubble() {
    let a = holo_translate::assets();
    let (page, m) = (a.join("data/ko/8034447a/p01.jpg"), a.join("models/ctm384.onnx"));
    if !page.is_file() || !m.is_file() {
        eprintln!("assets missing — skipping");
        return;
    }
    let im = img::load(&page).unwrap();
    let b = [1021, 194, 1234, 418];
    let mut t = model::open(&m).unwrap();
    let ink = tracer::ink(t.as_mut(), &im, &[b]).unwrap();
    let (mut inside, mut outside) = (0usize, 0usize);
    let pad = (0.1 * 213.0) as usize + 2;
    for y in 0..ink.h {
        for x in 0..ink.w {
            if !ink.get(x, y) {
                continue;
            }
            if x >= b[0] && x < b[2] && y >= b[1] && y < b[3] {
                inside += 1;
            } else if x + pad < b[0] || x >= b[2] + pad || y + pad < b[1] || y >= b[3] + pad {
                outside += 1;
            }
        }
    }
    let area = (b[2] - b[0]) * (b[3] - b[1]);
    let share = inside as f64 / area as f64;
    assert!((0.08..=0.60).contains(&share), "marked share {share}");
    assert_eq!(outside, 0);
}
