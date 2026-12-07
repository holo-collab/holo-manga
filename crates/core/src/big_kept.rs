//! Big-screen mode: this part's state (filled in by its own task).
#![allow(dead_code)]

#[derive(Clone, Debug, Default)]
pub struct KeptState {}

use super::*;

impl AppState {
    pub(crate) fn bs_kept_targets(&self) -> Vec<Target> { Vec::new() }
    pub(crate) fn bs_kept_press(&mut self, _b: PadButton, _now_ms: u64, _db: &MangaDb) -> bool { false }
    pub(crate) fn bs_kept_hints(&self) -> Vec<(PadButton, &'static str)> { Vec::new() }
    pub(crate) fn bs_kept_scroll_room(&self) -> ScrollRoom { ScrollRoom { max: 0.0, area: self.big_content_rect() } }
}
