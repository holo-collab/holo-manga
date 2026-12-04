//! The glass parts on the screens: where the header's controls are and what a tap on them
//! does, the floating bar, glass being on for Modern, and Classic staying as it was.

use super::*;
use glass_parts as gp;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 0, db);
    st.on_touch(2, x, y, 30, db);
}

fn phone(look: Look) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2160.0;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st
}

fn centre(r: Rect) -> (f32, f32) {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

#[test]
fn a_modern_main_header_has_the_title_then_the_controls_in_a_capsule() {
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::Library);
    let d = st.density;
    let h = st.header_rects();
    assert!(h.lead.is_none(), "a tab page has no Back");
    assert_eq!(h.n_boxes, 2, "search, filter: pulling the page down refreshes");
    assert_eq!(h.title_x, 16.0 * d);
    assert_eq!(h.cy, st.top_ins + 27.0 * d, "centred in the 54 dp row under the status bar");
    let t = h.trailing.unwrap();
    assert_eq!((t.h, t.x + t.w), (44.0 * d, st.width - 16.0 * d));
    // On a phone the switch is a full-width segmented control on its own row, 12 under the
    // controls. On the Library it scrolls with the page under a one-row header; on the other
    // tabs it stays, and the page starts 6 under it (the chips' own 6 make 12).
    assert!(st.media_switch_below());
    let sw = st.media_switch_rect();
    assert_eq!((sw.h, sw.x, sw.w), (36.0 * d, 16.0 * d, st.width - 32.0 * d));
    assert!((sw.y - (t.y + t.h + 12.0 * d)).abs() < 0.01);
    assert_eq!(st.header_bottom(), st.top_ins + 54.0 * d, "the Library's header is its title row only");
    st.screen = Screen::Main(MainTab::Updates);
    let usw = st.media_switch_rect();
    assert!((st.header_bottom() - (usw.y + usw.h + 6.0 * d)).abs() < 0.01);
    assert!(st.main_title_slot() > 150.0 * d, "the title has the room the capsule leaves");
    // Tabs without the switch keep the 54 dp header row.
    st.screen = Screen::Main(MainTab::More);
    assert_eq!(st.header_bottom(), st.top_ins + 54.0 * d);
    // On a computer the switch stays in the title row, 12 left of the capsule.
    let mut desk = phone(Look::Modern);
    desk.desktop = true;
    desk.density = 1.0;
    desk.width = 1000.0;
    desk.window_width = 1000.0;
    desk.screen = Screen::Main(MainTab::Library);
    assert!(!desk.media_switch_below());
    let (dsw, dt) = (desk.media_switch_rect(), desk.header_rects().trailing.unwrap());
    assert_eq!(dsw.h, 36.0);
    assert!((dt.x - (dsw.x + dsw.w) - 12.0).abs() < 0.01);
    assert_eq!(desk.header_bottom(), desk.top_ins + 54.0);
}

#[test]
fn a_tap_on_each_header_box_does_that_boxs_job() {
    let db = MangaDb::open_in_memory().unwrap();
    // Library: box 0 is search, box 1 the filter sheet.
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::Library);
    let h = st.header_rects();
    let (x, y) = centre(h.boxes[0]);
    tap(&mut st, &db, x, y);
    assert!(st.search_active, "search opens");
    st.search_active = false;
    let (x, y) = centre(h.boxes[1]);
    tap(&mut st, &db, x, y);
    assert!(st.lib_sheet_open, "the filter sheet opens");
    st.lib_sheet_open = false;
    // Between two boxes of a capsule there is no gap, so every x inside the capsule is a box;
    // outside it (between the switch and the capsule) nothing happens.
    let t = h.trailing.unwrap();
    let (gx, gy) = (t.x - 6.0 * st.density, st.header_rects().cy);
    tap(&mut st, &db, gx, gy);
    assert!(!st.search_active && !st.lib_sheet_open);
}

#[test]
fn back_is_the_round_button_on_an_opened_page() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::More);
    st.push_screen(Screen::Settings);
    let d = st.density;
    let h = st.header_rects();
    let back = h.lead.expect("an opened page has Back");
    assert_eq!((back.w, back.h), (44.0 * d, 44.0 * d));
    assert_eq!(h.title_x, 72.0 * d, "the title follows Back, left aligned");
    assert_eq!(st.back_zone_right(), back.x + back.w + 6.0 * d);
    let (x, y) = centre(back);
    tap(&mut st, &db, x, y);
    assert_eq!(st.screen, Screen::Main(MainTab::More), "Back goes back");
}

#[test]
fn history_clear_is_one_round_trash_button_and_browse_has_a_round_search_and_a_text_capsule() {
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::History);
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 1);
    assert_eq!(h.trailing.unwrap().h, 44.0 * st.density);
    assert_eq!(h.trailing.unwrap().w, 44.0 * st.density, "one action is the same 44 circle as Back");
    assert_eq!(st.header_words(), "");
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Sources;
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 2);
    assert_eq!(h.boxes[0].w, 44.0 * st.density, "a round search button");
    assert!(h.boxes[1].w > 44.0 * st.density, "then the words");
    assert_eq!(st.header_words(), "Languages");
    // The measured width of the words wins over the first guess.
    let guess = h.boxes[1].w;
    st.set_header_words_w(90.0 * st.density);
    assert_eq!(st.header_rects().boxes[1].w, 90.0 * st.density + 32.0 * st.density);
    assert_ne!(guess, st.header_rects().boxes[1].w);
}

#[test]
fn selecting_chapters_uses_the_same_skeleton_with_a_close_and_a_select_all_capsule() {
    let mut st = phone(Look::Modern);
    st.screen = Screen::MangaDetail;
    st.detail_chapters = vec![ChapterItem { id: 1, name: "Ch 1".into(), ..Default::default() }];
    st.select_all_chapters();
    assert!(st.selecting_chapters());
    let (close, all) = st.selection_header_rects();
    let h = st.header_rects();
    assert_eq!(close, h.lead.unwrap());
    assert_eq!(all, h.boxes[0]);
    assert_eq!(st.header_words(), "Select all");
    assert_eq!((close.w, all.h), (44.0 * st.density, 44.0 * st.density));
}

#[test]
fn the_floating_bar_follows_the_glass_geometry_and_a_tap_lands_in_its_column() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::Library);
    let d = st.density;
    let bar = st.nav_bar_rect();
    assert_eq!(bar, gp::tab_bar(st.width, st.height, st.bot_ins, d));
    for (i, tab) in MainTab::ALL.iter().enumerate() {
        st.screen = Screen::Main(MainTab::Library);
        let item = gp::bar_item(bar, i, 5, d);
        let (x, y) = centre(item);
        tap(&mut st, &db, x, y);
        assert_eq!(st.screen, Screen::Main(*tab), "tab {i}");
        // The whole 52-high item answers, to its very edges.
        st.screen = Screen::Main(MainTab::Library);
        tap(&mut st, &db, item.x + 1.0, item.y + 1.0);
        assert_eq!(st.screen, Screen::Main(*tab), "tab {i} corner");
    }
}

#[test]
fn classic_keeps_its_header_bar_and_tap_areas() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = phone(Look::Classic);
    st.screen = Screen::Main(MainTab::Library);
    let d = st.density;
    // The old numbers, unchanged: the header row, the full-width bar, the switch.
    assert_eq!(st.header_bottom(), st.top_ins + 54.0 * d);
    let bar = st.nav_bar_rect();
    assert_eq!((bar.x, bar.w, bar.y), (0.0, st.width, st.height - st.bot_ins - 56.0 * d));
    let sw = st.media_switch_rect();
    assert_eq!((sw.x, sw.y, sw.w, sw.h), (100.0 * d, st.top_ins + 12.0 * d, 108.0 * d, 30.0 * d));
    assert_eq!(ui_parts::HEADER_CONTROL_H_DP, 40.0);
    assert_eq!(st.back_zone_right(), 54.0 * d);
    // The refresh icon is gone from a phone (pulling the page down does that): search and
    // filter each moved one place right.
    let (w, top) = (st.width, st.top_ins);
    tap(&mut st, &db, w - 80.0 * d, top + 27.0 * d);
    assert!(st.search_active);
    st.search_active = false;
    tap(&mut st, &db, w - 28.0 * d, top + 27.0 * d);
    assert!(st.lib_sheet_open);
    // Classic selecting still has its old two rectangles.
    let mut sel = phone(Look::Classic);
    sel.screen = Screen::MangaDetail;
    let (close, all) = sel.selection_header_rects();
    assert_eq!((close.w, close.h), (54.0 * d, 54.0 * d));
    assert_eq!((all.w, all.h), (108.0 * d, 42.0 * d));
}

#[test]
fn measured_descriptions_do_not_pile_up_as_a_window_is_resized() {
    let mut st = phone(Look::Modern);
    for step in 0..200 {
        st.width = 1000.0 + step as f32;
        for row in 0..60 {
            st.set_desc_measured(&format!("row {row}"), st.width - 100.0, 1, 0);
        }
        assert!(st.desc_measured.borrow().len() <= 60, "only the current width's entries are kept (step {step})");
    }
    // The current entries are still found.
    assert_eq!(st.desc_measured("row 7", st.width - 100.0), Some((1, 0)));
    // And a hard cap holds even at one width.
    for i in 0..(ui_more::DESC_CACHE_MAX + 50) {
        st.set_desc_measured(&format!("text {i}"), 300.0, 1, 0);
    }
    assert!(st.desc_measured.borrow().len() <= ui_more::DESC_CACHE_MAX);
}

#[test]
fn glass_is_on_for_a_new_install_and_for_a_user_who_never_touched_it() {
    // A fresh install: on.
    let db = MangaDb::open_in_memory().unwrap();
    assert!(db.load_settings().frosted_glass);
    // An old install that saved the switch as off without ever choosing: on, once.
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = db.load_settings();
    s.frosted_glass = false;
    db.save_settings(&s).unwrap();
    assert!(db.load_settings().frosted_glass, "never touched: turned on");
    // A user who turns it off keeps it off, across restarts and later saves.
    let mut st = AppState::new(3.0);
    st.settings = db.load_settings();
    st.toggle_frosted_glass(&db);
    assert!(!st.settings.frosted_glass);
    let mut back = db.load_settings();
    assert!(!back.frosted_glass, "a choice is kept");
    back.reader_hint_seen = true;
    db.save_settings(&back).unwrap();
    assert!(!db.load_settings().frosted_glass);
    // And on again if they turn it on.
    st.toggle_frosted_glass(&db);
    assert!(db.load_settings().frosted_glass);
}

// ---- Fix round 1: rows on the grid, button heights, one-line descriptions ----

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn a_modern_button_is_36_44_or_48_and_classic_keeps_its_sizes() {
    use ui_parts::{button_h_dp, ButtonSize};
    assert_eq!(
        [ButtonSize::Row, ButtonSize::Standard, ButtonSize::Main].map(|k| button_h_dp(k, true)),
        [36.0, 44.0, 48.0]
    );
    assert_eq!(
        [ButtonSize::Row, ButtonSize::Standard, ButtonSize::Main].map(|k| button_h_dp(k, false)),
        [36.0, 40.0, 54.0]
    );
}

#[test]
fn the_setup_page_buttons_follow_the_main_button_height_per_look() {
    for (look, want) in [(Look::Modern, 48.0), (Look::Classic, 54.0)] {
        for page in [SetupPage::Welcome, SetupPage::Done, SetupPage::Storage] {
            let mut st = phone(look);
            st.settings.setup_done = false;
            st.screen = Screen::Setup(page);
            let d = st.density;
            let l = st.setup_layout();
            assert!(near(l.primary.h, want * d), "{look:?} {page:?}: primary {} vs {}", l.primary.h, want * d);
            if let Some(s) = l.secondary {
                assert!(near(s.h, want * d), "{look:?} {page:?}: secondary");
                assert!(s.y >= l.primary.y + l.primary.h, "the secondary is under the primary");
            }
            if let Some(b) = l.back {
                assert!(near(b.h, want * d) && near(b.w, want * d), "the back button is a square of the same height");
            }
            assert!(l.view_bottom <= l.primary.y, "the page ends above the buttons");
        }
    }
}

#[test]
fn modern_more_rows_stand_on_the_row_grid_and_the_grid_is_what_the_text_width_comes_from() {
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::More);
    let d = st.density;
    let rows = st.more_infos();
    assert!(rows.len() >= 9);
    for info in rows.iter() {
        let g = st.more_row_grid(info);
        let card = st.more_card_rect(info);
        // The icon sits 16 in from the card, the text 12 after the 24 dp icon.
        let lead = g.lead.expect("every More row has an icon");
        assert!(near(lead.x, card.x + 16.0 * d) && near(lead.w, 24.0 * d), "{}: lead", info.title);
        assert!(near(g.text_x, card.x + 52.0 * d), "{}: text at 52", info.title);
        // The end part exists on every row and sits inside the row.
        let end = g.end.expect("every More row has a switch or a chevron");
        assert!(end.x + end.w <= card.x + card.w + 0.01 && end.y >= card.y && end.y + end.h <= card.y + card.h);
        match info.row {
            MoreRow::DownloadedOnly | MoreRow::Incognito => {
                assert!(near(end.w, 51.0 * d) && near(end.h, 31.0 * d), "{}: a 51 by 31 switch", info.title);
                assert!(near(end.x + end.w, card.x + card.w - 16.0 * d), "{}: 16 from the card", info.title);
            }
            _ => {
                assert!(near(end.w, 44.0 * d) && near(end.h, 44.0 * d), "{}: a 44 dp end box", info.title);
                assert!(near(end.x + end.w * 0.5, card.x + card.w - 26.0 * d), "{}: its centre 26 from the edge", info.title);
            }
        }
        // The words stop before the end part, and that room is what descriptions are fitted to.
        assert!(g.text_x + g.text_w <= end.x, "{}: text stops before the end box", info.title);
        assert!(near(st.more_desc_width_px(info.row), g.text_w), "{}: measure and draw use one width", info.title);
    }
}

#[test]
fn the_settings_hub_rows_stand_on_the_row_grid_with_a_chevron_box() {
    let mut st = phone(Look::Modern);
    st.screen = Screen::Settings;
    let d = st.density;
    let hub = st.hub_info();
    for i in 0..SettingsSection::HUB.len() {
        let g = st.hub_row_grid(i);
        let top = st.hub_card_rect(i);
        assert!(near(top.h, hub.tops[i + 1] - hub.tops[i]));
        let end = g.end.expect("a chevron box");
        assert!(near(end.w, 44.0 * d) && near(end.x + end.w * 0.5, top.x + top.w - 26.0 * d));
        assert!(near(g.text_x, top.x + 52.0 * d));
        assert!(near(st.hub_desc_width_px(), g.text_w));
    }
}

#[test]
fn a_settings_page_row_puts_its_switch_16_from_the_card_and_its_words_before_it() {
    use gp::RowEnd;
    let mut st = phone(Look::Modern);
    let d = st.density;
    for (sec, idx, end, want_w) in [
        (SettingsSection::Appearance, 2, RowEnd::Switch, 51.0),
        (SettingsSection::Library, 3, RowEnd::Switch, 51.0),
        (SettingsSection::Library, 0, RowEnd::Glyph, 44.0),
    ] {
        st.screen = Screen::SettingsSub(sec);
        let row = st.settings_row_rect(sec, idx);
        let card = st.card_row_rect(row);
        assert!(near(card.x, 16.0 * d) && near(card.w, st.width - 32.0 * d), "the card is 16 in from each side");
        let g = gp::row_grid(card, gp::RowLead::None, end, d);
        let e = g.end.unwrap();
        assert!(near(e.w, want_w * d));
        assert!(g.text_x + g.text_w <= e.x);
    }
    // The Frosted glass row is one line high and its switch has its own end box.
    st.screen = Screen::SettingsSub(SettingsSection::Appearance);
    let f = st.frosted_row_rect();
    assert!(near(f.h, 60.0 * d), "a name and one grey line is a 60 dp row");
}

#[test]
fn modern_descriptions_are_one_line_unless_the_row_is_marked_two() {
    let mut st = phone(Look::Modern);
    st.screen = Screen::Main(MainTab::More);
    let d = st.density;
    // Whatever the text and the room, no More row grows past 60 dp, and none is measured.
    for info in st.more_infos().iter() {
        assert_eq!(info.lines, 1, "{}", info.title);
        assert_eq!(info.split, 0);
        assert!(near(info.h, 60.0 * d), "{}: {} px", info.title, info.h);
    }
    assert!(st.more_measured(), "no measuring is needed for one-line rows");
    let hub = st.hub_info();
    for i in 0..SettingsSection::HUB.len() {
        assert_eq!(hub.lines[i], (1, 0));
        assert!(near(hub.tops[i + 1] - hub.tops[i], 60.0 * d));
    }
    // The rule: only a row marked two may use a second line.
    assert!(!st.more_row_two(MoreRow::DownloadedOnly));
    assert!(!MoreRow::ALL.iter().any(|r| st.more_row_two(*r)), "none of today's rows must be read in full");
    // Classic still wraps to two lines and grows.
    let mut cl = phone(Look::Classic);
    cl.screen = Screen::Main(MainTab::More);
    cl.set_desc_measured("Show only titles with downloaded chapters", cl.more_desc_width_px(MoreRow::DownloadedOnly), 2, 20);
    assert!(cl.more_infos().iter().any(|i| i.lines == 2), "Classic keeps its two-line rows");
}
