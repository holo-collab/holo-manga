//! Translating downloaded chapters.
//!
//! A page goes through these steps: find the bubbles and the text, mark the
//! letters, cut the text into lines, read each line, send the words to the
//! online model the user chose, then wipe the old text and letter the new.
//! Only words leave the phone, never pictures.

pub mod bubble;
pub mod chapter;
pub mod font;
pub mod img;
pub mod inpaint;
pub mod lines;
pub mod mask;
pub mod model;
pub mod pack;
pub mod page;
pub mod prompt;
pub mod provider;
pub mod reader;
pub mod render;
pub mod sorter;
pub mod strips;
pub mod tracer;
pub mod worker;

use std::path::PathBuf;

/// Where the test models and golden pages live. They are too large for the
/// repository; tests that need them skip when they are missing.
pub fn assets() -> PathBuf {
    std::env::var("HOLO_TL_ASSETS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/home/debian/ocr-bench"))
}
