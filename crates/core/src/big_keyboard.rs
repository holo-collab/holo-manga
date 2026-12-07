//! Big-screen mode: the app's own on-screen keyboard. It is a layer over the page. It holds no
//! text: each key sends one edit (`AppCmd::KeyboardEdit`) to the host's ordinary text field,
//! so a real keyboard typing into the same field works at the same time, a password field
//! shows dots as it always does, and nothing typed passes through here.
//!
//! Five rows of ten equal keys. Letters and digits, or symbols; Shift makes the next letter a
//! capital. The last row is Shift (or `<` on the symbols layout), the layout key, Space (three
//! wide), Delete, Left, Right and Done (two wide). The highlight starts on `q`.

/// The on-screen keyboard's state: what it is for, Shift (one capital letter), the symbols
/// layout and whether the field it types into is a password.
#[derive(Clone, Debug, Default)]
pub struct Keyboard {
    pub for_: KeyboardFor,
    pub shift: bool,
    pub symbols: bool,
    pub secret: bool,
    /// For a dialog: what the field asks for, shown above it ("Password").
    pub title: String,
}

use super::big_nav;
use super::big_parts::{hints_geom, keyboard_geom};
use super::*;

/// One key as laid out: where it is and what it says (a capital while Shift is on).
#[derive(Clone, Debug, PartialEq)]
pub struct KeyCap {
    pub id: u64,
    pub rect: Rect,
    pub label: String,
}

/// What a key does.
#[derive(Clone, Debug, PartialEq)]
enum KeyAct {
    Char(String),
    Shift,
    Symbols,
    Space,
    Delete,
    Left,
    Right,
    Done,
}

const KEY_ID: u64 = 0x6B00;

const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl'", "zxcvbnm,.-"];
const SYMBOLS: [&str; 4] = ["1234567890", "!@#$%^&*()", "-_=+[]{}\\/", ":;\"',.?~|>"];

impl AppState {
    /// Every key with its place, in rows from the top.
    fn kb_layout(&self) -> Vec<(KeyCap, KeyAct)> {
        let Some(k) = self.big.keyboard.as_ref() else { return Vec::new() };
        let g = keyboard_geom(self.window_w(), self.height);
        // The panel's side space is whatever the ten keys and nine gaps leave.
        let pad = (g.panel.w - (10.0 * g.key_w + 9.0 * g.gap)) / 2.0;
        let place = |row: usize, col: f32, units: f32| {
            Rect::new(
                g.panel.x + pad + col * (g.key_w + g.gap),
                g.panel.y + pad + row as f32 * (g.key_h + g.gap),
                units * g.key_w + (units - 1.0) * g.gap,
                g.key_h,
            )
        };
        let mut out = Vec::new();
        let mut push = |row: usize, n: usize, rect: Rect, label: String, act: KeyAct| {
            out.push((KeyCap { id: KEY_ID + (row * 16 + n) as u64, rect, label }, act));
        };
        for (row, chars) in (if k.symbols { SYMBOLS } else { LETTERS }).iter().enumerate() {
            for (n, c) in chars.chars().enumerate() {
                let s = if k.shift && !k.symbols { c.to_uppercase().to_string() } else { c.to_string() };
                push(row, n, place(row, n as f32, 1.0), s.clone(), KeyAct::Char(s));
            }
        }
        let last = g.rows - 1;
        // The first key of the last row is Shift on letters; the symbols layout has no use for
        // it and puts one more symbol there.
        if k.symbols {
            push(last, 0, place(last, 0.0, 1.0), "<".into(), KeyAct::Char("<".into()));
        } else {
            push(last, 0, place(last, 0.0, 1.0), (if k.shift { "SHIFT" } else { "Shift" }).into(), KeyAct::Shift);
        }
        push(last, 1, place(last, 1.0, 1.0), (if k.symbols { "abc" } else { "?123" }).into(), KeyAct::Symbols);
        push(last, 2, place(last, 2.0, 3.0), "Space".into(), KeyAct::Space);
        push(last, 3, place(last, 5.0, 1.0), "Del".into(), KeyAct::Delete);
        push(last, 4, place(last, 6.0, 1.0), "Left".into(), KeyAct::Left);
        push(last, 5, place(last, 7.0, 1.0), "Right".into(), KeyAct::Right);
        push(last, 6, place(last, 8.0, 2.0), "Done".into(), KeyAct::Done);
        out
    }

    /// The keys as laid out now (empty when no keyboard is open); the drawing reads this, so
    /// the picture and the highlight's targets cannot disagree.
    pub fn big_keyboard_keys(&self) -> Vec<KeyCap> {
        self.kb_layout().into_iter().map(|k| k.0).collect()
    }

    pub(crate) fn bs_keyboard_targets(&self) -> Vec<Target> {
        let mut ts: Vec<Target> = self.kb_layout().into_iter().map(|k| Target { id: k.0.id, rect: k.0.rect }).collect();
        // It opens on the first key of the second row (q): that one comes first.
        if ts.len() > 10 {
            ts.rotate_left(10);
        }
        ts
    }

    pub(crate) fn bs_keyboard_hints(&self) -> Vec<(PadButton, &'static str)> {
        vec![(PadButton::A, "Type"), (PadButton::B, "Close"), (PadButton::X, "Delete"), (PadButton::Y, "Space"), (PadButton::Menu, "Done")]
    }

    /// Opens the keyboard. For the search page it also hands the keyboard to the page's text box.
    pub(crate) fn bs_open_keyboard(&mut self, for_: KeyboardFor) {
        if !self.big_on() {
            return;
        }
        self.big.keyboard = Some(Keyboard { for_, ..Keyboard::default() });
        self.big.focus = None;
        let (w, h) = (self.window_w(), self.height);
        self.keyboard_h = keyboard_geom(w, h).panel.h + hints_geom(w, h).strip.h;
        if for_ == KeyboardFor::Search && self.screen == Screen::GlobalSearch {
            self.bs_search_show_field(true);
        }
    }

    /// Takes the keyboard away and gives its room back.
    pub(crate) fn big_close_keyboard(&mut self) {
        self.big.keyboard = None;
        self.keyboard_h = 0.0;
    }

    /// Tells the host's text field to change; Submit and Close also put the keyboard away.
    fn kb_edit(&mut self, e: KeyboardEdit) {
        let end = matches!(e, KeyboardEdit::Submit | KeyboardEdit::Close);
        self.cmds.push(AppCmd::KeyboardEdit(e));
        if end {
            self.big_close_keyboard();
        }
    }

    /// Moves the highlight over the keys. Across a row it wraps to the other side of the same
    /// row; up and down stop at the first and last rows. (This does not ask the page behind
    /// the keyboard to scroll, as the common move would.)
    fn kb_move(&mut self, d: Dir) {
        let Some(cur) = self.big_focus_target() else { return };
        let keys = self.bs_keyboard_targets();
        let go = |st: &mut AppState, t: Target| {
            st.big.focus = Some(t.id);
            st.big.focus_rect = t.rect;
        };
        match d {
            Dir::Left | Dir::Right => {
                let mut row: Vec<Target> = keys.into_iter().filter(|t| (t.rect.y - cur.rect.y).abs() < 0.5).collect();
                row.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
                let Some(at) = row.iter().position(|t| t.id == cur.id) else { return };
                let n = row.len();
                let to = if d == Dir::Left { (at + n - 1) % n } else { (at + 1) % n };
                go(self, row[to]);
            }
            Dir::Up | Dir::Down => {
                let rects: Vec<Rect> = keys.iter().map(|t| t.rect).collect();
                if let Some(i) = big_nav::step(cur.rect, d, &rects) {
                    go(self, keys[i]);
                }
            }
        }
    }

    /// A on the highlighted key.
    fn kb_press_key(&mut self) {
        let Some(id) = self.big_focus_target().map(|t| t.id) else { return };
        let Some(act) = self.kb_layout().into_iter().find(|k| k.0.id == id).map(|k| k.1) else { return };
        match act {
            KeyAct::Char(s) => {
                self.kb_edit(KeyboardEdit::Insert(s));
                // Shift is for one letter.
                if let Some(k) = self.big.keyboard.as_mut() {
                    k.shift = false;
                }
            }
            KeyAct::Space => self.kb_edit(KeyboardEdit::Insert(" ".into())),
            KeyAct::Delete => self.kb_edit(KeyboardEdit::Backspace),
            KeyAct::Left => self.kb_edit(KeyboardEdit::Left),
            KeyAct::Right => self.kb_edit(KeyboardEdit::Right),
            KeyAct::Done => self.kb_edit(KeyboardEdit::Submit),
            KeyAct::Shift => {
                if let Some(k) = self.big.keyboard.as_mut() {
                    k.shift = !k.shift;
                }
            }
            KeyAct::Symbols => {
                if let Some(k) = self.big.keyboard.as_mut() {
                    k.symbols = !k.symbols;
                    k.shift = false;
                }
            }
        }
    }

    /// The keyboard is modal: every button is used here. A types the highlighted key, X deletes,
    /// Y is a space, LB and RB move the text cursor, Menu submits, B closes without submitting.
    pub(crate) fn bs_keyboard_press(&mut self, b: PadButton, _now_ms: u64, _db: &MangaDb) -> bool {
        match b {
            PadButton::Pad(d) => self.kb_move(d),
            PadButton::A => self.kb_press_key(),
            PadButton::B => self.kb_edit(KeyboardEdit::Close),
            PadButton::X => self.kb_edit(KeyboardEdit::Backspace),
            PadButton::Y => self.kb_edit(KeyboardEdit::Insert(" ".into())),
            PadButton::LB => self.kb_edit(KeyboardEdit::Left),
            PadButton::RB => self.kb_edit(KeyboardEdit::Right),
            PadButton::Menu => self.kb_edit(KeyboardEdit::Submit),
            _ => {}
        }
        true
    }
}
