//! The card between chapters. Paging past a chapter's last page shows one more "page": what
//! was finished, what is next (or that it was the last), a warning when a chapter number is
//! skipped, and, for a series read straight from Browse, a button to keep it.

use super::*;

/// What the card says.
#[derive(Clone, Debug, PartialEq)]
pub struct ChapterCard {
    pub finished: String,
    pub next: Option<String>,
    /// "Chapter 37 seems to be missing" when the next chapter's number jumps.
    pub gap: Option<String>,
    /// The series isn't in the library yet.
    pub offer_library: bool,
}

/// The card's buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardButton {
    ReadNext,
    AddToLibrary,
}

/// "37" for whole numbers, "37.5" otherwise.
fn number_text(n: f32) -> String {
    if (n - n.round()).abs() < 0.001 { format!("{}", n.round() as i64) } else { format!("{n}") }
}

impl AppState {
    /// The card, while it is showing.
    pub fn chapter_card(&self) -> Option<ChapterCard> {
        let r = self.reader.as_ref().filter(|r| r.end_card)?;
        let cur = r.chapter()?;
        // The list is newest first, so the next chapter is the one before this in it.
        let next = r.chapter_idx.checked_sub(1).and_then(|i| r.chapters.get(i));
        let gap = next.and_then(|n| {
            let (a, b) = (cur.chapter_number, n.chapter_number);
            (a > 0.0 && b > 0.0 && b - a > 1.001 && (a - a.round()).abs() < 0.001).then(|| {
                if b - a > 2.001 {
                    format!("Chapters {} to {} seem to be missing", number_text(a + 1.0), number_text(b.ceil() - 1.0))
                } else {
                    format!("Chapter {} seems to be missing", number_text(a + 1.0))
                }
            })
        });
        Some(ChapterCard {
            finished: cur.name.clone(),
            next: next.map(|n| n.name.clone()),
            gap,
            offer_library: !r.manga.in_library,
        })
    }

    /// The card's buttons, centred on the screen.
    pub fn chapter_card_buttons(&self) -> Vec<(Rect, CardButton)> {
        let Some(card) = self.chapter_card() else { return Vec::new() };
        let d = self.density;
        let w = (self.width - 64.0 * d).min(320.0 * d);
        let x = (self.width - w) * 0.5;
        let mut y = self.height * 0.5 + 40.0 * d;
        let mut out = Vec::new();
        if card.next.is_some() {
            out.push((Rect::new(x, y, w, 52.0 * d), CardButton::ReadNext));
            y += 64.0 * d;
        }
        if card.offer_library {
            out.push((Rect::new(x, y, w, 48.0 * d), CardButton::AddToLibrary));
        }
        out
    }

    /// A tap on one of the card's buttons. True when it was one.
    pub(crate) fn chapter_card_tap(&mut self, x: f32, y: f32, now_ms: i64, db: &MangaDb) -> bool {
        let Some(b) = self.chapter_card_buttons().into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, b)| b) else {
            return false;
        };
        match b {
            CardButton::ReadNext => {
                if let Some(r) = self.reader.as_mut() {
                    r.end_card = false;
                }
                self.reader_switch_chapter_at(-1, false, now_ms, db);
            }
            CardButton::AddToLibrary => {
                let Some(r) = self.reader.as_mut() else { return true };
                if db.set_in_library(r.manga.id, true, 0).is_ok() {
                    r.manga.in_library = true;
                    let id = r.manga.id;
                    self.reload_library(db);
                    self.tracking_after_library_add(id, db);
                    self.toast(self.tr("Added to your library"));
                }
            }
        }
        true
    }
}
