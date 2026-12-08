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

/// What a key press does in a text box.
#[derive(Debug, PartialEq, Eq)]
pub enum TextKey {
    Type(String),
    Paste,
    Copy,
    Cut,
    SelectAll,
    Backspace,
    /// A caret move or deletion.
    Edit(crate::prompt::Edit),
    Nothing,
}

/// A key press in a text box: with Ctrl (Cmd on a Mac) a letter is a shortcut and never
/// typed; otherwise the text the key makes is typed.
pub fn text_key(key: &winit::keyboard::Key, text: Option<&str>, ctrl: bool) -> TextKey {
    use winit::keyboard::{Key, NamedKey as N};
    use crate::prompt::Edit as E;
    let edit = |plain, with_ctrl| TextKey::Edit(if ctrl { with_ctrl } else { plain });
    match key {
        Key::Named(N::Paste) => return TextKey::Paste,
        Key::Named(N::Copy) => return TextKey::Copy,
        Key::Named(N::Cut) => return TextKey::Cut,
        Key::Named(N::ArrowLeft) => return edit(E::Left, E::WordLeft),
        Key::Named(N::ArrowRight) => return edit(E::Right, E::WordRight),
        Key::Named(N::Home) => return TextKey::Edit(E::Home),
        Key::Named(N::End) => return TextKey::Edit(E::End),
        Key::Named(N::Delete) => return edit(E::Delete, E::WordDelete),
        Key::Named(N::Backspace) if ctrl => return TextKey::Edit(E::WordBackspace),
        Key::Named(N::Backspace) => return TextKey::Backspace,
        _ => {}
    }
    if ctrl {
        return match key {
            Key::Character(c) => match c.to_lowercase().as_str() {
                "v" => TextKey::Paste,
                "c" => TextKey::Copy,
                "x" => TextKey::Cut,
                "a" => TextKey::SelectAll,
                _ => TextKey::Nothing,
            },
            _ => TextKey::Nothing,
        };
    }
    match text.filter(|t| !t.is_empty() && !t.chars().any(char::is_control)) {
        Some(t) => TextKey::Type(t.to_string()),
        None => TextKey::Nothing,
    }
}

/// Clipboard text for a one-line box: line breaks and tabs become spaces, other control
/// characters go, and the ends are trimmed.
/// A key press in a text box on a Mac: Cmd+arrow goes to the line's start or end and
/// Option moves or deletes a word, as in every Mac app; Cmd letters are the shortcuts.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn mac_text_key(key: &winit::keyboard::Key, text: Option<&str>, cmd: bool, option: bool) -> TextKey {
    use winit::keyboard::{Key, NamedKey as N};
    use crate::prompt::Edit as E;
    match key {
        Key::Named(N::ArrowLeft) if cmd => TextKey::Edit(E::Home),
        Key::Named(N::ArrowRight) if cmd => TextKey::Edit(E::End),
        Key::Named(N::ArrowLeft | N::ArrowRight | N::Backspace | N::Delete) if option => text_key(key, text, true),
        _ => text_key(key, text, cmd),
    }
}

pub fn pasted(text: &str) -> String {
    let one_line: String = text.replace("\r\n", " ").chars().filter_map(|c| match c {
        '\n' | '\r' | '\t' => Some(' '),
        c if c.is_control() => None,
        c => Some(c),
    }).collect();
    one_line.trim().to_string()
}

/// How far a key scrolls a list, in the wheel's terms (negative goes down the page): an
/// arrow is one wheel notch, Page Down and Space most of a screen, End and Home all the way.
pub fn scroll_for(key: manga_core::ui::ReaderKey, page_h: f32, density: f32) -> Option<f32> {
    use manga_core::ui::ReaderKey as R;
    let notch = 60.0 * density;
    let page = (page_h * 0.85).round();
    Some(match key {
        R::Down => -notch,
        R::Up => notch,
        R::PageDown | R::Space => -page,
        R::PageUp => page,
        R::End => -page_h * 50.0,
        R::Home => page_h * 50.0,
        _ => return None,
    })
}

/// What a key press does across the whole window, before the screen's own keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowKey {
    Shortcut(manga_core::ui::Shortcut),
    /// Alt+Left (Cmd+[ on a Mac): as Esc or the back arrow.
    Back,
    /// Cmd+W on a Mac: the window closes.
    Close,
    /// Ctrl+Cmd+F on a Mac: full screen on or off.
    Fullscreen,
}

/// The Mac's own window keys: `cmd` is the Command key, `ctrl` the Control key.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn mac_window_key(key: &winit::keyboard::Key, cmd: bool, ctrl: bool) -> Option<WindowKey> {
    let winit::keyboard::Key::Character(c) = key else { return None };
    match (c.to_lowercase().as_str(), cmd, ctrl) {
        ("w", true, false) => Some(WindowKey::Close),
        ("f", true, true) => Some(WindowKey::Fullscreen),
        _ => None,
    }
}

/// Ctrl+F searches, F5 (or Ctrl+R) loads again, Ctrl+1 to Ctrl+5 pick a tab, Alt+Left goes back.
pub fn window_key_for(key: &winit::keyboard::Key, ctrl: bool, alt: bool) -> Option<WindowKey> {
    use manga_core::ui::Shortcut as S;
    use winit::keyboard::{Key, NamedKey as N};
    match key {
        Key::Named(N::F5) => Some(WindowKey::Shortcut(S::Refresh)),
        Key::Named(N::ArrowLeft) if alt && !ctrl => Some(WindowKey::Back),
        Key::Character(c) if ctrl && !alt => match c.to_lowercase().as_str() {
            "[" => Some(WindowKey::Back),
            "f" => Some(WindowKey::Shortcut(S::Search)),
            "r" => Some(WindowKey::Shortcut(S::Refresh)),
            n @ ("1" | "2" | "3" | "4" | "5") => Some(WindowKey::Shortcut(S::Tab(n.parse::<usize>().unwrap() - 1))),
            _ => None,
        },
        _ => None,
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

/// Big-screen mode's keyboard twin: the keys that act as controller buttons. Arrows move,
/// Enter is A, Escape and Backspace are B, X and Y are themselves, Tab and Shift+Tab are
/// the right and left shoulder, Page Up and Page Down are the triggers, M is Menu.
pub fn big_key_for(key: &winit::keyboard::Key, shift: bool) -> Option<manga_core::ui::PadButton> {
    use manga_core::ui::{Dir, PadButton as P};
    use winit::keyboard::{Key, NamedKey};
    Some(match key {
        Key::Named(NamedKey::ArrowUp) => P::Pad(Dir::Up),
        Key::Named(NamedKey::ArrowDown) => P::Pad(Dir::Down),
        Key::Named(NamedKey::ArrowLeft) => P::Pad(Dir::Left),
        Key::Named(NamedKey::ArrowRight) => P::Pad(Dir::Right),
        Key::Named(NamedKey::Enter) => P::A,
        Key::Named(NamedKey::Escape | NamedKey::Backspace) => P::B,
        Key::Named(NamedKey::Tab) if shift => P::LB,
        Key::Named(NamedKey::Tab) => P::RB,
        Key::Named(NamedKey::PageUp) => P::LT,
        Key::Named(NamedKey::PageDown) => P::RT,
        Key::Character(c) if c.eq_ignore_ascii_case("x") => P::X,
        Key::Character(c) if c.eq_ignore_ascii_case("y") => P::Y,
        Key::Character(c) if c.eq_ignore_ascii_case("m") => P::Menu,
        _ => return None,
    })
}

/// What a key does while the window is deciding between big-screen mode and the normal
/// interface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BigKey {
    /// Not ours: the normal key handling goes on.
    Pass,
    /// F10, or Cmd+Esc on a Mac: leave big-screen mode.
    Leave,
    /// A controller button's twin.
    Press(manga_core::ui::PadButton),
}

/// The key the menu names for leaving big-screen mode: F10 is a media key on a Mac keyboard,
/// so the Mac names Cmd+Esc (F10 works there too, for a keyboard that sends it plain).
pub fn leave_key_label(mac: bool) -> &'static str {
    if mac { "Cmd+Esc" } else { "F10" }
}

/// Routes a key: with the mode off nothing is ours, so the keyboard works exactly as before.
/// `cmd` is the Command key held on a Mac (always false elsewhere): with Esc it leaves the mode.
pub fn big_key_route(big_on: bool, key: &winit::keyboard::Key, shift: bool, cmd: bool) -> BigKey {
    use winit::keyboard::{Key, NamedKey};
    if !big_on {
        return BigKey::Pass;
    }
    if matches!(key, Key::Named(NamedKey::F10)) || (cmd && matches!(key, Key::Named(NamedKey::Escape))) {
        return BigKey::Leave;
    }
    big_key_for(key, shift).map_or(BigKey::Pass, BigKey::Press)
}

#[cfg(test)]
mod tests {
    #[test]
    fn with_the_mode_off_no_key_is_taken() {
        use winit::keyboard::{Key, NamedKey as N};
        let keys = [N::ArrowUp, N::ArrowDown, N::ArrowLeft, N::ArrowRight, N::Enter, N::Escape, N::Backspace, N::Tab, N::PageUp, N::PageDown, N::F10, N::F11];
        for k in keys {
            for shift in [false, true] {
                assert_eq!(big_key_route(false, &Key::Named(k), shift, false), BigKey::Pass, "{k:?}");
            }
        }
        for c in ["x", "y", "m", "X", "a"] {
            assert_eq!(big_key_route(false, &Key::Character(c.into()), false, false), BigKey::Pass, "{c}");
        }
    }

    #[test]
    fn with_the_mode_on_f10_leaves_and_twin_keys_press() {
        use manga_core::ui::PadButton as P;
        use winit::keyboard::{Key, NamedKey as N};
        assert_eq!(big_key_route(true, &Key::Named(N::F10), false, false), BigKey::Leave);
        assert_eq!(big_key_route(true, &Key::Named(N::Enter), false, false), BigKey::Press(P::A));
        assert_eq!(big_key_route(true, &Key::Named(N::Escape), false, false), BigKey::Press(P::B), "Escape is B, not leave-full-screen");
        assert_eq!(big_key_route(true, &Key::Named(N::F11), false, false), BigKey::Pass);
        assert_eq!(big_key_route(true, &Key::Character("q".into()), false, false), BigKey::Pass);
    }

    #[test]
    fn cmd_esc_leaves_on_a_mac_and_plain_esc_still_steps_back() {
        use manga_core::ui::PadButton as P;
        use winit::keyboard::{Key, NamedKey as N};
        assert_eq!(big_key_route(true, &Key::Named(N::Escape), false, true), BigKey::Leave);
        assert_eq!(big_key_route(true, &Key::Named(N::Escape), false, false), BigKey::Press(P::B));
        assert_eq!(big_key_route(true, &Key::Named(N::F10), false, true), BigKey::Leave, "F10 works with or without Cmd");
        assert_eq!(big_key_route(true, &Key::Named(N::F10), false, false), BigKey::Leave);
        assert_eq!(big_key_route(true, &Key::Named(N::Enter), false, true), BigKey::Press(P::A), "Cmd changes only Esc");
        assert_eq!(big_key_route(false, &Key::Named(N::Escape), false, true), BigKey::Pass, "mode off: nothing is taken");
    }

    #[test]
    fn the_menu_names_the_leave_key_of_the_platform() {
        assert_eq!(leave_key_label(false), "F10");
        assert_eq!(leave_key_label(true), "Cmd+Esc");
    }

    #[test]
    fn twin_keys_map_to_pad_buttons() {
        use manga_core::ui::{Dir, PadButton as P};
        use winit::keyboard::{Key, NamedKey as N};
        let n = |k: N| Key::Named(k);
        let c = |s: &str| Key::Character(s.into());
        assert_eq!(big_key_for(&n(N::ArrowUp), false), Some(P::Pad(Dir::Up)));
        assert_eq!(big_key_for(&n(N::ArrowDown), false), Some(P::Pad(Dir::Down)));
        assert_eq!(big_key_for(&n(N::ArrowLeft), false), Some(P::Pad(Dir::Left)));
        assert_eq!(big_key_for(&n(N::ArrowRight), false), Some(P::Pad(Dir::Right)));
        assert_eq!(big_key_for(&n(N::Enter), false), Some(P::A));
        assert_eq!(big_key_for(&n(N::Escape), false), Some(P::B));
        assert_eq!(big_key_for(&n(N::Backspace), false), Some(P::B));
        assert_eq!(big_key_for(&c("x"), false), Some(P::X));
        assert_eq!(big_key_for(&c("y"), false), Some(P::Y));
        assert_eq!(big_key_for(&n(N::Tab), false), Some(P::RB));
        assert_eq!(big_key_for(&n(N::Tab), true), Some(P::LB));
        assert_eq!(big_key_for(&n(N::PageUp), false), Some(P::LT));
        assert_eq!(big_key_for(&n(N::PageDown), false), Some(P::RT));
        assert_eq!(big_key_for(&c("m"), false), Some(P::Menu));
        for other in ["a", "b", "q", "z", "1", " "] {
            assert_eq!(big_key_for(&c(other), false), None, "{other}");
        }
        assert_eq!(big_key_for(&n(N::F10), false), None, "F10 is the host's");
        assert_eq!(big_key_for(&n(N::F11), false), None);
    }

    #[test]
    fn window_keys() {
        use manga_core::ui::Shortcut as S;
        use winit::keyboard::{Key, NamedKey};
        let c = |s: &str| Key::Character(s.into());
        assert_eq!(window_key_for(&c("f"), true, false), Some(WindowKey::Shortcut(S::Search)));
        assert_eq!(window_key_for(&c("F"), true, false), Some(WindowKey::Shortcut(S::Search)), "with Shift held too");
        assert_eq!(window_key_for(&c("f"), false, false), None, "a plain f types");
        assert_eq!(window_key_for(&Key::Named(NamedKey::F5), false, false), Some(WindowKey::Shortcut(S::Refresh)));
        assert_eq!(window_key_for(&c("3"), true, false), Some(WindowKey::Shortcut(S::Tab(2))));
        assert_eq!(window_key_for(&c("6"), true, false), None);
        assert_eq!(window_key_for(&Key::Named(NamedKey::ArrowLeft), false, true), Some(WindowKey::Back));
        assert_eq!(window_key_for(&Key::Named(NamedKey::ArrowLeft), false, false), None);
        assert_eq!(window_key_for(&c("f"), true, true), None, "AltGr letters type");
        assert_eq!(window_key_for(&c("["), true, false), Some(WindowKey::Back), "Cmd+[ as in a Mac browser");
    }

    #[test]
    fn mac_window_keys() {
        let c = |s: &str| Key::Character(s.into());
        assert_eq!(mac_window_key(&c("w"), true, false), Some(WindowKey::Close));
        assert_eq!(mac_window_key(&c("f"), true, true), Some(WindowKey::Fullscreen), "Ctrl+Cmd+F");
        assert_eq!(mac_window_key(&c("f"), true, false), None, "Cmd+F searches instead");
        assert_eq!(mac_window_key(&c("w"), false, false), None);
    }

    #[test]
    fn mac_text_boxes_move_like_other_mac_apps() {
        use crate::prompt::Edit;
        let n = |k| Key::Named(k);
        let c = |s: &str| Key::Character(s.into());
        assert_eq!(mac_text_key(&n(NamedKey::ArrowLeft), None, true, false), TextKey::Edit(Edit::Home), "Cmd+Left: line start");
        assert_eq!(mac_text_key(&n(NamedKey::ArrowRight), None, true, false), TextKey::Edit(Edit::End), "Cmd+Right: line end");
        assert_eq!(mac_text_key(&n(NamedKey::ArrowLeft), None, false, true), TextKey::Edit(Edit::WordLeft), "Option+Left: a word");
        assert_eq!(mac_text_key(&n(NamedKey::ArrowRight), None, false, true), TextKey::Edit(Edit::WordRight));
        assert_eq!(mac_text_key(&n(NamedKey::Backspace), None, false, true), TextKey::Edit(Edit::WordBackspace), "Option+Delete: a word");
        assert_eq!(mac_text_key(&n(NamedKey::Delete), None, false, true), TextKey::Edit(Edit::WordDelete));
        assert_eq!(mac_text_key(&n(NamedKey::ArrowLeft), None, false, false), TextKey::Edit(Edit::Left));
        assert_eq!(mac_text_key(&c("v"), Some("v"), true, false), TextKey::Paste);
        assert_eq!(mac_text_key(&c("ø"), Some("ø"), false, true), TextKey::Type("ø".into()), "Option letters type accents");
    }

    use super::*;
    use manga_core::ui::ReaderKey;
    use winit::keyboard::{Key, NamedKey};

    #[test]
    fn ctrl_with_a_letter_is_a_shortcut_never_typing() {
        let c = |s: &str| Key::Character(s.into());
        assert_eq!(text_key(&c("v"), Some("v"), true), TextKey::Paste);
        assert_eq!(text_key(&c("V"), Some("\u{16}"), true), TextKey::Paste, "X11 sends a control character");
        assert_eq!(text_key(&c("c"), None, true), TextKey::Copy);
        assert_eq!(text_key(&c("x"), Some("x"), true), TextKey::Cut);
        assert_eq!(text_key(&c("a"), Some("a"), true), TextKey::SelectAll);
        assert_eq!(text_key(&c("k"), Some("k"), true), TextKey::Nothing, "other shortcuts type nothing");
        assert_eq!(text_key(&c("v"), Some("v"), false), TextKey::Type("v".into()));
        assert_eq!(text_key(&c("V"), Some("V"), false), TextKey::Type("V".into()));
        assert_eq!(text_key(&Key::Named(NamedKey::Insert), None, false), TextKey::Nothing);
        assert_eq!(text_key(&Key::Named(NamedKey::Paste), None, false), TextKey::Paste, "a keyboard's own paste key");
    }

    #[test]
    fn arrows_home_end_delete_and_backspace_edit_the_text() {
        use crate::prompt::Edit;
        let n = |k| Key::Named(k);
        assert_eq!(text_key(&n(NamedKey::ArrowLeft), None, false), TextKey::Edit(Edit::Left));
        assert_eq!(text_key(&n(NamedKey::ArrowLeft), None, true), TextKey::Edit(Edit::WordLeft));
        assert_eq!(text_key(&n(NamedKey::ArrowRight), None, false), TextKey::Edit(Edit::Right));
        assert_eq!(text_key(&n(NamedKey::ArrowRight), None, true), TextKey::Edit(Edit::WordRight));
        assert_eq!(text_key(&n(NamedKey::Home), None, false), TextKey::Edit(Edit::Home));
        assert_eq!(text_key(&n(NamedKey::End), None, false), TextKey::Edit(Edit::End));
        assert_eq!(text_key(&n(NamedKey::Delete), Some("\u{7f}"), false), TextKey::Edit(Edit::Delete));
        assert_eq!(text_key(&n(NamedKey::Delete), None, true), TextKey::Edit(Edit::WordDelete));
        assert_eq!(text_key(&n(NamedKey::Backspace), Some("\u{8}"), false), TextKey::Backspace);
        assert_eq!(text_key(&n(NamedKey::Backspace), None, true), TextKey::Edit(Edit::WordBackspace));
        assert_eq!(text_key(&n(NamedKey::Space), Some(" "), false), TextKey::Type(" ".into()), "space types a space");
    }

    #[test]
    fn pasted_text_fits_on_one_line() {
        assert_eq!(pasted("  https://example.org/index.min.json\n"), "https://example.org/index.min.json");
        assert_eq!(pasted("one\r\ntwo\tthree"), "one two three");
        assert_eq!(pasted("a\u{0}b"), "ab");
    }

    #[test]
    fn keys_scroll_lists_like_the_wheel_does() {
        let (page, d) = (800.0, 1.5);
        assert_eq!(scroll_for(ReaderKey::Down, page, d), Some(-90.0), "an arrow is one wheel notch");
        assert_eq!(scroll_for(ReaderKey::Up, page, d), Some(90.0));
        assert_eq!(scroll_for(ReaderKey::PageDown, page, d), Some(-680.0), "a page keeps a little of the last one in view");
        assert_eq!(scroll_for(ReaderKey::Space, page, d), Some(-680.0));
        assert_eq!(scroll_for(ReaderKey::PageUp, page, d), Some(680.0));
        assert!(scroll_for(ReaderKey::End, page, d).unwrap() < -page * 20.0, "End goes to the bottom");
        assert!(scroll_for(ReaderKey::Home, page, d).unwrap() > page * 20.0, "Home goes to the top");
        assert_eq!(scroll_for(ReaderKey::Left, page, d), None);
    }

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
