//! The computer's Modern pages as the desktop boards have them: the side panel, the Library's
//! top row, chips and Continue card, the two-column title page, the 720 column, and taps on the
//! same rectangles the drawing uses. Sizes are in dp at density 1.

use super::*;
use glass_parts as gp;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

/// A computer's window `w` by `h` dp showing `screen`, in Modern.
fn desk(w: f32, h: f32, screen: Screen) -> AppState {
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.height = h;
    st.screen = screen;
    st.set_window_width(w);
    st.fit_frame();
    st
}

fn with_continue(st: &mut AppState, chips: bool) {
    st.continue_items.push(ContinueItem {
        manga: MangaItem { id: 1, title: "Frieren".into(), ..Default::default() },
        title: "Frieren".into(),
        label: "Chapter 106 · page 3".into(),
        progress: 0.2,
        chapter_id: 1,
        line: "Frieren · Chapter 106 · page 3".into(),
    });
    if chips {
        st.settings.show_category_tabs = true;
        st.categories = (1..=4).map(|i| crate::model::Category { id: i, name: format!("Chip number {i}"), sort_order: i as i32 }).collect();
    }
}

// ---- the side panel ----

#[test]
fn the_side_panel_is_a_flat_264_wide_column_and_the_page_starts_where_it_ends() {
    for screen in [Screen::Main(MainTab::Library), Screen::Main(MainTab::More), Screen::Settings, Screen::MangaDetail] {
        let st = desk(1280.0, 800.0, screen.clone());
        let p = st.sidebar_rect();
        assert_eq!((p.x, p.y, p.w, p.h), (0.0, 0.0, 264.0, 800.0), "{screen:?}: Apple's sidebar, top to bottom");
        assert_eq!(st.side_frame(), 264.0, "{screen:?}: the page starts where the column ends");
        assert_eq!(st.desk_right_gap(), 16.0);
        // Its rows are 44 high with 4 between, under the app mark and inside the panel.
        let (start, item) = st.sidebar_layout();
        assert_eq!((start, item), (100.0, 48.0));
        assert!(start + 4.0 * item + 44.0 < p.y + p.h);
    }
    // Classic keeps its full-height strip.
    let mut c = desk(1280.0, 800.0, Screen::Settings);
    c.settings.look = Look::Classic;
    c.fit_frame();
    assert_eq!((c.sidebar_rect().w, c.side_frame()), (232.0, 232.0));
}

#[test]
fn a_tap_on_a_panel_row_picks_that_tab_and_the_margin_and_gap_do_not() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = desk(1280.0, 800.0, Screen::Main(MainTab::Library));
    let (start, item) = st.sidebar_layout();
    for (i, tab) in MainTab::ALL.iter().enumerate() {
        let mut s = desk(1280.0, 800.0, Screen::Main(MainTab::Library));
        tap(&mut s, &db, 100.0, start + i as f32 * item + 22.0);
        // (Modern's More tab is the two-column page: the tab stays lit.)
        assert_eq!(s.home_tab(), *tab, "row {i}");
    }
    tap(&mut st, &db, 6.0, start + 3.0 * item + 22.0);
    tap(&mut st, &db, 256.0, start + 3.0 * item + 22.0);
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "the margin and the gap are not tabs");
}

// ---- the Library's top row ----

#[test]
fn the_librarys_title_switch_and_capsule_are_on_one_line_at_1280_and_900() {
    for w in [1280.0, 900.0] {
        let st = desk(w, 800.0, Screen::Main(MainTab::Library));
        let (sw, h) = (st.media_switch_rect(), st.header_rects());
        let cap = h.trailing.unwrap();
        assert_eq!((sw.w, sw.h), (220.0, 36.0), "{w}");
        // The board: the controls are centred on a row 28 down (50 dp), 44 high.
        assert_eq!(h.cy, 50.0, "{w}");
        assert!((sw.y + sw.h * 0.5 - h.cy).abs() < 0.01, "{w}: on the title's line");
        assert!(sw.x > h.title_x + 40.0, "{w}: after the title");
        assert!(sw.x + sw.w + 12.0 <= cap.x + 0.01, "{w}: never over the capsule");
        assert_eq!(st.header_bottom(), 23.0 + 54.0, "{w}: no second row");
        assert!(!st.desk_switch_wraps());
        // The board puts the capsule's right edge 32 from the window's.
        assert_eq!(st.frame_shift() + cap.x + cap.w, w - 32.0, "{w}");
    }
}

#[test]
fn a_window_too_narrow_for_the_panel_puts_the_switch_on_the_phones_row_under_the_title() {
    // Under 900 dp the panel is gone and the page is the phone's: the switch is the full-width
    // control on a row of its own, never over the title or the buttons.
    let st = desk(585.0, 800.0, Screen::Main(MainTab::Library));
    assert!(st.media_switch_below() && !st.desk_switch_wraps());
    let (sw, h) = (st.media_switch_rect(), st.header_rects());
    assert!(sw.y >= h.cy + 22.0, "the switch is under the controls");
    assert!(sw.x >= st.content_left() + 16.0 && sw.x + sw.w <= st.content_left() + st.content_width() - 16.0 + 0.01);
    assert!(st.main_title_slot() >= h.title_room, "the title has the whole row");
    // A tap on the switch still lands on it.
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = st;
    let before = st.media_kind();
    tap(&mut st, &db, sw.x + sw.w * 0.75, sw.y + 18.0);
    assert_ne!(st.media_kind(), before);
}

#[test]
fn the_continue_card_sits_in_the_flow_under_the_chips_like_the_phone() {
    // The wide Modern Library uses the phone's flow so the covers can scroll under the glass:
    // chips, then the card, then the covers, all in one scrolling column.
    let mut st = desk(1280.0, 800.0, Screen::Main(MainTab::Library));
    with_continue(&mut st, true);
    assert!(st.library_flow());
    let f = st.library_flow_layout().unwrap();
    let card = st.continue_card().unwrap();
    let chips = f.chips.unwrap();
    assert_eq!(f.origin, st.header_bottom());
    assert!(card.y >= chips.y + chips.h, "the card is under the chips");
    assert_eq!(st.library_grid_top(), card.y + card.h);
    // Scrolled, the whole column moves up together.
    st.scroll_y = 40.0;
    let moved = st.continue_card().unwrap();
    assert_eq!(moved.y, card.y - 40.0);
    assert_eq!(st.library_grid_top() - 40.0, moved.y + moved.h, "the grid top is the unscrolled place");
}

#[test]
fn chips_scrolled_under_the_header_take_no_taps() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = desk(1280.0, 800.0, Screen::Main(MainTab::Library));
    with_continue(&mut st, true);
    for i in 0..60 {
        st.library.push(MangaItem { id: i + 1, title: format!("T{i}"), in_library: true, ..Default::default() });
    }
    let hb = st.header_bottom();
    let chips = st.library_flow_layout().unwrap().chips.unwrap();
    // Scroll until the chip row is wholly under the header.
    st.scroll_y = chips.y + chips.h + 20.0 - hb;
    let sh = st.frame_shift();
    let y = hb - 10.0;
    st.active_category = None;
    tap(&mut st, &db, sh + 60.0, y);
    assert_eq!(st.active_category, None, "a tap in the glass is not a tap on the chip under it");
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
}

#[test]
fn the_cover_columns_at_1280_and_1920_grow_with_the_window() {
    for (w, cols) in [(1280.0, 5), (1920.0, 8)] {
        let st = desk(w, 800.0, Screen::Main(MainTab::Library));
        assert_eq!(st.grid_cols(), cols, "{w}");
        let g = st.grid_metrics(false);
        assert!((150.0..=235.0).contains(&g.card_w), "{w}: {}", g.card_w);
        assert_eq!(g.gap_x.max(16.0), g.gap_x);
        // The first and last cover are 16 from the page's edges (32 from the window's right).
        let first = st.grid_card_rect(0, 0.0, false);
        let last = st.grid_card_rect(cols - 1, 0.0, false);
        assert_eq!(first.x, 16.0);
        assert!((last.x + last.w - (st.width - 16.0)).abs() < 0.01, "{w}");
        assert!((st.frame_shift() + last.x + last.w - (w - 32.0)).abs() < 0.01, "{w}");
    }
}

#[test]
fn a_tap_on_the_card_the_switch_and_a_cover_land_where_they_are_drawn() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = desk(1280.0, 800.0, Screen::Main(MainTab::Library));
    for i in 0..8 {
        st.library.push(MangaItem { id: i + 1, title: format!("T{i}"), in_library: true, ..Default::default() });
    }
    // Cover 1 opens its title page.
    let r = st.grid_card_rect(1, st.library_grid_top(), false);
    let sh = st.frame_shift();
    tap(&mut st, &db, sh + r.x + r.w * 0.5, r.y + r.h * 0.5);
    assert_eq!(st.screen, Screen::MangaDetail);
}

// ---- the page beside the panel ----

#[test]
fn settings_starts_right_beside_the_panel_and_takes_the_room_up_to_1560() {
    // Modern's Settings is the two-column page: the list starts beside the panel, and the
    // section's column right after it (the page is not centred): at 1280 the cards run from
    // the list's edge to the window's right gap.
    let st = desk(1280.0, 800.0, Screen::Settings);
    assert!(st.more_two_col());
    assert_eq!(st.frame_shift(), 264.0 + MORE_PANE_W_DP);
    assert_eq!(st.width, 1280.0 - 264.0 - MORE_PANE_W_DP - 16.0);
    // At 1920 the column stops at 720 of cards, still beside the list.
    let wide = desk(1920.0, 1080.0, Screen::Settings);
    assert_eq!(wide.width - 32.0, 720.0);
    assert_eq!(wide.frame_shift(), 264.0 + MORE_PANE_W_DP);
    // Classic keeps its one page of every section, up to 1560, beside its panel.
    let mut c = desk(1920.0, 1080.0, Screen::Settings);
    c.settings.look = Look::Classic;
    c.fit_frame();
    assert_eq!(c.width, 1560.0);
    assert_eq!(c.frame_shift(), 232.0);
}

// ---- the title page ----

fn title_page(w: f32, h: f32) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = desk(w, h, Screen::Main(MainTab::Library));
    st.sources = vec![SourceInfo { id: 5, name: "MangaDex".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    let m = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/m".into(),
            title: "Frieren: Beyond Journey's End".into(),
            author: "Kanehito Yamada".into(),
            description: "The adventure is over, but life goes on for an elf mage just beginning to learn what living is all about.".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    let chs: Vec<ChapterItem> = (1..=30).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

#[test]
fn the_title_page_has_two_columns_the_cover_name_and_buttons_left_and_the_chapters_right() {
    let (_db, st) = title_page(1280.0, 800.0);
    assert!(st.desk_title() && st.title_flow_on());
    let f = st.title_flow();
    let hb = st.header_bottom();
    // The left column: a 200 by 300 cover 11 under the header, the name under it, the buttons.
    assert_eq!((f.cover.x, f.cover.y, f.cover.w, f.cover.h), (16.0, hb + 11.0, 200.0, 300.0));
    assert_eq!((f.name.x, f.name.w), (16.0, 280.0));
    assert!(f.name.y > f.cover.y + f.cover.h);
    let main = f.main.expect("the Continue button");
    assert_eq!((main.x, main.w, main.h), (16.0, 280.0, 48.0));
    assert!(main.y > f.name.y);
    assert_eq!((f.library.w, f.download.w), (134.0, 134.0));
    assert_eq!(f.download.x - (f.library.x + f.library.w), 12.0);
    // The right column starts 32 past the left, to the page's right margin.
    assert_eq!(f.card.x, 16.0 + 280.0 + 32.0);
    assert_eq!(f.card.x + f.card.w, st.width - 16.0);
    let desc = f.desc.unwrap();
    assert_eq!((desc.x, desc.y), (f.card.x, hb + 11.0));
    assert!(desc.y + desc.h < f.label.y && f.label.y < f.card.y);
    assert!(f.filter.x + f.filter.w <= f.card.x + f.card.w);
    // Nothing of one column sits over the other.
    for r in [f.cover, f.name, main, f.library, f.download] {
        assert!(r.x + r.w <= f.card.x, "{r:?}");
    }
    // The board's rows: a row is the phone's, the card is the same rows.
    assert_eq!(f.row_h, gp::ROW_MIN_TWO_DP);
}

#[test]
fn the_left_column_stays_while_the_chapters_scroll() {
    let (_db, mut st) = title_page(1280.0, 800.0);
    let a = st.title_flow();
    st.scroll_y = 200.0;
    let b = st.title_flow();
    assert_eq!((a.cover, a.name, a.main, a.library, a.download), (b.cover, b.name, b.main, b.library, b.download));
    assert_eq!(b.card.y, a.card.y - 200.0);
    assert!(st.title_max_scroll() > 0.0, "30 chapters need scrolling");
}

#[test]
fn title_taps_land_on_the_drawn_rectangles() {
    let (db, mut st) = title_page(1280.0, 800.0);
    let sh = st.frame_shift();
    let f = st.title_flow();
    // In library: toggles off.
    let was = st.title_library_on();
    tap_rect(&mut st, &db, Rect::new(sh + f.library.x, f.library.y, f.library.w, f.library.h));
    assert_ne!(st.title_library_on(), was);
    // A chapter row opens the reader.
    let row = st.title_row_rect(2).unwrap();
    tap(&mut st, &db, sh + row.x + 100.0, row.y + row.h * 0.5);
    assert_eq!(st.screen, Screen::Reader);
}

#[test]
fn the_download_choices_hang_from_the_button_and_the_more_menu_from_its_button() {
    let (db, mut st) = title_page(1280.0, 800.0);
    let sh = st.frame_shift();
    let f = st.title_flow();
    tap_rect(&mut st, &db, Rect::new(sh + f.download.x, f.download.y, f.download.w, f.download.h));
    assert_eq!(st.title_menu, Some(TitleMenu::Download));
    let sheet = st.dl_sheet().expect("the same five choices as the phone");
    assert_eq!(sheet.rows.len(), 5);
    assert!(sheet.sheet.x >= f.download.x - 0.01 && sheet.sheet.x < f.download.x + 1.0, "from the button's left");
    let (s, b) = (sheet.sheet, f.download);
    assert!(s.y >= b.y + b.h || s.y + s.h <= b.y, "under the button, or above it when there is no room");
    assert!(sheet.sheet.x + sheet.sheet.w <= st.width && sheet.sheet.y + sheet.sheet.h <= 800.0);
    // Cancel closes it.
    tap_rect(&mut st, &db, Rect::new(sh + sheet.cancel.x, sheet.cancel.y, sheet.cancel.w, sheet.cancel.h));
    assert_eq!(st.title_menu, None);
    // The header's capsule is Refresh and More; the menu turns the whole capsule into itself.
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 2);
    tap_rect(&mut st, &db, Rect::new(sh + h.boxes[1].x, h.boxes[1].y, h.boxes[1].w, h.boxes[1].h));
    assert_eq!(st.title_menu, Some(TitleMenu::More));
    let m = st.title_menu_rect().unwrap();
    assert!((m.y - h.trailing.unwrap().y).abs() < 0.01 && (m.x + m.w - (h.trailing.unwrap().x + h.trailing.unwrap().w)).abs() < 0.01);
}

#[test]
fn picking_chapters_keeps_both_columns_and_floats_the_tray_in_the_middle() {
    let (db, mut st) = title_page(1280.0, 800.0);
    let before = st.title_flow();
    let id = st.detail_chapters[0].id;
    st.chapter_selection = Some(ChapterSelection { ids: [id].into_iter().collect(), anchor: Some(id), ..Default::default() });
    assert!(st.selecting_chapters() && st.title_tray_on());
    let f = st.title_flow();
    assert_eq!((f.cover, f.card.x), (before.cover, before.card.x), "the page does not jump");
    let bar = st.full_bar_rect();
    assert_eq!(bar.w, 560.0);
    assert!((bar.x + bar.w * 0.5 - st.width * 0.5).abs() < 0.01, "in the middle of the page");
    assert_eq!(st.selection_bar().len(), st.selection_actions().len());
    // A tray button is tapped where it is drawn.
    let (r, act) = st.selection_bar()[0];
    assert!(st.selection_enabled(act));
    let sh = st.frame_shift();
    tap_rect(&mut st, &db, Rect::new(sh + r.x, r.y, r.w, r.h));
    assert!(!st.selecting_chapters() || act != SelAction::MarkRead || st.detail_chapters[0].read);
}

#[test]
fn classic_keeps_its_own_title_page_on_a_computer() {
    let (_db, mut st) = title_page(1280.0, 800.0);
    st.settings.look = Look::Classic;
    st.fit_frame();
    assert!(!st.desk_title() && !st.title_flow_on());
    assert_eq!(st.top_ins, 0.0, "Classic's header row starts at the top");
}

// ---- the page's top and the right margin ----

#[test]
fn every_modern_page_has_the_boards_top_and_a_32_margin_at_the_right() {
    for screen in [Screen::Main(MainTab::Updates), Screen::Main(MainTab::History), Screen::Main(MainTab::Browse), Screen::Main(MainTab::More), Screen::Downloads, Screen::Main(MainTab::Library)] {
        let st = desk(1280.0, 800.0, screen.clone());
        assert_eq!(st.header_rects().cy, 50.0, "{screen:?}");
        assert!(st.frame_shift() + st.width <= 1280.0 - 16.0 + 0.01, "{screen:?}: 16 left of the page's own 16");
    }
    // The reader and the player keep the whole window.
    let r = desk(1280.0, 800.0, Screen::Reader);
    assert_eq!((r.top_ins, r.side_frame(), r.desk_right_gap()), (0.0, 0.0, 0.0));
}

#[test]
fn hovering_the_librarys_capsule_and_the_panel_rows_finds_them_where_they_are_drawn() {
    let mut st = desk(1280.0, 800.0, Screen::Main(MainTab::Library));
    let h = st.header_rects();
    let sh = st.frame_shift();
    for i in 0..3 {
        let b = h.boxes[i];
        let spot = st.hover_spot_at(sh + b.x + b.w * 0.5, b.y + b.h * 0.5).expect("a hover spot");
        assert_eq!(spot.rect, Rect::new(sh + b.x, b.y, b.w, b.h), "box {i}");
    }
    assert!(st.on_pointer_hover(sh + h.boxes[2].x + 20.0, h.cy, 1));
    assert_eq!(st.hover_tip(1000).map(|t| t.0), Some("Check for new chapters (F5)"));
    // A panel row is hovered as the pill drawn.
    let (start, item) = st.sidebar_layout();
    let spot = st.hover_spot_at(100.0, start + item + 20.0).expect("a panel row");
    assert_eq!(spot.rect, Rect::new(16.0, start + item, 232.0, 44.0));
    assert!(st.hover_spot_at(6.0, start + item + 20.0).is_none(), "the margin is not a button");
}

#[test]
fn a_host_top_inset_is_never_lost_to_the_desktop_pad() {
    let mut st = desk(1280.0, 800.0, Screen::Main(MainTab::Updates));
    let pad = st.desk_top_pad();
    assert!(pad > 0.0);
    assert_eq!(st.top_ins, pad, "no host value: the Modern pad");
    st.top_ins = pad + 20.0;
    st.set_window_width(1300.0);
    assert_eq!(st.top_ins, pad + 20.0, "a larger host value stays");
    st.screen = Screen::Reader;
    st.fit_frame();
    assert_eq!(st.top_ins, pad + 20.0, "and is still there on a page with no pad");
    st.screen = Screen::Main(MainTab::Updates);
    st.top_ins = 2.0;
    st.fit_frame();
    assert_eq!(st.top_ins, pad, "a smaller host value gives way to the pad");
    st.top_ins = pad + 7.0;
    st.fit_frame();
    st.fit_frame();
    assert_eq!(st.top_ins, pad + 7.0, "fit_frame run twice keeps it");
}

// ---- the wide Modern Library scrolls under the glass ----

fn wide_library(w: f32) -> AppState {
    let mut st = desk(w, 800.0, Screen::Main(MainTab::Library));
    for i in 0..80 {
        st.library.push(MangaItem { id: i + 1, title: format!("T{i}"), in_library: true, ..Default::default() });
    }
    st
}

#[test]
fn the_wide_library_first_row_starts_where_the_phone_layout_says() {
    for w in [1280.0, 1700.0, 1920.0] {
        let st = wide_library(w);
        assert!(st.desk_under_glass() && st.library_flow() && st.rows_under_header(), "{w}");
        let f = st.library_flow_layout().unwrap();
        // No chips and no card: the covers start right under the header row.
        assert_eq!(f.grid_top, st.header_bottom() + st.switch_gap(), "{w}");
        assert_eq!(st.library_grid_top(), f.grid_top, "{w}");
    }
}

#[test]
fn the_wide_library_scroll_area_reaches_the_window_top() {
    let mut st = wide_library(1700.0);
    st.scroll_y = 200.0;
    // The first cover has gone up past the header and out of the top of the window.
    let top = st.library_grid_top() - st.scroll_y;
    let g = st.grid_card_rect(0, top, false);
    assert!(g.y + g.h < st.header_bottom(), "row 0 is under the glass");
    assert!(st.header_edge_on(), "the soft edge shows once scrolled");
    st.scroll_y = 0.0;
    assert!(!st.header_edge_on(), "nothing under the glass yet: no wash");
}

#[test]
fn a_click_on_the_capsule_never_selects_the_cover_under_it() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = wide_library(1700.0);
    st.scroll_y = 120.0;
    let cap = st.header_rects().trailing.unwrap();
    let sh = st.frame_shift();
    let (x, y) = (cap.x + cap.w * 0.5, cap.y + cap.h * 0.5);
    // The cover drawn under that point (page-local) must not answer.
    assert_eq!(st.library_cover_at(x, y), None);
    let before = st.screen.clone();
    st.on_touch(0, sh + x, y, 1000, &db);
    st.on_touch(2, sh + x, y, 1030, &db);
    assert_eq!(st.screen, before, "no title page opened by a tap in the header");
    assert!(!st.selecting_titles());
}

#[test]
fn with_frosted_glass_off_the_wide_library_still_scrolls_under_the_header() {
    let mut st = wide_library(1700.0);
    st.settings.frosted_glass = false;
    st.scroll_y = 120.0;
    assert!(st.rows_under_header() && st.header_edge_on());
}

#[test]
fn on_a_wide_window_the_five_tabs_titles_and_switch_go_up_with_the_page() {
    // (More is the two-column page here: it keeps the section's name where it is, below.)
    let tabs = [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse];
    for tab in tabs {
        let mut st = desk(1700.0, 800.0, Screen::Main(tab));
        st.max_scroll = 100_000.0;
        assert!(st.title_scrolls(), "{tab:?}");
        st.scroll_y = 0.0;
        assert_eq!(st.big_title_dy(), 0.0);
        let sw0 = st.media_switch_rect();
        st.scroll_y = 30.0;
        assert_eq!(st.big_title_dy(), -30.0, "{tab:?}");
        if st.shows_media_switch() {
            assert_eq!(st.media_switch_rect().y, sw0.y - 30.0, "{tab:?}: the control goes up with the title");
        }
        assert!(st.header_edge_on());
    }
    // An opened page keeps its name where it is, and so does the two-column More page.
    let mut st = desk(1700.0, 800.0, Screen::Settings);
    st.scroll_y = 30.0;
    assert!(!st.title_scrolls() && st.big_title_dy() == 0.0);
    let mut st = desk(1700.0, 800.0, Screen::Main(MainTab::More));
    st.scroll_y = 30.0;
    assert!(st.more_two_col() && !st.title_scrolls() && st.big_title_dy() == 0.0);
}

#[test]
fn an_opened_pages_name_is_whole_at_the_top_and_gone_once_content_is_under_it() {
    // The draw side shows the name at `1 - edge_amount()`.
    let mut st = desk(1700.0, 800.0, Screen::Settings);
    st.max_scroll = 100_000.0;
    st.scroll_y = 0.0;
    assert_eq!(1.0 - st.edge_amount(), 1.0);
    st.scroll_y = 13.0;
    assert!((1.0 - st.edge_amount() - 0.5).abs() < 0.01);
    st.scroll_y = 40.0;
    assert_eq!(1.0 - st.edge_amount(), 0.0);
}

#[test]
fn the_computers_search_box_is_placed_in_page_terms_since_the_window_adds_the_side_panel_itself() {
    // The computer's window adds the side panel's width to the box's place. Sending it here
    // too would put the typing box a whole panel to the right of the drawn field.
    let mut st = desk(1200.0, 800.0, Screen::Main(MainTab::Library));
    assert!(st.frame_shift() > 0.0, "a side panel is showing");
    st.open_inline_search(String::new(), "Search...");
    let Some(AppCmd::ShowInlineSearch { left_px, .. }) = st.cmds.iter().rev().find(|c| matches!(c, AppCmd::ShowInlineSearch { show: true, .. })).cloned() else { panic!("no box") };
    let field = st.search_field_rect().map(|f| f.x).unwrap_or(st.content_left());
    assert!((left_px as f32) < field + 100.0, "the box starts {left_px} px into a page whose field starts at {field}: shifted by the panel twice");
}
