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
}

const ACCENT: u32 = 0x33B5E5;
const TEXT: u32 = 0xF5F5F5;
const MUTED: u32 = 0x9A9A9A;

impl Prompt {
    pub fn dialog(kind: i32, title: String, hint: String, initial: String) -> Prompt {
        Prompt { kind, title, hint, text: initial, focused: true, inline: None }
    }

    pub fn inline(initial: String, hint: String, focused: bool, edges: (i32, i32, i32, i32)) -> Prompt {
        Prompt { kind: 0, title: String::new(), hint, text: initial, focused, inline: Some(edges) }
    }

    /// Where the search bar's text goes in a window [width] wide; none for a dialog.
    pub fn inline_rect(&self, width: f32) -> Option<Rect> {
        let (left, top, right, height) = self.inline?;
        Some(Rect::new(left as f32, top as f32, (width - left as f32 - right as f32).max(0.0), height as f32))
    }

    /// The text (or the hint) with a caret, centred on its line.
    fn field(&self, gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, rect: Rect, em: f32, d: f32) {
        let baseline = rect.y + rect.h / 2.0 + r.ascent(em) * 0.4;
        let w = if self.text.is_empty() {
            r.text(gl, batch, &self.hint, rect.x, baseline, em, rect.w, Rgba::hex(MUTED), Weight::Regular);
            0.0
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
        match self.inline_rect(st.width) {
            Some(rect) => self.field(gl, r, batch, rect, 16.0 * d, d),
            None => {
                batch.rect(Rect::new(0.0, 0.0, st.width, st.height), Rgba::hex(0x000000).with_alpha(0.6), 0.0);
                let w = (480.0 * d).min(st.width - 32.0 * d);
                let h = 168.0 * d;
                let b = Rect::new((st.width - w) / 2.0, (st.height - h) / 2.0, w, h);
                batch.rect(b, Rgba::hex(0x141414), 0.0);
                batch.outline(b, Rgba::hex(0x262626), 0.0, 1.0 * d);
                let pad = 24.0 * d;
                r.text(gl, batch, &self.title, b.x + pad, b.y + pad + r.ascent(18.0 * d), 18.0 * d, w - 2.0 * pad, Rgba::hex(TEXT), Weight::Regular);
                let field = Rect::new(b.x + pad, b.y + 64.0 * d, w - 2.0 * pad, 40.0 * d);
                self.field(gl, r, batch, field, 16.0 * d, d);
                batch.rect(Rect::new(field.x, field.y + field.h, field.w, 2.0 * d), Rgba::hex(ACCENT), 0.0);
                let note = "Enter to confirm · Esc to cancel";
                r.text(gl, batch, note, b.x + pad, b.y + h - pad, 12.0 * d, w - 2.0 * pad, Rgba::hex(MUTED), Weight::Regular);
            }
        }
        r.draw_layer(gl, batch, (st.width as i32, st.height as i32), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_text_sits_inside_the_bar_the_app_names() {
        let p = Prompt::inline(String::new(), "Search".into(), true, (100, 50, 48, 40));
        assert_eq!(p.inline_rect(1000.0), Some(Rect::new(100.0, 50.0, 852.0, 40.0)));
        assert_eq!(Prompt::dialog(3, "Add repo".into(), String::new(), String::new()).inline_rect(1000.0), None);
    }
}
