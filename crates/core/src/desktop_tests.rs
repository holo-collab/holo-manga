//! The desktop window's layout: the same screens, shaped for a wide window and a mouse.

use super::*;

fn library(desktop: bool, width_pts: f32) -> AppState {
    let mut st = AppState::new(1.5);
    st.desktop = desktop;
    st.width = width_pts * 1.5;
    st.height = 820.0 * 1.5;
    if desktop {
        // The window's width, as the host tells it: the computer layout frames the page beside
        // the panel (Classic has the same layout as Modern, see classic_desk_tests).
        st.set_window_width(width_pts * 1.5);
        st.settings.look = Look::Modern;
    }
    st
}

#[test]
fn desktop_covers_are_140_to_160_points_wide_so_a_wider_window_shows_more() {
    let cols = |look: Look, win: f32| {
        let mut st = library(true, win);
        st.settings.look = look;
        st.fit_frame();
        st.grid_cols()
    };
    // Beside the 264 point panel, 16 point margins and gaps: 3, 5, 8 and 9 across at four sizes,
    // in Classic too (a computer window has one layout; Classic only draws it its own way).
    for (win, want) in [(900.0, 3), (1280.0, 5), (1920.0, 8), (2560.0, 9)] {
        for look in [Look::Modern, Look::Classic] {
            assert_eq!(cols(look, win), want, "{look:?} {win}");
        }
        let mut st = library(true, win);
        st.settings.look = Look::Modern;
        st.fit_frame();
        let g = st.grid_metrics(false);
        let w = g.card_w / 1.5;
        // At least 140; a row with room left makes the covers wider, never the gap.
        assert!((140.0..=250.0).contains(&w), "{win}: a cover {w} wide");
    }
    // A window too narrow for the panel keeps what it can; the phone is its own.
    assert_eq!(cols(Look::Classic, 500.0), 3, "a narrow window still fits what it can");
}

#[test]
fn the_phone_keeps_its_own_column_setting() {
    let st = library(false, 1280.0);
    assert_eq!(st.grid_cols(), (st.settings.library_columns.clamp(2, 5) as usize + 2).min(6));
}

#[test]
fn a_wide_desktop_window_has_the_labelled_sidebar_and_a_narrower_one_the_rail() {
    // The labelled side panel is the page's frame (264 wide), whichever look is chosen.
    for look in [Look::Modern, Look::Classic] {
        let mut st = library(true, 1280.0);
        st.settings.look = look;
        assert_eq!(st.side_frame(), 264.0 * 1.5, "{look:?}");
        assert_eq!(st.nav_rail_width(), 0.0, "{look:?}: the panel is the frame, not a rail");
    }
    for look in [Look::Modern, Look::Classic] {
        let mut st = library(true, 800.0);
        st.settings.look = look;
        // Too narrow for labels beside icons: both looks have the phone's layout.
        assert_eq!(st.nav_rail_width(), 0.0, "{look:?}");
    }
    { let (mut a, mut b) = (library(false, 1280.0), library(false, 1280.0)); a.settings.look = Look::Modern; b.settings.look = Look::Classic; assert_eq!(a.nav_rail_width(), b.nav_rail_width(), "the wide touch screen has the same rail in both looks"); }
}

#[test]
fn the_sidebar_lists_its_tabs_from_the_top_of_the_panel() {
    let (start, item) = library(true, 1280.0).nav_rail_layout();
    assert_eq!((start, item), (20.0 * 1.5, 48.0 * 1.5));
}

#[test]
fn desktop_covers_sit_on_the_boards_grid_with_room_for_two_title_lines() {
    let mut st = library(true, 1280.0);
    st.settings.look = Look::Modern;
    st.fit_frame();
    let g = st.grid_metrics(true);
    // 1000 points beside the panel less 2 * 16 margin: five covers (the least width is 150 here) with 16 points between,
    // 2:3, the name 6 under the cover in a box 34 high, 20 between the rows.
    assert!((g.card_w - (968.0 - 4.0 * 16.0) / 5.0 * 1.5).abs() < 0.01, "{}", g.card_w / 1.5);
    assert!((g.cover_h - g.card_w * 1.5).abs() < 0.01);
    assert_eq!((g.pad, g.gap_y, g.below), (16.0 * 1.5, 20.0 * 1.5, 40.0 * 1.5), "titles go under the cover");
    let r = st.grid_card_rect(6, 100.0, true);
    // The page is drawn in its own frame, 16 in from the panel's gap.
    let want_x = 16.0 * 1.5 + g.card_w + g.gap_x;
    assert!((r.x - want_x).abs() < 0.01, "second column");
    assert!((r.y - (100.0 + 16.0 * 1.5 + g.cover_h + g.below + 20.0 * 1.5)).abs() < 0.01, "second row");
    // Classic in a computer window has the very same grid ...
    let modern = st.grid_metrics(true);
    st.settings.look = Look::Classic;
    let classic = st.grid_metrics(true);
    assert_eq!((classic.card_w, classic.cover_h, classic.pad, classic.gap_x, classic.gap_y, classic.below), (modern.card_w, modern.cover_h, modern.pad, modern.gap_x, modern.gap_y, modern.below));
    // ... and so has a phone.
    let mut phone = library(false, 412.0);
    phone.settings.look = Look::Modern;
    let pm = phone.grid_metrics(true);
    phone.settings.look = Look::Classic;
    let pc = phone.grid_metrics(true);
    assert_eq!((pc.card_w, pc.cover_h, pc.pad, pc.gap_x, pc.gap_y, pc.below), (pm.card_w, pm.cover_h, pm.pad, pm.gap_x, pm.gap_y, pm.below));
}

#[test]
fn desktop_covers_start_and_end_on_the_margin() {
    for look in [Look::Modern, Look::Classic] {
        for win in [900.0_f32, 1280.0, 1920.0, 2560.0] {
            let mut st = library(true, win);
            st.settings.look = look;
            let g = st.grid_metrics(true);
            let cols = st.grid_cols();
            let first = st.grid_card_rect(0, 100.0, false);
            let last = st.grid_card_rect(cols - 1, 100.0, false);
            let left = (first.x - st.content_left()).abs();
            assert!((left - g.pad).abs() < 0.01, "{look:?} {win}: starts at the margin");
            let right = st.content_left() + st.content_width() - (last.x + last.w);
            assert!((right - g.pad).abs() < 0.01, "{look:?} {win}: ends at the margin ({right})");
        }
    }
}

#[test]
fn the_phone_grid_follows_each_looks_board() {
    let mut st = library(false, 400.0);
    // Modern: a 16 dp margin and 12 across, 16 down; the name 6 under a 2:3 cover in a 34 box.
    st.settings.look = Look::Modern;
    let g = st.grid_metrics(true);
    assert_eq!((g.pad, g.gap_x, g.gap_y, g.below), (16.0 * 1.5, 12.0 * 1.5, 16.0 * 1.5, 40.0 * 1.5));
    assert!((g.cover_h - g.card_w * 1.5).abs() < 0.01);
}

#[test]
fn modern_cards_and_grids_start_at_the_shared_margin_at_every_phone_width() {
    use ui_parts::MARGIN_DP;
    for width in [330.0_f32, 360.0, 412.0] {
        let mut st = AppState::new(1.0);
        st.width = width;
        st.height = 800.0;
        st.settings.look = Look::Modern;
        // The grid's first card and the right edge of the last column.
        let first = st.grid_card_rect(0, 100.0, false);
        assert!((first.x - MARGIN_DP).abs() < 0.01, "{width}: grid starts at {}", first.x);
        let last = st.grid_card_rect(st.grid_cols() - 1, 100.0, false);
        assert!((width - (last.x + last.w) - MARGIN_DP).abs() < 0.01, "{width}: right margin");
        // The repo cards (already on the margin) and the theme track agree.
        assert!((st.repo_card_rect(0).x - MARGIN_DP).abs() < 0.01);
        assert!((st.theme_option_rects()[0].x - MARGIN_DP).abs() < 0.01);
        // The card behind More and Settings rows.
        assert_eq!(ui_parts::card_inset_dp(true), MARGIN_DP);
    }
    assert_eq!(ui_parts::card_inset_dp(false), 0.0, "Classic rows run edge to edge");
}

fn tap_more_row(desktop: bool, row: MoreRow) -> Screen {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(desktop, 1280.0);
    st.screen = Screen::Main(MainTab::More);
    st.settings.new_look_note_seen = true; // this test is about the rows, not the note
    st.fit_frame();
    let d = st.density;
    let _ = d;
    let (x, y) = if st.more_two_col() {
        // A computer window: the list is the left column of the one More page.
        let rc = st.more_list_rows().into_iter().find(|r| r.item == MoreItem::Page(row)).expect("the row").rect;
        (rc.x + st.frame_shift() + rc.w * 0.5, rc.y + rc.h * 0.5)
    } else {
        let (top, h) = st.more_row_y(row);
        let info = st.more_infos().iter().find(|i| i.row == row).cloned().unwrap();
        (st.frame_shift() + info.fx + info.fw * 0.5, top + h * 0.5)
    };
    st.on_touch(0, x, y, 0, &db);
    st.on_touch(2, x, y, 40, &db);
    st.screen.clone()
}

#[test]
fn the_more_page_has_its_downloads_and_translations_rows_on_both() {
    for desktop in [false, true] {
        assert!(matches!(tap_more_row(desktop, MoreRow::Downloads), Screen::Downloads), "{:?}", tap_more_row(desktop, MoreRow::Downloads));
        assert!(matches!(tap_more_row(desktop, MoreRow::Translations), Screen::Translations), "{:?}", tap_more_row(desktop, MoreRow::Translations));
    }
}

fn reader(db: &MangaDb, mode: ReaderMode) -> AppState {
    let mut st = library(true, 1280.0);
    let m = db
        .upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "M".into(), ..Default::default() })
        .unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/c".into(), name: "1".into(), ..Default::default() }], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.open_reader(m, chs, 0);
    let pages = (0..3).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c", pages, None, 1, db);
    st.reader.as_mut().unwrap().mode = mode;
    st.settings.auto_dual_page = false; // one page at a time
    st
}

fn page(st: &AppState) -> usize {
    st.reader.as_ref().unwrap().current_page
}

#[test]
fn the_arrow_keys_turn_pages_the_way_the_pages_read() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut ltr = reader(&db, ReaderMode::Ltr);
    assert!(ltr.reader_key(ReaderKey::Right, 0, &db));
    assert_eq!(page(&ltr), 1);
    ltr.reader_key(ReaderKey::Left, 0, &db);
    assert_eq!(page(&ltr), 0);

    let mut rtl = reader(&db, ReaderMode::Rtl);
    rtl.reader_key(ReaderKey::Left, 0, &db);
    assert_eq!(page(&rtl), 1, "right to left: the left arrow goes forward");
}

#[test]
fn the_wheel_turns_pages_one_notch_at_a_time_and_a_touchpad_swipe_adds_up() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader(&db, ReaderMode::Rtl);
    let notch = 60.0 * 1.5;
    assert!(st.reader_wheel(-notch, 0, &db), "wheel down: next page");
    assert_eq!(page(&st), 1);
    st.reader_wheel(notch, 0, &db);
    assert_eq!(page(&st), 0, "wheel up: back a page");
    // A touchpad sends many small steps; a page turns once they add up to a notch.
    for _ in 0..4 {
        st.reader_wheel(-notch / 5.0, 0, &db);
    }
    assert_eq!(page(&st), 0);
    st.reader_wheel(-notch / 5.0, 0, &db);
    assert_eq!(page(&st), 1);
}

#[test]
fn the_wheel_pans_a_zoomed_page_and_scrolls_the_strip_instead_of_turning() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader(&db, ReaderMode::Rtl);
    st.reader.as_mut().unwrap().zoom = 2.0;
    assert!(!st.reader_wheel(-90.0, 0, &db));
    assert_eq!(page(&st), 0);
    let mut strip = reader(&db, ReaderMode::Webtoon);
    assert!(!strip.reader_wheel(-90.0, 0, &db), "the strip scrolls as before");
}

#[test]
fn space_and_page_down_always_go_forward_and_home_end_jump() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader(&db, ReaderMode::Rtl);
    st.reader_key(ReaderKey::Space, 0, &db);
    st.reader_key(ReaderKey::PageDown, 0, &db);
    assert_eq!(page(&st), 2);
    st.reader_key(ReaderKey::PageUp, 0, &db);
    assert_eq!(page(&st), 1);
    st.reader_key(ReaderKey::Home, 0, &db);
    assert_eq!(page(&st), 0);
    st.reader_key(ReaderKey::End, 0, &db);
    assert_eq!(page(&st), 2);
}

#[test]
fn in_the_long_strip_the_keys_scroll_by_most_of_a_screen() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = reader(&db, ReaderMode::Webtoon);
    st.reader.as_mut().unwrap().strip_max_scroll = 10_000.0;
    st.reader_key(ReaderKey::Space, 0, &db);
    let once = st.reader.as_ref().unwrap().strip_scroll;
    assert!(once > st.height * 0.8 && once < st.height, "{once}");
    st.reader_key(ReaderKey::Up, 0, &db);
    assert!(st.reader.as_ref().unwrap().strip_scroll < once);
    st.reader_key(ReaderKey::End, 0, &db);
    assert_eq!(st.reader.as_ref().unwrap().strip_scroll, 10_000.0);
}

#[test]
fn keys_do_nothing_outside_the_reader() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    assert!(!st.reader_key(ReaderKey::Right, 0, &db));
}

#[test]
fn the_desktop_calls_itself_a_computer() {
    assert_eq!(library(true, 1280.0).device_word(), "computer");
    assert_eq!(library(false, 1280.0).device_word(), "phone");
}

#[test]
fn the_desktop_player_settings_offer_no_snapdragon_upscaler() {
    let db = MangaDb::open_in_memory().unwrap();
    for (desktop, want_gsr) in [(true, false), (false, true)] {
        let mut st = library(desktop, 1280.0);
        st.settings.player_upscaler = "anime4k".into();
        st.cycle_player_upscaler(&db);
        assert_eq!(st.settings.player_upscaler == "gsr", want_gsr, "desktop {desktop}: {}", st.settings.player_upscaler);
    }
}

#[test]
fn the_rtx_upscaler_is_offered_only_when_the_computer_can_run_it() {
    let db = MangaDb::open_in_memory().unwrap();
    let seen = |st: &mut AppState| {
        let mut out = Vec::new();
        for _ in 0..8 {
            st.cycle_player_upscaler(&db);
            out.push(st.settings.player_upscaler.clone());
        }
        out
    };
    let mut st = library(true, 1280.0);
    assert!(!seen(&mut st).contains(&"rtx".to_string()), "no RTX card: no RTX choice");
    st.rtx_video = true;
    assert!(seen(&mut st).contains(&"rtx".to_string()));
    let mut phone = library(false, 1080.0);
    phone.rtx_video = true;
    assert!(!seen(&mut phone).contains(&"rtx".to_string()), "never on the phone");
    assert_eq!(crate::model::player_upscaler_name("rtx"), "NVIDIA RTX");
}

#[test]
fn rtx_hdr_is_a_player_setting_where_the_card_can_do_it() {
    let db = MangaDb::open_in_memory().unwrap();
    // No NVIDIA card: RTX HDR is absent, row 6 is "Autoplay next episode", and rows beyond it do nothing.
    let mut st = library(true, 1280.0);
    let before = format!("{:?}", st.settings);
    for row in (st.player_autoplay_row() + 1)..(st.player_autoplay_row() + 4) {
        st.player_settings_tap(row, &db);
    }
    assert_eq!(format!("{:?}", st.settings), before);
    st.player_settings_tap(6, &db);
    assert!(!st.settings.player_autoplay_next && !st.settings.player_rtx_hdr);
    st.player_settings_tap(6, &db);
    assert!(st.settings.player_autoplay_next);
    // With one, row 6 turns RTX HDR on and off, and it's kept.
    st.rtx_hdr = true;
    st.player_settings_tap(6, &db);
    assert!(st.settings.player_rtx_hdr && db.load_settings().player_rtx_hdr);
    st.player_settings_tap(6, &db);
    assert!(!db.load_settings().player_rtx_hdr);
    // The phone's player has no RTX.
    let mut phone = library(false, 1080.0);
    phone.rtx_hdr = true;
    phone.player_settings_tap(6, &db);
    assert!(!phone.settings.player_rtx_hdr);
}

#[test]
fn turning_rtx_hdr_on_without_nvidias_files_opens_add_ons_and_downloads_nothing() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    (st.rtx_hdr, st.rtx_frames, st.rtx_files_needed) = (true, true, true);
    st.player_settings_tap(6, &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, crate::ui::AppCmd::GetRtxFiles)), "no silent download");
    assert!(!st.settings.player_rtx_hdr, "and it is not switched on");
    assert_eq!(st.screen, Screen::Addons);
    // Once the files are here the same row switches it on.
    st.on_addon_done(crate::addons::Addon::NvidiaRtx);
    st.screen = Screen::SettingsSub(SettingsSection::Player);
    st.player_settings_tap(6, &db);
    assert!(st.settings.player_rtx_hdr);
}

#[test]
fn the_hdr_setting_says_what_it_needs() {
    let mut st = library(true, 1280.0);
    st.rtx_hdr = true;
    assert_eq!(st.rtx_hdr_note(), "", "nothing to say while it can work");
    st.hdr_screen = Some(false);
    assert!(st.rtx_hdr_note().contains("turn on HDR"), "{}", st.rtx_hdr_note());
    st.rtx_frames = true;
    st.rtx_files_needed = true;
    assert_eq!(st.rtx_hdr_note(), "Needs NVIDIA's RTX video files. Get them in Add-ons.");
}

#[test]
fn choosing_rtx_without_nvidias_files_opens_add_ons_instead_of_fetching_them() {
    let db = MangaDb::open_in_memory().unwrap();
    // Choosing RTX: where the files are here the cycle reaches it; picking the greyed entry from
    // the list opens Add-ons (the cycle itself steps over it and never opens Add-ons).
    let to_rtx = |st: &mut AppState| {
        st.cmds.clear();
        if st.feature_blocked(crate::addons::Feature::RtxUpscaler).is_some() {
            let i = st.player_upscalers().iter().position(|(k, _)| *k == "rtx").unwrap();
            st.apply_choice(Choice::PlayerUpscaler, i, &db);
        } else {
            for _ in 0..8 {
                st.cycle_player_upscaler(&db);
                if st.settings.player_upscaler == "rtx" {
                    break;
                }
            }
        }
        (st.settings.player_upscaler == "rtx", st.screen == Screen::Addons, st.cmds.iter().filter(|c| matches!(c, crate::ui::AppCmd::GetRtxFiles)).count())
    };
    let mut st = library(true, 1280.0);
    st.rtx_video = true;
    st.rtx_files_needed = true;
    assert_eq!(to_rtx(&mut st), (true, false, 0), "Windows: the driver does video, the files are only for pages");
    st.settings.player_upscaler = "off".into();
    st.rtx_frames = true;
    assert_eq!(to_rtx(&mut st), (false, true, 0), "Linux before the download: Add-ons opens, nothing is fetched");
    st.screen = Screen::SettingsSub(SettingsSection::Player);
    st.settings.player_upscaler = "off".into();
    st.rtx_files_needed = false;
    assert_eq!(to_rtx(&mut st), (true, false, 0), "the files are here: it just works");
}

#[test]
fn the_page_upscaler_offers_rtx_where_the_computer_can_run_it() {
    let db = MangaDb::open_in_memory().unwrap();
    let names = |st: &mut AppState| {
        (0..4)
            .map(|_| {
                st.cycle_page_upscaler(&db);
                st.page_upscaler_name()
            })
            .collect::<Vec<_>>()
    };
    let mut st = library(true, 1280.0);
    st.settings.npu_model_realesrgan = true;
    assert_eq!(names(&mut st), ["XLSR", "Real-ESRGAN", "XLSR", "Real-ESRGAN"], "no RTX card: the two models");
    st.rtx_pages = true;
    st.rtx_files_needed = false;
    st.cmds.clear();
    assert_eq!(names(&mut st), ["NVIDIA RTX", "XLSR", "Real-ESRGAN", "NVIDIA RTX"]);
    assert!(!st.cmds.iter().any(|c| matches!(c, crate::ui::AppCmd::GetRtxFiles)), "choosing never fetches anything");
    assert!(db.load_settings().sharpen_rtx, "saved");
    let mut phone = library(false, 1080.0);
    phone.rtx_pages = true;
    assert!(!names(&mut phone).contains(&"NVIDIA RTX"), "never on the phone");
}

fn on_a_page(width_pts: f32, screen: Screen) -> AppState {
    let mut st = library(true, width_pts);
    st.set_window_width(width_pts * 1.5);
    st.push_screen(screen);
    st.fit_frame();
    st
}

#[test]
fn on_the_desktop_pages_opened_from_a_tab_keep_the_sidebar() {
    let st = on_a_page(1280.0, Screen::MangaDetail);
    assert_eq!(st.side_frame(), 264.0 * 1.5);
    assert_eq!(st.width, (1280.0 - 280.0) * 1.5, "the page lays itself out beside it and its right gap");
    for full in [Screen::Reader, Screen::Player] {
        let st = on_a_page(1280.0, full.clone());
        assert_eq!((st.side_frame(), st.width), (0.0, 1280.0 * 1.5), "{full:?} keeps the whole window");
    }
    assert_eq!(on_a_page(800.0, Screen::MangaDetail).side_frame(), 0.0, "too narrow for the sidebar");
    let mut phone = library(false, 1280.0);
    phone.push_screen(Screen::MangaDetail);
    phone.fit_frame();
    assert_eq!(phone.side_frame(), 0.0, "the phone keeps its full-screen pages");
}

#[test]
fn a_click_on_the_sidebar_of_a_page_opens_that_tab() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = on_a_page(1280.0, Screen::Settings);
    let row = st.side_row(2); // the third tab: History
    let (x, y) = (row.x + row.w * 0.5, row.y + row.h * 0.5);
    st.on_touch(0, x, y, 0, &db);
    st.on_touch(2, x, y, 50, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::History));
    st.fit_frame();
    assert_eq!(st.width, (1280.0 - 280.0) * 1.5, "a list tab sits beside the sidebar and its right gap");
    let row = st.side_row(0);
    let (x, y) = (row.x + row.w * 0.5, row.y + row.h * 0.5);
    st.on_touch(0, x, y, 100, &db);
    st.on_touch(2, x, y, 150, &db);
    st.fit_frame();
    assert!(matches!(st.screen, Screen::SettingsSub(_)), "the Library comes back on the page it had open");
    st.on_touch(0, x, y, 200, &db);
    st.on_touch(2, x, y, 250, &db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "pressed again, its first page");
    assert_eq!(st.width, (1280.0 - 280.0) * 1.5, "the Library is framed beside the panel too");
}

#[test]
fn a_click_on_a_page_lands_where_the_page_was_drawn() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = on_a_page(1280.0, Screen::Settings);
    let y = st.top_ins + 27.0 * 1.5;
    // The page's back arrow sits at the left of its column, right of the sidebar.
    let x = st.frame_shift() + 24.0;
    st.on_touch(0, x, y, 0, &db);
    st.on_touch(2, x, y, 50, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "back to where it was opened from");
}

#[test]
fn back_on_the_library_never_closes_the_desktop_app() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    st.screen = Screen::Main(MainTab::Library);
    for _ in 0..3 {
        st.handle_back(&db);
    }
    assert!(!st.cmds.iter().any(|c| matches!(c, crate::ui::AppCmd::ExitApp)), "Esc or the mouse's back button must not quit");
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    let mut phone = library(false, 400.0);
    phone.screen = Screen::Main(MainTab::Library);
    phone.handle_back(&db);
    assert!(phone.cmds.iter().any(|c| matches!(c, crate::ui::AppCmd::ExitApp)), "the phone's back button still leaves the app");
}

#[test]
fn the_local_folder_stays_in_the_source_list_when_the_extensions_report_in() {
    let mut st = library(true, 1280.0);
    st.settings.local_dir = "/home/me/Manga".into();
    st.on_sources_loaded(vec![SourceInfo { id: 7, name: "MangaDex".into(), ..Default::default() }]);
    assert_eq!(st.sources.iter().map(|s| s.id).collect::<Vec<_>>(), vec![LOCAL_SOURCE_ID, 7]);
    st.on_sources_loaded(vec![SourceInfo { id: 7, name: "MangaDex".into(), ..Default::default() }]);
    assert_eq!(st.sources.len(), 2, "never twice");
    st.settings.local_dir.clear();
    st.on_sources_loaded(vec![]);
    assert!(st.sources.is_empty(), "no folder chosen, no local source");
}

#[test]
fn the_chapter_list_buttons_say_what_they_do_and_never_overlap() {
    for (desktop, w) in [(false, 360.0), (true, 1280.0)] {
        let st = library(desktop, w);
        let chips: Vec<(f32, f32)> = (0..3).map(|i| st.detail_chip(i)).collect();
        for pair in chips.windows(2) {
            assert!(pair[0].0 + pair[0].1 <= pair[1].0, "{chips:?}");
        }
        assert!(chips[2].0 + chips[2].1 <= st.width, "inside the window");
        assert!(chips[0].0 > st.width * 0.25, "room for the chapter count on the left: {chips:?}");
    }
    let st = library(true, 1280.0);
    assert_eq!([st.detail_chip_label(0), st.detail_chip_label(1), st.detail_chip_label(2)], ["Hide repeats", "Unread", "Newest first"]);
}

#[test]
fn ctrl_f_opens_the_search_of_the_screen_showing() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    st.screen = Screen::Main(MainTab::Library);
    assert!(st.shortcut(Shortcut::Search, &db));
    assert!(st.search_active);
    st.close_inline_search();
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Extensions;
    assert!(st.shortcut(Shortcut::Search, &db));
    assert!(st.search_active);
    st.close_inline_search();
    st.screen = Screen::Main(MainTab::More);
    assert!(!st.shortcut(Shortcut::Search, &db), "nothing to search there");
}

#[test]
fn f5_refreshes_and_ctrl_numbers_change_tab() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    st.open_source(SourceInfo { id: 7, name: "Src".into(), ..Default::default() });
    st.on_source_feed_loaded(7, 1, vec![], false, Some("HTTP 503".into()), &db);
    st.cmds.clear();
    assert!(st.shortcut(Shortcut::Refresh, &db));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSourceFeed { .. })));
    assert!(st.shortcut(Shortcut::Tab(2), &db));
    assert_eq!(st.screen, Screen::Main(MainTab::History));
    assert!(!st.shortcut(Shortcut::Tab(9), &db));
}

#[test]
fn hovering_an_icon_button_names_it() {
    let mut st = library(true, 1280.0);
    st.screen = Screen::Main(MainTab::Library);
    let d = st.density;
    let h = st.header_rects();
    let centre = |r: Rect| (r.x + r.w * 0.5, r.y + r.h * 0.5);
    let (sx, icy) = centre(h.boxes[0]);
    let (rx, _) = centre(h.boxes[2]);
    let shift = st.frame_shift();
    let s = st.hover_spot_at(sx + shift, icy).expect("the magnifier");
    assert_eq!(s.tip, if cfg!(target_os = "macos") { "Search library (⌘F)" } else { "Search library (Ctrl+F)" });
    assert!(st.hover_spot_at(st.width * 0.95, st.height * 0.95).is_none(), "empty space");
    let _ = d;
    assert!(st.on_pointer_hover(rx + shift, icy, 1_000), "a change to draw");
    assert!(!st.on_pointer_hover(rx + shift - 1.0, icy, 1_050), "same button, nothing new");
    assert_eq!(st.hover_tip(1_100), None, "the tip waits a moment");
    assert_eq!(st.hover_tip(1_600).map(|t| t.0), Some("Check for new chapters (F5)"));
}

#[test]
fn the_back_arrow_beside_the_sidebar_is_found_where_it_is_drawn() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    st.window_width = st.width;
    st.switch_main_tab(MainTab::More, &db);
    st.push_screen(Screen::Languages);
    st.fit_frame();
    let side = st.side_frame();
    assert!(side > 0.0);
    let d = st.density;
    let back = st.back_rect().expect("a back button");
    let s = st.hover_spot_at(st.frame_shift() + back.x + back.w * 0.5, back.y + back.h * 0.5).expect("back arrow");
    assert_eq!(s.tip, "Back (Esc)");
    assert!(s.rect.x >= st.frame_shift(), "in window positions");
    let tab = st.hover_spot_at(40.0 * d, st.sidebar_layout().0 + 10.0 * d).expect("a sidebar tab");
    assert_eq!(tab.tip, "", "the sidebar has its labels already");
}

/// A library with one open title and one private one, and its two backups on disk.
fn backups_of_both_libraries(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let db = MangaDb::open_in_memory().unwrap();
    db.upsert_manga(&MangaItem { source_id: 1, url: "/open".into(), title: "Open".into(), in_library: true, ..Default::default() }).unwrap();
    db.upsert_manga(&MangaItem { source_id: 1, url: "/hidden".into(), title: "Hidden".into(), in_library: true, is_private: true, ..Default::default() }).unwrap();
    let dir = std::env::temp_dir();
    let normal = dir.join(format!("holo-{}-{tag}-normal.tachibk", std::process::id()));
    let private = dir.join(format!("holo-{}-{tag}-private.tachibk", std::process::id()));
    crate::backup::create_tachibk_file_filtered(&db, &normal, false).unwrap();
    crate::backup::create_tachibk_file_filtered(&db, &private, true).unwrap();
    (normal, private)
}

#[test]
fn restoring_a_private_backup_from_the_plain_restore_row_goes_behind_the_lock() {
    let (normal, private) = backups_of_both_libraries("lock");
    let mut db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    st.private_vault_exists = true;
    st.on_backup_picked(&mut db, &private, false, false);
    assert_eq!(st.pending_private_action, Some(PendingPrivateAction::RestoreBackup(private.display().to_string())));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PromptPrivateUnlock { .. })), "asks to unlock first");
    assert!(db.list_library(None, "", 0).unwrap().is_empty(), "nothing lands in the open library");

    // A normal backup restores straight away, into the open library.
    st.on_backup_picked(&mut db, &normal, false, false);
    let open: Vec<String> = db.list_library(None, "", 0).unwrap().into_iter().map(|m| m.title).collect();
    let _ = (std::fs::remove_file(&normal), std::fs::remove_file(&private));
    assert_eq!(open, vec!["Open".to_string()]);
}

#[test]
fn an_empty_private_library_says_there_is_nothing_to_back_up() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    st.private_vault_exists = true;
    st.private_unlocked = true;
    st.ask_to_create_private_backup(&db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PickBackupToCreate { .. })), "no save window for an empty file");
    assert!(st.toast_msg.contains("empty"), "{}", st.toast_msg);

    db.upsert_manga(&MangaItem { source_id: 1, url: "/a".into(), title: "Hidden anime".into(), in_library: true, is_private: true, kind: 1, ..Default::default() }).unwrap();
    st.ask_to_create_private_backup(&db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickBackupToCreate { is_private: true })), "a private anime is worth a backup");
}

#[test]
fn a_restore_shows_the_side_that_got_the_titles() {
    let (normal, private) = backups_of_both_libraries("side");
    let mut db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    st.set_media_kind(MediaKind::Anime, &db);
    st.on_backup_picked(&mut db, &normal, false, false);
    assert_eq!(st.kind(), 0, "a manga backup restored from the Anime side shows the manga");

    // The same for the private library, once it is unlocked.
    st.set_media_kind(MediaKind::Anime, &db);
    st.private_vault_exists = true;
    st.private_unlocked = true;
    st.on_backup_picked(&mut db, &private, false, false);
    let _ = (std::fs::remove_file(&normal), std::fs::remove_file(&private));
    assert_eq!(st.kind(), 0);
    assert_eq!(st.private_library.len(), 1, "the restored private title is on screen");
}

#[test]
fn a_private_backup_from_the_plain_restore_says_why_it_needs_the_password() {
    let (normal, private) = backups_of_both_libraries("why");
    let mut db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    st.on_backup_picked(&mut db, &private, false, false);
    let _ = (std::fs::remove_file(&normal), std::fs::remove_file(&private));
    assert!(st.toast_msg.contains("Private backup"), "{}", st.toast_msg);
}

#[test]
fn apples_metalfx_is_a_video_upscaler_on_a_mac_or_an_iphone() {
    let db = MangaDb::open_in_memory().unwrap();
    let offered = |st: &mut AppState| {
        let mut out = Vec::new();
        for _ in 0..9 {
            st.cycle_player_upscaler(&db);
            out.push(st.settings.player_upscaler.clone());
        }
        out
    };
    let mut pc = library(true, 1280.0);
    assert!(!offered(&mut pc).contains(&"metalfx".to_string()));
    assert!(!offered(&mut pc).contains(&"apple_ai".to_string()));
    let mut mac = library(true, 1280.0);
    mac.metalfx = true;
    mac.apple_ai_video = true;
    let mac_list = offered(&mut mac);
    assert!(mac_list.contains(&"metalfx".to_string()));
    assert!(mac_list.contains(&"apple_ai".to_string()));
    assert_eq!(crate::model::player_upscaler_name("metalfx"), "Apple MetalFX");
    assert_eq!(crate::model::player_upscaler_name("apple_ai"), "Apple AI");
    let mut phone = library(false, 1080.0);
    phone.metalfx = true;
    phone.apple_ai_video = true;
    let phone_list = offered(&mut phone);
    assert!(phone_list.contains(&"metalfx".to_string()), "an iPhone's player offers it where the app says it can");
    assert!(phone_list.contains(&"apple_ai".to_string()), "an iPhone's player offers Apple AI where supported");
    phone.metalfx = false;
    phone.apple_ai_video = false;
    let plain_phone = offered(&mut phone);
    assert!(!plain_phone.contains(&"metalfx".to_string()), "and not where it can't");
    assert!(!plain_phone.contains(&"apple_ai".to_string()));
}

#[test]
fn apple_ai_is_a_page_upscaler_on_supported_apple_devices_and_persists() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(false, 1080.0);
    st.settings.npu_model_realesrgan = true;
    st.apple_ai_pages = true;
    let (opts, _) = st.choice_options(crate::ui::Choice::PageUpscaler);
    assert_eq!(opts, vec!["XLSR", "Real-ESRGAN", "Apple AI"]);
    st.cycle_page_upscaler(&db);
    assert_eq!(st.page_upscaler_name(), "Apple AI");
    assert!(db.load_settings().sharpen_apple, "saved");
    st.cycle_page_upscaler(&db);
    assert_eq!(st.page_upscaler_name(), "XLSR");
    assert!(!db.load_settings().sharpen_apple, "cleared when switching away");
}

/// A computer window `win` points wide showing `screen` (a tab, or a page opened from one).
fn column_page(win: f32, screen: Screen, look: Look) -> AppState {
    let mut st = library(true, win);
    st.settings.look = look;
    st.set_window_width(win * 1.5);
    match screen {
        Screen::Main(t) => st.screen = Screen::Main(t),
        other => st.push_screen(other),
    }
    st.fit_frame();
    st
}

#[test]
fn every_list_page_starts_beside_the_panel_and_shares_its_width_rule_at_every_window_size() {
    // (page, widest its cards get in dp): the pages that flow into columns use the room up to
    // 1560; the other list pages keep their rows to 760.
    let pages = [
        (Screen::Main(MainTab::More), 1560.0),
        (Screen::Main(MainTab::Updates), 1560.0),
        (Screen::Main(MainTab::History), 1560.0),
        (Screen::Main(MainTab::Browse), 1560.0),
        (Screen::Settings, 1560.0),
        (Screen::SettingsSub(SettingsSection::Appearance), 1560.0),
        (Screen::Downloads, 1560.0), // jobs are independent: they flow into columns
        (Screen::Languages, 1560.0), // independent items flow into columns (each tile well under 760)
    ];
    for look in [Look::Modern, Look::Classic] {
        for win in [900.0_f32, 1280.0, 2560.0] {
            // The panel and its 16 gap, and 16 more at the right: the same in both looks.
            let room = win - 280.0;
            let margins = 2.0 * 16.0 * 1.5;
            for (page, cap) in &pages {
                let st = column_page(win, page.clone(), look);
                let tag = format!("{look:?} {win} {page:?}");
                assert_eq!(st.side_frame(), 264.0 * 1.5, "{tag}");
                // Modern's More and Settings are the one two-column page: its list sits beside the
                // panel and the section's column (up to 720 of cards) beside the list.
                let two_col = true && win >= 984.0 && matches!(page, Screen::Main(MainTab::More) | Screen::Settings | Screen::SettingsSub(_));
                let pane = if two_col { MORE_PANE_W_DP * 1.5 } else { 0.0 };
                let (room, cap) = if two_col { (room - MORE_PANE_W_DP, 720.0) } else { (room, *cap) };
                // Modern's pages of columns use the whole room; Classic keeps its cap.
                let cap = if true && cap >= 1560.0 && !two_col { 1.0e6 } else { cap };
                assert_eq!(st.width, (room * 1.5).min(cap * 1.5 + margins), "{tag}: the room, up to the page's widest");
                assert_eq!(st.col_inset(), 0.0, "{tag}: right beside the panel, not centred");
                assert_eq!(st.frame_shift(), st.side_frame() + pane, "{tag}");
                assert_eq!(st.content_left(), 0.0, "{tag}: the page starts at its own left");
            }
        }
    }
    // Not list pages: a title's page and the Library use the room as before.
    let detail = column_page(2560.0, Screen::MangaDetail, Look::Modern);
    assert_eq!((detail.col_inset(), detail.width), (0.0, (2560.0 - 280.0) * 1.5));
    // The Library is framed like every page, but never in the column, in both looks.
    for look in [Look::Modern, Look::Classic] {
        let lib = column_page(2560.0, Screen::Main(MainTab::Library), look);
        assert_eq!((lib.side_frame(), lib.col_inset(), lib.width), (264.0 * 1.5, 0.0, (2560.0 - 280.0) * 1.5), "{look:?}");
    }
    // And a window under 900 points has no sidebar and so no column.
    assert_eq!(column_page(800.0, Screen::Settings, Look::Modern).col_inset(), 0.0);
}

#[test]
fn a_tab_in_the_column_still_answers_the_sidebar_and_its_own_rows() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = column_page(1920.0, Screen::Main(MainTab::More), Look::Modern);
    let d = st.density;
    // A sidebar row: Browse.
    let y = st.sidebar_layout().0 + st.sidebar_layout().1 * 3.5;
    st.on_touch(0, 60.0 * d, y, 0, &db);
    st.on_touch(2, 60.0 * d, y, 50, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    // A More row, in the list column (Classic has the same two-column page).
    let mut st = column_page(1920.0, Screen::Main(MainTab::More), Look::Classic);
    st.settings.new_look_note_seen = true;
    let rc = st.more_list_rows().into_iter().find(|r| r.item == MoreItem::Page(MoreRow::Downloads)).expect("the row").rect;
    let (x, y) = (rc.x + st.frame_shift() + rc.w * 0.5, rc.y + rc.h * 0.5);
    st.on_touch(0, x, y, 100, &db);
    st.on_touch(2, x, y, 140, &db);
    assert!(matches!(st.screen, Screen::Downloads), "{:?}", st.screen);
}
