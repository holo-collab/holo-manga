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
    // PP-OCRv6 small reads Latin letters as well as Chinese: one file for both.
    assert_eq!(pack::reader_files(Script::Latin), ["reader-zh.tflite", "zh.dict.txt"]);
}

#[test]
fn latin_letter_languages_use_the_latin_reader() {
    for l in ["en", "EN", "id", "es", "es-419", "pt-br", "fr", "de", "it", "ms", "tl", "fil", "vi", "pl", "tr", "nl"] {
        assert_eq!(Script::from_lang(l), Some(Script::Latin), "{l}");
    }
}

#[test]
fn languages_map_to_scripts() {
    assert_eq!(Script::from_lang("ja"), Some(Script::Japanese));
    assert_eq!(Script::from_lang("JA"), Some(Script::Japanese));
    assert_eq!(Script::from_lang("ko"), Some(Script::Korean));
    assert_eq!(Script::from_lang("zh"), Some(Script::Chinese));
    assert_eq!(Script::from_lang("zh-Hant"), Some(Script::Chinese));
    assert_eq!(Script::from_lang("zh-hk"), Some(Script::Chinese));
    for l in ["all", "", "jav", "ru", "th", "ar"] {
        assert_eq!(Script::from_lang(l), None, "{l}");
    }
}

#[cfg(feature = "onnx")]
#[test]
fn a_desktop_pack_of_onnx_files_counts_as_installed() {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("pack-onnx-installed");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for f in pack::files_core(true).iter().chain(pack::reader_files_for(Script::Japanese, true).iter()) {
        std::fs::write(d.join(f), b"x").unwrap();
    }
    assert_eq!(pack::files_core(true), ["sorter.onnx", "tracer.onnx"]);
    assert_eq!(pack::reader_files_for(Script::Latin, true), ["reader-zh.onnx", "zh.dict.txt"]);
    assert_eq!(pack::installed(&d), vec![Script::Japanese]);
}

/// The desktop pack made by tools/convert-translate (HOLO_TL_ONNX_PACK, or pack-onnx under the assets).
#[cfg(feature = "onnx")]
#[test]
fn the_desktop_pack_opens_and_reads_a_page() {
    let p = std::env::var("HOLO_TL_ONNX_PACK").map(std::path::PathBuf::from).unwrap_or_else(|_| holo_translate::assets().join("pack-onnx"));
    if !p.join("sorter.onnx").is_file() {
        eprintln!("no desktop pack at {}: skipped", p.display());
        return;
    }
    software_card();
    let (mut m, chips) = pack::open_models_on_best(&p, Script::Japanese).unwrap();
    assert!(chips.contains(if cfg!(feature = "card") { "graphics card" } else { "processor" }), "{chips}");
    let page = holo_translate::img::load(&holo_translate::assets().join("data/ja/001ebedc/p01.jpg")).unwrap();
    let read = holo_translate::page::read_page(&mut m, &page, Script::Japanese).unwrap();
    let text: String = read.boxes.iter().map(|b| b.text.as_str()).collect();
    assert!(read.boxes.len() > 2 && text.chars().count() > 10, "{text}");
    // The other readers open too (the Korean one is saved in an old format).
    for s in [Script::Korean, Script::Chinese, Script::Latin] {
        pack::open_models(&p, s).unwrap_or_else(|e| panic!("{s:?}: {e:#}"));
    }
}

/// Card tests use the software Vulkan driver unless HOLO_INFER_REAL_GPU is set, so they
/// never compete with real work on the cards.
#[cfg(feature = "onnx")]
fn software_card() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let lvp = "/usr/share/vulkan/icd.d/lvp_icd.json";
        if cfg!(target_os = "linux") && std::env::var_os("HOLO_INFER_REAL_GPU").is_none() && std::path::Path::new(lvp).exists() {
            unsafe { std::env::set_var("VK_ICD_FILENAMES", lvp) };
        }
        unsafe { std::env::set_var("HOLO_INFER_ALLOW_SOFTWARE", "1") };
    });
}

/// Real pages read on the graphics card give the same boxes, words and wiped area as on
/// the processor.
#[cfg(all(feature = "onnx", feature = "card"))]
#[test]
fn the_graphics_card_reads_pages_as_the_processor_does() {
    use holo_translate::model::onnx::open_plain;
    use holo_translate::page::{Models, read_page};
    use holo_translate::reader::Reader;
    let p = std::env::var("HOLO_TL_ONNX_PACK").map(std::path::PathBuf::from).unwrap_or_else(|_| holo_translate::assets().join("pack-onnx"));
    if !p.join("sorter.onnx").is_file() {
        eprintln!("no desktop pack at {}: skipped", p.display());
        return;
    }
    software_card();
    let (mut card, _) = pack::open_models_on_best(&p, Script::Japanese).unwrap();
    let mut cpu = Models {
        sorter: open_plain(&p.join("sorter.onnx")).unwrap(),
        tracer: open_plain(&p.join("tracer.onnx")).unwrap(),
        reader: Reader::open(open_plain(&p.join("reader-ja.onnx")).unwrap(), &p.join("ja.dict.txt")).unwrap(),
    };
    let mut pages = 0;
    for book in ["001ebedc", "19296bcd", "6c632843", "a1bb6b82"] {
        for n in 0..2 {
            let path = holo_translate::assets().join(format!("data/ja/{book}/p{n:02}.jpg"));
            let Ok(page) = holo_translate::img::load(&path) else { continue };
            let a = read_page(&mut card, &page, Script::Japanese).unwrap();
            let b = read_page(&mut cpu, &page, Script::Japanese).unwrap();
            let words = |r: &holo_translate::page::PageText| r.boxes.iter().map(|b| (b.box_, b.text.clone())).collect::<Vec<_>>();
            assert_eq!(words(&a), words(&b), "{}", path.display());
            let (ia, ib) = (a.ink.bits.iter().filter(|&&x| x).count(), b.ink.bits.iter().filter(|&&x| x).count());
            assert!(ia.abs_diff(ib) * 1000 <= ib.max(1), "{}: {ia} wiped pixels on the card, {ib} on the processor", path.display());
            eprintln!("{}: {} boxes alike, {ia} and {ib} wiped pixels", path.display(), a.boxes.len());
            pages += 1;
        }
    }
    assert!(pages >= 4, "only {pages} pages found");
}
