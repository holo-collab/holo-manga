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

/// Warning text when consecutive chapter numbers skip ahead (e.g. Ch 1 -> Ch 3).
pub fn chapter_gap_message(cur: &ChapterItem, next: &ChapterItem) -> Option<String> {
    let (a, b) = (cur.chapter_number, next.chapter_number);
    (a > 0.0 && b > 0.0 && b - a > 1.001 && (a - a.round()).abs() < 0.001).then(|| {
        if b - a > 2.001 {
            format!("Chapters {} to {} seem to be missing", number_text(a + 1.0), number_text(b.ceil() - 1.0))
        } else {
            format!("Chapter {} seems to be missing", number_text(a + 1.0))
        }
    })
}

/// State of the next chapter below a Webtoon strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebtoonNextState {
    /// Next chapter's page list is ready and rendered directly below this footer.
    Ready,
    /// Next chapter's page list is still loading.
    Loading,
    /// Next chapter failed to load (or returned no pages); offers Retry.
    Error(String),
    /// This is the last chapter; optionally offers Add to library.
    NoMore { offer_library: bool },
}

/// Inline transition block rendered between chapters (or at the end) in Webtoon mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebtoonFooter {
    pub finished: String,
    pub next: Option<String>,
    pub gap: Option<String>,
    pub state: WebtoonNextState,
}

/// Interactive buttons inside the inline Webtoon transition block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebtoonFooterButton {
    RetryNext,
    AddToLibrary,
}

impl AppState {
    /// The card, while it is showing.
    pub fn chapter_card(&self) -> Option<ChapterCard> {
        let r = self.reader.as_ref().filter(|r| r.end_card)?;
        let cur = r.chapter()?;
        // The list is newest first, so the next chapter is the one before this in it.
        let next = r.chapter_idx.checked_sub(1).and_then(|i| r.chapters.get(i));
        let gap = next.and_then(|n| chapter_gap_message(cur, n));
        Some(ChapterCard {
            finished: cur.name.clone(),
            next: next.map(|n| n.name.clone()),
            gap,
            offer_library: !r.manga.in_library,
        })
    }

    /// Inline transition info shown after the last page in Webtoon mode.
    pub fn webtoon_footer(&self) -> Option<WebtoonFooter> {
        let r = self.reader.as_ref().filter(|r| r.mode == ReaderMode::Webtoon && !r.pages.is_empty())?;
        let cur = r.chapter()?;
        let next = r.chapter_idx.checked_sub(1).and_then(|i| r.chapters.get(i));
        let gap = next.and_then(|n| chapter_gap_message(cur, n));
        let state = if next.is_none() {
            WebtoonNextState::NoMore { offer_library: !r.manga.in_library }
        } else if let Some(n) = r.next_chapter.as_ref() {
            if n.loading {
                WebtoonNextState::Loading
            } else if let Some(err) = n.error.as_deref() {
                WebtoonNextState::Error(err.to_string())
            } else if n.pages.is_empty() {
                WebtoonNextState::Error(self.tr("Couldn't load this chapter").to_string())
            } else {
                WebtoonNextState::Ready
            }
        } else {
            WebtoonNextState::Loading
        };
        Some(WebtoonFooter {
            finished: cur.name.clone(),
            next: next.map(|n| n.name.clone()),
            gap,
            state,
        })
    }

    /// Total height in strip pixels for `footer`.
    pub fn webtoon_footer_height(&self, footer: &WebtoonFooter) -> f32 {
        let d = self.density;
        let gap_h = if footer.gap.is_some() { 26.0 * d } else { 0.0 };
        let extra = match &footer.state {
            WebtoonNextState::Ready => 0.0,
            WebtoonNextState::Loading => 36.0 * d,
            WebtoonNextState::Error(_) => 104.0 * d,
            WebtoonNextState::NoMore { offer_library } => if *offer_library { 76.0 * d } else { 0.0 },
        };
        172.0 * d + gap_h + extra
    }

    /// Screen-space button rects for the Webtoon footer given its top `screen_y`.
    pub fn webtoon_footer_buttons(&self, footer: &WebtoonFooter, top_y: f32) -> Vec<(Rect, WebtoonFooterButton)> {
        let d = self.density;
        let w = (self.width - 64.0 * d).min(320.0 * d);
        let x = (self.width - w) * 0.5;
        let footer_h = self.webtoon_footer_height(footer);
        let mut out = Vec::new();
        match &footer.state {
            WebtoonNextState::Error(_) => {
                let bw = 148.0 * d;
                out.push((Rect::new((self.width - bw) * 0.5, top_y + footer_h - 68.0 * d, bw, 44.0 * d), WebtoonFooterButton::RetryNext));
            }
            WebtoonNextState::NoMore { offer_library: true } => {
                out.push((Rect::new(x, top_y + footer_h - 72.0 * d, w, 48.0 * d), WebtoonFooterButton::AddToLibrary));
            }
            _ => {}
        }
        out
    }

    /// Handles a tap on the Webtoon transition footer buttons. True if a button was tapped.
    pub(crate) fn webtoon_footer_tap(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        let Some(footer) = self.webtoon_footer() else { return false };
        let top_y = {
            let Some(r) = self.reader.as_ref() else { return false };
            r.strip_chapter_end_y - r.strip_scroll + r.strip_pull_top
        };
        if top_y <= 0.0 && top_y + self.webtoon_footer_height(&footer) < 0.0 {
            return false;
        }
        let Some(btn) = self.webtoon_footer_buttons(&footer, top_y).into_iter().find(|(rect, _)| rect.contains(x, y)).map(|(_, b)| b) else {
            return false;
        };
        match btn {
            WebtoonFooterButton::RetryNext => self.retry_webtoon_next_chapter(),
            WebtoonFooterButton::AddToLibrary => self.add_reader_series_to_library(db),
        }
        true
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
            CardButton::AddToLibrary => self.add_reader_series_to_library(db),
        }
        true
    }

    fn add_reader_series_to_library(&mut self, db: &MangaDb) {
        let Some(r) = self.reader.as_mut() else { return };
        if db.set_in_library(r.manga.id, true, 0).is_ok() {
            r.manga.in_library = true;
            let id = r.manga.id;
            self.reload_library(db);
            self.tracking_after_library_add(id, db);
            self.toast(self.tr("Added to your library"));
        }
    }
}
