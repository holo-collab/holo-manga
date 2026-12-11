//! Filters on a source's results, as in Mihon. The source lists its filters
//! (genres, status, order...), the person changes them on the filter page, and
//! "Filter" searches the source with them. The list goes back to the phone in
//! the same order it came, with the new states filled in.

use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SourceFilter {
    Header {
        name: String,
    },
    Separator {
        #[serde(default)]
        name: String,
    },
    Text {
        name: String,
        #[serde(default)]
        state: String,
    },
    Checkbox {
        name: String,
        #[serde(default)]
        state: bool,
    },
    /// 0 ignored, 1 included, 2 excluded.
    Tristate {
        name: String,
        #[serde(default)]
        state: i32,
    },
    Select {
        name: String,
        values: Vec<String>,
        #[serde(default)]
        state: usize,
    },
    Sort {
        name: String,
        values: Vec<String>,
        #[serde(default)]
        index: Option<usize>,
        #[serde(default)]
        ascending: bool,
    },
    Group {
        name: String,
        filters: Vec<SourceFilter>,
    },
}

impl SourceFilter {
    pub fn name(&self) -> &str {
        match self {
            SourceFilter::Header { name }
            | SourceFilter::Separator { name }
            | SourceFilter::Text { name, .. }
            | SourceFilter::Checkbox { name, .. }
            | SourceFilter::Tristate { name, .. }
            | SourceFilter::Select { name, .. }
            | SourceFilter::Sort { name, .. }
            | SourceFilter::Group { name, .. } => name,
        }
    }

    /// The tap on its row: a tick box flips, a genre goes include, exclude, ignore.
    fn toggle(&mut self) {
        match self {
            SourceFilter::Checkbox { state, .. } => *state = !*state,
            SourceFilter::Tristate { state, .. } => *state = (*state + 1) % 3,
            SourceFilter::Select { values, state, .. } if !values.is_empty() => *state = (*state + 1) % values.len(),
            _ => {}
        }
    }
}

/// One line of the filter page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FilterRow {
    /// A filter at the top level (a heading, a tick box, a choice list's name...).
    Item(usize),
    /// Option `k` of the choice list or order at `i`.
    Choice(usize, usize),
    /// A group's heading; a tap opens or closes it.
    Group(usize),
    /// Filter `j` inside the open group `i`.
    Child(usize, usize),
}

impl AppState {
    /// The filter page: open it, and ask the source for its filters the first time.
    pub fn open_source_filters(&mut self) {
        let Some(sid) = self.active_source.as_ref().map(|s| s.id) else { return };
        self.close_inline_search();
        if self.browse_filters_source != sid || self.browse_filters.is_empty() {
            self.browse_filters.clear();
            self.browse_filters_default.clear();
            self.browse_filters_source = sid;
            self.filters_loading = true;
            self.cmds.push(AppCmd::FetchSourceFilters { source_id: sid });
        }
        self.filters_open.clear();
        self.push_screen(Screen::SourceFilters);
    }

    pub fn on_source_filters_loaded(&mut self, source_id: i64, json: &str) {
        if self.browse_filters_source != source_id {
            return;
        }
        self.filters_loading = false;
        let list: Vec<SourceFilter> = serde_json::from_str(json).unwrap_or_default();
        self.browse_filters_default = list.clone();
        self.browse_filters = list;
    }

    /// "Filter": search the source with the filters as they stand.
    pub fn apply_source_filters(&mut self) {
        self.browse_filters_applied = true;
        if self.screen == Screen::SourceFilters {
            if let Some((prev, _)) = self.back_stack.pop() {
                self.screen = prev;
                self.refresh_secure_screen();
            }
        }
        // Opening filters from big-screen single-site search returns directly to that site's results grid.
        if self.big_on() && self.screen == Screen::GlobalSearch && self.active_source.is_some() {
            if self.browse_query.trim().is_empty() && !self.global_query.trim().is_empty() {
                self.browse_query = self.global_query.trim().to_string();
            }
            if self.back_stack.last().is_some_and(|(s, _)| *s == Screen::SourceBrowse) {
                self.back_stack.pop();
            }
            self.screen = Screen::SourceBrowse;
            self.refresh_secure_screen();
        }
        let q = self.browse_query.clone();
        self.set_browse_feed(BrowseFeed::Search, q);
        self.sync_inline_search();
    }

    /// "Reset": back to what the source started with.
    /// Like Mihon, the source is asked again: many fill in their genre list
    /// only after the first page loads and say "tap Reset to load filters".
    pub fn reset_source_filters(&mut self) {
        self.browse_filters = self.browse_filters_default.clone();
        self.browse_filters_applied = false;
        self.filters_open.clear();
        self.cmds.push(AppCmd::FetchSourceFilters { source_id: self.browse_filters_source });
    }

    /// The filters to send with a page request: only for a search, once applied.
    pub(super) fn filters_for(&self, feed: BrowseFeed) -> String {
        if feed == BrowseFeed::Search && self.browse_filters_applied && !self.browse_filters.is_empty() {
            serde_json::to_string(&self.browse_filters).unwrap_or_default()
        } else {
            String::new()
        }
    }

    /// Whether the filters differ from what the source started with.
    pub fn filters_changed(&self) -> bool {
        self.browse_filters_applied && self.browse_filters != self.browse_filters_default
    }

    /// The page as drawn: `(y, height, row)` from just under the top bar.
    pub fn filter_rows(&self) -> Vec<(f32, f32, FilterRow)> {
        let d = self.density;
        let mut out = Vec::new();
        let mut y = 0.0;
        let mut push = |h: f32, row: FilterRow, out: &mut Vec<(f32, f32, FilterRow)>| {
            out.push((y, h * d, row));
            y += h * d;
        };
        for (i, f) in self.browse_filters.iter().enumerate() {
            match f {
                SourceFilter::Separator { .. } => push(14.0, FilterRow::Item(i), &mut out),
                SourceFilter::Header { .. } => push(40.0, FilterRow::Item(i), &mut out),
                SourceFilter::Select { values, .. } => {
                    push(52.0, FilterRow::Item(i), &mut out);
                    if self.filters_open.contains(&i) {
                        for k in 0..values.len() {
                            push(44.0, FilterRow::Choice(i, k), &mut out);
                        }
                    }
                }
                SourceFilter::Sort { values, .. } => {
                    push(40.0, FilterRow::Item(i), &mut out);
                    for k in 0..values.len() {
                        push(44.0, FilterRow::Choice(i, k), &mut out);
                    }
                }
                SourceFilter::Group { filters, .. } => {
                    push(52.0, FilterRow::Group(i), &mut out);
                    if self.filters_open.contains(&i) {
                        for j in 0..filters.len() {
                            push(44.0, FilterRow::Child(i, j), &mut out);
                        }
                    }
                }
                _ => push(52.0, FilterRow::Item(i), &mut out),
            }
        }
        out
    }

    /// The "Reset" and "Filter" bar along the bottom.
    pub fn filters_bar_top(&self) -> f32 {
        self.height - self.bot_ins - 64.0 * self.density
    }

    pub(super) fn handle_filters_tap(&mut self, x: f32, y: f32) {
        if y >= self.filters_bar_top() {
            if x < self.width * 0.5 {
                self.reset_source_filters();
            } else {
                self.apply_source_filters();
            }
            return;
        }
        let rel = y - self.header_bottom() + self.scroll_y;
        let Some((_, _, row)) = self.filter_rows().into_iter().find(|(ry, rh, _)| rel >= *ry && rel < ry + rh) else {
            return;
        };
        match row {
            FilterRow::Item(i) => match self.browse_filters.get_mut(i) {
                Some(SourceFilter::Select { .. }) => {
                    if !self.filters_open.remove(&i) {
                        self.filters_open.insert(i);
                    }
                }
                Some(SourceFilter::Text { name, state }) => {
                    let (title, initial) = (name.clone(), state.clone());
                    self.filter_prompt = Some((i, None));
                    self.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_FILTER_TEXT, title, hint: String::new(), initial });
                }
                Some(f) => f.toggle(),
                None => {}
            },
            FilterRow::Choice(i, k) => match self.browse_filters.get_mut(i) {
                Some(SourceFilter::Select { state, .. }) => {
                    *state = k;
                    self.filters_open.remove(&i);
                }
                Some(SourceFilter::Sort { index, ascending, .. }) => {
                    if *index == Some(k) {
                        *ascending = !*ascending;
                    } else {
                        *index = Some(k);
                        *ascending = false;
                    }
                }
                _ => {}
            },
            FilterRow::Group(i) => {
                if !self.filters_open.remove(&i) {
                    self.filters_open.insert(i);
                }
            }
            FilterRow::Child(i, j) => {
                let Some(SourceFilter::Group { filters, .. }) = self.browse_filters.get_mut(i) else { return };
                match filters.get_mut(j) {
                    Some(SourceFilter::Text { name, state }) => {
                        let (title, initial) = (name.clone(), state.clone());
                        self.filter_prompt = Some((i, Some(j)));
                        self.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_FILTER_TEXT, title, hint: String::new(), initial });
                    }
                    Some(f) => f.toggle(),
                    None => {}
                }
            }
        }
    }

    /// The person typed a value for a text filter (empty clears it).
    pub(super) fn on_filter_text(&mut self, text: String) {
        let Some((i, child)) = self.filter_prompt.take() else { return };
        let target = match (self.browse_filters.get_mut(i), child) {
            (Some(SourceFilter::Group { filters, .. }), Some(j)) => filters.get_mut(j),
            (f, None) => f,
            _ => None,
        };
        if let Some(SourceFilter::Text { state, .. }) = target {
            *state = text.trim().to_string();
        }
    }
}
