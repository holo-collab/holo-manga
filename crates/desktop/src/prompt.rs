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

impl Prompt {
    pub fn dialog(kind: i32, title: String, hint: String, initial: String) -> Prompt {
        Prompt { kind, title, hint, text: initial, focused: true, inline: None, secret: false, error: String::new(), steps: Vec::new(), answers: Vec::new() }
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

    /// The text (or the hint) with a caret, centred on its line.
    fn field(&self, gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, rect: Rect, em: f32, d: f32) {
        let baseline = rect.y + rect.h / 2.0 + r.ascent(em) * 0.4;
        let w = if self.text.is_empty() {
            r.text(gl, batch, &self.hint, rect.x, baseline, em, rect.w, Rgba::hex(MUTED), Weight::Regular);
            0.0
        } else if self.secret {
            let dots = "•".repeat(self.text.chars().count());
            r.text(gl, batch, &dots, rect.x, baseline, em, rect.w, Rgba::hex(TEXT), Weight::Regular)
        } else {
            r.text(gl, batch, &self.text, rect.x, baseline, em, rect.w, Rgba::hex(TEXT), Weight::Regular)
        };
        if self.focused {
            let h = em * 1.3;
            batch.rect(Rect::new(rect.x + w + 1.0 * d, rect.y + (rect.h - h) / 2.0, 2.0 * d, h), Rgba::hex(ACCENT), 0.0);
        }
    }

    /// Draws over the app's frame.
    pub fn draw(&self, gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
        let d = st.density;
        batch.clear();
        match self.inline_rect(st.window_w(), st.side_frame()) {
            Some(rect) => self.field(gl, r, batch, rect, 16.0 * d, d),
            None => {
                batch.rect(Rect::new(0.0, 0.0, st.window_w(), st.height), Rgba::hex(0x000000).with_alpha(0.6), 0.0);
                let w = (480.0 * d).min(st.window_w() - 32.0 * d);
                let h = 168.0 * d;
                let b = Rect::new((st.window_w() - w) / 2.0, (st.height - h) / 2.0, w, h);
                batch.rect(b, Rgba::hex(0x141414), 0.0);
                batch.outline(b, Rgba::hex(0x262626), 0.0, 1.0 * d);
                let pad = 24.0 * d;
                r.text(gl, batch, &self.title, b.x + pad, b.y + pad + r.ascent(18.0 * d), 18.0 * d, w - 2.0 * pad, Rgba::hex(TEXT), Weight::Regular);
                let field = Rect::new(b.x + pad, b.y + 64.0 * d, w - 2.0 * pad, 40.0 * d);
                self.field(gl, r, batch, field, 16.0 * d, d);
                batch.rect(Rect::new(field.x, field.y + field.h, field.w, 2.0 * d), Rgba::hex(ACCENT), 0.0);
                if !self.error.is_empty() {
                    r.text(gl, batch, &self.error, b.x + pad, b.y + pad + 30.0 * d, 13.0 * d, w - 2.0 * pad, Rgba::hex(0xFF6B6B), Weight::Regular);
                }
                let note = "Enter to confirm · Esc to cancel";
                r.text(gl, batch, note, b.x + pad, b.y + h - pad, 12.0 * d, w - 2.0 * pad, Rgba::hex(MUTED), Weight::Regular);
            }
        }
        r.draw_layer(gl, batch, (st.window_w() as i32, st.height as i32), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_in(p: &mut Prompt, text: &str) -> Option<Answer> {
        p.text = text.into();
        p.submit()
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
    fn the_search_text_sits_inside_the_bar_the_app_names() {
        let p = Prompt::inline(String::new(), "Search".into(), true, (100, 50, 48, 40));
        assert_eq!(p.inline_rect(1000.0, 0.0), Some(Rect::new(100.0, 50.0, 852.0, 40.0)));
        assert_eq!(p.inline_rect(1000.0, 200.0), Some(Rect::new(300.0, 50.0, 652.0, 40.0)), "a page beside the sidebar");
        assert_eq!(Prompt::dialog(3, "Add repo".into(), String::new(), String::new()).inline_rect(1000.0, 0.0), None);
    }
}
