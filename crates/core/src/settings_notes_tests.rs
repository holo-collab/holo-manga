//! Settings notes that do not fit on one line wrap to a second or third line, and the row
//! grows with them: its height, where a tap lands, the rows below it, the wide page's cards,
//! and the Qualcomm row that does nothing.

use super::*;
use super::ui_settings_wide::QUALCOMM_ROW;
use super::glass_parts as gp;

const D: f32 = 3.0;

/// A 360 dp phone showing a Settings section in the given look.
fn phone(look: Look, sec: SettingsSection) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.width = 360.0 * D;
    st.height = 780.0 * D;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.settings.reader_hint_seen = true;
    st.screen = Screen::SettingsSub(sec);
    st.cmds.clear();
    (db, st)
}

/// Tells the state a row's note wraps to `lines` lines in the room the row gives it.
fn wrap(st: &AppState, sec: SettingsSection, idx: usize, lines: usize) {
    let (_, note, kind) = st.settings_rows(sec)[idx].clone();
    let room = st.settings_note_room_px(&kind, 0.0, st.width);
    st.set_note_measured(&note, room, lines);
}

fn dp(px: f32) -> f32 {
    (px / D * 10.0).round() / 10.0
}

#[test]
fn a_row_grows_by_a_line_for_each_extra_note_line_in_both_looks() {
    let sec = SettingsSection::Library;
    // 56 with one line of note, then 73 and 91 with two and three (Classic has the same layout).
    for (look, one, two, three) in [(Look::Modern, gp::ROW_MIN_TWO_DP, 73.0, 91.0), (Look::Classic, gp::ROW_MIN_TWO_DP, 73.0, 91.0)] {
        let (_db, st) = phone(look, sec);
        let h = |st: &AppState, i: usize| dp(st.settings_sub_layout(sec)[i].1);
        // Categories (row 0) keeps its count as a note: measured as one line, it is the usual height.
        wrap(&st, sec, 0, 1);
        assert_eq!(h(&st, 0), one, "{look:?}");
        let top1 = st.settings_sub_layout(sec)[1].0;
        wrap(&st, sec, 0, 2);
        assert_eq!(h(&st, 0), two, "{look:?}");
        assert_eq!(dp(st.settings_sub_layout(sec)[1].0 - top1), two - one, "the next row moves down by the extra line ({look:?})");
        wrap(&st, sec, 0, 3);
        assert_eq!(h(&st, 0), three, "{look:?}");
        // At most three lines: a longer note is cut with an ellipsis, not given a fourth.
        wrap(&st, sec, 0, 5);
        assert_eq!(h(&st, 0), three, "{look:?}");
        // The page is as long as its rows.
        let l = st.settings_sub_layout(sec);
        let total: f32 = l.iter().map(|r| r.1).sum();
        assert_eq!(total, l.last().map(|r| r.0 + r.1).unwrap());
    }
}

#[test]
fn a_row_with_no_note_is_the_one_line_height() {
    for look in [Look::Modern, Look::Classic] {
        let (_db, st) = phone(look, SettingsSection::Library);
        // Default sort (row 1) has a name and a value, no grey line.
        assert!(st.settings_rows(SettingsSection::Library)[1].1.is_empty());
        let l = st.settings_sub_layout(SettingsSection::Library);
        assert_eq!(dp(l[1].1), 56.0, "{look:?}");
        assert_eq!(l[1].2, 0, "no note lines");
    }
}

#[test]
fn the_row_rects_follow_the_taller_row() {
    let sec = SettingsSection::Library;
    for look in [Look::Modern, Look::Classic] {
        let (_db, st) = phone(look, sec);
        wrap(&st, sec, 0, 2);
        let (a, b) = (st.settings_row_rect(sec, 0), st.settings_row_rect(sec, 1));
        assert_eq!(dp(a.h), 73.0);
        assert!((b.y - (a.y + a.h)).abs() < 0.01, "rows touch, none overlaps or leaves a gap ({look:?})");
    }
}

#[test]
fn a_tap_on_the_second_line_still_hits_the_row() {
    let sec = SettingsSection::Library;
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look, sec);
        // "Categories" (row 0) wraps to two lines: its second line is below where a one-line
        // row would have ended.
        wrap(&st, sec, 0, 2);
        let r = st.settings_row_rect(sec, 0);
        let one_line_end = r.y + st.settings_row_h_px(1);
        let y = r.y + r.h - 4.0 * D;
        assert!(y > one_line_end, "the tap is on the second line ({look:?})");
        st.on_touch(0, 200.0, y, 10_000, &db);
        st.on_touch(2, 200.0, y, 10_040, &db);
        assert_eq!(st.screen, Screen::Categories, "{look:?}");
    }
}

#[test]
fn rows_below_a_tall_row_are_hit_where_they_are_drawn() {
    let sec = SettingsSection::Library;
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look, sec);
        st.height = 844.0 * D;
        wrap(&st, sec, 0, 3);
        let before = st.settings.show_category_tabs;
        // "Show category tabs" (row 3) is a switch; tap the middle of its row.
        let r = st.settings_row_rect(sec, 3);
        st.on_touch(0, 200.0, r.y + r.h * 0.5, 20_000, &db);
        st.on_touch(2, 200.0, r.y + r.h * 0.5, 20_040, &db);
        assert_ne!(st.settings.show_category_tabs, before, "{look:?}");
        assert_eq!(st.screen, Screen::SettingsSub(sec));
    }
}

#[test]
fn the_qualcomm_row_where_the_chip_cannot_be_used_is_not_tappable() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look, SettingsSection::Reader);
        st.settings.npu_upscale = true;
        let rows = st.settings_rows(SettingsSection::Reader);
        assert_eq!(rows[QUALCOMM_ROW].0, "Qualcomm AI chip (optional)");
        assert_eq!(rows[QUALCOMM_ROW].2, SetRowKind::Info, "words only, no chevron ({look:?})");
        assert!(!st.settings_row_acts(SettingsSection::Reader, QUALCOMM_ROW));
        // No hover spot over it, and a tap does nothing.
        let r = st.settings_row_rect(SettingsSection::Reader, QUALCOMM_ROW);
        let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        assert!(st.hover_spots().iter().all(|s| !s.rect.contains(cx, cy)), "{look:?}");
        st.on_touch(0, cx, cy, 30_000, &db);
        st.on_touch(2, cx, cy, 30_040, &db);
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Reader));
        // Where it does lead to Add-ons, it is a row like the others.
        st.addons.qualcomm_chip = true;
        assert!(st.settings_row_acts(SettingsSection::Reader, QUALCOMM_ROW));
        assert!(matches!(st.settings_rows(SettingsSection::Reader)[QUALCOMM_ROW].2, SetRowKind::Action("Add-ons")));
    }
}

// ---- names that wrap ----

/// Tells the state a row's name wraps to `lines` lines in the room the row gives its name.
fn wrap_name(st: &AppState, sec: SettingsSection, idx: usize, lines: usize) {
    let (title, _, kind) = st.settings_rows(sec)[idx].clone();
    st.set_name_measured(&title, st.settings_name_room_px(&kind, 0.0, st.width), lines);
}

#[test]
fn a_two_line_name_makes_its_row_taller_in_both_looks() {
    let sec = SettingsSection::Library;
    // With a note under it, a second name line adds its own 19 dp (the name's line and a pixel).
    for look in [Look::Modern, Look::Classic] {
        let (_db, st) = phone(look, sec);
        wrap(&st, sec, 0, 1);
        wrap_name(&st, sec, 0, 1);
        let one = dp(st.settings_sub_layout(sec)[0].1);
        let top1 = st.settings_sub_layout(sec)[1].0;
        wrap_name(&st, sec, 0, 2);
        let two = dp(st.settings_sub_layout(sec)[0].1);
        assert_eq!(two - one, 75.0 - gp::ROW_MIN_TWO_DP, "{look:?}");
        assert_eq!(dp(st.settings_sub_layout(sec)[1].0 - top1), 75.0 - gp::ROW_MIN_TWO_DP, "the next row moves down ({look:?})");
        // More lines than two are not given.
        wrap_name(&st, sec, 0, 4);
        assert_eq!(dp(st.settings_sub_layout(sec)[0].1), two, "{look:?}");
        // A name and a note that both wrap add up.
        wrap(&st, sec, 0, 2);
        wrap_name(&st, sec, 0, 2);
        assert!(dp(st.settings_sub_layout(sec)[0].1) > two, "{look:?}");
        // With no note, two name lines fit the one-line height: no blank space is added.
        wrap_name(&st, sec, 1, 2);
        assert_eq!(dp(st.settings_sub_layout(sec)[1].1), 56.0, "{look:?}");
    }
}

#[test]
fn a_tap_on_the_second_name_line_still_hits_the_row() {
    let sec = SettingsSection::Library;
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look, sec);
        wrap(&st, sec, 0, 1);
        wrap_name(&st, sec, 0, 2);
        let r = st.settings_row_rect(sec, 0);
        let y = r.y + r.h - 4.0 * D;
        assert!(y > r.y + st.settings_row_h_px(1), "below where a one-line row ended ({look:?})");
        st.on_touch(0, 200.0, y, 40_000, &db);
        st.on_touch(2, 200.0, y, 40_040, &db);
        assert_eq!(st.screen, Screen::Categories, "{look:?}");
    }
}

#[test]
fn the_wide_page_cards_grow_with_a_two_line_name() {
    for look in [Look::Modern, Look::Classic] {
        let mut st = AppState::new(1.0);
        st.desktop = true;
        st.width = 1400.0;
        st.height = 900.0;
        st.settings.look = look;
        st.settings.setup_done = true;
        st.settings.new_look_note_seen = true;
        st.set_window_width(1400.0);
        st.screen = Screen::Settings;
        let sec = SettingsSection::Library;
        let card_h = |st: &AppState| st.settings_wide_layout().boxes.iter().find(|b| b.sec == sec).unwrap().card.h;
        let lay = st.settings_wide_layout();
        let frame_w = lay.col_w + 2.0 * glass_parts::SIDE_DP; // Classic has the same layout
        let (title, _, kind) = st.settings_rows(sec)[0].clone();
        let room = st.settings_name_room_px(&kind, 0.0, frame_w);
        st.set_name_measured(&title, room, 1);
        let before = card_h(&st);
        st.set_name_measured(&title, room, 2);
        assert!(card_h(&st) > before + 5.0, "{look:?}: {before} -> {}", card_h(&st));
    }
}

// ---- what a platform cannot do is not listed ----

fn names(st: &AppState, sec: SettingsSection) -> Vec<String> {
    st.settings_rows(sec).into_iter().map(|r| r.0).collect()
}

fn tap_listed(st: &mut AppState, db: &MangaDb, sec: SettingsSection, i: usize, t: u64) {
    let r = st.settings_row_rect(sec, i);
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, t, db);
    st.on_touch(2, x, y, t + 40, db);
}

#[test]
fn a_platform_with_no_timed_backups_lists_no_backup_timer_rows_and_taps_the_rows_it_lists() {
    use super::Lacks;
    for look in [Look::Modern, Look::Classic] {
        let sec = SettingsSection::DataStorage;
        let (db, mut st) = phone(look, sec);
        let full = names(&st, sec);
        assert!(full.contains(&"Automatic backups".to_string()) && full.contains(&"Backup folder".to_string()) && full.contains(&"Backups to keep".to_string()));
        st.platform_lacks = vec![Lacks::BackgroundBackup];
        let now = names(&st, sec);
        assert_eq!(now.len(), full.len() - 3, "{look:?}");
        for gone in ["Automatic backups", "Backup folder", "Backups to keep"] {
            assert!(!now.contains(&gone.to_string()), "{gone}");
        }
        // The rows after the gap act as themselves: the row listed as "Local manga folder" asks for the folder.
        let at = now.iter().position(|n| n == "Local manga folder").unwrap();
        st.cmds.clear();
        st.height = 2000.0;
        tap_listed(&mut st, &db, sec, at, 50_000);
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickLocalFolder)), "{look:?}");
        let at = now.iter().position(|n| n == "Restore backup").unwrap();
        st.cmds.clear();
        tap_listed(&mut st, &db, sec, at, 51_000);
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickBackupToRestore { .. })), "{look:?}");
    }
}

#[test]
fn the_local_manga_folder_row_shows_the_label_a_platform_gives_it_else_the_address() {
    let sec = SettingsSection::DataStorage;
    let (_db, mut st) = phone(Look::Modern, sec);
    st.settings.local_dir = "/some/long/address/Local".into();
    let note = |st: &AppState| st.settings_rows(sec).into_iter().find(|r| r.0 == "Local manga folder").unwrap().1;
    assert_eq!(note(&st), "/some/long/address/Local");
    st.local_dir_label = "Files > Holo Manga > Local".into();
    assert_eq!(note(&st), "Files > Holo Manga > Local");
}

#[test]
fn sharpening_choices_are_hidden_until_sharpening_is_enabled() {
    use super::Lacks;
    let sec = SettingsSection::Reader;
    let (_db, mut st) = phone(Look::Modern, sec);
    st.desktop = true;
    st.rtx_pages = true;
    let listed_names = |st: &AppState| names(st, sec);
    let off = listed_names(&st);
    assert!(!off.contains(&"Sharpening model".to_string()));
    assert!(!off.contains(&"Where sharpening runs".to_string()));
    assert!(off.contains(&"Sharpen pages".to_string()));
    st.settings.npu_upscale = true;
    let on = listed_names(&st);
    assert!(on.contains(&"Sharpening model".to_string()));
    assert!(on.contains(&"Where sharpening runs".to_string()));
    st.platform_lacks = vec![Lacks::Unfolding];
    let no_fold = listed_names(&st);
    assert!(!no_fold.contains(&"Two pages when unfolded".to_string()));
}

#[test]
fn a_platform_that_cannot_sharpen_lists_no_sharpening_rows_and_taps_the_rows_it_lists() {
    use super::Lacks;
    let sec = SettingsSection::Reader;
    let (db, mut st) = phone(Look::Modern, sec);
    st.settings.npu_upscale = true;
    let full = names(&st, sec);
    st.platform_lacks = vec![Lacks::PageSharpening];
    let now = names(&st, sec);
    assert_eq!(now.len(), full.len() - 4);
    assert!(now.iter().all(|n| !n.contains("Sharpen") && !n.contains("Qualcomm") && !n.contains("sharpened")), "{now:?}");
    // "Detect webtoons automatically" is a switch: tapping its listed row flips it (it was row 6 of the full page).
    let at = now.iter().position(|n| n == "Detect webtoons automatically").unwrap();
    let before = st.settings.auto_webtoon;
    st.height = 2000.0;
    tap_listed(&mut st, &db, sec, at, 60_000);
    assert_ne!(st.settings.auto_webtoon, before);
}

#[test]
fn the_guide_has_no_backups_step_where_there_are_no_timed_backups() {
    use super::Lacks;
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    st.platform_lacks = vec![Lacks::BackgroundBackup];
    st.show_setup_if_needed();
    assert_eq!(st.setup_step_label().as_deref(), Some("Step 1 of 4"));
    st.setup_next(&db);
    assert_eq!(st.screen, Screen::Setup(SetupPage::Lists), "Welcome goes straight to the lists");
    assert_eq!(st.setup_step_label().as_deref(), Some("Step 2 of 4"));
    st.setup_back(&db);
    assert_eq!(st.screen, Screen::Setup(SetupPage::Welcome));
    st.setup_next(&db);
    st.setup_next(&db);
    st.setup_next(&db);
    assert_eq!(st.screen, Screen::Setup(SetupPage::Done));
    assert_eq!(st.setup_step_label().as_deref(), Some("Step 4 of 4"));
    // Left on the backups page by a guide that had it: it opens on the next page.
    let mut again = AppState::new(3.0);
    again.load_from_db(&db);
    again.screen = Screen::Main(MainTab::Library);
    again.platform_lacks = vec![Lacks::BackgroundBackup];
    again.settings.setup_done = false;
    again.settings.setup_page = 1;
    again.show_setup_if_needed();
    assert_eq!(again.screen, Screen::Setup(SetupPage::Lists));
}

#[test]
fn a_platform_that_cannot_translate_lists_no_translation_page_or_queue_and_the_rows_it_lists_open_themselves() {
    use super::Lacks;
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look, SettingsSection::Appearance);
        st.screen = Screen::Settings;
        assert_eq!(st.hub_sections().len(), 8);
        let more: Vec<&str> = st.more_infos().iter().map(|i| i.title).collect();
        assert!(more.contains(&"Translation queue"), "{look:?}");
        st.platform_lacks = vec![Lacks::Translation];
        let hub = st.hub_sections();
        assert_eq!(hub.len(), 7);
        assert!(!hub.contains(&SettingsSection::Translation) && hub.contains(&SettingsSection::Tracking));
        let more: Vec<&str> = st.more_infos().iter().map(|i| i.title).collect();
        assert!(!more.contains(&"Translation queue") && more.contains(&"Add-ons") && more.contains(&"Settings"), "{more:?}");
        // A tap on the last row opens Tracking.
        st.height = 2000.0;
        let hb = st.header_bottom();
        let y = hb + st.hub_row_top(6) + st.hub_row_h(6) * 0.5;
        st.on_touch(0, 100.0, y, 70_000, &db);
        st.on_touch(2, 100.0, y, 70_040, &db);
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Tracking), "{look:?}");
    }
}

#[test]
fn a_platform_that_does_not_unfold_lists_no_two_pages_row() {
    use super::Lacks;
    let sec = SettingsSection::Reader;
    let (db, mut st) = phone(Look::Modern, sec);
    let full = names(&st, sec);
    assert!(full.contains(&"Two pages when unfolded".to_string()));
    st.platform_lacks = vec![Lacks::Unfolding];
    let now = names(&st, sec);
    assert_eq!(now.len(), full.len() - 1);
    assert!(!now.contains(&"Two pages when unfolded".to_string()));
    let at = now.iter().position(|n| n == "Keep screen on").unwrap();
    let before = st.settings.keep_screen_on;
    st.height = 2000.0;
    tap_listed(&mut st, &db, sec, at, 80_000);
    assert_ne!(st.settings.keep_screen_on, before);
}

#[test]
fn a_row_with_a_list_after_a_left_out_row_opens_that_list_at_its_own_place() {
    use super::Lacks;
    let sec = SettingsSection::Reader;
    let (db, mut st) = phone(Look::Modern, sec);
    // A computer with the RTX page upscaler has the upscaler's list on row 4 of the full page.
    st.desktop = true;
    st.rtx_pages = true;
    st.settings.npu_upscale = true;
    st.platform_lacks = vec![Lacks::Unfolding];
    st.height = 2000.0;
    let listed = st.settings_rows(sec).iter().position(|(n, ..)| n == "Sharpening model").unwrap();
    assert_eq!(st.listed_row_to_real(sec, listed), 4, "the row after the left-out one");
    // What the page draws for that row: it has a list, and the row beside it does not.
    assert!(st.listed_choice_at(sec, listed).is_some(), "the drawn row shows its list's arrows");
    assert!(st.listed_choice_at(sec, listed + 1).is_none(), "the next one does not");
    // A tap opens the list hanging from the row that was tapped.
    st.settings_row_tap(sec, listed, &db);
    let (c, from) = st.choice_menu.expect("the list opened");
    assert_eq!(c, Choice::PageUpscaler);
    assert_eq!(from, st.settings_row_rect(sec, listed), "it hangs from its own row, not another one");
}

#[test]
fn lite_mode_locks_classic_and_hides_upscaler_translation_and_look_controls() {
    use crate::player::PlayerPanel;
    use super::Lacks;
    let (_db, mut st) = phone(Look::Modern, SettingsSection::Appearance);
    st.settings.frosted_glass = true;
    st.settings.npu_upscale = true;
    st.settings.player_upscaler = "anime4k".into();
    st.settings.player_smooth = 60;
    st.enable_lite_mode();

    assert!(st.lite_mode);
    assert_eq!(st.shown_look(), Look::Classic);
    assert_eq!(st.settings.look, Look::Classic);
    assert!(!st.settings.frosted_glass);
    assert!(!st.settings.npu_upscale);
    assert_eq!(st.settings.player_upscaler, "none");
    assert_eq!(st.settings.player_smooth, 0);
    for lack in [
        Lacks::Translation,
        Lacks::PageSharpening,
        Lacks::QualcommChip,
        Lacks::PhoneVideoShaders,
        Lacks::SmoothMotion,
        Lacks::ModernLook,
        Lacks::VideoUpscaling,
    ] {
        assert!(st.platform_lacks.contains(&lack), "missing {lack:?}");
    }

    // Settings hub omits Translation.
    assert!(!st.hub_sections().contains(&SettingsSection::Translation));
    // More page omits Translation queue and the Modern look promo banner.
    assert!(st.more_infos().iter().all(|i| i.title != "Translation queue"));
    st.settings.new_look_note_seen = false;
    st.screen = Screen::Main(MainTab::More);
    assert!(!st.new_look_note_shown());
    st.screen = Screen::SettingsSub(SettingsSection::Appearance);
    // Appearance omits the Modern/Classic Look cards (`look_rows_shown()` is false).
    assert!(!st.look_rows_shown());
    // Player section omits "Video upscaling".
    assert!(st.settings_rows(SettingsSection::Player).iter().all(|(name, ..)| name != "Video upscaling"));
    // Reader section omits sharpening / NPU upscaler rows.
    assert!(st.settings_rows(SettingsSection::Reader).iter().all(|(name, ..)| !name.contains("Sharpen")));
    // Look sub-panel omits "Upscaler".
    let (_pdb, mut pst) = super::player_tests::playing_state();
    pst.enable_lite_mode();
    pst.player.as_mut().unwrap().panel = PlayerPanel::Look;
    assert!(pst.player_panel_items().iter().all(|(name, ..)| name != "Upscaler"));
}
