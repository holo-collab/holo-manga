//! Classic is the light look: nothing in it moves between two states and no frame is asked for after
//! a change beyond the one redraw. Modern's springs (slides, growing panels, the travelling tab mark)
//! are not run in it, at any size.

use super::classic_layout_tests::fit;
use super::desk_room_tests::room;
use super::*;

/// What the drawing does before each frame, then the host's question.
fn rests(st: &mut AppState) -> bool {
    st.settle_instantly();
    !st.needs_scroll_frame() && !st.motion.moving() && st.menu_ghost.is_none() && st.pop_ghost.is_none()
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + r.w * 0.5 + st.frame_shift(), r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1040, db);
}

/// Each change a person makes, as an action on a state that has just been drawn once.
fn actions() -> Vec<(&'static str, Box<dyn Fn(&mut AppState, &MangaDb)>)> {
    vec![
        ("a tab change", Box::new(|st, db| st.switch_main_tab(MainTab::History, db))),
        ("the filter sheet", Box::new(|st, _| st.lib_sheet_open = true)),
        ("a title page", Box::new(|st, db| {
            let m = st.library[0].clone();
            st.open_manga_detail(m, db);
        })),
        ("a settings list", Box::new(|st, db| {
            st.screen = Screen::SettingsSub(SettingsSection::Player);
            let r = st.settings_row_rect(SettingsSection::Player, 1);
            tap(st, db, r);
        })),
        ("a switch", Box::new(|st, db| {
            st.screen = Screen::Main(MainTab::More);
            st.fit_frame();
            let rect = if st.more_two_col() {
                st.more_list_rows()
                    .into_iter()
                    .find(|row| row.item == MoreItem::Switch(MoreRow::Incognito))
                    .map(|row| row.rect)
                    .unwrap_or_else(|| {
                        let r = st.more_row_y(MoreRow::Incognito);
                        Rect::new(st.content_left(), r.0, st.content_width(), r.1)
                    })
            } else {
                let r = st.more_row_y(MoreRow::Incognito);
                Rect::new(st.content_left(), r.0, st.content_width(), r.1)
            };
            tap(st, db, rect);
        })),
        ("the title menu", Box::new(|st, db| {
            let m = st.library[0].clone();
            st.open_manga_detail(m, db);
            st.open_title_menu(TitleMenu::More);
        })),
        ("a message", Box::new(|st, _| st.toast_with("Removed", ToastAction::UndoHistory))),
        ("the search field", Box::new(|st, _| st.open_inline_search(String::new(), "Search..."))),
    ]
}

#[test]
fn classic_changes_are_instant_at_every_size() {
    for w in [390.0_f32, 691.0, 880.0, 1280.0] {
        for (name, act) in actions() {
            let (db, mut st) = room(w.max(800.0), Look::Classic, Screen::Main(MainTab::Library));
            fit(&mut st, w);
            st.settings.reduce_motion = false;
            st.settings.reduce_chosen = true;
            assert!(rests(&mut st), "{w}: at rest before {name}");
            act(&mut st, &db);
            // The host asks right after the change: nothing is on its way, no spring waits for a frame.
            assert!(!st.needs_scroll_frame(), "{w}: {name}: a frame is asked for after the change");
            // The drawing puts everything where it goes, in the same frame.
            assert!(rests(&mut st), "{w}: {name}: something is still moving after the one redraw");
        }
    }
}

#[test]
fn desktop_classic_is_instant_and_desktop_modern_animates() {
    for w in [691.0_f32, 880.0, 1280.0] {
        for (name, act) in actions() {
            let (db, mut st) = room(w.max(800.0), Look::Classic, Screen::Main(MainTab::Library));
            fit(&mut st, w);
            st.desktop = true;
            st.settings.reduce_motion = false;
            st.settings.reduce_chosen = true;
            assert!(rests(&mut st), "Classic {w}: at rest before {name}");
            act(&mut st, &db);
            assert!(!st.needs_scroll_frame(), "Classic {w}: {name}: desktop Classic asks for no animation frame");
            assert!(rests(&mut st), "Classic {w}: {name}: desktop Classic is still moving after the one redraw");
        }
    }
    let mut moved = 0;
    for (_name, act) in actions() {
        let (db, mut st) = room(1280.0, Look::Modern, Screen::Main(MainTab::Library));
        fit(&mut st, 1280.0);
        st.desktop = true;
        st.settings.reduce_motion = false;
        st.settings.reduce_chosen = true;
        st.advance_motion_ms(1000.0);
        act(&mut st, &db);
        if st.needs_scroll_frame() {
            moved += 1;
        }
    }
    assert!(moved >= 4, "Desktop Modern runs its springs for most changes ({moved})");
}

#[test]
fn modern_does_move_so_the_check_can_tell() {
    let mut moved = 0;
    for (name, act) in actions() {
        let (db, mut st) = room(412.0, Look::Modern, Screen::Main(MainTab::Library));
        st.desktop = false;
        st.width = 412.0 * st.density;
        st.height = 915.0 * st.density;
        st.set_window_width(st.width);
        st.settings.reduce_motion = false;
        st.settings.reduce_chosen = true;
        st.advance_motion_ms(1000.0);
        act(&mut st, &db);
        if st.needs_scroll_frame() {
            moved += 1;
        } else {
            eprintln!("(Modern asks no frame for {name})");
        }
    }
    assert!(moved >= 4, "Modern runs its springs on mobile for most of these changes ({moved})");
}

#[test]
fn an_idle_classic_page_asks_for_no_frame() {
    for w in [390.0_f32, 691.0, 880.0, 1280.0] {
        for screen in [Screen::Main(MainTab::Library), Screen::Main(MainTab::Updates), Screen::Main(MainTab::History), Screen::Main(MainTab::Browse), Screen::Main(MainTab::More), Screen::Settings, Screen::SettingsSub(SettingsSection::Appearance), Screen::Downloads] {
            let (_db, mut st) = room(w.max(800.0), Look::Classic, screen.clone());
            fit(&mut st, w);
            assert!(rests(&mut st), "{w} {screen:?}");
            // And it stays at rest however long it is left (no clock-driven spring).
            st.advance_motion_ms(5000.0);
            assert!(!st.needs_scroll_frame() && !st.motion.moving(), "{w} {screen:?}: asks for a frame while idle");
        }
    }
}

#[test]
fn classics_reader_and_player_bars_cut_instantly() {
    use super::media_bars_tests::{player, reader};
    let (_db, mut st) = reader(Look::Classic, ReaderMode::Ltr);
    st.reader.as_mut().unwrap().hud_visible = false;
    assert!(rests(&mut st));
    st.reader.as_mut().unwrap().hud_visible = true;
    assert!(!st.needs_scroll_frame(), "the reader's bars: no frame asked for");
    assert!(rests(&mut st));
    assert_eq!(st.bars_form(), 1.0);
    st.reader.as_mut().unwrap().hud_visible = false;
    assert!(rests(&mut st));
    assert_eq!(st.bars_form(), 0.0);
    let (_db, mut st) = player(Look::Classic);
    st.player.as_mut().unwrap().osd_visible = false;
    assert!(rests(&mut st));
    st.player.as_mut().unwrap().osd_visible = true;
    assert!(rests(&mut st));
    assert_eq!(st.bars_form(), 1.0);
    // The settings panel opens in place.
    let p = st.player.as_mut().unwrap();
    p.drawer_open = true;
    p.panel = crate::player::PlayerPanel::Menu;
    assert!(!st.needs_scroll_frame());
    assert!(rests(&mut st));
}
