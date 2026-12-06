//! The reader's and the player's bars (Modern): they form and fade over a short, calm spring
//! instead of appearing and vanishing in one frame; Classic keeps the cut; nothing runs at rest.

use super::*;
use crate::model::{ChapterItem, Look, MangaItem};

fn state(look: Look) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st
}

fn title() -> (MangaItem, Vec<ChapterItem>) {
    let m = MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), ..Default::default() };
    let chs = (1..=3).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    (m, chs)
}

fn reader(look: Look) -> AppState {
    let mut st = state(look);
    let (m, chs) = title();
    st.open_reader(m, chs, 0);
    st.screen = Screen::Reader;
    st.reader.as_mut().unwrap().hud_visible = false;
    st.advance_motion_ms(0.0);
    st
}

fn player(look: Look) -> AppState {
    let mut st = state(look);
    let (m, chs) = title();
    st.open_player(m, chs, 0);
    st.player.as_mut().unwrap().osd_visible = false;
    st.advance_motion_ms(0.0);
    st
}

fn show_reader(st: &mut AppState, on: bool) {
    st.reader.as_mut().unwrap().hud_visible = on;
}

#[test]
fn the_reader_bars_form_over_a_short_calm_spring_and_leave_the_same_way() {
    let mut st = reader(Look::Modern);
    assert_eq!(st.bars_form(), 0.0);
    show_reader(&mut st, true);
    assert!(st.needs_scroll_frame(), "a frame is due to start it");
    st.advance_motion_ms(0.0);
    assert_eq!(st.bars_form(), 0.0, "the first frame is the start, not the end");
    st.advance_motion_ms(40.0);
    let early = st.bars_form();
    assert!(early > 0.0 && early < 0.9, "on its way: {early}");
    let mut last = early;
    for _ in 0..40 {
        st.advance_motion_ms(16.0);
        let f = st.bars_form();
        assert!(f >= last - 1e-4 && f <= 1.0 + 1e-4, "never goes back or past whole (no bounce): {f} after {last}");
        last = f;
    }
    assert!(last > 0.999, "whole in well under a second: {last}");
    show_reader(&mut st, false);
    st.advance_motion_ms(40.0);
    let leaving = st.bars_form();
    assert!(leaving > 0.0 && leaving < 1.0, "fading, not gone: {leaving}");
    for _ in 0..40 {
        st.advance_motion_ms(16.0);
    }
    assert_eq!(st.bars_form(), 0.0, "gone");
    assert!(!st.needs_scroll_frame(), "at rest nothing asks for frames");
}

#[test]
fn reduced_motion_is_a_plain_short_fade_with_no_overshoot() {
    let mut st = reader(Look::Modern);
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    show_reader(&mut st, true);
    st.advance_motion_ms(0.0);
    let mut last = 0.0;
    for _ in 0..40 {
        st.advance_motion_ms(16.0);
        let f = st.bars_form();
        assert!(f >= last - 1e-4 && f <= 1.0 + 1e-4, "{f}");
        last = f;
    }
    assert!(last > 0.999);
}

#[test]
fn classic_keeps_its_cut() {
    let mut st = reader(Look::Classic);
    show_reader(&mut st, true);
    st.advance_motion_ms(0.0);
    assert_eq!(st.bars_form(), 1.0, "Classic shows them at once");
    show_reader(&mut st, false);
    st.advance_motion_ms(0.0);
    assert_eq!(st.bars_form(), 0.0);
}

#[test]
fn the_player_controls_form_and_fade_too_and_a_locked_player_has_none() {
    let mut st = player(Look::Modern);
    assert_eq!(st.bars_form(), 0.0);
    st.player.as_mut().unwrap().osd_visible = true;
    st.advance_motion_ms(0.0);
    st.advance_motion_ms(40.0);
    let f = st.bars_form();
    assert!(f > 0.0 && f < 0.9, "{f}");
    for _ in 0..40 {
        st.advance_motion_ms(16.0);
    }
    assert!(st.bars_form() > 0.999);
    st.player.as_mut().unwrap().locked = true;
    for _ in 0..40 {
        st.advance_motion_ms(16.0);
    }
    assert_eq!(st.bars_form(), 0.0, "locked: the controls are gone");
}

#[test]
fn off_the_reader_and_the_player_the_bars_are_simply_not_there() {
    let mut st = reader(Look::Modern);
    show_reader(&mut st, true);
    for _ in 0..40 {
        st.advance_motion_ms(16.0);
    }
    assert!(st.bars_form() > 0.99);
    st.screen = Screen::Main(MainTab::Library);
    st.advance_motion_ms(0.0);
    assert_eq!(st.bars_form(), 0.0, "no slow fade-out on a page that has no bars");
}

#[test]
fn the_corner_page_count_takes_over_from_the_bars_by_degrees_in_modern_only() {
    let mut st = reader(Look::Modern);
    assert_eq!(st.corner_count_form(), 1.0, "bars hidden: the count is whole");
    show_reader(&mut st, true);
    st.advance_motion_ms(0.0);
    st.advance_motion_ms(40.0);
    let (bars, count) = (st.bars_form(), st.corner_count_form());
    assert!(bars > 0.0 && bars < 1.0, "bars on their way: {bars}");
    assert!((bars + count - 1.0).abs() < 1e-5, "the count fades exactly as the bars form: {bars} + {count}");
    for _ in 0..80 {
        st.advance_motion_ms(16.0);
    }
    assert_eq!(st.corner_count_form(), 0.0, "bars whole: no count");
    // Classic cuts: the count is whole or gone, as it always was.
    let mut st = reader(Look::Classic);
    assert_eq!(st.corner_count_form(), 1.0);
    show_reader(&mut st, true);
    assert_eq!(st.corner_count_form(), 0.0);
}


#[test]
fn the_checking_pill_forms_and_leaves_over_a_spring_in_modern_and_cuts_in_classic() {
    let mut st = state(Look::Modern);
    st.screen = Screen::Main(MainTab::Library);
    st.advance_motion_ms(0.0);
    assert_eq!(st.library_pill_form(), 0.0);
    st.lib_sync = Some(LibrarySync { total: 10, ..Default::default() });
    assert!(st.needs_scroll_frame(), "a frame is due to start it");
    st.advance_motion_ms(0.0);
    st.advance_motion_ms(40.0);
    let early = st.library_pill_form();
    assert!(early > 0.0 && early < 0.9, "on its way: {early}");
    for _ in 0..80 {
        st.advance_motion_ms(16.0);
    }
    assert_eq!(st.library_pill_form(), 1.0);
    assert!(!st.needs_scroll_frame(), "nothing runs at rest");
    // It ends: the pill dissolves over a few frames instead of vanishing.
    st.lib_sync = None;
    st.advance_motion_ms(0.0);
    st.advance_motion_ms(40.0);
    let leaving = st.library_pill_form();
    assert!(leaving > 0.0 && leaving < 1.0, "leaving: {leaving}");
    // Classic: cut.
    let mut st = state(Look::Classic);
    st.screen = Screen::Main(MainTab::Library);
    st.lib_sync = Some(LibrarySync { total: 10, ..Default::default() });
    assert_eq!(st.library_pill_form(), 1.0);
}
