//! The reader's keyboard, for the desktop: arrows, Page Up/Down, Space, Home and End.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderKey {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Space,
    Home,
    End,
}

impl AppState {
    /// Turns the page or scrolls the strip for a key. False when it isn't the reader's.
    pub fn reader_key(&mut self, key: ReaderKey, now_ms: i64, db: &MangaDb) -> bool {
        if self.screen != Screen::Reader {
            return false;
        }
        let Some(r) = self.reader.as_mut() else { return false };
        if r.pages.is_empty() {
            return false;
        }
        use ReaderKey::*;
        if r.mode == ReaderMode::Webtoon {
            let step = self.height * 0.85;
            let max = r.strip_max_scroll.max(0.0);
            r.strip_anchor = None;
            r.strip_scroll = match key {
                Down | PageDown | Space | Right => r.strip_scroll + step,
                Up | PageUp | Left => r.strip_scroll - step,
                Home => 0.0,
                End => max,
            }
            .clamp(0.0, max);
            return true;
        }
        let last = r.pages.len() - 1;
        let jump = match key {
            Home => Some(0),
            End => Some(last),
            _ => None,
        };
        if let Some(to) = jump {
            r.current_page = to;
            r.zoom = 1.0;
            r.pan_x = 0.0;
            r.pan_y = 0.0;
            self.save_reader_progress(now_ms, db);
            self.queue_reader_preloads();
            return true;
        }
        let rtl = r.mode == ReaderMode::Rtl;
        let forward = match key {
            Right => !rtl,
            Left => rtl,
            Down | PageDown | Space => true,
            _ => false,
        };
        self.reader_step_page(if forward { 1 } else { -1 }, now_ms, db);
        true
    }
}
