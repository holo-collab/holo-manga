//! Typing: the phone puts its own text boxes over the app's screens; here the window draws
//! one, either in the app's search bar or as a small dialog in the middle.

use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;

pub struct Prompt {
    /// The app's number for what the dialog asks.
    pub kind: i32,
    pub title: String,
    pub hint: String,
    pub text: String,
    pub focused: bool,
    /// The search bar's edges as the app gives them: left, top, right margin, height.
    pub inline: Option<(i32, i32, i32, i32)>,
    /// Typing shows dots (passwords).
    pub secret: bool,
    /// Shown under the title in red: why the last try didn't work.
    pub error: String,
    /// A password question asked in steps: the step titles, and the answers so far.
    steps: Vec<&'static str>,
    answers: Vec<String>,
    /// Ctrl+A: the next paste, letter or Backspace replaces the whole text.
    pub all_selected: bool,
    /// The caret, as letters from the end, so it stays after text set from outside.
    from_end: usize,
    /// A word the system's input method is still composing (Japanese, Chinese, Korean).
    pub preedit: String,
}

/// A caret move or a deletion, from the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
    Delete,
    WordBackspace,
    WordDelete,
}

/// What a dialog gave when Enter was pressed on its last step.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Text { kind: i32, text: String },
    /// The private library's password questions: 1 new, 2 unlock, 3 change (old, new).
    Password { kind: i32, p1: String, p2: String },
}

const ACCENT: u32 = 0x33B5E5;
const TEXT: u32 = 0xF5F5F5;
const MUTED: u32 = 0x9A9A9A;

/// The colours the typing line is drawn in: its text, its hint, the caret and the selection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ink {
    pub text: u32,
    pub hint: u32,
    pub caret: u32,
    pub select: Rgba,
}

impl Prompt {
    /// The typing line's colours. The search bar sits on the page and follows the look and theme
    /// exactly as the phone's does (text, hint, caret and selection from `search_ink`); a dialog
    /// has its own dark box in every look.
    pub fn ink(&self, st: &AppState) -> Ink {
        if self.inline.is_some() {
            let (text, hint) = st.search_ink();
            return Ink { text, hint, caret: text, select: Rgba::hex(text).with_alpha(0x55 as f32 / 255.0) };
        }
        if st.modern() {
            // Modern's text box is the app's own alert with a field: the page's colours.
            let pal = manga_ui::palette::palette(st);
            return Ink { text: pal.text, hint: pal.sub, caret: pal.accent, select: Rgba::hex(pal.accent).with_alpha(0.35) };
        }
        Ink { text: TEXT, hint: MUTED, caret: ACCENT, select: Rgba::hex(ACCENT).with_alpha(0.35) }
    }

    /// Modern's text box: Apple's alert with a text field (None for the search bar and in
    /// Classic, which keep their own). A line of message is made room for while there is an
    /// error to show.
    fn modern_box(&self, st: &AppState) -> Option<manga_core::ui::glass_parts::TextDialog> {
        (self.inline.is_none() && st.modern()).then(|| manga_core::ui::glass_parts::text_dialog(st.window_w(), Self::room_h(st), !self.error.is_empty(), st.density))
    }

    /// The text around the caret, with the word being composed between: (before, word, after).
    pub fn shown(&self) -> (String, String, String) {
        let at = self.byte_at(self.caret());
        (self.text[..at].to_string(), self.preedit.clone(), self.text[at..].to_string())
    }

    /// Where the caret is, in letters from the start.
    pub fn caret(&self) -> usize {
        self.text.chars().count().saturating_sub(self.from_end)
    }

    fn byte_at(&self, letter: usize) -> usize {
        self.text.char_indices().nth(letter).map_or(self.text.len(), |(i, _)| i)
    }

    fn set_caret(&mut self, at: usize) {
        let n = self.text.chars().count();
        self.from_end = n - at.min(n);
    }

    /// Removes the letters from `a` to `b` and leaves the caret there.
    fn remove(&mut self, a: usize, b: usize) {
        let (ba, bb) = (self.byte_at(a), self.byte_at(b));
        self.text.replace_range(ba..bb, "");
        self.set_caret(a);
    }

    /// Where a word starts going left from `at`, or ends going right.
    fn word_left(&self, at: usize) -> usize {
        let c: Vec<char> = self.text.chars().collect();
        let mut i = at;
        while i > 0 && c[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !c[i - 1].is_whitespace() {
            i -= 1;
        }
        i
    }

    fn word_right(&self, at: usize) -> usize {
        let c: Vec<char> = self.text.chars().collect();
        let mut i = at;
        while i < c.len() && c[i].is_whitespace() {
            i += 1;
        }
        while i < c.len() && !c[i].is_whitespace() {
            i += 1;
        }
        i
    }

    /// Typed or pasted text at the caret, replacing everything when all of it is selected.
    pub fn insert(&mut self, s: &str) {
        if std::mem::take(&mut self.all_selected) {
            self.text.clear();
            self.from_end = 0;
        }
        let at = self.byte_at(self.caret());
        self.text.insert_str(at, s);
    }

    /// Backspace: the letter before the caret, or everything when all of it is selected.
    pub fn backspace(&mut self) {
        if std::mem::take(&mut self.all_selected) {
            self.text.clear();
            self.from_end = 0;
        } else if let Some(at) = self.caret().checked_sub(1) {
            self.remove(at, at + 1);
        }
    }

    /// Moves the caret or deletes, as the key says. Any of these ends a select-all, and
    /// a deletion with everything selected empties the box.
    pub fn edit(&mut self, e: Edit) {
        let all = std::mem::take(&mut self.all_selected);
        let (at, n) = (self.caret(), self.text.chars().count());
        if all && matches!(e, Edit::Delete | Edit::WordBackspace | Edit::WordDelete) {
            self.text.clear();
            self.from_end = 0;
            return;
        }
        match e {
            Edit::Left => self.set_caret(at.saturating_sub(1)),
            Edit::Right => self.set_caret(at + 1),
            Edit::WordLeft => self.set_caret(self.word_left(at)),
            Edit::WordRight => self.set_caret(self.word_right(at)),
            Edit::Home => self.set_caret(0),
            Edit::End => self.set_caret(n),
            Edit::Delete if at < n => self.remove(at, at + 1),
            Edit::WordBackspace => self.remove(self.word_left(at), at),
            Edit::WordDelete => self.remove(at, self.word_right(at)),
            Edit::Delete => {}
        }
    }

    pub fn select_all(&mut self) {
        self.all_selected = !self.text.is_empty();
    }

    /// The text to copy; never a password.
    pub fn copyable(&self) -> Option<&str> {
        (!self.secret && !self.text.is_empty()).then_some(self.text.as_str())
    }

    /// Cut: the whole text, leaving the box empty.
    pub fn take_all(&mut self) -> String {
        self.all_selected = false;
        self.from_end = 0;
        std::mem::take(&mut self.text)
    }

    pub fn dialog(kind: i32, title: String, hint: String, initial: String) -> Prompt {
        Prompt { kind, title, hint, text: initial, focused: true, inline: None, secret: false, error: String::new(), steps: Vec::new(), answers: Vec::new(), all_selected: false, from_end: 0, preedit: String::new() }
    }

    pub fn inline(initial: String, hint: String, focused: bool, edges: (i32, i32, i32, i32)) -> Prompt {
        Prompt { inline: Some(edges), focused, ..Prompt::dialog(0, String::new(), hint, initial) }
    }

    /// The private library's password questions: 1 choose one, 2 unlock, 3 change it.
    pub fn password(kind: i32, error: &str) -> Prompt {
        let steps = match kind {
            1 => vec!["Choose a password for your Private Library", "Type the same password again"],
            3 => vec!["Your current password", "Your new password", "Type the new password again"],
            _ => vec!["Private Library password"],
        };
        Prompt { secret: true, error: error.to_string(), title: steps[0].to_string(), steps, ..Prompt::dialog(kind, String::new(), "Password".into(), String::new()) }
    }

    /// Enter: the answer if this was the last step, or None while there are more steps.
    pub fn submit(&mut self) -> Option<Answer> {
        let text = std::mem::take(&mut self.text);
        (self.from_end, self.all_selected) = (0, false);
        if self.steps.is_empty() {
            return Some(Answer::Text { kind: self.kind, text });
        }
        self.answers.push(text);
        if self.answers.len() < self.steps.len() {
            self.title = self.steps[self.answers.len()].to_string();
            self.error.clear();
            return None;
        }
        let a = std::mem::take(&mut self.answers);
        // The last two answers of "choose" and "change" are the new password, twice.
        if self.steps.len() > 1 && a[a.len() - 1] != a[a.len() - 2] {
            self.title = self.steps[0].to_string();
            self.error = "The two passwords didn't match. Try again.".into();
            return None;
        }
        let (p1, p2) = match self.kind {
            1 => (a[0].clone(), a[1].clone()),
            3 => (a[0].clone(), a[1].clone()),
            _ => (a[0].clone(), String::new()),
        };
        Some(Answer::Password { kind: self.kind, p1, p2 })
    }

    /// Where the search bar's text goes in a window [width] wide; none for a dialog.
    /// Where the search box sits in a window `width` across, for a page that starts `side`
    /// from the left (beside the sidebar).
    pub fn inline_rect(&self, width: f32, side: f32) -> Option<Rect> {
        let (left, top, right, height) = self.inline?;
        let x = side + left as f32;
        Some(Rect::new(x, top as f32, (width - x - right as f32).max(0.0), height as f32))
    }

    /// The text (or the hint) with a caret, centred on its line. Text longer than the box
    /// slides left so the caret, where typing happens, stays in view.
    fn field(&self, gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, rect: Rect, em: f32, d: f32, ink: Ink) {
        let baseline = rect.y + rect.h / 2.0 + r.ascent(em) * 0.4;
        let (before, pre, after) = self.shown();
        let (before, after) = if self.secret {
            ("•".repeat(before.chars().count()), "•".repeat(after.chars().count()))
        } else {
            (before, after)
        };
        let room = rect.w - 4.0 * d;
        let start = first_shown(&mut |t: &str| r.measure(t, em, f32::MAX, Weight::Regular), &format!("{before}{pre}"), room);
        let before: String = before.chars().skip(start).collect();
        let whole = format!("{before}{pre}{after}");
        let w = if whole.is_empty() && start == 0 {
            r.text(gl, batch, &self.hint, rect.x, baseline, em, rect.w, Rgba::hex(ink.hint), Weight::Regular);
            0.0
        } else {
            r.text(gl, batch, &whole, rect.x, baseline, em, rect.w, Rgba::hex(ink.text), Weight::Regular)
        };
        if self.focused && self.all_selected && w > 0.0 {
            let h = em * 1.4;
            batch.rect(Rect::new(rect.x - 2.0 * d, rect.y + (rect.h - h) / 2.0, w + 4.0 * d, h), ink.select, 0.0);
        }
        if self.focused {
            let h = em * 1.3;
            let x0 = if before.is_empty() { 0.0 } else { r.measure(&before, em, f32::MAX, Weight::Regular) };
            let x1 = if pre.is_empty() { x0 } else { r.measure(&format!("{before}{pre}"), em, f32::MAX, Weight::Regular) };
            // A word still being composed is underlined; the caret follows it.
            if x1 > x0 {
                batch.rect(Rect::new(rect.x + x0, baseline + 3.0 * d, x1 - x0, 1.5 * d), Rgba::hex(ink.text), 0.0);
            }
            batch.rect(Rect::new(rect.x + x1.min(room) + 1.0 * d, rect.y + (rect.h - h) / 2.0, 2.0 * d, h), Rgba::hex(ink.caret), 0.0);
        }
    }

    /// The dialog's Cancel and OK buttons; none for the search bar.
    pub fn buttons(&self, st: &AppState) -> Option<(Rect, Rect)> {
        if self.inline.is_some() {
            return None;
        }
        if let Some(t) = self.modern_box(st) {
            return Some((t.ok, t.cancel));
        }
        let (b, d) = (Self::dialog_box(st), st.density);
        let (w, h, pad, gap) = (88.0 * d, 36.0 * d, 16.0 * d, 8.0 * d);
        let y = b.y + b.h - pad - h;
        let ok = Rect::new(b.x + b.w - pad - w, y, w, h);
        let cancel = Rect::new(ok.x - gap - w, y, w, h);
        Some((ok, cancel))
    }

    /// The height the dialog is centred in: the window above the on-screen keyboard (all of it
    /// when there is none).
    fn room_h(st: &AppState) -> f32 {
        (st.height - st.keyboard_h).max(1.0)
    }

    /// Big-screen mode's keyboard is open for this dialog: the keyboard's own page shows the
    /// question and the box, and only the typed line is laid over that box.
    fn on_keyboard_page(&self, st: &AppState) -> bool {
        self.inline.is_none() && st.big_on() && st.big.keyboard.is_some()
    }

    /// What the controller can light in the dialog: the text line, Cancel and OK, in that order.
    pub fn targets(&self, st: &AppState) -> Vec<Rect> {
        let Some((ok, cancel)) = self.buttons(st) else { return Vec::new() };
        let field = match self.modern_box(st) {
            Some(t) => t.field,
            None => {
                let f = self.field_rect(st);
                Rect::new(f.x, f.y, f.w, f.h + 2.0 * st.density)
            }
        };
        vec![field, cancel, ok]
    }

    fn dialog_box(st: &AppState) -> Rect {
        let d = st.density;
        let w = (480.0 * d).min(st.window_w() - 32.0 * d);
        let h = 184.0 * d;
        Rect::new((st.window_w() - w) / 2.0, (Self::room_h(st) - h) / 2.0, w, h)
    }

    /// Where the text line is drawn: the search bar, or the line inside the dialog. The
    /// input method puts its word list just below it.
    pub fn field_rect(&self, st: &AppState) -> Rect {
        if let Some(r) = self.inline_rect(st.window_w(), st.frame_shift()) {
            return r;
        }
        if self.on_keyboard_page(st) {
            let f = manga_core::ui::big_parts::keyboard_geom(st.window_w(), st.height).field;
            let inset = manga_core::ui::big_parts::grid_geom(st.window_w(), st.height).gap_x;
            return Rect::new(f.x + inset, f.y, f.w - 2.0 * inset, f.h);
        }
        if let Some(t) = self.modern_box(st) {
            // The typing sits inside the rounded field, a little in from its ends.
            let inset = manga_core::ui::glass_parts::TEXT_FIELD_PAD_DP * st.density;
            return Rect::new(t.field.x + inset, t.field.y, t.field.w - 2.0 * inset, t.field.h);
        }
        let (b, d) = (Self::dialog_box(st), st.density);
        let pad = 24.0 * d;
        Rect::new(b.x + pad, b.y + 64.0 * d, b.w - 2.0 * pad, 40.0 * d)
    }

    /// Draws over the app's frame. Classic in a computer's window has Modern's box, drawn square.
    pub fn draw(&self, gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
        manga_draw::batch::set_square(st.classic_flat());
        self.draw_shapes(gl, r, batch, st);
        manga_draw::batch::set_square(false);
    }

    fn draw_shapes(&self, gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
        let d = st.density;
        batch.clear();
        if self.on_keyboard_page(st) {
            // The keyboard's page is already drawn (black, the question, the box): only the
            // typed line goes on it, in the big field size.
            let field = self.field_rect(st);
            let em = manga_core::ui::big_parts::BsText::Field.px(st.bs_scale());
            let ink = Ink { text: manga_core::ui::big_parts::TEXT, hint: manga_core::ui::big_parts::GREY, caret: manga_core::ui::big_parts::ACCENT, select: Rgba::hex(manga_core::ui::big_parts::ACCENT).with_alpha(0.35) };
            self.field(gl, r, batch, field, em, st.bs_scale(), ink);
            if !self.error.is_empty() {
                let g = manga_core::ui::big_parts::keyboard_geom(st.window_w(), st.height).field;
                let px = manga_core::ui::big_parts::BsText::Hint.px(st.bs_scale());
                r.text(gl, batch, &self.error, g.x, g.y + g.h + px * 1.4, px, g.w, Rgba::hex(0xFF6B6B), Weight::Regular);
            }
            r.draw_layer(gl, batch, (st.window_w() as i32, st.height as i32), false);
            return;
        }
        match self.inline_rect(st.window_w(), st.frame_shift()) {
            Some(rect) => self.field(gl, r, batch, rect, 16.0 * d, d, self.ink(st)),
            None if st.modern() => {
                manga_ui::text_dialog::draw_text_dialog(gl, r, batch, st, &self.title, &self.error);
                let field = self.field_rect(st);
                self.field(gl, r, batch, field, 16.0 * d, d, self.ink(st));
            }
            None => {
                batch.rect(Rect::new(0.0, 0.0, st.window_w(), st.height), Rgba::hex(0x000000).with_alpha(0.6), 0.0);
                let b = Self::dialog_box(st);
                let w = b.w;
                batch.rect(b, Rgba::hex(0x141414), 0.0);
                batch.outline(b, Rgba::hex(0x262626), 0.0, 1.0 * d);
                let pad = 24.0 * d;
                r.text(gl, batch, &self.title, b.x + pad, b.y + pad + r.ascent(18.0 * d), 18.0 * d, w - 2.0 * pad, Rgba::hex(TEXT), Weight::Regular);
                let field = self.field_rect(st);
                self.field(gl, r, batch, field, 16.0 * d, d, self.ink(st));
                batch.rect(Rect::new(field.x, field.y + field.h, field.w, 2.0 * d), Rgba::hex(ACCENT), 0.0);
                if !self.error.is_empty() {
                    // Under the typing line, clear of the title above it.
                    r.text(gl, batch, &self.error, field.x, field.y + field.h + 2.0 * d + 16.0 * d, 13.0 * d, w - 2.0 * pad, Rgba::hex(0xFF6B6B), Weight::Regular);
                }
                if let Some((ok, cancel)) = self.buttons(st) {
                    let note = "Enter · Esc";
                    r.text(gl, batch, note, b.x + pad, ok.y + ok.h / 2.0 + r.ascent(12.0 * d) * 0.4, 12.0 * d, cancel.x - b.x - pad, Rgba::hex(MUTED), Weight::Regular);
                    for (rect, label, fill) in [(cancel, "Cancel", None), (ok, "OK", Some(ACCENT))] {
                        match fill {
                            Some(c) => batch.rect(rect, Rgba::hex(c), 4.0 * d),
                            None => batch.outline(rect, Rgba::hex(0x3A3A3A), 4.0 * d, 1.0 * d),
                        }
                        let em = 14.0 * d;
                        let tw = r.measure(label, em, rect.w, Weight::Bold);
                        let color = if fill.is_some() { Rgba::hex(0x0A0A0A) } else { Rgba::hex(TEXT) };
                        r.text(gl, batch, label, rect.x + (rect.w - tw) / 2.0, rect.y + rect.h / 2.0 + r.ascent(em) * 0.4, em, rect.w, color, Weight::Bold);
                    }
                }
            }
        }
        r.draw_layer(gl, batch, (st.window_w() as i32, st.height as i32), false);
    }
}

/// The first letter of `before` (the text left of the caret) to show, so what's shown of
/// it fits in `room`: 0 while it all fits, later once typing reaches the right edge.
fn first_shown(width: &mut dyn FnMut(&str) -> f32, before: &str, room: f32) -> usize {
    if width(before) <= room {
        return 0;
    }
    let letters: Vec<(usize, char)> = before.char_indices().collect();
    // Fewest letters dropped from the left that make the rest fit.
    let (mut lo, mut hi) = (0, letters.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        let rest = letters.get(mid).map_or("", |&(i, _)| &before[i..]);
        if width(rest) <= room { hi = mid } else { lo = mid + 1 }
    }
    lo
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_in(p: &mut Prompt, text: &str) -> Option<Answer> {
        p.text = text.into();
        p.submit()
    }

    #[test]
    fn select_all_then_paste_or_backspace_replaces_everything() {
        let mut p = Prompt::dialog(1, "Add repo".into(), String::new(), "old address".into());
        p.insert("!");
        assert_eq!(p.text, "old address!");
        p.select_all();
        p.insert("https://new");
        assert_eq!(p.text, "https://new", "the pasted text replaces what was selected");
        p.insert("/x");
        assert_eq!(p.text, "https://new/x", "after that, typing adds again");
        p.select_all();
        p.backspace();
        assert_eq!(p.text, "");
        p.insert("ab");
        p.backspace();
        assert_eq!(p.text, "a");
        p.select_all();
        assert_eq!(p.take_all(), "a", "cut empties the box");
        assert_eq!(p.text, "");
    }

    #[test]
    fn the_caret_moves_and_edits_happen_where_it_is() {
        let mut p = Prompt::dialog(1, String::new(), String::new(), "one three".into());
        assert_eq!(p.caret(), 9, "a box opens with the caret after its text");
        p.edit(Edit::WordLeft);
        assert_eq!(p.caret(), 4);
        p.insert("two ");
        assert_eq!(p.text, "one two three");
        p.edit(Edit::Home);
        p.edit(Edit::Delete);
        assert_eq!(p.text, "ne two three");
        p.edit(Edit::Right);
        p.edit(Edit::Right);
        p.backspace();
        assert_eq!(p.text, "n two three");
        p.edit(Edit::End);
        p.edit(Edit::WordBackspace);
        assert_eq!(p.text, "n two ");
        p.edit(Edit::Left);
        p.edit(Edit::WordDelete);
        assert_eq!(p.text, "n two", "the space after the caret goes");
        p.edit(Edit::Right);
        p.edit(Edit::Right);
        assert_eq!(p.caret(), 5, "the caret stops at the end");
        p.edit(Edit::Home);
        p.edit(Edit::Left);
        assert_eq!(p.caret(), 0, "and at the start");
    }

    #[test]
    fn the_caret_counts_letters_not_bytes() {
        let mut p = Prompt::dialog(1, String::new(), String::new(), "ワンピース".into());
        p.edit(Edit::Left);
        p.insert("・");
        assert_eq!(p.text, "ワンピー・ス");
        p.backspace();
        p.backspace();
        assert_eq!(p.text, "ワンピス");
        assert_eq!(p.shown().0, "ワンピ");
    }

    #[test]
    fn a_word_being_composed_shows_at_the_caret_until_it_is_finished() {
        let mut p = Prompt::dialog(1, String::new(), String::new(), "ワン".into());
        p.edit(Edit::Home);
        p.preedit = "ぴーす".into();
        assert_eq!(p.shown(), ("".to_string(), "ぴーす".to_string(), "ワン".to_string()));
        assert_eq!(p.text, "ワン", "nothing is typed until the word is finished");
        p.preedit.clear();
        p.insert("ピース");
        assert_eq!(p.text, "ピースワン");
    }

    #[test]
    fn a_password_is_never_copied() {
        let mut p = Prompt::password(1, "");
        p.insert("secret");
        assert_eq!(p.copyable(), None);
        let p = Prompt::dialog(1, String::new(), String::new(), "a b".into());
        assert_eq!(p.copyable(), Some("a b"));
    }

    #[test]
    fn a_new_password_is_asked_twice_and_must_match() {
        let mut p = Prompt::password(1, "");
        assert!(p.secret);
        assert_eq!(type_in(&mut p, "hunter2"), None, "asks again");
        assert_eq!(p.text, "", "the second box starts empty");
        assert_eq!(type_in(&mut p, "hunter2"), Some(Answer::Password { kind: 1, p1: "hunter2".into(), p2: "hunter2".into() }));

        let mut p = Prompt::password(1, "");
        type_in(&mut p, "one");
        assert_eq!(type_in(&mut p, "two"), None, "starts over");
        assert!(p.error.contains("didn't match"), "{}", p.error);
        assert_eq!(type_in(&mut p, "x"), None, "first box again");
    }

    #[test]
    fn unlocking_asks_once_and_shows_the_last_error() {
        let mut p = Prompt::password(2, "Wrong password");
        assert_eq!(p.error, "Wrong password");
        assert_eq!(type_in(&mut p, "pw"), Some(Answer::Password { kind: 2, p1: "pw".into(), p2: String::new() }));
    }

    #[test]
    fn changing_the_password_asks_the_old_one_then_the_new_one_twice() {
        let mut p = Prompt::password(3, "");
        assert_eq!(type_in(&mut p, "old"), None);
        assert_eq!(type_in(&mut p, "new"), None);
        assert_eq!(type_in(&mut p, "new"), Some(Answer::Password { kind: 3, p1: "old".into(), p2: "new".into() }));
    }

    #[test]
    fn an_ordinary_dialog_answers_with_its_text() {
        let mut p = Prompt::dialog(3, "Add repo".into(), String::new(), String::new());
        assert!(!p.secret);
        assert_eq!(type_in(&mut p, "https://r"), Some(Answer::Text { kind: 3, text: "https://r".into() }));
    }

    #[test]
    fn the_search_field_follows_the_look_and_theme_like_the_phones() {
        use manga_core::model::{Look, ThemeMode};
        use manga_ui::palette::{contrast, palette};
        let p = Prompt::inline(String::new(), "Search".into(), true, (100, 50, 48, 40));
        let mut st = AppState::new(1.0);
        for (look, mode) in [(Look::Classic, ThemeMode::Dark), (Look::Classic, ThemeMode::Light), (Look::Modern, ThemeMode::Dark), (Look::Modern, ThemeMode::Light)] {
            st.settings.look = look;
            st.settings.theme_mode = mode;
            let (ink, pal) = (p.ink(&st), palette(&st));
            assert_eq!(ink.text, pal.text, "{look:?} {mode:?}: typed text is the page's text colour");
            assert_eq!((ink.text, ink.hint), st.search_ink(), "{look:?} {mode:?}: same pair the phone gets");
            assert_eq!(ink.caret, ink.text, "{look:?} {mode:?}: the caret follows the text");
            assert!(contrast(ink.text, pal.bg) >= 4.5, "{look:?} {mode:?}: text is readable on the page");
            assert!(contrast(ink.hint, pal.bg) >= 3.0, "{look:?} {mode:?}: so is the hint ({})", contrast(ink.hint, pal.bg));
        }
        // Classic's dialog has its own dark box and keeps its own colours in a light theme.
        st.settings.look = Look::Classic;
        st.settings.theme_mode = ThemeMode::Light;
        let d = Prompt::dialog(3, "Add repo".into(), String::new(), String::new());
        assert_eq!((d.ink(&st).text, d.ink(&st).caret), (TEXT, ACCENT));
        // Modern's is the app's alert with a field: the page's colours, dark and light.
        st.settings.look = Look::Modern;
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            st.settings.theme_mode = mode;
            let pal = palette(&st);
            assert_eq!((d.ink(&st).text, d.ink(&st).hint, d.ink(&st).caret), (pal.text, pal.sub, pal.accent), "{mode:?}");
        }
    }

    #[test]
    fn the_search_text_sits_inside_the_bar_the_app_names() {
        let p = Prompt::inline(String::new(), "Search".into(), true, (100, 50, 48, 40));
        assert_eq!(p.inline_rect(1000.0, 0.0), Some(Rect::new(100.0, 50.0, 852.0, 40.0)));
        assert_eq!(p.inline_rect(1000.0, 200.0), Some(Rect::new(300.0, 50.0, 652.0, 40.0)), "a page beside the sidebar");
        assert_eq!(Prompt::dialog(3, "Add repo".into(), String::new(), String::new()).inline_rect(1000.0, 0.0), None);
    }

    #[test]
    fn a_long_text_slides_left_so_the_caret_stays_in_the_box() {
        // One unit a letter, ten units of room (less a little at the edge).
        let mut w = |t: &str| t.chars().count() as f32;
        assert_eq!(first_shown(&mut w, "short", 10.0), 0, "fits: starts at the first letter");
        let url = "https://raw.githubusercontent.com/x/index.min.json";
        let start = first_shown(&mut w, url, 10.0);
        let shown: String = url.chars().skip(start).collect();
        assert!(w(&shown) <= 10.0, "what's left of the caret fits: {shown}");
        assert!(shown.ends_with("min.json"), "the end being typed is in view: {shown}");
    }

    #[test]
    fn a_dialog_has_ok_and_cancel_buttons_inside_it_below_the_text() {
        let mut st = AppState::new(1.0);
        st.width = 1280.0;
        st.height = 800.0;
        let p = Prompt::dialog(3, "Add repo".into(), String::new(), String::new());
        let (ok, cancel) = p.buttons(&st).expect("a dialog has buttons");
        let b = Prompt::dialog_box(&st);
        let field = p.field_rect(&st);
        for r in [ok, cancel] {
            assert!(r.x >= b.x && r.x + r.w <= b.x + b.w && r.y >= field.y + field.h && r.y + r.h <= b.y + b.h, "{r:?} inside {b:?}");
            assert!(r.w >= 72.0 && r.h >= 32.0, "big enough to hit");
        }
        assert!(cancel.x + cancel.w <= ok.x, "Cancel, then OK at the right");
        let search = Prompt::inline(String::new(), "Search".into(), true, (100, 50, 48, 40));
        assert!(search.buttons(&st).is_none(), "the search bar has none");
    }

    #[test]
    fn modern_has_apples_alert_with_a_field_and_classic_asks_in_the_same_places() {
        use manga_core::model::Look;
        use manga_core::ui::glass_parts as gp;
        let mut st = AppState::new(2.0);
        st.width = 2560.0;
        st.set_window_width(2560.0);
        st.height = 1600.0;
        let p = Prompt::password(1, "");
        st.settings.look = Look::Classic;
        let old = (p.buttons(&st).unwrap(), p.field_rect(&st));
        // Classic asks in the same places as Modern now (drawn square), not in its old 88 wide box.
        st.settings.look = Look::Modern;
        let t = gp::text_dialog(2560.0, 1600.0, false, 2.0);
        let (ok, cancel) = p.buttons(&st).unwrap();
        assert_eq!((ok, cancel), (t.ok, t.cancel), "the buttons are the alert's capsules");
        assert!(ok.h == 48.0 * 2.0 && cancel.x + cancel.w < ok.x, "48 high, Cancel then OK");
        let f = p.field_rect(&st);
        assert!(f.x > t.field.x && f.x + f.w < t.field.x + t.field.w && f.h == t.field.h, "the typing is inside the rounded field");
        // A click lands where it is drawn: the middle of each button is inside its rect, and the
        // old Classic places are not the new ones.
        assert!(ok.contains(ok.x + ok.w * 0.5, ok.y + ok.h * 0.5) && !cancel.contains(ok.x + ok.w * 0.5, ok.y + ok.h * 0.5));
        assert_eq!(old, ((ok, cancel), f), "Classic has the alert's places too");
        // An error makes room for its line, and the field moves down with the panel.
        let e = Prompt::password(1, "The two passwords didn't match. Try again.");
        assert!(e.field_rect(&st).y != f.y || e.buttons(&st).unwrap().0.y != ok.y, "a message line changes the places");
        // The search bar has no box in either look.
        assert!(Prompt::inline(String::new(), "Search".into(), true, (100, 50, 48, 40)).buttons(&st).is_none());
    }

    /// The real drawing, read back as pixels: Modern's password box is a rounded panel with a
    /// filled field and two capsules, in both themes, and the same with Frosted glass on or off.
    #[test]
    fn modern_password_box_is_drawn_as_the_alert_with_a_field_in_both_themes() {
        use manga_core::model::{Look, ThemeMode};
        use manga_core::ui::glass_parts as gp;
        use manga_platform::render::RendererConfig;
        if manga_platform::gpu::Gl::headless().is_none() {
            return eprintln!("no graphics card: skipped");
        }
        let (w, h) = (1280u32, 800u32);
        let mut pics: Vec<Vec<u8>> = Vec::new();
        for (mode, frosted) in [(ThemeMode::Dark, true), (ThemeMode::Dark, false), (ThemeMode::Light, true), (ThemeMode::Light, false)] {
            // A fresh target each time: the dim is drawn over whatever is already there.
            let gl = manga_platform::gpu::Gl::headless().unwrap();
            let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
            r.load_fonts();
            r.set_glyph_budget(std::time::Duration::from_secs(30));
            let mut st = AppState::new(1.0);
            st.settings.look = Look::Modern;
            st.settings.theme_mode = mode;
            st.settings.frosted_glass = frosted;
            st.desktop = true;
            st.height = h as f32;
            st.set_window_width(w as f32);
            let pal = manga_ui::palette::palette(&st);
            let mut p = Prompt::password(1, "");
            p.insert("secret");
            let mut batch = Batch::new();
            p.draw(&gl, &mut r, &mut batch, &st);
            let px = gl.capture((w, h));
            let at = |x: f32, y: f32| {
                let i = ((y as usize).min(h as usize - 1) * w as usize + (x as usize).min(w as usize - 1)) * 4;
                [px[i], px[i + 1], px[i + 2]]
            };
            let near = |c: [u8; 3], hex: u32| (0..3).all(|k| (c[k] as i32 - ((hex >> (16 - 8 * k)) & 0xFF) as i32).abs() <= 3);
            let t = gp::text_dialog(w as f32, h as f32, false, 1.0);
            // The panel's corner is round: the very corner of the box shows the dimmed page, the
            // middle of its left edge the panel.
            assert!(!near(at(t.panel.x + 1.0, t.panel.y + 1.0), pal.glass), "{mode:?}: round corners");
            assert!(near(at(t.panel.x + 8.0, t.panel.y + t.panel.h * 0.5), pal.glass), "{mode:?}/{frosted}: the panel is the glass colour, solid ({:?})", at(t.panel.x + 8.0, t.panel.y + t.panel.h * 0.5));
            // The field is the kit's filled field (not a line), the OK capsule is filled with the main colour.
            assert!(near(at(t.field.x + t.field.w - 10.0, t.field.y + t.field.h * 0.5), pal.raised), "{mode:?}: a filled field");
            assert!(near(at(t.ok.x + 10.0 + t.ok.h * 0.5, t.ok.y + 4.0), pal.main) || near(at(t.ok.x + t.ok.w * 0.5, t.ok.y + 5.0), pal.main), "{mode:?}: OK is the main colour, got {:?}", at(t.ok.x + t.ok.w * 0.5, t.ok.y + 5.0));
            let grey = if mode == ThemeMode::Dark { 0x363639 } else { 0xE5E5EA };
            assert!(near(at(t.cancel.x + t.cancel.w * 0.5, t.cancel.y + 5.0), grey), "{mode:?}: Cancel is the flat grey capsule");
            // No underline along the field's foot.
            assert!(!near(at(t.field.x + t.field.w * 0.5, t.field.y + t.field.h + 2.0), pal.accent), "{mode:?}: no accent underline");
            if let Ok(prefix) = std::env::var("PROMPT_SHOTS") {
                std::fs::write(format!("{prefix}-{mode:?}-{}.rgba", if frosted { "on" } else { "off" }), &px).unwrap();
            }
            pics.push(px);
        }
        assert!(pics[0] == pics[1], "dark: Frosted glass on or off, the same box");
        assert!(pics[2] == pics[3], "light: Frosted glass on or off, the same box");
    }
}
