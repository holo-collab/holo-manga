//! The phone's models (converted to TensorFlow Lite) give the same answers as
//! the originals. Needs a desktop TensorFlow Lite library in
//! `MANGATL_TFLITE_LIB` and the converted pack in `HOLO_TL_PACK` (default
//! `<assets>/pack`); skipped without them.
#![cfg(feature = "onnx")]

use holo_translate::lines::{self, Script};
use holo_translate::model::{self, Tensor, tflite};
use holo_translate::reader::Reader;
use holo_translate::{img, sorter, tracer};
use std::path::PathBuf;

fn pack() -> Option<PathBuf> {
    let p = std::env::var("HOLO_TL_PACK").map(PathBuf::from).unwrap_or_else(|_| holo_translate::assets().join("pack"));
    if std::env::var("MANGATL_TFLITE_LIB").is_err() || !p.join("sorter.tflite").is_file() {
        eprintln!("no TensorFlow Lite library or no pack — skipping");
        return None;
    }
    Some(p)
}

fn tfl(p: &std::path::Path) -> Box<dyn model::Model> {
    tflite::open_at(p, tflite::Backend::Cpu).unwrap()
}

fn onnx(name: &str) -> Box<dyn model::Model> {
    model::open(&holo_translate::assets().join("models").join(name)).unwrap()
}

#[test]
fn sorter_boxes_match() {
    let Some(p) = pack() else { return };
    let page = img::load(&holo_translate::assets().join("data/ja/001ebedc/p01.jpg")).unwrap();
    let a = sorter::find(onnx("v4s_float_0514.onnx").as_mut(), &page).unwrap();
    let b = sorter::find(tfl(&p.join("sorter.tflite")).as_mut(), &page).unwrap();
    assert_eq!(a.len(), b.len());
    // Newer TensorFlow Lite matches exactly; the 2.17 desktop build these tests
    // use drifts a few pixels on this model, so allow half a percent of the page.
    let slack = page.width() as usize / 200;
    // Scores differ slightly, so the order can too: match each box to one of the same kind.
    for x in &a {
        let near = b.iter().any(|y| y.kind == x.kind && (0..4).all(|k| x.box_[k].abs_diff(y.box_[k]) <= slack));
        assert!(near, "no match for {:?} {:?}", x.kind, x.box_);
    }
}

#[test]
fn tracer_matches() {
    let Some(p) = pack() else { return };
    let x: Vec<f32> = (0..3 * 384 * 384usize).map(|i| ((i * 7919) % 256) as f32 / 255.0).collect();
    let run = |m: &mut dyn model::Model| m.run(&[("x", Tensor::f32s(vec![1, 3, 384, 384], x.clone()))]).unwrap()[0].f32s().unwrap().to_vec();
    let a = run(onnx("ctm384.onnx").as_mut());
    let b = run(tfl(&p.join("tracer.tflite")).as_mut());
    assert_eq!(a.len(), b.len());
    let worst = a.iter().zip(&b).map(|(u, v)| (u - v).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-3, "largest difference {worst}");
}

fn read(page: &str, near: [usize; 4], script: Script, reader: Box<dyn model::Model>, dict: &str) -> String {
    let a = holo_translate::assets();
    let im = img::load(&a.join("data").join(page)).unwrap();
    let found = sorter::find(onnx("v4s_float_0514.onnx").as_mut(), &im).unwrap();
    let texts: Vec<[usize; 4]> = found.iter().filter(|f| f.kind != sorter::Kind::Bubble).map(|f| f.box_).collect();
    let ov = |b: &[usize; 4]| b[2].min(near[2]).saturating_sub(b[0].max(near[0])) * b[3].min(near[3]).saturating_sub(b[1].max(near[1]));
    let b = *texts.iter().max_by_key(|b| ov(b)).unwrap();
    let ink = tracer::ink(onnx("ctm384.onnx").as_mut(), &im, &texts).unwrap();
    let cut = lines::cut(&lines::letters_only(&ink, &img::gray(&im), im.width() as usize, b), b, script);
    let mut th: Vec<usize> = cut.boxes.iter().map(|q| (q[2] - q[0]).min(q[3] - q[1])).collect();
    th.sort_unstable();
    let mut r = Reader::open(reader, &a.join("models").join(dict)).unwrap();
    cut.boxes.iter().map(|q| r.read(&im, *q, cut.vertical, th[th.len() / 2]).unwrap()).collect::<Vec<_>>().join(" ")
}

#[test]
fn readers_match() {
    let Some(p) = pack() else { return };
    for (page, near, script, onnx_name, tfl_name, dict) in [
        ("ko/8034447a/p01.jpg", [1021, 194, 1234, 418], Script::Korean, "ko.onnx", "reader-ko.tflite", "ko.dict.txt"),
        ("zh/0911e3c7/p01.jpg", [1032, 1394, 1240, 1647], Script::Chinese, "v6small.onnx", "reader-zh.tflite", "zh.dict.txt"),
        ("ja/6c632843/p04.jpg", [149, 3406, 435, 3921], Script::Japanese, "ja_manga.onnx", "reader-ja.tflite", "ja.dict.txt"),
    ] {
        let m = tfl(&p.join(tfl_name));
        assert_eq!(m.fixed_len("x", 3), Some(640), "{tfl_name} should take lines 640 wide, channels first");
        let want = read(page, near, script, onnx(onnx_name), dict);
        let got = read(page, near, script, m, dict);
        assert_eq!(got, want, "{page}");
    }
}

#[test]
fn pack_opens_without_a_graphics_chip() {
    let Some(p) = pack() else { return };
    // No graphics-chip library on a computer: the tracer falls back to the processor.
    let mut m = holo_translate::pack::open_models(&p, Script::Korean).unwrap();
    let page = img::load(&holo_translate::assets().join("data/ko/8034447a/p01.jpg")).unwrap();
    let got = holo_translate::page::read_page(&mut m, &page, Script::Korean).unwrap();
    assert!(got.boxes.iter().any(|b| b.text.contains("부끄럽")), "{:?}", got.boxes.iter().map(|b| &b.text).collect::<Vec<_>>());
}
