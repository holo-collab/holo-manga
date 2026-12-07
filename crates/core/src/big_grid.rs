//! Big-screen mode: this part's state (filled in by its own task).
#![allow(dead_code)]

#[derive(Clone, Debug, Default)]
pub struct GridState {}

use super::*;

impl AppState {
    pub(crate) fn bs_grid_targets(&self) -> Vec<Target> { Vec::new() }
    pub(crate) fn bs_grid_press(&mut self, _b: PadButton, _now_ms: u64, _db: &MangaDb) -> bool { false }
    pub(crate) fn bs_grid_hints(&self) -> Vec<(PadButton, &'static str)> { Vec::new() }
    pub(crate) fn bs_grid_scroll_room(&self) -> ScrollRoom { ScrollRoom { max: 0.0, area: self.big_content_rect() } }
    /// Moves the grid's own motion on; true while it is still moving.
    pub(crate) fn bs_grid_step(&mut self, _dt: f32) -> bool { false }
}

/// The state for one of this page's samples; none built yet.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn grid_sample(_kind: super::big_samples::BigKind, _s: super::modal_samples::SampleSetup) -> Option<(MangaDb, AppState)> {
    None
}
