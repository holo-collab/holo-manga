//! Big-screen mode: this part's state (filled in by its own task).
#![allow(dead_code)]

#[derive(Clone, Debug, Default)]
pub struct MediaState {}

use super::*;

impl AppState {
    pub(crate) fn bs_reader_targets(&self) -> Vec<Target> { Vec::new() }
    pub(crate) fn bs_reader_press(&mut self, _b: PadButton, _now_ms: u64, _db: &MangaDb) -> bool { false }
    pub(crate) fn bs_reader_hints(&self) -> Vec<(PadButton, &'static str)> { Vec::new() }
    pub(crate) fn bs_reader_scroll_room(&self) -> ScrollRoom { ScrollRoom { max: 0.0, area: self.big_content_rect() } }
    pub(crate) fn bs_player_targets(&self) -> Vec<Target> { Vec::new() }
    pub(crate) fn bs_player_press(&mut self, _b: PadButton, _now_ms: u64, _db: &MangaDb) -> bool { false }
    pub(crate) fn bs_player_hints(&self) -> Vec<(PadButton, &'static str)> { Vec::new() }
    pub(crate) fn bs_player_scroll_room(&self) -> ScrollRoom { ScrollRoom { max: 0.0, area: self.big_content_rect() } }
    /// Moves the reader's and player's own motion on; true while still moving.
    pub(crate) fn bs_media_step(&mut self, _dt: f32) -> bool { false }
}
