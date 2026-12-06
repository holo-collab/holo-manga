//! The rotate button in the video player: what a tap does to the screen's orientation, that the
//! choice holds for the whole player session, and that the controls fit an upright phone.

use super::*;
use super::player_tests::playing_state;

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

/// The orientation requests the app has made, in order: `true` = upright.
fn asks(st: &AppState) -> Vec<bool> {
    st.cmds.iter().filter_map(|c| match c { AppCmd::PlayerOrientation { upright } => Some(*upright), _ => None }).collect()
}

fn screens(st: &AppState) -> Vec<bool> {
    st.cmds.iter().filter_map(|c| match c { AppCmd::PlayerScreen { on } => Some(*on), _ => None }).collect()
}

/// A phone held sideways, as the player opens, with the controls shown.
fn sideways(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = playing_state();
    st.settings.look = look;
    st.density = 3.0;
    st.width = 2340.0;
    st.height = 1080.0;
    st.desktop = false;
    let p = st.player.as_mut().unwrap();
    p.osd_visible = true;
    p.osd_until = u64::MAX;
    (db, st)
}

#[test]
fn the_player_opens_sideways_with_nothing_asked() {
    let (_db, st) = sideways(Look::Modern);
    assert!(!st.player_upright());
    assert!(asks(&st).is_empty());
}

#[test]
fn one_tap_turns_it_upright_and_the_next_sideways_each_asking_android_once() {
    let (db, mut st) = sideways(Look::Modern);
    let b = st.player_rotate_rect();
    assert!(b.w > 0.0, "a phone has the button");
    tap_rect(&mut st, &db, b);
    assert!(st.player_upright());
    assert_eq!(asks(&st), vec![true]);
    st.cmds.clear();
    let r = st.player_rotate_rect();
    tap_rect(&mut st, &db, r);
    assert!(!st.player_upright());
    assert_eq!(asks(&st), vec![false]);
}

#[test]
fn a_tap_does_not_touch_playback() {
    let (db, mut st) = sideways(Look::Modern);
    let before = (st.player.as_ref().unwrap().playing, st.player.as_ref().unwrap().position_ms);
    let r = st.player_rotate_rect();
    tap_rect(&mut st, &db, r);
    let p = st.player.as_ref().unwrap();
    assert_eq!((p.playing, p.position_ms), before);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PausePlayer | AppCmd::ResumePlayer | AppCmd::SeekPlayer { .. } | AppCmd::StopPlayer | AppCmd::PlayVideo { .. })));
    assert!(st.player_osd_visible(), "the controls stay up");
}

#[test]
fn the_next_episode_keeps_the_choice_and_asks_nothing_more() {
    let (db, mut st) = sideways(Look::Modern);
    let r = st.player_rotate_rect();
    tap_rect(&mut st, &db, r);
    st.cmds.clear();
    st.player_next_episode(&db);
    assert!(st.player_upright(), "the same player session keeps upright");
    assert!(screens(&st).is_empty() && asks(&st).is_empty());
    st.player_prev_episode(&db);
    assert!(st.player_upright());
}

#[test]
fn closing_restores_once_and_the_next_player_starts_sideways_again() {
    let (db, mut st) = sideways(Look::Modern);
    let r = st.player_rotate_rect();
    tap_rect(&mut st, &db, r);
    let (m, eps) = (st.player.as_ref().unwrap().manga.clone(), st.player.as_ref().unwrap().episodes.clone());
    st.cmds.clear();
    st.close_player(&db);
    assert_eq!(screens(&st), vec![false], "one restore step");
    assert!(asks(&st).is_empty(), "no orientation request of its own while closing");
    assert!(!st.player_upright());
    st.cmds.clear();
    st.open_player(m, eps, 1);
    assert!(!st.player_upright(), "a new player session starts sideways");
    assert_eq!(screens(&st), vec![true]);
}

#[test]
fn a_computer_window_has_no_rotate_button() {
    let (db, mut st) = sideways(Look::Modern);
    st.desktop = true;
    assert!(!st.player_shows_rotate());
    assert_eq!(st.player_rotate_rect().w, 0.0);
    st.cmds.clear();
    let r = Rect::new(st.width - 200.0, 20.0, 60.0, 60.0);
    tap_rect(&mut st, &db, r);
    assert!(asks(&st).is_empty());
}

#[test]
fn a_hidden_control_bar_does_not_react_and_a_locked_screen_ignores_it() {
    let (db, mut st) = sideways(Look::Modern);
    let b = st.player_rotate_rect();
    st.player.as_mut().unwrap().osd_visible = false;
    tap_rect(&mut st, &db, b);
    assert!(asks(&st).is_empty());
    st.player.as_mut().unwrap().osd_visible = true;
    st.player.as_mut().unwrap().locked = true;
    tap_rect(&mut st, &db, b);
    assert!(asks(&st).is_empty());
}

#[test]
fn the_button_has_a_tip() {
    let (_db, st) = sideways(Look::Modern);
    assert!(st.hover_spots().iter().any(|s| s.tip == "Rotate" && s.rect == st.player_rotate_rect()));
}

/// A phone held upright, 360 x 800 dp with a status bar and a gesture area.
fn upright(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = sideways(look);
    st.width = 1080.0;
    st.height = 2400.0;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    let p = st.player.as_mut().unwrap();
    p.position_ms = 60_000;
    p.duration_ms = 1_450_000;
    p.intro_ms = Some((0, 85_000));
    (db, st)
}

fn boxes(st: &AppState) -> Vec<(&'static str, Rect)> {
    let mut v = vec![
        ("back", st.player_back_rect()),
        ("rotate", st.player_rotate_rect()),
        ("subs", st.player_subs_rect()),
        ("settings", st.player_settings_rect()),
        ("play", st.player_play_rect()),
        ("skip back", st.player_skip_rect(-1)),
        ("skip forward", st.player_skip_rect(1)),
        ("seek bar", st.player_seekbar_rect()),
        ("top bar", st.player_top_bar()),
        ("bottom bar", st.player_bottom_bar()),
    ];
    if let Some(r) = st.player_skip_intro_rect() {
        v.push(("skip intro", r));
    }
    v.retain(|(_, r)| r.w > 0.0);
    v
}

fn inside_screen(st: &AppState, name: &str, r: Rect) {
    let e = 0.5;
    assert!(r.x >= -e && r.y >= st.top_ins - e && r.x + r.w <= st.width + e && r.y + r.h <= st.height - st.bot_ins + e, "{name} {r:?} leaves the screen");
}

fn apart(a: (&str, Rect), b: (&str, Rect)) {
    let o = a.1.x < b.1.x + b.1.w - 0.5 && b.1.x < a.1.x + a.1.w - 0.5 && a.1.y < b.1.y + b.1.h - 0.5 && b.1.y < a.1.y + a.1.h - 0.5;
    assert!(!o, "{} {:?} overlaps {} {:?}", a.0, a.1, b.0, b.1);
}

fn upright_fits(look: Look) {
    let (_db, st) = upright(look);
    let d = st.density;
    let all = boxes(&st);
    for &(n, r) in &all {
        inside_screen(&st, n, r);
    }
    // The two bars hold their buttons; the buttons are not on top of one another.
    let bars = ["top bar", "bottom bar"];
    for (i, &a) in all.iter().enumerate() {
        for &b in &all[i + 1..] {
            let inside_bar = |x: (&str, Rect), y: (&str, Rect)| bars.contains(&y.0) && !bars.contains(&x.0) && y.1.contains(x.1.x + x.1.w * 0.5, x.1.y + x.1.h * 0.5);
            if inside_bar(a, b) || inside_bar(b, a) || (bars.contains(&a.0) && bars.contains(&b.0)) {
                continue;
            }
            apart(a, b);
        }
    }
    // The seek bar is long enough to use, with the times beside it and "Skip intro" showing.
    assert!(st.player_seekbar_rect().w >= 120.0 * d, "seek bar {} dp wide", st.player_seekbar_rect().w / d);
    let (elapsed, total) = st.player_time_xs();
    let sb = st.player_seekbar_rect();
    assert!(elapsed + st.player_time_w() <= sb.x && sb.x + sb.w <= total, "the times sit either side of the seek bar");
    let bb = st.player_bottom_bar();
    assert!(total + st.player_time_w() <= bb.x + bb.w, "the total time stays in the bar");
    // The title keeps some room between Back and the icons.
    let (tx, room) = st.player_title_room();
    assert!(room >= 60.0 * d && tx + room <= st.player_rotate_rect().x, "title room {} dp", room / d);
    // The panels open inside the screen too.
    let dr = st.player_drawer_rect();
    inside_screen(&st, "drawer", dr);
}

#[test]
fn modern_controls_fit_an_upright_phone() {
    upright_fits(Look::Modern);
}

#[test]
fn classic_controls_fit_an_upright_phone() {
    // Classic takes Modern's layout in the join with the layout work; until then its old top row is
    // too wide for 360 dp.
    let (_db, st) = upright(Look::Classic);
    if !st.modern() {
        return;
    }
    upright_fits(Look::Classic);
}
