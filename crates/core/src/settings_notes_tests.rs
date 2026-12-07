//! Settings notes that do not fit on one line wrap to a second or third line, and the row
//! grows with them: its height, where a tap lands, the rows below it, the wide page's cards,
//! and the Qualcomm row that does nothing.

use super::*;
use super::ui_settings_wide::QUALCOMM_ROW;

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
    for (look, one, two, three) in [(Look::Modern, 56.0, 73.0, 91.0), (Look::Classic, 56.0, 73.0, 91.0)] {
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
        assert_eq!(two - one, 19.0, "{look:?}");
        assert_eq!(dp(st.settings_sub_layout(sec)[1].0 - top1), 19.0, "the next row moves down ({look:?})");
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
