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
pub mod novel;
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

/// Where the test models and golden pages live: the folder named by
/// `HOLO_TL_ASSETS`, or `test-assets` next to where the tests run. They are too
/// large for the repository; tests that need them skip when they are missing.
pub fn assets() -> PathBuf {
    assets_from(std::env::var_os("HOLO_TL_ASSETS"))
}

fn assets_from(set: Option<std::ffi::OsString>) -> PathBuf {
    set.map(PathBuf::from).unwrap_or_else(|| PathBuf::from("test-assets"))
}

#[cfg(test)]
mod assets_tests {
    use super::assets_from;
    use std::ffi::OsString;
    use std::path::PathBuf;

    #[test]
    fn the_assets_folder_is_the_one_asked_for_or_a_relative_default() {
        assert_eq!(assets_from(Some(OsString::from("/data/x"))), PathBuf::from("/data/x"));
        let d = assets_from(None);
        assert!(d.is_relative(), "the default must not point into anyone's home folder");
    }
}
