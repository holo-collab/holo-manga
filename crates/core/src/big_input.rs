//! Big-screen mode: reading controller buttons and timing their repeats.
#![allow(dead_code)]

use super::*;

#[derive(Clone, Debug, Default)]
pub struct InputTimer {}

impl AppState {
    /// A controller event. For now a button going down is a press, when the mode is on.
    pub fn big_input(&mut self, ev: PadEvent, now_ms: u64, db: &MangaDb) -> bool {
        match ev {
            PadEvent::Down(b) if self.big_on() => self.big_press(b, now_ms, db),
            _ => false,
        }
    }
}
