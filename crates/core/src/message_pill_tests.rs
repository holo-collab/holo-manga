//! Messages in Modern with Frosted glass on are all one look: the glass pill the Undo message
//! has always had, with a button or without, one line or a few. Classic and Modern with
//! Frosted glass off keep the cards they have.

use super::*;
use crate::model::Look;

fn phone(look: Look, frosted: bool) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.settings.look = look;
    st.settings.frosted_glass = frosted;
    st.screen = Screen::Main(MainTab::More);
    st
}

#[test]
fn a_plain_message_is_the_same_pill_as_the_undo_message_without_a_button() {
    let mut st = phone(Look::Modern, true);
    let d = st.density;
    st.toast("Saved");
    assert!(st.toast_is_pill());
    st.set_message_words_w(st.message_words_key_now(), 120.0 * d, 0.0);
    let (pill, action) = st.toast_pill_rects().unwrap();
    assert!(action.is_none());
    assert_eq!(pill.h, 44.0 * d, "one line: the pill's own height");
    assert!((pill.x + pill.w * 0.5 - st.width * 0.5).abs() < 0.01, "centred");
    assert_eq!(pill.w, (16.0 + 120.0 + 16.0) * d);
    assert!((pill.y + pill.h - st.toast_bottom()).abs() < 0.01, "12 above the bar, where plain messages always sat");
    assert!(pill.y + pill.h <= st.nav_bar_rect().y);
    assert!(st.toast_action_rects().is_none(), "no button, no button rectangle");
}

#[test]
fn a_message_with_a_button_other_than_undo_is_the_pill_with_that_button() {
    let mut st = phone(Look::Modern, true);
    let d = st.density;
    st.toast_with("Translating needs a setup first", ToastAction::TranslateSettings);
    assert!(st.toast_is_pill());
    st.set_message_words_w(st.message_words_key_now(), 200.0 * d, 50.0 * d);
    let (pill, action) = st.toast_action_rects().unwrap();
    assert_eq!(action.h, 32.0 * d);
    assert!(action.x >= pill.x && action.x + action.w <= pill.x + pill.w);
    assert_eq!(pill.h, 44.0 * d);
}

#[test]
fn a_long_message_wraps_inside_a_taller_pill_and_never_runs_off_the_screen() {
    let mut st = phone(Look::Modern, true);
    let d = st.density;
    st.toast("A long message that says rather a lot about what went wrong and what to try next");
    let key = st.message_words_key_now();
    st.set_message_words_w(key, 900.0 * d, 0.0);
    st.set_message_lines(key, 2);
    let (pill, _) = st.toast_pill_rects().unwrap();
    assert!(pill.h > 44.0 * d && pill.h < 100.0 * d, "{pill:?}");
    assert!(pill.x >= 16.0 * d - 0.01 && pill.x + pill.w <= st.width - 16.0 * d + 0.01, "16 from each side at most: {pill:?}");
    assert!((pill.y + pill.h - st.toast_bottom()).abs() < 0.01, "it grows upward, its foot stays put");
    assert!(st.toast_pill_room() > 0.0 && st.toast_pill_room() < pill.w);
}

#[test]
fn classic_has_the_same_pill_as_modern_with_frosted_glass_off_too() {
    let mut classic = phone(Look::Classic, true);
    classic.toast("Saved");
    assert!(classic.toast_is_pill());
    classic.toast_with("Removed", ToastAction::Addons);
    assert!(classic.toast_is_pill());
    let mut off = phone(Look::Modern, false);
    off.toast("Saved");
    assert!(off.toast_is_pill(), "the same pill in plain colour with Frosted glass off");
    off.toast_with("Removed", ToastAction::UndoHistory);
    assert!(off.toast_is_pill(), "and the Undo pill keeps its place");
}

#[test]
fn on_a_wide_computer_window_the_pill_sits_in_the_page_beside_the_side_panel() {
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.width = 1400.0;
    st.window_width = 1400.0;
    st.height = 900.0;
    st.settings.look = Look::Modern;
    st.settings.frosted_glass = true;
    st.screen = Screen::Main(MainTab::Library);
    st.toast("Saved");
    st.set_message_words_w(st.message_words_key_now(), 100.0, 0.0);
    let (pill, _) = st.toast_pill_rects().unwrap();
    let (l, w) = (st.content_left(), st.content_width());
    assert!((pill.x + pill.w * 0.5 - (l + w * 0.5)).abs() < 0.01, "centred in the page: {pill:?} in {l}+{w}");
}

#[test]
fn toast_clears_desktop_selection_tray_and_media_bottom_bars() {
    let db = MangaDb::open_in_memory().unwrap();
    let m = db
        .upsert_manga(&MangaItem { source_id: 1, url: "/m/1".into(), title: "Test".into(), in_library: true, ..Default::default() })
        .unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.width = 1280.0;
    st.window_width = 1280.0;
    st.height = 800.0;
    st.settings.look = Look::Modern;
    st.settings.frosted_glass = true;
    st.load_from_db(&db);
    st.screen = Screen::Main(MainTab::Library);

    // Desktop multi-select tray active: toast must sit 12dp above the tray, never overlapping it.
    st.lib_selection = Some(std::collections::BTreeSet::from([m.id]));
    assert!(st.tray_on());
    st.toast("Marked 1 title as read");
    st.set_message_words_w(st.message_words_key_now(), 160.0, 0.0);
    let (pill, _) = st.toast_pill_rects().unwrap();
    let tray = st.full_bar_rect();
    assert!(pill.y + pill.h <= tray.y - 11.9, "toast {pill:?} overlaps tray {tray:?}");
    st.lib_selection = None;

    // Reader with HUD visible: toast must sit 12dp above reader_bottom_bar.
    st.settings.reader_hint_seen = true;
    st.open_reader(m.clone(), vec![ChapterItem { id: 1, manga_id: m.id, url: "/c/1".into(), name: "Ch 1".into(), ..Default::default() }], 0);
    st.reader.as_mut().unwrap().hud_visible = true;
    st.toast("Saved page to Pictures/Holo Manga/test.png");
    st.set_message_words_w(st.message_words_key_now(), 260.0, 0.0);
    let (pill, _) = st.toast_pill_rects().unwrap();
    let rbar = st.reader_bottom_bar();
    assert!(pill.y + pill.h <= rbar.y - 11.9, "toast {pill:?} overlaps reader bar {rbar:?}");

    // Reader with crop bar active: toast must clear reader_crop_bar.
    st.reader_crop = Some(ReaderCropState {
        page_idx: 0,
        page_rect: Rect::new(100.0, 100.0, 400.0, 600.0),
        visible_rect: Rect::new(100.0, 100.0, 400.0, 600.0),
        box_rect: Rect::new(120.0, 120.0, 360.0, 560.0),
        drag_handle: None,
        drag_start_x: 0.0,
        drag_start_y: 0.0,
        drag_start_box: Rect::new(120.0, 120.0, 360.0, 560.0),
    });
    let (pill, _) = st.toast_pill_rects().unwrap();
    let cbar = st.reader_crop_bar().bar;
    assert!(pill.y + pill.h <= cbar.y - 11.9, "toast {pill:?} overlaps crop bar {cbar:?}");
    st.reader_crop = None;

    // Player with OSD visible: toast must clear player_bottom_bar.
    st.open_player(m.clone(), vec![ChapterItem { id: 1, manga_id: m.id, url: "/e/1".into(), name: "Ep 1".into(), ..Default::default() }], 0);
    st.player.as_mut().unwrap().osd_visible = true;
    st.toast("Saved clip");
    st.set_message_words_w(st.message_words_key_now(), 100.0, 0.0);
    let (pill, _) = st.toast_pill_rects().unwrap();
    let pbar = st.player_bottom_bar();
    assert!(pill.y + pill.h <= pbar.y - 11.9, "toast {pill:?} overlaps player bar {pbar:?}");
}
