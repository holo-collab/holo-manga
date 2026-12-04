//! Settings rows with more than two values open a short list with the current one ticked,
//! instead of stepping to the next value on every tap.

use super::*;

fn settings(desktop: bool, sec: SettingsSection) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.desktop = desktop;
    st.width = 1080.0;
    st.height = 2400.0;
    st.screen = Screen::SettingsSub(sec);
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32, now: u64) {
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

fn tap_row(st: &mut AppState, db: &MangaDb, idx: usize, now: u64) {
    let d = st.density;
    // Appearance has its look cards (and under Modern, two more rows) above today's rows.
    let head = if st.screen == Screen::SettingsSub(SettingsSection::Appearance) { st.appearance_head_h() } else { 0.0 };
    let y = st.header_bottom() + head + idx as f32 * 68.0 * d + 34.0 * d;
    tap(st, db, 300.0, y, now);
}

fn labels(st: &AppState) -> Vec<String> {
    st.choice_rows().into_iter().map(|(_, l, _)| l).collect()
}

fn pick(st: &mut AppState, db: &MangaDb, label: &str, now: u64) {
    let r = st.choice_rows().into_iter().find(|(_, l, _)| l == label).map(|(r, _, _)| r).expect(label);
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5, now);
}

#[test]
fn a_row_with_several_values_opens_a_list_and_picking_one_sets_it() {
    let (db, mut st) = settings(false, SettingsSection::Player);
    st.settings.player_skip_s = 10;
    tap_row(&mut st, &db, 1, 1000);
    assert_eq!(labels(&st), ["5 s", "10 s", "15 s", "20 s", "30 s"]);
    let current: Vec<bool> = st.choice_rows().into_iter().map(|(_, _, on)| on).collect();
    assert_eq!(current, [false, true, false, false, false]);
    pick(&mut st, &db, "5 s", 2000);
    assert_eq!(st.settings.player_skip_s, 5);
    assert_eq!(db.load_settings().player_skip_s, 5);
    assert!(st.choice_menu.is_none(), "closes after picking");
}

#[test]
fn the_reading_mode_list_has_all_four() {
    let (db, mut st) = settings(false, SettingsSection::Reader);
    tap_row(&mut st, &db, 0, 1000);
    assert_eq!(labels(&st), ["Right to left", "Left to right", "Long strip", "Two pages"]);
    pick(&mut st, &db, "Long strip", 2000);
    assert_eq!(st.settings.default_reader_mode, ReaderMode::Webtoon);
}

#[test]
fn a_two_value_row_still_just_flips() {
    let (db, mut st) = settings(false, SettingsSection::Library);
    let before = st.settings.library_sort_asc;
    tap_row(&mut st, &db, 2, 1000);
    assert!(st.choice_menu.is_none());
    assert_eq!(st.settings.library_sort_asc, !before);
}

#[test]
fn the_computer_rows_line_up_with_their_lists() {
    let (db, mut st) = settings(true, SettingsSection::Appearance);
    tap_row(&mut st, &db, 0, 1000);
    assert_eq!(labels(&st), ["Compact grid", "Comfortable grid", "List"]);
    st.handle_back(&db);
    assert!(st.choice_menu.is_none(), "Back closes the list first");
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance));
    let badges = st.settings.show_unread_badges;
    tap_row(&mut st, &db, 1, 2000);
    assert_eq!(st.settings.show_unread_badges, !badges, "row 1 on a computer is the badges switch");
}

#[test]
fn the_video_upscaler_list_offers_only_what_this_device_has() {
    let (db, mut st) = settings(true, SettingsSection::Player);
    st.rtx_video = false;
    tap_row(&mut st, &db, 4, 1000);
    let l = labels(&st);
    assert!(!l.iter().any(|x| x.contains("Snapdragon") || x.contains("RTX")), "{l:?}");
    assert_eq!(l[0], "Off");
    pick(&mut st, &db, "Anime4K", 2000);
    assert_eq!(st.settings.player_upscaler, "anime4k");
}

#[test]
fn a_tap_outside_closes_the_list_and_changes_nothing() {
    let (db, mut st) = settings(false, SettingsSection::Player);
    st.settings.player_watched_pct = 90;
    tap_row(&mut st, &db, 2, 1000);
    assert!(st.choice_menu.is_some());
    let low = st.height - 30.0;
    tap(&mut st, &db, 20.0, low, 2000);
    assert!(st.choice_menu.is_none());
    assert_eq!(st.settings.player_watched_pct, 90);
}
