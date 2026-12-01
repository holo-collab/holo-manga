use holo_translate::lines::Script;
use holo_translate::pack;

#[test]
fn installed_needs_core_and_both_reader_files() {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("pack-installed");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for f in pack::FILES_CORE.iter().chain(pack::reader_files(Script::Korean).iter()).chain(["ja.dict.txt"].iter()) {
        std::fs::write(d.join(f), b"x").unwrap();
    }
    assert_eq!(pack::installed(&d), vec![Script::Korean]);
    std::fs::remove_file(d.join("tracer.tflite")).unwrap();
    assert!(pack::installed(&d).is_empty());
    assert!(pack::installed(&d.join("missing")).is_empty());
}

#[test]
fn reader_files_are_named_per_language() {
    assert_eq!(pack::reader_files(Script::Japanese), ["reader-ja.tflite", "ja.dict.txt"]);
    assert_eq!(pack::reader_files(Script::Chinese), ["reader-zh.tflite", "zh.dict.txt"]);
    assert_eq!(pack::reader_files(Script::Korean), ["reader-ko.tflite", "ko.dict.txt"]);
}

#[test]
fn languages_map_to_scripts() {
    assert_eq!(Script::from_lang("ja"), Some(Script::Japanese));
    assert_eq!(Script::from_lang("JA"), Some(Script::Japanese));
    assert_eq!(Script::from_lang("ko"), Some(Script::Korean));
    assert_eq!(Script::from_lang("zh"), Some(Script::Chinese));
    assert_eq!(Script::from_lang("zh-Hant"), Some(Script::Chinese));
    assert_eq!(Script::from_lang("zh-hk"), Some(Script::Chinese));
    for l in ["en", "all", "", "jav"] {
        assert_eq!(Script::from_lang(l), None, "{l}");
    }
}
