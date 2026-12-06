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
    let sec = SettingsSection::Translation;
    // Modern: 60, then 71 and 89 with two and three lines. Classic: 68, 85, 102.
    for (look, one, two, three) in [(Look::Modern, 56.0, 73.0, 91.0), (Look::Classic, 68.0, 85.0, 102.0)] {
        let (_db, st) = phone(look, sec);
        let h = |st: &AppState, i: usize| dp(st.settings_sub_layout(sec)[i].1);
        // Pages sent at once (row 7) has a long note: measured as one line, it is the old height.
        wrap(&st, sec, 7, 1);
        assert_eq!(h(&st, 7), one, "{look:?}");
        let top8 = st.settings_sub_layout(sec)[8].0;
        wrap(&st, sec, 7, 2);
        assert_eq!(h(&st, 7), two, "{look:?}");
        assert_eq!(dp(st.settings_sub_layout(sec)[8].0 - top8), two - one, "the next row moves down by the extra line ({look:?})");
        wrap(&st, sec, 7, 3);
        assert_eq!(h(&st, 7), three, "{look:?}");
        // At most three lines: a longer note is cut with an ellipsis, not given a fourth.
        wrap(&st, sec, 7, 5);
        assert_eq!(h(&st, 7), three, "{look:?}");
        // The page is as long as its rows.
        let l = st.settings_sub_layout(sec);
        let total: f32 = l.iter().map(|r| r.1).sum();
        assert_eq!(total, l.last().map(|r| r.0 + r.1).unwrap());
    }
}

#[test]
fn the_row_rects_follow_the_taller_row() {
    let sec = SettingsSection::Translation;
    for look in [Look::Modern, Look::Classic] {
        let (_db, st) = phone(look, sec);
        wrap(&st, sec, 7, 2);
        let (a, b) = (st.settings_row_rect(sec, 7), st.settings_row_rect(sec, 8));
        assert_eq!(dp(a.h), if look == Look::Modern { 73.0 } else { 85.0 });
        assert!((b.y - (a.y + a.h)).abs() < 0.01, "rows touch, none overlaps or leaves a gap ({look:?})");
    }
}

#[test]
fn a_tap_on_the_second_line_still_hits_the_row() {
    let sec = SettingsSection::Translation;
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look, sec);
        // "AI service" (row 6) wraps to two lines: its second line is below where a one-line
        // row would have ended.
        wrap(&st, sec, 6, 2);
        let r = st.settings_row_rect(sec, 6);
        let one_line_end = r.y + st.settings_row_h_px(1);
        let y = r.y + r.h - 4.0 * D;
        assert!(y > one_line_end, "the tap is on the second line ({look:?})");
        st.on_touch(0, 200.0, y, 10_000, &db);
        st.on_touch(2, 200.0, y, 10_040, &db);
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::AiService), "{look:?}");
    }
}

#[test]
fn rows_below_a_tall_row_are_hit_where_they_are_drawn() {
    let sec = SettingsSection::Translation;
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look, sec);
        // Names are 17 dp now, so the rows are taller: a taller phone keeps row 8 above the bar.
        st.height = 844.0 * D;
        wrap(&st, sec, 6, 3);
        wrap(&st, sec, 7, 2);
        let before = st.settings.translate_pictures;
        // "Send text pictures" (row 8) is a switch; tap the middle of its row.
        let r = st.settings_row_rect(sec, 8);
        st.on_touch(0, 200.0, r.y + r.h * 0.5, 20_000, &db);
        st.on_touch(2, 200.0, r.y + r.h * 0.5, 20_040, &db);
        assert_ne!(st.settings.translate_pictures, before, "{look:?}");
        assert_eq!(st.screen, Screen::SettingsSub(sec));
    }
}

#[test]
fn the_wide_page_cards_grow_with_the_wrapped_rows() {
    let db = MangaDb::open_in_memory().unwrap();
    let _ = db;
    // Classic: Modern's computer has the two-column page instead of these cards.
    for look in [Look::Classic] {
        let mut st = AppState::new(1.0);
        st.desktop = true;
        st.width = 1400.0;
        st.height = 900.0;
        st.settings.look = look;
        st.settings.setup_done = true;
        st.settings.new_look_note_seen = true;
        st.set_window_width(1400.0);
        st.screen = Screen::Settings;
        assert!(st.settings_wide());
        let sec = SettingsSection::Translation;
        let card_h = |st: &AppState| st.settings_wide_layout().boxes.iter().find(|b| b.sec == sec).unwrap().card.h;
        let lay = st.settings_wide_layout();
        let frame_w = lay.col_w + if look == Look::Modern { 2.0 * glass_parts::SIDE_DP } else { 0.0 };
        let (_, note, kind) = st.settings_rows(sec)[8].clone();
        let room = st.settings_note_room_px(&kind, 0.0, frame_w);
        st.set_note_measured(&note, room, 1);
        let before = card_h(&st);
        st.set_note_measured(&note, room, 3);
        let after = card_h(&st);
        let extra = st.settings_row_h_px(3) - st.settings_row_h_px(1);
        assert!(extra > 0.0 && (after - before - extra).abs() < 0.5, "{look:?}: {before} -> {after}, expected +{extra}");
        // The rows' rectangles stay stacked.
        let b = st.settings_wide_layout().boxes.iter().find(|b| b.sec == sec).unwrap().clone();
        for w in b.rows.windows(2) {
            assert!((w[1].y - (w[0].y + w[0].h)).abs() < 0.01);
        }
        assert!((b.rows.last().map(|r| r.y + r.h).unwrap() - (b.card.y + b.card.h)).abs() < 0.01);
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
    let sec = SettingsSection::Translation;
    // A name line adds 18 dp in Modern (the name's line) and 20 in Classic.
    for (look, add) in [(Look::Modern, 19.0), (Look::Classic, 20.0)] {
        let (_db, st) = phone(look, sec);
        // "Translate into" (row 5): one-line note, one-line name, then a two-line name.
        wrap(&st, sec, 5, 1);
        wrap_name(&st, sec, 5, 1);
        let one = dp(st.settings_sub_layout(sec)[5].1);
        let top6 = st.settings_sub_layout(sec)[6].0;
        wrap_name(&st, sec, 5, 2);
        let two = dp(st.settings_sub_layout(sec)[5].1);
        assert_eq!(two - one, add, "{look:?}");
        assert_eq!(dp(st.settings_sub_layout(sec)[6].0 - top6), add, "the next row moves down ({look:?})");
        // More lines than two are not given.
        wrap_name(&st, sec, 5, 4);
        assert_eq!(dp(st.settings_sub_layout(sec)[5].1), two, "{look:?}");
        // A name and a note that both wrap add up.
        wrap(&st, sec, 5, 2);
        wrap_name(&st, sec, 5, 2);
        assert!(dp(st.settings_sub_layout(sec)[5].1) > two, "{look:?}");
    }
}

#[test]
fn a_tap_on_the_second_name_line_still_hits_the_row() {
    let sec = SettingsSection::Translation;
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look, sec);
        wrap(&st, sec, 6, 1);
        wrap_name(&st, sec, 6, 2);
        let r = st.settings_row_rect(sec, 6);
        let y = r.y + r.h - 4.0 * D;
        assert!(y > r.y + st.settings_row_h_px(1), "below where a one-line row ended ({look:?})");
        st.on_touch(0, 200.0, y, 40_000, &db);
        st.on_touch(2, 200.0, y, 40_040, &db);
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::AiService), "{look:?}");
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
        let sec = SettingsSection::Translation;
        let card_h = |st: &AppState| st.settings_wide_layout().boxes.iter().find(|b| b.sec == sec).unwrap().card.h;
        let lay = st.settings_wide_layout();
        let frame_w = lay.col_w + if look == Look::Modern { 2.0 * glass_parts::SIDE_DP } else { 0.0 };
        let (title, _, kind) = st.settings_rows(sec)[4].clone();
        let room = st.settings_name_room_px(&kind, 0.0, frame_w);
        st.set_name_measured(&title, room, 1);
        let before = card_h(&st);
        st.set_name_measured(&title, room, 2);
        assert!(card_h(&st) > before + 5.0, "{look:?}: {before} -> {}", card_h(&st));
    }
}
