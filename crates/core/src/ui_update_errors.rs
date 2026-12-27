//! Why titles failed in the last library update: one card per cause, in plain words.

use super::*;

/// One title the last library update could not check.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateError {
    pub manga_id: i64,
    pub source_id: i64,
    pub title: String,
    /// "Source (LANG)".
    pub source: String,
    /// The technical message, as the extension reported it.
    pub reason: String,
    /// Started from the Anime side.
    pub anime: bool,
}

/// What went wrong, in everyday words. The raw message stays available underneath.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorCause {
    /// The phone has no network at all (never listed per title).
    NoConnection,
    /// The site's name could not be turned into an address.
    Lookup,
    /// The address was found but the site could not be reached.
    Connect,
    Refused,
    TimedOut,
    /// The site's page no longer looks the way the extension expects.
    PageChanged,
    Other,
}

fn has_code(msg: &str, code: &str) -> bool {
    let b = msg.as_bytes();
    msg.match_indices(code).any(|(i, _)| {
        let before = i == 0 || !b[i - 1].is_ascii_digit();
        let after = i + code.len() >= b.len() || !b[i + code.len()].is_ascii_digit();
        before && after
    })
}

impl ErrorCause {
    pub fn classify(msg: &str) -> ErrorCause {
        let m = msg.to_lowercase();
        let any = |keys: &[&str]| keys.iter().any(|k| m.contains(k));
        if any(&["no connection to the internet"]) {
            ErrorCause::NoConnection
        } else if any(&["unable to resolve host", "no address associated", "unknownhost", "nodename nor servname", "name or service not known", "temporary failure in name resolution"]) {
            ErrorCause::Lookup
        } else if any(&["timeout", "timed out", "took too long"]) {
            ErrorCause::TimedOut
        } else if any(&["holo_browser_challenge", "cloudflare", "refused the request", "forbidden", "too many requests", "access denied"])
            || ["401", "403", "429", "503"].iter().any(|c| has_code(msg, c))
        {
            ErrorCause::Refused
        } else if any(&["failed to connect", "unreachable", "connection reset", "connection refused", "unexpected end of stream", "ssl", "handshake", "connection abort", "broken pipe", "no route to host"]) {
            ErrorCause::Connect
        } else if any(&["expected", "jsonexception", "json", "nosuchelement", "element", "selector", "indexoutofbounds", "nullpointer", "null cannot", "classcast", "serializ", "unexpected", "missing field", "parse", "is null", "cannot be cast"]) {
            ErrorCause::PageChanged
        } else {
            ErrorCause::Other
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            ErrorCause::NoConnection => "No connection",
            ErrorCause::Lookup => "Couldn't find the site's address",
            ErrorCause::Connect => "Couldn't connect to the site",
            ErrorCause::Refused => "The site refused the request",
            ErrorCause::TimedOut => "Timed out",
            ErrorCause::PageChanged => "The site's page changed",
            ErrorCause::Other => "Something else went wrong",
        }
    }
}

/// The titles that failed for one cause on one site.
#[derive(Clone, Debug, PartialEq)]
pub struct ErrorGroup {
    pub key: String,
    pub cause: ErrorCause,
    /// "Source (LANG)".
    pub source: String,
    pub items: Vec<UpdateError>,
    /// The technical message, in full (the most common one in this group).
    pub raw: String,
}

impl ErrorGroup {
    /// "Weeb Central (EN) · 167 titles"
    pub fn site_line(&self) -> String {
        let n = self.items.len();
        format!("{} · {n} {}", self.source, if n == 1 { "title" } else { "titles" })
    }
}

/// What a part of an opened card is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UeKind {
    Hint,
    /// "Technical details", a row that opens and closes the raw message.
    Details,
    Raw,
    /// The buttons: Try again, and Copy once the details are open.
    Actions,
    SwitchSource,
    Title(usize),
    /// "Show all N" / "Show fewer".
    ShowAll,
}

/// A part of a card: where it is on the page, from the top of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UePart {
    pub kind: UeKind,
    pub y: f32,
    pub h: f32,
}

/// One card of the page: the header (always) and, when opened, its parts.
#[derive(Clone, Debug, PartialEq)]
pub struct UeCard {
    pub gi: usize,
    pub y: f32,
    pub h: f32,
    pub head_h: f32,
    pub open: bool,
    pub parts: Vec<UePart>,
}

/// Where the card column sits and how wide its text is (all in pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UeGeom {
    pub x: f32,
    pub w: f32,
    pub pad: f32,
    /// Room for the header's text (the card less its padding and the arrow).
    pub head_text_w: f32,
    pub body_text_w: f32,
}

/// The first few titles of an opened card.
pub const UE_TITLES_SHOWN: usize = 3;

/// Text sizes in dp (the drawing side uses the same).
pub const UE_EM_TITLE: f32 = 16.0;
pub const UE_EM_SMALL: f32 = 13.0;
pub const UE_EM_RAW: f32 = 12.0;
pub const UE_EM_ITEM: f32 = 15.0;

impl AppState {
    /// Failures of the last update on the currently shown side (Manga or Anime), one group per cause and site.
    pub fn update_error_groups(&self) -> Vec<ErrorGroup> {
        let cur_anime = self.kind() == 1;
        let mut groups: Vec<ErrorGroup> = Vec::new();
        for e in self.update_errors.iter().filter(|e| e.anime == cur_anime) {
            let cause = ErrorCause::classify(&e.reason);
            // "Something else" keeps different messages apart: they are different problems.
            let key = if cause == ErrorCause::Other {
                format!("{cause:?}|{}|{}|{}", e.source_id, e.source, e.reason)
            } else {
                format!("{cause:?}|{}|{}", e.source_id, e.source)
            };
            match groups.iter_mut().find(|g| g.key == key) {
                Some(g) => g.items.push(e.clone()),
                None => groups.push(ErrorGroup { key, cause, source: e.source.clone(), raw: e.reason.clone(), items: vec![e.clone()] }),
            }
        }
        for g in &mut groups {
            g.items.sort_by_key(|e| e.title.to_lowercase());
            // The message most titles share is the one worth showing.
            let mut counts: Vec<(&str, usize)> = Vec::new();
            for e in &g.items {
                match counts.iter_mut().find(|c| c.0 == e.reason) {
                    Some(c) => c.1 += 1,
                    None => counts.push((&e.reason, 1)),
                }
            }
            if let Some(best) = counts.iter().max_by_key(|c| c.1) {
                g.raw = best.0.to_string();
            }
        }
        groups.sort_by(|a, b| b.items.len().cmp(&a.items.len()).then_with(|| a.key.cmp(&b.key)));
        groups
    }

    fn ue_key(text: &str, em: f32, w: f32) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        ("update-errors", text, em.to_bits(), w.to_bits()).hash(&mut h);
        h.finish()
    }

    /// Lines a text takes at a width: what the drawing side measured, else a guess.
    pub fn ue_lines(&self, text: &str, em: f32, w: f32) -> usize {
        if let Some(m) = self.desc_measured.borrow().get(&Self::ue_key(text, em, w)) {
            return m.0.max(1);
        }
        let per = (w / (em * 0.52)).max(8.0) as usize;
        text.split('\n').map(|l| l.chars().count().div_ceil(per).max(1)).sum::<usize>().max(1)
    }

    pub fn ue_measured(&self, text: &str, em: f32, w: f32) -> bool {
        self.desc_measured.borrow().contains_key(&Self::ue_key(text, em, w))
    }

    pub fn set_ue_lines(&self, text: &str, em: f32, w: f32, n: usize) {
        self.desc_measured.borrow_mut().insert(Self::ue_key(text, em, w), (n, 0));
    }

    pub fn ue_geom(&self) -> UeGeom {
        let d = self.density;
        let inset = ui_parts::MARGIN_DP * d;
        // The page's own width: a computer keeps list pages to a column, as the others do.
        let room = (self.content_width() - 2.0 * inset).max(1.0);
        let x = self.content_left() + inset;
        let pad = 16.0 * d;
        UeGeom { x, w: room, pad, head_text_w: room - 2.0 * pad - 30.0 * d, body_text_w: room - 2.0 * pad }
    }

    /// The group whose card is opened, if any (a stale choice is dropped).
    fn ue_open_index(&self, groups: &[ErrorGroup]) -> Option<usize> {
        let k = self.ue_open.as_ref()?;
        groups.iter().position(|g| &g.key == k)
    }

    /// The page as drawn: the cards from the top of the list, with every part's place.
    pub fn update_error_cards(&self) -> Vec<UeCard> {
        let d = self.density;
        let g = self.ue_geom();
        let groups = self.update_error_groups();
        let open = self.ue_open_index(&groups);
        let gap = 12.0 * d;
        let mut y = 8.0 * d;
        let mut out = Vec::new();
        for (gi, grp) in groups.iter().enumerate() {
            let head_h = (g.pad * 2.0
                + self.ue_lines(grp.cause.title(), UE_EM_TITLE * d, g.head_text_w) as f32 * 21.0 * d
                + 3.0 * d
                + self.ue_lines(&grp.site_line(), UE_EM_SMALL * d, g.head_text_w) as f32 * 17.0 * d)
                .max(60.0 * d);
            let mut parts = Vec::new();
            let mut cy = y + head_h;
            let is_open = open == Some(gi);
            if is_open {
                let mut push = |kind: UeKind, h: f32, cy: &mut f32| {
                    parts.push(UePart { kind, y: *cy, h });
                    *cy += h;
                };
                push(UeKind::Details, 46.0 * d, &mut cy);
                if self.ue_details {
                    push(UeKind::Raw, self.ue_lines(&grp.raw, UE_EM_RAW * d, g.body_text_w) as f32 * 16.0 * d + 12.0 * d, &mut cy);
                }
                push(UeKind::Actions, 60.0 * d, &mut cy);
                if grp.cause != ErrorCause::NoConnection && grp.items.first().is_some_and(|e| e.source_id != LOCAL_SOURCE_ID
                    && self.library.iter().any(|m| m.source_id == e.source_id)) {
                    push(UeKind::SwitchSource, 48.0 * d, &mut cy);
                }
                let shown = if self.ue_all { grp.items.len() } else { grp.items.len().min(UE_TITLES_SHOWN) };
                for (i, e) in grp.items.iter().take(shown).enumerate() {
                    let lines = self.ue_lines(&e.title, UE_EM_ITEM * d, g.body_text_w - 24.0 * d) as f32;
                    push(UeKind::Title(i), 26.0 * d + lines * 19.0 * d, &mut cy);
                }
                if grp.items.len() > UE_TITLES_SHOWN {
                    push(UeKind::ShowAll, 48.0 * d, &mut cy);
                }
                cy += 6.0 * d;
            }
            out.push(UeCard { gi, y, h: cy - y, head_h, open: is_open, parts });
            y = cy + gap;
        }
        out
    }

    /// Total height of the list (for scrolling).
    pub fn update_error_content_h(&self) -> f32 {
        self.update_error_cards().last().map_or(0.0, |c| c.y + c.h + self.scroll_bottom_gap())
    }

    /// The part of a card that holds the Try again button, and the Copy button when shown.
    pub fn ue_buttons(&self, part: &UePart) -> (Rect, Option<Rect>) {
        let d = self.density;
        let g = self.ue_geom();
        // Two buttons side by side fit inside the card's padding on a narrow phone.
        let (bw, bh) = ((140.0 * d).min((g.body_text_w - 12.0 * d) * 0.5), 40.0 * d);
        let top = part.y + (part.h - bh) * 0.5;
        let retry = Rect::new(g.x + g.pad, top, bw, bh);
        let copy = self.ue_details.then(|| Rect::new(g.x + g.pad + bw + 12.0 * d, top, bw, bh));
        (retry, copy)
    }

    /// Test aid: shows sample causes made from the first library titles and opens the page.
    /// Nothing is saved or checked.
    pub fn debug_sample_errors(&mut self, db: &MangaDb) {
        let items = db.list_library(None, "", 0).unwrap_or_default();
        let msgs = [
            "Unable to resolve host \"weebcentral.com\": No address associated with hostname",
            "HTTP error 403 — tap WebView to solve Cloudflare",
            "SocketTimeoutException: timeout",
            "Expected a string but was BEGIN_ARRAY at line 1 column 2 path $.data",
            "java.lang.IllegalStateException: something nobody planned for",
        ];
        self.update_errors.clear();
        for (i, m) in items.iter().take(24).enumerate() {
            let k = if i < 12 { 0 } else { 1 + (i - 12) % 4 };
            let label = self.source_label(m.source_id);
            self.update_errors.push(UpdateError { manga_id: m.id, source_id: m.source_id, title: m.title.clone(), source: label, reason: msgs[k].into(), anime: false });
        }
        self.ue_open = None;
        self.screen = Screen::UpdateErrors;
    }

    /// "Source (LANG)" for a source id, as the error list shows it.
    pub(super) fn source_label(&self, source_id: i64) -> String {
        match self.resolve_source_info(source_id) {
            Some(s) if s.lang.is_empty() => s.name.clone(),
            Some(s) => format!("{} ({})", s.name, s.lang.to_ascii_uppercase()),
            None => format!("Source {source_id}"),
        }
    }

    /// The titles the connection was lost for on `anime` side (`false` = Manga, `true` = Anime).
    pub fn unreached_count_for(&self, anime: bool) -> usize {
        self.update_errors
            .iter()
            .filter(|e| e.anime == anime && ErrorCause::classify(&e.reason) == ErrorCause::NoConnection)
            .count()
    }

    /// The titles the connection was lost for on the currently shown side (not checked, to be continued).
    pub fn unreached_count(&self) -> usize {
        self.unreached_count_for(self.kind() == 1)
    }

    /// The stopped state `(checked, total)` for the currently shown side (Manga or Anime).
    pub fn active_update_stopped(&self) -> Option<(usize, usize)> {
        if self.kind() == 1 { self.update_stopped_anime } else { self.update_stopped }
    }

    /// There are failures to look at on the currently shown side (the strip's "See why" opens them).
    pub fn update_errors_has_reasons(&self) -> bool {
        let cur_anime = self.kind() == 1;
        self.update_errors.iter().any(|e| e.anime == cur_anime)
    }

    /// The strip's words: "3 failed to update", or how far a run got when the connection was lost.
    pub fn update_errors_line(&self) -> String {
        let cur_anime = self.kind() == 1;
        if let Some((checked, total)) = self.active_update_stopped() {
            return format!("Stopped \u{b7} checked {checked} of {total}");
        }
        let lost = self.unreached_count_for(cur_anime);
        if lost > 0 {
            let run_total = if cur_anime { self.update_run_total_anime } else { self.update_run_total };
            let total = run_total.max(lost);
            return format!("Checked {} of {total} · connection lost", total - lost);
        }
        let count = self.update_errors.iter().filter(|e| e.anime == cur_anime).count();
        format!("{count} failed to update")
    }

    /// The strip on Updates that leads here: shown when the last update on this side had failures.
    pub fn shows_update_errors_strip(&self) -> bool {
        self.lib_sync.is_none() && (self.update_errors_has_reasons() || self.active_update_stopped().is_some())
    }

    /// Opens a card (closing the one that was open), or closes it again.
    pub fn ue_toggle(&mut self, key: &str) {
        if self.ue_open.as_deref() == Some(key) {
            self.ue_open = None;
        } else {
            self.ue_open = Some(key.to_string());
        }
        self.ue_details = false;
        self.ue_all = false;
    }

    /// Checks just this group's titles again (nothing else is touched). Returns how many were queued.
    pub fn retry_update_error_group(&mut self, key: &str, db: &MangaDb) -> usize {
        if self.lib_sync.is_some() {
            self.toast(self.tr("Already checking for new chapters"));
            return 0;
        }
        let Some(group) = self.update_error_groups().into_iter().find(|g| g.key == key) else { return 0 };
        let ids: std::collections::HashSet<i64> = group.items.iter().map(|e| e.manga_id).collect();
        let anime = group.items.iter().any(|e| e.anime);
        let kept_same: Vec<UpdateError> = self
            .update_errors
            .iter()
            .filter(|e| e.anime == anime && !ids.contains(&e.manga_id))
            .cloned()
            .collect();
        let kept_all: Vec<UpdateError> = self
            .update_errors
            .iter()
            .filter(|e| e.anime != anime || !ids.contains(&e.manga_id))
            .cloned()
            .collect();
        let installed: HashSet<i64> = self.sources.iter().map(|s| s.id).collect();
        let mut by_source: HashMap<i64, Vec<(String, String)>> = HashMap::new();
        for e in &group.items {
            if !installed.contains(&e.source_id) {
                continue;
            }
            if let Ok(Some(m)) = db.get_manga_by_id(e.manga_id) {
                by_source.entry(e.source_id).or_default().push((m.url, m.title));
            }
        }
        let n = self.start_sync(by_source, anime);
        if n > 0 {
            self.update_errors = kept_all;
            if let Some(s) = self.lib_sync.as_mut() {
                s.kept_errors = kept_same;
                s.retry = true;
            }
            self.ue_open = None;
        }
        n
    }

    /// A tap on the update errors page: a card opens or closes, a button acts, a title opens its page.
    pub(super) fn handle_update_errors_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let rel = y - self.header_bottom() + self.scroll_y;
        let groups = self.update_error_groups();
        let g = self.ue_geom();
        for card in self.update_error_cards() {
            if rel < card.y || rel >= card.y + card.h || x < g.x || x >= g.x + g.w {
                continue;
            }
            let grp = &groups[card.gi];
            if rel < card.y + card.head_h {
                self.ue_toggle(&grp.key);
                return;
            }
            let Some(part) = card.parts.iter().find(|p| rel >= p.y && rel < p.y + p.h) else { return };
            match part.kind {
                UeKind::SwitchSource => {
                    let Some(first) = grp.items.first() else { return };
                    let failed: HashSet<_> = grp.items.iter().map(|e| e.manga_id).collect();
                    let selected = self.library.iter()
                        .filter(|m| m.source_id == first.source_id && failed.contains(&m.id))
                        .map(|m| m.id).collect();
                    self.review_source_titles(first.source_id, grp.source.clone(), selected);
                }
                UeKind::Details => self.ue_details = !self.ue_details,
                UeKind::Actions => {
                    let (retry, copy) = self.ue_buttons(part);
                    if retry.contains(x, rel) {
                        self.retry_update_error_group(&grp.key.clone(), db);
                    } else if copy.is_some_and(|c| c.contains(x, rel)) {
                        let text = format!("{}\n{}\n{}", grp.cause.title(), grp.source, grp.raw);
                        self.cmds.push(AppCmd::CopyToClipboard { label: "Update error".into(), text });
                        self.toast(self.tr("Copied"));
                    }
                }
                UeKind::ShowAll => {
                    self.ue_all = !self.ue_all;
                }
                UeKind::Title(i) => {
                    if let Some(e) = grp.items.get(i)
                        && let Ok(Some(m)) = db.get_manga_by_id(e.manga_id)
                    {
                        self.open_manga_detail(m, db);
                    }
                }
                UeKind::Hint | UeKind::Raw => {}
            }
            return;
        }
    }
}
