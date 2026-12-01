#![cfg(feature = "onnx")]

use holo_translate::{img, model, sorter};

fn near(a: [usize; 4], b: [usize; 4], tol: usize) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tol)
}

#[test]
fn finds_the_bubbles_on_a_golden_page() {
    let a = holo_translate::assets();
    let (page, m) = (a.join("data/ja/001ebedc/p01.jpg"), a.join("models/v4s_float_0514.onnx"));
    if !page.is_file() || !m.is_file() {
        eprintln!("assets missing — skipping");
        return;
    }
    let mut s = model::open(&m).unwrap();
    let found = sorter::find(s.as_mut(), &img::load(&page).unwrap()).unwrap();
    let bubbles: Vec<_> = found.iter().filter(|f| f.kind == sorter::Kind::Bubble).map(|f| f.box_).collect();
    assert_eq!(bubbles.len(), 9, "{bubbles:?}");
    assert!(bubbles.iter().any(|b| near(*b, [194, 1020, 733, 1615], 3)), "{bubbles:?}");
    assert!(bubbles.iter().any(|b| near(*b, [2085, 144, 2789, 775], 3)), "{bubbles:?}");
}
