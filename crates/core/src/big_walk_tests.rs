//! The highlight rules on every big-screen sample (`BigKind::ALL`): exactly one highlight when
//! the page has targets; from every target each direction moves or is a deliberate edge;
//! every target can be reached from the first; B always leads somewhere. Kinds that are not
//! built yet are listed and skipped (and fail once `ALL_BUILT` is true).

use super::big_nav::qualifies;
use super::big_samples::{big_sample, big_setup, BigKind, ALL_BUILT};
use super::*;
use std::collections::HashSet;

const DIRS: [Dir; 4] = [Dir::Up, Dir::Down, Dir::Left, Dir::Right];

/// Puts the page at `scroll_to` (settled) with the highlight on `t`.
fn put(st: &mut AppState, t: &Target, scroll_to: f32) {
    st.big.scroll = scroll_to;
    st.big.scroll_to = scroll_to;
    st.big.focus = Some(t.id);
    st.big.focus_rect = t.rect;
}

/// What is wrong with the highlight on this state; empty when it follows the rules.
fn problems(st: &mut AppState, db: &MangaDb) -> Vec<String> {
    let mut bad = Vec::new();
    let targets = st.big_targets();
    let mut ids = HashSet::new();
    for t in &targets {
        if !ids.insert(t.id) {
            bad.push(format!("two targets share id {}", t.id));
        }
    }
    let first = st.big_focus_target();
    if targets.is_empty() {
        if first.is_some() || st.big_focus_rect().is_some() {
            bad.push("a highlight on a page with no targets".into());
        }
    } else {
        match first {
            None => bad.push("targets exist but nothing is highlighted".into()),
            Some(f) if !ids.contains(&f.id) => bad.push("the highlight is on something that is not a target".into()),
            Some(f) if st.big_focus_rect() != Some(f.rect) => bad.push("the highlight's frame is not on its target".into()),
            Some(_) => {}
        }
        let (scroll0, to0) = (st.big.scroll, st.big.scroll_to);
        // From every target, every direction moves or is a deliberate edge.
        for t in &targets {
            for d in DIRS {
                put(st, t, to0);
                st.big.scroll = scroll0;
                if st.big_move(d) {
                    continue;
                }
                put(st, t, to0);
                let room = st.big_scroll_room();
                // On a title page the buttons and the list are two columns with their own moves:
                // the list's scroll is not the buttons' room, and nothing in the other column is "that way".
                let button = st.big_page() == Some(BigPage::Title) && st.big_layer().is_none() && t.id >= big_title::PRIMARY_ID;
                let can_scroll = !button && match d {
                    Dir::Down => to0 < room.max - 0.5,
                    Dir::Up => to0 > 0.5,
                    _ => false,
                };
                if can_scroll {
                    bad.push(format!("target {} stops {d:?} although the page can scroll that way", t.id));
                }
                let columns = st.big_page() == Some(BigPage::Title) && st.big_layer().is_none();
                if let Some(o) = targets.iter().find(|o| o.id != t.id && qualifies(t.rect, d, o.rect) && !(columns && (o.id >= big_title::PRIMARY_ID) != (t.id >= big_title::PRIMARY_ID))) {
                    bad.push(format!("target {} stops {d:?} although target {} lies that way", t.id, o.id));
                }
            }
        }
        // Every target is reachable from the first, scrolling included.
        if let Some(f) = first {
            let mut nodes: HashSet<(u64, u32)> = HashSet::new();
            let mut reached: HashSet<u64> = HashSet::new();
            let mut listed: HashSet<u64> = HashSet::new();
            let mut stack = vec![(f.id, to0)];
            while let Some((id, at)) = stack.pop() {
                if !nodes.insert((id, at.to_bits())) || nodes.len() > 4000 {
                    continue;
                }
                st.big.scroll = at;
                st.big.scroll_to = at;
                let here = st.big_targets();
                listed.extend(here.iter().map(|t| t.id));
                let Some(t) = here.iter().find(|t| t.id == id).copied() else { continue };
                reached.insert(id);
                for d in DIRS {
                    put(st, &t, at);
                    if st.big_move(d) {
                        if let Some(n) = st.big.focus {
                            stack.push((n, st.big.scroll_to));
                        }
                    }
                }
            }
            let mut lost: Vec<u64> = listed.difference(&reached).copied().collect();
            lost.sort();
            if !lost.is_empty() {
                bad.push(format!("unreachable from the first target: {lost:?}"));
            }
            put(st, &f, to0);
            st.big.scroll = scroll0;
        }
    }
    // B always leads somewhere; on a home tab with nothing open it deliberately does nothing
    // (it never changes the tab).
    if matches!(st.big_page(), Some(BigPage::Grid | BigPage::Updates | BigPage::Browse)) && st.big_layer().is_none() {
        return bad;
    }
    let _ = st.big_focus_target();
    let before = (st.screen.clone(), st.back_stack.len(), st.big_layer(), st.big.focus_page);
    st.big_press(PadButton::B, 1000, db);
    let _ = st.big_focus_target();
    let after = (st.screen.clone(), st.back_stack.len(), st.big_layer(), st.big.focus_page);
    if before == after {
        bad.push("B leads nowhere".into());
    }
    bad
}

#[test]
fn every_big_screen_sample_keeps_the_highlight_rules() {
    let mut unbuilt = Vec::new();
    let mut failures = Vec::new();
    for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0)] {
        for kind in BigKind::ALL {
            let Some((db, mut st)) = big_sample(kind, big_setup(w, h)) else {
                if !unbuilt.contains(&kind) {
                    unbuilt.push(kind);
                }
                continue;
            };
            assert!(st.big_on(), "{kind:?}: the sample has the mode on");
            for p in problems(&mut st, &db) {
                failures.push(format!("{kind:?} at {w}x{h}: {p}"));
            }
        }
    }
    eprintln!("big-screen samples not built yet: {unbuilt:?}");
    assert!(failures.is_empty(), "highlight rules broken:\n{}", failures.join("\n"));
    assert!(!ALL_BUILT || unbuilt.is_empty(), "ALL_BUILT is true but these have no sample: {unbuilt:?}");
}

fn with_targets(rects: &[Rect]) -> (MangaDb, AppState) {
    let (db, mut st) = big_sample(BigKind::Message, big_setup(1280.0, 800.0)).expect("the message sample is built here");
    st.big.test_targets = Some(rects.iter().enumerate().map(|(i, r)| Target { id: i as u64 + 1, rect: *r }).collect());
    (db, st)
}

#[test]
fn the_walk_accepts_a_tidy_row() {
    let (db, mut st) = with_targets(&[Rect::new(48.0, 120.0, 180.0, 200.0), Rect::new(248.0, 120.0, 180.0, 200.0), Rect::new(448.0, 120.0, 180.0, 200.0)]);
    let bad = problems(&mut st, &db);
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn the_walk_notices_a_target_nothing_leads_to() {
    // Two targets in the same place: neither lies beyond the other, so neither can be reached.
    let same = Rect::new(48.0, 120.0, 180.0, 200.0);
    let (db, mut st) = with_targets(&[same, same, Rect::new(300.0, 120.0, 180.0, 200.0)]);
    let bad = problems(&mut st, &db);
    assert!(bad.iter().any(|p| p.contains("unreachable")), "{bad:?}");
}

#[test]
fn the_walk_notices_a_back_press_that_leads_nowhere() {
    let (db, mut st) = big_sample(BigKind::Message, big_setup(1280.0, 800.0)).unwrap();
    // A window whose mode is off takes no button, so B changes nothing at all.
    st.big.on = false;
    let bad = problems(&mut st, &db);
    assert!(bad.iter().any(|p| p.contains("B leads nowhere")), "{bad:?}");
}

#[test]
fn the_walk_notices_two_targets_with_one_id() {
    let (db, mut st) = with_targets(&[Rect::new(48.0, 120.0, 180.0, 200.0)]);
    // A page whose answer changes from one question to the next never settles on one.
    st.big.test_targets = Some(vec![Target { id: 7, rect: Rect::new(48.0, 120.0, 180.0, 200.0) }, Target { id: 7, rect: Rect::new(300.0, 120.0, 180.0, 200.0) }]);
    let bad = problems(&mut st, &db);
    assert!(bad.iter().any(|p| p.contains("share id")), "{bad:?}");
}

/// The hints strip names B only where B does something: on a home tab with nothing open B does
/// nothing (that is the rule), so the strip must not offer it there. Checked on every sample
/// by pressing B on a fresh copy and comparing with what the strip says.
#[test]
fn the_hints_strip_names_b_only_where_b_does_something() {
    let mut bad = Vec::new();
    for kind in BigKind::ALL {
        let Some((_db, st)) = big_sample(kind, big_setup(1280.0, 800.0)) else { continue };
        let says_b = st.big_hints().iter().any(|h| h.0 == PadButton::B);
        let (db, mut fresh) = big_sample(kind, big_setup(1280.0, 800.0)).unwrap();
        fresh.big_focus_target();
        let before = (fresh.screen.clone(), fresh.back_stack.len(), fresh.big.menu.is_some(), fresh.big.options.is_some(), fresh.big.keyboard.is_some(), fresh.big_layer());
        fresh.big_press(PadButton::B, 5_000, &db);
        let after = (fresh.screen.clone(), fresh.back_stack.len(), fresh.big.menu.is_some(), fresh.big.options.is_some(), fresh.big.keyboard.is_some(), fresh.big_layer());
        let does = before != after;
        if says_b != does {
            bad.push(format!("{kind:?}: the strip {} B but B {}", if says_b { "names" } else { "does not name" }, if does { "does something" } else { "does nothing" }));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The same on the home tabs in the states the samples do not cover.
#[test]
fn home_tabs_do_not_offer_b_in_any_state() {
    for kind in [BigKind::GridManga, BigKind::GridEmpty, BigKind::Updates, BigKind::UpdatesEmpty, BigKind::Browse, BigKind::BrowseNoSites] {
        let (_db, st) = big_sample(kind, big_setup(1280.0, 800.0)).unwrap();
        assert!(!st.big_hints().iter().any(|h| h.0 == PadButton::B), "{kind:?} offers B on a home tab");
    }
}

/// The window losing and getting back its focus (the Start menu, Alt+Tab, Steam's overlay) lets
/// go of held buttons and nothing else: the lit cover stays where it was, with the page's
/// scroll, on every page that has one.
#[test]
fn focus_lost_and_regained_keeps_the_lit_cover() {
    for kind in [BigKind::GridManga, BigKind::Site, BigKind::Updates, BigKind::Browse, BigKind::Title] {
        let (db, mut st) = big_sample(kind, big_setup(1280.0, 800.0)).unwrap();
        st.big_focus_target();
        // Walk the highlight off the first target: down and right as far as the page lets it.
        for d in [Dir::Down, Dir::Right, Dir::Down, Dir::Right, Dir::Down] {
            st.big_press(PadButton::Pad(d), 1_000, &db);
        }
        // A direction is held when the focus goes: its press has moved the highlight once. The
        // host then sends ReleaseAll, and the window gets its focus back and draws again.
        st.big_input(PadEvent::Down(PadButton::Pad(Dir::Down)), 2_000, &db);
        st.big_focus_target();
        let held = (st.big.focus, st.big_focus_rect(), st.big.scroll_to);
        assert!(held.0.is_some(), "{kind:?}: no highlight");
        st.big_input(PadEvent::ReleaseAll, 2_100, &db);
        for t in [2_200, 3_000, 9_000, 20_000] {
            st.big_input_tick(t, &db);
            st.big_focus_target();
        }
        assert_eq!((st.big.focus, st.big_focus_rect(), st.big.scroll_to), held, "{kind:?}: losing the focus moved the highlight");
    }
}
