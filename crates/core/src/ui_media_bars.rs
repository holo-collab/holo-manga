//! The reader's and the video player's control bars. In Modern they are floating glass
//! capsules, 16 dp from the sides and 56 dp high (the Reader and Player boards); Classic keeps
//! its square strips. Every rectangle here is used by the drawing and by the taps alike, so a
//! control is touched where it is drawn.

use super::*;

/// The height of a reader or player bar: it holds a 44 dp button with 6 dp above and below.
pub const MEDIA_BAR_H_DP: f32 = 56.0;
/// The bars' distance from the sides of the screen.
pub const MEDIA_BAR_SIDE_DP: f32 = 16.0;
/// The widest a floating bar grows: a wide window keeps the 720 dp column's width.
pub const MEDIA_BAR_MAX_DP: f32 = 720.0;
/// A bar's corner radius: half its height, so the bar is a capsule.
pub const MEDIA_BAR_R_DP: f32 = 28.0;
/// Every button in a bar is a 44 dp box.
pub const MEDIA_BTN_DP: f32 = 44.0;
/// The padding at each end of a bar before its first button: 6, the same as above and below a
/// 44 dp button in a 56 dp bar, so the button's circle sits concentric with the bar's end.
pub const MEDIA_PAD_DP: f32 = 6.0;
/// The top row's two pieces, Back and the capsule beside it, are as high as a bar.
pub const MEDIA_TOP_H_DP: f32 = MEDIA_BAR_H_DP;
/// The name in the top capsule: its first line (17 dp words), the grey line under it (13 dp
/// words), and nothing between them: with 8 dp above and below, the two lines breathe.
pub const MEDIA_NAME_LINE_DP: f32 = 22.0;
pub const MEDIA_SUB_LINE_DP: f32 = 18.0;
/// Where the name starts inside the capsule: 20 dp, the capsule's curve is 28 dp, so the first
/// letter is as far from the curve as from the top and bottom.
pub const MEDIA_NAME_PAD_DP: f32 = 20.0;
/// How far the name runs past the first button's box (negative: into it). The 20 dp icon stands in the
/// middle of its 44 dp box, so the box has 12 dp of empty edge; the name may use 6 dp of it and
/// still keeps 6 dp from the icon's ink.
pub const MEDIA_NAME_GAP_DP: f32 = -6.0;
/// The slider's handle is 20 dp across, so it reaches this far past each end of the track;
/// the track keeps that much, and this much more, from what is beside it.
pub const MEDIA_KNOB_R_DP: f32 = 10.0;
const MEDIA_KNOB_CLEAR_DP: f32 = 6.0;
/// The space between a button and the slider, or the slider and its words.
const MEDIA_GAP_DP: f32 = 8.0;
/// The slider's touch strip: finger sized, centred in the bar.
const MEDIA_SLIDER_TOUCH_DP: f32 = 40.0;
/// About how wide a digit of the bars' 13 dp words is, and the other marks in them: a space, a
/// slash, a dash, a colon.
const MEDIA_DIGIT_DP: f32 = 8.0;
const MEDIA_SPACE_DP: f32 = 3.8;
const MEDIA_SLASH_DP: f32 = 4.8;
const MEDIA_COLON_DP: f32 = 4.5;

/// The words in a bar, in whole seconds: "01:30", or "1:02:03" past the hour.
pub fn fmt_clock(ms: i64) -> String {
    let t = ms.max(0) / 1000;
    let (h, m, sec) = (t / 3600, (t / 60) % 60, t % 60);
    if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m:02}:{sec:02}") }
}

/// What a touch on a shown reader bar landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderHit {
    Back,
    /// The translated / original switch.
    Translate,
    Settings,
    /// The chapter list button.
    Chapters,
    /// The chapter button at the left end of the bottom bar.
    ChapterLeft,
    /// The one at the right end.
    ChapterRight,
    /// A bar, but no button: the slider, or the bar's empty part. Taps here do nothing.
    Bar,
}

/// The top bar's parts: Back at the left, the name between, Translate (when there is a
/// translation to switch) and Settings at the right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReaderTop {
    pub back: Rect,
    pub translate: Option<Rect>,
    pub settings: Rect,
    /// The chapter list button, left of Settings (nothing when the title has one chapter).
    pub list: Option<Rect>,
    /// Where the name starts and how much room it has.
    pub title_x: f32,
    pub title_w: f32,
}

/// The two lines of a top capsule's name: the first line's box and the grey line's box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarNameLines {
    pub name: Rect,
    pub sub: Rect,
}

fn digits(mut n: usize) -> usize {
    let mut count = 1;
    while n >= 10 {
        n /= 10;
        count += 1;
    }
    count
}

impl AppState {
    /// Where Modern's floating bars start and how wide they are: the window less 16 dp each
    /// side (keeping clear of side safe-area insets), never wider than 720 dp, and centred.
    pub fn media_bar_span(&self) -> (f32, f32) {
        let d = self.density;
        let avail = (self.width - self.left_ins - self.right_ins).max(1.0);
        let w = (avail - 2.0 * MEDIA_BAR_SIDE_DP * d).max(1.0).min(MEDIA_BAR_MAX_DP * d);
        (self.left_ins + (avail - w) * 0.5, w)
    }

    // ---- The reader ----

    /// The reader's top bar. Modern: a floating capsule lined up with the header controls of
    /// the other pages. Classic: the full-width strip.
    pub fn reader_top_bar(&self) -> Rect {
        let d = self.density;
        if self.modern() {
            Rect::new(self.media_bar_span().0, self.top_ins + 5.0 * d, self.media_bar_span().1, MEDIA_BAR_H_DP * d)
        } else {
            Rect::new(0.0, 0.0, self.width, self.top_ins + 54.0 * d)
        }
    }

    /// The reader's bottom bar. Modern: 22 dp above the edge (more when the phone's gesture
    /// area is taller), like the tab bar. Classic: the full-width strip, 74 dp and the inset.
    pub fn reader_bottom_bar(&self) -> Rect {
        let d = self.density;
        if self.modern() {
            let bottom = (22.0 * d).max(self.bot_ins + 6.0 * d);
            Rect::new(self.media_bar_span().0, self.height - bottom - MEDIA_BAR_H_DP * d, self.media_bar_span().1, MEDIA_BAR_H_DP * d)
        } else {
            let h = 74.0 * d + self.bot_ins;
            Rect::new(0.0, self.height - h, self.width, h)
        }
    }

    /// Modern's top bar is two glass pieces, as the kit's: Back as a round button of its own at
    /// the left, and one capsule beside it holding the title and the icons. `bar` is the whole
    /// row; this is the round Back button.
    pub(crate) fn media_top_back(&self, bar: Rect) -> Rect {
        // The shared back button's size, centred in the row.
        let c = glass_parts::CONTROL_DP * self.density;
        Rect::new(bar.x, bar.y + (bar.h - c) * 0.5, c, c)
    }

    /// The capsule beside Back, from 8 dp after it to the row's end, as high as Back.
    pub(crate) fn media_top_capsule(&self, bar: Rect) -> Rect {
        let (d, c) = (self.density, MEDIA_TOP_H_DP * self.density);
        let x = bar.x + glass_parts::CONTROL_DP * d + glass_parts::HEADER_GAP_DP * d;
        Rect::new(x, bar.y + (bar.h - c) * 0.5, (bar.x + bar.w - x).max(1.0), c)
    }

    /// The name and the grey line under it, centred as a block in the capsule `cap`: 8 dp
    /// above, the lines touching, 8 dp below. `x` and `w` are where the words start and
    /// how much room they have.
    pub fn media_name_lines(&self, cap: Rect, x: f32, w: f32) -> BarNameLines {
        let d = self.density;
        let (a, b) = (MEDIA_NAME_LINE_DP * d, MEDIA_SUB_LINE_DP * d);
        let top = cap.y + (cap.h - a - b) * 0.5;
        BarNameLines { name: Rect::new(x, top, w, a), sub: Rect::new(x, top + a, w, b) }
    }

    /// The reader's top capsule (the title and the icons), Modern.
    pub fn reader_top_capsule(&self) -> Rect {
        self.media_top_capsule(self.reader_top_bar())
    }

    /// The reader's round Back button, Modern.
    pub fn reader_top_back(&self) -> Rect {
        self.media_top_back(self.reader_top_bar())
    }

    /// The player's top capsule, Modern.
    pub fn player_top_capsule(&self) -> Rect {
        self.media_top_capsule(self.player_top_bar())
    }

    /// The player's round Back button, Modern.
    pub fn player_top_back(&self) -> Rect {
        self.media_top_back(self.player_top_bar())
    }

    /// The parts of the top bar. `with_translate` leaves room for the translate button.
    pub fn reader_top_buttons(&self, with_translate: bool) -> ReaderTop {
        let d = self.density;
        if self.modern() {
            let bar = self.reader_top_bar();
            let cap = self.reader_top_capsule();
            let c = MEDIA_BTN_DP * d;
            let y = cap.y + (cap.h - c) * 0.5;
            let back = self.reader_top_back();
            let settings = Rect::new(cap.x + cap.w - MEDIA_PAD_DP * d - c, y, c, c);
            let list = self.reader_has_list().then(|| Rect::new(settings.x - c, y, c, c));
            let translate = with_translate.then(|| Rect::new(list.map_or(settings.x, |l| l.x) - c, y, c, c));
            let title_x = cap.x + MEDIA_NAME_PAD_DP * d;
            let right = translate.or(list).map_or(settings.x, |t| t.x);
            let _ = bar;
            ReaderTop { back, translate, settings, list, title_x, title_w: (right - MEDIA_NAME_GAP_DP * d - title_x).max(0.0) }
        } else {
            let right_edge = self.width - self.right_ins;
            let settings = Rect::new(right_edge - 56.0 * d, self.top_ins + 5.0 * d, 50.0 * d, 44.0 * d);
            let translate = with_translate.then(|| Rect::new(right_edge - 150.0 * d, self.top_ins + 9.0 * d, 84.0 * d, 36.0 * d));
            let right = translate.map_or(settings.x - 8.0 * d, |t| t.x);
            let title_x = self.left_ins + 52.0 * d;
            ReaderTop {
                back: Rect::new(self.left_ins, self.top_ins, 56.0 * d, 54.0 * d),
                translate,
                settings,
                list: None,
                title_x,
                title_w: (right - (self.left_ins + 60.0 * d)).max(40.0 * d),
            }
        }
    }

    /// The reader shows its chapter list button when the title has more than one chapter.
    pub fn reader_has_list(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| r.chapters.len() > 1)
    }

    /// The chapter list button in the reader's top bar (empty when there is none).
    pub fn reader_list_button(&self) -> Rect {
        self.reader_top_buttons(false).list.unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0))
    }

    /// The Back button.
    pub fn reader_back_button(&self) -> Rect {
        self.reader_top_buttons(false).back
    }

    /// The chapter button at the left (`left`) or right end of the bottom bar. Which chapter
    /// it goes to depends on the reading direction; what is drawn on it does not.
    pub fn reader_chapter_button(&self, left: bool) -> Rect {
        let d = self.density;
        let bar = self.reader_bottom_bar();
        if self.modern() {
            let c = MEDIA_BTN_DP * d;
            let x = if left { bar.x + MEDIA_PAD_DP * d } else { bar.x + bar.w - MEDIA_PAD_DP * d - c };
            Rect::new(x, bar.y + (bar.h - c) * 0.5, c, c)
        } else {
            let top = bar.y + 10.0 * d;
            Rect::new(if left { self.left_ins } else { self.width - self.right_ins - 56.0 * d }, top, 56.0 * d, 32.0 * d)
        }
    }

    /// How wide the page count ("3 / 22") is kept, for the slider to stop before it. The
    /// count is left aligned at [Self::reader_count_x]. Returns 0 while no pages are loaded yet so
    /// the loading track stays centered symmetrically between the two chapter buttons.
    fn reader_count_w(&self) -> f32 {
        let Some((a, partner, n)) = self.reader_page_numbers() else {
            return 0.0;
        };
        let digits = digits(a) + partner.map_or(0, digits) + digits(n);
        // "3 / 22", or "3-4 / 22": a dash joins a pair.
        let dp = digits as f32 * MEDIA_DIGIT_DP + 2.0 * MEDIA_SPACE_DP + MEDIA_SLASH_DP + partner.map_or(0.0, |_| MEDIA_SPACE_DP);
        dp * self.density
    }

    /// Where the page count starts in the Modern bottom bar: just before the right chapter button.
    pub fn reader_count_x(&self) -> f32 {
        let right = self.reader_chapter_button(false);
        let cw = self.reader_count_w();
        if cw <= 0.0 {
            right.x
        } else {
            right.x - MEDIA_GAP_DP * self.density - cw
        }
    }

    /// The Modern slider's touch strip: between the left chapter button and the count.
    pub(crate) fn reader_slider_modern(&self) -> Rect {
        let d = self.density;
        let left = self.reader_chapter_button(true);
        let bar = self.reader_bottom_bar();
        let x0 = left.x + left.w + (MEDIA_KNOB_CLEAR_DP + MEDIA_KNOB_R_DP) * d;
        let x1 = self.reader_count_x() - (MEDIA_KNOB_CLEAR_DP + MEDIA_KNOB_R_DP) * d;
        Rect::new(x0, bar.y + (bar.h - MEDIA_SLIDER_TOUCH_DP * d) * 0.5, (x1 - x0).max(40.0), MEDIA_SLIDER_TOUCH_DP * d)
    }

    /// What a touch at (`x`, `y`) lands on while the reader's bars are shown. `None`: the
    /// page (Modern's bars float, so the page shows between and around them). Classic's
    /// strips take every touch in them.
    pub fn reader_hud_at(&self, x: f32, y: f32) -> Option<ReaderHit> {
        let translate = self.reader_translate_switch();
        let top = self.reader_top_buttons(translate.is_some());
        let (tb, bb) = (self.reader_top_bar(), self.reader_bottom_bar());
        if self.modern() {
            if !tb.contains(x, y) && !bb.contains(x, y) {
                return None;
            }
        } else if y >= tb.y + tb.h && y < bb.y {
            return None;
        }
        if tb.contains(x, y) {
            if translate.is_some_and(|r| r.contains(x, y)) {
                return Some(ReaderHit::Translate);
            }
            if self.modern() {
                if top.back.contains(x, y) {
                    return Some(ReaderHit::Back);
                }
            } else if x < top.back.w {
                return Some(ReaderHit::Back);
            }
            if top.settings.contains(x, y) {
                return Some(ReaderHit::Settings);
            }
            if top.list.is_some_and(|l| l.contains(x, y)) {
                return Some(ReaderHit::Chapters);
            }
            return Some(ReaderHit::Bar);
        }
        if self.reader_chapter_button(true).contains(x, y) {
            return Some(ReaderHit::ChapterLeft);
        }
        if self.reader_chapter_button(false).contains(x, y) {
            return Some(ReaderHit::ChapterRight);
        }
        Some(ReaderHit::Bar)
    }

    /// Makes the reader's page count again if the page, the count or the spread changed.
    /// Called when the bar is drawn; a frame on the same page makes no new text.
    pub fn refresh_reader_texts(&mut self) {
        let Some(r) = self.reader.as_ref() else { return };
        let key = [
            r.current_page,
            r.pages.len(),
            r.chapter_idx,
            r.end_card as usize,
            self.is_dual_page_active() as usize,
            r.page_sizes.len(),
            r.mode as usize,
        ];
        if key == self.reader_text_key {
            return;
        }
        self.reader_text_key = key;
        self.reader_texts = (self.reader_page_label(true), self.reader_page_label(false));
    }

    // ---- The player ----

    /// The player's top bar (Modern).
    pub fn player_top_bar(&self) -> Rect {
        let d = self.density;
        Rect::new(self.media_bar_span().0, self.top_ins + 16.0 * d, self.media_bar_span().1, MEDIA_BAR_H_DP * d)
    }

    /// The player's bottom bar (Modern): 16 dp above the edge.
    pub fn player_bottom_bar(&self) -> Rect {
        let d = self.density;
        let bottom = (16.0 * d).max(self.bot_ins + 6.0 * d);
        Rect::new(self.media_bar_span().0, self.height - bottom - MEDIA_BAR_H_DP * d, self.media_bar_span().1, MEDIA_BAR_H_DP * d)
    }

    /// A 44 dp box in the top bar whose left edge is `x`, `w` wide.
    pub(crate) fn player_top_box(&self, x: f32, w: f32) -> Rect {
        let (d, bar) = (self.density, self.player_top_bar());
        let c = MEDIA_BTN_DP * d;
        Rect::new(x, bar.y + (bar.h - c) * 0.5, w, c)
    }

    /// Where the player's top row ends at the left: the room the title has, in pixels.
    pub fn player_title_room(&self) -> (f32, f32) {
        let d = self.density;
        let left = self.player_back_rect();
        let stop = if self.player_shows_list() {
            self.player_list_rect().x
        } else if self.player_rotate_on_bar() {
            self.player_rotate_rect().x
        } else if self.modern() {
            if self.player_shows_subs_button() { self.player_subs_rect().x } else { self.player_settings_rect().x }
        } else {
            self.player_look_rect().x
        };
        let x = if self.modern() { self.player_top_capsule().x + MEDIA_NAME_PAD_DP * d } else { left.x + left.w };
        (x, (stop - MEDIA_NAME_GAP_DP * d - x).max(40.0 * d))
    }

    /// The player shows its episode list button when the title has more than one episode.
    pub fn player_shows_list(&self) -> bool {
        self.modern() && self.player_one_hand_side().is_none() && self.player.as_ref().is_some_and(|p| p.episodes.len() > 1)
    }

    /// The episode list button: left of the rotate button on a phone, of the subtitles button on a
    /// computer. Empty when there is none.
    pub fn player_list_rect(&self) -> Rect {
        if !self.player_shows_list() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        let left = if self.player_rotate_on_bar() {
            self.player_rotate_rect()
        } else if self.player_shows_subs_button() {
            self.player_subs_rect()
        } else {
            self.player_settings_rect()
        };
        Rect::new(left.x - MEDIA_BTN_DP * self.density, left.y, MEDIA_BTN_DP * self.density, left.h)
    }

    /// How wide the player's time words are kept: room for "24:10", or "1:02:03" for a long one.
    pub fn player_time_w(&self) -> f32 {
        let hours = self.player.as_ref().is_some_and(|p| p.duration_ms >= 3_600_000);
        let dp = if hours { 5.0 * MEDIA_DIGIT_DP + 2.0 * MEDIA_COLON_DP } else { 4.0 * MEDIA_DIGIT_DP + MEDIA_COLON_DP };
        dp * self.density
    }

    /// Where the elapsed time and the total time start in the bottom bar (left aligned).
    pub fn player_time_xs(&self) -> (f32, f32) {
        let (d, bar) = (self.density, self.player_bottom_bar());
        let end = match self.player_skip_intro_rect().filter(|_| !self.player_narrow_bar()) {
            Some(r) => r.x - 12.0 * d,
            None => bar.x + bar.w - 20.0 * d,
        };
        (bar.x + 20.0 * d, end - self.player_time_w())
    }

    /// The Modern seek slider's touch strip, between the two times.
    pub(crate) fn player_seekbar_modern(&self) -> Rect {
        let (d, bar) = (self.density, self.player_bottom_bar());
        let (elapsed, total) = self.player_time_xs();
        let x0 = elapsed + self.player_time_w() + (MEDIA_KNOB_CLEAR_DP + MEDIA_KNOB_R_DP) * d;
        let x1 = total - (MEDIA_KNOB_CLEAR_DP + MEDIA_KNOB_R_DP) * d;
        Rect::new(x0, bar.y + (bar.h - MEDIA_SLIDER_TOUCH_DP * d) * 0.5, (x1 - x0).max(40.0), MEDIA_SLIDER_TOUCH_DP * d)
    }

    /// "Skip intro", at the right end of the bottom bar (above it on a narrow, upright screen): only in Modern, only when the
    /// episode's intro is known, and only until the intro is over.
    pub fn player_skip_intro_rect(&self) -> Option<Rect> {
        if let Some(oh) = self.player_one_hand_rects() {
            return oh.skip_intro;
        }
        if !self.modern() {
            return None;
        }
        let p = self.player.as_ref()?;
        let (_, end) = p.intro_ms?;
        if p.position_ms >= end {
            return None;
        }
        let (d, bar) = (self.density, self.player_bottom_bar());
        let c = MEDIA_BTN_DP * d;
        let w = 108.0 * d;
        if self.player_narrow_bar() {
            // An upright phone: the slider needs the whole bar, so the button rides just above it.
            return Some(Rect::new(bar.x + bar.w - w, bar.y - 8.0 * d - c, w, c));
        }
        Some(Rect::new(bar.x + bar.w - MEDIA_PAD_DP * d - w, bar.y + (bar.h - c) * 0.5, w, c))
    }

    /// Makes the player's time words again when the whole second shown (or the total) changed.
    pub fn refresh_player_clock(&mut self, shown_ms: i64) {
        let Some(p) = self.player.as_mut() else { return };
        let key = (shown_ms.max(0) / 1000, p.duration_ms.max(0) / 1000);
        if key == p.clock_key {
            return;
        }
        p.clock_key = key;
        p.clock_text = (fmt_clock(shown_ms), fmt_clock(p.duration_ms));
    }
}
