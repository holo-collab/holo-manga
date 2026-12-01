//! Whole bubbles from the golden pages, read line by line, match what the
//! reference tool read.
#![cfg(feature = "onnx")]

use holo_translate::lines::{self, Script};
use holo_translate::reader::Reader;
use holo_translate::{img, model, sorter, tracer};

fn norm(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace() && !"…・.。、!！?？~".contains(*c)).collect()
}

fn read_bubble(page: &str, near: [usize; 4], script: Script, model_file: &str, dict: &str) -> Option<String> {
    let a = holo_translate::assets();
    let p = a.join("data").join(page);
    if !p.is_file() || !a.join("models").join(model_file).is_file() {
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
    let ink = tracer::ink(model::open(&a.join("models/ctm384.onnx")).unwrap().as_mut(), &im, &texts).unwrap();
    let letters = lines::letters_only(&ink, &img::gray(&im), im.width() as usize, b);
    let cut = lines::cut(&letters, b, script);
    let mut th: Vec<usize> = cut.boxes.iter().map(|q| (q[2] - q[0]).min(q[3] - q[1])).collect();
    th.sort_unstable();
    let thickness = th[th.len() / 2];
    let mut r = Reader::open(model::open(&a.join("models").join(model_file)).unwrap(), &a.join("models").join(dict)).unwrap();
    let mut out = String::new();
    for q in &cut.boxes {
        out += &r.read(&im, *q, cut.vertical, thickness).unwrap();
    }
    Some(out)
}

#[test]
fn reads_golden_bubbles() {
    let cases = [
        ("ko/8034447a/p01.jpg", [1021, 194, 1234, 418], Script::Korean, "ko.onnx", "ko.dict.txt", "그게부모님한테말하는건부끄럽잖아"),
        ("zh/0911e3c7/p01.jpg", [1032, 1394, 1240, 1647], Script::Chinese, "v6small.onnx", "zh.dict.txt", "他都已经说我们可爱了旅行就不用去了吧"),
        ("ja/6c632843/p04.jpg", [149, 3406, 435, 3921], Script::Japanese, "ja_manga.onnx", "ja.dict.txt", "ギギターって結構高いんじゃ"),
    ];
    for (page, near, script, m, d, want) in cases {
        let Some(got) = read_bubble(page, near, script, m, d) else { return };
        assert_eq!(norm(&got), want, "{page}");
    }
}
