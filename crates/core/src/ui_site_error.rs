//! A site that fails to load: what went wrong in words, Try again, Open the website, and
//! the raw error kept behind "Show the technical details".

use super::*;

/// A button on the failure page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrButton {
    TryAgain,
    Website,
    Details,
}

impl AppState {
    /// The failure in words: a headline and what to do.
    pub fn browse_error_words(&self) -> Option<(String, String)> {
        let raw = self.browse_error.as_deref()?;
        let site = self.active_source.as_ref().map_or("The site".to_string(), |s| s.name.clone());
        let e = raw.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| e.contains(w));
        let (head, tip) = if raw.contains("isn't installed") {
            (raw.to_string(), "Go to Browse, Extensions, and Install it again.".to_string())
        } else if raw == "gave no titles" {
            (format!("{site} gave no titles"), "Its extension may be missing or broken, for example removed outside the app. Try again, or go to Browse, Extensions, Remove it and Install it again.".to_string())
        } else if has(&["rate limit", "too many requests", "http 429"]) {
            (format!("{site} asked the app to slow down"), "Wait a few seconds, then try again.".to_string())
        } else if has(&["http 403", "http 503", "cloudflare", "captcha", "(403)", "(503)"]) {
            (format!("{site} is blocking the app right now"), "Open the website once to get past its check, then try again.".to_string())
        } else if has(&[
            "failed to connect",
            "timeout",
            "timed out",
            "unable to resolve",
            "unknownhost",
            "no address associated",
            "connection refused",
            "connection reset",
            "network is unreachable",
            "dns",
        ]) {
            (format!("{site} is not answering"), "Check your connection. The site may also be down, or blocked on this network.".to_string())
        } else {
            (format!("{site} didn't load"), "Try again, or open the website to see whether it works there.".to_string())
        };
        Some((head, tip))
    }

    /// Modern's failure page, set in the empty page's parts: a tile, the headline, the help
    /// (all centred), then two grey 44 dp pills. None in Classic, which keeps its wide buttons.
    pub fn browse_error_layout(&self) -> Option<EmptyLayout> {
        if !self.modern() || self.screen != Screen::SourceBrowse {
            return None;
        }
        let d = self.density;
        let (left, width) = self.empty_column();
        let tip = self.browse_error_words().map_or(String::new(), |(_, t)| t);
        let lines = empty_text_lines(&tip, width - 4.0 * glass_parts::SIDE_DP * d, d);
        let has_site = self.active_source.as_ref().is_some_and(|s| !s.base_url.is_empty());
        let top = self.header_bottom() + self.browse_bar_h() + 40.0 * d;
        let second_h = if has_site { glass_parts::BTN_STAND_DP } else { 0.0 };
        Some(EmptyLayout::build(left, width, top, d, lines, glass_parts::BTN_STAND_DP, second_h))
    }

    /// The failure page's buttons (only while the page has nothing else to show).
    pub fn browse_error_buttons(&self) -> Vec<(Rect, ErrButton)> {
        if self.screen != Screen::SourceBrowse || self.browse_error.is_none() || !self.browse_items.is_empty() || self.browse_loading {
            return Vec::new();
        }
        let d = self.density;
        if let Some(e) = self.browse_error_layout() {
            let mut out = vec![(e.open, ErrButton::TryAgain)];
            let mut bottom = e.open.y + e.open.h;
            if e.second.h > 0.0 {
                out.push((e.second, ErrButton::Website));
                bottom = e.second.y + e.second.h;
            }
            out.push((Rect::new(e.open.x, bottom + 8.0 * d, e.open.w, 36.0 * d), ErrButton::Details));
            return out;
        }
        // A computer's window is wide: the buttons stay a button's width, not the whole page.
        let (x, w) = (16.0 * d, (self.width - 32.0 * d).min(if self.desktop { 360.0 * d } else { f32::MAX }));
        let mut y = self.header_bottom() + self.browse_bar_h() + 128.0 * d;
        let mut out = vec![(Rect::new(x, y, w, 44.0 * d), ErrButton::TryAgain)];
        y += 54.0 * d;
        if self.active_source.as_ref().is_some_and(|s| !s.base_url.is_empty()) {
            out.push((Rect::new(x, y, w, 44.0 * d), ErrButton::Website));
            y += 54.0 * d;
        }
        out.push((Rect::new(x, y, w, 36.0 * d), ErrButton::Details));
        out
    }

    /// A tap on the failure page; true when it hit one of its buttons.
    pub(crate) fn browse_error_tap(&mut self, x: f32, y: f32) -> bool {
        let Some((_, b)) = self.browse_error_buttons().into_iter().find(|(r, _)| r.contains(x, y)) else { return false };
        match b {
            ErrButton::TryAgain => {
                self.browse_error_details_open = false;
                let (feed, query) = (self.browse_feed, self.browse_query.clone());
                self.set_browse_feed(feed, query);
            }
            ErrButton::Website => {
                if let Some(src) = self.active_source.as_ref() {
                    self.cmds.push(AppCmd::OpenWebView { url: src.base_url.clone(), title: src.name.clone() });
                }
            }
            ErrButton::Details => self.browse_error_details_open = !self.browse_error_details_open,
        }
        true
    }
}
