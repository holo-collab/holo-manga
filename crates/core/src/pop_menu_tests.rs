//! The lists that open from a Settings row's value (and the menu of a held cover) are the title
//! page's glass menu: they grow out of what opened them, shrink back into it, stay inside the
//! page's margins and clear of the tab bar, and Classic and Frosted glass off keep their plain
//! lists. Time moves by exact steps.

use super::*;
use glass_parts as gp;

fn open(phone: bool, look: Look, frosted: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.desktop = !phone;
    st.width = if phone { 1080.0 } else { 1700.0 };
    st.height = if phone { 2400.0 } else { 1100.0 };
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.settings.look = look;
    st.settings.frosted_glass = frosted;
    st.settings.setup_done = true;
    st.motion.slow = 1.0;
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
    let (_db, mut st) = open(true, Look::Modern, false);
    st.settings_row_choice(SettingsSection::Player, 1);
    assert!(st.overlay_open(), "Frosted glass off keeps the plain list");
    assert!(st.pop_view().is_none());
}

#[test]
fn classic_and_frosted_glass_off_keep_their_plain_list() {
    for (look, frosted) in [(Look::Classic, true), (Look::Classic, false), (Look::Modern, false)] {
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
