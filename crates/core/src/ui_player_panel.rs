//! The player's side panel beyond quality: a subtitle list with "Off" first, a speed list
//! (0.5x to 2x) and the episode list, each opened by its own button in the top bar.

use super::*;
use crate::addons::Feature;
use crate::player::PlayerPanel;

/// What a line of the panel does when picked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PanelAct {
    /// Modern settings list: the subtitle list (subtitles and spoken languages).
    OpenSubtitles,
    /// The sound tracks of the file: the same list, which holds them under "Spoken language".
    OpenAudio,
    Speed(f32),
    /// Modern settings list: the episode list panel (the same one the bar's list button opens).
    OpenEpisodes,
    /// Modern settings list: go to the quality, speed or other panel.
    Open(PlayerPanel),
    /// Modern settings list: lock the screen against stray touches.
    Lock,
    /// A line of the upscaler, smooth motion or method list.
    Pick(Choice, usize),
    /// The picture list: turn RTX HDR on or off.
    RtxHdr,
    /// The line under a greyed choice: a click opens Add-ons.
    NeedsAddon(crate::addons::Addon),
    PrevEpisode,
    NextEpisode,
    /// Toggle automatic playback of the next episode when the current one finishes.
    AutoplayNext,
    /// Start or stop & save a lossless video clip of the playing episode.
    ToggleClip,
}

const SPEEDS: [f32; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// "1.5x", "2x": a playback speed as people write it.
pub fn speed_label(s: f32) -> String {
    format!("{}x", (s * 100.0).round() / 100.0)
}

impl AppState {
    /// The speed button, left of the subtitles button (or the quality one without subtitles).
    pub fn player_speed_rect(&self) -> Rect {
        let d = self.density;
        let right = if self.player_shows_subs_button() { self.player_subs_rect() } else { self.player_quality_rect() };
        if self.modern() {
            return Rect::new(0.0, 0.0, 0.0, 0.0); // Modern: speed lives in the settings list
        }
        Rect::new(right.x - 64.0 * d, right.y, 56.0 * d, 40.0 * d)
    }

    /// The episode-list button, left of the speed button.
    pub fn player_episodes_rect(&self) -> Rect {
        let d = self.density;
        let s = self.player_speed_rect();
        if self.modern() {
            return Rect::new(0.0, 0.0, 0.0, 0.0); // Modern: the episode list lives in the settings list
        }
        Rect::new(s.x - 56.0 * d, s.y, 48.0 * d, 40.0 * d)
    }

    /// Classic: the picture button ("Picture"), left of the episode list's button (or the
    /// speed button without one). Modern reaches it through the settings list.
    pub fn player_look_rect(&self) -> Rect {
        let d = self.density;
        if self.modern() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        let left = if self.player_shows_episodes_button() { self.player_episodes_rect() } else { self.player_speed_rect() };
        Rect::new(left.x - 76.0 * d, left.y, 68.0 * d, 40.0 * d)
    }

    pub fn player_shows_episodes_button(&self) -> bool {
        // Modern has no such button; its list has the row (see `player_panel_items`).
        !self.modern() && self.player.as_ref().is_some_and(|p| p.episodes.len() > 1)
    }

    /// "1x", "1.5x": what the speed button says.
    pub fn player_speed_label(&self) -> String {
        speed_label(self.player.as_ref().map_or(1.0, |p| p.speed))
    }

    /// The open panel's lines: a title, then `(label, is the current one, what picking does)`.
    pub fn player_panel_items(&self) -> Vec<(String, bool, Option<PanelAct>)> {
        let Some(p) = self.player.as_ref() else { return Vec::new() };
        let mut out = Vec::new();
        match p.panel {
            PlayerPanel::Quality => {}
            PlayerPanel::Menu => {
                out.push((self.tr("Player").to_string(), false, None));
                out.push((self.tr("Quality").to_string(), false, Some(PanelAct::Open(PlayerPanel::Quality))));
                out.push((self.tr("Speed").to_string(), false, Some(PanelAct::Open(PlayerPanel::Speed))));
                out.push((self.tr("Picture").to_string(), false, Some(PanelAct::Open(PlayerPanel::Look))));
                if !self.desktop {
                    out.push((self.tr("One-hand controls").to_string(), false, Some(PanelAct::Open(PlayerPanel::OneHand))));
                }
                if self.modern() && !self.player_shows_subs_button() {
                    out.push((self.tr("Subtitles").to_string(), false, Some(PanelAct::OpenSubtitles)));
                }
                if p.file_tracks.iter().filter(|t| t.kind == crate::player::TrackKind::Audio).count() >= 2 {
                    out.push((self.tr("Audio").to_string(), false, Some(PanelAct::OpenAudio)));
                }
                if p.episodes.len() > 1 {
                    out.push((self.tr("Episodes").to_string(), false, Some(PanelAct::OpenEpisodes)));
                }
                if p.has_prev_episode() {
                    out.push((self.tr("Previous episode").to_string(), false, Some(PanelAct::PrevEpisode)));
                }
                if p.has_next_episode() {
                    out.push((self.tr("Next episode").to_string(), false, Some(PanelAct::NextEpisode)));
                }
                if p.episodes.len() > 1 {
                    out.push((self.tr("Autoplay next").to_string(), false, Some(PanelAct::AutoplayNext)));
                }
                if p.current_video().is_some_and(|v| !v.url.is_empty()) && !p.clip_saving {
                    let (lbl, active) = if p.clip_start_ms.is_some() {
                        (self.tr("Stop & save clip"), true)
                    } else {
                        (self.tr("Record clip"), false)
                    };
                    out.push((lbl.to_string(), active, Some(PanelAct::ToggleClip)));
                }
                if self.player_shows_lock() {
                    out.push((self.tr("Lock the screen").to_string(), false, Some(PanelAct::Lock)));
                }
            }
            PlayerPanel::Look => {
                out.push((self.tr("Picture").to_string(), false, None));
                if !self.platform_lacks.contains(&crate::ui::Lacks::VideoUpscaling) {
                    out.push((self.tr("Upscaler").to_string(), false, Some(PanelAct::Open(PlayerPanel::Upscaler))));
                }
                if !self.platform_lacks.contains(&crate::ui::Lacks::SmoothMotion) {
                    out.push((self.tr("Smooth motion").to_string(), false, Some(PanelAct::Open(PlayerPanel::Smooth))));
                }
                if self.player_method_row().is_some() {
                    out.push((self.tr("Motion method").to_string(), false, Some(PanelAct::Open(PlayerPanel::SmoothMethod))));
                }
                if self.desktop && self.rtx_hdr {
                    out.push(("NVIDIA RTX HDR".to_string(), false, Some(PanelAct::RtxHdr)));
                    if let Some(a) = self.feature_blocked(Feature::RtxHdr).filter(|_| !self.settings.player_rtx_hdr) {
                        out.push((a.needs_line(), false, Some(PanelAct::NeedsAddon(a))));
                    }
                }
            }
            PlayerPanel::Upscaler | PlayerPanel::Smooth | PlayerPanel::SmoothMethod => {
                let (title, c) = match p.panel {
                    PlayerPanel::Upscaler => (self.tr("Upscaler"), Choice::PlayerUpscaler),
                    PlayerPanel::Smooth => (self.tr("Smooth motion"), Choice::PlayerSmooth),
                    _ => (self.tr("Motion method"), Choice::PlayerSmoothMethod),
                };
                out.push((title.to_string(), false, None));
                let (names, cur) = self.choice_options(c);
                for (i, n) in names.into_iter().enumerate() {
                    out.push((n, i == cur, Some(PanelAct::Pick(c, i))));
                    if let Some(a) = self.choice_blocked(c, i) {
                        // The line under a greyed choice: it says what is missing, and a click opens Add-ons.
                        out.push((a.needs_line(), false, Some(PanelAct::NeedsAddon(a))));
                    }
                }
            }
            PlayerPanel::Speed => {
                out.push((self.tr("Speed").to_string(), false, None));
                for s in SPEEDS {
                    let label = if s == 1.0 { self.tr("Normal").to_string() } else { speed_label(s) };
                    out.push((label, (p.speed - s).abs() < 0.01, Some(PanelAct::Speed(s))));
                }
            }
            PlayerPanel::OneHand => {
                out.push((self.tr("One-hand controls").to_string(), false, None));
                let (names, cur) = self.choice_options(Choice::PlayerOneHand);
                for (i, n) in names.into_iter().enumerate() {
                    out.push((n, i == cur, Some(PanelAct::Pick(Choice::PlayerOneHand, i))));
                }
            }
        }
        out
    }

    /// The words at the end of a picture-list line: what is set now.
    pub fn player_panel_value(&self, act: PanelAct) -> Option<String> {
        match act {
            PanelAct::Open(PlayerPanel::Upscaler) => Some(crate::model::player_upscaler_name(&self.settings.player_upscaler).to_string()),
            PanelAct::Open(PlayerPanel::Smooth) => {
                Some(self.choice_options(Choice::PlayerSmooth)).map(|(n, i)| n.get(i).cloned().unwrap_or_default())
            }
            PanelAct::Open(PlayerPanel::SmoothMethod) => {
                Some(self.choice_options(Choice::PlayerSmoothMethod)).map(|(n, i)| n.get(i).cloned().unwrap_or_default())
            }
            PanelAct::Open(PlayerPanel::OneHand) => Some(self.tr(self.settings.player_one_hand.short_label()).to_string()),
            PanelAct::RtxHdr => Some(if self.settings.player_rtx_hdr { self.tr("On") } else { self.tr("Off") }.to_string()),
            PanelAct::AutoplayNext => Some(if self.settings.player_autoplay_next { self.tr("On") } else { self.tr("Off") }.to_string()),
            _ => None,
        }
    }

    /// A line of the picture list that is greyed for want of an add-on.
    pub fn panel_act_blocked(&self, act: PanelAct) -> bool {
        match act {
            PanelAct::Pick(c, i) => self.choice_blocked(c, i).is_some(),
            PanelAct::RtxHdr => !self.settings.player_rtx_hdr && self.feature_blocked(Feature::RtxHdr).is_some(),
            PanelAct::NeedsAddon(_) => true,
            _ => false,
        }
    }

    /// The panel's furthest scroll: how far its lines run past the panel's bottom.
    pub fn player_drawer_max_scroll(&self) -> f32 {
        let Some(p) = self.player.as_ref() else { return 0.0 };
        let n = match p.panel {
            PlayerPanel::Quality => p.drawer_rows().len(),
            _ => self.player_panel_items().len(),
        };
        let dr = self.player_drawer_rect();
        let top = self.player_drawer_row_rect(0).y + p.drawer_scroll;
        (top + n as f32 * self.player_drawer_row_h() + 8.0 * self.density - (dr.y + dr.h)).max(0.0)
    }

    /// A choice made in the player: kept like the Settings page keeps it, and the video told.
    pub(crate) fn player_look_pick(&mut self, c: Choice, i: usize, db: &MangaDb) {
        self.apply_choice(c, i, db);
        self.player_look_changed();
    }

    /// The picture settings changed while a video plays: the computer's player applies them now.
    pub(crate) fn player_look_changed(&mut self) {
        if self.desktop {
            self.cmds.push(AppCmd::PlayerLookChanged);
        }
    }

    /// U in the player: the upscaler off, and back on as it last was.
    pub fn player_toggle_upscaler(&mut self, now: u64, db: &MangaDb) -> bool {
        if self.screen != Screen::Player || self.player.as_ref().is_none_or(|p| p.locked) {
            return false;
        }
        let cur = self.settings.player_upscaler.clone();
        let keys: Vec<&str> = self.player_upscalers().into_iter().map(|(k, _)| k).collect();
        let want = if cur != "off" {
            self.last_upscaler = cur;
            "off".to_string()
        } else if keys.contains(&self.last_upscaler.as_str())
            && self.last_upscaler != "off"
            && Self::upscaler_feature(&self.last_upscaler).and_then(|f| self.feature_blocked(f)).is_none()
        {
            self.last_upscaler.clone()
        } else {
            "anime4k".to_string()
        };
        if let Some(i) = keys.iter().position(|k| *k == want) {
            self.apply_choice(Choice::PlayerUpscaler, i, db);
        }
        self.player_look_changed();
        let name = crate::model::player_upscaler_name(&self.settings.player_upscaler);
        if let Some(p) = self.player.as_mut() {
            p.hud = Some((crate::player::Hud::Upscaler(name), now + 1_500));
        }
        true
    }

    /// I in the player: smooth motion off, and back on at the strength it last had.
    pub fn player_toggle_smooth(&mut self, now: u64, db: &MangaDb) -> bool {
        if self.screen != Screen::Player || self.player.as_ref().is_none_or(|p| p.locked) {
            return false;
        }
        let cur = self.settings.player_smooth;
        let want = if cur > 0 {
            self.last_smooth = cur;
            0
        } else if self.last_smooth >= 2 {
            self.last_smooth
        } else {
            2
        };
        let i = [0u32, 2, 3, 4, 5].iter().position(|n| *n == want).unwrap_or(0);
        self.apply_choice(Choice::PlayerSmooth, i, db);
        self.player_look_changed();
        if let Some(p) = self.player.as_mut() {
            p.hud = Some((crate::player::Hud::Smooth(self.settings.player_smooth), now + 1_500));
        }
        true
    }

    /// A tap while the subtitle, speed or episode panel is open: pick a line, or close it.
    pub(crate) fn player_panel_tap(&mut self, x: f32, y: f32, now: u64, db: &MangaDb) {
        let inside = self.player_drawer_rect().contains(x, y);
        let pick = if inside {
            self.player_panel_items()
                .into_iter()
                .enumerate()
                .find(|(i, _)| {
                    let r = self.player_drawer_row_rect(*i);
                    r.contains(x, y) && self.player_drawer_row_shown(r)
                })
                .and_then(|(_, (_, _, act))| act)
        } else {
            None
        };
        if inside && pick.is_none() {
            return;
        }
        if pick == Some(PanelAct::Open(PlayerPanel::Quality)) && self.versions_first() {
            // The add-on's episodes have versions, not servers: its list opens in place of this one.
            if let Some(p) = self.player.as_mut() {
                p.drawer_open = false;
                p.osd_until = now + 3_500;
            }
            self.open_versions_list();
            return;
        }
        if let Some(PanelAct::Open(panel)) = pick {
            // From the settings list: the next panel opens in place of it.
            if let Some(p) = self.player.as_mut() {
                p.panel = panel;
                p.drawer_scroll = 0.0;
                p.osd_until = now + 3_500;
            }
            return;
        }
        if let Some(p) = self.player.as_mut() {
            p.drawer_open = false;
            p.osd_until = now + 3_500;
        }
        match pick {
            Some(PanelAct::OpenEpisodes) => self.open_jump_list(),
            Some(PanelAct::Lock) => {
                let hint_ms = if self.player_one_hand_side().is_some() { 2_500 } else { 2_000 };
                if let Some(p) = self.player.as_mut() {
                    p.locked = true;
                    p.osd_visible = false;
                    p.unlock_hold_start = None;
                    p.lock_hint_until = now + hint_ms;
                }
            }
            Some(PanelAct::PrevEpisode) => self.player_prev_episode(db),
            Some(PanelAct::NextEpisode) => self.player_next_episode(db),
            Some(PanelAct::AutoplayNext) => {
                self.settings.player_autoplay_next = !self.settings.player_autoplay_next;
                let _ = db.save_settings(&self.settings);
                let msg = if self.settings.player_autoplay_next {
                    self.tr("Autoplay next: On").to_string()
                } else {
                    self.tr("Autoplay next: Off").to_string()
                };
                self.on_player_note(&msg);
            }
            Some(PanelAct::ToggleClip) => self.player_toggle_clip(now),
            Some(PanelAct::Open(_)) => {}
            Some(PanelAct::Pick(Choice::PlayerOneHand, i)) => {
                self.apply_choice(Choice::PlayerOneHand, i, db);
                if let Some(p) = self.player.as_mut() {
                    p.osd_visible = true;
                    p.osd_until = now + ui_player::OSD_MS;
                }
            }
            Some(PanelAct::Pick(c, i)) => self.player_look_pick(c, i, db),
            Some(PanelAct::NeedsAddon(a)) => self.needs_addon(a, db),
            Some(PanelAct::RtxHdr) => {
                self.toggle_rtx_hdr(db);
                self.player_look_changed();
            }
            Some(PanelAct::OpenSubtitles | PanelAct::OpenAudio) => self.open_subtitles_list(),
            Some(PanelAct::Speed(s)) => {
                if let Some(p) = self.player.as_mut() {
                    p.speed = s;
                    p.hud = Some((crate::player::Hud::Speed(s), now + 800));
                }
                self.cmds.push(AppCmd::SetPlayerSpeed { speed: s });
            }
            None => {}
        }
    }
}
