//! Tests for the whole-branch review's findings: each one reproduces a fault found by reading
//! the finished mode, then pins the fix.

use super::big_samples::{big_sample, big_setup, BigKind};
use super::*;

/// Lets the eased scroll come to rest.
fn settle(st: &mut AppState) {
    st.step_scroll_by(0.016);
    for _ in 0..400 {
        if !st.big_moving() {
            return;
        }
        st.step_scroll_by(0.016);
    }
}

fn press(st: &mut AppState, db: &MangaDb, b: PadButton) {
    st.big_press(b, 0, db);
    settle(st);
}

/// The lit target exists and is on screen (inside the room the page scrolls in).
fn assert_lit_visible(st: &mut AppState, what: &str) {
    settle(st);
    let room = st.big_scroll_room();
    let t = st.big_focus_target();
    let Some(t) = t else { panic!("{what}: nothing is lit (targets {})", st.big_targets().len()) };
    let a = st.big_content_rect();
    let _ = room;
    let inside = t.rect.y + t.rect.h > a.y && t.rect.y < a.y + a.h && t.rect.x + t.rect.w > a.x && t.rect.x < a.x + a.w;
    assert!(inside, "{what}: the lit target is off screen (rect {:?}, content {:?}, scroll {})", t.rect, a, st.big.scroll);
}

fn site_items(st: &mut AppState, n: usize) {
    let sid = st.sources[0].id;
    st.browse_items = (0..n).map(|i| MangaItem { source_id: sid, url: format!("/x{i}"), title: format!("T{i}"), ..Default::default() }).collect();
}

#[test]
fn a_title_opened_from_a_scrolled_grid_starts_at_its_top() {
    let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
    for _ in 0..3 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    assert!(st.big.scroll > 0.0);
    let item = st.visible_library().iter().min_by_key(|m| db.list_chapters(m.id).unwrap().len()).cloned().unwrap();
    st.open_manga_detail(item, &db);
    settle(&mut st);
    assert_eq!(st.big.scroll, 0.0, "the title page starts at its top");
    assert!(!st.bs_title_layout().rows.is_empty() || st.title_rows().is_empty(), "the chapter rows show");
    assert_lit_visible(&mut st, "title from a scrolled grid");
}

#[test]
fn back_from_a_sites_covers_to_browse_shows_a_lit_target() {
    let (db, mut st) = big_sample(BigKind::Site, big_setup(1280.0, 800.0)).unwrap();
    site_items(&mut st, 60);
    for _ in 0..12 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    assert!(st.big.scroll > 500.0);
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_page(), Some(BigPage::Browse));
    assert_lit_visible(&mut st, "Browse after the site");
}

#[test]
fn a_new_feed_on_a_site_starts_at_the_top() {
    let (db, mut st) = big_sample(BigKind::Site, big_setup(1280.0, 800.0)).unwrap();
    site_items(&mut st, 60);
    for _ in 0..12 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    st.set_browse_feed(BrowseFeed::Latest, String::new());
    site_items(&mut st, 60);
    settle(&mut st);
    assert_eq!(st.big.scroll, 0.0);
    assert_lit_visible(&mut st, "site after a feed switch");
}

/// Grid (scrolled) -> title -> back; Browse -> site covers -> B; feed switch; back to Updates.
#[test]
fn walking_every_page_always_leaves_a_lit_target_on_screen() {
    let (db, mut st) = big_sample(BigKind::GridManga, big_setup(1280.0, 800.0)).unwrap();
    for _ in 0..3 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    assert_lit_visible(&mut st, "scrolled grid");
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big_page(), Some(BigPage::Title));
    assert_lit_visible(&mut st, "title");
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_page(), Some(BigPage::Grid));
    assert_lit_visible(&mut st, "grid again");
    // To Browse (two tabs right of Anime: Manga, Anime, Updates, Browse).
    for _ in 0..3 {
        press(&mut st, &db, PadButton::RB);
    }
    assert_eq!(st.big_page(), Some(BigPage::Browse), "tab walk");
    assert_lit_visible(&mut st, "browse");
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big_page(), Some(BigPage::Site));
    site_items(&mut st, 60);
    st.browse_loading = false;
    for _ in 0..12 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    assert_lit_visible(&mut st, "site covers");
    st.set_browse_feed(BrowseFeed::Popular, String::new());
    settle(&mut st);
    assert_eq!(st.big.scroll, 0.0, "a loading list starts at the top");
    site_items(&mut st, 60);
    assert_lit_visible(&mut st, "site after feed switch (loaded)");
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_page(), Some(BigPage::Browse));
    assert_lit_visible(&mut st, "browse after the site");
    press(&mut st, &db, PadButton::LB);
    press(&mut st, &db, PadButton::RB);
    assert_eq!(st.big_page(), Some(BigPage::Browse));
    press(&mut st, &db, PadButton::LB);
    assert_eq!(st.big_page(), Some(BigPage::Updates));
    assert_lit_visible(&mut st, "updates");
}
