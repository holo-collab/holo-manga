//! Opening the pack when the phone's neural unit may be there. On a computer
//! there is none, so these check that the pack still opens and says where
//! each model ended up.

use holo_translate::lines::Script;
use holo_translate::model::tflite;
use std::path::PathBuf;

fn pack() -> Option<PathBuf> {
    let p = holo_translate::assets().join("pack");
    // Needs a desktop TensorFlow Lite library, as the other pack tests do.
    (std::env::var("MANGATL_TFLITE_LIB").is_ok() && p.join("sorter.tflite").is_file()).then_some(p)
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("holo_nu_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn an_empty_runtime_folder_is_not_a_neural_unit() {
    let d = tmp("empty");
    assert!(!tflite::neural_unit_files_in(&d));
    std::fs::write(d.join("libQnnHtp.so"), b"x").unwrap();
    assert!(!tflite::neural_unit_files_in(&d), "the delegate is needed too");
    std::fs::write(d.join("libQnnTFLiteDelegate.so"), b"x").unwrap();
    assert!(tflite::neural_unit_files_in(&d));
}

#[test]
fn a_broken_runtime_falls_back_and_says_so() {
    let Some(p) = pack() else { return };
    // Files that look like Qualcomm's runtime but are not: opening on the
    // neural unit fails, and the models land on the processor.
    let d = tmp("broken");
    std::fs::write(d.join("libQnnHtp.so"), b"not a library").unwrap();
    std::fs::write(d.join("libQnnTFLiteDelegate.so"), b"not a library").unwrap();
    tflite::use_neural_unit(d.clone(), d.join("cache"));
    let (mut m, chips) = holo_translate::pack::open_models_on_best(&p, Script::Korean).unwrap();
    assert_eq!(chips, "balloons on the processor, text outline on the processor, reader on the processor");
    let page = holo_translate::img::load(&holo_translate::assets().join("data/ko/8034447a/p01.jpg")).unwrap();
    let got = holo_translate::page::read_page(&mut m, &page, Script::Korean).unwrap();
    assert!(got.boxes.iter().any(|b| b.text.contains("부끄럽")));
}
