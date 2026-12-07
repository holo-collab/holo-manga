//! The player's full-screen button on a computer, and the light under the mouse over the
//! player's controls and its side panel, in both looks.

use super::player_tests::playing_state;
use super::*;
use crate::player::PlayerPanel;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32, at: u64) {
    st.on_touch(0, x, y, at, db);
    st.on_touch(2, x, y, at + 40, db);
}

fn player(look: Look, desktop: bool) -> (MangaDb, AppState) {
    let (db, mut st) = playing_state();
    st.desktop = desktop;
    st.settings.look = look;
    st.fit_frame();
    st.player.as_mut().unwrap().osd_visible = true;
    st.player.as_mut().unwrap().osd_until = u64::MAX / 2;
    st.cmds.clear();
    (db, st)
}

const LOOKS: [(&str, Look); 2] = [("Modern", Look::Modern), ("Classic", Look::Classic)];

fn mid(r: Rect) -> (f32, f32) {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

fn toggles(st: &AppState) -> usize {
    st.cmds.iter().filter(|c| matches!(c, AppCmd::ToggleFullscreen)).count()
}

#[test]
fn a_computer_has_a_full_screen_button_a_phone_does_not() {
    for (name, look) in LOOKS {
        let (_db, st) = player(look, true);
        let r = st.player_fullscreen_rect();
        assert!(r.w > 20.0 && r.h > 20.0, "{name}: no button");
        let (_db, st) = player(look, false);
        assert_eq!(st.player_fullscreen_rect().w, 0.0, "{name}: a phone has one");
        assert!(st.hover_spots().iter().all(|s| s.tip != "Full screen (F)"));
    }
}

#[test]
fn a_click_on_the_button_toggles_full_screen_and_nothing_else() {
    for (name, look) in LOOKS {
        let (db, mut st) = player(look, true);
        let (x, y) = mid(st.player_fullscreen_rect());
        tap(&mut st, &db, x, y, 1_000);
        assert_eq!(toggles(&st), 1, "{name}");
        assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PausePlayer | AppCmd::ResumePlayer)), "{name}: the click also paused the video");
        assert_eq!(st.screen, Screen::Player, "{name}");
        // Hidden controls: the same spot is the picture, so it does not toggle.
        let (db, mut st) = player(look, true);
        st.player.as_mut().unwrap().osd_visible = false;
        let (x, y) = mid(st.player_fullscreen_rect());
        tap(&mut st, &db, x, y, 1_000);
        assert_eq!(toggles(&st), 0, "{name}: hidden controls");
    }
}

#[test]
fn the_button_has_its_own_place_in_the_top_bar() {
    for (name, look) in LOOKS {
        let (_db, st) = player(look, true);
        let f = st.player_fullscreen_rect();
        let others = [st.player_back_rect(), st.player_settings_rect(), st.player_subs_rect(), st.player_quality_rect(), st.player_speed_rect(), st.player_look_rect()];
        for (i, o) in others.iter().enumerate().filter(|(_, o)| o.w > 0.0) {
            let apart = f.x + f.w <= o.x + 0.5 || o.x + o.w <= f.x + 0.5 || f.y + f.h <= o.y + 0.5 || o.y + o.h <= f.y + 0.5;
            assert!(apart, "{name}: the button {f:?} overlaps control {i} {o:?}");
        }
        assert!(f.x + f.w <= st.width + 0.5, "{name}: off the right edge");
        if look == Look::Modern {
            let bar = st.player_top_bar();
            assert!(f.x >= bar.x && f.x + f.w <= bar.x + bar.w + 0.5 && f.y >= bar.y && f.y + f.h <= bar.y + bar.h + 0.5, "{name}: outside the bar");
            // It is the last button, and the title room ends before the others.
            assert!(f.x > st.player_settings_rect().x, "{name}: last in the bar");
        }
    }
}

#[test]
fn the_button_has_a_light_and_a_tip_on_the_same_rectangle() {
    for (name, look) in LOOKS {
        let (_db, st) = player(look, true);
        let r = st.player_fullscreen_rect();
        assert!(st.hover_spots().iter().any(|s| s.rect == r && s.tip == "Full screen (F)"), "{name}");
    }
}

/// Everything a click in the player can change, as words.
fn fingerprint(st: &AppState) -> String {
    let Some(p) = st.player.as_ref() else { return format!("closed {:?}", st.screen) };
    format!(
        "{:?}|{}|{}|{:?}|{}|{}|{}|{:?}|{:?}|{}|{}|{}|{}",
        st.screen,
        st.cmds.len(),
        p.drawer_open,
        p.panel,
        p.locked,
        p.speed,
        p.playing,
        p.sub_track,
        p.current,
        p.episode_idx,
        st.settings.player_upscaler.len() + st.settings.player_smooth as usize,
        st.jump_open,
        // A sentence on the video is something a click did (the subtitle button of a video with none).
        p.note.is_some(),
    )
}

fn panel_scene(look: Look, panel: Option<PlayerPanel>) -> (MangaDb, AppState) {
    let (db, mut st) = player(look, true);
    st.rtx_hdr = true;
    if let Some(panel) = panel {
        let p = st.player.as_mut().unwrap();
        p.drawer_open = true;
        p.panel = panel;
        p.drawer_scroll = 0.0;
    }
    (db, st)
}

const PANELS: [Option<PlayerPanel>; 7] = [
    None,
    Some(PlayerPanel::Menu),
    Some(PlayerPanel::Look),
    Some(PlayerPanel::Upscaler),
    Some(PlayerPanel::Smooth),
    Some(PlayerPanel::Speed),
    Some(PlayerPanel::Quality),
];

#[test]
fn a_click_at_the_middle_of_every_player_spot_does_something() {
    let mut checked = 0;
    for (name, look) in LOOKS {
        for panel in PANELS {
            let (_db, st) = panel_scene(look, panel);
            for (i, spot) in st.hover_spots().into_iter().enumerate() {
                checked += 1;
                let (db, mut st) = panel_scene(look, panel);
                let before = fingerprint(&st);
                let (x, y) = mid(spot.rect);
                tap(&mut st, &db, x, y, 1_000);
                assert!(fingerprint(&st) != before, "{name}, {panel:?}: spot {i} {:?} {:?} does nothing when clicked", spot.rect, spot.tip);
            }
        }
    }
    assert!(checked > 40, "only {checked} spots were checked");
}

#[test]
fn the_open_panels_lines_each_have_a_light_inside_the_panel() {
    for (name, look) in LOOKS {
        for panel in [PlayerPanel::Menu, PlayerPanel::Look, PlayerPanel::Upscaler, PlayerPanel::Smooth, PlayerPanel::Speed] {
            let (_db, st) = panel_scene(look, Some(panel));
            let dr = st.player_drawer_rect();
            let spots = st.hover_spots();
            let lines = st.player_panel_items().iter().filter(|(_, _, a)| a.is_some()).count();
            assert_eq!(spots.len(), lines, "{name}, {panel:?}: one light per line that does something");
            for s in spots {
                assert!(s.rect.x >= dr.x - 0.5 && s.rect.x + s.rect.w <= dr.x + dr.w + 0.5 && s.rect.y >= dr.y - 0.5 && s.rect.y + s.rect.h <= dr.y + dr.h + 0.5, "{name}, {panel:?}: {:?} outside the panel {dr:?}", s.rect);
            }
        }
    }
}
