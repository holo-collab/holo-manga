//! Big-screen mode's switch: the saved setting, the page names, turning on and off, the start
//! rules, the first controller press, and the buttons that work on every page.

use super::*;

fn fresh() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.width = 1280.0;
    st.height = 800.0;
    st.settings.setup_done = true;
    (db, st)
}

fn on() -> (MangaDb, AppState) {
    let (db, mut st) = fresh();
    st.set_big_screen(true, true, &db);
    st.take_cmds();
    (db, st)
}

const PAGES: [(Screen, BigPage); 5] = [
    (Screen::SourceBrowse, BigPage::Site),
    (Screen::GlobalSearch, BigPage::Search),
    (Screen::MangaDetail, BigPage::Title),
    (Screen::Reader, BigPage::Reader),
    (Screen::Player, BigPage::Player),
];

#[test]
fn big_settings_round_trip() {
    let db = MangaDb::open_in_memory().unwrap();
    let s = db.load_settings();
    assert!(!s.big_screen && !s.big_screen_chosen);
    let mut s = s;
    s.big_screen = true;
    s.big_screen_chosen = true;
    db.save_settings(&s).unwrap();
    let s = db.load_settings();
    assert!(s.big_screen && s.big_screen_chosen);
}

#[test]
fn big_page_maps_screens() {
    let (_db, mut st) = on();
    let table = [
        (Screen::Main(MainTab::Library), BigPage::Grid),
        (Screen::Main(MainTab::Updates), BigPage::Updates),
        (Screen::Main(MainTab::Browse), BigPage::Browse),
        (Screen::Main(MainTab::History), BigPage::Kept),
        (Screen::Settings, BigPage::Kept),
        (Screen::Downloads, BigPage::Kept),
    ];
    for (s, p) in table.iter().chain(PAGES.iter()) {
        st.screen = s.clone();
        assert_eq!(st.big_page(), Some(*p), "{s:?}");
    }
    let (_db, mut st) = fresh();
    for (s, _) in table.iter().chain(PAGES.iter()) {
        st.screen = s.clone();
        assert_eq!(st.big_page(), None, "{s:?} with the mode off");
    }
}

#[test]
fn turning_on_by_hand_saves_and_lands_home() {
    let (db, mut st) = fresh();
    st.screen = Screen::Main(MainTab::More);
    st.push_screen(Screen::Settings);
    assert!(!st.back_stack.is_empty());
    st.take_cmds();
    st.set_big_screen(true, true, &db);
    assert!(st.big_on() && st.settings.big_screen && st.settings.big_screen_chosen);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert!(st.back_stack.is_empty());
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::BigScreen { on: true })));
    let saved = db.load_settings();
    assert!(saved.big_screen && saved.big_screen_chosen);
}

#[test]
fn turning_off_keeps_the_page() {
    let (db, mut st) = on();
    st.push_screen(Screen::Settings);
    let page = st.screen.clone();
    st.set_big_screen(false, true, &db);
    assert!(!st.big_on());
    assert_eq!(st.screen, page);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::BigScreen { on: false })));
}

#[test]
fn start_choice_follows_the_rules() {
    // (arg, chosen, saved, deck) -> on
    let cases = [
        (Some(true), false, false, false, true),
        (Some(true), true, false, false, true),
        (Some(false), false, true, true, false),
        (Some(false), true, true, true, false),
        (None, true, true, false, true),
        (None, true, false, true, false),
        (None, false, false, true, true),
        (None, false, false, false, false),
    ];
    for (arg, chosen, saved, deck, want) in cases {
        let (db, mut st) = fresh();
        st.settings.big_screen_chosen = chosen;
        st.settings.big_screen = saved;
        st.big_start_choice(arg, deck, false, &db);
        assert_eq!(st.big_on(), want, "{arg:?} {chosen} {saved} {deck}");
        let saved_after = st.settings.big_screen;
        if arg.is_some() {
            assert_eq!(saved_after, saved, "an arg is never saved");
        }
        if arg.is_none() && !chosen && deck && want {
            assert!(saved_after, "the deck rule saves big_screen");
            assert!(!st.settings.big_screen_chosen);
            assert!(db.load_settings().big_screen);
        }
    }
}

#[test]
fn a_first_controller_press_on_a_first_start_turns_it_on_once() {
    let (db, mut st) = fresh();
    st.big_start_choice(None, false, true, &db);
    assert!(st.big.first_start && !st.big_on());
    assert!(st.big_note_input(true, &db));
    assert!(st.big_on());
    assert_eq!(st.active_toast(), Some(BIG_ON_NOTE), "a state word and no instruction");
    st.set_big_screen(false, true, &db);
    assert!(st.settings.big_screen_chosen);

    // A new run that is not a first start: the pad changes nothing.
    st.big_start_choice(None, false, false, &db);
    assert!(!st.big.first_start);
    assert!(!st.big_note_input(true, &db));
    assert!(!st.big_on());

    // First start, but the mouse speaks first: stays off for the whole run.
    let (db, mut st) = fresh();
    st.big_start_choice(None, false, true, &db);
    assert!(!st.big_note_input(false, &db));
    assert!(!st.big_note_input(true, &db));
    assert!(!st.big_on());
}

#[test]
fn b_from_a_menu_page_returns_to_the_open_menu() {
    let (db, mut st) = on();
    st.big.menu_origin = Some((st.back_stack.len(), MenuEntry::Settings));
    st.push_screen(Screen::Settings);
    assert!(st.big_press(PadButton::B, 0, &db));
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert_eq!(st.big.menu, Some(MenuEntry::Settings));
    assert!(st.big.menu_origin.is_none());
}

#[test]
fn b_on_a_home_tab_does_nothing_and_never_changes_the_tab() {
    let (db, mut st) = on();
    assert_eq!(st.big_page(), Some(BigPage::Grid));
    assert!(!st.big_press(PadButton::B, 0, &db));
    assert!(st.big.menu.is_none());
    // Walk to every tab with the shoulder buttons: B on each stays on it.
    for want in [BigTab::Anime, BigTab::Updates, BigTab::Browse] {
        assert!(st.big_press(PadButton::RB, 0, &db));
        assert_eq!(st.big_tab(), Some(want));
        st.big_press(PadButton::B, 0, &db);
        assert_eq!(st.big_tab(), Some(want), "B stayed on {want:?}");
        assert!(st.big.menu.is_none());
    }
    // And back down the tabs, the same.
    for want in [BigTab::Updates, BigTab::Anime, BigTab::Manga] {
        assert!(st.big_press(PadButton::LB, 0, &db));
        st.big_press(PadButton::B, 0, &db);
        assert_eq!(st.big_tab(), Some(want));
    }
}

#[test]
fn shoulder_buttons_walk_the_tabs_in_order() {
    let (db, mut st) = on();
    assert_eq!(st.big_tab(), Some(BigTab::Manga));
    assert!(st.big_press(PadButton::RB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Anime));
    assert_eq!(st.settings.media_kind, MediaKind::Anime);
    assert!(st.big_press(PadButton::RB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Updates));
    assert!(st.big_press(PadButton::RB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Browse));
    assert!(!st.big_press(PadButton::RB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Browse));
    assert!(st.big_press(PadButton::LB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Updates));
}

#[test]
fn with_the_mode_off_presses_do_nothing() {
    let (db, mut st) = fresh();
    let screen = st.screen.clone();
    assert!(!st.big_press(PadButton::A, 0, &db));
    assert!(!st.big_press(PadButton::B, 0, &db));
    assert!(!st.big_press(PadButton::RB, 0, &db));
    assert_eq!(st.screen, screen);
    assert!(st.take_cmds().is_empty());
    assert!(st.big.menu.is_none());
}

#[test]
fn big_screen_owns_input_on_its_pages_only() {
    let (_db, mut st) = fresh();
    assert!(!st.big_owns_input());
    let (_db, mut st2) = on();
    assert!(st2.big_owns_input());
    st2.screen = Screen::Settings;
    assert!(!st2.big_owns_input());
    st2.big.menu = Some(MenuEntry::Search);
    assert!(st2.big_owns_input());
    let _ = &mut st;
}

mod kept_look {
    use super::*;

    fn desk(w: f32, h: f32) -> (MangaDb, AppState) {
        let (db, mut st) = fresh();
        st.height = h;
        st.set_window_width(w);
        (db, st)
    }

    #[test]
    fn big_screen_draws_in_classic_without_changing_the_choice() {
        let (db, mut st) = desk(1280.0, 800.0);
        st.settings.look = Look::Modern;
        st.settings.theme_mode = ThemeMode::Light;
        assert!(st.modern_look() && !st.classic_flat() && !st.dark());
        st.set_big_screen(true, true, &db);
        assert!(!st.modern_look() && st.classic_flat() && st.dark());
        assert_eq!(st.shown_look(), Look::Classic);
        assert_eq!(st.settings.look, Look::Modern);
        assert_eq!(st.settings.theme_mode, ThemeMode::Light);
        assert_eq!(db.load_settings().look, Look::Modern);
        st.set_big_screen(false, true, &db);
        assert!(st.modern_look() && !st.dark());
        assert_eq!(st.shown_look(), Look::Modern);
    }

    #[test]
    fn kept_pages_are_big_screen_size() {
        let (db, mut st) = desk(1280.0, 800.0);
        st.settings.ui_scale = 1.3;
        st.apply_ui_scale();
        let off = st.density;
        st.set_big_screen(true, true, &db);
        st.screen = Screen::Settings;
        st.fit_frame();
        assert!((st.density - 1.65).abs() < 0.01, "{}", st.density);
        st.height = 1080.0;
        st.set_window_width(1920.0);
        assert!((st.density - 2.2275).abs() < 0.01, "{}", st.density);
        st.set_big_screen(false, true, &db);
        st.height = 800.0;
        st.set_window_width(1280.0);
        assert!((st.density - off).abs() < 0.001, "{} vs {off}", st.density);
    }

    #[test]
    fn kept_pages_have_no_side_panel_or_tab_bar() {
        let (db, mut st) = desk(1920.0, 1080.0);
        st.screen = Screen::Settings;
        assert!(st.side_frame() > 0.0);
        st.set_big_screen(true, true, &db);
        st.screen = Screen::Settings;
        st.fit_frame();
        assert_eq!(st.side_frame(), 0.0);
        assert_eq!(st.bar_tab(), None);
        assert!(!st.floating_bar());
    }

    #[test]
    fn kept_pages_leave_room_for_the_hints_strip() {
        let (db, mut st) = desk(1280.0, 800.0);
        st.bot_ins = 7.0;
        st.set_big_screen(true, true, &db);
        st.screen = Screen::Settings;
        st.fit_frame();
        assert_eq!(st.bot_ins, 64.0);
        st.screen = Screen::Reader;
        st.fit_frame();
        assert_eq!(st.bot_ins, 7.0);
        st.screen = Screen::Settings;
        st.fit_frame();
        st.set_big_screen(false, true, &db);
        st.fit_frame();
        assert_eq!(st.bot_ins, 7.0);
    }

    #[derive(PartialEq, Debug)]
    struct Snap(f32, f32, f32, f32, bool, bool, f32);

    fn snap(st: &AppState) -> Snap {
        Snap(st.density, st.side_frame(), st.bot_ins, st.top_ins, st.modern_look(), st.dark(), st.width)
    }

    #[test]
    fn the_normal_interface_is_untouched() {
        for look in [Look::Modern, Look::Classic] {
            for (w, h) in [(1280.0, 733.0), (1920.0, 1080.0)] {
                for screen in [Screen::Main(MainTab::Library), Screen::Settings, Screen::MangaDetail] {
                    let (db, mut st) = desk(w, h);
                    st.settings.look = look;
                    st.top_ins = 9.0;
                    st.bot_ins = 5.0;
                    st.screen = screen.clone();
                    st.fit_frame();
                    let before = snap(&st);
                    st.set_big_screen(true, true, &db);
                    st.fit_frame();
                    st.set_big_screen(false, true, &db);
                    // Turning the mode on lands on the home page; the person goes back to theirs.
                    st.screen = screen.clone();
                    st.fit_frame();
                    assert_eq!(snap(&st), before, "{look:?} {w}x{h} {screen:?}");
                }
            }
        }
    }
}

mod appearance_row {
    use super::*;
    use crate::ui::{SetRowKind, SettingsSection::Appearance, BIG_ROW_NAME, BIG_ROW_NOTE};

    fn page(desktop: bool, look: Look) -> (MangaDb, AppState) {
        let (db, mut st) = fresh();
        st.desktop = desktop;
        st.settings.look = look;
        st.set_window_width(if desktop { 1280.0 } else { 400.0 });
        (db, st)
    }

    fn overlaps(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }

    fn names(st: &AppState) -> Vec<String> {
        st.settings_rows(Appearance).into_iter().map(|r| r.0).collect()
    }

    #[test]
    fn the_switch_shows_the_mode_even_when_only_the_start_option_turned_it_on() {
        let (db, mut st) = page(true, Look::Modern);
        st.big_start_choice(Some(true), false, true, &db);
        assert!(st.big_on() && !st.settings.big_screen, "started by the option, nothing saved");
        let rows = st.settings_rows(Appearance);
        assert_eq!(rows.last().unwrap().2, SetRowKind::Toggle(true), "the switch shows on");
        // Tapping it turns the mode off (it does not say "on" again).
        st.settings_row_tap(Appearance, rows.len() - 1, &db);
        assert!(!st.big_on());
    }

    #[test]
    fn appearance_has_the_big_screen_row_on_a_computer_only() {
        for look in [Look::Modern, Look::Classic] {
            let (_db, st) = page(true, look);
            let rows = st.settings_rows(Appearance);
            assert_eq!(rows.last().unwrap(), &(BIG_ROW_NAME.to_string(), BIG_ROW_NOTE.to_string(), SetRowKind::Toggle(false)), "{look:?}");
            assert_eq!((BIG_ROW_NAME, BIG_ROW_NOTE), ("Big-screen mode", ""));
            let (_db, st) = page(false, look);
            assert!(!names(&st).iter().any(|n| n == BIG_ROW_NAME), "the phone has no such row");
            assert!(!(0..6).any(|i| st.appearance_row_words(i).0 == BIG_ROW_NAME));
            assert_eq!(st.appearance_geom().n_rows, 5);
        }
    }

    #[test]
    fn the_row_turns_the_mode_on_by_hand() {
        for look in [Look::Classic, Look::Modern] {
            let (db, mut st) = page(true, look);
            st.screen = Screen::SettingsSub(Appearance);
            st.fit_frame();
            let last = names(&st).len() - 1;
            let r = st.settings_row_rect(Appearance, last);
            let (x, y) = (st.frame_shift() + r.x + r.w * 0.5, r.y + r.h * 0.5);
            st.on_touch(0, x, y, 1000, &db);
            st.on_touch(2, x, y, 1030, &db);
            assert!(st.big_on() && st.settings.big_screen && st.settings.big_screen_chosen, "{look:?}");
            assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::BigScreen { on: true })));
        }
    }

    #[test]
    fn big_screen_hides_the_look_and_size_choices() {
        let (db, mut st) = page(true, Look::Modern);
        st.settings.theme_mode = ThemeMode::Light;
        st.screen = Screen::SettingsSub(Appearance);
        st.fit_frame();
        let look_rect = st.look_card_rects();
        assert!(look_rect[0].w > 0.0);
        st.set_big_screen(true, true, &db);
        st.screen = Screen::SettingsSub(Appearance);
        st.fit_frame();
        assert_eq!(names(&st), ["Library display mode", "Show unread count badges", "App language", BIG_ROW_NAME]);
        assert_eq!(st.settings_rows(Appearance).last().unwrap().2, SetRowKind::Toggle(true));
        assert_eq!(st.look_cards_h(), 0.0);
        assert_eq!(st.appearance_head_h(), st.appearance_geom().library_card_y);
        assert!(st.appearance_head_h() < 100.0 * st.density, "only the Library label is above the rows");
        assert!(st.look_card_rects().iter().all(|r| r.w == 0.0 || r.h == 0.0));
        assert!(st.theme_option_rects().iter().all(|r| r.w == 0.0));
        // Nothing can be hovered where the look cards were, and the rows start right under the
        // Library label instead.
        // (A row now there starts at the top of the page, so only the cards' own rectangles are checked.)
        assert!(st.hover_spots().iter().all(|s| s.rect != look_rect[0] && s.rect != look_rect[1]), "a spot is over the old look cards");
        let first = st.settings_row_rect(Appearance, 0);
        assert!(first.y < look_rect[0].y + look_rect[0].h, "the rows moved up into the cards' place: {first:?} {look_rect:?}");
        // A tap where a card was does not change the look.
        let (x, y) = (st.frame_shift() + look_rect[1].x + 5.0, look_rect[1].y + 5.0);
        st.on_touch(0, x, y, 1000, &db);
        st.on_touch(2, x, y, 1030, &db);
        assert_eq!(db.load_settings().look, Look::Modern);
        // Off again: the choices are back, and nothing was touched.
        st.set_big_screen(false, true, &db);
        st.screen = Screen::SettingsSub(Appearance);
        st.fit_frame();
        assert_eq!(st.look_card_rects(), look_rect);
        assert_eq!(st.settings.look, Look::Modern);
        assert_eq!(st.settings.theme_mode, ThemeMode::Light);
        assert_eq!(names(&st), ["Library display mode", "Show unread count badges", "Interface size", "App language", BIG_ROW_NAME]);
    }

    #[test]
    fn the_size_row_is_not_reachable_by_a_tap_in_big_screen() {
        let (db, mut st) = page(true, Look::Classic);
        st.settings.ui_scale = 0.0;
        st.set_big_screen(true, true, &db);
        st.screen = Screen::SettingsSub(Appearance);
        st.fit_frame();
        for i in 0..3 {
            st.settings_row_tap(Appearance, i, &db);
        }
        assert_eq!(st.settings.ui_scale, 0.0, "no row cycles the size");
    }

    #[test]
    fn the_normal_appearance_only_gains_the_row() {
        for look in [Look::Modern, Look::Classic] {
            let (_db, st) = page(true, look);
            assert_eq!(names(&st), ["Library display mode", "Show unread count badges", "Interface size", "App language", BIG_ROW_NAME]);
            assert_eq!(st.appearance_row_words(0).0, "Display");
            assert_eq!(st.appearance_row_words(1).0, "Unread badges");
            assert_eq!(st.appearance_row_words(2).0, "Interface size");
            let (_db, st) = page(false, look);
            assert_eq!(names(&st), ["Library display mode", "Grid columns", "Show unread count badges", "Interface size", "App language"]);
            assert_eq!(st.appearance_row_words(3).0, "Interface size");
        }
        // The glass page's old places are exactly where they were.
        let (_db, st) = page(true, Look::Modern);
        let g = st.appearance_geom();
        assert_eq!(&g.rows[..2], &[(477.0, 60.0), (537.0, 56.0)]);
        assert_eq!((g.look_label_y, g.theme_label_y, g.library_label_y, g.size_label_y, g.size_card_y), (11.0, 225.0, 445.0, 621.0, 653.0));
        assert_eq!(g.rows[2], (653.0, 60.0), "Interface size keeps its card");
        let (_db, st) = page(false, Look::Modern);
        let g = st.appearance_geom();
        assert_eq!((&g.rows[..4], g.rows[4], g.n_rows, g.total_h), (&[(477.0, 60.0), (537.0, 60.0), (597.0, 56.0), (713.0, 60.0)][..], (833.0, 60.0), 5, 893.0));
        // Classic's head is unchanged.
        let (_db, st) = page(true, Look::Classic);
        assert_eq!(st.appearance_head_h(), st.appearance_geom().library_card_y);
        assert_eq!(st.appearance_head_h(), 257.0);
    }
}

#[test]
fn while_the_host_owns_the_buttons_presses_are_queued_not_routed() {
    let (db, mut st) = on();
    st.screen = Screen::Main(MainTab::Library);
    st.big.host_owns = true;
    let before = st.big.focus;
    assert!(st.big_press(PadButton::Pad(Dir::Down), 0, &db));
    assert!(st.big_press(PadButton::A, 1, &db));
    assert_eq!(st.big.host_presses, vec![PadButton::Pad(Dir::Down), PadButton::A]);
    assert_eq!(st.big.focus, before, "the page behind did not move");
    st.big.host_owns = false;
    st.big.host_presses.clear();
    st.big_press(PadButton::Pad(Dir::Down), 2, &db);
    assert!(st.big.host_presses.is_empty(), "back to the page when the host lets go");
}

#[test]
fn the_host_never_owns_the_buttons_with_the_mode_off() {
    let (db, mut st) = fresh();
    st.big.host_owns = true;
    assert!(!st.big_press(PadButton::A, 0, &db));
    assert!(st.big.host_presses.is_empty());
}

#[test]
fn the_first_controller_press_of_a_first_start_keeps_the_setup_welcome_and_it_is_walkable() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.height = 800.0;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.width = 1280.0;
    st.set_window_width(1280.0);
    st.screen = Screen::Setup(SetupPage::Welcome);
    st.fit_frame();
    st.big_start_choice(None, false, true, &db);
    assert!(!st.big_on());
    assert!(st.big_note_input(true, &db), "the first press switches the mode on");
    assert!(st.big_on());
    st.fit_frame();
    assert_eq!(st.screen, Screen::Setup(SetupPage::Welcome), "and the welcome is still the page");
    assert_eq!(st.big_page(), Some(BigPage::Kept));
    // The highlight sits on one of its buttons; Down and A walk on to the next setup page.
    assert!(!st.big_targets().is_empty());
    let first = st.big_focus_target().expect("something is highlighted").id;
    let mut moved = false;
    for _ in 0..4 {
        // (The second button sits beside "Get started" in a short window.)
        st.big_press(PadButton::Pad(Dir::Left), 0, &db);
        if st.big_focus_target().map(|t| t.id) != Some(first) {
            moved = true;
        }
    }
    assert!(moved, "the highlight moves between the welcome's buttons");
    // The highlight can get to "Get started" by moving, and A there leads on.
    let next = st.setup_hits().into_iter().find(|h| h.1 == crate::ui::SetupHit::Next).map(|h| h.0).expect("a Get started button");
    let rects: Vec<Rect> = st.big_targets().iter().map(|t| t.rect).collect();
    assert!(super::big_nav::reachable(0, &rects).iter().all(|r| *r), "every welcome control is reachable");
    let target = st.big_targets().into_iter().find(|t| t.rect.x == next.x && t.rect.y == next.y).expect("Get started is a target");
    st.big_focus_on(target);
    // (A page that has not been drawn yet may need a second press in a test; the window draws first.)
    for _ in 0..2 {
        if st.screen == Screen::Setup(SetupPage::Welcome) {
            st.big_press(PadButton::A, 1000, &db);
        }
    }
    let left = st.screen == Screen::Setup(SetupPage::Storage);
    assert!(left, "A on Get started leads on to the next setup page");
}
