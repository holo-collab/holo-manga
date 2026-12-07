//! Big-screen mode: this part's state (filled in by its own task).
#![allow(dead_code)]

#[derive(Clone, Debug, Default)]
pub struct BigOptions {}

use super::*;

impl AppState {
    pub(crate) fn bs_menu_targets(&self) -> Vec<Target> { Vec::new() }
    pub(crate) fn bs_menu_press(&mut self, _b: PadButton, _now_ms: u64, _db: &MangaDb) -> bool { false }
    pub(crate) fn bs_menu_hints(&self) -> Vec<(PadButton, &'static str)> { Vec::new() }
    pub(crate) fn bs_options_targets(&self) -> Vec<Target> { Vec::new() }
    pub(crate) fn bs_options_press(&mut self, _b: PadButton, _now_ms: u64, _db: &MangaDb) -> bool { false }
    pub(crate) fn bs_options_hints(&self) -> Vec<(PadButton, &'static str)> { Vec::new() }
}

/// The state for one of this page's samples; none built yet.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn menu_sample(_kind: super::big_samples::BigKind, _s: super::modal_samples::SampleSetup) -> Option<(MangaDb, AppState)> {
    None
}
