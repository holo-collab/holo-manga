//! Big-screen mode: this part's state (filled in by its own task).
#![allow(dead_code)]

#[derive(Clone, Debug, Default)]
pub struct UpdatesState {}

use super::*;

impl AppState {
    pub(crate) fn bs_updates_targets(&self) -> Vec<Target> { Vec::new() }
    pub(crate) fn bs_updates_press(&mut self, _b: PadButton, _now_ms: u64, _db: &MangaDb) -> bool { false }
    pub(crate) fn bs_updates_hints(&self) -> Vec<(PadButton, &'static str)> { Vec::new() }
    pub(crate) fn bs_updates_scroll_room(&self) -> ScrollRoom { ScrollRoom { max: 0.0, area: self.big_content_rect() } }
    /// Reloads the list when the Updates tab is landed on.
    pub(crate) fn bs_updates_reload(&mut self, _db: &MangaDb) {}
}

/// The state for one of this page's samples; none built yet.
#[cfg(any(test, feature = "samples"))]
pub(crate) fn updates_sample(_kind: super::big_samples::BigKind, _s: super::modal_samples::SampleSetup) -> Option<(MangaDb, AppState)> {
    None
}
