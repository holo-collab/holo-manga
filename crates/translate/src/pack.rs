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

/// The languages the pack in `dir` can read: both core files and the
/// language's two files present. The app checks each file's sum when it
/// downloads it; this only looks.
pub fn installed(dir: &Path) -> Vec<Script> {
    if !FILES_CORE.iter().all(|f| dir.join(f).is_file()) {
        return vec![];
    }
    [Script::Japanese, Script::Korean, Script::Chinese, Script::Latin]
        .into_iter()
        .filter(|s| reader_files(*s).iter().all(|f| dir.join(f).is_file()))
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
