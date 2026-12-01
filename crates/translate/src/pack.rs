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
        Script::Chinese => ["reader-zh.tflite", "zh.dict.txt"],
        Script::Korean => ["reader-ko.tflite", "ko.dict.txt"],
    }
}

/// The languages the pack in `dir` can read: both core files and the
/// language's two files present. The app checks each file's sum when it
/// downloads it; this only looks.
pub fn installed(dir: &Path) -> Vec<Script> {
    if !FILES_CORE.iter().all(|f| dir.join(f).is_file()) {
        return vec![];
    }
    [Script::Japanese, Script::Korean, Script::Chinese]
        .into_iter()
        .filter(|s| reader_files(*s).iter().all(|f| dir.join(f).is_file()))
        .collect()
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
