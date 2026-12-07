//! Big-screen mode: this part's state (filled in by its own task).
#![allow(dead_code)]

#[derive(Clone, Debug, Default)]
pub struct TitleState {}

use super::*;

impl AppState {
    pub(crate) fn bs_title_targets(&self) -> Vec<Target> { Vec::new() }
    pub(crate) fn bs_title_press(&mut self, _b: PadButton, _now_ms: u64, _db: &MangaDb) -> bool { false }
    pub(crate) fn bs_title_hints(&self) -> Vec<(PadButton, &'static str)> { Vec::new() }
    pub(crate) fn bs_title_scroll_room(&self) -> ScrollRoom { ScrollRoom { max: 0.0, area: self.big_content_rect() } }
    pub(crate) fn bs_versions_targets(&self) -> Vec<Target> { Vec::new() }
    pub(crate) fn bs_versions_press(&mut self, _b: PadButton, _now_ms: u64, _db: &MangaDb) -> bool { false }
    pub(crate) fn bs_versions_hints(&self) -> Vec<(PadButton, &'static str)> { Vec::new() }
}

/// The state for one of this page's samples; none built yet.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn title_sample(_kind: super::big_samples::BigKind, _s: super::modal_samples::SampleSetup) -> Option<(MangaDb, AppState)> {
    None
}
