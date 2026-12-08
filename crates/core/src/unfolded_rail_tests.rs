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
    st.set_window_width(690.0 * D);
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
    // The host tells the window's width on every resize and the frame fits on every frame.
    st.set_window_width(690.0 * D);
    st.fit_frame();
    (db, st)
}

#[test]
fn the_tall_fold_gets_the_glass_rail_by_default_and_the_floating_bar_when_the_choice_is_flipped() {
    let (_db, mut st) = fold(Look::Modern, 4);
    assert!(UNFOLDED_RAIL, "B, the rail, is the default");
    assert!(st.use_nav_rail() && st.rail_glass() && st.glass_page() && !st.floating_bar() && !st.unfolded_glass());
    assert!(st.library_flow(), "the Library flows in the room beside the rail");
    // The rail is the computer's frame: the page is laid out in what it leaves and drawn
    // shifted, so the page's own left is 0.
    assert!(st.side_frame() > 0.0 && st.frame_shift() == st.side_frame() && st.content_left() == 0.0);
    assert!((st.width + st.side_frame() - st.window_w()).abs() < 1.0, "the page is the window less the rail");
    st.unfolded_rail = false;
    st.set_window_width(690.0 * D);
    assert!(!st.use_nav_rail() && st.unfolded_glass() && st.floating_bar() && st.glass_page());
    assert_eq!((st.side_frame(), st.content_left(), st.width), (0.0, 0.0, 690.0 * D));
}

#[test]
fn a_short_screen_always_keeps_the_rail_and_classic_and_tablets_keep_it_too() {
    for pref in [true, false] {
        let (_db, mut st) = fold(Look::Modern, 4);
        st.unfolded_rail = pref;
        // Sideways: 830 x 400 dp is a short screen.
        st.set_window_width(830.0 * D);
        st.height = 400.0 * D;
        assert!(st.too_low_for_bar() && st.use_nav_rail(), "rail preferred {pref}: a short screen keeps the rail");
        // Just tall enough for the bar.
        st.height = 500.0 * D;
        assert_eq!(st.use_nav_rail(), pref, "rail preferred {pref}: 500 dp is tall enough for the bar");
        // A tablet and Classic keep the rail.
        st.height = 830.0 * D;
        st.set_window_width(1000.0 * D);
        assert!(st.use_nav_rail());
        st.set_window_width(690.0 * D);
        st.settings.look = Look::Classic;
        st.fit_frame();
        assert_eq!(st.use_nav_rail(), pref, "Classic follows the same preference");
    }
}

/// Every lit rectangle (press and hover) for a point on the page lies inside the room beside the
/// rail, so no light bar starts over the rail.
fn lit_rects_stay_beside_the_rail(st: &AppState, what: &str) {
    let (left, shift) = (st.content_left(), st.frame_shift());
    let mut seen = 0;
    let mut y = st.header_bottom();
    while y < st.height - st.bot_ins {
        let mut x = left + 4.0;
        while x < st.width {
            // The point is in the page's own positions; both lights are in the window's.
            for r in [st.press_target(x, y), st.hover_spot_at(x + shift, y).map(|s| s.rect)].into_iter().flatten() {
                let r = Rect::new(r.x - shift, r.y, r.w, r.h);
                seen += 1;
                assert!(r.x >= left - 1.0 && r.x + r.w <= st.width + 1.0, "{what}: the light for ({x:.0},{y:.0}) is {r:?} but the page is {left:.0}..{:.0}; spots here: {:?}", st.width, st.hover_spots_at_probe(Some((x, y))).iter().filter(|s| s.rect.contains(x, y)).map(|s| s.rect).collect::<Vec<_>>());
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
    // The panel is only as tall as its items (the floating bar's padding above the first and
    // below the last, like that bar turned upright) and sits in the middle of the screen's height.
    let pad = glass_parts::BAR_PAD_DP * D;
    let (first_top, last_bottom) = (start, start + item_h * 5.0);
    assert!((p.y - (first_top - pad)).abs() < 0.5 && (p.y + p.h - (last_bottom + pad)).abs() < 0.5, "the panel hugs the items: panel {}..{}, items {first_top}..{last_bottom}, padding {pad}", p.y, p.y + p.h);
    let safe_mid = (st.top_ins + st.height - st.bot_ins) * 0.5;
    assert!((p.y + p.h * 0.5 - safe_mid).abs() < 1.0, "the panel is in the middle of the screen's height: panel middle {}, screen middle {safe_mid}", p.y + p.h * 0.5);
    assert!(p.h < st.height * 0.6, "not from the top of the screen to the bottom: {} of {}", p.h, st.height);
    assert!(p.x > 0.0 && p.x + p.w < st.side_frame(), "the panel is inset from the strip's edges");
    for (i, tab) in MainTab::ALL.iter().enumerate() {
        let (x, y) = (p.x + p.w * 0.5, start + item_h * (i as f32 + 0.5));
        st.on_touch(0, x, y, 1000, &db);
        st.on_touch(2, x, y, 1030, &db);
        assert_eq!(st.screen, Screen::Main(*tab), "item {i}");
        let hover = st.hover_spot_at(x, y).expect("a hover spot on the item");
        assert!(hover.rect.x >= p.x && hover.rect.y >= p.y && hover.rect.x + hover.rect.w <= p.x + p.w + 0.01 && hover.rect.y + hover.rect.h <= p.y + p.h + 0.01, "{tab:?}: lit inside the panel: {:?}", hover.rect);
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
    let shift = st.frame_shift();
    let bar = st.full_bar_rect();
    assert!(bar.x >= left && bar.x + bar.w <= st.width, "the tray is in the page's room: {bar:?} (page from {left}), drawn {shift} to the right");
    assert!(bar.y + bar.h <= st.height - st.bot_ins + 1.0);
    assert_eq!(st.bottom_bar_top(), bar.y, "the covers' scroll range ends at the tray");
    for (i, r) in st.tray_item_rects().iter().enumerate() {
        assert!(r.x >= left && r.x + r.w <= st.width, "tray item {i} is on the page");
    }
    // Only the Category button, as requested: its list hangs from that button.
    let cat = st.tray_item_rects()[0];
    st.on_touch(0, cat.x + shift + cat.w * 0.5, cat.y + cat.h * 0.5, 1000, &db);
    st.on_touch(2, cat.x + shift + cat.w * 0.5, cat.y + cat.h * 0.5, 1030, &db);
    assert!(st.cover_menu.is_some() && st.cover_menu.as_ref().unwrap().from == cat, "the list opened from the tray's Category button");
    // Leaving picking gives the whole page back.
    st.cover_menu = None;
    st.clear_title_selection();
    assert!(!st.library_tray_drawn());
    assert_eq!(st.bottom_bar_top(), st.height - st.bot_ins);
}

/// Every kind of screen.
fn every_screen() -> Vec<Screen> {
    let mut v = vec![
        Screen::PrivateLibrary,
        Screen::SourceBrowse,
        Screen::GlobalSearch,
        Screen::MangaDetail,
        Screen::Reader,
        Screen::Extensions,
        Screen::Categories,
        Screen::MigrateSource,
        Screen::MigrateSearch,
        Screen::MigrateList,
        Screen::Settings,
        Screen::SettingsSub(SettingsSection::Appearance),
        Screen::SettingsSub(SettingsSection::Player),
        Screen::Player,
        Screen::UpdateErrors,
        Screen::SourceFilters,
        Screen::Languages,
        Screen::BulkMigrate,
        Screen::Downloads,
        Screen::Addons,
        Screen::Translations,
        Screen::TranslationLog,
        Screen::TranslateModels,
        Screen::TranslateLanguages,
    ];
    v.extend(MainTab::ALL.iter().map(|t| Screen::Main(*t)));
    v
}

#[test]
fn at_the_fold_every_page_shows_the_rail_except_the_reader_and_the_player() {
    for screen in every_screen() {
        // The folded phone (390 dp): which pages show the bar there.
        let (_db, mut phone) = fold(Look::Modern, 4);
        phone.set_window_width(390.0 * D);
        phone.fit_frame();
        phone.screen = screen.clone();
        let phone_bar = phone.floating_bar() || phone.subpage_bar();
        assert_eq!(phone.side_frame(), 0.0, "{screen:?}: no rail on a folded phone");
        // The Fold open (691 x 829): the same pages show the rail, in the same place, and never the bar too.
        let (_db, mut st) = fold(Look::Modern, 4);
        st.set_window_width(691.0 * D);
        st.height = 829.0 * D;
        st.screen = screen.clone();
        st.fit_frame();
        let rail = st.side_frame() > 0.0;
        let bar = st.floating_bar() || st.subpage_bar();
        // Reported: the categories and translation pages were not uniform with the downloads page
        // and hid the rail. So every page keeps the rail, as a computer keeps its side panel; only the
        // reader and the player take the whole screen.
        let whole_screen = matches!(screen, Screen::Reader | Screen::Player);
        assert_eq!(rail, !whole_screen, "{screen:?}: the rail on every page but the reader and the player");
        assert!(!phone_bar || rail, "{screen:?}: a page with the bar on a folded phone has the rail");
        assert!(!(rail && bar), "{screen:?}: never both");
        assert!(!bar, "{screen:?}: no bar at the open shape");
        if rail {
            // Settings' sections also leave room for the list of sections (two panes).
            let list = st.pane_left();
            assert!((st.width + st.side_frame() + list - 691.0 * D).abs() < 1.0, "{screen:?}: the page is what the rail (and Settings' list of sections) leaves");
            assert!(st.content_left() == 0.0 && st.frame_shift() == st.side_frame() + list);
            assert_eq!(st.page_bottom(), st.height - st.bot_ins, "{screen:?}: the page runs to the foot, nothing reserved for a bar");
        } else {
            assert_eq!(st.width, 691.0 * D, "{screen:?}: the whole screen");
        }
    }
}

#[test]
fn back_and_tab_changes_keep_the_rails_place_and_the_chosen_item_follows_the_page() {
    let (db, mut st) = fold(Look::Modern, 4);
    let (panel, layout) = (st.rail_panel_rect(), st.sidebar_layout());
    st.switch_main_tab(MainTab::More, &db);
    st.push_screen(Screen::Settings);
    st.push_screen(Screen::SettingsSub(SettingsSection::Appearance));
    st.fit_frame();
    assert_eq!((st.rail_panel_rect(), st.sidebar_layout()), (panel, layout), "the rail is where it was, three pages deep");
    assert_eq!(st.bar_tab(), Some(MainTab::More), "More stays the chosen item");
    // Settings at this width is one page (its list of sections beside the open section), so
    // one Back leaves it.
    st.handle_back(&db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Main(MainTab::More));
    assert_eq!((st.rail_panel_rect(), st.sidebar_layout()), (panel, layout));
    // A tap on the rail's Browse item from a deep page goes to Browse.
    st.push_screen(Screen::Settings);
    st.fit_frame();
    let (x, y) = (panel.x + panel.w * 0.5, layout.0 + layout.1 * 3.5);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse), "the rail works from a page opened from a tab");
    assert!(st.side_frame() > 0.0);
}

#[test]
fn classic_narrow_widths_and_computers_have_no_glass_rail_frame() {
    // Classic has the same rail and frame as Modern.
    let (_db, c) = fold(Look::Classic, 4);
    let (_db, m) = fold(Look::Modern, 4);
    assert_eq!((c.use_nav_rail(), c.rail_on(), c.side_frame()), (m.use_nav_rail(), m.rail_on(), m.side_frame()));
    // Under 580 dp, Modern has the bar.
    let (_db, mut st) = fold(Look::Modern, 4);
    st.set_window_width(579.0 * D);
    st.fit_frame();
    assert!(st.side_frame() == 0.0 && st.floating_bar() && st.width == 579.0 * D);
    // A computer is unchanged: its window width gives the 232 panel only from 900 dp.
    let (_db, mut st) = fold(Look::Modern, 4);
    st.desktop = true;
    st.density = 1.0;
    st.set_window_width(1400.0);
    st.fit_frame();
    assert_eq!(st.side_frame(), 264.0, "the computer's own frame, as before");
    assert!(!st.rail_on() && !st.rail_glass());
}

#[test]
fn wide_touch_is_the_modern_phone_with_the_rail_and_560_dp_of_room() {
    let (_db, mut st) = fold(Look::Modern, 2);
    assert!(st.wide_touch(), "the Fold open: {} dp of room", st.content_width() / D);
    st.set_window_width(1000.0 * D);
    st.fit_frame();
    assert!(st.wide_touch(), "a tablet");
    // A folded phone has no rail.
    st.set_window_width(390.0 * D);
    st.fit_frame();
    assert!(!st.wide_touch());
    // Classic too.
    let (_db, st) = fold(Look::Classic, 2);
    assert!(st.wide_touch());
    // A computer never.
    let (_db, mut st) = fold(Look::Modern, 2);
    st.desktop = true;
    assert!(!st.wide_touch());
}

#[test]
fn on_a_short_screen_the_rails_panel_takes_the_height_there_is_with_8_dp_from_the_safe_edges() {
    let (_db, mut st) = fold(Look::Modern, 4);
    st.set_window_width(830.0 * D);
    for h in [300.0, 280.0, 250.0] {
        st.height = h * D;
        let (p, (start, item_h)) = (st.rail_panel_rect(), st.sidebar_layout());
        assert!((p.y - (st.top_ins + 8.0 * D)).abs() < 0.5 && (p.y + p.h - (st.height - st.bot_ins - 8.0 * D)).abs() < 0.5, "{h} dp: the panel takes the height there is: {p:?}");
        assert!(start >= p.y && start + item_h * 5.0 <= p.y + p.h + 0.5, "{h} dp: all five items inside the panel, nothing cut");
    }
}
