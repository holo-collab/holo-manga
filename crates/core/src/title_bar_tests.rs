//! The reader's and the player's top capsule: how the name and the grey line under it sit, and
//! that the bars' buttons are as far from a bar's end as from its top and bottom.
//! `cargo test -p manga-core --lib print_the_capsule -- --nocapture` prints the numbers.
use super::media_bars_tests::{player, reader};
use super::*;

fn sized(st: &mut AppState, w: f32, h: f32, d: f32) {
    st.density = d;
    st.width = w;
    st.height = h;
    st.top_ins = 24.0 * d;
    st.bot_ins = 16.0 * d;
}

const SIZES: [(f32, f32, f32); 4] = [(1080.0, 2400.0, 3.0), (1080.0, 1296.0, 1.5625), (1280.0, 733.0, 1.0), (840.0, 1870.0, 2.625)];

/// The capsule's numbers in dp: height, Back, pad left, the lines (name, grey), the gap above,
/// between and below them, the room for the name and its gap to the first button.
fn measure_reader(w: f32, h: f32, d: f32, translate: bool) -> String {
    let (_db, mut st) = reader(Look::Modern, ReaderMode::Ltr);
    sized(&mut st, w, h, d);
    let cap = st.reader_top_capsule();
    let t = st.reader_top_buttons(translate);
    let first = t.translate.or(t.list).unwrap_or(t.settings);
    let n = st.media_name_lines(cap, t.title_x, t.title_w);
    format!(
        "{:>5.0} dp wide: capsule {:.1} high, Back {:.1} | name starts {:.1} in | lines {:.0}+{:.0}: gap above {:.1}, between {:.1}, below {:.1} | room for the name {:.1}, then {:.1} to the first button",
        w / d, cap.h / d, t.back.h / d, (t.title_x - cap.x) / d, n.name.h / d, n.sub.h / d, (n.name.y - cap.y) / d, (n.sub.y - n.name.y - n.name.h) / d,
        (cap.y + cap.h - n.sub.y - n.sub.h) / d, t.title_w / d, (first.x - (t.title_x + t.title_w)) / d
    )
}

#[test]
fn print_the_capsule() {
    for (w, h, d) in SIZES {
        eprintln!("READER {}", measure_reader(w, h, d, false));
    }
}

#[test]
fn the_name_has_room_to_breathe_in_its_capsule() {
    let (_db, st) = reader(Look::Modern, ReaderMode::Ltr);
    let d = st.density;
    let cap = st.reader_top_capsule();
    let t = st.reader_top_buttons(false);
    assert_eq!(cap.h, 56.0 * d, "the capsule is as high as a bar");
    assert_eq!(t.back.h, 44.0 * d, "and Back is the shared 44 dp button");
    assert_eq!(t.title_x - cap.x, 20.0 * d, "the name starts 20 in");
    let list = t.list.expect("two chapters: a list button");
    assert_eq!(list.x - (t.title_x + t.title_w), MEDIA_NAME_GAP_DP * d, "and keeps the name gap from the first button (the icon's own empty edge leaves 6 to the ink)");
}

#[test]
fn the_two_lines_are_centred_with_the_same_room_above_and_below() {
    let (_db, st) = reader(Look::Modern, ReaderMode::Ltr);
    let d = st.density;
    let cap = st.reader_top_capsule();
    let n = st.media_name_lines(cap, cap.x + 20.0 * d, 100.0);
    assert_eq!((n.name.h, n.sub.h), (22.0 * d, 18.0 * d), "17 dp words on 22, 13 dp words on 18");
    assert_eq!(n.name.y - cap.y, cap.y + cap.h - (n.sub.y + n.sub.h), "as far from the top as from the bottom");
    assert_eq!(n.name.y - cap.y, 8.0 * d, "8 dp each");
    assert_eq!(n.sub.y, n.name.y + n.name.h, "the lines follow each other");
}

#[test]
fn a_long_name_stops_short_of_the_buttons_at_every_size() {
    for (w, h, d) in SIZES {
        for translate in [false, true] {
            let (_db, mut st) = reader(Look::Modern, ReaderMode::Ltr);
            sized(&mut st, w, h, d);
            let t = st.reader_top_buttons(translate);
            let first = t.translate.or(t.list).unwrap_or(t.settings);
            assert!(t.title_x + t.title_w + MEDIA_NAME_GAP_DP * d <= first.x + 0.01, "{w}: the name keeps its gap from the first button");
            assert!(t.title_w > 40.0 * d, "{w} translate={translate}: the name has room");
        }
        if w / d < 360.0 {
            continue; // narrower than any phone: the player's four buttons leave no room
        }
        let (_db, mut st) = player(Look::Modern);
        sized(&mut st, w, h, d);
        let (x, room) = st.player_title_room();
        let stop = st.player_list_rect().x;
        assert!(x + room + MEDIA_NAME_GAP_DP * d <= stop + 0.01, "{w}: the player's name keeps its gap from the list button");
        assert_eq!(x, st.player_top_capsule().x + 20.0 * d);
    }
}

#[test]
fn the_player_top_row_is_as_high_as_the_reader_s() {
    let (_db, mut st) = player(Look::Modern);
    let d = st.density;
    sized(&mut st, 1080.0, 2400.0, 3.0);
    let _ = d;
    let d = st.density;
    assert_eq!(st.player_top_capsule().h, 56.0 * d);
    assert_eq!(st.player_top_back().h, 44.0 * d, "Back is the shared 44 dp button");
}

#[test]
fn a_bar_button_is_as_far_from_the_bar_s_end_as_from_its_top_and_bottom() {
    let (_db, st) = reader(Look::Modern, ReaderMode::Ltr);
    let d = st.density;
    let (bar, l, r) = (st.reader_bottom_bar(), st.reader_chapter_button(true), st.reader_chapter_button(false));
    let side = l.x - bar.x;
    assert_eq!(side, 6.0 * d);
    assert_eq!(side, l.y - bar.y, "left button: end gap = top gap");
    assert_eq!(bar.x + bar.w - (r.x + r.w), side, "right button too");
    assert_eq!(bar.y + bar.h - (l.y + l.h), side, "and the bottom");
    let cap = st.reader_top_capsule();
    let t = st.reader_top_buttons(false);
    assert_eq!(cap.x + cap.w - (t.settings.x + t.settings.w), side, "the top capsule's last button");
    assert_eq!(t.settings.y - cap.y, side);
    let (_db, st) = player(Look::Modern);
    let (cap, set) = (st.player_top_capsule(), st.player_settings_rect());
    assert_eq!(cap.x + cap.w - (set.x + set.w), side);
    assert_eq!(set.y - cap.y, side);
}

#[test]
fn an_upright_phone_keeps_rotate_on_the_bar_and_moves_subtitles_into_the_settings_list() {
    // Four 44 dp buttons would leave the name under 60 dp on a 360 dp phone. Rotate is the
    // button an upright phone needs, so Subtitles gives way: a row "Subtitles" in the list.
    let (db, mut st) = player(Look::Modern);
    sized(&mut st, 1080.0, 2400.0, 3.0);
    assert!(st.player_narrow_bar() && st.player_shows_rotate());
    assert!(st.player_rotate_on_bar());
    assert!(st.player_rotate_rect().w > 0.0);
    assert!(!st.player_shows_subs_button());
    assert_eq!(st.player_subs_rect().w, 0.0);
    // Bar: ... | rotate | settings, nothing between them, rotate right next to settings.
    let (rot, set) = (st.player_rotate_rect(), st.player_settings_rect());
    assert_eq!(rot.x + rot.w, set.x);
    let (_, room) = st.player_title_room();
    assert!(room >= 60.0 * 3.0, "the name has {} dp", room / 3.0);
    st.player.as_mut().unwrap().panel = crate::player::PlayerPanel::Menu;
    let items = st.player_panel_items();
    assert!(items.iter().any(|(l, _, a)| l == "Subtitles" && *a == Some(PanelAct::OpenSubtitles)));
    assert!(!items.iter().any(|(l, _, _)| l == "Rotate screen"), "rotate is not in the list");
    // Tapping the rotate button on the bar turns the screen.
    let upright_before = st.player.as_ref().unwrap().upright_lock;
    st.player.as_mut().unwrap().drawer_open = false;
    st.on_touch(0, rot.x + rot.w * 0.5, rot.y + rot.h * 0.5, 1000, &db);
    st.on_touch(2, rot.x + rot.w * 0.5, rot.y + rot.h * 0.5, 1030, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PlayerOrientation { .. })), "{:?}", st.cmds);
    assert_ne!(st.player.as_ref().unwrap().upright_lock, upright_before);
    // The settings list row opens the subtitles panel.
    st.player.as_mut().unwrap().osd_until = 1_000_000;
    st.on_touch(0, set.x + set.w * 0.5, set.y + set.h * 0.5, 2000, &db);
    st.on_touch(2, set.x + set.w * 0.5, set.y + set.h * 0.5, 2030, &db);
    assert!(st.player.as_ref().unwrap().drawer_open);
    let i = st.player_panel_items().iter().position(|(l, _, _)| l == "Subtitles").unwrap();
    let r = st.player_drawer_row_rect(i);
    st.on_touch(0, r.x + r.w * 0.5, r.y + r.h * 0.5, 3000, &db);
    st.on_touch(2, r.x + r.w * 0.5, r.y + r.h * 0.5, 3030, &db);
    assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::Subtitles), "the row opens the subtitle list");
    // A wide screen: both on the bar, no Subtitles row.
    let (_db, mut wide) = player(Look::Modern);
    sized(&mut wide, 2340.0, 1080.0, 3.0);
    assert!(wide.player_rotate_on_bar() && wide.player_rotate_rect().w > 0.0);
    assert!(wide.player_shows_subs_button() && wide.player_subs_rect().w > 0.0);
    wide.player.as_mut().unwrap().panel = crate::player::PlayerPanel::Menu;
    assert!(!wide.player_panel_items().iter().any(|(l, _, _)| l == "Subtitles"));
}
