//! The runner gives the same answers as the reference run that produced the
//! saved outputs (ONNX Runtime from Python, `~/ocr-bench/tract/ref`).
#![cfg(feature = "onnx")]

use holo_translate::model::{self, Tensor};
use std::path::PathBuf;

fn refdir() -> Option<PathBuf> {
    let d = holo_translate::assets().join("tract/ref");
    if d.join("meta.json").is_file() { Some(d) } else { eprintln!("assets missing — skipping"); None }
}

fn f32s(p: PathBuf) -> Vec<f32> {
    std::fs::read(p).unwrap().chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

#[test]
fn comic_text_mask_matches_reference() {
    let Some(d) = refdir() else { return };
    let mut m = model::open(&d.join("ctm_s.onnx")).unwrap();
    let out = m.run(&[("x", Tensor::f32s(vec![1, 3, 384, 384], f32s(d.join("ctm_s.in0"))))]).unwrap();
    let got = out[0].f32s().unwrap();
    let want = f32s(d.join("ctm_s.out0"));
    assert_eq!(got.len(), want.len());
    let worst = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-4, "largest difference {worst}");
}

#[test]
fn japanese_reader_matches_reference() {
    let Some(d) = refdir() else { return };
    let mut m = model::open(&d.join("ja_manga_s320.onnx")).unwrap();
    let out = m.run(&[("x", Tensor::f32s(vec![1, 3, 48, 320], f32s(d.join("ja_manga_s320.in0"))))]).unwrap();
    let got = out[0].f32s().unwrap();
    let want = f32s(d.join("ja_manga_s320.out0"));
    let classes = *out[0].shape().last().unwrap();
    let best = |v: &[f32]| -> Vec<usize> {
        v.chunks(classes).map(|r| r.iter().enumerate().fold((0, f32::MIN), |b, (i, &x)| if x > b.1 { (i, x) } else { b }).0).collect()
    };
    let (a, b) = (best(got), best(&want));
    assert_eq!(a.len(), 40);
    assert_eq!(a, b);
}
