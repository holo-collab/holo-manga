//! The reader's bars with a mouse: moving it shows them, and they hide again a little after it
//! stops, unless it rests on a bar or something is open over the page. A click in the middle
//! still shows or hides them (see `toggle_reader_hud`). Nothing here keeps the app drawing:
//! the host asks [AppState::reader_hud_wake] for the one moment it must look again.

use super::*;

/// How long the bars stay after the mouse stops.
pub(crate) const READER_HUD_MS: u64 = 2_500;

impl AppState {
    /// The mouse moved to (x, y) over the reader on a computer. True when the bars appeared.
    pub fn reader_pointer_moved(&mut self, x: f32, y: f32, now: u64) -> bool {
        if !self.desktop || self.screen != Screen::Reader {
            return false;
        }
        let open_over = self.reader_sheet_open || self.jump_open || self.reader.as_ref().is_some_and(|r| r.hint);
        let x = x - self.frame_shift();
        let on_bar = self.reader_bar_zone(x, y);
        let Some(r) = self.reader.as_mut() else { return false };
        let was = r.hud_visible;
        r.hud_visible = true;
        r.hud_over = on_bar;
        // While it is on a bar, or something is open, the bars stay; else they hide when it rests.
        r.hud_until = if on_bar || open_over { None } else { Some(now + READER_HUD_MS) };
        !was
    }

    /// Where the bars are (whether or not they show now): resting there keeps them.
    fn reader_bar_zone(&self, x: f32, y: f32) -> bool {
        self.reader_top_bar().contains(x, y) || self.reader_bottom_bar().contains(x, y)
    }

    /// When the bars shown by the mouse are due to hide, if they are waiting to.
    pub fn reader_hud_wake(&self) -> Option<u64> {
        let r = self.reader.as_ref().filter(|r| r.hud_visible)?;
        if self.screen != Screen::Reader || self.reader_sheet_open || self.jump_open {
            return None;
        }
        r.hud_until
    }

    /// The host looks at the clock: hides the bars when their time is up. True when it did.
    pub fn reader_hud_tick(&mut self, now: u64) -> bool {
        let Some(at) = self.reader_hud_wake() else { return false };
        if now < at {
            return false;
        }
        match self.reader.as_mut() {
            Some(r) => {
                r.hud_visible = false;
                r.hud_until = None;
                r.hud_over = false;
                true
            }
            None => false,
        }
    }
}
