//! The player's side panel beyond quality: a subtitle list with "Off" first, a speed list
//! (0.5x to 2x) and the episode list, each opened by its own button in the top bar.

use super::*;
use crate::player::PlayerPanel;

/// What a line of the panel does when picked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PanelAct {
    Subs(Option<usize>),
    Speed(f32),
    Episode(usize),
    /// Modern settings list: go to the quality, speed or episode panel.
    Open(PlayerPanel),
    /// Modern settings list: lock the screen against stray touches.
    Lock,
    PrevEpisode,
    NextEpisode,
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
                out.push(("Player".to_string(), false, None));
                out.push(("Quality".to_string(), false, Some(PanelAct::Open(PlayerPanel::Quality))));
                out.push(("Speed".to_string(), false, Some(PanelAct::Open(PlayerPanel::Speed))));
                if p.episodes.len() > 1 {
                    out.push(("Episodes".to_string(), false, Some(PanelAct::Open(PlayerPanel::Episodes))));
                }
                if p.has_prev_episode() {
                    out.push(("Previous episode".to_string(), false, Some(PanelAct::PrevEpisode)));
                }
                if p.has_next_episode() {
                    out.push(("Next episode".to_string(), false, Some(PanelAct::NextEpisode)));
                }
                if self.player_shows_lock() {
                    out.push(("Lock the screen".to_string(), false, Some(PanelAct::Lock)));
                }
            }
            PlayerPanel::Subtitles => {
                out.push(("Subtitles".to_string(), false, None));
                out.push(("Off".to_string(), p.sub_track.is_none(), Some(PanelAct::Subs(None))));
                if let Some(v) = p.current_video() {
                    for (i, t) in v.subtitles.iter().enumerate() {
                        let name = if t.lang.is_empty() { format!("Track {}", i + 1) } else { t.lang.clone() };
                        out.push((name, p.sub_track == Some(i), Some(PanelAct::Subs(Some(i)))));
                    }
                }
            }
            PlayerPanel::Speed => {
                out.push(("Speed".to_string(), false, None));
                for s in SPEEDS {
                    let label = if s == 1.0 { "Normal".to_string() } else { speed_label(s) };
                    out.push((label, (p.speed - s).abs() < 0.01, Some(PanelAct::Speed(s))));
                }
            }
            PlayerPanel::Episodes => {
                out.push(("Episodes".to_string(), false, None));
                for (i, e) in p.episodes.iter().enumerate() {
                    out.push((e.name.clone(), i == p.episode_idx, Some(PanelAct::Episode(i))));
                }
            }
        }
        out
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
        if let Some(PanelAct::Open(panel)) = pick {
            // From the settings list: the next panel opens in place of it.
            let row_h = self.player_drawer_row_h();
            if let Some(p) = self.player.as_mut() {
                p.panel = panel;
                p.drawer_scroll = if panel == PlayerPanel::Episodes {
                    ((p.episode_idx as f32 + 1.0) * row_h - self.height * 0.5).max(0.0)
                } else {
                    0.0
                };
                p.osd_until = now + 3_500;
            }
            return;
        }
        if let Some(p) = self.player.as_mut() {
            p.drawer_open = false;
            p.osd_until = now + 3_500;
        }
        match pick {
            Some(PanelAct::Lock) => {
                if let Some(p) = self.player.as_mut() {
                    p.locked = true;
                    p.osd_visible = false;
                    p.lock_hint_until = now + 2_000;
                }
            }
            Some(PanelAct::PrevEpisode) => self.player_prev_episode(db),
            Some(PanelAct::NextEpisode) => self.player_next_episode(db),
            Some(PanelAct::Open(_)) => {}
            Some(PanelAct::Subs(t)) => self.player_set_subs(t, now),
            Some(PanelAct::Speed(s)) => {
                if let Some(p) = self.player.as_mut() {
                    p.speed = s;
                    p.hud = Some((crate::player::Hud::Speed(s), now + 800));
                }
                self.cmds.push(AppCmd::SetPlayerSpeed { speed: s });
            }
            Some(PanelAct::Episode(i)) => {
                if self.player.as_ref().is_some_and(|p| p.episode_idx != i) {
                    self.player_progress(db, true);
                    let Some(p) = self.player.as_ref() else { return };
                    let (m, eps) = (p.manga.clone(), p.episodes.clone());
                    self.open_player(m, eps, i);
                }
            }
            None => {}
        }
    }
}
