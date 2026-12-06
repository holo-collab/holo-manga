//! The unfolded phone's rail layout (the Fold open, about 690 x 830 dp): which layout a screen
//! gets, that every lit rectangle and every part of a page sits in the room beside the rail, and
//! that the Library has no hole or overlap with and without categories.

use super::*;
use crate::model::Category;

const D: f32 = 2.5;

/// The Fold open: 690 x 830 dp at 2.5x, in `look`, on the Library with `n` titles.
fn fold(look: Look, n: usize) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..n {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, unread_count: 3, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (1..=3).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Ch {c}"), chapter_number: c as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    let mut st = AppState::new(D);
    st.width = 690.0 * D;
    st.height = 830.0 * D;
    st.top_ins = 24.0 * D;
    st.bot_ins = 16.0 * D;
    st.clock_ms = 1_796_328_000_000;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.frosted_glass = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    (db, st)
}

#[test]
fn the_tall_fold_gets_the_glass_rail_by_default_and_the_floating_bar_when_the_choice_is_flipped() {
    let (_db, mut st) = fold(Look::Modern, 4);
    assert!(UNFOLDED_RAIL, "B, the rail, is the default");
    assert!(st.use_nav_rail() && st.rail_glass() && st.glass_page() && !st.floating_bar() && !st.unfolded_glass());
    assert!(st.library_flow(), "the Library flows in the room beside the rail");
    assert!(st.nav_rail_width() > 0.0 && st.content_left() == st.nav_rail_width());
    st.unfolded_rail = false;
    assert!(!st.use_nav_rail() && st.unfolded_glass() && st.floating_bar() && st.glass_page());
    assert_eq!(st.content_left(), 0.0);
}

#[test]
fn a_short_screen_always_keeps_the_rail_and_classic_and_tablets_keep_it_too() {
    for pref in [true, false] {
        let (_db, mut st) = fold(Look::Modern, 4);
        st.unfolded_rail = pref;
        // Sideways: 830 x 400 dp is a short screen.
        st.width = 830.0 * D;
        st.height = 400.0 * D;
        assert!(st.too_low_for_bar() && st.use_nav_rail(), "rail preferred {pref}: a short screen keeps the rail");
        // Just tall enough for the bar.
        st.height = 500.0 * D;
        assert_eq!(st.use_nav_rail(), pref, "rail preferred {pref}: 500 dp is tall enough for the bar");
        // A tablet and Classic keep the rail.
        st.height = 830.0 * D;
        st.width = 1000.0 * D;
        assert!(st.use_nav_rail());
        st.width = 690.0 * D;
        st.settings.look = Look::Classic;
        assert!(st.use_nav_rail() && !st.rail_glass());
    }
}

/// Every lit rectangle (press and hover) for a point on the page lies inside the room beside the
/// rail, so no light bar starts over the rail.
fn lit_rects_stay_beside_the_rail(st: &AppState, what: &str) {
    let left = st.content_left();
    let mut seen = 0;
    let mut y = st.header_bottom();
    while y < st.height - st.bot_ins {
        let mut x = left + 4.0;
        while x < st.width {
            for r in [st.press_target(x, y), st.hover_spot_at(x, y).map(|s| s.rect)].into_iter().flatten() {
                seen += 1;
                assert!(r.x >= left - 1.0 && r.x + r.w <= st.width + 1.0, "{what}: the light for ({x:.0},{y:.0}) is {r:?} but the page is {left:.0}..{:.0}", st.width);
            }
            x += 30.0;
        }
        y += 14.0;
    }
    eprintln!("{what}: {seen} lit rectangles checked");
}

#[test]
fn every_lit_row_on_the_rail_layout_is_inside_the_room_beside_the_rail() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = fold(look, 12);
        assert!(st.use_nav_rail());
        for tab in MainTab::ALL {
            st.switch_main_tab(tab, &db);
            st.advance_motion_ms(1000.0);
            lit_rects_stay_beside_the_rail(&st, &format!("{look:?} {tab:?}"));
        }
    }
}

/// A Fold Library with a Continue card, with `cats` categories.
fn library_with_card(cats: usize) -> (MangaDb, AppState) {
    let (db, mut st) = fold(Look::Modern, 14);
    let m = st.library[0].clone();
    let c = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.name == "Ch 2").unwrap();
    db.update_chapter_progress(c.id, m.id, 4, 20, false, 10, true).unwrap();
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.categories = (1..=cats as i64).map(|i| Category { id: i, name: format!("Category {i}"), sort_order: i as i32 }).collect();
    st.screen = Screen::Main(MainTab::Library);
    assert!(st.shows_continue_row(), "the Continue card shows");
    (db, st)
}

#[test]
fn the_fold_library_keeps_its_switch_whole_and_its_card_and_covers_in_order_with_no_or_many_categories() {
    let d = D;
    for cats in [0usize, 1, 12] {
        let (_db, st) = library_with_card(cats);
        let f = st.library_flow_layout().expect("the Library flows beside the rail");
        let left = st.content_left();
        assert!(left > 0.0);
        // The Manga | Anime control has a row of its own, as wide as the column: its words are
        // never squeezed into the title row.
        assert!(st.media_switch_below());
        let sw = f.switch.expect("the switch row");
        assert!(sw.x >= left && sw.x + sw.w <= st.width && sw.w >= 300.0 * d, "{cats}: the switch is the column's width: {sw:?}");
        // Switch, chips (if any), card, covers: each under the one before, none over another.
        let mut bottom = sw.y + sw.h;
        if let Some(ch) = f.chips {
            assert!(cats > 0 && ch.y >= bottom, "{cats}: chips under the switch");
            bottom = ch.y + ch.h;
        } else {
            assert_eq!(cats, 0);
        }
        let card = f.continue_card.expect("the card");
        assert!(card.y >= bottom, "{cats}: the card ({card:?}) is under what is above it (bottom {bottom})");
        assert!(card.x >= left && card.x + card.w <= st.width, "{cats}: the card is inside the column");
        // With no categories the card follows the switch directly: no empty band between.
        if cats == 0 {
            assert!(card.y - bottom <= 24.0 * d, "{cats}: no hole between the switch and the card: {}", (card.y - bottom) / d);
        }
        // The first row of covers starts under the card and under the header.
        let first = st.library_lift_rect(0);
        assert!(first.y >= card.y + card.h, "{cats}: the first cover ({first:?}) starts under the card ({card:?})");
        assert_eq!(f.grid_top, st.library_grid_top());
        assert!(first.x >= left, "{cats}: the covers are beside the rail");
    }
}

#[test]
fn the_glass_rails_items_are_inside_its_panel_centred_in_its_height_and_a_tap_on_one_opens_its_page() {
    let (db, mut st) = fold(Look::Modern, 4);
    let p = st.rail_panel_rect();
    let (start, item_h) = st.nav_rail_layout();
    assert!(start >= p.y && start + item_h * 5.0 <= p.y + p.h, "five items fit the panel");
    // The group of five sits in the middle of the panel's height (the owner's wish; my round-2
    // test said "at the top", which was wrong).
    let group_mid = start + item_h * 2.5;
    assert!((group_mid - (p.y + p.h * 0.5)).abs() < 1.0, "the five items are centred in the panel: group middle {group_mid}, panel middle {}", p.y + p.h * 0.5);
    assert!(p.x > 0.0 && p.x + p.w < st.content_left(), "the panel is inset from the strip's edges");
    for (i, tab) in MainTab::ALL.iter().enumerate() {
        let (x, y) = (p.x + p.w * 0.5, start + item_h * (i as f32 + 0.5) - 2.0 * D);
        st.on_touch(0, x, y, 1000, &db);
        st.on_touch(2, x, y, 1030, &db);
        assert_eq!(st.screen, Screen::Main(*tab), "item {i}");
        let hover = st.hover_spot_at(x, y).expect("a hover spot on the item");
        assert!(p.contains(hover.rect.x, hover.rect.y) && p.contains(hover.rect.x + hover.rect.w, hover.rect.y + hover.rect.h), "{tab:?}: lit inside the panel: {:?}", hover.rect);
    }
    // The strip round the panel is not a tab.
    st.switch_main_tab(MainTab::Library, &db);
    st.on_touch(0, 3.0, start + 3.0 * item_h, 2000, &db);
    st.on_touch(2, 3.0, start + 3.0 * item_h, 2030, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

#[test]
fn picking_covers_beside_the_rail_puts_the_tray_in_the_pages_room_and_its_buttons_work() {
    let (db, mut st) = fold(Look::Modern, 12);
    st.select_all_titles();
    assert!(st.selecting_titles() && st.library_tray_drawn(), "picking is on");
    let left = st.content_left();
    let bar = st.full_bar_rect();
    assert!(bar.x >= left && bar.x + bar.w <= st.width, "the tray is beside the rail, not under it: {bar:?} (page from {left})");
    assert!(bar.y + bar.h <= st.height - st.bot_ins + 1.0);
    assert_eq!(st.bottom_bar_top(), bar.y, "the covers' scroll range ends at the tray");
    for (i, r) in st.tray_item_rects().iter().enumerate() {
        assert!(r.x >= left && r.x + r.w <= st.width, "tray item {i} is on the page");
    }
    // Only the Category button, as the owner asked: its list hangs from that button.
    let cat = st.tray_item_rects()[0];
    st.on_touch(0, cat.x + cat.w * 0.5, cat.y + cat.h * 0.5, 1000, &db);
    st.on_touch(2, cat.x + cat.w * 0.5, cat.y + cat.h * 0.5, 1030, &db);
    assert!(st.cover_menu.is_some() && st.cover_menu.as_ref().unwrap().from == cat, "the list opened from the tray's Category button");
    // Leaving picking gives the whole page back.
    st.cover_menu = None;
    st.clear_title_selection();
    assert!(!st.library_tray_drawn());
    assert_eq!(st.bottom_bar_top(), st.height - st.bot_ins);
}
