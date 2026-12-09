//! Which subtitle the player asks mpv for, and when. mpv answers `sub-add` with "error running
//! command" while no file is open yet, and `loadfile` returns at once, so a subtitle that comes
//! from the app before the video has opened would be refused and never shown. The queue holds
//! the latest wish until mpv says the file is loaded, then hands it out; a request mpv still
//! refuses is kept and tried again at the next restart of playback, a few times.

use std::path::PathBuf;

/// How often a refused subtitle is asked again.
const RETRIES: u32 = 3;

/// A wish: a subtitle file to show, or none (subtitles off).
pub type Wish = Option<PathBuf>;

#[derive(Debug, Default)]
pub struct SubQueue {
    /// mpv has said the file is open.
    open: bool,
    /// The newest wish that has not been done (yet).
    held: Option<Wish>,
    /// How many times the held wish was refused after the file was open.
    refused: u32,
}

impl SubQueue {
    /// The app asks for a subtitle. Returns what to send mpv now: the wish itself when the file
    /// is open, nothing when it is held until the file opens. A newer wish replaces an older one.
    pub fn ask(&mut self, wish: Wish) -> Option<Wish> {
        self.refused = 0;
        if self.open {
            self.held = None;
            Some(wish)
        } else {
            self.held = Some(wish);
            None
        }
    }

    /// mpv says the file is open: the wish that waited, if any, is sent now.
    pub fn file_loaded(&mut self) -> Option<Wish> {
        self.open = true;
        self.refused = 0;
        self.held.take()
    }

    /// mpv refused `wish` although the file was open: it is kept for the next try.
    pub fn refused(&mut self, wish: Wish) {
        if self.held.is_none() {
            self.held = Some(wish);
        }
    }

    /// Playback restarted (after a seek, a track change): a refused wish is asked again, up to
    /// `RETRIES` times.
    pub fn retry(&mut self) -> Option<Wish> {
        if !self.open || self.held.is_none() || self.refused >= RETRIES {
            return None;
        }
        self.refused += 1;
        self.held.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(n: &str) -> Wish {
        Some(PathBuf::from(n))
    }

    #[test]
    fn a_subtitle_that_comes_before_the_file_opens_waits_and_is_sent_when_it_has() {
        let mut q = SubQueue::default();
        assert_eq!(q.ask(f("a.srt")), None, "no file is open yet: nothing is sent");
        assert_eq!(q.file_loaded(), Some(f("a.srt")), "the file opened: now it goes");
        assert_eq!(q.file_loaded(), None, "and only once");
    }

    #[test]
    fn the_newest_wish_wins_while_waiting() {
        let mut q = SubQueue::default();
        q.ask(f("a.srt"));
        q.ask(None);
        q.ask(f("b.srt"));
        assert_eq!(q.file_loaded(), Some(f("b.srt")));
    }

    #[test]
    fn once_the_file_is_open_a_wish_goes_straight_out() {
        let mut q = SubQueue::default();
        assert_eq!(q.file_loaded(), None);
        assert_eq!(q.ask(f("a.srt")), Some(f("a.srt")));
        assert_eq!(q.ask(None), Some(None));
    }

    #[test]
    fn a_refused_subtitle_is_asked_again_at_the_next_restart_a_few_times_then_dropped() {
        let mut q = SubQueue::default();
        q.file_loaded();
        let w = q.ask(f("a.srt")).unwrap();
        q.refused(w);
        for _ in 0..RETRIES {
            let again = q.retry().expect("asked again");
            q.refused(again);
        }
        assert_eq!(q.retry(), None, "gives up after {RETRIES} more tries");
    }

    #[test]
    fn a_new_wish_replaces_a_refused_one_and_nothing_is_retried_before_the_file_opens() {
        let mut q = SubQueue::default();
        assert_eq!(q.retry(), None);
        q.file_loaded();
        let w = q.ask(f("a.srt")).unwrap();
        q.refused(w);
        assert_eq!(q.ask(f("b.srt")), Some(f("b.srt")));
        assert_eq!(q.retry(), None, "the old one is gone");
    }
}
