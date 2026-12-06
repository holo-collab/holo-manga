//! The desktop window's layout: the same screens, shaped for a wide window and a mouse.

use super::*;

fn library(desktop: bool, width_pts: f32) -> AppState {
    let mut st = AppState::new(1.5);
    st.desktop = desktop;
    st.width = width_pts * 1.5;
    st.height = 820.0 * 1.5;
    if desktop {
        // The window's width, as the host tells it: Modern frames the page beside the panel.
        st.set_window_width(width_pts * 1.5);
    }
    st
}

#[test]
fn desktop_covers_are_140_to_160_points_wide_so_a_wider_window_shows_more() {
    // The window less the 232-point sidebar, in Classic (8 point margin and gaps) ...
    let cols = |look: Look, win: f32| {
        let mut st = library(true, win);
        st.settings.look = look;
        st.fit_frame();
        st.grid_cols()
    };
    assert_eq!(cols(Look::Classic, 1280.0), 7, "the Classic board's seven");
    assert_eq!(cols(Look::Classic, 1920.0), 11);
    assert_eq!(cols(Look::Classic, 500.0), 3, "a narrow window still fits what it can");
    // ... and Modern (beside the 264 point panel, 16 point margins and gaps): 3, 6, 10 and 14
    // across at four sizes.
    for (win, want) in [(900.0, 3), (1280.0, 5), (1920.0, 8), (2560.0, 9)] {
        let mut st = library(true, win);
        st.settings.look = Look::Modern;
        st.fit_frame();
        assert_eq!(st.grid_cols(), want, "{win}");
        let g = st.grid_metrics(false);
        let w = g.card_w / 1.5;
        // At least 140; a row with room left makes the covers wider, never the gap.
        assert!((140.0..=250.0).contains(&w), "{win}: a cover {w} wide");
    }
}

#[test]
fn the_phone_keeps_its_own_column_setting() {
    let st = library(false, 1280.0);
    assert_eq!(st.grid_cols(), (st.settings.library_columns.clamp(2, 5) as usize + 2).min(6));
}

#[test]
fn a_wide_desktop_window_has_the_labelled_sidebar_and_a_narrower_one_the_rail() {
    assert_eq!(library(true, 1280.0).nav_rail_width(), 232.0 * 1.5);
    assert_eq!(library(true, 800.0).nav_rail_width(), 80.0 * 1.5, "too narrow for labels beside icons");
    assert_eq!(library(false, 1280.0).nav_rail_width(), 80.0 * 1.5, "the phone keeps its rail");
}

#[test]
fn the_sidebar_lists_its_tabs_from_under_the_app_name() {
    let (start, item) = library(true, 1280.0).nav_rail_layout();
    assert_eq!((start, item), (72.0 * 1.5, 48.0 * 1.5));
}

#[test]
fn desktop_covers_sit_on_the_boards_grid_with_room_for_two_title_lines() {
    let mut st = library(true, 1280.0);
    st.settings.look = Look::Modern;
    st.fit_frame();
    let g = st.grid_metrics(false);
    // 1000 points beside the panel less 2 * 16 margin: five covers (the least width is 150 here) with 16 points between,
    // 2:3, the name 6 under the cover in a box 34 high, 20 between the rows.
    assert!((g.card_w - (968.0 - 4.0 * 16.0) / 5.0 * 1.5).abs() < 0.01, "{}", g.card_w / 1.5);
    assert!((g.cover_h - g.card_w * 1.5).abs() < 0.01);
    assert_eq!((g.pad, g.gap_y, g.below), (16.0 * 1.5, 20.0 * 1.5, 40.0 * 1.5), "titles go under the cover");
    let r = st.grid_card_rect(6, 100.0, false);
    // The page is drawn in its own frame, 16 in from the panel's gap.
    let want_x = 16.0 * 1.5 + g.card_w + g.gap_x;
    assert!((r.x - want_x).abs() < 0.01, "second column");
    assert!((r.y - (100.0 + 16.0 * 1.5 + g.cover_h + g.below + 20.0 * 1.5)).abs() < 0.01, "second row");
    // Classic: names are on a band over the cover, unless the comfortable layout is chosen.
    st.settings.look = Look::Classic;
    assert_eq!(st.grid_metrics(false).below, 0.0);
    assert_eq!(st.grid_metrics(true).below, 44.0 * 1.5);
    assert_eq!((st.grid_metrics(false).pad, st.grid_metrics(false).gap_x.max(8.0 * 1.5)), (8.0 * 1.5, st.grid_metrics(false).gap_x.max(8.0 * 1.5)));
}

#[test]
fn desktop_covers_start_and_end_on_the_margin() {
    for look in [Look::Modern, Look::Classic] {
        for win in [900.0_f32, 1280.0, 1920.0, 2560.0] {
            let mut st = library(true, win);
            st.settings.look = look;
            let g = st.grid_metrics(false);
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
    // Classic: 6 dp margin and gaps, names on the cover unless comfortable.
    let mut st = library(false, 400.0);
    st.settings.look = Look::Classic;
    let g = st.grid_metrics(false);
    assert_eq!((g.pad, g.gap_x, g.gap_y, g.below), (6.0 * 1.5, 6.0 * 1.5, 6.0 * 1.5, 0.0));
    assert_eq!(st.grid_metrics(true).below, 36.0 * 1.5);
    // Modern: a 16 dp margin and 12 across, 16 down; the name 6 under a 2:3 cover in a 34 box.
    st.settings.look = Look::Modern;
    let g = st.grid_metrics(false);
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
    let (top, h) = st.more_row_y(row);
    let y = top + h * 0.5;
    // In the middle of the row's own column (a wide window puts the groups side by side).
    let info = st.more_infos().iter().find(|i| i.row == row).cloned().unwrap();
    let x = st.frame_shift() + info.fx + info.fw * 0.5;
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
    // No NVIDIA card: the settings end at smooth motion.
    let mut st = library(true, 1280.0);
    let before = format!("{:?}", st.settings);
    for row in 6..9 {
        st.player_settings_tap(row, &db);
    }
    assert_eq!(format!("{:?}", st.settings), before);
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
    assert!(st.rtx_hdr_note().contains("HDR screen"), "{}", st.rtx_hdr_note());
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
    assert_eq!(st.side_frame(), 232.0 * 1.5);
    assert_eq!(st.width, (1280.0 - 232.0) * 1.5, "the page lays itself out beside it");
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
    let y = 72.0 * 1.5 + 48.0 * 1.5 * 2.5; // the third tab: History
    st.on_touch(0, 40.0, y, 0, &db);
    st.on_touch(2, 40.0, y, 50, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::History));
    st.fit_frame();
    assert_eq!(st.width, (1280.0 - 232.0) * 1.5 - 2.0 * st.col_inset(), "a list tab sits in the column beside the sidebar");
    st.on_touch(0, 40.0, 72.0 * 1.5 + 24.0, 100, &db);
    st.on_touch(2, 40.0, 72.0 * 1.5 + 24.0, 150, &db);
    st.fit_frame();
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert_eq!(st.width, 1280.0 * 1.5, "the Library gets the whole window back");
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
fn computer_appearance_settings_leave_out_the_phone_grid_columns() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    st.screen = Screen::Settings;
    st.scroll_y = 0.0;
    st.fit_frame();
    let (cols, badges) = (st.settings.library_columns, st.settings.show_unread_badges);
    // Appearance's card on the one Settings page: the second row is the badges switch on a
    // computer (there is no grid-columns row).
    let rows = st.settings_rows(SettingsSection::Appearance);
    assert!(rows.iter().all(|(t, _, _)| !t.contains("columns")), "{:?}", rows.iter().map(|r| &r.0).collect::<Vec<_>>());
    let r = st.settings_wide_row_rect(SettingsSection::Appearance, 1).unwrap();
    st.on_touch(0, st.frame_shift() + r.x + r.w * 0.6, r.y + r.h * 0.5, 1000, &db);
    st.on_touch(2, st.frame_shift() + r.x + r.w * 0.6, r.y + r.h * 0.5, 1040, &db);
    assert_eq!(st.settings.library_columns, cols);
    assert_ne!(st.settings.show_unread_badges, badges);
    assert!(!SettingsSection::Appearance.subtitle_for(true).contains("columns"));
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
    let icy = st.top_ins + 27.0 * d;
    let s = st.hover_spot_at(st.width - 132.0 * d, icy).expect("the magnifier");
    assert_eq!(s.tip, if cfg!(target_os = "macos") { "Search library (⌘F)" } else { "Search library (Ctrl+F)" });
    assert!(st.hover_spot_at(st.width * 0.6, st.height * 0.6).is_none(), "empty space");
    assert!(st.on_pointer_hover(st.width - 28.0 * d, icy, 1_000), "a change to draw");
    assert!(!st.on_pointer_hover(st.width - 29.0 * d, icy, 1_050), "same button, nothing new");
    assert_eq!(st.hover_tip(1_100), None, "the tip waits a moment");
    assert_eq!(st.hover_tip(1_600).map(|t| t.0), Some("Check for new chapters (F5)"));
}

#[test]
fn the_back_arrow_beside_the_sidebar_is_found_where_it_is_drawn() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library(true, 1280.0);
    st.window_width = st.width;
    st.switch_main_tab(MainTab::More, &db);
    st.push_screen(Screen::SettingsSub(SettingsSection::Appearance));
    st.fit_frame();
    let side = st.side_frame();
    assert!(side > 0.0);
    let d = st.density;
    let s = st.hover_spot_at(st.frame_shift() + 20.0 * d, st.top_ins + 27.0 * d).expect("back arrow");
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
    assert!(st.toast_msg.contains("private backup"), "{}", st.toast_msg);
}

#[test]
fn apples_metalfx_is_a_video_upscaler_on_a_mac_only() {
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
    let mut mac = library(true, 1280.0);
    mac.metalfx = true;
    assert!(offered(&mut mac).contains(&"metalfx".to_string()));
    assert_eq!(crate::model::player_upscaler_name("metalfx"), "Apple MetalFX");
    let mut phone = library(false, 1080.0);
    phone.metalfx = true;
    assert!(!offered(&mut phone).contains(&"metalfx".to_string()), "the phone's player has its own list");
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
            // Modern: the panel and its 16 gap, and 16 more at the right; Classic's strip is 232.
            let room = if look == Look::Modern { win - 280.0 } else { win - 232.0 };
            let margins = if look == Look::Modern { 2.0 * 16.0 * 1.5 } else { 0.0 };
            for (page, cap) in &pages {
                let st = column_page(win, page.clone(), look);
                let tag = format!("{look:?} {win} {page:?}");
                assert_eq!(st.side_frame(), if look == Look::Modern { 264.0 } else { 232.0 } * 1.5, "{tag}");
                // Modern's More and Settings are the one two-column page: its list sits beside the
                // panel and the section's column (up to 720 of cards) beside the list.
                let two_col = look == Look::Modern && win >= 984.0 && matches!(page, Screen::Main(MainTab::More) | Screen::Settings | Screen::SettingsSub(_));
                let pane = if two_col { MORE_PANE_W_DP * 1.5 } else { 0.0 };
                let (room, cap) = if two_col { (room - MORE_PANE_W_DP, 720.0) } else { (room, *cap) };
                // Modern's pages of columns use the whole room; Classic keeps its cap.
                let cap = if look == Look::Modern && cap >= 1560.0 && !two_col { 1.0e6 } else { cap };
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
    // Modern's Library is framed like every page, but never in the column; Classic's keeps
    // the sidebar inside its own layout.
    let lib = column_page(2560.0, Screen::Main(MainTab::Library), Look::Modern);
    assert_eq!((lib.side_frame(), lib.col_inset(), lib.width), (264.0 * 1.5, 0.0, (2560.0 - 280.0) * 1.5));
    let classic = column_page(2560.0, Screen::Main(MainTab::Library), Look::Classic);
    assert_eq!((classic.side_frame(), classic.col_inset(), classic.width), (0.0, 0.0, 2560.0 * 1.5));
    // And a window under 900 points has no sidebar and so no column.
    assert_eq!(column_page(800.0, Screen::Settings, Look::Modern).col_inset(), 0.0);
}

#[test]
fn a_tap_on_a_column_page_lands_where_the_page_was_drawn_and_the_strip_past_it_is_empty() {
    let db = MangaDb::open_in_memory().unwrap();
    // (Classic: Modern's Settings is the two-column page, tested in more_two_col_tests.)
    let mut st = column_page(2560.0, Screen::Settings, Look::Classic);
    let d = st.density;
    let (side, shift) = (st.side_frame(), st.frame_shift());
    assert_eq!(shift, side, "the page starts right beside the panel");
    let y = st.top_ins + 27.0 * d;
    // Past the page's right edge (at 2560 the page stops at 1560 of cards): nothing there.
    let past = shift + st.width + 40.0 * d;
    st.on_touch(0, past, y, 0, &db);
    st.on_touch(2, past, y, 50, &db);
    assert_eq!(st.screen, Screen::Settings);
    // Where the back arrow is drawn: 24 dp into the page.
    st.on_touch(0, shift + 24.0 * d, y, 100, &db);
    st.on_touch(2, shift + 24.0 * d, y, 150, &db);
    assert_ne!(st.screen, Screen::Settings, "back");
    // A row of the one Settings page is hit where it is drawn: the page's x, not the window's.
    let mut st = column_page(2560.0, Screen::Settings, Look::Classic);
    let row = st.settings_wide_row_rect(SettingsSection::Browse, 1).unwrap();
    let before = st.settings.show_nsfw_sources;
    let (x, y) = (st.frame_shift() + row.x + 30.0 * d, row.y + row.h * 0.5);
    st.on_touch(0, x, y, 200, &db);
    st.on_touch(2, x, y, 250, &db);
    assert_ne!(st.settings.show_nsfw_sources, before, "the 18+ switch flipped");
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
    // A More row, at the middle of the column (Classic: Modern's More is the two-column page).
    let mut st = column_page(1920.0, Screen::Main(MainTab::More), Look::Classic);
    st.settings.new_look_note_seen = true;
    let (top, h) = st.more_row_y(MoreRow::Downloads);
    let y = top + h * 0.5;
    let info = st.more_infos().iter().find(|i| i.row == MoreRow::Downloads).cloned().unwrap();
    let x = st.frame_shift() + info.fx + info.fw * 0.5;
    st.on_touch(0, x, y, 100, &db);
    st.on_touch(2, x, y, 140, &db);
    assert!(matches!(st.screen, Screen::Downloads), "{:?}", st.screen);
}
