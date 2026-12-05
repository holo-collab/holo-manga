//! The top of a phone tab page in Modern: the big title, the Manga | Anime control, chips and
//! notes are part of what scrolls. Once they are under the header, only its small bar stays.
//! Short screens (under 760 dp tall) have tighter gaps between these parts; the heights of
//! controls and text never change with the screen.
//!
//! Every place here is the one the drawing side uses, so a tap lands where a thing is drawn.

use super::glass_parts as gp;
use super::*;

/// A window shorter than this (dp) gets the tighter gaps.
pub const SHORT_SCREEN_DP: f32 = 760.0;
/// How much one gap gives up on a short screen (12 becomes 8).
pub const GAP_TIGHTEN_DP: f32 = 4.0;
/// The big title is 26 dp: the small header takes over once the page has moved this far,
/// which is when the big title has gone up by its own height, out of the small title's way.
pub const TITLE_SWAP_DP: f32 = 26.0;
/// The switch's row under a tab header: 7 under the header row, the 36 track, 6 under it.
pub const SWITCH_TOP_DP: f32 = 7.0;
const SWITCH_BELOW_DP: f32 = 6.0;

/// How strongly each part of the scrolling top shows, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopFade {
    /// The big title: gone by 12 dp of scroll, before it reaches the clock.
    pub big: f32,
    /// The small title: comes in from 8 dp (where the frosted edge starts) and is solid at 26.
    pub small: f32,
    /// The Manga | Anime control: gone by 18 dp, so it never shows through the strip at full strength.
    pub switch: f32,
}

/// The fade at a scroll of `dp` dp (pure, so it is easy to test).
pub fn top_fade_at(dp: f32) -> TopFade {
    let ramp = |from: f32, to: f32| ((dp - from) / (to - from)).clamp(0.0, 1.0);
    TopFade { big: 1.0 - ramp(0.0, 12.0), small: ramp(8.0, TITLE_SWAP_DP), switch: 1.0 - ramp(0.0, 18.0) }
}

/// Under this fade strength the Manga | Anime control takes no taps: it has all but gone, so a
/// tap where it was belongs to what is drawn there now.
pub const SWITCH_TAP_MIN_FADE: f32 = 0.3;

impl AppState {
    /// True while the Manga | Anime control is solid enough to be tapped. Taps follow drawing: once
    /// it has faded out under the header, a tap in its old place falls through to the page.
    pub fn media_switch_tappable(&self) -> bool {
        self.top_fade().switch >= SWITCH_TAP_MIN_FADE
    }

    /// The fade of the title and the control at the page's scroll now; full strength (and no
    /// small title) where the top does not scroll.
    pub fn top_fade(&self) -> TopFade {
        if !self.title_scrolls() {
            return TopFade { big: 1.0, small: 0.0, switch: 1.0 };
        }
        top_fade_at(self.scroll_y / self.density.max(0.01))
    }

    /// True when the window is under 760 dp tall (a short phone or a short desktop window).
    pub fn short_screen(&self) -> bool {
        self.height < SHORT_SCREEN_DP * self.density.max(0.01)
    }

    /// What one gap gives up now, in pixels: 4 dp on a short screen, else nothing.
    pub fn gap_tight(&self) -> f32 {
        if self.short_screen() { GAP_TIGHTEN_DP * self.density } else { 0.0 }
    }

    /// The glass phone's tab pages, whose title, switch and notes scroll away: Library,
    /// Updates, History, Browse and the Private library.
    pub fn top_scrolls(&self) -> bool {
        self.media_switch_below()
    }

    /// A computer's Modern window beside its side panel: every page's content scrolls under the
    /// floating glass controls at the top, as the phone's does, and the header washes it.
    pub fn desk_under_glass(&self) -> bool {
        self.desktop && self.modern() && self.side_frame() > 0.0 && !matches!(self.screen, Screen::Reader | Screen::Player | Screen::Setup(_))
    }

    /// The pages whose rows may go up under the header (drawn to the top of the screen):
    /// the phone's scrolling tab pages and, on a computer, every page.
    pub fn rows_under_header(&self) -> bool {
        self.top_scrolls() || self.desk_under_glass()
    }

    /// The header's soft edge shows: the page has moved under it.
    pub fn header_edge_on(&self) -> bool {
        self.top_scrolled() || (self.desk_under_glass() && self.scroll_y > self.density)
    }

    /// Pages whose big title scrolls away under the header: the tab pages above, and More.
    pub fn title_scrolls(&self) -> bool {
        self.top_scrolls() || (self.modern() && self.phone_layout() && !self.use_nav_rail() && self.screen == Screen::Main(MainTab::More))
    }

    /// How far down the first thing under the header row starts, at the top of the page.
    pub fn switch_gap(&self) -> f32 {
        (SWITCH_TOP_DP * self.density - self.gap_tight()).max(0.0)
    }

    /// The height of the switch's row on a tab page that is not the Library (the Library lays
    /// its own column out): the gap above it, the control, and the gap under it. Zero where
    /// the top does not scroll.
    pub fn top_block_h(&self) -> f32 {
        if !self.top_scrolls() || self.library_flow() {
            return 0.0;
        }
        self.switch_gap() + gp::SEG_H_DP * self.density + SWITCH_BELOW_DP * self.density - self.gap_tight()
    }

    /// Where a tab page's content starts at the top of the page: under the header row and,
    /// on the pages that scroll their top, the switch's row. Take the scroll off this.
    pub fn page_top(&self) -> f32 {
        self.header_bottom() + self.top_block_h()
    }

    /// The page has reached the header: it shows its small title and frosted edge.
    pub fn top_scrolled(&self) -> bool {
        self.title_scrolls() && self.scroll_y > (self.switch_gap() / self.density.max(0.01) + 1.0) * self.density
    }

    /// The small header title (17 dp) has taken over from the big one.
    pub fn title_is_small(&self) -> bool {
        self.title_scrolls() && self.scroll_y >= TITLE_SWAP_DP * self.density
    }

    /// How far the big title has moved up with the page (zero once the small one has taken over).
    pub fn big_title_dy(&self) -> f32 {
        if !self.title_scrolls() || self.title_is_small() { 0.0 } else { -self.scroll_y }
    }
}
