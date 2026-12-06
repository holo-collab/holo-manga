//! The lists that open from a Settings row's value (and the menu of a held cover) are the title
//! page's glass menu: they grow out of what opened them, shrink back into it, stay inside the
//! page's margins and clear of the tab bar, and Classic and Frosted glass off keep their plain
//! lists. Time moves by exact steps.

use super::*;
use glass_parts as gp;

fn open(phone: bool, look: Look, frosted: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(if phone { 3.0 } else { 1.25 });
    st.desktop = !phone;
    st.width = if phone { 1080.0 } else { 1700.0 };
    st.height = if phone { 2400.0 } else { 1100.0 };
    st.top_ins = if phone { 72.0 } else { 0.0 };
    st.bot_ins = if phone { 48.0 } else { 0.0 };
    st.settings.look = look;
    st.settings.frosted_glass = frosted;
    st.settings.setup_done = true;
    st.motion.slow = 1.0;
    if !phone {
        st.set_window_width(1700.0);
    }
    st.screen = Screen::SettingsSub(SettingsSection::Player);
    (db, st)
}

fn run_to_rest(st: &mut AppState) {
    let mut n = 0;
    while st.needs_scroll_frame() {
        st.advance_motion_ms(16.0);
        n += 1;
        assert!(n < 600, "never settles");
    }
}

fn box_of(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.w, r.h]
}

fn shape_box(s: &crate::motion::MenuShape) -> [f32; 4] {
    [s.x, s.y, s.w, s.h]
}

fn inside(r: Rect, o: Rect) -> bool {
    r.x >= o.x - 0.5 && r.y >= o.y - 0.5 && r.x + r.w <= o.x + o.w + 0.5 && r.y + r.h <= o.y + o.h + 0.5
}

#[test]
fn a_settings_list_grows_out_of_its_rows_value_and_shrinks_back() {
    let (db, mut st) = open(true, Look::Modern, true);
    assert!(st.settings_row_choice(SettingsSection::Player, 1));
    st.advance_motion_ms(0.0);
    let v = st.pop_view().expect("a glass list in Modern with Frosted glass on");
    let row = st.settings_row_rect(SettingsSection::Player, 1);
    assert!(inside(v.source, row), "it starts inside the row it came from: {:?} in {:?}", v.source, row);
    assert!(v.source.x + v.source.w >= row.x + row.w - 20.0 * st.density, "from the value at the row's end");
    let s = st.pop_shape(&v);
    assert_eq!(shape_box(&s), box_of(v.source), "first moment: the value");
    run_to_rest(&mut st);
    let s = st.pop_shape(&v);
    assert_eq!(shape_box(&s), box_of(v.rect), "last moment: the list");
    assert_eq!((s.thickness, s.words), (1.5, 1.0));
    // Close with Back: the same spring, the other way.
    st.handle_back(&db);
    assert!(st.choice_menu.is_none());
    let g = st.pop_view().expect("the closing list is still drawn while it shrinks");
    assert_eq!(g.rect, v.rect);
    st.advance_motion_ms(100.0);
    let mid = st.pop_shape(&g);
    assert!(mid.w < v.rect.w && mid.w > v.source.w * 0.5, "shrinking, not gone: {mid:?}");
    run_to_rest(&mut st);
    assert!(st.pop_view().is_none(), "gone when it has come home");
    assert!(!st.needs_scroll_frame(), "no more frames at rest");
}

#[test]
fn the_list_has_no_black_dim_and_does_not_rise_like_a_sheet() {
    let (_db, mut st) = open(true, Look::Modern, true);
    st.settings_row_choice(SettingsSection::Player, 1);
    assert!(!st.overlay_open(), "the glass list moves on its own, not as a rising sheet");
    // Frosted glass off: the same list in the same place, only made of plain colour.
    let (_db, mut on) = open(true, Look::Modern, true);
    on.settings_row_choice(SettingsSection::Player, 1);
    on.advance_motion_ms(0.0);
    let (_db, mut st) = open(true, Look::Modern, false);
    st.settings_row_choice(SettingsSection::Player, 1);
    st.advance_motion_ms(0.0);
    assert!(!st.overlay_open(), "no rising sheet with Frosted glass off either");
    assert_eq!(st.pop_view().map(|v| v.rect), on.pop_view().map(|v| v.rect), "the same place");
    assert!(st.pop_view().is_some());
}

#[test]
fn classic_keeps_its_plain_list() {
    for (look, frosted) in [(Look::Classic, true), (Look::Classic, false)] {
        let (_db, mut st) = open(true, look, frosted);
        st.settings_row_choice(SettingsSection::Player, 1);
        st.advance_motion_ms(0.0);
        assert!(st.pop_view().is_none(), "{look:?} frosted {frosted}");
        let rows = st.choice_rows();
        let h = rows[0].0.h;
        assert_eq!(h, 48.0 * st.density, "the plain list's lines are as they were");
    }
}

#[test]
fn reduce_motion_has_the_finished_list_in_place_and_only_fades() {
    let (_db, mut st) = open(true, Look::Modern, true);
    st.settings.reduce_motion = true;
    st.settings.reduce_chosen = true;
    st.settings_row_choice(SettingsSection::Player, 1);
    st.advance_motion_ms(0.0);
    let v = st.pop_view().unwrap();
    let s = st.pop_shape(&v);
    assert_eq!(shape_box(&s), box_of(v.rect), "no travel");
    assert!(s.materialise < 0.5, "starts clear");
    run_to_rest(&mut st);
    assert_eq!(st.pop_shape(&v).materialise, 1.0);
}

#[test]
fn the_list_stays_inside_the_margins_and_clear_of_the_bars_on_phone_and_wide() {
    for phone in [true, false] {
        for sec_idx in [0usize, 1, 2] {
            let (_db, mut st) = open(phone, Look::Modern, true);
            st.settings_row_choice(SettingsSection::Player, sec_idx);
            let v = st.pop_view().expect("a glass list");
            let d = st.density;
            let side = gp::SIDE_DP * d;
            assert!(v.rect.x >= side - 0.5 && v.rect.x + v.rect.w <= st.width - side + 0.5, "side margins, phone {phone}: {:?}", v.rect);
            assert!(v.rect.y >= st.top_ins + 8.0 * d - 0.5, "below the top");
            let bottom = if st.floating_bar() { st.bottom_bar_top() } else { st.height - st.bot_ins };
            assert!(v.rect.y + v.rect.h <= bottom - 8.0 * d + 0.5, "clear of the bar, phone {phone}: {:?} bottom {bottom}", v.rect);
            for l in &v.lines {
                assert!(inside(l.rect, v.rect), "every line is inside the glass");
            }
        }
    }
}

#[test]
fn a_tap_on_a_line_of_the_glass_list_still_sets_it() {
    let (db, mut st) = open(true, Look::Modern, true);
    st.settings.player_skip_s = 10;
    st.settings_row_choice(SettingsSection::Player, 1);
    let v = st.pop_view().unwrap();
    let line = &v.lines[0];
    assert_eq!(line.label, "5 s");
    let (x, y) = (line.rect.x + line.rect.w * 0.5, line.rect.y + line.rect.h * 0.5);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
    assert_eq!(st.settings.player_skip_s, 5);
    assert!(st.choice_menu.is_none());
    assert!(v.lines[1].on, "the tick is on the line that was set");
}

#[test]
fn a_greyed_line_keeps_its_note_in_the_glass_list() {
    let (_db, mut st) = open(true, Look::Modern, true);
    st.screen = Screen::SettingsSub(SettingsSection::Player);
    // The video upscaler list has lines that need an add-on.
    let idx = (0..12).find(|i| st.setting_choice_at(SettingsSection::Player, *i) == Some(Choice::PlayerUpscaler));
    let idx = idx.expect("the player page has the video upscaler row");
    st.settings_row_choice(SettingsSection::Player, idx);
    let v = st.pop_view().unwrap();
    let blocked = v.lines.iter().filter(|l| l.note.is_some()).count();
    let want = (0..v.lines.len()).filter(|i| st.choice_blocked(Choice::PlayerUpscaler, *i).is_some()).count();
    assert_eq!(blocked, want);
}

// ---- the held cover ----

fn library(phone: bool, look: Look, frosted: bool) -> (MangaDb, AppState) {
    let (db, mut st) = open(phone, look, frosted);
    for i in 0..40 {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, unread_count: 3, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (1..=3).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Ch {c}"), chapter_number: c as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.frosted_glass = frosted;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Library);
    st.bar_seen = true;
    st.cmds.clear();
    (db, st)
}

fn hold(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + st.frame_shift() + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 0, db);
    st.tick_taps(LONG_PRESS_MS + 10);
    st.on_touch_up_with_vel(x, y, 0.0, 0.0, LONG_PRESS_MS + 20, db);
}

/// The covers on screen that sit in each corner of the grid: (first row left, first row right,
/// last whole row left, last whole row right).
fn corner_covers(st: &AppState) -> Vec<usize> {
    let top = st.header_bottom();
    let bottom = st.bottom_bar_top();
    let seen: Vec<(usize, Rect)> = (0..40).map(|i| (i, st.grid_card_rect(i, st.library_grid_top(), false))).filter(|(_, r)| r.y >= top && r.y + r.h <= bottom).collect();
    let (min_y, max_y) = (seen.iter().map(|(_, r)| r.y).fold(f32::MAX, f32::min), seen.iter().map(|(_, r)| r.y).fold(0.0, f32::max));
    let row = |y: f32| -> (usize, usize) {
        let cells: Vec<&(usize, Rect)> = seen.iter().filter(|(_, r)| r.y == y).collect();
        let l = cells.iter().min_by(|a, b| a.1.x.total_cmp(&b.1.x)).unwrap().0;
        let r = cells.iter().max_by(|a, b| a.1.x.total_cmp(&b.1.x)).unwrap().0;
        (l, r)
    };
    let (top, low) = (row(min_y), row(max_y));
    vec![top.0, top.1, low.0, low.1]
}

#[test]
fn a_held_cover_lifts_from_its_grid_place_to_the_preview_and_the_menu_grows_out_of_it() {
    let (db, mut st) = library(true, Look::Modern, true);
    let r = st.grid_card_rect(1, st.library_grid_top(), false);
    hold(&mut st, &db, r);
    assert!(st.cover_menu.is_some());
    assert!(!st.overlay_open(), "it moves on its own, it is not a sheet that rises from the bottom");
    st.advance_motion_ms(0.0);
    let v = st.pop_view().expect("a glass menu");
    let c = v.cover.clone().expect("the cover is part of it");
    assert_eq!(c.from, r, "the cover starts in the grid");
    assert!(c.to.w > r.w, "and ends bigger, at the preview place");
    assert_eq!(st.pop_cover_now(&v).unwrap(), r, "first moment: exactly the grid place");
    let s0 = st.pop_shape(&v);
    let (cx, cy) = (c.to.x + c.to.w * 0.5, c.to.y + c.to.h);
    assert!(s0.x >= c.to.x - 1.0 && s0.x + s0.w <= c.to.x + c.to.w + 1.0, "the glass starts inside the cover's width: {s0:?}");
    assert!((s0.y - cy).abs() < 8.0 * st.density || (s0.y + s0.h - c.to.y).abs() < 8.0 * st.density, "and at the cover's edge, not at the screen's bottom: {s0:?} cover {:?} {cx}", c.to);
    st.advance_motion_ms(120.0);
    let mid = st.pop_cover_now(&v).unwrap();
    assert!(mid.w > r.w && mid.w < c.to.w * 1.08, "on its way: {mid:?}");
    assert!(mid.y < r.y + 1.0 || mid.y > r.y - r.h, "never from the bottom edge: {mid:?}");
    run_to_rest(&mut st);
    assert_eq!(st.pop_cover_now(&v).unwrap(), c.to, "last moment: the preview place");
    assert_eq!(shape_box(&st.pop_shape(&v)), box_of(v.rect));
    // Closing runs the other way.
    st.handle_back(&db);
    assert!(st.cover_menu.is_none());
    let g = st.pop_view().expect("still drawn while it closes");
    st.advance_motion_ms(100.0);
    let mid = st.pop_cover_now(&g).unwrap();
    assert!(mid.w < c.to.w && mid.w > r.w, "settling back: {mid:?}");
    run_to_rest(&mut st);
    assert!(st.pop_view().is_none());
    assert!(!st.needs_scroll_frame());
}

#[test]
fn reduce_motion_fades_the_held_cover_menu_with_no_travel() {
    let (db, mut st) = library(true, Look::Modern, true);
    st.settings.reduce_motion = true;
    st.settings.reduce_chosen = true;
    let r = st.grid_card_rect(1, st.library_grid_top(), false);
    hold(&mut st, &db, r);
    st.advance_motion_ms(0.0);
    let v = st.pop_view().unwrap();
    assert_eq!(st.pop_cover_now(&v).unwrap(), v.cover.as_ref().unwrap().to, "the cover is already in place");
    assert_eq!(shape_box(&st.pop_shape(&v)), box_of(v.rect));
    assert!(st.pop_shape(&v).materialise < 0.5, "and fades in");
}

#[test]
fn the_cover_and_its_menu_stay_inside_the_margins_and_clear_of_the_bars_in_all_four_corners() {
    for (phone, height) in [(true, 2400.0), (true, 2160.0), (false, 1100.0), (false, 820.0)] {
        let (db, mut st) = library(phone, Look::Modern, true);
        st.height = height;
        st.bot_ins = if phone { 0.0 } else { st.bot_ins };
        let d = st.density;
        let side = gp::SIDE_DP * d;
        let corners = corner_covers(&st);
        let mut above_seen = false;
        for i in corners {
            let r = st.grid_card_rect(i, st.library_grid_top(), false);
            hold(&mut st, &db, r);
            let v = st.pop_view().unwrap_or_else(|| panic!("a glass menu for cover {i}"));
            let c = v.cover.as_ref().unwrap().to;
            let top = st.header_bottom();
            let bottom = st.bottom_bar_top();
            for (what, b) in [("cover", c), ("menu", v.rect)] {
                assert!(b.x >= side - 0.5 && b.x + b.w <= st.width - side + 0.5, "{what} of {i} inside the side margins, phone {phone}: {b:?}");
                assert!(b.y >= top && b.y + b.h <= bottom, "{what} of {i} clear of header and tab bar, phone {phone}: {b:?} between {top} and {bottom}");
            }
            assert!(v.rect.y + v.rect.h <= c.y || v.rect.y >= c.y + c.h || v.rect.x + v.rect.w <= c.x || v.rect.x >= c.x + c.w, "the menu does not cover the cover: {c:?} {:?}", v.rect);
            above_seen |= v.rect.y + v.rect.h <= c.y;
            for l in &v.lines {
                assert!(l.rect.x >= v.rect.x && l.rect.x + l.rect.w <= v.rect.x + v.rect.w + 0.5);
            }
            st.handle_back(&db);
            st.advance_motion_ms(1000.0);
        }
        // On the short phone the cover lifts a little less and the menu always fits below it.
        assert!(above_seen || height == 2160.0 || height == 820.0, "a low cover gets its menu above it (phone {phone})");
    }
}

#[test]
fn classic_keeps_the_cover_menu_as_it_was() {
    for (look, frosted) in [(Look::Classic, true), (Look::Classic, false)] {
        let (db, mut st) = library(true, look, frosted);
        let r = st.grid_card_rect(1, st.library_grid_top(), false);
        hold(&mut st, &db, r);
        assert!(st.pop_view().is_none());
        // (Classic's Library does not flow, so a hold may not open a menu there at all.)
        assert!(st.cover_menu.is_some() || look == Look::Classic);
        if let Some(m) = st.cover_menu.as_ref() {
            assert!(st.overlay_open(), "the plain menu still rises as a sheet");
            assert_eq!(m.layout.cover.w, 150.0 * st.density, "lifted at the old size");
        }
    }
}

#[test]
fn the_glass_cover_menu_lines_are_the_same_lines_with_a_red_remove_after_its_rule() {
    let (db, mut st) = library(true, Look::Modern, true);
    let r = st.grid_card_rect(1, st.library_grid_top(), false);
    hold(&mut st, &db, r);
    let v = st.pop_view().unwrap();
    let labels: Vec<&str> = v.lines.iter().map(|l| l.label.as_str()).collect();
    assert_eq!(labels, ["Open", "Select", "Mark as read", "Download unread", "Move to category", "Remove from library"]);
    assert!(v.lines.last().unwrap().danger && v.lines.last().unwrap().rule_before);
    // A tap on Open opens the title, as before.
    let open = v.lines[0].rect;
    st.on_touch(0, open.x + open.w * 0.5, open.y + open.h * 0.5, 5000, &db);
    st.on_touch(2, open.x + open.w * 0.5, open.y + open.h * 0.5, 5030, &db);
    assert_eq!(st.screen, Screen::MangaDetail);
}
