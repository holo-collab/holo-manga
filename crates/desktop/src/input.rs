//! Mouse to finger: the shared app understands touches, so wheel turns become short
//! drags and mouse drags carry the speed they were let go at.

use std::collections::VecDeque;

/// One finger event for the app, in window pixels; speeds in pixels a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Down(f32, f32),
    Move(f32, f32),
    Up { x: f32, y: f32, vx: f32, vy: f32 },
}

/// How long the wheel must rest before its drag lets go.
const WHEEL_REST_MS: u64 = 120;

/// Wheel turns as one drag. Turns are saved up until they pass the app's tap slop,
/// so a nudge of the wheel never counts as a tap.
pub struct Wheel {
    slop: f32,
    saved: (f32, f32),
    start: (f32, f32),
    finger: Option<(f32, f32)>,
    last_ms: u64,
}

impl Wheel {
    pub fn new(slop: f32) -> Wheel {
        Wheel { slop, saved: (0.0, 0.0), start: (0.0, 0.0), finger: None, last_ms: 0 }
    }

    pub fn active(&self) -> bool {
        self.finger.is_some() || self.saved != (0.0, 0.0)
    }

    /// The wheel turned by (dx, dy) pixels of finger movement with the pointer at (x, y).
    pub fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32, now_ms: u64) -> Vec<Touch> {
        self.last_ms = now_ms;
        if let Some((fx, fy)) = self.finger {
            let to = (fx + dx, fy + dy);
            self.finger = Some(to);
            return vec![Touch::Move(to.0, to.1)];
        }
        if self.saved == (0.0, 0.0) {
            self.start = (x, y);
        }
        self.saved = (self.saved.0 + dx, self.saved.1 + dy);
        if self.saved.0.hypot(self.saved.1) <= self.slop {
            return Vec::new();
        }
        let to = (self.start.0 + self.saved.0, self.start.1 + self.saved.1);
        self.finger = Some(to);
        self.saved = (0.0, 0.0);
        vec![Touch::Down(self.start.0, self.start.1), Touch::Move(to.0, to.1)]
    }

    /// Call often: once the wheel has rested, its drag lets go without a fling.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Touch> {
        if now_ms.saturating_sub(self.last_ms) < WHEEL_REST_MS {
            return Vec::new();
        }
        self.saved = (0.0, 0.0);
        match self.finger.take() {
            Some((x, y)) => vec![Touch::Up { x, y, vx: 0.0, vy: 0.0 }],
            None => Vec::new(),
        }
    }
}

/// The speed of a mouse drag, from its last tenth of a second.
#[derive(Default)]
pub struct Velocity {
    samples: VecDeque<(u64, f32, f32)>,
}

impl Velocity {
    const WINDOW_MS: u64 = 100;
    /// Held still this long before letting go: no fling.
    const STILL_MS: u64 = 50;

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    pub fn add(&mut self, now_ms: u64, x: f32, y: f32) {
        self.samples.push_back((now_ms, x, y));
        while self.samples.front().is_some_and(|s| now_ms.saturating_sub(s.0) > Self::WINDOW_MS) {
            self.samples.pop_front();
        }
    }

    pub fn get(&self, now_ms: u64) -> (f32, f32) {
        let (Some(first), Some(last)) = (self.samples.front(), self.samples.back()) else { return (0.0, 0.0) };
        if now_ms.saturating_sub(last.0) > Self::STILL_MS || last.0 == first.0 {
            return (0.0, 0.0);
        }
        let secs = (last.0 - first.0) as f32 / 1000.0;
        ((last.1 - first.1) / secs, (last.2 - first.2) / secs)
    }
}

/// The reader's key for a key press, if it has one.
pub fn reader_key_for(key: &winit::keyboard::Key) -> Option<manga_core::ui::ReaderKey> {
    use manga_core::ui::ReaderKey as R;
    use winit::keyboard::{Key, NamedKey as N};
    match key {
        Key::Named(N::ArrowLeft) => Some(R::Left),
        Key::Named(N::ArrowRight) => Some(R::Right),
        Key::Named(N::ArrowUp) => Some(R::Up),
        Key::Named(N::ArrowDown) => Some(R::Down),
        Key::Named(N::PageUp) => Some(R::PageUp),
        Key::Named(N::PageDown) => Some(R::PageDown),
        Key::Named(N::Space) => Some(R::Space),
        Key::Named(N::Home) => Some(R::Home),
        Key::Named(N::End) => Some(R::End),
        Key::Character(c) if c.as_str() == " " => Some(R::Space),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manga_core::ui::ReaderKey;
    use winit::keyboard::{Key, NamedKey};

    #[test]
    fn reading_keys_are_the_arrows_page_keys_space_home_and_end() {
        let k = |n| reader_key_for(&Key::Named(n));
        assert_eq!(k(NamedKey::ArrowRight), Some(ReaderKey::Right));
        assert_eq!(k(NamedKey::ArrowLeft), Some(ReaderKey::Left));
        assert_eq!(k(NamedKey::ArrowDown), Some(ReaderKey::Down));
        assert_eq!(k(NamedKey::PageUp), Some(ReaderKey::PageUp));
        assert_eq!(k(NamedKey::Space), Some(ReaderKey::Space));
        assert_eq!(k(NamedKey::End), Some(ReaderKey::End));
        assert_eq!(reader_key_for(&Key::Character(" ".into())), Some(ReaderKey::Space));
        assert_eq!(k(NamedKey::Enter), None);
        assert_eq!(reader_key_for(&Key::Character("a".into())), None);
    }

    #[test]
    fn small_wheel_turns_send_nothing_and_are_forgotten_after_a_pause() {
        let mut w = Wheel::new(30.0);
        assert!(w.scroll(100.0, 200.0, 0.0, 10.0, 0).is_empty());
        assert!(w.scroll(100.0, 200.0, 0.0, 10.0, 10).is_empty());
        assert!(w.tick(200).is_empty());
        assert!(w.scroll(100.0, 200.0, 0.0, 25.0, 300).is_empty(), "the earlier 20 px were forgotten");
    }

    #[test]
    fn a_turn_past_the_slop_drags_from_the_pointer_and_lets_go_after_a_pause() {
        let mut w = Wheel::new(30.0);
        assert!(w.scroll(100.0, 200.0, 0.0, 20.0, 0).is_empty());
        assert_eq!(w.scroll(100.0, 200.0, 0.0, 20.0, 10), vec![Touch::Down(100.0, 200.0), Touch::Move(100.0, 240.0)]);
        assert_eq!(w.scroll(150.0, 90.0, 0.0, -100.0, 20), vec![Touch::Move(100.0, 140.0)], "same drag, pointer ignored");
        assert!(w.tick(100).is_empty(), "still turning");
        assert_eq!(w.tick(200), vec![Touch::Up { x: 100.0, y: 140.0, vx: 0.0, vy: 0.0 }]);
        assert!(w.tick(300).is_empty());
    }

    #[test]
    fn a_drag_let_go_while_moving_keeps_its_speed() {
        let mut v = Velocity::default();
        for i in 0..10u64 {
            v.add(i * 10, 0.0, i as f32 * 10.0);
        }
        let (vx, vy) = v.get(90);
        assert_eq!(vx, 0.0);
        assert!((vy - 1000.0).abs() < 1.0, "{vy}");
    }

    #[test]
    fn a_drag_held_still_before_letting_go_has_no_speed() {
        let mut v = Velocity::default();
        v.add(0, 0.0, 0.0);
        v.add(10, 0.0, 50.0);
        assert_eq!(v.get(200), (0.0, 0.0));
    }
}
