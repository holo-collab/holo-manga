//! The Torrentio add-on's version list. Pressing play on one of its episodes lists the versions
//! first (quality, size, sharers, and the release name beneath) and starts nothing until one is
//! picked; the list opens again from the player's settings list. It is the episode list's own
//! panel (a sheet on a phone, hung under its button on wide screens) holding other rows.
//!
//! Also here: the loading line under the spinner ("2.4 MB/s · 37 sharers") and the message that
//! offers the list again when nothing has arrived for 30 seconds. The core asks the host for
//! the add-on's numbers once a second while a version loads or buffers (`PollTorrentStats`),
//! and tells it when the player closes (`CloseTorrent`); the host does the asking.

use super::*;
use super::glass_parts as gp;
use crate::addons::{TORRENTIO_TOKEN, is_torrentio_source};
use crate::player::TorrentStats;

/// How long nothing may arrive before the list is offered again.
pub const TORRENT_QUIET_MS: u64 = 30_000;
/// How often the add-on is asked for its numbers while a version loads.
const TORRENT_POLL_MS: u64 = 1_000;

/// What the pick over a title's page has so far.
#[derive(Clone)]
pub(crate) enum PickPhase {
    /// The versions are being fetched.
    Loading,
    /// Nothing came: the sentence the panel says.
    Failed(String),
    /// The versions on offer.
    List(Vec<crate::player::Server>),
}

/// The pick of a version before the player opens: the episode asked for, over whatever page is
/// showing. Nothing of it reaches the add-on until a row is picked.
#[derive(Clone)]
pub(crate) struct PrePick {
    pub manga: MangaItem,
    pub episodes: Vec<ChapterItem>,
    pub idx: usize,
    pub phase: PickPhase,
}

/// The wait's words, and the sentence for an answer with no version in it.
pub const PICK_WAITING: &str = "Finding versions...";
pub const PICK_NONE: &str = "No version of this episode was found.";
/// The Retry row's words.
pub const PICK_RETRY: &str = "Retry";

/// One version in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct VersionRow {
    /// "1080p · 1.4 GB · 152 sharers".
    pub title: String,
    /// The release name.
    pub detail: String,
    /// The one playing (or being loaded).
    pub current: bool,
    /// The spoken language in words ("Japanese + English"); empty when the add-on said nothing.
    pub lang: String,
}

/// "2.4 MB/s", "310 KB/s", "80 B/s" (decimal units, as the add-on writes sizes).
fn speed_words(bps: u64) -> String {
    if bps >= 1_000_000 {
        format!("{:.1} MB/s", bps as f64 / 1_000_000.0)
    } else if bps >= 1_000 {
        format!("{} KB/s", (bps as f64 / 1_000.0).round() as u64)
    } else {
        format!("{bps} B/s")
    }
}

/// How the phone's "off on mobile data" sentence begins (TorrentioRoute.kt says the whole of it).
pub const OFF_ON_MOBILE_START: &str = "Playing from torrents is off on mobile data";

/// The hash in a `tio|{hash}|{file}` token.
pub(crate) fn token_hash(token: &str) -> Option<&str> {
    token.strip_prefix(TORRENTIO_TOKEN)?.split('|').next().filter(|h| h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit()))
}

impl AppState {
    /// Pressing play lists the versions first: the add-on is there and this is its episode.
    pub(crate) fn versions_first(&self) -> bool {
        self.torrentio_ready && self.player.as_ref().is_some_and(|p| is_torrentio_source(p.manga.source_id))
    }

    /// The versions on offer, in the order the add-on gave them (best first), as the list shows
    /// them. Empty unless this is an add-on episode.
    pub fn version_rows(&self) -> Vec<VersionRow> {
        let Some(p) = self.player.as_ref().filter(|_| self.versions_first()) else { return Vec::new() };
        p.servers
            .iter()
            .enumerate()
            .flat_map(|(si, s)| s.videos.iter().enumerate().map(move |(vi, v)| (si, vi, v)))
            .map(|(si, vi, v)| VersionRow { title: v.title.clone(), detail: v.detail.clone(), current: p.current == Some((si, vi)), lang: crate::ui::row_language_text(&v.languages, &v.audio_kind) })
            .collect()
    }

    /// Where version `i` of the list is: (server, video).
    fn version_at(&self, i: usize) -> Option<(usize, usize)> {
        let p = self.player.as_ref()?;
        p.servers.iter().enumerate().flat_map(|(si, s)| (0..s.videos.len()).map(move |vi| (si, vi))).nth(i)
    }

    /// A version was picked: it is asked of the add-on, and what was loading before is left
    /// behind. Picking the one that is already playing does nothing.
    pub fn pick_version(&mut self, i: usize) {
        let Some((si, vi)) = self.version_at(i) else { return };
        self.close_jump_list();
        let Some(p) = self.player.as_mut() else { return };
        if p.current == Some((si, vi)) && (p.started || p.loading) {
            return;
        }
        if p.started {
            // Another version of an episode that is playing: carry on from where it was.
            p.resume_ms = p.position_ms;
        }
        let token = p.servers[si].videos[vi].token.clone();
        p.current = Some((si, vi));
        p.loading = true;
        p.error = None;
        p.torrent_hash = token_hash(&token).map(str::to_string);
        p.torrent = None;
        p.torrent_line.clear();
        p.torrent_poll_at = 0;
        self.cmds.push(AppCmd::ResolveVideo { token });
    }

    /// Opens the version list (with the playing one in view).
    pub fn open_versions_list(&mut self) {
        let Some(p) = self.player.as_ref().filter(|_| self.versions_first()) else { return };
        let items: Vec<(usize, &crate::player::VideoOption, bool)> = p
            .servers
            .iter()
            .enumerate()
            .flat_map(|(si, s)| s.videos.iter().enumerate().map(move |(vi, v)| (si, vi, v)))
            .enumerate()
            .map(|(i, (si, vi, v))| (i, v, p.current == Some((si, vi))))
            .collect();
        if items.is_empty() {
            return;
        }
        let (rows, count) = self.version_rows_for(&items);
        let current = rows.iter().position(|r| r.current);
        self.open_jump_with(JumpList { rows, title: "Versions", count, current, versions: true, subs: false, waiting: None, note: false });
    }

    /// The list was put away (a tap outside, the X, Back). With no version ever chosen there is
    /// nothing to show: the player is left, as Back from the player leaves it.
    pub(crate) fn dismiss_jump_list(&mut self, db: &MangaDb) {
        let nothing_chosen = self.pre_pick.is_none() && self.versions_open() && self.player.as_ref().is_some_and(|p| p.current.is_none() && !p.started);
        self.close_jump_list();
        if nothing_chosen {
            self.close_player(db);
        }
    }

    /// The answer to `ResolveVideo` for `token`. One that belongs to a version the person has
    /// since left for another is dropped, its error too; hosts should use this for add-on tokens.
    pub fn on_video_resolved_for(&mut self, token: &str, json: &str, err: &str) {
        if Self::is_addon_token(token) && self.player.as_ref().is_none_or(|p| p.current_video().is_none_or(|c| c.token != token)) {
            return;
        }
        if self.player.as_ref().is_some_and(|p| p.current_video().is_some_and(|v| v.token == token))
            && self.capture_browser_check(err, AppCmd::ResolveVideo { token: token.into() }) { return; }
        self.on_video_resolved(json, err);
    }

    /// The version list is what is open (not the episode list).
    pub fn versions_open(&self) -> bool {
        self.jump_rows().is_some_and(|l| l.versions)
    }

    /// The numbers the add-on gave for the version that loads: the line under the spinner and
    /// the 30-second message follow from them. Nothing is drawn again unless they changed.
    pub fn on_torrent_stats(&mut self, stats: TorrentStats) {
        let Some(p) = self.player.as_mut().filter(|p| p.torrent_hash.is_some()) else { return };
        let (line, message) = (p.torrent_line.clone(), Self::quiet(p.torrent.as_ref()));
        p.torrent = Some(stats);
        let new = Self::line_words(&stats);
        let shown = Self::quiet(p.torrent.as_ref());
        let changed = new != line || shown != message;
        p.torrent_line = new;
        if changed {
            self.needs_redraw = true;
        }
    }

    /// The add-on's `GET /stats` answer as it comes: the numbers go the way `on_torrent_stats`
    /// takes them (both hosts pass the text on whole, so none of its fields is lost on the way),
    /// and its state "error" ends the loading with the add-on's own sentence.
    /// An answer of `GET /stats?hash=`: it counts only while that is the version that loads, so
    /// a late answer about the version left behind can neither show its numbers nor end the new
    /// one's loading with its error.
    pub fn on_torrent_stats_for(&mut self, hash: &str, json: &str) {
        if self.player.as_ref().is_none_or(|p| p.torrent_hash.as_deref() != Some(hash)) {
            return;
        }
        self.on_torrent_stats_json(json);
    }

    pub fn on_torrent_stats_json(&mut self, json: &str) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return };
        let n = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        let state = v.get("state").and_then(|x| x.as_str()).unwrap_or("");
        if state == "error" {
            let said = v.get("error").and_then(|x| x.as_str()).filter(|e| !e.is_empty());
            // Not while the pick is still being resolved: the add-on does not know the version yet.
            let loading = self.player.as_ref().is_some_and(|p| p.torrent_hash.is_some() && p.error.is_none() && !p.loading && p.buffering);
            if loading {
                self.on_playback_error(said.unwrap_or("The add-on could not load this version."));
            }
            return;
        }
        self.on_torrent_stats(TorrentStats {
            stage: crate::player::TorrentStage::from_word(v.get("stage").and_then(|x| x.as_str()).unwrap_or("")),
            down_bps: n("down_bps"),
            sharers: n("sharers") as u32,
            have_bytes: n("have_bytes"),
            waited_ms: n("waited_ms"),
            blocked: state == "blocked",
            since_last_byte_ms: n("since_last_byte_ms"),
        });
    }

    /// The "can't play" card's words: what went wrong, and what a tap on the card does. A version
    /// of the add-on gives "Pick another version" (trying the same one again helps nobody).
    pub fn player_error_words(&self) -> (String, String) {
        let said = self.player.as_ref().and_then(|p| p.error.clone()).unwrap_or_default();
        let act = if self.player_error_opens_settings() {
            "Torrentio settings"
        } else if self.player_error_picks_version() {
            "Pick another version"
        } else {
            "Try again"
        };
        (said, act.to_string())
    }

    /// The error belongs to a version of the add-on: the card offers the list instead of a retry.
    pub fn player_error_picks_version(&self) -> bool {
        !self.player_error_opens_settings()
            && self.versions_first()
            && self.player.as_ref().is_some_and(|p| p.error.is_some() && (p.torrent_hash.is_some() || p.current_video().is_some_and(|v| Self::is_addon_token(&v.token))))
    }

    /// The add-on would not start because the phone is on mobile data and the setting is off: no
    /// other version helps, the card leads to the add-on's settings instead.
    pub fn player_error_opens_settings(&self) -> bool {
        self.torrentio_ready && self.player.as_ref().and_then(|p| p.error.as_deref()).is_some_and(|e| e.starts_with(OFF_ON_MOBILE_START))
    }

    fn line_words(s: &TorrentStats) -> String {
        use crate::player::TorrentStage;
        if s.blocked {
            "Paused on mobile data".to_string()
        } else if s.stage == TorrentStage::Finding {
            "Finding sharers".to_string()
        } else if s.stage == TorrentStage::FileList {
            "Getting the file list".to_string()
        } else if s.stage == TorrentStage::Connecting {
            "Connecting".to_string()
        } else if s.sharers == 0 && s.down_bps == 0 {
            // Only while there is truly nothing to read: some of the file on disk (a replay, or
            // a seek into what is there) is not "looking".
            if s.have_bytes == 0 { "Looking for sharers".to_string() } else { String::new() }
        } else {
            format!("{} · {} sharer{}", speed_words(s.down_bps), s.sharers, if s.sharers == 1 { "" } else { "s" })
        }
    }

    fn quiet(s: Option<&TorrentStats>) -> bool {
        // At the start: nothing of the file for 30 seconds. In the middle: no byte for 30 seconds.
        s.is_some_and(|s| !s.blocked && ((s.have_bytes == 0 && s.waited_ms >= TORRENT_QUIET_MS) || s.since_last_byte_ms >= TORRENT_QUIET_MS))
    }

    /// The loading line, while a version loads or buffers and the add-on has said something.
    pub fn player_torrent_line(&self) -> Option<String> {
        let p = self.player.as_ref()?;
        (p.torrent_hash.is_some() && p.torrent.is_some() && !p.torrent_line.is_empty()).then(|| p.torrent_line.clone())
    }

    /// Nothing has arrived in 30 seconds: the message with its button shows instead of the line.
    pub fn player_torrent_message(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.error.is_none() && (p.loading || p.buffering) && Self::quiet(p.torrent.as_ref()))
    }

    /// The gap the loading line and the message keep from the bars and the skip buttons.
    fn torrent_gap(&self) -> f32 {
        gp::HEADER_GAP_DP * self.density
    }

    /// Under the skip row (the spinner sits between its buttons): the room the line or the
    /// message stands in, down to the bottom bar, each a fixed gap away. (top, bottom)
    fn torrent_room_below_skip(&self) -> (f32, f32) {
        let s = self.player_skip_rect(1);
        (s.y + s.h + self.torrent_gap(), self.player_bottom_bar().y - self.torrent_gap())
    }

    /// The free area between the top bar and the bottom bar, each a fixed gap away.
    fn torrent_room_between_bars(&self) -> (f32, f32) {
        let t = self.player_top_bar();
        (t.y + t.h + self.torrent_gap(), self.player_bottom_bar().y - self.torrent_gap())
    }

    fn torrent_card_h(&self) -> f32 {
        (gp::CORNER_G_DP + gp::ROW_NAME_LINE_DP + gp::HEADER_GAP_DP + gp::BTN_STAND_DP + gp::CORNER_G_DP) * self.density
    }

    /// The free area is too low for spinner, line and card one under the other: the card
    /// takes the spinner's and the line's place, and the skip buttons step aside.
    pub fn player_torrent_replaces(&self) -> bool {
        if !self.player_torrent_message() {
            return false;
        }
        let (a, b) = self.torrent_room_below_skip();
        b - a < self.torrent_card_h()
    }

    /// The skip buttons are not there while the card stands where they are.
    pub fn player_skip_hidden(&self) -> bool {
        self.player_torrent_replaces()
    }

    /// Where the loading line goes: one gap under the skip row the spinner sits in.
    pub fn player_torrent_line_rect(&self) -> Rect {
        let d = self.density;
        let w = (self.width - 2.0 * gp::SIDE_DP * d).min(520.0 * d);
        let (y, _) = self.torrent_room_below_skip();
        Rect::new((self.width - w) * 0.5, y, w, gp::LABEL_H_DP * d)
    }

    /// The 30-second message's card: centred in the free area under the skip buttons, or, when
    /// that is too low for it, in the free area between the bars in place of the spinner.
    pub fn player_torrent_card(&self) -> Rect {
        let d = self.density;
        let w = (self.width - 2.0 * gp::SIDE_DP * d).min(520.0 * d);
        let h = self.torrent_card_h();
        let (a, b) = if self.player_torrent_replaces() { self.torrent_room_between_bars() } else { self.torrent_room_below_skip() };
        Rect::new((self.width - w) * 0.5, (a + (b - a - h) * 0.5).max(a), w, h)
    }

    /// The message's "Pick another version" button.
    pub fn player_torrent_button(&self) -> Rect {
        let (d, c) = (self.density, self.player_torrent_card());
        let pad = gp::CORNER_G_DP * d;
        Rect::new(c.x + pad, c.y + c.h - pad - gp::BTN_STAND_DP * d, c.w - 2.0 * pad, gp::BTN_STAND_DP * d)
    }

    /// A tap on the message's button opens the list. True when it was on it.
    pub(crate) fn player_torrent_tap(&mut self, x: f32, y: f32) -> bool {
        if !self.player_torrent_message() || !self.player_torrent_button().contains(x, y) {
            return false;
        }
        if self.versions_first() {
            self.open_versions_list();
        } else if let Some(p) = self.player.as_mut() {
            p.drawer_open = true;
            p.panel = crate::player::PlayerPanel::Quality;
        }
        true
    }

    /// Asks the host for the add-on's numbers once a second while a version loads or buffers.
    pub(crate) fn torrent_poll(&mut self, now: u64) {
        let Some(p) = self.player.as_mut() else { return };
        let Some(hash) = p.torrent_hash.clone() else { return };
        if p.error.is_some() || !(p.loading || p.buffering) || now < p.torrent_poll_at {
            return;
        }
        p.torrent_poll_at = now + TORRENT_POLL_MS;
        self.cmds.push(AppCmd::PollTorrentStats { hash });
    }

    /// The player is closing: the add-on pauses what it was fetching.
    pub(crate) fn torrent_close(&mut self) {
        if self.player.as_ref().is_some_and(|p| p.torrent_hash.is_some()) {
            self.cmds.push(AppCmd::CloseTorrent);
        }
    }

    /// Is an add-on token's stream address reusable? Never: it is good for this run only.
    pub(crate) fn is_addon_token(token: &str) -> bool {
        token.starts_with(TORRENTIO_TOKEN)
    }
}

impl AppState {
    /// An add-on episode started from a page (not from inside the player): the versions are
    /// picked over that page first.
    pub(crate) fn pick_on_page(&self, manga: &MangaItem, ep: &ChapterItem) -> bool {
        self.torrentio_ready && is_torrentio_source(manga.source_id) && self.screen != Screen::Player && ep.downloaded_path.is_empty()
    }

    /// Starts the pick: the panel opens loading over the page and the versions are asked for.
    pub(crate) fn open_pre_pick(&mut self, manga: MangaItem, episodes: Vec<ChapterItem>, idx: usize) {
        let Some(ep) = episodes.get(idx) else { return };
        let (source_id, episode_url) = (manga.source_id, ep.url.clone());
        self.close_jump_list();
        self.pre_pick = Some(PrePick { manga, episodes, idx, phase: PickPhase::Loading });
        self.cmds.push(AppCmd::FetchVideos { source_id, episode_url });
        self.show_pre_pick();
    }

    /// The panel as the pick stands: the wait, the versions, or the sentence and Retry.
    pub(crate) fn show_pre_pick(&mut self) {
        let Some(pp) = self.pre_pick.as_ref() else { return };
        let mut list = JumpList { rows: Vec::new(), title: "Versions", count: String::new(), current: None, versions: true, subs: false, waiting: None, note: false };
        let row = |idx: usize, name: String, sub: String, heading: bool| JumpRow { idx, name, sub, read: false, current: false, downloaded: false, heading, lang: String::new() };
        match &pp.phase {
            PickPhase::Loading => list.waiting = Some(PICK_WAITING),
            PickPhase::Failed(said) => {
                list.note = true;
                list.rows = vec![row(0, said.clone(), String::new(), true), row(1, PICK_RETRY.into(), String::new(), false)];
            }
            PickPhase::List(servers) => {
                let items: Vec<(usize, &crate::player::VideoOption, bool)> = servers.iter().flat_map(|s| s.videos.iter()).enumerate().map(|(i, v)| (i, v, false)).collect();
                (list.rows, list.count) = self.version_rows_for(&items);
            }
        }
        self.open_jump_with(list);
        self.needs_redraw = true;
    }

    /// The panel's kind while a pick is over a page.
    pub(crate) fn pick_kind(&self) -> Option<ModalKind> {
        let l = self.jump_rows()?;
        if self.lang_pick.is_some() {
            return Some(ModalKind::LanguageList);
        }
        self.pre_pick.as_ref()?;
        Some(if l.waiting.is_some() {
            ModalKind::PickLoading
        } else if l.note {
            ModalKind::PickFailed
        } else {
            ModalKind::PickList
        })
    }

    /// A key while the pick is over a page: the arrows and Page keys scroll its list. False when
    /// no pick is open.
    pub fn pick_key(&mut self, key: ReaderKey) -> bool {
        self.pick_open() && self.jump_key(key)
    }

    /// The pick is open (over a page, nothing playing).
    pub fn pick_open(&self) -> bool {
        self.over_page_pick() && self.jump_open
    }

    /// The answer to `FetchVideos` while the pick waits for it. True when it was taken.
    pub(crate) fn on_pre_pick_answer(&mut self, json: &str, err: &str) -> bool {
        let Some(pp) = self.pre_pick.as_mut().filter(|p| matches!(p.phase, PickPhase::Loading)) else { return false };
        let servers = crate::player::parse_servers(json);
        if err.is_empty() {
            // The add-on names each answer by its episode: one for another episode is not ours.
            let want = format!("{TORRENTIO_TOKEN}{}", pp.episodes[pp.idx].url);
            if servers.iter().any(|s| Self::is_addon_token(&s.token) && s.token != want) {
                return true;
            }
        }
        let full = self.jump_layout().map(|l| l.panel.h);
        let Some(pp) = self.pre_pick.as_mut() else { return false };
        pp.phase = if !err.is_empty() {
            PickPhase::Failed(err.to_string())
        } else if servers.iter().all(|s| s.videos.is_empty()) {
            PickPhase::Failed(PICK_NONE.to_string())
        } else {
            PickPhase::List(servers)
        };
        self.show_pre_pick();
        // A list shorter than the box it opens in: the box eases down to it (at once in Classic
        // and under Reduce motion).
        if let (Some(full), Some(to)) = (full, self.jump_layout().map(|l| l.panel.h)) {
            if to < full - 0.5 && self.animate_ui() && !self.reduced_motion() {
                self.pick_h = Some(full);
                self.pick_to = to;
            }
        }
        true
    }

    /// The pick's wait or failure: the panel takes the height of a long list.
    pub(crate) fn pick_waits(&self) -> bool {
        self.pre_pick.as_ref().is_some_and(|p| !matches!(p.phase, PickPhase::List(_)))
    }

    /// One step of the box easing down to a short list's height.
    pub(crate) fn step_pick_height(&mut self, dt: f32) {
        let Some(h) = self.pick_h else { return };
        let next = self.pick_to + (h - self.pick_to) * (-14.0 * dt).exp();
        if !self.animate_ui() || self.reduced_motion() || (next - self.pick_to).abs() < 0.5 {
            self.pick_h = None;
        } else {
            self.pick_h = Some(next);
        }
        self.needs_redraw = true;
    }

    /// A row of the pick was tapped: a version opens the player on it, Retry asks again.
    pub(crate) fn pre_pick_row(&mut self, idx: usize, pos: usize) {
        let Some(pp) = self.pre_pick.as_mut() else { return };
        match &pp.phase {
            PickPhase::Loading => {}
            PickPhase::Failed(_) => {
                if pos == 1 {
                    let (source_id, episode_url) = (pp.manga.source_id, pp.episodes[pp.idx].url.clone());
                    pp.phase = PickPhase::Loading;
                    self.cmds.push(AppCmd::FetchVideos { source_id, episode_url });
                    self.show_pre_pick();
                }
            }
            PickPhase::List(_) => {
                let Some(pp) = self.pre_pick.take() else { return };
                self.close_jump_list();
                let PickPhase::List(servers) = pp.phase else { return };
                self.open_player_with(pp.manga, pp.episodes, pp.idx, Some(servers));
                self.pick_version(idx);
            }
        }
    }

    /// Where the pick's panel hangs from over a page: a small place at the top right of the
    /// page's content, under the header.
    pub(crate) fn pick_anchor(&self) -> Rect {
        let d = self.density;
        let s = gp::CONTROL_DP * d;
        Rect::new(self.content_left() + self.content_width() - gp::SIDE_DP * d - s, self.header_bottom() - s, s, s)
    }

    /// The shape the hung pick hangs under: it ends where the header ends.
    pub(crate) fn pick_capsule(&self) -> Rect {
        let a = self.pick_anchor();
        Rect::new(a.x, a.y + a.h, a.w, 0.0)
    }
}
