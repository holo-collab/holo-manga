//! Big-screen mode: the highlight glue (filled in by its own task).
#![allow(dead_code, unused_variables)]

use super::*;

impl AppState {
    pub fn big_focus_target(&mut self) -> Option<Target> { None }
    /// False means a deliberate edge.
    pub fn big_move(&mut self, d: Dir) -> bool { false }
    pub fn big_reveal(&mut self, r: Rect, room: ScrollRoom) {}
    pub fn big_page_jump(&mut self, down: bool) -> bool { false }
    pub fn big_tap(&mut self, x: f32, y: f32, now_ms: u64, db: &MangaDb) -> bool { false }
    pub fn big_wheel(&mut self, dy: f32) -> bool { false }
    /// kind: 0 down, 1 move, 2 up.
    pub fn big_touch(&mut self, kind: i32, x: f32, y: f32, now_ms: u64, db: &MangaDb) -> bool { false }
    pub(crate) fn big_step(&mut self, dt: f32) {}
    pub(crate) fn big_moving(&self) -> bool { false }
}
