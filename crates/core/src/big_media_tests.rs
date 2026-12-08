//! Big-screen reader and player: what each controller button does, how the bars carry the
//! highlight, and that every panel over them keeps it inside.

use super::big_nav;
use super::big_samples::big_setup;
use super::modal_samples::{modal_sample, versions_player};
use super::*;

const NOW: u64 = 5_000;
const SIZES: [(f32, f32); 2] = [(1280.0, 800.0), (1920.0, 1080.0)];

fn on(mut s: (MangaDb, AppState)) -> (MangaDb, AppState) {
    s.1.settings.big_screen = true;
    s.1.big.on = true;
    s.1.cmds.clear();
    s
}

/// The reader as the samples build it (page 3 of 22, left to right), bars hidden.
fn reader(w: f32, h: f32) -> (MangaDb, AppState) {
    let (db, mut st) = modal_sample(ModalKind::ReaderSheet, big_setup(w, h));
    st.close_modals_for_sample();
    st.reader.as_mut().unwrap().hud_visible = false;
    on((db, st))
}

/// The player as the samples build it, bars hidden, playing.
fn player(w: f32, h: f32) -> (MangaDb, AppState) {
    let (db, mut st) = modal_sample(ModalKind::PlayerPanel, big_setup(w, h));
    st.close_modals_for_sample();
    let p = st.player.as_mut().unwrap();
    p.drawer_open = false;
    p.osd_visible = false;
    p.osd_until = 0;
    on((db, st))
}

fn press(st: &mut AppState, db: &MangaDb, b: PadButton) -> bool {
    st.big_press(b, NOW, db)
}
fn dir(d: Dir) -> PadButton {
    PadButton::Pad(d)
}
fn page(st: &AppState) -> usize {
    st.reader.as_ref().unwrap().current_page
}
fn seeks(st: &AppState) -> Vec<i64> {
    st.cmds.iter().filter_map(|c| if let AppCmd::SeekPlayer { ms } = c { Some(*ms) } else { None }).collect()
}
fn lit(st: &mut AppState) -> Option<Target> {
    st.big_focus_target()
}
/// The highlight is on exactly one of the targets.
fn one_highlight(st: &mut AppState) -> Target {
    let t = lit(st).expect("a highlight");
    let all = st.big_targets();
    assert_eq!(all.iter().filter(|x| x.id == t.id).count(), 1, "the highlight is on exactly one target");
    let mut ids: Vec<u64> = all.iter().map(|x| x.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "two targets share an id");
    t
}

#[test]
fn left_and_right_turn_pages_the_reading_way() {
    // Left to right: Right is forward.
    let (db, mut st) = reader(1280.0, 800.0);
    assert!(press(&mut st, &db, dir(Dir::Right)));
    let fwd = page(&st);
    assert!(fwd > 2, "Right turned forward: {fwd}");
    assert!(press(&mut st, &db, dir(Dir::Left)));
    assert!(press(&mut st, &db, dir(Dir::Left)));
    assert!(page(&st) < 2, "Left turned back past the start page: {}", page(&st));
    // Right to left: Left is forward.
    let (db, mut st) = reader(1280.0, 800.0);
    st.reader.as_mut().unwrap().mode = ReaderMode::Rtl;
    press(&mut st, &db, dir(Dir::Left));
    assert!(page(&st) > 2, "Left is forward in a right-to-left book: {}", page(&st));
    press(&mut st, &db, dir(Dir::Right));
    press(&mut st, &db, dir(Dir::Right));
    assert!(page(&st) < 2, "Right is back: {}", page(&st));
}

#[test]
fn up_and_down_scroll_the_long_strip() {
    let (db, mut st) = reader(1280.0, 800.0);
    {
        let r = st.reader.as_mut().unwrap();
        r.mode = ReaderMode::Webtoon;
        r.strip_max_scroll = 20_000.0;
    }
    press(&mut st, &db, dir(Dir::Down));
    let a = st.reader.as_ref().unwrap().strip_scroll;
    assert!(a > 0.0, "Down scrolls the strip: {a}");
    press(&mut st, &db, dir(Dir::Up));
    assert!(st.reader.as_ref().unwrap().strip_scroll < a);
    // In a paged book Up and Down do nothing.
    let (db, mut st) = reader(1280.0, 800.0);
    press(&mut st, &db, dir(Dir::Down));
    press(&mut st, &db, dir(Dir::Up));
    assert_eq!(page(&st), 2);
    assert!(lit(&mut st).is_none(), "no bars, no highlight");
}

#[test]
fn triggers_zoom_and_the_right_stick_pans_a_zoomed_page() {
    let (db, mut st) = reader(1280.0, 800.0);
    press(&mut st, &db, PadButton::RT);
    let z = st.reader.as_ref().unwrap().zoom;
    assert!((z - 1.25).abs() < 1e-4, "one step in: {z}");
    press(&mut st, &db, PadButton::RT);
    press(&mut st, &db, PadButton::RT);
    for _ in 0..10 {
        press(&mut st, &db, PadButton::RT);
    }
    assert!((st.reader.as_ref().unwrap().zoom - 4.0).abs() < 1e-4, "stops at 4");
    for _ in 0..12 {
        press(&mut st, &db, PadButton::LT);
    }
    assert!((st.reader.as_ref().unwrap().zoom - 1.0).abs() < 1e-4, "stops at 1");
    // The right stick moves a zoomed page, and does nothing to a page that is not zoomed.
    st.big_input(PadEvent::Stick { pad: 0, right: true, x: 1.0, y: 0.0 }, NOW, &db);
    st.big_step(0.1);
    assert_eq!(st.reader.as_ref().unwrap().pan_x, 0.0);
    assert!(!st.big_moving(), "a page that is not zoomed has nothing to move");
    press(&mut st, &db, PadButton::RT);
    press(&mut st, &db, PadButton::RT);
    st.big_step(0.1);
    assert!(st.reader.as_ref().unwrap().pan_x != 0.0, "the zoomed page moved");
    assert!(st.big_moving());
}

#[test]
fn panning_rests_when_the_stick_is_let_go() {
    let (db, mut st) = reader(1280.0, 800.0);
    press(&mut st, &db, PadButton::RT);
    press(&mut st, &db, PadButton::RT);
    st.big_input(PadEvent::Stick { pad: 0, right: true, x: 0.0, y: 1.0 }, NOW, &db);
    st.big_step(0.05);
    assert!(st.big_moving());
    let y = st.reader.as_ref().unwrap().pan_y;
    assert!(y != 0.0);
    st.big_input(PadEvent::Stick { pad: 0, right: true, x: 0.0, y: 0.0 }, NOW + 50, &db);
    assert_eq!(st.big.pan, (0.0, 0.0));
    st.big_step(0.05);
    assert!(!st.big_moving());
    assert_eq!(st.reader.as_ref().unwrap().pan_y, y, "no more movement");
}

#[test]
fn shoulders_change_chapter() {
    let (db, mut st) = reader(1280.0, 800.0);
    let at = st.reader.as_ref().unwrap().chapter_idx;
    press(&mut st, &db, PadButton::RB);
    assert_eq!(st.reader.as_ref().unwrap().chapter_idx, at - 1, "RB is the next chapter (the list runs newest first)");
    press(&mut st, &db, PadButton::LB);
    press(&mut st, &db, PadButton::LB);
    assert_eq!(st.reader.as_ref().unwrap().chapter_idx, at + 1, "LB is the previous chapter");
    // And in the player.
    let (db, mut st) = player(1280.0, 800.0);
    let at = st.player.as_ref().unwrap().episode_idx;
    press(&mut st, &db, PadButton::RB);
    assert_eq!(st.player.as_ref().unwrap().episode_idx, at - 1, "RB is the next episode");
    press(&mut st, &db, PadButton::LB);
    press(&mut st, &db, PadButton::LB);
    assert_eq!(st.player.as_ref().unwrap().episode_idx, at + 1, "LB is the previous episode");
}

#[test]
fn a_shows_the_bars_with_the_highlight_and_b_hides_them() {
    for (w, h) in SIZES {
        let (db, mut st) = reader(w, h);
        assert!(st.big_targets().is_empty(), "bars hidden: nothing to highlight");
        assert!(lit(&mut st).is_none());
        assert!(press(&mut st, &db, PadButton::A));
        assert!(st.reader.as_ref().unwrap().hud_visible);
        assert!(st.big.media.bars_focus);
        let t = one_highlight(&mut st);
        assert_eq!(st.big_focus_rect(), Some(t.rect));
        assert_eq!(st.big_targets()[0].id, t.id, "the first button is lit");
        let back = st.reader_back_button();
        assert!(t.rect != back, "not Back: a second A must not leave");
        // The highlight moves among the bar's buttons and the page does not turn.
        let p = page(&st);
        press(&mut st, &db, dir(Dir::Right));
        press(&mut st, &db, dir(Dir::Left));
        assert_eq!(page(&st), p);
        // B hides the bars and the highlight; a second B leaves the reader.
        assert!(press(&mut st, &db, PadButton::B));
        assert!(!st.reader.as_ref().unwrap().hud_visible);
        assert!(!st.big.media.bars_focus);
        assert!(lit(&mut st).is_none() && st.big_focus_rect().is_none());
        assert!(press(&mut st, &db, PadButton::B));
        assert_ne!(st.screen, Screen::Reader);
    }
}

#[test]
fn a_on_a_bar_button_presses_it() {
    let (db, mut st) = reader(1280.0, 800.0);
    press(&mut st, &db, PadButton::A);
    // Walk to the settings button and press it: the settings list opens over the reader.
    let want = st.reader_settings_button();
    for _ in 0..10 {
        if lit(&mut st).is_some_and(|t| t.rect.x == want.x && t.rect.y == want.y) {
            break;
        }
        press(&mut st, &db, dir(Dir::Right));
        press(&mut st, &db, dir(Dir::Up));
    }
    assert!(lit(&mut st).is_some_and(|t| t.rect.x == want.x && t.rect.y == want.y), "reached the settings button");
    press(&mut st, &db, PadButton::A);
    assert!(st.reader_sheet_open);
    one_highlight(&mut st);
    // B closes the list and the highlight is back on the button.
    press(&mut st, &db, PadButton::B);
    assert!(!st.reader_sheet_open);
    assert_eq!(st.screen, Screen::Reader);
    assert!(lit(&mut st).is_some_and(|t| t.rect.x == want.x && t.rect.y == want.y));
}

#[test]
fn y_opens_the_readers_settings_and_b_closes_them() {
    let (db, mut st) = reader(1280.0, 800.0);
    assert!(press(&mut st, &db, PadButton::Y));
    assert!(st.reader_sheet_open);
    one_highlight(&mut st);
    assert!(press(&mut st, &db, PadButton::B));
    assert!(!st.reader_sheet_open);
    assert_eq!(st.screen, Screen::Reader, "B closed the list, it did not leave");
}

#[test]
fn player_a_pauses_and_left_right_jump_ten_seconds() {
    let (db, mut st) = player(1280.0, 800.0);
    press(&mut st, &db, PadButton::A);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PausePlayer)));
    press(&mut st, &db, PadButton::A);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ResumePlayer)));
    assert!(!st.big.media.bars_focus, "A with the bars hidden never lights them");
    st.cmds.clear();
    press(&mut st, &db, dir(Dir::Right));
    press(&mut st, &db, dir(Dir::Left));
    press(&mut st, &db, dir(Dir::Left));
    assert_eq!(seeks(&st), vec![734_000, 724_000, 714_000]);
    assert!(st.player.as_ref().unwrap().hud.is_some(), "today's seek message shows");
    // Never past either end.
    st.player.as_mut().unwrap().position_ms = 4_000;
    press(&mut st, &db, dir(Dir::Left));
    assert_eq!(*seeks(&st).last().unwrap(), 0);
}

#[test]
fn a_held_left_or_right_keeps_jumping_by_the_repeat_rule() {
    let (db, mut st) = player(1280.0, 800.0);
    st.big_input(PadEvent::Down(dir(Dir::Right)), 0, &db);
    assert_eq!(seeks(&st).len(), 1);
    st.big_input_tick(329, &db);
    assert_eq!(seeks(&st).len(), 1, "nothing before a third of a second");
    st.big_input_tick(330, &db);
    st.big_input_tick(430, &db);
    assert_eq!(seeks(&st), vec![734_000, 744_000, 754_000]);
    st.big_input(PadEvent::Up(dir(Dir::Right)), 500, &db);
    st.big_input_tick(900, &db);
    assert_eq!(seeks(&st).len(), 3, "let go: no more jumps");
}

#[test]
fn player_up_shows_the_bars_on_the_play_button() {
    for (w, h) in SIZES {
        for d in [Dir::Up, Dir::Down] {
            let (db, mut st) = player(w, h);
            assert!(st.big_targets().is_empty() && lit(&mut st).is_none());
            assert!(press(&mut st, &db, dir(d)));
            assert!(st.player.as_ref().unwrap().osd_visible && st.big.media.bars_focus);
            let t = one_highlight(&mut st);
            let play = st.player_play_rect();
            assert_eq!((t.rect.x, t.rect.y), (play.x, play.y), "{w}x{h}: the play button is lit");
            // A presses it: play and pause, and the bars stay.
            st.cmds.clear();
            press(&mut st, &db, PadButton::A);
            assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PausePlayer)));
            assert!(st.player.as_ref().unwrap().osd_visible);
            // B hides the bars and the highlight; a second B closes the player.
            assert!(press(&mut st, &db, PadButton::B));
            assert!(!st.player.as_ref().unwrap().osd_visible && lit(&mut st).is_none());
            assert!(press(&mut st, &db, PadButton::B));
            assert_ne!(st.screen, Screen::Player);
        }
    }
}

#[test]
fn on_the_seek_bar_left_and_right_seek() {
    let (db, mut st) = player(1280.0, 800.0);
    press(&mut st, &db, dir(Dir::Up));
    let bar = st.player_seekbar_rect();
    let mut found = false;
    for _ in 0..12 {
        if lit(&mut st).is_some_and(|t| t.rect.x == bar.x && t.rect.y == bar.y) {
            found = true;
            break;
        }
        press(&mut st, &db, dir(Dir::Down));
    }
    assert!(found, "the time bar is reachable");
    st.cmds.clear();
    press(&mut st, &db, dir(Dir::Right));
    assert_eq!(seeks(&st), vec![734_000], "on the time bar Right seeks");
    assert!(lit(&mut st).is_some_and(|t| t.rect.x == bar.x), "and the highlight stays");
}

#[test]
fn bars_that_go_by_themselves_take_the_highlight_with_them() {
    let (db, mut st) = player(1280.0, 800.0);
    press(&mut st, &db, dir(Dir::Up));
    // A few seconds without input hide the bars and the highlight.
    for _ in 0..40 {
        st.big_step(0.1);
        if st.big.media.bars_focus {
            assert!(st.big_moving(), "frames keep coming while the bars count down");
        }
    }
    assert!(!st.player.as_ref().unwrap().osd_visible);
    assert!(!st.big.media.bars_focus);
    assert!(lit(&mut st).is_none());
    // Input keeps them: a press every second never lets them go.
    press(&mut st, &db, dir(Dir::Up));
    for _ in 0..8 {
        for _ in 0..10 {
            st.big_step(0.1);
        }
        press(&mut st, &db, dir(Dir::Right));
    }
    assert!(st.player.as_ref().unwrap().osd_visible && st.big.media.bars_focus);
    // The bars' own timer hiding them clears the mark too.
    st.player.as_mut().unwrap().osd_visible = false;
    st.big_step(0.016);
    assert!(!st.big.media.bars_focus && lit(&mut st).is_none());
    // The reader's mouse timer does the same.
    let (db, mut st) = reader(1280.0, 800.0);
    press(&mut st, &db, PadButton::A);
    st.reader.as_mut().unwrap().hud_visible = false;
    st.big_step(0.016);
    assert!(!st.big.media.bars_focus && lit(&mut st).is_none());
}

#[test]
fn player_x_opens_subtitles_and_y_the_settings() {
    let (db, mut st) = modal_sample(ModalKind::Subtitles, big_setup(1280.0, 800.0));
    st.close_modals_for_sample();
    let p = st.player.as_mut().unwrap();
    p.osd_visible = false;
    let (db, mut st) = on((db, st));
    assert!(press(&mut st, &db, PadButton::X));
    assert!(st.jump_open && st.subtitles_open(), "subtitles and sound are open");
    one_highlight(&mut st);
    assert!(press(&mut st, &db, PadButton::B));
    assert!(!st.jump_open);
    assert_eq!(st.screen, Screen::Player);
    assert!(press(&mut st, &db, PadButton::Y));
    let p = st.player.as_ref().unwrap();
    assert!(p.drawer_open && p.panel == crate::player::PlayerPanel::Menu);
    one_highlight(&mut st);
    assert!(press(&mut st, &db, PadButton::B));
    assert!(!st.player.as_ref().unwrap().drawer_open);
    assert_eq!(st.screen, Screen::Player);
}

/// Every panel that can open over the reader or the player, with the bars shown behind it.
fn panels() -> Vec<(&'static str, Box<dyn Fn(f32, f32) -> (MangaDb, AppState)>)> {
    let p = |f: fn(&mut AppState)| -> Box<dyn Fn(f32, f32) -> (MangaDb, AppState)> {
        Box::new(move |w, h| {
            let (db, mut st) = player(w, h);
            st.player.as_mut().unwrap().osd_visible = true;
            f(&mut st);
            (db, st)
        })
    };
    let r = |f: fn(&mut AppState)| -> Box<dyn Fn(f32, f32) -> (MangaDb, AppState)> {
        Box::new(move |w, h| {
            let (db, mut st) = reader(w, h);
            st.reader.as_mut().unwrap().hud_visible = true;
            f(&mut st);
            (db, st)
        })
    };
    vec![
        ("reader settings", r(|s| s.open_reader_settings())),
        ("reader chapter list", r(|s| s.open_jump_list())),
        ("player settings", p(|s| {
            let p = s.player.as_mut().unwrap();
            p.drawer_open = true;
            p.panel = crate::player::PlayerPanel::Menu;
        })),
        ("player speed", p(|s| {
            let p = s.player.as_mut().unwrap();
            p.drawer_open = true;
            p.panel = crate::player::PlayerPanel::Speed;
        })),
        ("player episode list", p(|s| s.open_jump_list())),
        ("player subtitles", Box::new(|w, h| {
            let (db, mut st) = modal_sample(ModalKind::Subtitles, big_setup(w, h));
            st.player.as_mut().unwrap().osd_visible = true;
            on((db, st))
        })),
        ("player versions", Box::new(|w, h| {
            let (db, mut st) = versions_player(big_setup(w, h));
            st.open_versions_list();
            st.player.as_mut().unwrap().osd_visible = true;
            on((db, st))
        })),
    ]
}

/// B changed something: the open panel, the bars or the screen.
fn marks(st: &AppState) -> (Screen, bool, bool, bool, bool, bool, bool) {
    (
        st.screen.clone(),
        st.modal_open(),
        st.reader_sheet_open,
        st.jump_open,
        st.player.as_ref().is_some_and(|p| p.drawer_open),
        st.reader.as_ref().is_some_and(|r| r.hud_visible),
        st.player.as_ref().is_some_and(|p| p.osd_visible),
    )
}

#[test]
fn a_panel_over_the_player_keeps_the_highlight_inside() {
    for (w, h) in SIZES {
        for (name, make) in panels() {
            let (db, mut st) = make(w, h);
            assert!(st.modal_open(), "{name}: open");
            assert!(!st.big_targets().is_empty(), "{name}: nothing to highlight");
            let (_, shape) = st.modal_shape().unwrap();
            let t = one_highlight(&mut st);
            let inside = |r: Rect| shape.contains(r.x + r.w / 2.0, r.y + r.h / 2.0);
            assert!(st.big_targets().iter().all(|x| inside(x.rect)), "{name} {w}x{h}: a target outside the panel");
            // Walking in every direction keeps it inside and on one thing.
            for d in [Dir::Down, Dir::Down, Dir::Up, Dir::Right, Dir::Left, Dir::Down, Dir::Down, Dir::Down] {
                press(&mut st, &db, dir(d));
                let t = one_highlight(&mut st);
                assert!(inside(t.rect), "{name} {w}x{h}: the highlight left the panel");
            }
            let _ = t;
            // LT, RT and the shoulders do not leave it either.
            for b in [PadButton::LT, PadButton::RT, PadButton::LB, PadButton::RB] {
                press(&mut st, &db, b);
            }
            assert!(st.modal_open(), "{name}: still open");
            // B always leads somewhere: first the panel, then the bars, then the screen.
            let before = marks(&st);
            assert!(press(&mut st, &db, PadButton::B), "{name}: B was refused");
            assert_ne!(before, marks(&st), "{name}: B led nowhere");
            assert!(!st.modal_open(), "{name}: B closed it");
        }
    }
}

#[test]
fn walking_the_bars_reaches_every_button_with_one_highlight_and_b_leads_somewhere() {
    for (w, h) in SIZES {
        let (db, mut st) = reader(w, h);
        press(&mut st, &db, PadButton::A);
        let (db2, mut st2) = player(w, h);
        press(&mut st2, &db2, dir(Dir::Up));
        for (name, st, db) in [("reader", &mut st, &db), ("player", &mut st2, &db2)] {
            let first = one_highlight(st);
            let targets = st.big_targets();
            assert!(targets.len() >= 3, "{name}: {} buttons", targets.len());
            let rects: Vec<Rect> = targets.iter().map(|t| t.rect).collect();
            let start = targets.iter().position(|t| t.id == first.id).unwrap();
            assert!(big_nav::reachable(start, &rects).iter().all(|r| *r), "{name} {w}x{h}: a button cannot be reached");
            // Every direction from every button either moves or is a deliberate edge.
            for i in 0..targets.len() {
                for d in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
                    // Put the highlight on button i by walking (focus set directly, as a tap would).
                    st.big.focus = Some(targets[i].id);
                    st.big.focus_rect = targets[i].rect;
                    let moved = st.big_move(d);
                    let beyond = rects.iter().enumerate().any(|(j, r)| j != i && big_nav::qualifies(targets[i].rect, d, *r));
                    if !moved && !(name == "player" && matches!(d, Dir::Left | Dir::Right)) {
                        assert!(!beyond, "{name} {w}x{h}: {d:?} from button {i} went nowhere but something lies beyond");
                    }
                    one_highlight(st);
                }
            }
            // B always leads somewhere.
            let before = marks(st);
            assert!(press(st, db, PadButton::B));
            assert_ne!(before, marks(st), "{name}: B led nowhere");
        }
    }
}

#[test]
fn with_the_mode_off_the_readers_and_players_keys_are_as_today() {
    let (db, mut st) = reader(1280.0, 800.0);
    st.big.on = false;
    st.settings.big_screen = false;
    for b in [PadButton::A, PadButton::B, PadButton::Y, PadButton::LB, PadButton::RB, PadButton::LT, PadButton::RT, dir(Dir::Right), dir(Dir::Down)] {
        assert!(!press(&mut st, &db, b), "{b:?} is not taken");
    }
    assert_eq!(page(&st), 2);
    assert!(!st.reader.as_ref().unwrap().hud_visible && !st.reader_sheet_open);
    assert!(st.big_targets().is_empty() && !st.big.media.bars_focus);
    // The panning stick does nothing, and the step does not run.
    st.big.pan = (1.0, 1.0);
    st.reader.as_mut().unwrap().zoom = 2.0;
    st.big_step(0.1);
    assert_eq!(st.reader.as_ref().unwrap().pan_x, 0.0);
    assert!(!st.big_moving());
    // The keyboard's own keys still turn pages the way they did.
    assert!(st.reader_key(ReaderKey::Right, 0, &db));
    assert!(page(&st) > 2);
    let (db, mut st) = player(1280.0, 800.0);
    st.big.on = false;
    for b in [PadButton::A, PadButton::B, PadButton::X, PadButton::Y, PadButton::LB, dir(Dir::Left), dir(Dir::Up)] {
        assert!(!press(&mut st, &db, b), "{b:?} is not taken");
    }
    assert!(st.cmds.is_empty() && !st.player.as_ref().unwrap().osd_visible && !st.player.as_ref().unwrap().drawer_open);
    assert!(st.player_key(ReaderKey::Left, NOW));
    assert_eq!(seeks(&st), vec![724_000 - st.settings.player_skip_s.max(1) as i64 * 1000]);
}

#[test]
fn a_panel_closing_puts_the_highlight_back_on_the_bar_button() {
    let (db, mut st) = player(1280.0, 800.0);
    press(&mut st, &db, dir(Dir::Up));
    let t = one_highlight(&mut st);
    press(&mut st, &db, PadButton::Y);
    assert!(st.player.as_ref().unwrap().drawer_open);
    press(&mut st, &db, PadButton::B);
    assert!(st.big.media.bars_focus);
    assert_eq!(one_highlight(&mut st).id, t.id, "back on the button that was lit");
}

#[test]
fn versions_over_the_player_keep_the_highlight_inside_too() {
    let (db, mut st) = versions_player(big_setup(1280.0, 800.0));
    st.open_versions_list();
    st.player.as_mut().unwrap().osd_visible = true;
    let (db, mut st) = on((db, st));
    assert!(st.modal_open() && st.versions_open());
    let (_, shape) = st.modal_shape().unwrap();
    for d in [Dir::Down, Dir::Down, Dir::Down, Dir::Up] {
        press(&mut st, &db, dir(d));
        let t = one_highlight(&mut st);
        assert!(shape.contains(t.rect.x + t.rect.w / 2.0, t.rect.y + t.rect.h / 2.0));
    }
    assert!(press(&mut st, &db, PadButton::B));
    assert!(!st.modal_open());
}

#[test]
fn a_paused_players_bars_stay_up_and_a_playing_players_go() {
    let (db, mut st) = player(1280.0, 800.0);
    st.player.as_mut().unwrap().playing = false;
    press(&mut st, &db, dir(Dir::Up));
    for _ in 0..100 {
        st.big_step(0.1);
    }
    assert!(st.player.as_ref().unwrap().osd_visible && st.big.media.bars_focus, "paused: ten seconds on, the bars are still up");
    assert!(lit(&mut st).is_some());
    // Playing again: the same wait takes them away.
    st.player.as_mut().unwrap().playing = true;
    for _ in 0..40 {
        st.big_step(0.1);
    }
    assert!(!st.player.as_ref().unwrap().osd_visible && !st.big.media.bars_focus);
}

#[test]
fn the_first_run_reader_hint_says_what_to_press_and_a_puts_it_away() {
    let (db, mut st) = reader(1280.0, 800.0);
    st.reader.as_mut().unwrap().hint = true;
    st.settings.reader_hint_seen = false;
    assert_eq!(st.reader_start_phrase(), "Click anywhere to start", "the pointer was the last input");
    st.big.last_input = BigInput::Pad;
    assert_eq!(st.reader_start_phrase(), "Press A to start");
    st.big.last_input = BigInput::Key;
    assert_eq!(st.reader_start_phrase(), "Press Enter to start");
    // A closes the hint and shows the bars.
    st.big.last_input = BigInput::Pad;
    assert!(press(&mut st, &db, PadButton::A));
    assert!(!st.reader.as_ref().unwrap().hint, "the hint is gone");
    assert!(st.settings.reader_hint_seen);
    assert!(st.reader.as_ref().unwrap().hud_visible, "and the bars are up");
    // With the mode off the words are the normal ones.
    st.big.on = false;
    assert_eq!(st.reader_start_phrase(), "Click anywhere to start");
}

#[test]
fn a_controller_button_redraws_the_reader_guide_that_names_the_key() {
    let (db, mut st) = reader(1280.0, 800.0);
    st.reader.as_mut().unwrap().hint = true;
    st.big.last_input = BigInput::Key;
    assert!(st.big_input(PadEvent::Down(PadButton::View), NOW, &db), "the words change, so the screen is drawn again");
    assert_eq!(st.reader_start_phrase(), "Press A to start");
    st.big_input(PadEvent::Up(PadButton::View), NOW, &db);
    assert!(!st.big_input(PadEvent::Down(PadButton::View), NOW + 100, &db), "and not again for the next press");
}

/// The player's top-bar icons and transport buttons, as the controller sees them.
fn player_with_episodes(w: f32, h: f32, modern: bool) -> (MangaDb, AppState) {
    let (db, mut st) = player(w, h);
    st.settings.look = if modern { Look::Modern } else { Look::Classic };
    assert!(st.player.as_ref().unwrap().episodes.len() > 1, "the sample has several episodes");
    press(&mut st, &db, dir(Dir::Up));
    (db, st)
}

fn target_at(st: &AppState, r: Rect) -> Option<Target> {
    let shift = st.frame_shift();
    st.big_targets().into_iter().find(|t| (t.rect.x - (r.x + shift)).abs() < 1.0 && (t.rect.y - r.y).abs() < 1.0)
}

#[test]
fn the_players_episode_list_icon_is_a_target_the_pad_can_reach_and_press() {
    for modern in [true, false] {
        for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (1280.0, 800.0)] {
            let (db, mut st) = player_with_episodes(w, h, modern);
            if !st.player_shows_list() {
                continue;
            }
            let list = st.player_list_rect();
            let t = target_at(&st, list).unwrap_or_else(|| panic!("modern={modern} {w}x{h}: the list icon is no target"));
            // Walk to it from the play button with the d-pad only.
            let mut reached = false;
            for step in [Dir::Up, Dir::Left, Dir::Right, Dir::Left, Dir::Left, Dir::Left, Dir::Left] {
                press(&mut st, &db, dir(step));
                if lit(&mut st).is_some_and(|l| l.id == t.id) {
                    reached = true;
                    break;
                }
            }
            assert!(reached, "modern={modern} {w}x{h}: the pad cannot reach the list icon");
            assert!(press(&mut st, &db, PadButton::A));
            assert!(st.jump_open && !st.subtitles_open() && !st.versions_open(), "A opens the episode list");
            one_highlight(&mut st);
            assert!(press(&mut st, &db, PadButton::B));
            assert!(!st.jump_open);
            assert_eq!(lit(&mut st).map(|l| l.id), Some(t.id), "B returns the highlight to the icon that opened the list");
        }
    }
}

fn effect_marks(st: &AppState) -> (bool, bool, bool, usize, bool, Screen, bool) {
    let p = st.player.as_ref();
    (st.jump_open, st.subtitles_open(), p.is_some_and(|p| p.drawer_open), st.cmds.len(), p.is_some_and(|p| p.playing), st.screen.clone(), p.is_some_and(|p| p.note.is_some()))
}

#[test]
fn every_player_control_is_reached_by_the_pad_and_a_acts_on_it() {
    for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (1280.0, 800.0)] {
        let (_db0, st0) = player_with_episodes(w, h, true);
        let n = st0.big_targets().len();
        let ids: Vec<u64> = st0.big_targets().iter().map(|t| t.id).collect();
        assert!(n >= 8, "{w}x{h}: back, list, subtitles, settings, full screen, three transport buttons and the seek bar: {n}");
        for id in ids {
            let (db, mut st) = player_with_episodes(w, h, true);
            let t = st.big_targets().into_iter().find(|t| t.id == id).unwrap();
            let rects: Vec<Rect> = st.big_targets().iter().map(|t| t.rect).collect();
            let start = st.big_targets().iter().position(|x| Some(x.id) == lit(&mut st).map(|l| l.id)).unwrap();
            let to = st.big_targets().iter().position(|x| x.id == id).unwrap();
            assert!(big_nav::reachable(start, &rects)[to], "{w}x{h}: control at {:?} cannot be reached", t.rect);
            st.big.focus = Some(t.id);
            st.big.focus_rect = t.rect;
            let before = effect_marks(&st);
            let was = st.player.as_ref().unwrap().playing;
            assert!(press(&mut st, &db, PadButton::A));
            let after = effect_marks(&st);
            assert!(before != after || Some(was) != st.player.as_ref().map(|p| p.playing), "{w}x{h}: A on {:?} did nothing", t.rect);
            if st.jump_open || st.player.as_ref().is_some_and(|p| p.drawer_open) {
                one_highlight(&mut st);
                assert!(press(&mut st, &db, PadButton::B));
                assert!(!st.jump_open && !st.player.as_ref().unwrap().drawer_open);
                assert_eq!(lit(&mut st).map(|l| l.id), Some(id), "{w}x{h}: B returns the highlight to the icon that opened the panel");
            }
        }
    }
}

#[test]
fn the_players_auto_hide_does_not_swallow_the_first_press() {
    let (db, mut st) = player(1280.0, 720.0);
    // Hidden bars: the first direction shows them with the highlight, the second moves it.
    assert!(press(&mut st, &db, dir(Dir::Up)));
    let first = lit(&mut st).expect("bars lit by the first press");
    assert!(press(&mut st, &db, dir(Dir::Right)));
    assert_ne!(lit(&mut st).map(|l| l.id), Some(first.id), "the second press moved");
    // Just before the bars would go: a press keeps them and still acts.
    let almost = super::ui_player::OSD_MS as f32 / 1000.0 - 0.2;
    st.big_step(almost);
    assert!(st.big.media.bars_focus);
    assert!(press(&mut st, &db, dir(Dir::Left)));
    st.big_step(almost);
    assert!(st.big.media.bars_focus, "the press kept the bars up another while");
    // They do go by themselves when left alone, and then the first press shows them again.
    st.big_step(super::ui_player::OSD_MS as f32 / 1000.0 + 1.0);
    assert!(!st.big.media.bars_focus);
    assert!(press(&mut st, &db, dir(Dir::Up)));
    assert!(st.big.media.bars_focus && lit(&mut st).is_some());
}

#[test]
fn the_three_transport_buttons_are_centred_on_the_screen_and_evenly_spaced() {
    for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (1280.0, 800.0)] {
        for modern in [true, false] {
            let (_db, mut st) = player_with_episodes(w, h, modern);
            let (b, p, f) = (st.player_skip_rect(-1), st.player_play_rect(), st.player_skip_rect(1));
            let win = st.window_w();
            let mid = (b.x + f.x + f.w) / 2.0 + st.frame_shift();
            assert!((mid - win / 2.0).abs() < 1.0, "{w}x{h}: the row's middle {mid} is not the screen's {}", win / 2.0);
            assert!((p.x + p.w / 2.0 + st.frame_shift() - win / 2.0).abs() < 1.0, "{w}x{h}: pause is not centred");
            assert!(((p.x - (b.x + b.w)) - (f.x - (p.x + p.w))).abs() < 1.0, "{w}x{h}: the gaps differ");
            let _ = lit(&mut st);
        }
    }
}
