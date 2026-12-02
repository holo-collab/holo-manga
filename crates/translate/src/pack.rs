//! The downloaded model pack: which languages it can read, and opening it.

use crate::lines::Script;
use crate::model::tflite::{self, Backend};
use crate::page::Models;
use crate::reader::Reader;
use anyhow::{Context, Result};
use std::path::Path;

/// Needed whatever the language.
pub const FILES_CORE: [&str; 2] = ["sorter.tflite", "tracer.tflite"];

/// The reader and its character list for one language.
pub fn reader_files(s: Script) -> [&'static str; 2] {
    match s {
        Script::Japanese => ["reader-ja.tflite", "ja.dict.txt"],
        Script::Korean => ["reader-ko.tflite", "ko.dict.txt"],
        // PP-OCRv6 small reads Latin letters as well as Chinese.
        Script::Chinese | Script::Latin => ["reader-zh.tflite", "zh.dict.txt"],
    }
}

/// The core files of the phone's pack (`onnx` false) or the desktop's.
pub fn files_core(onnx: bool) -> [&'static str; 2] {
    if onnx { ["sorter.onnx", "tracer.onnx"] } else { FILES_CORE }
}

/// A language's reader and character list in the phone's pack or the desktop's.
pub fn reader_files_for(s: Script, onnx: bool) -> [&'static str; 2] {
    let [reader, dict] = reader_files(s);
    if onnx { [reader.strip_suffix(".tflite").map_or(reader, onnx_name), dict] } else { [reader, dict] }
}

fn onnx_name(stem: &str) -> &'static str {
    match stem {
        "reader-ja" => "reader-ja.onnx",
        "reader-ko" => "reader-ko.onnx",
        _ => "reader-zh.onnx",
    }
}

/// True when `dir` holds the desktop's files and this build can run them.
fn is_onnx(dir: &Path) -> bool {
    cfg!(all(any(feature = "onnx", feature = "card"), not(target_os = "android"))) && files_core(true).iter().all(|f| dir.join(f).is_file())
}

/// The languages the pack in `dir` can read: both core files and the
/// language's two files present. The app checks each file's sum when it
/// downloads it; this only looks.
pub fn installed(dir: &Path) -> Vec<Script> {
    let onnx = is_onnx(dir);
    if !files_core(onnx).iter().all(|f| dir.join(f).is_file()) {
        return vec![];
    }
    [Script::Japanese, Script::Korean, Script::Chinese, Script::Latin]
        .into_iter()
        .filter(|s| reader_files_for(*s, onnx).iter().all(|f| dir.join(f).is_file()))
        .collect()
}

/// What each chip is called in a run's log.
fn chip_name(b: Backend) -> &'static str {
    match b {
        Backend::Cpu => "the processor",
        Backend::Gpu => "the graphics chip",
        Backend::Npu => "the AI chip",
    }
}

/// Open `path` on the first of `order` that takes it.
fn open_first(path: &Path, order: &[Backend]) -> Result<(Box<dyn crate::model::Model>, Backend)> {
    let mut last = None;
    for &b in order {
        match tflite::open_at(path, b) {
            Ok(m) => return Ok((m, b)),
            Err(e) => {
                log::info!("{} not on {}: {e:#}", path.display(), chip_name(b));
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no chip to open {} on", path.display())))
}

/// Open the models for `s` on the fastest chips that take them, and say
/// which: the tracer and the reader on the neural unit when Qualcomm's runtime
/// is there; the sorter on the processor (the neural unit will not prepare
/// it, and the processor is quick enough).
pub fn open_models_on_best(dir: &Path, s: Script) -> Result<(Models, String)> {
    #[cfg(all(feature = "card", not(target_os = "android")))]
    if is_onnx(dir) {
        let name = crate::model::card::card_name()?;
        return open_onnx(dir, s).map(|m| (m, format!("everything on the graphics card ({name})")));
    }
    #[cfg(all(feature = "onnx", not(feature = "card"), not(target_os = "android")))]
    if is_onnx(dir) {
        return open_onnx(dir, s).map(|m| (m, "everything on the processor".to_string()));
    }
    let [reader, dict] = reader_files(s);
    let npu = tflite::neural_unit_present();
    let tracer_order: &[Backend] = if npu { &[Backend::Npu, Backend::Gpu, Backend::Cpu] } else { &[Backend::Gpu, Backend::Cpu] };
    let reader_order: &[Backend] = if npu { &[Backend::Npu, Backend::Cpu] } else { &[Backend::Cpu] };
    let (sorter, sb) = open_first(&dir.join("sorter.tflite"), &[Backend::Cpu])?;
    let (tracer, tb) = open_first(&dir.join("tracer.tflite"), tracer_order)?;
    let (rm, rb) = open_first(&dir.join(reader), reader_order)?;
    let reader = Reader::open(rm, &dir.join(dict)).with_context(|| format!("opening the {s:?} reader"))?;
    let chips = format!("balloons on {}, text outline on {}, reader on {}", chip_name(sb), chip_name(tb), chip_name(rb));
    Ok((Models { sorter, tracer, reader }, chips))
}

/// Open the models for `s`. The tracer runs on the graphics chip when the
/// phone allows it, else on the processor; the sorter and reader run on the
/// processor, which is faster for them.
pub fn open_models(dir: &Path, s: Script) -> Result<Models> {
    #[cfg(all(any(feature = "onnx", feature = "card"), not(target_os = "android")))]
    if is_onnx(dir) {
        return open_onnx(dir, s);
    }
    let [reader, dict] = reader_files(s);
    let tracer_path = dir.join("tracer.tflite");
    let tracer = tflite::open_at(&tracer_path, Backend::Gpu).or_else(|e| {
        log::info!("tracer on the processor: {e:#}");
        tflite::open_at(&tracer_path, Backend::Cpu)
    })?;
    Ok(Models {
        sorter: tflite::open_at(&dir.join("sorter.tflite"), Backend::Cpu)?,
        tracer,
        reader: Reader::open(tflite::open_at(&dir.join(reader), Backend::Cpu)?, &dir.join(dict))
            .with_context(|| format!("opening the {s:?} reader"))?,
    })
}

/// The desktop's pack: on the graphics card when this build has the card engine, else
/// through ONNX Runtime on the processor (tests and tools).
#[cfg(all(any(feature = "onnx", feature = "card"), not(target_os = "android")))]
fn open_onnx(dir: &Path, s: Script) -> Result<Models> {
    #[cfg(feature = "card")]
    use crate::model::card::open as open_one;
    #[cfg(not(feature = "card"))]
    use crate::model::onnx::open_plain as open_one;
    let [reader, dict] = reader_files_for(s, true);
    Ok(Models {
        sorter: open_one(&dir.join("sorter.onnx")).context("opening the balloon finder")?,
        tracer: open_one(&dir.join("tracer.onnx")).context("opening the text outliner")?,
        reader: Reader::open(open_one(&dir.join(reader))?, &dir.join(dict)).with_context(|| format!("opening the {s:?} reader"))?,
    })
}
