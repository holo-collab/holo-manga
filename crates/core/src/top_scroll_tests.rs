//! The top of the glass phone's tab pages scrolls away with the page: the big title, the
//! Manga | Anime control, the chips and the notes. The small header takes over once the big
//! title has gone. No Incognito note. On a window under 760 dp tall the gaps are tighter and
//! the controls keep their heights.

use super::*;

const W: f32 = 1080.0;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 0, db);
    st.on_touch(2, x, y, 30, db);
}

/// A phone `h_dp` dp tall, on `screen`, in Modern, with `n` titles in the library.
fn phone_on(screen: Screen, h_dp: f32, n: usize) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..n {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, unread_count: 3, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (1..=3).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Ch {c}"), chapter_number: c as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = h_dp * 3.0;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = screen;
    st.private_unlocked = true;
    st.cmds.clear();
    (db, st)
}

fn library(h_dp: f32) -> (MangaDb, AppState) {
    phone_on(Screen::Main(MainTab::Library), h_dp, 12)
}

/// A library with a category (so chips show), a Continue card and Downloaded only on.
fn full_library(h_dp: f32) -> (MangaDb, AppState) {
    let (db, mut st) = library(h_dp);
    st.categories = vec![Category { id: 1, name: "Reading".into(), ..Default::default() }];
    st.settings.show_category_tabs = true;
    st.settings.downloaded_only = true;
    let m = st.library[0].clone();
    st.continue_items = vec![ContinueItem { manga: m, title: "Title 0".into(), label: "Ch 2 · page 3".into(), progress: 0.3, chapter_id: 1, line: "Title 0 · Ch 2".into() }];
    (db, st)
}

fn scroll_to(st: &mut AppState, dp: f32) {
    st.max_scroll = 100_000.0;
    st.scroll_y = dp * st.density;
}

// ---- no Incognito note ----

#[test]
fn the_notes_never_include_incognito() {
    let (_db, mut st) = library(844.0);
    st.settings.incognito_mode = true;
    assert!(st.library_notes().is_empty(), "Incognito hides no titles and More shows the switch: no note, got {:?}", st.library_notes());
    st.settings.downloaded_only = true;
    st.library_filter.unread_only = true;
    assert_eq!(st.library_notes(), vec![LibNote::Filters, LibNote::DownloadedOnly], "only what hides titles");
    st.settings.incognito_mode = false;
    assert_eq!(st.library_notes(), vec![LibNote::Filters, LibNote::DownloadedOnly]);
}

// ---- the top block moves with the scroll ----

#[test]
fn the_librarys_top_block_moves_with_the_page_and_its_taps_follow() {
    let (db, mut st) = full_library(844.0);
    let d = st.density;
    let f0 = st.library_flow_layout().unwrap();
    scroll_to(&mut st, 6.0);
    let f1 = st.library_flow_layout().unwrap();
    let s = 6.0 * d;
    assert_eq!(f1.switch.unwrap().y, f0.switch.unwrap().y - s);
    assert_eq!(f1.chips.unwrap().y, f0.chips.unwrap().y - s);
    assert_eq!(f1.notes[0].unwrap().1.y, f0.notes[0].unwrap().1.y - s);
    assert_eq!(f1.continue_card.unwrap().y, f0.continue_card.unwrap().y - s);
    // A tap on the Anime half of the switch, where it is now, switches.
    let sw = f1.switch.unwrap();
    assert!(sw.y + sw.h > st.header_bottom(), "still on show");
    assert_eq!(st.media_kind(), MediaKind::Manga);
    tap(&mut st, &db, sw.x + sw.w * 0.75, sw.y + sw.h * 0.5);
    assert_eq!(st.media_kind(), MediaKind::Anime, "the tap followed the switch up the page");
}

#[test]
fn a_tab_pages_switch_moves_with_the_page_and_taps_where_it_is() {
    for screen in [Screen::Main(MainTab::Updates), Screen::Main(MainTab::History), Screen::Main(MainTab::Browse), Screen::PrivateLibrary] {
        let (db, mut st) = phone_on(screen.clone(), 844.0, 3);
        let d = st.density;
        let top0 = st.page_top();
        let sw0 = st.media_switch_rect();
        assert!(sw0.y >= st.header_bottom(), "{screen:?}: the control is under the header row, not in it");
        scroll_to(&mut st, 6.0);
        let sw1 = st.media_switch_rect();
        assert_eq!(sw1.y, sw0.y - 6.0 * d, "{screen:?}: it went up with the page");
        assert_eq!(st.page_top(), top0, "{screen:?}: where the page starts at the top does not move");
        assert_eq!(st.header_bottom(), st.top_ins + 54.0 * d, "{screen:?}: the header is one row");
        assert_eq!(st.media_kind(), MediaKind::Manga);
        tap(&mut st, &db, sw1.x + sw1.w * 0.75, sw1.y + sw1.h * 0.5);
        assert_eq!(st.media_kind(), MediaKind::Anime, "{screen:?}: the tap followed the control");
    }
}

#[test]
fn a_tab_pages_first_content_starts_where_the_page_top_says() {
    let (_db, st) = phone_on(Screen::Main(MainTab::Browse), 844.0, 3);
    let d = st.density;
    assert_eq!(st.page_top(), st.header_bottom() + (7.0 + 36.0 + 6.0) * d, "the old media row, now part of the page");
    assert_eq!(st.sources_list_top(), st.page_top());
}

// ---- the big title is page content ----

#[test]
fn the_big_title_goes_up_with_the_page_on_the_five_tabs() {
    for screen in [Screen::Main(MainTab::Library), Screen::Main(MainTab::Updates), Screen::Main(MainTab::History), Screen::Main(MainTab::Browse), Screen::PrivateLibrary] {
        let (_db, mut st) = phone_on(screen.clone(), 844.0, 12);
        let d = st.density;
        st.max_scroll = 100_000.0;
        st.scroll_y = 0.0;
        assert!(!st.top_scrolled() && !st.header_edge_on(), "{screen:?}: at the top nothing is under the header");
        assert_eq!(st.big_title_dy(), 0.0);
        for dp in [5.0, 25.9, 26.0, 80.0, 300.0] {
            st.scroll_y = dp * d;
            assert_eq!(st.big_title_dy(), -dp * d, "{screen:?}: the title is at the page's place at {dp} dp");
            assert!(st.header_edge_on(), "{screen:?}");
        }
        st.scroll_y = 8.0 * d;
        assert!(!st.top_scrolled(), "{screen:?}: the control's gap above it");
        st.scroll_y = 8.1 * d;
        assert!(st.top_scrolled(), "{screen:?}");
    }
    // Classic keeps its fixed top.
    let (_db, mut st) = library(844.0);
    st.settings.look = Look::Classic;
    scroll_to(&mut st, 200.0);
    assert!(!st.top_scrolled() && st.big_title_dy() == 0.0 && !st.header_edge_on());
}

#[test]
fn the_headers_fade_comes_in_over_the_first_26_dp_of_scroll() {
    let (_db, mut st) = phone_on(Screen::Main(MainTab::Library), 844.0, 12);
    let d = st.density;
    st.max_scroll = 100_000.0;
    st.scroll_y = 0.0;
    assert_eq!(st.edge_amount(), 0.0);
    let mut last = 0.0;
    for dp in 1..=40 {
        st.scroll_y = dp as f32 * d;
        let a = st.edge_amount();
        assert!(a >= last, "{dp} dp: one way only");
        last = a;
    }
    st.scroll_y = 13.0 * d;
    assert!((st.edge_amount() - 0.5).abs() < 0.01);
    st.scroll_y = 26.0 * d;
    assert_eq!(st.edge_amount(), 1.0);
    st.scroll_y = 500.0 * d;
    assert_eq!(st.edge_amount(), 1.0);
}

// ---- the control fades as it goes up ----

#[test]
fn the_control_fades_out_and_the_title_does_not_fade_at_all() {
    for screen in [Screen::Main(MainTab::Library), Screen::Main(MainTab::Updates), Screen::Main(MainTab::History), Screen::Main(MainTab::Browse), Screen::PrivateLibrary] {
        let (_db, mut st) = phone_on(screen.clone(), 844.0, 12);
        let d = st.density;
        st.max_scroll = 100_000.0;
        st.scroll_y = 0.0;
        let f = st.top_fade();
        assert_eq!((f.big, f.small, f.switch), (1.0, 0.0, 1.0), "{screen:?}: at rest only the big title and the control show");
        let mut last = st.top_fade();
        for dp in 1..=30 {
            st.scroll_y = dp as f32 * d;
            let f = st.top_fade();
            assert!(f.switch <= last.switch, "{screen:?}: {dp} dp moves one way only");
            assert_eq!((f.big, f.small), (1.0, 0.0), "{screen:?}: the title has no fade and there is no small one");
            if st.top_scrolled() {
                assert!(f.switch < 0.9, "{screen:?}: control at {dp} dp is {}", f.switch);
            }
            last = f;
        }
        st.scroll_y = 26.0 * d;
        assert_eq!(st.top_fade().switch, 0.0, "{screen:?}: the control has gone");
    }
}

#[test]
fn classic_and_pages_with_a_fixed_top_have_no_fade() {
    let (_db, mut st) = library(844.0);
    st.settings.look = Look::Classic;
    scroll_to(&mut st, 200.0);
    let f = st.top_fade();
    assert_eq!((f.big, f.small, f.switch), (1.0, 0.0, 1.0));
}

// ---- More scrolls its big title away too ----

#[test]
fn more_scrolls_its_title_away_under_the_same_fade() {
    let (_db, mut st) = phone_on(Screen::Main(MainTab::More), 844.0, 3);
    let d = st.density;
    st.max_scroll = 100_000.0;
    assert!(st.title_scrolls());
    assert_eq!(st.page_top(), st.header_bottom(), "no control row on More");
    st.scroll_y = 0.0;
    assert!(!st.top_scrolled());
    assert_eq!(st.big_title_dy(), 0.0);
    st.scroll_y = 10.0 * d;
    assert!(st.top_scrolled(), "the fade comes on with the first rows passing under");
    assert_eq!(st.big_title_dy(), -10.0 * d, "the big title goes up with the page");
    st.scroll_y = 200.0 * d;
    assert_eq!(st.big_title_dy(), -200.0 * d);
    // Classic keeps More as it was.
    let (_db, mut c) = phone_on(Screen::Main(MainTab::More), 844.0, 3);
    c.settings.look = Look::Classic;
    assert!(!c.title_scrolls());
}

// ---- a faded control takes no taps ----

#[test]
fn the_faded_switch_lets_taps_through_on_the_library() {
    let (db, mut st) = full_library(844.0);
    let d = st.density;
    scroll_to(&mut st, 25.0);
    assert!(st.top_fade().switch < 0.01, "the control is gone from the page");
    let sw = st.library_flow_layout().unwrap().switch.unwrap();
    let (x, y) = (sw.x + sw.w * 0.75, sw.y + sw.h - 2.0 * d);
    assert!(y > st.header_bottom(), "the band is under the header, on show as blank page");
    assert!(!st.media_switch_tappable());
    tap(&mut st, &db, x, y);
    assert_eq!(st.media_kind(), MediaKind::Manga, "a tap on the blank band does not switch");
}

#[test]
fn the_faded_switch_lets_taps_through_on_the_other_tab_pages() {
    for screen in [Screen::Main(MainTab::Updates), Screen::Main(MainTab::History), Screen::Main(MainTab::Browse), Screen::PrivateLibrary] {
        let (db, mut st) = phone_on(screen.clone(), 844.0, 3);
        let d = st.density;
        scroll_to(&mut st, 25.0);
        let sw = st.media_switch_rect();
        let (x, y) = (sw.x + sw.w * 0.75, sw.y + sw.h - 2.0 * d);
        assert!(y > st.header_bottom(), "{screen:?}: the band is still under the header");
        tap(&mut st, &db, x, y);
        assert_eq!(st.media_kind(), MediaKind::Manga, "{screen:?}: a faded control takes no taps");
    }
}

#[test]
fn a_solid_switch_still_takes_taps_and_the_edge_is_where_it_is_faint() {
    let (_db, mut st) = full_library(844.0);
    scroll_to(&mut st, 0.0);
    assert!(st.media_switch_tappable());
    scroll_to(&mut st, 6.0);
    assert!(st.media_switch_tappable(), "mostly solid at 6 dp");
    scroll_to(&mut st, 14.0);
    assert!(!st.media_switch_tappable(), "mostly gone at 14 dp");
}

#[test]
fn a_chip_strip_drag_cannot_start_on_chips_hidden_under_the_header() {
    let (db, mut st) = full_library(844.0);
    let d = st.density;
    st.cat_total_w = 3000.0 * d;
    scroll_to(&mut st, 64.0);
    let strip = st.cat_strip_rect();
    let hb = st.header_bottom();
    assert!(strip.y < hb - 4.0 * d && strip.y + strip.h > hb + 4.0 * d, "the strip is half under the header: {strip:?} vs {hb}");
    // Down on the hidden part: no strip drag.
    st.on_touch(0, strip.x + 200.0, hb - 4.0 * d, 0, &db);
    assert!(st.cat_drag_start.is_none(), "chips under the header take no drag");
    st.on_touch(2, strip.x + 200.0, hb - 4.0 * d, 30, &db);
    // Down on the part that shows: it does.
    st.on_touch(0, strip.x + 200.0, hb + 4.0 * d, 100, &db);
    assert!(st.cat_drag_start.is_some(), "the visible part still slides");
}

// ---- the bar comes back when the page jumps to the top ----

#[test]
fn tapping_a_chip_or_a_note_at_a_scrolled_top_brings_the_tab_bar_back() {
    for via_note in [false, true] {
        let (db, mut st) = full_library(844.0);
        let d = st.density;
        scroll_to(&mut st, 30.0);
        st.track_bar_scroll();
        // Move down a little more so the bar shrinks.
        st.scroll_y += 6.0 * d;
        st.track_bar_scroll();
        assert!(st.library_scrolled(), "past the header");
        assert!(st.bar_is_mini(), "the bar is shrunk while scrolling down");
        let f = st.library_flow_layout().unwrap();
        let r = if via_note {
            let (_, r) = f.notes.iter().flatten().next().copied().expect("a note is showing");
            st.library_note_action_rect(r)
        } else {
            let c = f.chips.expect("chips are showing");
            // The second chip: not the one already chosen.
            Rect::new(c.x + 130.0 * d, c.y, 40.0 * d, c.h)
        };
        assert!(r.y > st.header_bottom(), "the target is on show");
        tap(&mut st, &db, r.x + r.w * 0.5, r.y + r.h * 0.5);
        assert_eq!(st.scroll_y, 0.0, "the page jumped to its top (note {via_note})");
        assert!(!st.bar_is_mini(), "the bar must be back at the top (note {via_note})");
    }
}

// ---- a computer's window: what cannot be seen cannot be clicked ----

fn wide_on(tab: MainTab) -> (MangaDb, AppState) {
    let (db, mut st) = super::desk_room_tests::room(1400.0, Look::Modern, Screen::Main(tab));
    st.max_scroll = 100_000.0;
    (db, st)
}

#[test]
fn on_a_wide_window_the_faded_manga_anime_control_takes_no_clicks_and_no_light() {
    for tab in [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse] {
        let (db, mut st) = wide_on(tab);
        if !st.shows_media_switch() {
            continue;
        }
        let before = st.media_kind();
        {
            // Sanity: at rest a click on the right half does change it.
            let (sw, sh) = (st.media_switch_rect(), st.frame_shift());
            tap(&mut st, &db, sh + sw.x + sw.w * 0.9, sw.y + sw.h * 0.5);
            assert_ne!(st.media_kind(), before, "{tab:?}: at rest the control works");
            tap(&mut st, &db, sh + sw.x + sw.w * 0.1, sw.y + sw.h * 0.5);
            assert_eq!(st.media_kind(), before);
        }
        st.scroll_y = 40.0 * st.density;
        assert_eq!(st.top_fade().switch, 0.0, "{tab:?}: the control has faded away");
        // Where the control is now (it has gone up with the page): its right half, on the strip.
        let sw = st.media_switch_rect();
        let (x, y) = (sw.x + sw.w * 0.9, (sw.y + sw.h * 0.5).max(4.0));
        assert!(sw.contains(x, y), "{tab:?}: the point is on the control's box ({sw:?})");
        assert!(st.hover_spots().iter().all(|h| !h.rect.contains(x, y) || h.rect.w > sw.w), "{tab:?}: the faded control is lit by the mouse");
        let sh = st.frame_shift();
        tap(&mut st, &db, sh + x, y);
        assert_eq!(st.media_kind(), before, "{tab:?}: a click on the faded control changed Manga/Anime");
    }
}

// ---- the mouse wheel over the category chips ----

fn wide_chips() -> (MangaDb, AppState) {
    let (db, mut st) = wide_on(MainTab::Library);
    st.categories = vec![Category { id: 1, name: "Reading".into(), ..Default::default() }];
    st.settings.show_category_tabs = true;
    st.cat_total_w = 3000.0;
    st.max_scroll = 100_000.0;
    (db, st)
}

/// The window turns a wheel into a press, moves and a release at the pointer.
fn wheel_drag(st: &mut AppState, db: &MangaDb, x: f32, y: f32, dx: f32, dy: f32) {
    st.on_touch(0, x, y, 0, db);
    for i in 1..=5 {
        let f = i as f32 / 5.0;
        st.on_touch(1, x + dx * f, y + dy * f, 10 * i as u64, db);
    }
    st.on_touch(2, x + dx, y + dy, 80, db);
}

#[test]
fn a_vertical_wheel_over_the_chips_scrolls_the_page_and_a_sideways_one_slides_the_chips() {
    let (db, mut st) = wide_chips();
    let (strip, sh) = (st.cat_strip_rect(), st.frame_shift());
    let (x, y) = (sh + strip.x + 200.0, strip.y + strip.h * 0.5);
    assert!(st.cat_strip_hit(x - sh, y), "the pointer is on the chips");
    wheel_drag(&mut st, &db, x, y, 0.0, -120.0);
    assert!(st.scroll_y > 0.0, "a vertical wheel over the chips scrolls the page ({})", st.scroll_y);
    assert_eq!(st.cat_scroll, 0.0, "and does not slide the chips");
    st.scroll_y = 0.0;
    let (strip, sh) = (st.cat_strip_rect(), st.frame_shift());
    let (x, y) = (sh + strip.x + 200.0, strip.y + strip.h * 0.5);
    wheel_drag(&mut st, &db, x, y, -150.0, 0.0);
    assert!(st.cat_scroll > 0.0, "a sideways wheel slides the chips");
    assert_eq!(st.scroll_y, 0.0, "and does not scroll the page");
}

#[test]
fn chips_that_all_fit_never_take_a_gesture() {
    let (db, mut st) = wide_chips();
    st.cat_total_w = 10.0;
    let (strip, sh) = (st.cat_strip_rect(), st.frame_shift());
    wheel_drag(&mut st, &db, sh + strip.x + 50.0, strip.y + strip.h * 0.5, -150.0, 0.0);
    assert_eq!(st.cat_scroll, 0.0);
}

// ---- short screens ----

#[test]
fn the_gaps_are_tighter_under_760_dp_and_the_same_from_760() {
    let gaps = |h: f32| {
        let (_db, st) = full_library(h);
        let d = st.density;
        let f = st.library_flow_layout().unwrap();
        let (sw, ch, note, card) = (f.switch.unwrap(), f.chips.unwrap(), f.notes[0].unwrap().1, f.continue_card.unwrap());
        (
            (sw.y - st.header_bottom()) / d,
            (ch.y - (sw.y + sw.h)) / d,
            (note.y - (ch.y + ch.h)) / d,
            (card.y - (note.y + note.h)) / d,
            (f.grid_top - (card.y + card.h)) / d,
        )
    };
    let tall = gaps(844.0);
    assert_eq!(tall, (7.0, 12.0, 12.0, 16.0, 0.0), "the boards' gaps");
    assert_eq!(gaps(760.0), tall, "760 is not short");
    let short = gaps(720.0);
    assert_eq!(short, (3.0, 8.0, 8.0, 12.0, 0.0), "each gap gives up 4 dp: 12 becomes 8");
    // The first content (the grid's top) is higher by the sum.
    let top = |h: f32| {
        let (_db, st) = full_library(h);
        st.library_flow_layout().unwrap().grid_top - st.header_bottom()
    };
    let saved = (top(844.0) - top(720.0)) / 3.0;
    assert!((saved - 16.0).abs() < 0.01, "about 16 dp in all, got {saved}");
}

#[test]
fn control_heights_do_not_change_with_the_screen() {
    let size = |h: f32| {
        let (_db, st) = full_library(h);
        let f = st.library_flow_layout().unwrap();
        (f.switch.unwrap().h, f.chips.unwrap().h, f.notes[0].unwrap().1.h, f.continue_card.unwrap().h, st.header_rects().trailing.unwrap().h, st.header_rects().boxes[0].h)
    };
    assert_eq!(size(720.0), size(844.0));
    assert_eq!(size(720.0).0, 36.0 * 3.0);
}

#[test]
fn the_other_tab_pages_tighten_their_two_gaps_too() {
    for screen in [Screen::Main(MainTab::Updates), Screen::Main(MainTab::History), Screen::Main(MainTab::Browse), Screen::PrivateLibrary] {
        let at = |h: f32| {
            let (_db, st) = phone_on(screen.clone(), h, 3);
            let d = st.density;
            let sw = st.media_switch_rect();
            ((sw.y - st.header_bottom()) / d, (st.page_top() - (sw.y + sw.h)) / d, sw.h / d)
        };
        assert_eq!(at(844.0), (7.0, 6.0, 36.0), "{screen:?}");
        assert_eq!(at(760.0), (7.0, 6.0, 36.0), "{screen:?}");
        assert_eq!(at(720.0), (3.0, 2.0, 36.0), "{screen:?}: 4 dp off above and below, the control as tall");
    }
}

#[test]
fn a_short_desktop_window_has_a_tighter_chip_strip_too() {
    let desk = |h: f32| {
        let (_db, mut st) = library(844.0);
        st.desktop = true;
        st.density = 1.0;
        st.width = 1280.0;
        st.height = h;
        st.top_ins = 0.0;
        st.bot_ins = 0.0;
        st
    };
    // 11 under the header, the 36 high chips, 4 more.
    assert_eq!(desk(900.0).cat_strip_h(), 51.0);
    assert_eq!(desk(759.0).cat_strip_h(), 43.0, "4 above and below the chips, which stay 36 high");
    assert!(desk(759.0).short_screen() && !desk(760.0).short_screen());
}

#[test]
fn chips_scrolled_under_the_header_light_only_where_they_show() {
    let (_db, mut st) = wide_on(MainTab::Library);
    st.categories = vec![Category { id: 1, name: "Reading".into(), ..Default::default() }];
    st.settings.show_category_tabs = true;
    let d = st.density;
    let hb = st.header_bottom();
    // Where the drawing leaves the chips: in a row at the strip, the second one is lit.
    let mut seen = 0;
    for dp in [0.0, 20.0, 40.0, 60.0, 90.0, 140.0] {
        st.scroll_y = dp * d;
        let Some(c) = st.library_flow_layout().and_then(|f| f.chips) else { continue };
        st.cat_tab_hits = (0..4).map(|i| Rect::new(c.x + i as f32 * 120.0 * d, c.y, 110.0 * d, c.h)).collect();
        for s in st.hover_spots() {
            if st.cat_tab_hits.iter().any(|h| h.x == s.rect.x) {
                seen += 1;
                assert!(s.rect.y >= hb - 0.01, "scroll {dp}: a chip lights at y {} above the header's edge {hb}", s.rect.y);
            }
        }
    }
    assert!(seen > 0, "the chips light when they are on show");
}
