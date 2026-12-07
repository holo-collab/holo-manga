//! The home grid: its order, its moves, its scrolling, B, the anime half, the long title.

use super::big_grid::*;
use super::big_parts::grid_geom;
use super::big_samples::{big_sample, big_setup, BigKind};
use super::*;

fn sample(kind: BigKind) -> (MangaDb, AppState) {
    big_sample(kind, big_setup(1280.0, 800.0)).expect("the grid samples are built")
}

fn ids(st: &AppState) -> Vec<u64> {
    st.visible_library_shared().iter().map(|m| m.id as u64).collect()
}

/// Lets the page's easing finish.
fn settle(st: &mut AppState) {
    for _ in 0..200 {
        if !st.big_moving() {
            return;
        }
        st.step_scroll_by(0.016);
    }
    panic!("the grid never came to rest");
}

fn focus_index(st: &mut AppState) -> usize {
    let f = st.big_focus_target().expect("something is highlighted").id;
    ids(st).iter().position(|i| *i == f).expect("the highlight is on a title")
}

#[test]
fn the_grid_follows_the_library_order() {
    let (_db, mut st) = sample(BigKind::GridManga);
    let want = ids(&st);
    assert!(want.len() >= 12, "an ordinary library");
    let got: Vec<u64> = st.big_targets().iter().map(|t| t.id).collect();
    assert_eq!(got, want);
    // The library's own sort: flipping it flips the grid.
    st.settings.library_sort_asc = !st.settings.library_sort_asc;
    let flipped = ids(&st);
    assert_ne!(flipped, want);
    let got: Vec<u64> = st.big_targets().iter().map(|t| t.id).collect();
    assert_eq!(got, flipped);
    // The library's own filters: only unread titles.
    st.library_filter.unread_only = true;
    let few = ids(&st);
    assert!(few.len() < want.len() && !few.is_empty());
    let got: Vec<u64> = st.big_targets().iter().map(|t| t.id).collect();
    assert_eq!(got, few);
    // The tiles sit where the sizes table says, six across at 1280 by 800.
    let g = grid_geom(1280.0, 800.0);
    assert_eq!(g.cols, 6);
    for (i, t) in st.big_targets().iter().enumerate() {
        assert_eq!(t.rect, g.tile_rect(i, st.big.scroll));
    }
}

#[test]
fn a_opens_the_title_page() {
    let (db, mut st) = sample(BigKind::GridManga);
    st.big_move(Dir::Right);
    let want = st.big_focus_target().unwrap().id;
    assert!(st.big_press(PadButton::A, 1000, &db));
    assert_eq!(st.big_page(), Some(BigPage::Title));
    assert_eq!(st.detail_manga.as_ref().map(|m| m.id as u64), Some(want));
}

#[test]
fn right_stops_at_the_row_end_and_down_goes_to_the_next_row() {
    let (db, mut st) = sample(BigKind::GridManga);
    for k in 1..6 {
        assert!(st.big_press(PadButton::Pad(Dir::Right), 0, &db));
        assert_eq!(focus_index(&mut st), k);
    }
    // At the row's end Right is used up and nothing moves.
    assert!(st.big_press(PadButton::Pad(Dir::Right), 0, &db));
    assert_eq!(focus_index(&mut st), 5);
    assert!(!st.big_move(Dir::Right));
    st.big_press(PadButton::Pad(Dir::Down), 0, &db);
    assert_eq!(focus_index(&mut st), 11);
    assert!(!st.big_move(Dir::Right) || focus_index(&mut st) != 12, "the next row's first tile is not beside the last of this one");
}

#[test]
fn moving_below_the_screen_scrolls_the_cover_fully_into_view() {
    let (db, mut st) = sample(BigKind::GridManga);
    let area = st.big_content_rect();
    for _ in 0..3 {
        st.big_press(PadButton::Pad(Dir::Down), 0, &db);
    }
    settle(&mut st);
    assert!(st.big.scroll > 0.0, "the grid scrolled");
    let t = st.big_focus_target().unwrap();
    assert!(t.rect.y >= area.y && t.rect.y + t.rect.h <= area.y + area.h, "{:?} is inside {:?}", t.rect, area);
    // The frame round it is on screen too.
    let f = grid_geom(1280.0, 800.0).frame;
    assert!(t.rect.y - f >= area.y && t.rect.y + t.rect.h + f <= area.y + area.h);
    // Up again scrolls back to the top.
    for _ in 0..3 {
        st.big_press(PadButton::Pad(Dir::Up), 0, &db);
    }
    settle(&mut st);
    assert_eq!(st.big.scroll, 0.0);
}

#[test]
fn b_returns_to_the_first_cover_then_does_nothing() {
    let (db, mut st) = sample(BigKind::GridManga);
    for _ in 0..2 {
        st.big_press(PadButton::Pad(Dir::Down), 0, &db);
    }
    settle(&mut st);
    assert!(st.big.scroll_to > 0.0);
    assert!(st.big_press(PadButton::B, 0, &db));
    settle(&mut st);
    assert_eq!(focus_index(&mut st), 0);
    assert_eq!(st.big.scroll_to, 0.0);
    assert!(st.big.menu.is_none(), "the first B only went back to the first cover");
    assert!(!st.big_press(PadButton::B, 0, &db), "the second B does nothing");
    assert!(st.big.menu.is_none(), "and opens no menu");
    assert_eq!(st.big_tab(), Some(BigTab::Manga));
}

#[test]
fn b_on_the_first_cover_of_a_scrolled_grid_still_goes_to_the_top() {
    let (db, mut st) = sample(BigKind::GridManga);
    st.big.scroll_to = 120.0;
    st.big.scroll = 120.0;
    let _ = st.big_focus_target();
    assert!(st.big_press(PadButton::B, 0, &db));
    assert_eq!(st.big.scroll_to, 0.0);
    assert!(st.big.menu.is_none());
}

#[test]
fn removing_the_highlighted_title_keeps_a_highlight() {
    let (db, mut st) = sample(BigKind::GridManga);
    st.big_press(PadButton::Pad(Dir::Right), 0, &db);
    st.big_press(PadButton::Pad(Dir::Right), 0, &db);
    let gone = st.big_focus_target().unwrap().id;
    db.set_in_library(gone as i64, false, 0).unwrap();
    st.reload_library(&db);
    let now = st.big_focus_target().expect("still a highlight");
    assert_ne!(now.id, gone);
    assert!(st.big_targets().iter().any(|t| t.id == now.id));
    // A neighbour: the tile that took its place or one beside it.
    let i = ids(&st).iter().position(|i| *i == now.id).unwrap();
    assert!((1..=3).contains(&i), "landed on tile {i}");
}

#[test]
fn the_anime_tab_shows_the_anime_half() {
    let (db, mut st) = sample(BigKind::GridManga);
    assert_eq!(st.big_tab(), Some(BigTab::Manga));
    assert!(st.visible_library_shared().iter().all(|m| m.kind == 0));
    assert!(st.big_press(PadButton::RB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Anime));
    assert_eq!(st.big_page(), Some(BigPage::Grid));
    let lib = st.visible_library_shared();
    assert!(!lib.is_empty() && lib.iter().all(|m| m.kind == 1));
    assert_eq!(st.big_targets().iter().map(|t| t.id).collect::<Vec<_>>(), ids(&st));
    assert!(st.big_press(PadButton::LB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Manga));
    // The anime sample itself starts on that side.
    let (_db, a) = sample(BigKind::GridAnime);
    assert_eq!(a.big_tab(), Some(BigTab::Anime));
}

fn long_one() -> (MangaDb, AppState, u64) {
    let (db, mut st) = sample(BigKind::GridLongTitle);
    // A fresh run of the slide for the highlighted title (the sample itself rests).
    st.big.grid = GridState::default();
    let id = st.big_focus_target().unwrap().id;
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = false;
    (db, st, id)
}

#[test]
fn a_long_title_slides_once_then_rests() {
    let (_db, mut st, id) = long_one();
    assert!(!st.big_moving(), "nothing moves before the drawing has seen the title");
    st.big_grid_note_title(id, 300.0);
    assert!(st.big_moving());
    assert!(st.needs_scroll_frame());
    let mut top = 0.0f32;
    let mut first_move = None;
    for k in 0..100 {
        st.step_scroll_by(0.1);
        let off = st.big.grid.slide.map_or(0.0, |s| s.1);
        if off > 0.0 && first_move.is_none() {
            first_move = Some(k);
        }
        top = top.max(off);
    }
    assert!(first_move.unwrap() >= 9, "it waits about a second first: {first_move:?}");
    assert!((top - 300.0).abs() < 1.0, "it slid to the end of the title: {top}");
    assert!(!st.big_moving(), "then it rests");
    assert_eq!(st.big.grid.slide, None);
    assert!(!st.needs_scroll_frame());
    // The drawing tells it again each frame: it does not start over for the same title.
    st.big_grid_note_title(id, 300.0);
    assert!(!st.big_moving());
    // A different selection and back again does start over.
    let other = ids(&st).into_iter().find(|i| *i != id).unwrap();
    st.big_grid_note_title(other, 0.0);
    st.big_grid_note_title(id, 300.0);
    assert!(st.big_moving());
}

#[test]
fn a_title_that_fits_never_moves_and_reduce_motion_keeps_the_long_one_still() {
    let (_db, mut st, id) = long_one();
    st.big_grid_note_title(id, 0.0);
    assert!(!st.big_moving());
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    st.big_grid_note_title(id, 300.0);
    assert!(!st.big_moving() && st.big.grid.slide.is_none());
}

#[test]
fn the_slide_stops_when_the_highlight_leaves() {
    let (db, mut st, id) = long_one();
    st.big_grid_note_title(id, 300.0);
    st.step_scroll_by(0.1);
    st.big_press(PadButton::Pad(Dir::Right), 0, &db);
    st.step_scroll_by(0.1);
    assert!(!st.big_moving(), "the slide of the title that lost the highlight is gone");
}

#[test]
fn the_empty_library_has_one_button() {
    let (db, mut st) = sample(BigKind::GridEmpty);
    let t = st.big_targets();
    assert_eq!(t.len(), 1);
    assert_eq!(st.big_hints(), vec![(PadButton::A, "Go to Browse"), (PadButton::Menu, "Menu")]);
    assert!(st.big_press(PadButton::A, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Browse));
    assert_eq!(GRID_EMPTY.2, "Go to Browse");
}

#[test]
fn a_library_of_one_title() {
    let (db, mut st) = sample(BigKind::GridOne);
    assert_eq!(st.big_targets().len(), 1);
    for d in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
        assert!(!st.big_move(d), "{d:?} is an edge");
    }
    assert!(st.big_press(PadButton::A, 0, &db));
    assert_eq!(st.big_page(), Some(BigPage::Title));
}

#[test]
fn x_searches_and_y_is_used() {
    let (db, mut st) = sample(BigKind::GridManga);
    assert_eq!(st.big_hints(), vec![(PadButton::A, "Open"), (PadButton::B, "Back"), (PadButton::X, "Search"), (PadButton::Y, "Options"), (PadButton::Menu, "Menu")]);
    let at = st.big_focus_target().unwrap().id;
    // Y opens the title's options list (the highlight goes into it); B closes it and the
    // highlight is back on the same cover.
    assert!(st.big_press(PadButton::Y, 0, &db));
    assert_ne!(st.big_focus_target().unwrap().id, at, "the highlight is inside the options list");
    assert!(st.big_press(PadButton::B, 0, &db));
    assert_eq!(st.big_focus_target().unwrap().id, at, "closing the options puts the highlight back on the cover");
    assert!(st.big_press(PadButton::X, 0, &db));
    assert_eq!(st.big_page(), Some(BigPage::Search));
}

#[test]
fn coming_back_from_a_title_finds_the_same_cover_at_the_same_scroll() {
    let (db, mut st) = sample(BigKind::GridManga);
    for _ in 0..3 {
        st.big_press(PadButton::Pad(Dir::Down), 0, &db);
    }
    st.big_press(PadButton::Pad(Dir::Right), 0, &db);
    settle(&mut st);
    let (at, scroll) = (st.big_focus_target().unwrap().id, st.big.scroll_to);
    assert!(scroll > 0.0);
    st.big_press(PadButton::A, 0, &db);
    assert_eq!(st.big_page(), Some(BigPage::Title));
    // The title page uses the page's scroll and highlight for itself.
    st.big.scroll = 0.0;
    st.big.scroll_to = 0.0;
    let _ = st.big_focus_target();
    st.big_press(PadButton::B, 0, &db);
    assert_eq!(st.big_page(), Some(BigPage::Grid));
    st.big_grid_arrive();
    assert_eq!(st.big_focus_target().unwrap().id, at);
    assert_eq!((st.big.scroll, st.big.scroll_to), (scroll, scroll));
}

#[test]
fn the_scroll_room_is_the_grid_minus_the_screen() {
    let (_db, st) = sample(BigKind::GridManga);
    let g = grid_geom(1280.0, 800.0);
    let room = st.big_scroll_room();
    assert_eq!(room.area, st.big_content_rect());
    assert!((room.max - (g.content_h(18) - room.area.h)).abs() < 0.5, "{}", room.max);
    let (_db, st) = sample(BigKind::GridOne);
    assert_eq!(st.big_scroll_room().max, 0.0);
}

#[test]
fn a_range_the_library_shrank_below_is_pulled_back() {
    let (db, mut st) = sample(BigKind::GridManga);
    st.big.scroll = 5000.0;
    st.big.scroll_to = 5000.0;
    st.big_grid_arrive();
    assert!(st.big.scroll <= st.big_scroll_room().max && st.big.scroll_to <= st.big_scroll_room().max);
    let _ = db;
}

#[test]
fn a_sixty_letter_title_finishes_its_slide_in_six_to_eight_seconds() {
    for (w, h) in [(1280.0f32, 800.0f32), (1920.0, 1080.0)] {
        let (_db, mut st) = big_sample(BigKind::GridLongTitle, big_setup(w, h)).unwrap();
        st.big.grid = GridState::default();
        let id = st.big_focus_target().unwrap().id;
        st.settings.reduce_chosen = true;
        st.settings.reduce_motion = false;
        // Sixty letters at about 0.55 of the text size, less the room the bar has (about 170 at 800 high).
        let s = st.bs_scale();
        let overflow = 60.0 * 0.55 * super::big_parts::BsText::CoverTitle.px(s) - 170.0 * s;
        st.big_grid_note_title(id, overflow);
        let mut t = 0.0;
        while st.big_moving() && t < 60.0 {
            st.step_scroll_by(0.05);
            t += 0.05;
        }
        assert!((6.0..=8.0).contains(&t), "{w}x{h}: the slide took {t} s");
    }
}
